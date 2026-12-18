//! The fetcher against an object store in memory: it reads the commit it
//! is named and not the head, waits while storage is out of reach and
//! ends when it returns, ends at once where trying again cannot help,
//! and keeps no more data GETs in flight than its cap.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::mpsc;
use std::time::Instant;

use bytes::Bytes;
use skynbd_engine::keys;
use skynbd_format::CommitKind;
use skynbd_refs::MemoryRefStore;
use skynbd_store::MemoryStore;
use skyzfs_blk::BLOCK_USIZE;

use super::*;

const KIB: u64 = 1024;
const VOLUME: u64 = 1024 * KIB;

/// A store in memory that can be put out of reach, and that counts the
/// GETs of segments in flight at once.
struct Reach {
    inner: MemoryStore,
    out: AtomicBool,
    /// How long each GET of a segment takes.
    delay: Mutex<Duration>,
    segment_gets_now: AtomicUsize,
    segment_gets_most: AtomicUsize,
    gets: AtomicU64,
    /// While set, a GET of a segment is taken and never answered.
    hang: AtomicBool,
}

impl Reach {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: MemoryStore::new(),
            out: AtomicBool::new(false),
            delay: Mutex::new(Duration::ZERO),
            segment_gets_now: AtomicUsize::new(0),
            segment_gets_most: AtomicUsize::new(0),
            gets: AtomicU64::new(0),
            hang: AtomicBool::new(false),
        })
    }

    fn out_of_reach(&self, out: bool) {
        self.out.store(out, Ordering::SeqCst);
    }

    fn unreachable(&self) -> skynbd_store::Result<()> {
        if self.out.load(Ordering::SeqCst) {
            Err(StoreError::Backend(
                "connection refused (the test's)".into(),
            ))
        } else {
            Ok(())
        }
    }
}

#[async_trait::async_trait]
impl ObjectStore for Reach {
    async fn put(&self, key: &str, data: Bytes) -> skynbd_store::Result<()> {
        self.unreachable()?;
        self.inner.put(key, data).await
    }

    async fn get(&self, key: &str, range: Option<Range<u64>>) -> skynbd_store::Result<Bytes> {
        self.gets.fetch_add(1, Ordering::SeqCst);
        self.unreachable()?;
        if !key.contains("/seg/") {
            return self.inner.get(key, range).await;
        }
        if self.hang.load(Ordering::SeqCst) {
            std::future::pending::<()>().await;
        }
        let now = self.segment_gets_now.fetch_add(1, Ordering::SeqCst) + 1;
        self.segment_gets_most.fetch_max(now, Ordering::SeqCst);
        let delay = *lock(&self.delay);
        tokio::time::sleep(delay).await;
        let got = self.inner.get(key, range).await;
        self.segment_gets_now.fetch_sub(1, Ordering::SeqCst);
        got
    }

    async fn exists(&self, key: &str) -> skynbd_store::Result<bool> {
        self.unreachable()?;
        self.inner.exists(key).await
    }

    async fn list(&self, prefix: &str) -> skynbd_store::Result<Vec<String>> {
        self.unreachable()?;
        self.inner.list(prefix).await
    }

    async fn delete(&self, key: &str) -> skynbd_store::Result<()> {
        self.unreachable()?;
        self.inner.delete(key).await
    }
}

/// A volume of 1 MiB, shards of 64 KiB, with two commits: the first
/// fills blocks 0..64 with their number plus 1, the second blocks 0..4
/// with 0xee. The second is the head.
struct Volume {
    store: Arc<Reach>,
    refs: Arc<dyn RefStore>,
    id: VolumeId,
    first: CommitHash,
    second: CommitHash,
}

fn engine_config() -> EngineConfig {
    EngineConfig {
        shard_bytes: 64 * KIB,
        ..FetchConfig::default().engine
    }
}

fn first_content(block: u64) -> Vec<u8> {
    vec![block as u8 + 1; BLOCK_USIZE]
}

fn volume() -> Volume {
    let store = Reach::new();
    let refs: Arc<dyn RefStore> = Arc::new(MemoryRefStore::new());
    let id = VolumeId(ulid::Ulid::from(91u128));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let (first, second) = runtime.block_on(async {
        let mut e = Engine::create_volume(
            store.clone() as Arc<dyn ObjectStore>,
            refs.clone(),
            id,
            VOLUME,
            engine_config(),
        )
        .await
        .unwrap();
        for block in 0..64 {
            e.write(block * BLOCK_SIZE, &first_content(block)).unwrap();
        }
        let first = e.commit(CommitKind::Flush).await.unwrap();
        e.write(0, &[0xee; 4 * BLOCK_USIZE]).unwrap();
        let second = e.commit(CommitKind::Flush).await.unwrap();
        (first, second)
    });
    Volume {
        store,
        refs,
        id,
        first,
        second,
    }
}

fn config() -> FetchConfig {
    FetchConfig {
        engine: engine_config(),
        first_wait: Duration::from_millis(5),
        last_wait: Duration::from_millis(40),
        try_limit: Duration::from_secs(5),
        threads: 2,
    }
}

/// A fetcher of `volume` at `base`, with its wake on a channel.
fn fetcher(
    volume: &Volume,
    base: CommitHash,
    config: FetchConfig,
) -> (Fetcher, mpsc::Receiver<()>) {
    let mut fetcher = Fetcher::new(
        volume.store.clone() as Arc<dyn ObjectStore>,
        volume.refs.clone(),
        volume.id,
        config,
    )
    .unwrap();
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    fetcher.set_base(base);
    fetcher.set_wake(Arc::new(move || {
        let _ = lock(&tx).send(());
    }));
    (fetcher, rx)
}

/// The next `n` fetches to end, waiting up to 10 s.
fn ended(fetcher: &mut Fetcher, wakes: &mpsc::Receiver<()>, n: usize) -> Vec<Fetched> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut all = Vec::new();
    while all.len() < n {
        all.extend(fetcher.ended());
        if all.len() >= n {
            break;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(
            !left.is_zero(),
            "{} of {n} fetches ended in 10 s",
            all.len()
        );
        let _ = wakes.recv_timeout(left.min(Duration::from_millis(50)));
    }
    all
}

fn one(fetcher: &mut Fetcher, wakes: &mpsc::Receiver<()>) -> Fetched {
    ended(fetcher, wakes, 1).pop().unwrap()
}

#[test]
fn a_fetch_brings_the_base_commits_blocks_and_not_the_heads() {
    let v = volume();
    let (mut f, wakes) = fetcher(&v, v.first, config());
    f.begin(2, 3);
    let got = one(&mut f, &wakes);
    assert_eq!((got.first, got.count), (2, 3));
    let data = got.data.unwrap();
    assert_eq!(data.len(), 3 * BLOCK_USIZE);
    for (i, block) in data.chunks(BLOCK_USIZE).enumerate() {
        assert_eq!(block, first_content(2 + i as u64), "block {}", 2 + i);
    }
    // Blocks no commit wrote are zeros, as the base holds them.
    f.begin(200, 1);
    assert!(one(&mut f, &wakes).data.unwrap().iter().all(|&b| b == 0));
    // A fetcher named the head reads the head.
    let (mut g, wakes) = fetcher(&v, v.second, config());
    g.begin(2, 1);
    assert!(one(&mut g, &wakes).data.unwrap().iter().all(|&b| b == 0xee));
    let figures = f.counters().now();
    assert_eq!(
        (figures.begun, figures.ended, figures.failed, figures.blocks),
        (2, 2, 0, 4)
    );
}

/// The fetcher opens its base with no emap, so that every node of the
/// base is read and its hash checked (finding 4 of the review of
/// M3.1b): an emap at the base's commit that maps the head's extents is
/// not taken. The control: an engine that takes emaps reads it.
#[test]
fn a_fetch_reads_the_base_through_its_tree_and_not_its_emap() {
    let v = volume();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let store = v.store.clone() as Arc<dyn ObjectStore>;
    runtime.block_on(async {
        let head = Engine::open_at_commit(
            store.clone(),
            v.refs.clone(),
            v.id,
            v.second,
            engine_config(),
        )
        .await
        .unwrap();
        head.write_emap().await.unwrap();
        let raw = store.get(&keys::emap(v.id, &v.second), None).await.unwrap();
        let header = skynbd_format::decode_emap_header(&raw).unwrap();
        let end = skynbd_format::emap_header_end(&raw).unwrap();
        let shards = header
            .shards
            .iter()
            .map(|&(off, len)| {
                let at = end + off as usize;
                (len > 0)
                    .then(|| skynbd_format::decode_emap_shard(&raw[at..at + len as usize]).unwrap())
            })
            .collect();
        let forged =
            skynbd_format::encode_emap(v.first, header.shard_bytes, header.objects, shards)
                .unwrap();
        store
            .put(&keys::emap(v.id, &v.first), forged.into())
            .await
            .unwrap();
        let taken = Engine::open_at_commit(
            store.clone(),
            v.refs.clone(),
            v.id,
            v.first,
            engine_config(),
        )
        .await
        .unwrap();
        assert_eq!(
            taken.read(2 * BLOCK_SIZE, BLOCK_SIZE).await.unwrap(),
            vec![0xee; BLOCK_USIZE],
            "the control: an engine that takes emaps reads the forged map"
        );
    });
    let (mut f, wakes) = fetcher(&v, v.first, config());
    f.begin(2, 1);
    assert_eq!(one(&mut f, &wakes).data.unwrap().to_vec(), first_content(2));
}

#[test]
fn a_fetch_waits_while_storage_is_out_of_reach_and_ends_when_it_returns() {
    let v = volume();
    // Out of reach from before the first fetch: the open waits too.
    v.store.out_of_reach(true);
    let (mut f, wakes) = fetcher(&v, v.first, config());
    f.begin(7, 1);
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        f.ended().is_empty(),
        "a fetch ended while storage was out of reach"
    );
    // The tries wait between them: from 5 ms, doubling to 40 ms, about
    // ten in 300 ms (the review of #203 planted no wait, and no test
    // noticed).
    let tries = f.counters().now().tries_failed;
    assert!((3..=30).contains(&tries), "{tries} tries in 300 ms");
    v.store.out_of_reach(false);
    assert_eq!(one(&mut f, &wakes).data.unwrap().to_vec(), first_content(7));
    // Out of reach once the base is open: the read waits.
    v.store.out_of_reach(true);
    let tried = f.counters().now().tries_failed;
    f.begin(8, 1);
    std::thread::sleep(Duration::from_millis(300));
    assert!(f.ended().is_empty());
    assert!(f.counters().now().tries_failed > tried);
    v.store.out_of_reach(false);
    assert_eq!(one(&mut f, &wakes).data.unwrap().to_vec(), first_content(8));
    assert_eq!(f.counters().now().failed, 0);
}

/// A GET that storage takes and never answers is given up after the
/// try's limit and made again, and the fetch ends once storage answers
/// (finding 5 of #203's review). Without the limit the fetch would wait
/// on that GET for ever, holding its place under the cap.
#[test]
fn a_get_that_is_never_answered_is_given_up_and_tried_again() {
    let v = volume();
    let config = FetchConfig {
        try_limit: Duration::from_millis(50),
        ..config()
    };
    let (mut f, wakes) = fetcher(&v, v.first, config);
    v.store.hang.store(true, Ordering::SeqCst);
    f.begin(9, 1);
    std::thread::sleep(Duration::from_millis(400));
    assert!(f.ended().is_empty(), "a fetch ended with no answer");
    let tries = f.counters().now().tries_failed;
    assert!(tries >= 2, "{tries} tries given up in 400 ms");
    v.store.hang.store(false, Ordering::SeqCst);
    assert_eq!(one(&mut f, &wakes).data.unwrap().to_vec(), first_content(9));
}

#[test]
fn a_missing_segment_ends_the_fetch_with_not_found_and_is_not_tried_again() {
    let v = volume();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime.block_on(async {
        for key in v
            .store
            .inner
            .list(&keys::volume_prefix(v.id))
            .await
            .unwrap()
        {
            if key.contains("/seg/") {
                v.store.inner.delete(&key).await.unwrap();
            }
        }
    });
    let (mut f, wakes) = fetcher(&v, v.first, config());
    f.begin(5, 1);
    assert_eq!(
        one(&mut f, &wakes).data.unwrap_err(),
        io::ErrorKind::NotFound
    );
    let figures = f.counters().now();
    assert_eq!((figures.failed, figures.tries_failed), (1, 0));
}

#[test]
fn a_base_whose_commit_holds_another_commits_bytes_fails_every_fetch() {
    let v = volume();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime.block_on(async {
        let other = v
            .store
            .inner
            .get(&keys::commit(v.id, &v.second), None)
            .await
            .unwrap();
        v.store
            .inner
            .put(&keys::commit(v.id, &v.first), other)
            .await
            .unwrap();
    });
    let (mut f, wakes) = fetcher(&v, v.first, config());
    f.begin(1, 1);
    f.begin(9, 2);
    let got = ended(&mut f, &wakes, 2);
    for fetched in got {
        assert_eq!(fetched.data.unwrap_err(), io::ErrorKind::InvalidData);
    }
    assert_eq!(f.counters().now().tries_failed, 0);
}

#[test]
fn a_fetch_past_the_end_of_the_base_ends_with_invalid_input() {
    let v = volume();
    let (mut f, wakes) = fetcher(&v, v.first, config());
    let blocks = VOLUME / BLOCK_SIZE;
    f.begin(blocks - 1, 2);
    assert_eq!(
        one(&mut f, &wakes).data.unwrap_err(),
        io::ErrorKind::InvalidInput
    );
    f.begin(u64::MAX / 2, 1);
    assert_eq!(
        one(&mut f, &wakes).data.unwrap_err(),
        io::ErrorKind::InvalidInput
    );
}

#[test]
fn a_fetcher_never_told_its_base_reads_nothing() {
    let v = volume();
    let mut f = Fetcher::new(
        v.store.clone() as Arc<dyn ObjectStore>,
        v.refs.clone(),
        v.id,
        config(),
    )
    .unwrap();
    let (tx, wakes) = mpsc::channel();
    let tx = Mutex::new(tx);
    f.set_wake(Arc::new(move || {
        let _ = lock(&tx).send(());
    }));
    f.begin(0, 1);
    assert_eq!(
        one(&mut f, &wakes).data.unwrap_err(),
        io::ErrorKind::InvalidInput
    );
}

/// A fetch reads the base named when it began: a later `set_base`
/// changes only the fetches begun after it, and one under way ends
/// against its own base (the lead's decision on N-2 of #203's review).
/// Block 1 is 2s in the first commit and 0xee in the second, block 2
/// 3s and 0xee.
#[test]
fn a_base_named_during_a_slow_fetch_reaches_only_the_fetches_begun_after_it() {
    let v = volume();
    let (mut f, wakes) = fetcher(&v, v.first, config());
    // The open of the base waits: storage is out of reach. Meanwhile
    // the base becomes the second commit and a second fetch begins.
    v.store.out_of_reach(true);
    f.begin(1, 1);
    std::thread::sleep(Duration::from_millis(100));
    f.set_base(v.second);
    f.begin(2, 1);
    std::thread::sleep(Duration::from_millis(100));
    v.store.out_of_reach(false);
    let mut got = ended(&mut f, &wakes, 2);
    got.sort_by_key(|g| g.first);
    assert_eq!(got[0].data.as_ref().unwrap().to_vec(), first_content(1));
    assert_eq!(
        got[1].data.as_ref().unwrap().to_vec(),
        vec![0xee; BLOCK_USIZE]
    );
    // The read of a block is under way (each GET of a segment takes
    // 300 ms) when the base becomes the first commit again.
    *lock(&v.store.delay) = Duration::from_millis(300);
    f.begin(3, 1);
    let deadline = Instant::now() + Duration::from_secs(10);
    while v.store.segment_gets_now.load(Ordering::SeqCst) == 0 {
        assert!(Instant::now() < deadline, "no GET of a segment in 10 s");
        std::thread::sleep(Duration::from_millis(1));
    }
    f.set_base(v.first);
    f.begin(2, 1);
    let mut got = ended(&mut f, &wakes, 2);
    got.sort_by_key(|g| g.first);
    assert_eq!(got[0].data.as_ref().unwrap().to_vec(), first_content(2));
    assert_eq!(
        got[1].data.as_ref().unwrap().to_vec(),
        vec![0xee; BLOCK_USIZE]
    );
    assert_eq!(f.counters().now().failed, 0);
}

/// A fetch takes its base at its begin, and not when its task first
/// runs (N2 of the next look at #203). With one worker held inside the
/// first fetch's wake, the second fetch's task cannot run before the
/// base becomes the second commit; it still reads the first commit's
/// block 2. The defect takes the base in the task, and reads 0xee.
#[test]
fn a_fetch_takes_its_base_at_its_begin_and_not_when_its_task_first_runs() {
    let v = volume();
    let mut c = config();
    c.threads = 1;
    let (mut f, _wakes) = fetcher(&v, v.first, c);
    let (woke_tx, woke) = mpsc::channel::<()>();
    let woke_tx = Mutex::new(woke_tx);
    let (go, go_rx) = mpsc::channel::<()>();
    let go_rx = Mutex::new(go_rx);
    let holding = Arc::new(AtomicBool::new(true));
    let held = holding.clone();
    f.set_wake(Arc::new(move || {
        let _ = lock(&woke_tx).send(());
        // The first wake holds the only worker until the test lets go.
        if held.swap(false, Ordering::SeqCst) {
            let _ = lock(&go_rx).recv_timeout(Duration::from_secs(10));
        }
    }));
    f.begin(1, 1);
    woke.recv_timeout(Duration::from_secs(10))
        .expect("the first fetch ended");
    f.begin(2, 1);
    f.set_base(v.second);
    go.send(()).expect("the wake waits");
    let mut got = ended(&mut f, &woke, 2);
    got.sort_by_key(|g| g.first);
    assert_eq!(got[0].data.as_ref().unwrap().to_vec(), first_content(1));
    assert_eq!(
        got[1].data.as_ref().unwrap().to_vec(),
        first_content(2),
        "the second fetch read the base named after its begin"
    );
    assert!(!holding.load(Ordering::SeqCst));
}

#[test]
fn the_fetches_keep_no_more_data_gets_in_flight_than_the_cap() {
    let v = volume();
    *lock(&v.store.delay) = Duration::from_millis(30);
    let mut c = config();
    c.engine.max_read_gets = 3;
    let (mut f, wakes) = fetcher(&v, v.first, c);
    for block in 0..24 {
        f.begin(block * 2 + 10, 1);
    }
    let got = ended(&mut f, &wakes, 24);
    assert!(got.iter().all(|fetched| fetched.data.is_ok()));
    // Each fetch of one block is one ranged GET of a segment; with 24 of
    // them and each taking 30 ms, the cap is reached and not passed.
    assert_eq!(v.store.segment_gets_most.load(Ordering::SeqCst), 3);
}

#[test]
fn a_fetcher_dropped_while_its_fetches_wait_returns_at_once() {
    let v = volume();
    v.store.out_of_reach(true);
    let (mut f, _wakes) = fetcher(&v, v.first, config());
    for block in 0..8 {
        f.begin(block, 1);
    }
    std::thread::sleep(Duration::from_millis(50));
    let at = Instant::now();
    drop(f);
    assert!(at.elapsed() < Duration::from_secs(1));
    let gets = v.store.gets.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(
        v.store.gets.load(Ordering::SeqCst),
        gets,
        "a dropped fetcher went on trying"
    );
}

/// `Fetcher::connect` makes the clients on the fetcher's own runtime,
/// and the fetcher reads through them.
#[test]
fn a_fetcher_connected_on_its_runtime_reads_the_base() {
    let v = volume();
    let (store, refs) = (v.store.clone(), v.refs.clone());
    let mut f = Fetcher::connect(
        async move {
            // What the clients spawn (an HTTP client's connections) runs
            // on the fetcher's workers.
            let on = tokio::spawn(async { std::thread::current().name().map(String::from) })
                .await
                .unwrap();
            assert_eq!(on.as_deref(), Some("skyzfs-fetch"), "not on its runtime");
            (store as Arc<dyn ObjectStore>, refs)
        },
        v.id,
        config(),
    )
    .unwrap();
    let (tx, wakes) = mpsc::channel();
    let tx = Mutex::new(tx);
    f.set_base(v.first);
    f.set_wake(Arc::new(move || {
        let _ = lock(&tx).send(());
    }));
    f.begin(5, 1);
    assert_eq!(one(&mut f, &wakes).data.unwrap().to_vec(), first_content(5));
}

/// A segment of an encrypted volume that does not open (a frame that
/// fails its tag, a short or malformed one: `EngineError::Crypt`, M4.5e
/// step e3) ends the fetch as data that is not valid, and is not tried
/// again: a tag that fails does not pass on a retry.
#[test]
fn a_segment_that_does_not_open_is_invalid_data_and_final() {
    use skyzfs_crypt::{AuthKind, CryptError};
    for error in [
        CryptError::Auth(AuthKind::Frame),
        CryptError::Short {
            asked: 0..4096,
            ends: 100,
        },
        CryptError::Frames("frame 3 of 9 bytes".into()),
    ] {
        assert_eq!(
            final_kind(&EngineError::Crypt(error)),
            Some(io::ErrorKind::InvalidData)
        );
    }
}
