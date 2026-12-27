//! The in-place store on real files: a round trip, and a real
//! `kill -9`.
//!
//! What the kill test shows rests on the device, and on nothing the
//! store does: the store reads and writes by direct I/O (decision D6),
//! so a write is acknowledged once the device has taken it (the
//! `pwrite` on the direct handle has returned), and a process that dies
//! takes nothing of it along. The test cuts no power, and the in-place
//! store promises nothing more than the volatile-cache disk at a power
//! cut (see `skyzfs_local::inplace`).
//!
//! **These tests need a temporary directory on a file system that
//! offers direct I/O with a unit of 4 KiB or less, and whose page cache
//! the kernel can drop and count for a file.** The in-place store's
//! start refuses a file system without such direct I/O, and it drops
//! the home image's cache and checks with `cachestat` that none of it
//! is left, and refuses otherwise, by design: on tmpfs the pages are
//! the file and cannot be dropped, and through an overlay the count
//! sees none. Where the temporary directory is on such a file system,
//! each test is skipped and says why on standard error (`--nocapture`
//! shows it); set `TMPDIR` to run it.
//! Where the variable `CI` is set, as GitHub sets it on every runner, a
//! skip is a failure instead: a run there is expected to test, and a
//! skip reads as a pass.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use skyzfs_blk::{Base, BlockTarget, Buf, Completion, Op, Request, RequestId};
use skyzfs_local::fs::FsDir;
use skyzfs_local::inplace::{
    create, lock, InPlace, IoMode, OpenError, OpenOptions, Opened, VolumeConfig,
};
use skyzfs_local::store::HOME_NAME;
use skyzfs_local::volume::system_write_unit;

const BLOCK: u64 = 4096;
const TIMEOUT: Duration = Duration::from_secs(60);

/// The seed of the kill test's moments, to repeat a run.
const KILL_SEED: &str = "SKYZFS_KILL_SEED";

type OnFiles = InPlace<FsDir>;

fn config() -> VolumeConfig {
    VolumeConfig {
        volume: *b"in place on disk",
        size_mib: 16,
        base: Base::Empty,
        write_unit: system_write_unit(),
    }
}

/// The directory at `path`, whose files count their cached pages as
/// the daemon's do: the in-place store's start refuses without it, and
/// without direct I/O.
fn on_disk(path: &std::path::Path) -> Option<FsDir> {
    let usable =
        the_cache_can_be_dropped_and_counted(path).and_then(|()| direct_io_is_offered(path));
    if let Err(why) = usable {
        let why = format!(
            "{}: {why}; the in-place store refuses to start there by design. Set TMPDIR to \
             a directory whose file system's cache can be dropped and counted",
            path.display()
        );
        assert!(!on_ci(), "not skipped where CI is set: {why}");
        eprintln!("skipped: {why}");
        return None;
    }
    Some(
        FsDir::new(path)
            .unwrap()
            .with_cache_count(skyzfs_ublk_sys::cached_pages),
    )
}

/// Whether this is a CI run (see the module documentation).
fn on_ci() -> bool {
    std::env::var_os("CI").is_some_and(|v| !v.is_empty() && v != "false")
}

/// Whether the directory's file system can do what the in-place store's
/// start needs (see the module documentation), and if not, why not. A
/// count that fails other than as unsupported fails the test.
fn the_cache_can_be_dropped_and_counted(path: &std::path::Path) -> Result<(), String> {
    use std::os::unix::fs::FileExt;
    let probe = path.join("cache-probe");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .read(true)
        .write(true)
        .open(&probe)
        .unwrap();
    file.write_all_at(&[7u8; 64 << 10], 0).unwrap();
    file.sync_data().unwrap();
    let mut page = [0u8; 4096];
    file.read_exact_at(&mut page, 0).unwrap();
    let seen = skyzfs_ublk_sys::cached_pages(&file);
    rustix::fs::fadvise(&file, 0, None, rustix::fs::Advice::DontNeed).unwrap();
    let left = skyzfs_ublk_sys::cached_pages(&file);
    drop(file);
    std::fs::remove_file(&probe).unwrap();
    match (seen, left) {
        (Err(e), _) if e.kind() == std::io::ErrorKind::Unsupported => {
            Err("the kernel cannot count a file's cached pages (cachestat)".into())
        }
        (Err(e), _) | (Ok(_), Err(e)) => panic!("counting a file's cached pages failed: {e}"),
        (Ok(0), _) => Err("the count does not see a page just read (an overlay?)".into()),
        (Ok(_), Ok(0)) => Ok(()),
        (Ok(_), Ok(n)) => Err(format!("{n} pages stay cached after a drop (tmpfs?)")),
    }
}

/// Whether the directory's file system offers direct I/O with a unit of
/// 4 KiB or less, as the in-place store's start asks, and if not, why
/// not.
fn direct_io_is_offered(path: &std::path::Path) -> Result<(), String> {
    use skyzfs_local::io::{Dir, File};
    let dir = FsDir::new(path).unwrap();
    let probe = dir.create("direct-probe").unwrap();
    let align = probe.direct_align();
    drop(probe);
    std::fs::remove_file(path.join("direct-probe")).unwrap();
    match align {
        Ok(align) if align.offset > 0 && BLOCK.is_multiple_of(u64::from(align.offset)) => Ok(()),
        Ok(align) => Err(format!(
            "its unit for direct I/O is {} bytes, above 4 KiB",
            align.offset
        )),
        Err(e) => Err(format!("it offers no direct I/O ({e})")),
    }
}

/// The open under the lock, then the start, with `io`.
fn start_io(dir: &FsDir, io: IoMode) -> Result<OnFiles, OpenError> {
    let options = OpenOptions {
        io,
        ..OpenOptions::default()
    };
    let opened = Opened::open(dir.clone(), lock(dir)?, options).map_err(|(e, _)| e)?;
    Ok(opened.start(None).expect("the in-place store"))
}

/// The open under the lock, then the start.
fn start(dir: &FsDir) -> Result<OnFiles, OpenError> {
    start_io(dir, IoMode::default())
}

/// Submit one request and wait for it.
fn run(store: &mut OnFiles, op: Op) -> Completion {
    store
        .submit(Request {
            id: RequestId(0),
            op,
        })
        .unwrap();
    let mut done = Vec::new();
    assert_eq!(store.wait(&mut done, TIMEOUT), 1, "no completion in time");
    done.pop().unwrap()
}

fn write(store: &mut OnFiles, block: u64, data: Buf) {
    let done = run(
        store,
        Op::Write {
            offset: block * BLOCK,
            data,
        },
    );
    assert_eq!(done.result, Ok(()));
}

fn read(store: &mut OnFiles, block: u64, count: usize) -> Buf {
    let done = run(
        store,
        Op::Read {
            offset: block * BLOCK,
            buf: Buf::filled(count, 0xEE),
        },
    );
    assert_eq!(done.result, Ok(()));
    done.buf.unwrap()
}

fn flush(store: &mut OnFiles) {
    assert_eq!(run(store, Op::Flush).result, Ok(()));
}

/// Real files, round trip: a write, a write-zeroes and a discard, a
/// flush on the file's helper thread, and a start again, which reads
/// the same.
#[test]
fn the_in_place_store_round_trips_on_real_files() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(dir) = on_disk(tmp.path()) else {
        return;
    };
    create(&dir, &config()).unwrap();
    let mut store = start(&dir).unwrap();
    write(&mut store, 0, Buf::filled(4, 0x11));
    assert_eq!(
        run(
            &mut store,
            Op::WriteZeroes {
                offset: BLOCK,
                len: BLOCK,
            }
        )
        .result,
        Ok(())
    );
    assert_eq!(
        run(
            &mut store,
            Op::Discard {
                offset: 3 * BLOCK,
                len: BLOCK,
            }
        )
        .result,
        Ok(())
    );
    flush(&mut store);
    assert!(store.counts().syncs >= 2, "the flush synced");
    let expect = |got: &[u8]| {
        assert_eq!(&got[..BLOCK as usize], &[0x11; BLOCK as usize][..]);
        assert_eq!(
            &got[BLOCK as usize..2 * BLOCK as usize],
            &[0; BLOCK as usize][..]
        );
        assert_eq!(
            &got[2 * BLOCK as usize..3 * BLOCK as usize],
            &[0x11; BLOCK as usize][..]
        );
        // A discarded block keeps its content (rule R6 allows it).
        assert_eq!(&got[3 * BLOCK as usize..], &[0x11; BLOCK as usize][..]);
    };
    expect(&read(&mut store, 0, 4));
    drop(store);
    let mut store = start(&dir).unwrap();
    expect(&read(&mut store, 0, 4));
}

/// Direct I/O on real files, on four threads and on the default eight,
/// and with the image written with zeros at its creation
/// (`create_zero_filled`).
/// Sixty-four writes of two blocks each go out together, then a flush,
/// and every block reads back, through a start on four threads and
/// through one with the default.
#[test]
fn direct_io_on_threads_round_trips_on_real_files() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(dir) = on_disk(tmp.path()) else {
        return;
    };
    skyzfs_local::inplace::create_zero_filled(&dir, &config()).unwrap();
    let io = IoMode::with_threads(4).unwrap();
    let mut store = start_io(&dir, io).unwrap();
    let pattern = |n: u64| (n as u8).wrapping_mul(37) | 1;
    for n in 0..64u64 {
        store
            .submit(Request {
                id: RequestId(n),
                op: Op::Write {
                    offset: n * 2 * BLOCK,
                    data: Buf::filled(2, pattern(n)),
                },
            })
            .unwrap();
    }
    let mut done = Vec::new();
    while done.len() < 64 {
        store.wait(&mut done, TIMEOUT);
    }
    assert!(done.iter().all(|c| c.result == Ok(())), "{done:?}");
    flush(&mut store);
    let check = |store: &mut OnFiles| {
        for n in 0..64u64 {
            let got = read(store, n * 2, 2);
            assert!(got.iter().all(|b| *b == pattern(n)), "blocks {}..", n * 2);
        }
    };
    check(&mut store);
    drop(store);
    check(&mut start_io(&dir, io).unwrap());
    check(&mut start(&dir).unwrap());
}

/// Every start serves where the image begins with blocks never
/// written, as a pool's label does (8 KiB that nothing wrote, then the
/// boot block). A read of such a block is answered at once while the
/// kernel's read-ahead of the blocks after it is still under I/O, and a
/// drop leaves pages under I/O; a start that read a block just before
/// its drop could find them still there and refuse. The image's cache
/// is dropped before each start, as after a boot: otherwise what one
/// start leaves in the cache would answer the next one's reads without
/// a read-ahead, and a read before the drop would go unnoticed.
#[test]
fn every_start_serves_where_the_image_begins_with_a_hole() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(dir) = on_disk(tmp.path()) else {
        return;
    };
    create(&dir, &config()).unwrap();
    let mut store = start(&dir).unwrap();
    write(&mut store, 2, Buf::filled(2, 0x22));
    flush(&mut store);
    drop(store);
    let home = std::fs::File::open(tmp.path().join(HOME_NAME)).unwrap();
    for n in 0..200 {
        rustix::fs::fadvise(&home, 0, None, rustix::fs::Advice::DontNeed).unwrap();
        let options = OpenOptions::default();
        let opened = Opened::open(dir.clone(), lock(&dir).unwrap(), options)
            .map_err(|(e, _)| e)
            .unwrap();
        if let Err(e) = opened.start(None) {
            panic!("start {n} refused: {e}");
        }
    }
}

const CHILD_DIR: &str = "SKYZFS_INPLACE_KILL_TEST_DIR";
const CHILD_FROM: &str = "SKYZFS_INPLACE_KILL_TEST_FROM";
/// The blocks the kill test writes to.
const KILL_BLOCKS: u64 = 64;

/// What write number `n` of the kill test does: where, how long, and
/// what every block of it holds (its number, over and over).
fn kill_write(n: u64) -> (u64, usize, Buf) {
    let z = n.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 20;
    let count = 1 + (z % 4) as usize;
    let block = (z >> 8) % (KILL_BLOCKS - count as u64 + 1);
    let mut data = Buf::zeroed(count);
    for word in data.chunks_mut(8) {
        word.copy_from_slice(&n.to_le_bytes());
    }
    (block, count, data)
}

/// Not a test of its own: the child of
/// `acknowledged_writes_survive_kill_9_in_place`. Serves a writer and
/// reports every acknowledgement and every completed flush, until it
/// is killed.
#[test]
fn inplace_kill_test_child() {
    let Some(path) = std::env::var_os(CHILD_DIR) else {
        return;
    };
    let from: u64 = std::env::var(CHILD_FROM).unwrap().parse().unwrap();
    let Some(dir) = on_disk(std::path::Path::new(&path)) else {
        return;
    };
    let mut store = start(&dir).unwrap();
    // The reports go to standard error, which the test harness does not
    // write to.
    let stderr = std::io::stderr();
    let say = |line: String| {
        let mut out = stderr.lock();
        out.write_all(line.as_bytes()).unwrap();
        out.flush().unwrap();
    };
    say("open\n".to_string());
    for n in from..u64::MAX {
        let (block, _, data) = kill_write(n);
        write(&mut store, block, data);
        say(format!("ack {n}\n"));
        if n % 37 == 0 {
            flush(&mut store);
            say(format!("flushed {n}\n"));
        }
    }
}

/// Process kill, for real (rule R9), and the lock with it: a child
/// process serves a writer from the in-place store and reports each
/// acknowledged write;
/// the parent kills it with SIGKILL at a moment drawn from a printed
/// seed, starts the store, and finds in every block the last write
/// that was acknowledged for it, or the one write that was in flight
/// when the child died.
///
/// This rests on the device (see the top of this file). The write in
/// flight may be there in part: the in-place store
/// writes its blocks straight to the file, and a process killed in the
/// middle of a `pwrite` of several blocks leaves the blocks it had
/// copied. Each block is whole: the kernel copies a page at a time and
/// looks for a fatal signal only between pages.
#[test]
fn acknowledged_writes_survive_kill_9_in_place() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(dir) = on_disk(tmp.path()) else {
        return;
    };
    create(&dir, &config()).unwrap();
    let exe = std::env::current_exe().unwrap();
    let mut held = vec![None::<u64>; KILL_BLOCKS as usize];
    let mut next = 1u64;
    let seed = match std::env::var(KILL_SEED) {
        Ok(seed) if !seed.is_empty() => seed.parse().unwrap(),
        _ => std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos() as u64,
    };
    println!("kill moments from seed {seed}: set {KILL_SEED}={seed} to repeat them");
    let mut moment = seed | 1;
    for round in 0..6 {
        let mut child = Command::new(&exe)
            .args([
                "--exact",
                "inplace_kill_test_child",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD_DIR, tmp.path())
            .env(CHILD_FROM, next.to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        moment = moment
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let kill_after = (moment >> 33) % 2000;
        let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
        let mut acked = None;
        let mut note = |line: &str| {
            if let Some(Ok(n)) = line.strip_prefix("ack ").map(str::parse::<u64>) {
                acked = Some(n);
            }
        };
        let deadline = Instant::now() + TIMEOUT;
        loop {
            match lines.next() {
                Some(Ok(line)) if line == "open" => break,
                Some(Ok(_)) => {}
                _ => panic!("round {round}: the child ended before it had opened the store"),
            }
            assert!(
                Instant::now() < deadline,
                "round {round}: the child did not open the store"
            );
        }
        // The in-place store holds the volume's lock.
        assert!(
            matches!(lock(&dir), Err(OpenError::Locked)),
            "round {round}: the volume was unlocked under a live instance"
        );
        for seen in 0..kill_after {
            assert!(
                Instant::now() < deadline,
                "round {round}: the child reported {seen} times in {TIMEOUT:?}, not {kill_after}"
            );
            match lines.next() {
                Some(Ok(line)) => note(&line),
                _ => panic!(
                    "round {round}: the child's reports ended after {seen}, before the kill at {kill_after}"
                ),
            }
        }
        child.kill().unwrap();
        for line in lines.map_while(Result::ok) {
            note(&line);
        }
        child.wait().unwrap();
        let acked = acked.unwrap_or(next - 1);
        assert!(
            acked + 1 >= next,
            "round {round}: acknowledged {acked}, started at {next}"
        );
        for n in next..=acked {
            let (block, count, _) = kill_write(n);
            for b in block..block + count as u64 {
                held[b as usize] = Some(n);
            }
        }
        let pending = acked + 1;
        let (pending_block, pending_count, _) = kill_write(pending);

        let mut store = start(&dir).unwrap();
        let got = read(&mut store, 0, KILL_BLOCKS as usize);
        for (b, block) in got.chunks(BLOCK as usize).enumerate() {
            let mut first = [0u8; 8];
            first.copy_from_slice(&block[..8]);
            let n = u64::from_le_bytes(first);
            assert!(
                block.chunks(8).all(|word| word == first),
                "round {round}: block {b} is torn"
            );
            let in_pending =
                (pending_block..pending_block + pending_count as u64).contains(&(b as u64));
            if in_pending && n == pending {
                held[b] = Some(pending);
            } else {
                assert_eq!(
                    n,
                    held[b].unwrap_or(0),
                    "round {round}: block {b} holds write {n}, acknowledged was {:?}",
                    held[b]
                );
            }
        }
        drop(store);
        next = pending + 1;
    }
}

// Ported from the log store's tests on real files (`store_real.rs`),
// when the log store was removed (M1.3t).

/// Offsets beyond 32 bits on real files: a volume of 5 GiB takes writes
/// above 4 GiB and at its last block, the same offsets modulo 4 GiB are
/// not touched, all of it through a start again, and the image stays
/// sparse. (Stands in for `store_real.rs::a_volume_above_four_gib_on_real_files`.)
#[test]
fn a_volume_above_four_gib_on_real_files() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(dir) = on_disk(tmp.path()) else {
        return;
    };
    let size: u64 = 5 << 30;
    create(
        &dir,
        &VolumeConfig {
            size_mib: size >> 20,
            ..config()
        },
    )
    .unwrap();
    let four = (4u64 << 30) / BLOCK;
    let last = size / BLOCK - 1;
    let mut store = start(&dir).unwrap();
    write(&mut store, four + 7, Buf::filled(1, 0x47));
    write(&mut store, last, Buf::filled(1, 0x4F));
    let check = |store: &mut OnFiles| {
        assert!(read(store, four + 7, 1).iter().all(|b| *b == 0x47));
        assert!(read(store, last, 1).iter().all(|b| *b == 0x4F));
        assert!(read(store, 7, 1).iter().all(|b| *b == 0), "an alias");
        assert!(
            read(store, last - four, 1).iter().all(|b| *b == 0),
            "an alias"
        );
    };
    check(&mut store);
    flush(&mut store);
    drop(store);
    check(&mut start(&dir).unwrap());
    use std::os::unix::fs::MetadataExt;
    let home = std::fs::metadata(tmp.path().join(HOME_NAME)).unwrap();
    assert_eq!(home.len(), size);
    assert!(home.blocks() * 512 < 1 << 30, "{} blocks", home.blocks());
}

/// A directory, and a file nobody may open, beside the volume's files
/// do not refuse an open: the open reads only its own files. (Stands
/// in for `store_real.rs::a_stranger_in_the_directory_does_not_refuse_an_open`.)
#[test]
fn a_stranger_in_the_directory_does_not_refuse_an_open() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let Some(dir) = on_disk(tmp.path()) else {
        return;
    };
    create(&dir, &config()).unwrap();
    let mut store = start(&dir).unwrap();
    write(&mut store, 5, Buf::filled(1, 0x55));
    flush(&mut store);
    drop(store);
    std::fs::create_dir(tmp.path().join("notes")).unwrap();
    let closed = tmp.path().join("closed");
    std::fs::write(&closed, b"not the volume's").unwrap();
    std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o000)).unwrap();
    let mut store = start(&dir).unwrap();
    assert!(read(&mut store, 5, 1).iter().all(|b| *b == 0x55));
}

/// Every file of the directory and what it holds.
fn snapshot(path: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<_> = std::fs::read_dir(path)
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| entry.file_type().unwrap().is_file())
        .map(|entry| {
            let name = entry.file_name().into_string().unwrap();
            (name, std::fs::read(entry.path()).unwrap())
        })
        .collect();
    files.sort();
    files
}

/// A second instance on real files is refused while the first lives,
/// by the lock and by a create over the volume, and neither refusal
/// changes a byte of the directory; the first serves on, and a start
/// after it finds what it wrote. (Stands in for
/// `store_real.rs::a_second_instance_is_refused_on_real_files`.)
#[test]
fn a_second_instance_is_refused_on_real_files() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(dir) = on_disk(tmp.path()) else {
        return;
    };
    create(&dir, &config()).unwrap();
    let mut store = start(&dir).unwrap();
    write(&mut store, 4, Buf::filled(1, 0x44));
    flush(&mut store);
    let before = snapshot(tmp.path());
    assert!(matches!(lock(&dir), Err(OpenError::Locked)));
    assert!(matches!(create(&dir, &config()), Err(OpenError::Locked)));
    assert!(
        snapshot(tmp.path()) == before,
        "a refusal changed the directory"
    );
    write(&mut store, 5, Buf::filled(1, 0x55));
    flush(&mut store);
    drop(store);
    let mut store = start(&dir).unwrap();
    assert!(read(&mut store, 4, 1).iter().all(|b| *b == 0x44));
    assert!(read(&mut store, 5, 1).iter().all(|b| *b == 0x55));
}

/// A share of the volume's lock, taken from the open as the daemon
/// takes it, holds the volume after the store has gone with a thread
/// that panicked, until the share is dropped. (Stands in for
/// `store_real.rs::a_share_of_the_stores_lock_outlives_the_store`.)
#[test]
fn a_share_of_the_lock_outlives_a_store_that_panicked() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(dir) = on_disk(tmp.path()) else {
        return;
    };
    create(&dir, &config()).unwrap();
    let opened = Opened::open(dir.clone(), lock(&dir).unwrap(), OpenOptions::default())
        .map_err(|(e, _)| e)
        .unwrap();
    let share = opened.share_lock();
    let store = opened.start(None).unwrap();
    let ended = std::thread::spawn(move || {
        let _store = store;
        panic!("the store's thread panics, as a test means it to");
    })
    .join();
    assert!(ended.is_err());
    assert!(matches!(lock(&dir), Err(OpenError::Locked)));
    drop(share);
    assert!(lock(&dir).is_ok());
}

/// Many reads in flight at once on four threads, of blocks flushed,
/// written and not flushed, and never written, each answered with its
/// own block, round after round, and again through a start with the
/// default threads. (Stands in for
/// `store_real.rs::a_served_store_with_four_readers_reads_on_real_files`.)
#[test]
fn many_reads_in_flight_on_four_threads_on_real_files() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(dir) = on_disk(tmp.path()) else {
        return;
    };
    create(&dir, &config()).unwrap();
    let io = IoMode::with_threads(4).unwrap();
    let mut store = start_io(&dir, io).unwrap();
    let byte = |block: u64| if block < 40 { block as u8 | 0x80 } else { 0 };
    for block in 0..20 {
        write(&mut store, block, Buf::filled(1, byte(block)));
    }
    flush(&mut store);
    for block in 20..40 {
        write(&mut store, block, Buf::filled(1, byte(block)));
    }
    let rounds = |store: &mut OnFiles| {
        for round in 0..4 {
            for block in 0..56u64 {
                store
                    .submit(Request {
                        id: RequestId(block),
                        op: Op::Read {
                            offset: block * BLOCK,
                            buf: Buf::filled(1, 0xEE),
                        },
                    })
                    .unwrap();
            }
            let mut done = Vec::new();
            let began = Instant::now();
            while done.len() < 56 {
                assert!(began.elapsed() < TIMEOUT, "round {round}: reads unanswered");
                store.wait(&mut done, TIMEOUT);
            }
            for completion in &done {
                let block = completion.id.0;
                assert_eq!(completion.result, Ok(()), "round {round}, block {block}");
                let buf = completion.buf.as_ref().unwrap();
                assert!(
                    buf.iter().all(|b| *b == byte(block)),
                    "round {round}, block {block}"
                );
            }
        }
    };
    rounds(&mut store);
    flush(&mut store);
    drop(store);
    rounds(&mut start(&dir).unwrap());
}

/// The owner's waker is called when a sync that a flush began ends on
/// the file's helper, with nothing else to wake it: the owner then
/// takes the flush without waiting on the store. (The simulated disk
/// calls no waker at a sync's end; the waker of the I/O threads is
/// held there, in `inplace::tests::ported`.)
#[test]
fn the_waker_is_called_when_a_sync_ends_on_real_files() {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;
    let tmp = tempfile::tempdir().unwrap();
    let Some(dir) = on_disk(tmp.path()) else {
        return;
    };
    create(&dir, &config()).unwrap();
    let wakes = Arc::new(AtomicU64::new(0));
    let waker = {
        let wakes = wakes.clone();
        skyzfs_local::store::Waker::new(move || {
            wakes.fetch_add(1, Ordering::SeqCst);
        })
    };
    let opened = Opened::open(dir.clone(), lock(&dir).unwrap(), OpenOptions::default())
        .map_err(|(e, _)| e)
        .unwrap();
    let mut store = opened.start(Some(waker)).unwrap();
    let until = |than: u64| {
        let began = Instant::now();
        while wakes.load(Ordering::SeqCst) <= than {
            if began.elapsed() > TIMEOUT {
                return false;
            }
            std::thread::yield_now();
        }
        true
    };
    write(&mut store, 4, Buf::filled(1, 0x44));
    // The write's own wake, which may come after its completion was
    // taken.
    assert!(until(0), "the write woke nobody");
    let before = wakes.load(Ordering::SeqCst);
    store
        .submit(Request {
            id: RequestId(9),
            op: Op::Flush,
        })
        .unwrap();
    assert!(until(before), "the end of the sync woke nobody");
    let mut done = Vec::new();
    while done.is_empty() {
        store.wait(&mut done, TIMEOUT);
    }
    assert_eq!(done[0].id, RequestId(9));
    assert_eq!(done[0].result, Ok(()));
}

/// The variables that tell `held_cut_kill_test_child` where the volume
/// and the region of its cut state are.
#[cfg(feature = "test-hooks")]
const CUT_CHILD_DIR: &str = "SKYZFS_CUT_CHILD_DIR";
#[cfg(feature = "test-hooks")]
const CUT_CHILD_REGION: &str = "SKYZFS_CUT_CHILD_REGION";

/// The boot of the held-cut tests.
#[cfg(feature = "test-hooks")]
const BOOT: [u8; 16] = *b"a boot on a disk";

/// Start on `dir` holding cuts, with their state in the mapped region
/// at `region`, in boot `boot`; `taken_over` says whether the device is
/// one this start took over.
#[cfg(feature = "test-hooks")]
fn start_holding(
    dir: &FsDir,
    region: &std::path::Path,
    boot: [u8; 16],
    taken_over: bool,
) -> OnFiles {
    use skyzfs_local::inplace::{CutRegion, HoldCuts};
    let options = OpenOptions {
        hold_cuts: Some(HoldCuts {
            region: CutRegion::Named(region.to_owned()),
            boot,
            bound: None,
            intent_region: None,
            intent_header_sync: false,
        }),
        ..OpenOptions::default()
    };
    let mut opened = Opened::open(dir.clone(), lock(dir).unwrap(), options)
        .map_err(|(e, _)| e)
        .unwrap();
    if taken_over {
        opened.device_taken_over();
    }
    opened.start(None).expect("the in-place store")
}

/// The uberblock write of group `txg` to label 0 of the tests' volume,
/// in the slot the group chooses, sealed as ZFS seals it.
#[cfg(feature = "test-hooks")]
fn uberblock_write(txg: u64) -> Op {
    use skyzfs_uberblock::{seal, ByteOrder, Labels, MAGIC, RING_SIZE};
    let ring = Labels::for_size(config().size_mib << 20)
        .rings()
        .next()
        .unwrap()
        .start;
    let offset = ring + (txg % (RING_SIZE / BLOCK)) * BLOCK;
    let mut data = Buf::filled(1, 0);
    let mut put = |at: usize, word: u64| data[at..at + 8].copy_from_slice(&word.to_le_bytes());
    put(0, MAGIC);
    put(8, 5000);
    put(16, txg);
    for n in 0..16 {
        put(40 + 8 * n, (txg * 10).rotate_left(n as u32) ^ 0x5a5a);
    }
    seal(&mut data, offset, ByteOrder::Little);
    Op::Write { offset, data }
}

/// A cut state of version 1, from before M2.4 named its state, is
/// refused for its version though its file is not of this version's
/// length (here two words shorter, as version 1's was than version
/// 2's): the start reads the old header before it makes the region
/// again, and says why it began a new state.
#[cfg(feature = "test-hooks")]
#[test]
fn a_cut_state_of_version_1_is_refused_for_its_version() {
    use skyzfs_local::inplace::CutsTakenUp;
    let tmp = tempfile::tempdir().unwrap();
    let Some(dir) = on_disk(tmp.path()) else {
        return;
    };
    create(&dir, &config()).unwrap();
    let run_dir = tempfile::tempdir().unwrap();
    let region = run_dir.path().join("cuts.state");
    drop(start_holding(&dir, &region, BOOT, false));
    let store = start_holding(&dir, &region, BOOT, true);
    assert_eq!(store.cuts_at_start(), Some(&CutsTakenUp::TakenUp));
    drop(store);
    // As version 1 would have left it: its version, two words shorter.
    let mut bytes = std::fs::read(&region).unwrap();
    bytes[8..16].copy_from_slice(&1u64.to_le_bytes());
    bytes.truncate(bytes.len() - 16);
    std::fs::write(&region, &bytes).unwrap();
    let store = start_holding(&dir, &region, BOOT, true);
    match store.cuts_at_start() {
        Some(CutsTakenUp::Begun(why)) => assert!(why.contains("version 1,"), "{why}"),
        other => panic!("{other:?}"),
    }
}

/// What the start says of a cut state's file whose length is not this
/// version's, for each kind of header (review of M2.4b-1, G4): it names
/// the version only where the file has the state's magic and a version
/// the start does not read, whatever the file's length; a file of a
/// version it reads (this one, 4, and 3 and 2, M2.4e) at a length that is not
/// that version's own, or of another magic, is "not there with the
/// volume's length". In each case it begins a new state, the file has
/// this version's full length again, and the start after takes that
/// state up. The defects, planted by hand: the guard on the versions
/// read taken out of the start's message, and the version read
/// whatever the magic.
#[cfg(feature = "test-hooks")]
#[test]
fn the_start_names_the_version_of_a_cut_state_only_where_it_is_another() {
    use skyzfs_local::inplace::CutsTakenUp;
    let tmp = tempfile::tempdir().unwrap();
    let Some(dir) = on_disk(tmp.path()) else {
        return;
    };
    create(&dir, &config()).unwrap();
    let run_dir = tempfile::tempdir().unwrap();
    let region = run_dir.path().join("cuts.state");
    drop(start_holding(&dir, &region, BOOT, false));
    let good = std::fs::read(&region).unwrap();
    let full = good.len();
    let with = |version: u64, len: usize| {
        let mut bytes = good.clone();
        bytes[8..16].copy_from_slice(&version.to_le_bytes());
        bytes.resize(len, 0);
        bytes
    };
    let mut other_magic = with(1, full - 16);
    other_magic[0] ^= 1;
    const ABSENT: &str = "the region was not there with the volume's length";
    // This version is 4, and the start reads 3 and 2 as well. A state of
    // version 3 is three words shorter than this version's (the note of
    // what an import read), and one of version 2 by the hole set's words
    // besides, so a file two words shorter than `full` is of no version's
    // length. (One of version 3 at `full` is not among the cases: a start
    // killed between lengthening it and storing its version leaves that,
    // and the next takes it up.)
    let cases: [(&str, Vec<u8>, &str); 12] = [
        (
            "version 1, of this version's length",
            with(1, full),
            "of version 1,",
        ),
        (
            "version 1, a byte longer",
            with(1, full + 1),
            "of version 1,",
        ),
        ("version 1, its header alone", with(1, 16), "of version 1,"),
        ("version 0", with(0, full - 16), "of version 0,"),
        ("version 5", with(5, full - 16), "of version 5,"),
        ("version 4, two words shorter", with(4, full - 16), ABSENT),
        ("version 4, a byte shorter", with(4, full - 1), ABSENT),
        ("version 3, two words shorter", with(3, full - 16), ABSENT),
        ("version 2, two words shorter", with(2, full - 16), ABSENT),
        ("another magic", other_magic, ABSENT),
        ("the magic alone", with(1, 8), ABSENT),
        ("empty", Vec::new(), ABSENT),
    ];
    for (name, bytes, says) in cases {
        std::fs::write(&region, &bytes).unwrap();
        let store = start_holding(&dir, &region, BOOT, true);
        match store.cuts_at_start() {
            Some(CutsTakenUp::Begun(why)) => assert!(why.contains(says), "{name}: {why}"),
            other => panic!("{name}: {other:?}"),
        }
        drop(store);
        assert_eq!(
            std::fs::metadata(&region).unwrap().len() as usize,
            full,
            "{name}"
        );
        let after = start_holding(&dir, &region, BOOT, true);
        assert_eq!(after.cuts_at_start(), Some(&CutsTakenUp::TakenUp), "{name}");
    }
}

/// Not a test of its own: the child of
/// `a_held_cut_outlives_kill_9_in_its_mapped_region`. Writes block 5,
/// cuts group 7, writes block 5 again, which copies it for the cut,
/// says so, and waits to be killed.
#[cfg(feature = "test-hooks")]
#[test]
fn held_cut_kill_test_child() {
    let (Some(path), Some(region)) = (
        std::env::var_os(CUT_CHILD_DIR),
        std::env::var_os(CUT_CHILD_REGION),
    ) else {
        return;
    };
    let Some(dir) = on_disk(std::path::Path::new(&path)) else {
        return;
    };
    let mut store = start_holding(&dir, std::path::Path::new(&region), BOOT, false);
    write(&mut store, 5, Buf::filled(1, 0x55));
    assert_eq!(run(&mut store, uberblock_write(7)).result, Ok(()));
    flush(&mut store);
    let held: Vec<u64> = store.held_cuts().iter().map(|c| c.state.txg).collect();
    assert_eq!(held, [7]);
    write(&mut store, 5, Buf::filled(1, 0x66));
    assert!(store.cut_figures().copied > 0);
    let mut out = std::io::stderr().lock();
    out.write_all(b"ready\n").unwrap();
    out.flush().unwrap();
    drop(out);
    loop {
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Held cuts outlive a real `kill -9` (M2.2b): a child process holds a
/// cut whose block 5 it has overwritten, so the cut reads it from its
/// copy, and is killed. The next start, in the same boot and on the
/// device taken over, takes the state up from the mapped region and
/// reads the cut as it was, and the volume as it is; a start in another
/// boot begins a new state and says why.
#[cfg(feature = "test-hooks")]
#[test]
fn a_held_cut_outlives_kill_9_in_its_mapped_region() {
    use skyzfs_local::inplace::CutsTakenUp;
    let tmp = tempfile::tempdir().unwrap();
    let Some(dir) = on_disk(tmp.path()) else {
        return;
    };
    create(&dir, &config()).unwrap();
    let run_dir = tempfile::tempdir().unwrap();
    let region = run_dir.path().join("cuts.state");
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "held_cut_kill_test_child",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CUT_CHILD_DIR, tmp.path())
        .env(CUT_CHILD_REGION, &region)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stderr.take().unwrap()).lines();
    let ready = lines.find_map(|line| (line.ok()? == "ready").then_some(()));
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(ready.is_some(), "the child never held its cut");

    let mut store = start_holding(&dir, &region, BOOT, true);
    assert_eq!(store.cuts_at_start(), Some(&CutsTakenUp::TakenUp));
    let held: Vec<(u64, u64)> = store
        .held_cuts()
        .iter()
        .map(|c| (c.number, c.state.txg))
        .collect();
    assert_eq!(held, [(1, 7)]);
    let mut buf = Buf::filled(1, 0xEE);
    assert!(store.read_cut(1, 5, &mut buf).unwrap());
    assert_eq!(buf.to_vec(), vec![0x55; BLOCK as usize]);
    assert_eq!(read(&mut store, 5, 1).to_vec(), vec![0x66; BLOCK as usize]);
    drop(store);

    let mut another = BOOT;
    another[0] ^= 1;
    let store = start_holding(&dir, &region, another, true);
    match store.cuts_at_start() {
        Some(CutsTakenUp::Begun(why)) => assert!(why.contains("another boot"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert!(store.held_cuts().is_empty());
}

// From the review of #120 (M2.4d), G3 there.

/// On real files the header's sync runs on the map's file's helper
/// thread, and its end calls the owner's waker with no request in
/// flight: the owner's next poll then finds the sync ended and counts
/// it. This is what the daemon's queue relies on (its thread sleeps
/// until woken), and the simulated disk calls no waker at a sync's end.
/// A second release-like header (a naming is not possible here) is not
/// made: one release, one sync, one wake.
#[cfg(feature = "test-hooks")]
#[test]
fn the_end_of_a_header_sync_wakes_the_owner_on_real_files() {
    use skyzfs_local::inplace::{CutPhase, CutRegion, HoldCuts};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;
    let tmp = tempfile::tempdir().unwrap();
    let Some(dir) = on_disk(tmp.path()) else {
        eprintln!("the_end_of_a_header_sync_wakes_the_owner_on_real_files: SKIPPED, no file system that keeps a sync here");
        return;
    };
    create(&dir, &config()).unwrap();
    let run_dir = tempfile::tempdir().unwrap();
    let region = run_dir.path().join("cuts.state");
    let wakes = Arc::new(AtomicU64::new(0));
    let waker = {
        let wakes = wakes.clone();
        skyzfs_local::store::Waker::new(move || {
            wakes.fetch_add(1, Ordering::SeqCst);
        })
    };
    let options = OpenOptions {
        hold_cuts: Some(HoldCuts {
            region: CutRegion::Named(region.clone()),
            boot: BOOT,
            bound: None,
            intent_region: None,
            intent_header_sync: true,
        }),
        ..OpenOptions::default()
    };
    let opened = Opened::open(dir.clone(), lock(&dir).unwrap(), options)
        .map_err(|(e, _)| e)
        .unwrap();
    let mut store = opened.start(Some(waker)).expect("the in-place store");
    write(&mut store, 5, Buf::filled(1, 0x55));
    assert_eq!(run(&mut store, uberblock_write(7)).result, Ok(()));
    flush(&mut store);
    let held: Vec<(u64, CutPhase)> = store
        .held_cuts()
        .iter()
        .map(|c| (c.number, c.phase))
        .collect();
    assert_eq!(held, [(1, CutPhase::Uploading)]);
    // Everything before the release has ended; wakes that are still on
    // their way are let through.
    std::thread::sleep(Duration::from_millis(200));
    let figures = store.intent_figures().expect("an intent map");
    assert!(figures.header_sync);
    assert_eq!(figures.header_syncs.count, 0);
    let before = wakes.load(Ordering::SeqCst);
    assert!(store.release_cut(1));
    let began = Instant::now();
    while wakes.load(Ordering::SeqCst) <= before {
        assert!(
            began.elapsed() < TIMEOUT,
            "the end of the header's sync woke nobody"
        );
        std::thread::yield_now();
    }
    let mut done = Vec::new();
    assert_eq!(store.poll(&mut done), 0);
    let after = store.intent_figures().expect("an intent map");
    assert_eq!(after.header_syncs.count, 1);
    assert_eq!(after.syncs, figures.syncs);
    assert!(!store.is_failed());
}
