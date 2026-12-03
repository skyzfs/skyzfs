//! A `cache` volume served by the in-place store with the fetcher under
//! it, on a simulated disk and an object store in memory (M3.1b, the
//! lead's (a): a test serves one; the rig comes with M3.2's clone).
//!
//! An absent block reads the base commit's content, and not the head's;
//! a read waits while storage is out of reach and is answered when it
//! returns, while reads and writes of present blocks go on; and a base
//! whose commit fails its hash check fails the reads of absent blocks,
//! with no retry, and not the volume (the lead's acceptance line: failed
//! authentication is a fetch error that is not tried again, and the
//! volume goes on).

use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use skynbd_engine::{keys, Engine, EngineConfig};
use skynbd_format::CommitKind;
use skynbd_refs::{MemoryRefStore, RefStore};
use skynbd_store::{MemoryStore, ObjectStore, StoreError};
use skynbd_types::{CommitHash, VolumeId};
use skyzfs_blk::{Base, BlockTarget, Buf, Completion, Op, Request, RequestId, BLOCK_USIZE};
use skyzfs_fetch::{FetchConfig, Fetcher};
use skyzfs_local::inplace::{create_cache, lock, InPlace, OpenOptions, Opened, VolumeConfig};
use skyzfs_local::sim::SimDisk;

const KIB: u64 = 1024;
const BLOCK: u64 = 4096;
const MIB: u64 = 1024 * KIB;

/// An object store in memory that can be put out of reach.
struct Reach {
    inner: MemoryStore,
    out: AtomicBool,
    gets: AtomicU64,
}

impl Reach {
    fn check(&self) -> skynbd_store::Result<()> {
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
        self.check()?;
        self.inner.put(key, data).await
    }
    async fn get(&self, key: &str, range: Option<Range<u64>>) -> skynbd_store::Result<Bytes> {
        self.gets.fetch_add(1, Ordering::SeqCst);
        self.check()?;
        self.inner.get(key, range).await
    }
    async fn exists(&self, key: &str) -> skynbd_store::Result<bool> {
        self.check()?;
        self.inner.exists(key).await
    }
    async fn list(&self, prefix: &str) -> skynbd_store::Result<Vec<String>> {
        self.check()?;
        self.inner.list(prefix).await
    }
    async fn delete(&self, key: &str) -> skynbd_store::Result<()> {
        self.check()?;
        self.inner.delete(key).await
    }
}

/// The base's content of block `block` in the first commit.
fn first_of(block: u64) -> Vec<u8> {
    vec![(block % 250) as u8 + 1; BLOCK_USIZE]
}

/// A volume of 2 MiB in object storage: the first commit writes every
/// block with [`first_of`], the second, the head, writes 0xee over the
/// first 64 blocks.
struct Remote {
    store: Arc<Reach>,
    refs: Arc<dyn RefStore>,
    id: VolumeId,
    first: CommitHash,
}

fn remote() -> Remote {
    let store = Arc::new(Reach {
        inner: MemoryStore::new(),
        out: AtomicBool::new(false),
        gets: AtomicU64::new(0),
    });
    let refs: Arc<dyn RefStore> = Arc::new(MemoryRefStore::new());
    let id = VolumeId(ulid::Ulid::from(7u128));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a runtime");
    let first = runtime.block_on(async {
        let cfg = EngineConfig {
            shard_bytes: 256 * KIB,
            ..EngineConfig::default()
        };
        let mut e = Engine::create_volume(
            store.clone() as Arc<dyn ObjectStore>,
            refs.clone(),
            id,
            2 * MIB,
            cfg,
        )
        .await
        .expect("created");
        for block in 0..2 * MIB / BLOCK {
            e.write(block * BLOCK, &first_of(block)).expect("written");
        }
        let first = e.commit(CommitKind::Flush).await.expect("committed");
        e.write(0, &vec![0xee; 64 * BLOCK_USIZE]).expect("written");
        e.commit(CommitKind::Flush).await.expect("committed");
        first
    });
    Remote {
        store,
        refs,
        id,
        first,
    }
}

/// A `cache` volume on a simulated disk whose base is `remote`'s first
/// commit, started with a fetcher of it.
fn serve(remote: &Remote) -> InPlace<SimDisk> {
    let disk = SimDisk::new(3);
    disk.set_write_unit(4096);
    disk.set_page_size(4096);
    disk.set_block_size(Some(4096));
    let config = VolumeConfig {
        volume: *b"served from base",
        size_mib: 2,
        base: Base::Empty,
        write_unit: 4096,
    };
    create_cache(&disk, &config, remote.first).expect("a cache volume");
    let mut opened = Opened::open(
        disk.clone(),
        lock(&disk).expect("locks"),
        OpenOptions {
            read_ahead: Some(64 * KIB),
            ..OpenOptions::default()
        },
    )
    .map_err(|(e, _)| e)
    .expect("opens");
    let fetcher = Fetcher::new(
        remote.store.clone() as Arc<dyn ObjectStore>,
        remote.refs.clone(),
        remote.id,
        FetchConfig {
            first_wait: Duration::from_millis(5),
            last_wait: Duration::from_millis(40),
            ..FetchConfig::default()
        },
    )
    .expect("a fetcher");
    opened.serve_cache(Box::new(fetcher), *b"the test's boot.");
    opened.start(None).expect("starts")
}

fn submit(store: &mut InPlace<SimDisk>, id: u64, op: Op) {
    store
        .submit(Request {
            id: RequestId(id),
            op,
        })
        .expect("submitted");
}

fn read(block: u64) -> Op {
    Op::Read {
        offset: block * BLOCK,
        buf: Buf::zeroed(1),
    }
}

/// Wait up to 10 s for request `id`.
fn done(store: &mut InPlace<SimDisk>, all: &mut Vec<Completion>, id: u64) -> Completion {
    let began = Instant::now();
    loop {
        if let Some(at) = all.iter().position(|c| c.id.0 == id) {
            return all.remove(at);
        }
        assert!(began.elapsed() < Duration::from_secs(10), "request {id}");
        store.wait(all, Duration::from_millis(10));
    }
}

fn content(c: Completion) -> Vec<u8> {
    c.result.expect("read");
    c.buf.expect("a buffer").to_vec()
}

#[test]
fn an_absent_block_reads_the_base_commit_and_a_write_reads_back() {
    let remote = remote();
    let mut store = serve(&remote);
    let mut all = Vec::new();
    submit(&mut store, 1, read(3));
    assert_eq!(
        content(done(&mut store, &mut all, 1)),
        first_of(3),
        "not the head's 0xee"
    );
    submit(&mut store, 2, read(300));
    assert_eq!(content(done(&mut store, &mut all, 2)), first_of(300));
    submit(
        &mut store,
        3,
        Op::Write {
            offset: 4 * BLOCK,
            data: Buf::filled(1, 0x42),
        },
    );
    done(&mut store, &mut all, 3).result.expect("written");
    submit(&mut store, 4, read(4));
    assert_eq!(
        content(done(&mut store, &mut all, 4)),
        vec![0x42; BLOCK_USIZE]
    );
    assert!(!store.is_failed());
}

#[test]
fn a_read_waits_while_storage_is_out_of_reach_and_present_blocks_go_on() {
    let remote = remote();
    let mut store = serve(&remote);
    let mut all = Vec::new();
    submit(&mut store, 1, read(0));
    assert_eq!(content(done(&mut store, &mut all, 1)), first_of(0));
    remote.store.out.store(true, Ordering::SeqCst);
    submit(&mut store, 2, read(400));
    submit(&mut store, 3, read(1));
    assert_eq!(
        content(done(&mut store, &mut all, 3)),
        first_of(1),
        "present"
    );
    let began = Instant::now();
    while began.elapsed() < Duration::from_millis(300) {
        store.wait(&mut all, Duration::from_millis(10));
    }
    assert!(
        all.iter().all(|c| c.id.0 != 2),
        "answered while out of reach"
    );
    remote.store.out.store(false, Ordering::SeqCst);
    assert_eq!(content(done(&mut store, &mut all, 2)), first_of(400));
    assert!(!store.is_failed());
}

#[test]
fn a_base_that_fails_its_hash_check_fails_the_reads_and_not_the_volume() {
    let remote = remote();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a runtime");
    runtime.block_on(async {
        // Another commit's bytes under the base's name: they decode, and
        // only the hash tells.
        let commits = remote
            .store
            .inner
            .list(&format!("{}commit/", keys::volume_prefix(remote.id)))
            .await
            .expect("lists");
        let base = keys::commit(remote.id, &remote.first);
        let other = commits.iter().find(|k| **k != base).expect("the head's");
        let bytes = remote.store.inner.get(other, None).await.expect("reads");
        remote.store.inner.put(&base, bytes).await.expect("writes");
    });
    let mut store = serve(&remote);
    let mut all = Vec::new();
    submit(
        &mut store,
        1,
        Op::Write {
            offset: 0,
            data: Buf::filled(1, 0x11),
        },
    );
    done(&mut store, &mut all, 1).result.expect("written");
    submit(&mut store, 2, read(200));
    assert!(done(&mut store, &mut all, 2).result.is_err());
    let gets = remote.store.gets.load(Ordering::SeqCst);
    // The volume goes on: a present block reads, and a write lands.
    submit(&mut store, 3, read(0));
    assert_eq!(
        content(done(&mut store, &mut all, 3)),
        vec![0x11; BLOCK_USIZE]
    );
    assert!(!store.is_failed());
    // Not tried again: no GET since, though time has passed.
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(remote.store.gets.load(Ordering::SeqCst), gets);
}
