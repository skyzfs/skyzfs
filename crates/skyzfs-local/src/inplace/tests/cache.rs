//! A `cache` volume on the store (M3 notes N1 and N2; work package
//! M3.1a): reads that wait for a fetch and nothing behind them, fills
//! that never go over a write, a failed fetch, the start's take-up of
//! the marks, and random programs ended by a death or a power cut, each
//! rule with a planted defect that fails its test.

use std::io;
use std::sync::Arc;

use super::*;
use crate::fetch::{BaseContent, FakeControl, FakeFetch};
use crate::inplace::cache::ScrubMutants;
use crate::inplace::MoreMutants;

/// The base's commit, as the tests' volumes name it.
const COMMIT: [u8; 32] = [0xc0; 32];
/// The tests' boots.
const BOOT: [u8; 16] = *b"the tests' boot.";
const LATER: [u8; 16] = *b"a boot after it.";
const THIRD: [u8; 16] = *b"a third boot....";

/// The base: no block of it is zeros, so a block read from a hole, or a
/// block that lost its write, is told from it.
fn base_block(block: u64, into: &mut [u8]) {
    for (i, byte) in into.iter_mut().enumerate() {
        *byte = (block as u8).wrapping_mul(31) ^ (i as u8) ^ 0xa5 | 0x01;
    }
}

fn base() -> BaseContent {
    Arc::new(base_block)
}

fn base_of(block: u64) -> Vec<u8> {
    let mut bytes = vec![0; BLOCK_USIZE];
    base_block(block, &mut bytes);
    bytes
}

/// A `cache` volume of 2 MiB, two chunks of the map, on a simulated
/// disk; syncs end after `sync_delay` looks.
fn cache_disk(seed: u64, sync_delay: u64) -> SimDisk {
    let disk = SimDisk::new(seed);
    disk.set_write_unit(4096);
    disk.set_page_size(4096);
    disk.set_block_size(Some(4096));
    disk.set_sync_delay(sync_delay);
    let config = VolumeConfig {
        volume: *b"a cache volume..",
        size_mib: 2,
        base: Base::Empty,
        write_unit: 4096,
    };
    create_cache(&disk, &config, COMMIT).expect("a cache volume");
    disk
}

/// Start the `cache` volume on `disk` in `boot`, with a fake fetch.
fn start_cache(
    disk: &SimDisk,
    mutants: u128,
    io: IoMode,
    boot: [u8; 16],
    acknowledge: bool,
) -> Result<(InPlace<SimDisk>, FakeControl), String> {
    start_cache_with(disk, mutants, io, boot, acknowledge, Some(BLOCK))
}

/// [`start_cache`], with a read-ahead window of `read_ahead` bytes
/// (`None`: the default). The tests above ask for one block of it, that
/// is none, so that each fetch is the read's own blocks.
fn start_cache_with(
    disk: &SimDisk,
    mutants: u128,
    io: IoMode,
    boot: [u8; 16],
    acknowledge: bool,
    read_ahead: Option<u64>,
) -> Result<(InPlace<SimDisk>, FakeControl), String> {
    let options = OpenOptions {
        acknowledge_failure: acknowledge,
        io,
        read_ahead,
        ..OpenOptions::default()
    };
    let lock = lock(disk).map_err(|e| e.to_string())?;
    let mut opened = Opened::open_with(disk.clone(), lock, options, Mutants(mutants))
        .map_err(|(e, _)| e.to_string())?;
    let (fetch, control) = FakeFetch::new(base());
    opened.serve_cache(Box::new(fetch), boot);
    let store = opened
        .start_with(None, Mutants(mutants))
        .map_err(|e| e.to_string())?;
    Ok((store, control))
}

fn read_op(block: u64, count: u64) -> Op {
    Op::Read {
        offset: block * BLOCK,
        buf: Buf::filled(count as usize, 0xEE),
    }
}

fn write_op(block: u64, count: u64, byte: u8) -> Op {
    Op::Write {
        offset: block * BLOCK,
        data: Buf::filled(count as usize, byte),
    }
}

fn submit(store: &mut InPlace<SimDisk>, id: u64, op: Op) {
    store
        .submit(Request {
            id: RequestId(id),
            op,
        })
        .expect("submitted");
}

/// Poll, waiting up to 10 s, until request `id` has completed; it is
/// taken out of `done` and returned.
fn completed(store: &mut InPlace<SimDisk>, done: &mut Vec<Completion>, id: u64) -> Completion {
    assert!(until_done(store, done, id), "request {id} did not end");
    let at = done.iter().position(|c| c.id.0 == id).expect("there");
    done.remove(at)
}

/// What a read of one block gives.
fn content(store: &mut InPlace<SimDisk>, block: u64) -> Result<Vec<u8>, BlkError> {
    let done = run(store, 5000 + block, read_op(block, 1));
    done.result?;
    Ok(done.buf.expect("a buffer").to_vec())
}

/// [`content`] with a limit: `Err` when the read is not answered within
/// `limit`, else its result.
fn content_within(
    store: &mut InPlace<SimDisk>,
    block: u64,
    limit: Duration,
) -> Result<Result<Vec<u8>, BlkError>, String> {
    read_within(store, block, 1, limit)
}

/// [`content_within`] for `count` blocks from `block`.
fn read_within(
    store: &mut InPlace<SimDisk>,
    block: u64,
    count: u64,
    limit: Duration,
) -> Result<Result<Vec<u8>, BlkError>, String> {
    let id = 5000 + block;
    store
        .submit(Request {
            id: RequestId(id),
            op: read_op(block, count),
        })
        .map_err(|e| format!("submit: {e:?}"))?;
    let began = std::time::Instant::now();
    let mut done = Vec::new();
    while !done.iter().any(|c: &Completion| c.id.0 == id) {
        if began.elapsed() > limit {
            return Err(format!(
                "the read of block {block} was not answered within {limit:?}"
            ));
        }
        store.wait(&mut done, Duration::from_millis(5));
    }
    let done = done.into_iter().find(|c| c.id.0 == id).expect("answered");
    Ok(done.result.map(|()| done.buf.expect("a buffer").to_vec()))
}

/// A volume that no write has touched reads the base: the read waits
/// for a fetch of its absent blocks, which fills them, and the next read
/// of them asks nothing.
#[test]
fn a_cache_volume_reads_the_base_where_nothing_is_present() {
    for io in [IoMode::default()] {
        let disk = cache_disk(1, 0);
        let (mut store, control) = start_cache(&disk, 0, io, BOOT, false).expect("starts");
        assert_eq!(store.cache_base(), Some(COMMIT));
        // The fetch reads the commit the map names, and no other (design
        // D8: never the head or the row).
        assert_eq!(control.base(), Some(COMMIT));
        let done = run(&mut store, 1, read_op(254, 4));
        assert!(done.result.is_ok());
        let got = done.buf.expect("a buffer");
        for (i, block) in got.chunks(BLOCK_USIZE).enumerate() {
            assert_eq!(block, base_of(254 + i as u64), "block {}", 254 + i);
        }
        assert_eq!(control.asked(), vec![(254, 4)]);
        assert_eq!(content(&mut store, 255).expect("reads"), base_of(255));
        assert_eq!(
            control.asked().len(),
            1,
            "a filled block is not fetched again"
        );
        let figures = store.cache_figures().expect("a cache volume");
        assert_eq!(figures.present_blocks, 4);
        assert_eq!(figures.slots_used, 2);
        assert_eq!(figures.filled, 4);
        assert_eq!(figures.reads_waited, 1);
    }
}

/// The defect: a read of absent blocks reads the image's holes.
#[test]
fn the_read_test_notices_absent_blocks_read_from_the_image() {
    let disk = cache_disk(1, 0);
    let mutant = Mutants::CACHE_READ_ABSENT_FROM_IMAGE;
    let (mut store, _control) =
        start_cache(&disk, mutant, IoMode::default(), BOOT, false).expect("starts");
    assert_ne!(content(&mut store, 9).expect("reads"), base_of(9));
}

/// A read waits for its fetch in a lane of its own: a write and a read
/// received after it, while object storage is out of reach, complete;
/// the write does not wait for the read it overlaps, and the read that
/// waited sees it (rule R3 allows that of two requests in flight).
#[test]
fn a_read_that_waits_for_a_fetch_holds_nothing_received_after_it() {
    for io in [IoMode::default(), OTHER_IO[1]] {
        let disk = cache_disk(2, 0);
        let (mut store, control) = start_cache(&disk, 0, io, BOOT, false).expect("starts");
        control.hold(true);
        let mut done = Vec::new();
        submit(&mut store, 1, read_op(10, 2));
        submit(&mut store, 2, write_op(11, 1, 0x77));
        submit(&mut store, 3, write_op(40, 1, 0x40));
        submit(&mut store, 4, read_op(40, 1));
        submit(&mut store, 5, Op::Flush);
        for id in [2, 3, 4, 5] {
            let c = completed(&mut store, &mut done, id);
            assert!(c.result.is_ok(), "request {id}: {:?}", c.result);
            if id == 4 {
                assert_eq!(c.buf.expect("a buffer").to_vec(), vec![0x40; BLOCK_USIZE]);
            }
        }
        store.poll(&mut done);
        assert!(done.is_empty(), "the read waits for its fetch");
        assert_eq!(store.cache_figures().expect("cache").reads_waiting, 1);
        control.hold(false);
        let c = completed(&mut store, &mut done, 1);
        let got = c.buf.expect("a buffer");
        assert_eq!(&got[..BLOCK_USIZE], &base_of(10)[..]);
        assert_eq!(&got[BLOCK_USIZE..], &[0x77; BLOCK_USIZE][..]);
        // The fill went around the write.
        assert_eq!(
            content(&mut store, 11).expect("reads"),
            vec![0x77; BLOCK_USIZE]
        );
        assert_eq!(content(&mut store, 10).expect("reads"), base_of(10));
    }
}

/// The defect: a fill writes every block its fetch brought, and goes
/// over the write that came while it waited.
#[test]
fn the_fill_test_notices_a_fill_over_a_present_block() {
    let disk = cache_disk(2, 0);
    let mutant = Mutants::CACHE_FILL_OVER_PRESENT;
    let (mut store, control) =
        start_cache(&disk, mutant, IoMode::default(), BOOT, false).expect("starts");
    control.hold(true);
    let mut done = Vec::new();
    submit(&mut store, 1, read_op(10, 2));
    submit(&mut store, 2, write_op(11, 1, 0x77));
    assert!(completed(&mut store, &mut done, 2).result.is_ok());
    control.hold(false);
    let _ = completed(&mut store, &mut done, 1);
    assert_ne!(
        content(&mut store, 11).expect("reads"),
        vec![0x77; BLOCK_USIZE]
    );
}

/// A fetch that ends with an error fails the reads that wait for its
/// blocks with that error, and nothing else: the volume goes on, and a
/// later read of the same blocks asks again.
#[test]
fn a_failed_fetch_fails_its_reads_and_not_the_volume() {
    let disk = cache_disk(3, 0);
    let (mut store, control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("starts");
    control.fail(20, Some(io::ErrorKind::InvalidData));
    assert_eq!(
        content(&mut store, 20),
        Err(BlkError::Io(io::ErrorKind::InvalidData))
    );
    assert!(!store.is_failed());
    assert!(write(&mut store, 21, 0x21).is_ok());
    assert_eq!(
        content(&mut store, 21).expect("reads"),
        vec![0x21; BLOCK_USIZE]
    );
    control.fail(20, None);
    assert_eq!(content(&mut store, 20).expect("reads"), base_of(20));
    assert_eq!(control.asked(), vec![(20, 1), (20, 1)]);
}

/// A fill that meets a full file system (ENOSPC from its write of the
/// image) passes its fetch through, as a scrub's is (M3.8, the lead's
/// ruling on the cache rig's ENOSPC run): the read that waited for it is
/// answered with the right bytes, its absent blocks from the fetched
/// content and its present one from the image; nothing is stored nor
/// marked, and the volume goes on. A read while there is still no room
/// fetches again and is answered again. Once there is room the volume
/// goes on as before: a write is written, a read fetches and fills, and
/// the next read of the block asks nothing. The channel's read that
/// waited for such a fill is answered from the fetched content too, its
/// present block from the image (M3.9's preparation), and the content
/// is let go once it is answered; a channel's read fails only if its
/// fetch does. The blocks passed through at ENOSPC and the reads
/// answered from them are counted apart from a scrub's.
fn fill_enospc(mutants: u128, scrub_mutants: u8, io: IoMode) -> Result<(), String> {
    fill_enospc_more(mutants, scrub_mutants, 0, io)
}

/// [`fill_enospc`] with `more` planted ([`MoreMutants`]).
fn fill_enospc_more(mutants: u128, scrub_mutants: u8, more: u32, io: IoMode) -> Result<(), String> {
    let disk = cache_disk(7, 0);
    let (mut store, control) = start_cache(&disk, mutants, io, BOOT, false)?;
    store.plant_scrub(scrub_mutants);
    store.plant_more(more);
    let limit = Duration::from_secs(5);
    if write(&mut store, 21, 0x21).is_err() {
        return Err("a write before the file system filled up".into());
    }
    disk.fill_up(HOME_NAME);
    // Bounded: a fill that swallowed its ENOSPC (nothing kept, the
    // blocks still absent) refetches without end and never answers the
    // read; that must end the test with an error, not spin (the review
    // of #267).
    let mut want = base_of(20);
    want.extend_from_slice(&[0x21; BLOCK_USIZE]);
    want.extend_from_slice(&base_of(22));
    match read_within(&mut store, 20, 3, limit)? {
        Ok(got) if got == want => {}
        Ok(_) => return Err("the read whose fill met ENOSPC read wrong bytes".into()),
        other => return Err(format!("the read whose fill met ENOSPC: {other:?}")),
    }
    if store.is_failed() {
        return Err("the fill's ENOSPC failed the volume".into());
    }
    let figures = store.cache_figures().ok_or("a cache volume")?;
    if (figures.present_blocks, figures.filled, figures.passed) != (1, 0, 0) {
        return Err(format!(
            "present {}, filled {}, passed {}: the fill stored or counted a block",
            figures.present_blocks, figures.filled, figures.passed
        ));
    }
    // Blocks 20 and 22, each its own fetch, passed through at ENOSPC;
    // the read answered from them.
    if (figures.enospc_passed, figures.enospc_reads) != (2, 1) {
        return Err(format!(
            "enospc_passed {}, enospc_reads {}: the blocks passed at ENOSPC or the read \
             answered from them not counted",
            figures.enospc_passed, figures.enospc_reads
        ));
    }
    let asked = control.asked().len();
    match content_within(&mut store, 20, limit)? {
        Ok(got) if got == base_of(20) => {}
        other => return Err(format!("a second read with no room: {other:?}")),
    }
    if control.asked().len() != asked + 1 {
        return Err(format!(
            "not fetched again with no room: {:?}",
            control.asked()
        ));
    }
    // The channel's read of 21 (present) and 22 (absent) waits for its
    // fetch, whose fill meets ENOSPC, and is answered from its content
    // when asked again (M3.9's preparation).
    let mut buf = Buf::zeroed(2);
    let mut done = Vec::new();
    if store.read_volume(21, &mut buf).ok() != Some(false) {
        return Err("the channel's read did not wait".into());
    }
    let began = std::time::Instant::now();
    let answered = loop {
        store.poll(&mut done);
        match store.read_volume(21, &mut buf).map_err(|e| e.kind()) {
            Ok(false) if began.elapsed() < limit => continue,
            other => break other,
        }
    };
    if answered != Ok(true) {
        return Err(format!(
            "the channel's read whose fill met ENOSPC: {answered:?}"
        ));
    }
    let mut channel_want = vec![0x21; BLOCK_USIZE];
    channel_want.extend_from_slice(&base_of(22));
    if buf.to_vec() != channel_want {
        return Err("the channel's read whose fill met ENOSPC read wrong bytes".into());
    }
    if store.is_failed() {
        return Err("the channel's read failed the volume".into());
    }
    if store.passed_kept() != 0 {
        return Err(format!(
            "{} fetches' content kept after the channel's read was answered",
            store.passed_kept()
        ));
    }
    let figures = store.cache_figures().ok_or("a cache volume")?;
    if (
        figures.present_blocks,
        figures.enospc_passed,
        figures.enospc_reads,
        figures.enospc_channel_reads,
        figures.passed,
    ) != (1, 4, 2, 1, 0)
    {
        return Err(format!(
            "present {}, enospc_passed {}, enospc_reads {}, enospc_channel_reads {}, passed \
             {}: after the channel's read",
            figures.present_blocks,
            figures.enospc_passed,
            figures.enospc_reads,
            figures.enospc_channel_reads,
            figures.passed
        ));
    }
    // A channel's read fails only if its fetch does: the disk still
    // full, the fetch of block 24 fails, and the read answers its error.
    control.fail(24, Some(io::ErrorKind::InvalidData));
    let mut buf = Buf::zeroed(1);
    let began = std::time::Instant::now();
    let failed = loop {
        store.poll(&mut done);
        match store.read_volume(24, &mut buf).map_err(|e| e.kind()) {
            Ok(false) if began.elapsed() < limit => continue,
            other => break other,
        }
    };
    if failed != Err(io::ErrorKind::InvalidData) {
        return Err(format!("the channel's read whose fetch failed: {failed:?}"));
    }
    control.fail(24, None);
    disk.make_room();
    if write(&mut store, 23, 0x23).is_err() {
        return Err("a write after the room came back".into());
    }
    if content(&mut store, 23) != Ok(vec![0x23; BLOCK_USIZE]) {
        return Err("the write did not read back".into());
    }
    match read_within(&mut store, 20, 3, limit)? {
        Ok(got) if got == want => {}
        other => return Err(format!("the read once there was room: {other:?}")),
    }
    let figures = store.cache_figures().ok_or("a cache volume")?;
    if (figures.present_blocks, figures.filled) != (4, 2) {
        return Err(format!(
            "present {}, filled {}: the fill once there was room",
            figures.present_blocks, figures.filled
        ));
    }
    let asked = control.asked().len();
    if figures.fetches != asked as u64 {
        return Err(format!("fetches {} for {asked} asked", figures.fetches));
    }
    if content(&mut store, 22) != Ok(base_of(22)) || control.asked().len() != asked {
        return Err(format!(
            "the filled block was fetched again: {:?}",
            control.asked()
        ));
    }
    Ok(())
}

#[test]
fn a_fill_that_meets_enospc_passes_its_fetch_through() {
    for io in [IoMode::default()].into_iter().chain(OTHER_IO) {
        fill_enospc(0, 0, io).unwrap_or_else(|e| panic!("{io:?}: {e}"));
    }
}

/// The defect: a fill's ENOSPC fails the volume, as before.
#[test]
fn the_fill_enospc_test_notices_a_fill_that_fails_the_volume() {
    let e = fill_enospc(Mutants::FILL_ENOSPC_FAILS, 0, IoMode::default())
        .expect_err("the defect is noticed");
    assert!(
        e.contains("the read whose fill met ENOSPC: Err(Failed)"),
        "{e}"
    );
}

/// The defect: a fill's ENOSPC fails its fetch's waiting reads (the
/// kernel's EIO; the cache rig's ENOSPC run).
#[test]
fn the_fill_enospc_test_notices_a_read_failed_for_a_full_disk() {
    let e = fill_enospc(0, ScrubMutants::ENOSPC_FAILS_READS, IoMode::default())
        .expect_err("the defect is noticed");
    assert!(
        e.contains("the read whose fill met ENOSPC: Err(Io(StorageFull))"),
        "{e}"
    );
}

/// The defect: a fill's ENOSPC marks its blocks present though it stored
/// none of them.
#[test]
fn the_fill_enospc_test_notices_blocks_marked_and_not_stored() {
    let e = fill_enospc(0, ScrubMutants::ENOSPC_MARKS, IoMode::default())
        .expect_err("the defect is noticed");
    assert!(
        e.contains("the read whose fill met ENOSPC read wrong bytes"),
        "{e}"
    );
}

/// The defect: the channel's read that waits for a fill at ENOSPC fails
/// with ENOSPC's error, as before M3.9's preparation.
#[test]
fn the_fill_enospc_test_notices_a_channel_read_failed_for_a_full_disk() {
    let e = fill_enospc_more(0, 0, MoreMutants::CHANNEL_ENOSPC_FAILS, IoMode::default())
        .expect_err("the defect is noticed");
    assert!(
        e.contains("the channel's read whose fill met ENOSPC: Err(StorageFull)"),
        "{e}"
    );
}

/// The defect: the content is kept only for the kernel's reads, so the
/// channel's read asked again fetches again, meets ENOSPC again, and is
/// never answered.
#[test]
fn the_fill_enospc_test_notices_the_channels_content_dropped() {
    let e = fill_enospc_more(
        0,
        0,
        MoreMutants::CHANNEL_CONTENT_DROPPED,
        IoMode::default(),
    )
    .expect_err("the defect is noticed");
    assert!(
        e.contains("the channel's read whose fill met ENOSPC: Ok(false)"),
        "{e}"
    );
}

/// The defect: the content kept for the channel's read is not let go
/// once it is answered.
#[test]
fn the_fill_enospc_test_notices_the_channels_content_kept() {
    let e = fill_enospc_more(0, 0, MoreMutants::CHANNEL_CONTENT_KEPT, IoMode::default())
        .expect_err("the defect is noticed");
    assert!(
        e.contains("content kept after the channel's read was answered"),
        "{e}"
    );
}

/// The defect: the blocks passed at ENOSPC are counted as a scrub's.
#[test]
fn the_fill_enospc_test_notices_the_blocks_counted_as_a_scrubs() {
    let e = fill_enospc_more(
        0,
        0,
        MoreMutants::ENOSPC_COUNTED_AS_SCRUB,
        IoMode::default(),
    )
    .expect_err("the defect is noticed");
    assert!(e.contains("the fill stored or counted a block"), "{e}");
}

/// The defect: a read answered from content passed at ENOSPC is not
/// counted.
#[test]
fn the_fill_enospc_test_notices_the_reads_uncounted() {
    let e = fill_enospc_more(0, 0, MoreMutants::ENOSPC_READS_UNCOUNTED, IoMode::default())
        .expect_err("the defect is noticed");
    assert!(e.contains("enospc_reads 0"), "{e}");
}

/// The content a fill at ENOSPC passed through, kept while a channel's
/// read waits for it, is let go when the channel's desk forgets that
/// read (its asker stopped waiting; M3.9's preparation), so that it is
/// not kept for a read nobody asks again. Planted: the range not
/// forgotten (`CACHE_READ_NOT_FORGOTTEN`), and the content stays.
fn forgotten_read_lets_go(mutants: u128) -> Result<(), String> {
    let disk = cache_disk(8, 0);
    let (mut store, _control) = start_cache(&disk, mutants, IoMode::default(), BOOT, false)?;
    disk.fill_up(HOME_NAME);
    let mut buf = Buf::zeroed(1);
    let mut done = Vec::new();
    if store.read_volume(30, &mut buf).ok() != Some(false) {
        return Err("the channel's read did not wait".into());
    }
    let began = std::time::Instant::now();
    while store.passed_kept() == 0 {
        if began.elapsed() > Duration::from_secs(5) {
            return Err("no content kept for the channel's read".into());
        }
        store.poll(&mut done);
    }
    store.forget_volume_read(30, 1);
    store.poll(&mut done);
    if store.passed_kept() != 0 {
        return Err("the content stayed after the channel's read was forgotten".into());
    }
    Ok(())
}

#[test]
fn the_content_kept_for_a_forgotten_channel_read_is_let_go() {
    forgotten_read_lets_go(0).unwrap_or_else(|e| panic!("{e}"));
    let e = forgotten_read_lets_go(Mutants::CACHE_READ_NOT_FORGOTTEN)
        .expect_err("the defect is noticed");
    assert!(e.contains("the content stayed"), "{e}");
}

/// A failed volume fails the reads that wait for a fetch.
#[test]
fn a_failed_volume_fails_the_reads_that_wait_for_a_fetch() {
    let disk = cache_disk(4, 0);
    let (mut store, control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("starts");
    control.hold(true);
    let mut done = Vec::new();
    submit(&mut store, 1, read_op(30, 1));
    store.poll(&mut done);
    assert!(done.is_empty());
    store.fail_now();
    let c = completed(&mut store, &mut done, 1);
    assert_eq!(c.result, Err(BlkError::Failed));
}

/// The channel's read of the volume (M3.3's `volume`, which an upload
/// asks) goes through the fetch where a block is absent: the fetch
/// begins and the read is to be asked again, until the blocks are
/// filled; it never reads an absent block from the image (N2).
#[test]
fn the_channels_read_waits_for_the_fetch_of_absent_blocks() {
    let disk = cache_disk(47, 0);
    let (mut store, control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("started");
    control.hold(true);
    assert!(run(&mut store, 1, write_op(301, 1, 0x31)).result.is_ok());
    let mut buf = Buf::zeroed(3);
    assert_eq!(store.read_volume(300, &mut buf).ok(), Some(false));
    assert_eq!(control.pending(), 2, "a fetch of each absent run began");
    // Asked again while the fetch is held: nothing more begins.
    let mut done = Vec::new();
    store.poll(&mut done);
    assert_eq!(store.read_volume(300, &mut buf).ok(), Some(false));
    assert_eq!(control.pending(), 2);
    control.hold(false);
    store.poll(&mut done);
    assert_eq!(store.read_volume(300, &mut buf).ok(), Some(true));
    let got = buf.to_vec();
    assert_eq!(got[..BLOCK_USIZE], base_of(300)[..]);
    assert_eq!(got[BLOCK_USIZE..2 * BLOCK_USIZE], [0x31; BLOCK_USIZE]);
    assert_eq!(got[2 * BLOCK_USIZE..], base_of(302)[..]);
}

/// A fetch that ended in an error answers the channel's read of its
/// blocks with that error, once, and the next read asks again (nit 1 of
/// #198's review): the channel's read is not among the waiting reads a
/// failed fetch fails, and without this it asked again until its own
/// limit, which answers no-answer rather than the disk's error.
#[test]
fn a_failed_fetch_answers_the_channels_read() {
    let disk = cache_disk(51, 0);
    let (mut store, control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("started");
    control.fail(300, Some(io::ErrorKind::TimedOut));
    let mut buf = Buf::zeroed(2);
    let mut done = Vec::new();
    assert_eq!(store.read_volume(300, &mut buf).ok(), Some(false));
    store.poll(&mut done);
    let failed = store.read_volume(300, &mut buf).map_err(|e| e.kind());
    assert_eq!(failed.err(), Some(io::ErrorKind::TimedOut));
    // Answered once: the next read asks again.
    assert_eq!(store.read_volume(300, &mut buf).ok(), Some(false));
    assert_eq!(control.asked(), vec![(300, 2), (300, 2)]);
    control.fail(300, None);
    store.poll(&mut done);
    let failed = store.read_volume(300, &mut buf).map_err(|e| e.kind());
    assert_eq!(
        failed.err(),
        Some(io::ErrorKind::TimedOut),
        "the second ended too"
    );
    assert_eq!(store.read_volume(300, &mut buf).ok(), Some(false));
    store.poll(&mut done);
    assert_eq!(store.read_volume(300, &mut buf).ok(), Some(true));
    assert_eq!(buf[..BLOCK_USIZE], base_of(300)[..]);
}

/// A channel read whose asker stopped waiting is forgotten when the
/// desk tells the store (M3.1c): a fetch of its blocks that fails later
/// does not answer a new read of the same range with its error, which
/// begins a fetch of its own. The defect keeps the range, and the new
/// read fails on a fetch it never waited for.
#[test]
fn a_forgotten_channel_read_is_not_answered_by_a_later_failure() {
    for mutant in [0, Mutants::CACHE_READ_NOT_FORGOTTEN] {
        let disk = cache_disk(61, 0);
        let (mut store, control) =
            start_cache(&disk, mutant, IoMode::default(), BOOT, false).expect("started");
        control.fail(300, Some(io::ErrorKind::TimedOut));
        let mut buf = Buf::zeroed(2);
        let mut done = Vec::new();
        assert_eq!(store.read_volume(300, &mut buf).ok(), Some(false));
        store.forget_volume_read(300, 2);
        // Another range is nothing to forget.
        store.forget_volume_read(300, 1);
        store.poll(&mut done);
        control.fail(300, None);
        let read = store.read_volume(300, &mut buf).map_err(|e| e.kind());
        if mutant == 0 {
            assert_eq!(read.ok(), Some(false), "a fetch of its own");
            store.poll(&mut done);
            assert_eq!(store.read_volume(300, &mut buf).ok(), Some(true));
            assert_eq!(buf[..BLOCK_USIZE], base_of(300)[..]);
        } else {
            assert_eq!(read.err(), Some(io::ErrorKind::TimedOut));
        }
    }
}

/// A fetch that failed while no channel read waited for its blocks
/// answers none: a channel read that comes later begins its own fetch
/// (the next look's answer (4) on #198). Before, every failed fetch was
/// kept, and a later read failed on it without fetching.
#[test]
fn a_fetch_that_failed_before_the_channels_read_does_not_answer_it() {
    let disk = cache_disk(58, 0);
    let (mut store, control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("started");
    control.fail(300, Some(io::ErrorKind::TimedOut));
    let mut done = Vec::new();
    submit(&mut store, 1, read_op(300, 2));
    let c = completed(&mut store, &mut done, 1);
    assert!(c.result.is_err(), "the kernel's read fails with its fetch");
    control.fail(300, None);
    let mut buf = Buf::zeroed(2);
    assert_eq!(store.read_volume(300, &mut buf).ok(), Some(false));
    store.poll(&mut done);
    assert_eq!(store.read_volume(300, &mut buf).ok(), Some(true));
    assert_eq!(buf[..BLOCK_USIZE], base_of(300)[..]);
    assert_eq!(control.asked(), vec![(300, 2), (300, 2)]);
}

/// A failed fetch answers only the channel's read that waited for its
/// blocks, and not one of another range that came after it ended.
#[test]
fn a_failed_fetch_answers_only_the_channels_read_that_waited() {
    let disk = cache_disk(59, 0);
    let (mut store, control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("started");
    control.fail(300, Some(io::ErrorKind::TimedOut));
    let mut done = Vec::new();
    let mut two = Buf::zeroed(2);
    assert_eq!(store.read_volume(300, &mut two).ok(), Some(false));
    store.poll(&mut done);
    control.fail(300, None);
    // Another range over the failed blocks, asked after the fetch ended.
    let mut one = Buf::zeroed(1);
    assert_eq!(store.read_volume(301, &mut one).ok(), Some(false));
    let failed = store.read_volume(300, &mut two).map_err(|e| e.kind());
    assert_eq!(failed.err(), Some(io::ErrorKind::TimedOut), "it waited");
    store.poll(&mut done);
    assert_eq!(store.read_volume(301, &mut one).ok(), Some(true));
    assert_eq!(one[..], base_of(301)[..]);
}

/// The channel's read asks only for the blocks no fetch under way
/// covers, as a kernel read does (nit 1 of #198's review):
/// `Fetch::begin` promises that a block is not asked for again before
/// its fetch ends.
#[test]
fn the_channels_read_asks_only_for_what_no_fetch_covers() {
    let disk = cache_disk(52, 0);
    let (mut store, control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("started");
    control.hold(true);
    let mut one = Buf::zeroed(1);
    assert_eq!(store.read_volume(300, &mut one).ok(), Some(false));
    let mut four = Buf::zeroed(4);
    assert_eq!(store.read_volume(300, &mut four).ok(), Some(false));
    assert_eq!(control.asked(), vec![(300, 1), (301, 3)]);
    control.hold(false);
    let mut done = Vec::new();
    store.poll(&mut done);
    assert_eq!(store.read_volume(300, &mut four).ok(), Some(true));
    assert_eq!(four[3 * BLOCK_USIZE..], base_of(303)[..]);
}

/// A read waiting for a fetch, a block of which a write on the threads
/// is writing, does not begin another fetch of that block each turn
/// until the write is collected (nit 3 of #198's review): the fill
/// skips the block, and the read waits for the write.
#[test]
fn a_block_a_write_is_writing_is_not_fetched_again() {
    let disk = cache_disk(54, 0);
    let (mut store, control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("started");
    control.hold(true);
    let mut done = Vec::new();
    submit(&mut store, 1, read_op(310, 3));
    store.poll(&mut done);
    assert_eq!(control.asked(), vec![(310, 3)]);
    disk.hold_direct_io(1);
    submit(&mut store, 2, write_op(311, 1, 0x77));
    store.poll(&mut done);
    // The hold is the write's only once its thread waits at it: before
    // that, the fill below could take it on this thread and wait for
    // the release that comes after it.
    super::until_held(&disk);
    // The fetch ends; any begun after it is held, so that the defect
    // shows as a fetch asked for again and not as a store that fetches
    // forever from a fake that ends each at once.
    control.hold(false);
    control.hold(true);
    for _ in 0..4 {
        store.poll(&mut done);
    }
    let (waited, asked) = (done.is_empty(), control.asked());
    // The write is let go before anything is judged: a store dropped by
    // a failed assertion waits for it. Fetches stay held, so that the
    // defect does not fetch block 311 again and again while the write
    // is collected.
    disk.release_direct_io();
    for id in [2, 1] {
        let c = completed(&mut store, &mut done, id);
        assert!(c.result.is_ok(), "request {id}");
    }
    assert!(waited, "the read waits for the write");
    assert_eq!(asked, vec![(310, 3)], "fetched once");
    control.hold(false);
}

/// A fetch that brings another length than it was asked for fills
/// nothing and fails as an error would (nit 2 of #198's review).
#[test]
fn a_short_fetch_fills_nothing() {
    let disk = cache_disk(53, 0);
    let (mut store, control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("started");
    control.short(40, true);
    let mut done = Vec::new();
    submit(&mut store, 1, read_op(40, 2));
    let c = completed(&mut store, &mut done, 1);
    assert!(c.result.is_err(), "{:?}", c.result);
    // The blocks are still absent: the channel's read of them, which
    // came after that fetch ended, fetches them again, and that fetch's
    // error answers it (the next look's answer (4) on #198).
    let mut buf = Buf::zeroed(2);
    assert_eq!(
        store.read_volume(40, &mut buf).ok(),
        Some(false),
        "still absent"
    );
    store.poll(&mut done);
    let failed = store.read_volume(40, &mut buf).map_err(|e| e.kind());
    assert_eq!(failed.err(), Some(io::ErrorKind::InvalidData));
    control.short(40, false);
    assert_eq!(store.read_volume(40, &mut buf).ok(), Some(false));
    store.poll(&mut done);
    assert_eq!(store.read_volume(40, &mut buf).ok(), Some(true));
    assert_eq!(buf[BLOCK_USIZE..], base_of(41)[..]);
}

/// A fetch that answers for fewer blocks than it was asked for, with
/// content of its own length, fills nothing and fails the whole span it
/// was begun with (Gemini on #198 at 3ec215c): its first block is not
/// filled. The defect, which trusts the answer's own count, fills block
/// 40 and fetches block 41 again, so the read ends with the base's
/// content rather than the error. (An answer for another `first` is
/// dropped, and its span stays under way until the fetch answers it as
/// [`crate::fetch::Fetch`] promises: a fetch that never answers is a
/// hold, design §4.1.)
#[test]
fn a_fetch_that_answers_for_another_count_fails_its_whole_span() {
    let disk = cache_disk(57, 0);
    let (mut store, control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("started");
    control.miscount(40, true);
    let mut done = Vec::new();
    submit(&mut store, 1, read_op(40, 2));
    let c = completed(&mut store, &mut done, 1);
    assert!(c.result.is_err(), "{:?}", c.result);
    assert_eq!(control.asked(), vec![(40, 2)]);
    // Nothing was filled: a read of block 40 alone fetches it.
    control.miscount(40, false);
    submit(&mut store, 2, read_op(40, 1));
    let c = completed(&mut store, &mut done, 2);
    assert!(c.result.is_ok(), "{:?}", c.result);
    assert_eq!(control.asked(), vec![(40, 2), (40, 1)], "not filled");
}

/// A fetch that answers for fewer blocks than it was asked for is
/// judged against the span it was begun with (finding 2 of #202's
/// review; Gemini on #202): the read of 40..42, which that span lay
/// within, fails; the reads of block 40 alone and of block 41 alone,
/// which waited for it, did not ask for it and fetch their own blocks
/// (B1 of #203's review). The defect takes the answer's count as the
/// span, which lies within the read of 40 alone, and fails it too.
#[test]
fn a_fetch_that_answers_for_another_count_is_judged_by_the_span_begun() {
    let disk = cache_disk(60, 0);
    let (mut store, control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("started");
    control.hold(true);
    control.miscount(40, true);
    let mut done = Vec::new();
    submit(&mut store, 1, read_op(40, 2));
    store.poll(&mut done);
    submit(&mut store, 2, read_op(40, 1));
    submit(&mut store, 3, read_op(41, 1));
    store.poll(&mut done);
    assert_eq!(control.asked(), vec![(40, 2)], "40 and 41 wait for 40..42");
    control.hold(false);
    let c = completed(&mut store, &mut done, 1);
    assert!(c.result.is_err(), "request 1: {:?}", c.result);
    for (id, block) in [(2, 40), (3, 41)] {
        let c = completed(&mut store, &mut done, id);
        assert!(c.result.is_ok(), "request {id}: {:?}", c.result);
        assert_eq!(c.buf.expect("a buffer").to_vec(), base_of(block));
    }
    let mut asked = control.asked();
    asked.sort_unstable();
    assert_eq!(asked, vec![(40, 1), (40, 2), (41, 1)]);
}

/// A read's answer, and the fetches asked meanwhile as (first, count).
type ReadAndAsked = (Result<Vec<u8>, BlkError>, Vec<(u64, u64)>);

/// A failed block fails only the reads of it, and not the reads of the
/// other blocks of its read-ahead window (B1 of #203's review): the
/// window 64..128 fails for block 65, and the read of block 70 asks for
/// its own block alone and reads it. A read of block 65 fails. Gives
/// what the read of 70 gave, and what was asked.
fn a_failed_block_in_a_window(mutants: u128) -> ReadAndAsked {
    let disk = cache_disk(63, 0);
    let (mut store, control) =
        start_cache_with(&disk, mutants, IoMode::default(), BOOT, false, None).expect("starts");
    control.fail(65, Some(io::ErrorKind::NotFound));
    let read = content(&mut store, 70);
    let asked = control.asked();
    assert_eq!(
        content(&mut store, 65),
        Err(BlkError::Io(io::ErrorKind::NotFound))
    );
    assert!(!store.is_failed());
    (read, asked)
}

#[test]
fn a_failed_block_fails_only_the_reads_of_it() {
    let (read, asked) = a_failed_block_in_a_window(0);
    assert_eq!(read, Ok(base_of(70)));
    assert_eq!(asked, vec![(64, 64), (70, 1)]);
}

#[test]
fn the_window_test_notices_a_window_that_fails_its_reads() {
    let (read, _) = a_failed_block_in_a_window(Mutants::CACHE_FAIL_ON_WINDOW);
    assert_eq!(read, Err(BlkError::Io(io::ErrorKind::NotFound)));
}

/// A read is widened to its window once, when it comes (B2 of #203's
/// review): a window split by a present block into a head under way
/// and a tail that fails is not asked again for the tail, which no read
/// waits for. The read ends when its head does. Gives the fetches
/// asked while the head was held.
fn a_failed_tail(mutants: u128) -> Vec<(u64, u64)> {
    let disk = cache_disk(64, 0);
    let (mut store, control) =
        start_cache_with(&disk, mutants, IoMode::default(), BOOT, false, None).expect("starts");
    assert!(run(&mut store, 1, write_op(100, 1, 0x64)).result.is_ok());
    control.hold_block(64, true);
    control.fail(101, Some(io::ErrorKind::NotFound));
    let mut done = Vec::new();
    submit(&mut store, 2, read_op(64, 1));
    for _ in 0..20 {
        store.poll(&mut done);
    }
    let asked = control.asked();
    // Under the defect the tail is asked for at every poll: the fetches
    // are held from here on, so that the read is collected.
    control.hold(true);
    control.hold_block(64, false);
    control.hold(false);
    let c = completed(&mut store, &mut done, 2);
    assert!(c.result.is_ok(), "{:?}", c.result);
    assert_eq!(c.buf.expect("a buffer").to_vec(), base_of(64));
    asked
}

#[test]
fn a_failed_read_ahead_tail_is_not_asked_again() {
    assert_eq!(a_failed_tail(0), vec![(64, 36), (101, 27)]);
}

#[test]
fn the_tail_test_notices_a_read_widened_at_every_ask() {
    let asked = a_failed_tail(Mutants::CACHE_WIDEN_EVERY_ASK);
    assert!(asked.len() > 2, "{asked:?}");
}

/// A read is widened when it comes, and only it: the reads that wait
/// already are not widened again when another read comes (N1 of the
/// next look at #203). In [`a_failed_tail`]'s setup, a read of block
/// 300, in another window, comes while the read of 64 waits for its
/// head. The tail 101..128 is not asked again; the read of 300 brings
/// its own window. Gives the fetches asked until then.
fn a_failed_tail_and_another_read(mutants: u128) -> Vec<(u64, u64)> {
    let disk = cache_disk(64, 0);
    let (mut store, control) =
        start_cache_with(&disk, mutants, IoMode::default(), BOOT, false, None).expect("starts");
    assert!(run(&mut store, 1, write_op(100, 1, 0x64)).result.is_ok());
    control.hold_block(64, true);
    control.fail(101, Some(io::ErrorKind::NotFound));
    let mut done = Vec::new();
    submit(&mut store, 2, read_op(64, 1));
    for _ in 0..20 {
        store.poll(&mut done);
    }
    let c = run(&mut store, 3, read_op(300, 1));
    assert!(c.result.is_ok(), "{:?}", c.result);
    assert_eq!(c.buf.expect("a buffer").to_vec(), base_of(300));
    let asked = control.asked();
    control.hold(true);
    control.hold_block(64, false);
    control.hold(false);
    let c = completed(&mut store, &mut done, 2);
    assert!(c.result.is_ok(), "{:?}", c.result);
    asked
}

#[test]
fn another_read_does_not_widen_the_reads_that_wait() {
    let asked = a_failed_tail_and_another_read(0);
    assert_eq!(asked, vec![(64, 36), (101, 27), (256, 64)]);
}

#[test]
fn the_tail_test_notices_a_waiting_read_widened_at_each_arrival() {
    // The defect: every waiting read is widened whenever a read comes.
    let mutants = Mutants::CACHE_WIDEN_ON_ARRIVAL;
    let asked = a_failed_tail_and_another_read(mutants);
    let tails = asked.iter().filter(|&&a| a == (101, 27)).count();
    assert!(tails > 1, "{asked:?}");
}

/// An answer for a fetch that is not under way is dropped: it fills
/// nothing, and the fetch begun goes on (finding 2 of #202's review).
/// The defect takes it as the answer of a fetch, and block 41 reads the
/// stray answer's bytes.
#[test]
fn an_answer_for_no_fetch_under_way_is_dropped() {
    let disk = cache_disk(62, 0);
    let (mut store, control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("started");
    control.hold(true);
    let mut done = Vec::new();
    submit(&mut store, 1, read_op(40, 2));
    store.poll(&mut done);
    control.stray(41, 1, 0xab);
    for _ in 0..4 {
        store.poll(&mut done);
    }
    assert!(done.is_empty(), "the read waits for its own fetch");
    control.hold(false);
    let c = completed(&mut store, &mut done, 1);
    assert!(c.result.is_ok(), "{:?}", c.result);
    let got = c.buf.expect("a buffer").to_vec();
    assert_eq!(got[..BLOCK_USIZE], base_of(40)[..]);
    assert_eq!(got[BLOCK_USIZE..], base_of(41)[..], "not the stray bytes");
    assert_eq!(control.asked(), vec![(40, 2)]);
}

/// A failed fetch answers a waiting channel read only where a block
/// they share is still absent (finding 1 of #202's review; Gemini on
/// #202): a write made block 300 present before the fetch of 300
/// failed, and the read of 300..302 waits only for 301's fetch, which
/// is under way. It is not answered with the error of a fetch it did
/// not need, and reads 300 and 301 once that fetch ends.
#[test]
fn a_failed_fetch_answers_no_channel_read_whose_shared_blocks_are_present() {
    let disk = cache_disk(59, 0);
    let (mut store, control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("started");
    control.hold(true);
    let mut done = Vec::new();
    let mut one = Buf::zeroed(1);
    assert_eq!(store.read_volume(300, &mut one).ok(), Some(false));
    assert!(run(&mut store, 1, write_op(300, 1, 0x55)).result.is_ok());
    control.fail(300, Some(io::ErrorKind::TimedOut));
    control.hold(false);
    control.hold(true);
    let mut two = Buf::zeroed(2);
    assert_eq!(store.read_volume(300, &mut two).ok(), Some(false));
    assert_eq!(control.asked(), vec![(300, 1), (301, 1)]);
    store.poll(&mut done);
    let asked = store.read_volume(300, &mut two).map_err(|e| e.kind());
    assert_eq!(asked.ok(), Some(false), "not the failed fetch's error");
    assert_eq!(store.read_volume(300, &mut one).ok(), Some(true));
    assert_eq!(one[..], [0x55; BLOCK_USIZE]);
    control.hold(false);
    store.poll(&mut done);
    assert_eq!(store.read_volume(300, &mut two).ok(), Some(true));
    assert_eq!(two[..BLOCK_USIZE], [0x55; BLOCK_USIZE]);
    assert_eq!(two[BLOCK_USIZE..], base_of(301)[..]);
}

/// The kernel's twin of the test above (the review of #202's fixes,
/// its point 2): a fetch of block 300 begun before a write made 300
/// present fails while the kernel's read of 300..302 waits only for
/// 301's fetch. The read is not failed with the error of a fetch it did
/// not need, and ends with the write's block and the base's 301 once
/// that fetch ends. The defect fails a kernel read without asking
/// whether the failed block is still absent.
#[test]
fn a_failed_fetch_fails_no_kernel_read_whose_shared_blocks_are_present() {
    let disk = cache_disk(59, 0);
    let (mut store, control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("started");
    control.hold(true);
    let mut done = Vec::new();
    let mut one = Buf::zeroed(1);
    assert_eq!(store.read_volume(300, &mut one).ok(), Some(false));
    assert!(run(&mut store, 1, write_op(300, 1, 0x55)).result.is_ok());
    control.fail(300, Some(io::ErrorKind::TimedOut));
    control.hold(false);
    control.hold(true);
    submit(&mut store, 2, read_op(300, 2));
    assert_eq!(control.asked(), vec![(300, 1), (301, 1)]);
    store.poll(&mut done);
    assert!(
        done.iter().all(|c| c.id.0 != 2),
        "the read was answered while 301 was fetched: {:?}",
        done.iter().map(|c| (c.id.0, c.result)).collect::<Vec<_>>()
    );
    control.hold(false);
    let c = completed(&mut store, &mut done, 2);
    assert!(c.result.is_ok(), "{:?}", c.result);
    let got = c.buf.expect("a buffer").to_vec();
    assert_eq!(got[..BLOCK_USIZE], [0x55; BLOCK_USIZE]);
    assert_eq!(got[BLOCK_USIZE..], base_of(301)[..]);
}

/// A cut of a `cache` volume counts as changed only blocks a write made
/// present: an absent block, and a filled one, is the base's, which the
/// newest committed cut holds, and the image's hole is no content (N1,
/// N2). The defect counts the whole volume, holes as zeros, and gives
/// an absent block's base as zeros.
#[test]
fn a_cut_of_a_cache_volume_holds_no_absent_block() {
    for (mutants, absent_in_cut) in [(0, false), (Mutants::CACHE_CUT_READS_ABSENT, true)] {
        let disk = SimDisk::new(43);
        disk.set_write_unit(4096);
        disk.set_page_size(4096);
        disk.set_block_size(Some(4096));
        let config = VolumeConfig {
            volume: *b"a cache volume..",
            size_mib: 1,
            base: Base::Empty,
            write_unit: 4096,
        };
        create_cache(&disk, &config, COMMIT).expect("a cache volume");
        let region = super::cuts::region();
        let options = OpenOptions {
            io: IoMode::default(),
            hold_cuts: Some(HoldCuts {
                region: CutRegion::Memory(region.clone()),
                boot: state::tests::BOOT,
                bound: Some(super::cuts::TEST_BOUND),
                intent_region: Some(super::cuts::TEST_INTENT_REGION),
                intent_header_sync: false,
            }),
            ..OpenOptions::default()
        };
        let mut opened = Opened::open(disk.clone(), lock(&disk).expect("the lock"), options)
            .map_err(|(e, _)| e)
            .expect("opens");
        let (fetch, _control) = FakeFetch::new(base());
        opened.serve_cache(Box::new(fetch), BOOT);
        let mut store = opened.start_with(None, Mutants(mutants)).expect("started");
        // Imported, and seen to go on (`tests/imports.rs`).
        store.as_if_imported();
        // Block 100 present by a write, block 101 by a read's fill.
        assert!(run(&mut store, 1, write_op(100, 1, 0x64)).result.is_ok());
        assert!(run(&mut store, 2, read_op(101, 1)).result.is_ok());
        super::cuts::group(&mut store, 10, 7, 70);
        let number = store.held_cuts().first().expect("a held cut").number;
        let mut buf = Buf::filled(1, 0xEE);
        assert_eq!(store.read_cut(number, 100, &mut buf).ok(), Some(true));
        assert_eq!(buf.to_vec(), vec![0x64; BLOCK_USIZE]);
        // A fill is no change: the block is the base's, as in the cut
        // before (N1). The defect took it for a hole at the start.
        let read = store.read_cut(number, 101, &mut buf).ok();
        assert_eq!(read, Some(absent_in_cut), "mutants {mutants:#x}");
        let read = store.read_cut(number, 102, &mut buf).ok();
        assert_eq!(read, Some(absent_in_cut), "mutants {mutants:#x}");
        if absent_in_cut {
            assert_ne!(buf.to_vec(), base_of(102), "the defect gives the base");
        }
    }
}

/// The blocks present in `store`'s image, in order.
fn present_blocks(store: &InPlace<SimDisk>) -> Vec<u64> {
    store
        .present_runs(0, u64::MAX / 2)
        .into_iter()
        .flat_map(|(first, count)| first..first + count)
        .collect()
}

/// A 1 MiB `cache` volume on a simulated disk whose file system tells
/// no holes.
fn cut_cache_disk(seed: u64) -> SimDisk {
    let disk = SimDisk::new(seed);
    disk.set_write_unit(4096);
    disk.set_page_size(4096);
    disk.set_block_size(Some(4096));
    disk.set_seek_data(false);
    let config = VolumeConfig {
        volume: *b"a cache volume..",
        size_mib: 1,
        base: Base::Empty,
        write_unit: 4096,
    };
    create_cache(&disk, &config, COMMIT).expect("a cache volume");
    disk
}

/// Start the `cache` volume on `disk` in the tests' boot with cuts held
/// in `region` and a fake fetch of the base.
fn start_cut_cache_on(
    disk: &SimDisk,
    region: &state::MemRegion,
    mutants: u128,
) -> InPlace<SimDisk> {
    start_cut_cache_in(disk, region, mutants, BOOT)
}

/// [`start_cut_cache_on`] in `boot`.
fn start_cut_cache_in(
    disk: &SimDisk,
    region: &state::MemRegion,
    mutants: u128,
    boot: [u8; 16],
) -> InPlace<SimDisk> {
    let options = OpenOptions {
        io: IoMode::default(),
        hold_cuts: Some(HoldCuts {
            region: CutRegion::Memory(region.clone()),
            boot,
            bound: Some(super::cuts::TEST_BOUND),
            intent_region: Some(super::cuts::TEST_INTENT_REGION),
            intent_header_sync: false,
        }),
        ..OpenOptions::default()
    };
    let mut opened = Opened::open(disk.clone(), lock(disk).expect("the lock"), options)
        .map_err(|(e, _)| e)
        .expect("opens");
    let (fetch, _control) = FakeFetch::new(base());
    opened.serve_cache(Box::new(fetch), boot);
    let mut store = opened.start_with(None, Mutants(mutants)).expect("started");
    // Imported, and seen to go on (`tests/imports.rs`).
    store.as_if_imported();
    store
}

/// [`start_cut_cache_on`] a new volume and region: its first start, so
/// no intent map is trusted.
fn start_cut_cache(seed: u64, mutants: u128) -> InPlace<SimDisk> {
    start_cut_cache_on(&cut_cache_disk(seed), &super::cuts::region(), mutants)
}

/// No cut holds an absent block, and none is abandoned over one (M3.1c;
/// the amendments of 149fdbe). This test pinned the rule they withdrew,
/// "an absent block in a map is a defect; abandon the cut" (F7 of
/// #198's review), and is changed on purpose: under D7 an abandoned
/// cut's map passes to the next cut, so that rule would abandon cut
/// after cut. An absent block holds the base's content. A write into one
/// under a held cut copies nothing, and the cut, kept, leaves the block
/// out: after the first start, and after a mismatch, whose next cut is a
/// delta of every present block onto the present map's base.
///
/// The copies still refuse an absent block, but only as a guard: a
/// state that counted one in a cut is a defect. Each defect is planted:
/// the mismatch that counts every block lets the copies refuse, and the
/// cut is abandoned; with the copies' own defect too, the cut keeps the
/// image's zeros where the base's block was.
#[test]
fn no_cut_is_abandoned_over_an_absent_block() {
    for (mutants, mismatch, kept, base_in_cut) in [
        (0, false, true, true),
        (0, true, true, true),
        (Mutants::CACHE_MISMATCH_COUNTS_ABSENT, true, false, false),
        (
            Mutants::CACHE_MISMATCH_COUNTS_ABSENT | Mutants::CACHE_COPIES_READ_ABSENT,
            true,
            true,
            false,
        ),
    ] {
        let mut store = start_cut_cache(47, mutants);
        assert!(run(&mut store, 1, write_op(100, 1, 0x64)).result.is_ok());
        if mismatch {
            super::cuts::group(&mut store, 10, 7, 70);
            assert!(!store.abandon_all_cuts().is_empty());
        }
        super::cuts::group(&mut store, 11, 8, 80);
        let number = store.held_cuts().last().expect("a held cut").number;
        // A write into block 102, absent, after the cut's instant.
        assert!(run(&mut store, 2, write_op(102, 1, 0x66)).result.is_ok());
        let held = store.held_cuts().iter().any(|cut| cut.number == number);
        assert_eq!(held, kept, "mutants {mutants:#x}, mismatch {mismatch}");
        if !kept {
            continue;
        }
        let mut buf = Buf::filled(1, 0xEE);
        let read = store.read_cut(number, 102, &mut buf).ok();
        if base_in_cut {
            // Absent in the cut: the base's.
            assert_eq!(read, Some(false), "mutants {mutants:#x}");
        } else {
            // The defect: the image's zeros, where the base's block was.
            assert_eq!(read, Some(true), "mutants {mutants:#x}");
            assert_eq!(buf.to_vec(), vec![0; BLOCK_USIZE]);
            assert_ne!(buf.to_vec(), base_of(102));
        }
    }
}

/// A mismatch on a `cache` volume makes the next cut a delta of every
/// present block onto the present map's base (M3.1c, the delta rule):
/// the cut counts the whole volume as a whole cut does, so its upload
/// needs no row's cut, and its map is every block present when the
/// mismatch was taken, a write's or a fill's, and the writes after it,
/// and no absent block. The defect counts every block, as on a volume
/// that is not `cache`.
#[test]
fn a_mismatch_on_a_cache_volume_cuts_every_present_block() {
    for (mutants, present_only) in [(0, true), (Mutants::CACHE_MISMATCH_COUNTS_ABSENT, false)] {
        let mut store = start_cut_cache(53, mutants);
        // Block 100 present by a write, block 101 by a read's fill, and
        // both go up in the first cut's state; then the mismatch.
        assert!(run(&mut store, 1, write_op(100, 1, 0x64)).result.is_ok());
        assert!(run(&mut store, 2, read_op(101, 1)).result.is_ok());
        super::cuts::group(&mut store, 10, 7, 70);
        let first = store.held_cuts().first().expect("a held cut").number;
        assert_eq!(store.abandon_all_cuts(), vec![first]);
        assert!(run(&mut store, 3, write_op(103, 1, 0x67)).result.is_ok());
        super::cuts::group(&mut store, 11, 8, 80);
        let number = store.held_cuts().first().expect("a held cut").number;
        assert!(store.cut_is_whole(number), "mutants {mutants:#x}");
        let map = store.cut_map(number);
        if present_only {
            // Nothing was filled after the mismatch: every block present
            // now was present then or written since.
            assert_eq!(map, present_blocks(&store));
            assert!(map.contains(&100) && map.contains(&101) && map.contains(&103));
            // Block 200 is absent: the read's window filled 64 to 127.
            assert!(!map.contains(&200) && !present_blocks(&store).contains(&200));
        } else {
            assert_eq!(map.len() as u64, (1 << 20) / BLOCK, "mutants {mutants:#x}");
        }
    }
}

/// A `cache` volume's cut state taken up by a start in the same boot
/// is a `cache` volume's too: a mismatch after the start makes the next
/// cut a delta of the present blocks, and not of every block (M3.1c).
#[test]
fn a_cache_state_taken_up_cuts_only_present_blocks_after_a_mismatch() {
    let disk = cut_cache_disk(67);
    let region = super::cuts::region();
    let mut store = start_cut_cache_on(&disk, &region, 0);
    assert!(run(&mut store, 1, write_op(100, 1, 0x64)).result.is_ok());
    super::cuts::group(&mut store, 10, 7, 70);
    drop(store);
    disk.kill();
    let mut store = start_cut_cache_on(&disk, &region, 0);
    assert_eq!(store.cuts_at_start(), Some(&CutsTakenUp::TakenUp));
    assert!(!store.abandon_all_cuts().is_empty());
    assert!(run(&mut store, 2, write_op(103, 1, 0x67)).result.is_ok());
    super::cuts::group(&mut store, 11, 8, 80);
    let number = store.held_cuts().first().expect("a held cut").number;
    assert!(store.cut_is_whole(number));
    let map = store.cut_map(number);
    assert_eq!(map, present_blocks(&store));
    assert!(map.contains(&100) && map.contains(&103) && !map.contains(&200));
}

/// A `cache` volume's start in another boot begins its cut state anew
/// and trusts its intent map: the present blocks of the regions the map
/// names count as changed since the map's base, as on any volume, and
/// the first cut is a delta onto it, not a whole one. A mismatch after
/// it makes the next cut a delta of every present block, and not of
/// every block (M3.1c).
#[test]
fn a_cache_state_begun_with_an_intent_map_cuts_only_present_blocks_after_a_mismatch() {
    let disk = cut_cache_disk(71);
    let mut store = start_cut_cache_on(&disk, &super::cuts::region(), 0);
    assert!(run(&mut store, 1, write_op(5, 1, 0x55)).result.is_ok());
    super::cuts::group(&mut store, 10, 7, 70);
    assert!(store.release_cut(1));
    assert!(run(&mut store, 2, write_op(150, 1, 0x66)).result.is_ok());
    super::cuts::group(&mut store, 11, 8, 80);
    drop(store);
    disk.power_cut(crate::sim::KeepAll);
    let mut store = start_cut_cache_in(&disk, &super::cuts::region(), 0, LATER);
    assert!(matches!(store.cuts_at_start(), Some(CutsTakenUp::Begun(_))));
    assert!(matches!(
        store.intent_at_start(),
        Some(IntentAtStart::TakenUp { .. })
    ));
    super::cuts::group(&mut store, 12, 9, 90);
    let first = store.held_cuts().first().expect("a held cut").number;
    assert!(!store.cut_is_whole(first));
    assert!(store.cut_map(first).contains(&150));
    assert!(!store.abandon_all_cuts().is_empty());
    assert!(run(&mut store, 3, write_op(103, 1, 0x67)).result.is_ok());
    super::cuts::group(&mut store, 13, 10, 100);
    let number = store.held_cuts().first().expect("a held cut").number;
    assert!(store.cut_is_whole(number));
    let map = store.cut_map(number);
    assert_eq!(map, present_blocks(&store));
    assert!(map.contains(&5) && map.contains(&150) && map.contains(&103));
    assert!(!map.contains(&200));
}

/// A `cache` volume's start that trusts no intent map (here its first)
/// begins a state whose first cut is a delta of every present block
/// onto the present map's base: it counts the whole volume, so its
/// upload needs no row's cut, and holds only present blocks (M3.1c).
/// The defect begins it as a delta onto the intent map's base, which a
/// map begun anew does not name: its upload would find the row a
/// mismatch.
#[test]
fn a_cache_volumes_start_with_no_intent_map_cuts_onto_the_present_base() {
    for (mutants, whole) in [(0, true), (Mutants::CACHE_BEGIN_NOT_WHOLE, false)] {
        let mut store = start_cut_cache(59, mutants);
        assert!(run(&mut store, 1, write_op(100, 1, 0x64)).result.is_ok());
        assert!(run(&mut store, 2, read_op(101, 1)).result.is_ok());
        super::cuts::group(&mut store, 10, 7, 70);
        let number = store.held_cuts().first().expect("a held cut").number;
        assert_eq!(store.cut_is_whole(number), whole, "mutants {mutants:#x}");
        // The writes' blocks, and not the fill's: a fill is no change.
        let map = store.cut_map(number);
        assert!(map.contains(&100) && !map.contains(&101), "{map:?}");
        let present = present_blocks(&store);
        assert!(map.iter().all(|block| present.contains(block)), "{map:?}");
    }
}

/// A cut of a `cache` volume leaves an absent block out of what it
/// reads for an upload, and never reads it from the image (M3.1c): the
/// block holds the base's content, which the image does not. No map
/// holds one while the state holds present blocks only; the begin's
/// defect, which counts every block, puts them in. With the slice's own
/// defect too, the upload would carry the image's zeros for them.
#[test]
fn a_cut_read_for_an_upload_leaves_out_an_absent_block() {
    for (mutants, absent_read) in [
        (Mutants::CACHE_CUT_READS_ABSENT, false),
        (
            Mutants::CACHE_CUT_READS_ABSENT | Mutants::CACHE_CUT_SLICE_READS_ABSENT,
            true,
        ),
    ] {
        let mut store = start_cut_cache(61, mutants);
        assert!(run(&mut store, 1, write_op(100, 1, 0x64)).result.is_ok());
        super::cuts::group(&mut store, 10, 7, 70);
        let number = store.held_cuts().first().expect("a held cut").number;
        assert!(store.cut_map(number).contains(&102), "the defect's map");
        let mut read = Vec::new();
        let mut from = 0;
        loop {
            let mut buf = Buf::filled(64, 0xEE);
            let slice = store.read_cut_from(number, from, &mut buf).expect("read");
            read.extend(slice.blocks.iter().copied());
            match slice.next {
                Some(next) => from = next,
                None => break,
            }
        }
        assert!(read.contains(&100), "mutants {mutants:#x}");
        assert_eq!(read.contains(&102), absent_read, "mutants {mutants:#x}");
        if !absent_read {
            assert_eq!(read, present_blocks(&store));
        }
    }
}

/// The start does not read a label's ring that has an absent block
/// from the image, where the base's content is not: the ring stays
/// unknown, as one that could not be read does. Once every block of the
/// rings is present (read, so filled), the next start reads them.
#[test]
fn a_cache_volume_reads_no_ring_that_is_absent() {
    let disk = cache_disk(41, 0);
    let (store, _control) = start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("started");
    let rings = store.cuts.rings();
    assert_eq!(store.rings_unread().len(), rings.len());
    for (_, why) in store.rings_unread() {
        assert!(why.contains("absent on a cache volume"), "{why}");
    }
    // The defect reads them from the image, and knows nothing amiss.
    let (planted, _control) = {
        drop(store);
        disk.kill();
        start_cache(
            &disk,
            Mutants::CACHE_READ_ABSENT_FROM_IMAGE,
            IoMode::default(),
            BOOT,
            false,
        )
        .expect("started")
    };
    assert!(planted.rings_unread().is_empty());
    drop(planted);
    disk.kill();
    let (mut store, _control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("started");
    for (i, &(offset, len)) in rings.iter().enumerate() {
        let done = run(
            &mut store,
            100 + i as u64,
            Op::Read {
                offset,
                buf: Buf::zeroed((len / BLOCK) as usize),
            },
        );
        assert!(done.result.is_ok(), "ring at {offset}: {:?}", done.result);
    }
    drop(store);
    disk.kill();
    let (store, _control) = start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("started");
    assert!(
        store.rings_unread().is_empty(),
        "{:?}",
        store.rings_unread()
    );
}

/// The open refuses a `cache` volume whose map is missing or torn, and
/// the start one given no fetch; a `complete` volume's creation leaves
/// no map, and a `cache` volume cannot be made with a base or zeros.
#[test]
fn a_cache_volume_starts_only_with_its_map_and_a_fetch() {
    let disk = cache_disk(5, 0);
    let opened = opened(&disk, false, IoMode::default()).expect("opens");
    assert_eq!(opened.volume().policy, crate::volume::Policy::Cache);
    match opened.start_with(None, Mutants(0)) {
        Err(StartError::Present(_)) => {}
        other => panic!("started with no fetch: {:?}", other.map(|_| ())),
    }
    disk.kill();
    // Every copy of the header torn.
    for copy in 0..3 {
        disk.corrupt(PRESENT_NAME, copy * 4096 + 100, 0xff)
            .expect("corrupts");
    }
    match opened_err(&disk) {
        OpenError::Present(why) => assert!(why.contains("page 0"), "{why}"),
        other => panic!("{other}"),
    }
    // A file longer than its shape, which this version does not write,
    // is refused before its pages are read (nit 4 of #198's review).
    {
        let mut file = disk.open(PRESENT_NAME).expect("opens");
        let len = file.len().expect("a length");
        file.write_at(len, &[0; 4096]).expect("extends");
    }
    match opened_err(&disk) {
        OpenError::Present(why) => assert!(why.contains("another volume length"), "{why}"),
        other => panic!("{other}"),
    }
    disk.remove(PRESENT_NAME).expect("removes");
    match opened_err(&disk) {
        OpenError::Present(why) => assert!(why.contains("missing"), "{why}"),
        other => panic!("{other}"),
    }
    let other = SimDisk::new(6);
    other.set_block_size(Some(4096));
    let config = VolumeConfig {
        volume: *b"a cache volume..",
        size_mib: 1,
        base: Base::Pattern(1),
        write_unit: 4096,
    };
    assert!(matches!(
        create_cache(&other, &config, COMMIT),
        Err(OpenError::InvalidConfig)
    ));
    let config = VolumeConfig {
        base: Base::Empty,
        ..config
    };
    create(&other, &config).expect("a complete volume");
    assert!(!other
        .list()
        .expect("lists")
        .iter()
        .any(|name| name == PRESENT_NAME));
}

/// A fetch that takes 100 ms, as a GET from a distant store does, delays
/// no read or write of present blocks: the store asks for it and goes
/// on, and no thread that serves requests waits for it (the lead's
/// ruling on M3.1b). The defect waits for it on the queue's thread.
fn a_slow_fetch_delays(mutants: u128) -> Result<(), String> {
    let disk = cache_disk(11, 0);
    let (mut store, control) = start_cache(&disk, mutants, IoMode::default(), BOOT, false)?;
    for (id, block) in [(1, 10), (2, 11)] {
        if run(&mut store, id, write_op(block, 1, 0x77))
            .result
            .is_err()
        {
            return Err("a write failed".into());
        }
    }
    control.delay(Some(Duration::from_millis(100)));
    let mut done = Vec::new();
    submit(&mut store, 3, read_op(300, 1));
    submit(&mut store, 4, read_op(10, 1));
    submit(&mut store, 5, write_op(11, 1, 0x78));
    let read = completed(&mut store, &mut done, 4);
    let write = completed(&mut store, &mut done, 5);
    let present_done = std::time::Instant::now();
    if read.buf.map(|b| b.to_vec()) != Some(vec![0x77; BLOCK_USIZE]) || write.result.is_err() {
        return Err("the present block's read or write went wrong".into());
    }
    let absent = completed(&mut store, &mut done, 3);
    if absent.buf.map(|b| b.to_vec()) != Some(base_of(300)) {
        return Err("the absent block read other than the base".into());
    }
    match control.ended_at().first() {
        Some(&ended) if present_done < ended => Ok(()),
        Some(_) => Err("the present block's read and write ended after the fetch".into()),
        None => Err("no fetch ended".into()),
    }
}

#[test]
fn a_slow_fetch_delays_no_request_on_present_blocks() {
    a_slow_fetch_delays(0).expect("not delayed");
}

#[test]
fn the_slow_fetch_test_notices_a_wait_on_the_queues_thread() {
    assert_eq!(
        a_slow_fetch_delays(Mutants::CACHE_WAITS_FOR_FETCH),
        Err("the present block's read and write ended after the fetch".to_owned())
    );
}

/// A miss fetches the window of the read-ahead that holds it (M3.1b;
/// the lead's (b): 256 KiB by default), less what is present or being
/// fetched, and the volume's end bounds it.
#[test]
fn a_miss_fetches_the_window_around_it() {
    let disk = cache_disk(9, 0);
    let (mut store, control) =
        start_cache_with(&disk, 0, IoMode::default(), BOOT, false, None).expect("starts");
    assert_eq!(content(&mut store, 70).expect("reads"), base_of(70));
    assert_eq!(control.asked(), vec![(64, 64)], "256 KiB, aligned");
    // The window is filled: a read in it asks nothing more.
    assert_eq!(content(&mut store, 127).expect("reads"), base_of(127));
    assert_eq!(control.asked().len(), 1);
    // A present block in a window is left out of its fetch.
    let done = run(&mut store, 1, write_op(130, 1, 0x5a));
    assert!(done.result.is_ok());
    assert_eq!(content(&mut store, 129).expect("reads"), base_of(129));
    assert_eq!(control.asked()[1..], [(128, 2), (131, 61)]);
    assert_eq!(
        content(&mut store, 130).expect("reads"),
        vec![0x5a; BLOCK_USIZE]
    );
    // A read that spans two windows fetches both; the end of the volume
    // (512 blocks) bounds the last.
    let done = run(&mut store, 2, read_op(447, 2));
    assert!(done.result.is_ok());
    assert_eq!(control.asked()[3..], [(384, 128)]);
    drop(store);
    // 64 KiB, the least the daemon serves with.
    disk.kill();
    let (mut store, control) =
        start_cache_with(&disk, 0, IoMode::default(), LATER, false, Some(64 * 1024))
            .expect("starts");
    assert_eq!(content(&mut store, 20).expect("reads"), base_of(20));
    assert_eq!(control.asked(), vec![(16, 16)]);
    drop(store);
    // 96 KiB, 24 blocks, which do not divide the volume: the last
    // window is cut at its end.
    disk.kill();
    let (mut store, control) =
        start_cache_with(&disk, 0, IoMode::default(), THIRD, false, Some(96 * 1024))
            .expect("starts");
    assert_eq!(content(&mut store, 510).expect("reads"), base_of(510));
    assert_eq!(control.asked(), vec![(504, 8)]);
}

/// A window the store does not take refuses the open: under a block,
/// over 1 MiB, or not a whole number of blocks.
#[test]
fn a_read_ahead_out_of_range_refuses_the_open() {
    let disk = cache_disk(10, 0);
    for bytes in [0, BLOCK - 1, BLOCK + 1, 1024 * 1024 + BLOCK] {
        let options = OpenOptions {
            read_ahead: Some(bytes),
            ..OpenOptions::default()
        };
        let lock = lock(&disk).expect("locks");
        match Opened::open_with(disk.clone(), lock, options, Mutants(0)) {
            Err((OpenError::InvalidConfig, _)) => {}
            Err((other, _)) => panic!("{bytes}: {other}"),
            Ok(_) => panic!("{bytes}: opened"),
        }
    }
    for bytes in [BLOCK, 1024 * 1024] {
        let options = OpenOptions {
            read_ahead: Some(bytes),
            ..OpenOptions::default()
        };
        let lock = lock(&disk).expect("locks");
        assert!(Opened::open_with(disk.clone(), lock, options, Mutants(0)).is_ok());
    }
}

/// A map that names no base is refused at the start, and its absent
/// blocks are not read from some other commit (design D8). This version
/// never writes one; the test writes it by hand.
#[test]
fn a_map_that_names_no_base_refuses_the_start() {
    use super::super::present::{PresentMap, Shape};
    let disk = cache_disk(8, 0);
    let identity = opened(&disk, false, IoMode::default())
        .expect("opens")
        .volume()
        .identity;
    disk.kill();
    let shape = Shape::for_volume(identity, 2 * 1024 * 1024 / BLOCK);
    let mut map = PresentMap::new(shape, [0; 16], Mutants(0));
    {
        let mut file = disk.open(PRESENT_NAME).expect("opens");
        for (at, page) in map.write_begin() {
            file.write_at(at, &page).expect("writes");
        }
        file.sync().expect("syncs");
    }
    match start_cache(&disk, 0, IoMode::default(), BOOT, false) {
        Err(why) => assert!(why.contains("no base"), "{why}"),
        Ok(_) => panic!("started with no base"),
    }
}

fn opened_err(disk: &SimDisk) -> OpenError {
    match opened(disk, false, IoMode::default()) {
        Ok(_) => panic!("opened"),
        Err(e) => e,
    }
}

/// A creation cut off after the map was made, before the volume file,
/// leaves leftovers the next creation removes.
#[test]
fn a_creation_cut_off_leaves_a_map_the_next_one_replaces() {
    let disk = SimDisk::new(7);
    disk.set_block_size(Some(4096));
    let config = VolumeConfig {
        volume: *b"a cache volume..",
        size_mib: 1,
        base: Base::Empty,
        write_unit: 4096,
    };
    // The volume file's write is the creation's last.
    disk.fail_write_of(crate::volume::VOLUME_NEW_NAME);
    assert!(create_cache(&disk, &config, COMMIT).is_err());
    disk.clear_faults();
    disk.kill();
    assert!(disk
        .list()
        .expect("lists")
        .iter()
        .any(|name| name == PRESENT_NAME));
    create_cache(&disk, &config, [0x11; 32]).expect("created over the leftovers");
    let (store, _control) = start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("starts");
    assert_eq!(store.cache_base(), Some([0x11; 32]));
}

/// The start in the boot that wrote the marks makes their tentative
/// bits firm; one in another boot drops them and says how many blocks
/// it dropped.
#[test]
fn the_start_takes_the_marks_up_by_the_boot() {
    let disk = cache_disk(8, 0);
    let (mut store, _control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("starts");
    assert_eq!(
        store.cache_figures().expect("cache").taken_up,
        TakenUp::OtherBoot(0)
    );
    write(&mut store, 3, 0x33).expect("writes");
    write(&mut store, 300, 0x30).expect("writes");
    drop(store);
    disk.kill();
    let (mut store, control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("starts");
    assert_eq!(
        store.cache_figures().expect("cache").taken_up,
        TakenUp::SameBoot
    );
    assert_eq!(store.cache_figures().expect("cache").present_blocks, 2);
    assert_eq!(
        content(&mut store, 3).expect("reads"),
        vec![0x33; BLOCK_USIZE]
    );
    assert!(control.asked().is_empty());
    // Firm now, without a flush: the start's sync covered them.
    drop(store);
    disk.power_cut(LoseAll);
    let (mut store, _control) =
        start_cache(&disk, 0, IoMode::default(), LATER, false).expect("starts");
    assert_eq!(
        store.cache_figures().expect("cache").taken_up,
        TakenUp::OtherBoot(0)
    );
    assert_eq!(
        content(&mut store, 300).expect("reads"),
        vec![0x30; BLOCK_USIZE]
    );
    // A write no flush covered, then a start in another boot.
    write(&mut store, 5, 0x55).expect("writes");
    drop(store);
    disk.kill();
    let (mut store, _control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("starts");
    assert_eq!(
        store.cache_figures().expect("cache").taken_up,
        TakenUp::OtherBoot(1)
    );
    assert_eq!(content(&mut store, 5).expect("reads"), base_of(5));
}

/// A start in another boot deallocates the blocks that held only
/// tentative marks, and only those (gap E of #202's review: nothing
/// checked it). The defect keeps them allocated: only space is at
/// stake, so nothing but the image's allocation shows it.
#[test]
fn a_start_in_another_boot_deallocates_the_blocks_it_drops() {
    for mutant in [0, Mutants::CACHE_TAKE_UP_KEEPS_BLOCKS] {
        let disk = cache_disk(60, 0);
        let (mut store, _control) =
            start_cache(&disk, mutant, IoMode::default(), BOOT, false).expect("starts");
        write(&mut store, 3, 0x33).expect("writes");
        assert!(run(&mut store, 10, Op::Flush).result.is_ok(), "flushes");
        // Tentative only: no flush covers it.
        write(&mut store, 5, 0x55).expect("writes");
        drop(store);
        disk.kill();
        let before = disk.stats().deallocated;
        let (mut store, _control) =
            start_cache(&disk, mutant, IoMode::default(), LATER, false).expect("starts");
        assert_eq!(
            store.cache_figures().expect("cache").taken_up,
            TakenUp::OtherBoot(1)
        );
        let deallocated = disk.stats().deallocated - before;
        let want = if mutant == 0 {
            skyzfs_blk::BLOCK_SIZE
        } else {
            0
        };
        assert_eq!(deallocated, want, "mutant {mutant:#x}");
        assert_eq!(content(&mut store, 5).expect("reads"), base_of(5));
        assert_eq!(
            content(&mut store, 3).expect("reads"),
            vec![0x33; BLOCK_USIZE]
        );
    }
}

/// A `cache` volume of 2 MiB on a system whose page is `page` bytes:
/// the disk's write unit, the page and the volume's write unit; the
/// file system's blocks are 4 KiB (the page-size audit, M3.9's
/// preparation).
fn cache_disk_at(seed: u64, page: u64) -> SimDisk {
    let disk = SimDisk::new(seed);
    disk.set_write_unit(page);
    disk.set_page_size(page);
    disk.set_block_size(Some(4096));
    let config = VolumeConfig {
        volume: *b"a cache volume..",
        size_mib: 2,
        base: Base::Empty,
        write_unit: u32::try_from(page).expect("a unit"),
    };
    create_cache(&disk, &config, COMMIT).expect("a cache volume");
    disk
}

/// [`start_cache`] with `more` planted for the start, acknowledging a
/// failure where the start without refuses.
fn start_cache_planted(
    disk: &SimDisk,
    boot: [u8; 16],
    more: u32,
) -> Result<(InPlace<SimDisk>, FakeControl), String> {
    start_cache_planted_io(disk, boot, more, IoMode::default())
}

/// [`start_cache_planted`] with I/O `io`.
fn start_cache_planted_io(
    disk: &SimDisk,
    boot: [u8; 16],
    more: u32,
    io: IoMode,
) -> Result<(InPlace<SimDisk>, FakeControl), String> {
    let once = |acknowledge: bool| {
        let options = OpenOptions {
            acknowledge_failure: acknowledge,
            io,
            read_ahead: Some(BLOCK),
            ..OpenOptions::default()
        };
        let lock = lock(disk).map_err(|e| e.to_string())?;
        let mut opened = Opened::open_with(disk.clone(), lock, options, Mutants(0))
            .map_err(|(e, _)| e.to_string())?;
        opened.plant_more(more);
        let (fetch, control) = FakeFetch::new(base());
        opened.serve_cache(Box::new(fetch), boot);
        let store = opened
            .start_with(None, Mutants(0))
            .map_err(|e| e.to_string())?;
        Ok((store, control))
    };
    once(false).or_else(|_: String| once(true))
}

/// The page-size audit (M3.9's preparation): on a system of 16 or
/// 64 KiB pages, a start in another boot deallocates the dropped blocks
/// in whole write units only. Block 40 is written and flushed, firm;
/// block 41, in the same unit, and blocks 48 to 63, a whole unit of
/// either size, are written with no flush, and kept as the power goes,
/// their marks tentative. The start in a later boot is cut short by a
/// power cut that leaves garbage where a write was not synced, after
/// each of its first writes, and once not at all: the start after it
/// reads block 40 as written, 41 and 48 as the base. A whole start
/// deallocates the 16 blocks, 64 KiB, and leaves block 41's unit.
///
/// Mutant: the deallocation a block at a time, 4 KiB put back
/// ([`MoreMutants::TAKE_UP_PUNCHES_PARTIAL_UNITS`]): block 41 punched
/// alone, its unit rewritten below, and block 40 garbage after a cut.
fn take_up_in_units(page: u64, more: u32) -> Result<(), String> {
    let range = |first: u64, count: u64, byte: u8| Op::Write {
        offset: first * BLOCK,
        data: Buf::filled(count as usize, byte),
    };
    for halt in (0..8).map(Some).chain([None]) {
        for seed in 0..8 {
            let at = format!("page {page}, seed {seed}, halt {halt:?}");
            let disk = cache_disk_at(300 + seed, page);
            let (mut store, _control) = start_cache_planted(&disk, BOOT, more)?;
            write(&mut store, 40, 0x40).map_err(|e| format!("{at}: {e:?}"))?;
            if run(&mut store, 10, Op::Flush).result.is_err() {
                return Err(format!("{at}: the flush"));
            }
            write(&mut store, 41, 0x41).map_err(|e| format!("{at}: {e:?}"))?;
            if run(&mut store, 11, range(48, 16, 0x48)).result.is_err() {
                return Err(format!("{at}: the write of 48 to 63"));
            }
            drop(store);
            disk.power_cut(crate::sim::KeepAll);
            let before = disk.stats().deallocated;
            if let Some(halt) = halt {
                disk.halt_after(halt);
            }
            let started = start_cache_planted(&disk, LATER, more);
            if halt.is_none() {
                let (store, _control) = started.map_err(|e| format!("{at}: {e}"))?;
                if store.cache_figures().map(|f| f.taken_up) != Some(TakenUp::OtherBoot(17)) {
                    return Err(format!("{at}: taken up {:?}", store.cache_figures()));
                }
                let deallocated = disk.stats().deallocated - before;
                if deallocated != 16 * BLOCK {
                    return Err(format!("{at}: {deallocated} bytes deallocated"));
                }
            } else {
                drop(started);
            }
            disk.power_cut(SeededCut::with_garbage(seed));
            let (mut store, _control) = start_cache_planted(&disk, THIRD, more)?;
            let got = content(&mut store, 40).map_err(|e| format!("{at}: {e:?}"))?;
            if got != vec![0x40; BLOCK_USIZE] {
                return Err(format!("{at}: block 40 lost what was written"));
            }
            for block in [41, 48, 63] {
                if content(&mut store, block).map_err(|e| format!("{at}: {e:?}"))? != base_of(block)
                {
                    return Err(format!("{at}: block {block} is not the base"));
                }
            }
        }
    }
    Ok(())
}

/// The page-size audit (M3.9's preparation): on a system of 16 or
/// 64 KiB pages, a `cache` volume's fills, writes and flushes keep what
/// was promised across a power cut that leaves garbage where nothing
/// was synced. Block 40 is written and flushed; block 41, in its unit,
/// is filled by a read; block 42 is written, block 43 filled, and the
/// power cut before or after a flush: after it, 40 to 43 read as
/// written or as the base, 40 always as written, and 42 as written
/// where the flush was answered. It rests on direct I/O, as a
/// `complete` volume's durability does on large pages (decision D6).
///
/// Mutant: the I/O through the page cache, which the store does only
/// in tests: a fill's write rewrites its page, block 40's bytes with
/// it, and a cut with garbage reaches them.
fn cache_on_large_pages(page: u64, seed: u64, flushed: bool, io: IoMode) -> Result<(), String> {
    let at = format!("page {page}, seed {seed}, flushed {flushed}");
    let disk = cache_disk_at(400 + seed, page);
    let (mut store, _control) = start_cache_planted_io(&disk, BOOT, 0, io)?;
    write(&mut store, 40, 0x40).map_err(|e| format!("{at}: {e:?}"))?;
    if run(&mut store, 10, Op::Flush).result.is_err() {
        return Err(format!("{at}: the flush"));
    }
    if content(&mut store, 41).map_err(|e| format!("{at}: {e:?}"))? != base_of(41) {
        return Err(format!("{at}: the fill of 41"));
    }
    write(&mut store, 42, 0x42).map_err(|e| format!("{at}: {e:?}"))?;
    if content(&mut store, 43).map_err(|e| format!("{at}: {e:?}"))? != base_of(43) {
        return Err(format!("{at}: the fill of 43"));
    }
    if flushed && run(&mut store, 11, Op::Flush).result.is_err() {
        return Err(format!("{at}: the second flush"));
    }
    drop(store);
    disk.power_cut(SeededCut::with_garbage(seed));
    let (mut store, _control) = start_cache_planted_io(&disk, LATER, 0, io)?;
    for (block, written) in [(40, Some(0x40)), (41, None), (42, Some(0x42)), (43, None)] {
        let got = content(&mut store, block).map_err(|e| format!("{at}: {e:?}"))?;
        let base = base_of(block);
        let ok = match written {
            Some(byte) if block == 40 || flushed => got == vec![byte; BLOCK_USIZE],
            Some(byte) => got == vec![byte; BLOCK_USIZE] || got == base,
            None => got == base,
        };
        if !ok {
            return Err(format!(
                "{at}: block {block} is neither written nor the base"
            ));
        }
    }
    Ok(())
}

#[test]
fn a_cache_volume_on_large_pages_keeps_what_was_flushed() {
    for page in [16 << 10, 64 << 10] {
        let mut caught = Vec::new();
        for seed in 0..24 {
            for flushed in [false, true] {
                for io in [IoMode::default(), OTHER_IO[0], OTHER_IO[1]] {
                    cache_on_large_pages(page, seed, flushed, io)
                        .unwrap_or_else(|e| panic!("{io:?}: {e}"));
                }
                let buffered = cache_on_large_pages(page, seed, flushed, OTHER_IO[2]);
                caught.extend(buffered.err());
            }
        }
        // Through the page cache the map's own pages can be lost too,
        // and the start refuses; block 40 lost is the one asked for.
        assert!(
            caught.iter().any(|said| said.contains("block 40")),
            "page {page}: the page cache not caught: {caught:?}"
        );
    }
}

#[test]
fn a_start_in_another_boot_deallocates_whole_write_units_only() {
    for page in [16 << 10, 64 << 10] {
        take_up_in_units(page, 0).unwrap_or_else(|e| panic!("{e}"));
        let said = take_up_in_units(page, MoreMutants::TAKE_UP_PUNCHES_PARTIAL_UNITS)
            .expect_err("the mutant caught");
        assert!(said.contains("block 40 lost"), "page {page}: {said}");
    }
}

/// A block is marked present only after its write has returned: a
/// death between the two leaves the block absent, and the start in the
/// same boot, which trusts the tentative marks, reads the base there.
/// The machine stops after the first write of the request (`halt_after`)
/// and the process dies: what was written stays, as after a kill at that
/// point. The defect marks before it writes, and the start reads the
/// image's hole, which is neither the base nor the write.
#[test]
fn a_death_between_the_write_and_its_mark_leaves_the_block_absent() {
    for mutant in [0, Mutants::CACHE_MARK_BEFORE_WRITE] {
        let disk = cache_disk(53, 0);
        let io = IoMode::for_tests(true, 0);
        let (mut store, _control) = start_cache(&disk, mutant, io, BOOT, false).expect("starts");
        disk.halt_after(1);
        let done = run(&mut store, 1, write_op(77, 1, 0x77));
        assert!(done.result.is_err(), "the machine stopped under the write");
        drop(store);
        disk.kill();
        disk.clear_faults();
        let (mut store, _control) = start_cache(&disk, 0, io, BOOT, false).expect("starts");
        assert_eq!(
            store.cache_figures().expect("cache").taken_up,
            TakenUp::SameBoot
        );
        let got = content(&mut store, 77).expect("reads");
        let fine = got == base_of(77) || got == vec![0x77; BLOCK_USIZE];
        if mutant == 0 {
            assert!(fine, "block 77 is neither the base nor the write");
        } else {
            assert!(!fine, "the defect is not noticed");
        }
    }
}

/// The blocks a program works in: across the map's two chunks.
const FIRST: u64 = 250;
const WINDOW_BLOCKS: u64 = 12;

/// One step of a random program on a `cache` volume.
#[derive(Debug, Clone, Copy)]
enum CacheStep {
    Write { block: u64, count: u64, byte: u8 },
    Zeroes { block: u64, count: u64 },
    Read { block: u64, count: u64 },
    Flush,
    Poll,
    Hold(bool),
    Kill,
}

fn cache_steps(seed: u64, n: usize) -> Vec<CacheStep> {
    let mut rng = seed | 1;
    let mut next = move || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    (0..n)
        .map(|_| {
            let z = next();
            let count = 1 + (z >> 8) % 3;
            let block = FIRST + (z >> 16) % (WINDOW_BLOCKS - count + 1);
            match z % 16 {
                0..=4 => CacheStep::Write {
                    block,
                    count,
                    byte: (z >> 24) as u8 | 1,
                },
                5 => CacheStep::Zeroes { block, count },
                6..=8 => CacheStep::Read { block, count },
                9..=10 => CacheStep::Flush,
                11 | 12 => CacheStep::Poll,
                13 => CacheStep::Hold((z >> 30) % 2 == 0),
                _ => CacheStep::Kill,
            }
        })
        .collect()
}

/// How a program on a `cache` volume ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CacheEnding {
    /// A death of the daemon; the start is in the same boot.
    Death,
    /// The simulated disk's power cut; the start is in another boot.
    Cut,
    /// The image's writes fail from a step drawn from the seed: the
    /// volume fails, the daemon dies, and the start, in the same boot,
    /// acknowledges the failure.
    Failure,
    /// As `Failure`, but every sync fails instead, and a failed sync
    /// may drop what it did not write from the kernel's cache, as
    /// kernels do: what a tentative mark names may be gone with no
    /// power cut.
    SyncFailure,
}

const ENDINGS: [CacheEnding; 4] = [
    CacheEnding::Death,
    CacheEnding::Cut,
    CacheEnding::Failure,
    CacheEnding::SyncFailure,
];

/// A program on a `cache` volume, its ending, a start and a read of
/// every block of the window. Each block holds a version the
/// volatile-cache disk explains (`volatile_cache_explains`): its base
/// until a write, and what a completed flush, or a start, covered is
/// there or newer. After a death no version is lost at all.
fn cache_holds(seed: u64, ending: CacheEnding, mutants: u128, io: IoMode) -> Result<(), String> {
    let fail_at = matches!(ending, CacheEnding::Failure | CacheEnding::SyncFailure)
        .then_some(seed as usize % 30);
    let mut failing = false;
    let disk = cache_disk(seed, 3);
    let (mut store, mut control) = start_cache(&disk, mutants, io, BOOT, false)?;
    let mut blocks: Vec<Versions> = (FIRST..FIRST + WINDOW_BLOCKS)
        .map(|b| Versions {
            all: vec![base_of(b)],
            floor: 0,
        })
        .collect();
    let at = |block: u64| (block - FIRST) as usize;
    let mut flushes: Vec<(RequestId, Vec<usize>)> = Vec::new();
    let mut done = Vec::new();
    let settle = |done: &mut Vec<Completion>,
                  blocks: &mut Vec<Versions>,
                  flushes: &mut Vec<(RequestId, Vec<usize>)>,
                  failing: bool|
     -> Result<(), String> {
        for completion in done.drain(..) {
            let flush = flushes.iter().position(|(id, _)| *id == completion.id);
            match (completion.result, flush) {
                (Ok(()), Some(i)) => {
                    let (_, marks) = flushes.remove(i);
                    for (block, mark) in blocks.iter_mut().zip(marks) {
                        block.floor = block.floor.max(mark);
                    }
                }
                (Ok(()), None) => {}
                (Err(_), Some(i)) if failing => {
                    flushes.remove(i);
                }
                (Err(_), None) if failing => {}
                (Err(e), _) => return Err(format!("a request failed: {e}")),
            }
        }
        Ok(())
    };
    for (index, step) in cache_steps(seed, 40).into_iter().enumerate() {
        if fail_at == Some(index) {
            failing = true;
            if ending == CacheEnding::Failure {
                disk.fail_write_of(crate::store::HOME_NAME);
            } else {
                disk.fail_sync(0, true);
            }
        }
        let id = index as u64 + 1;
        let request = |op| Request {
            id: RequestId(id),
            op,
        };
        match step {
            CacheStep::Write { block, count, byte } => {
                store
                    .submit(request(write_op(block, count, byte)))
                    .map_err(|e| e.to_string())?;
                for b in block..block + count {
                    blocks[at(b)].all.push(vec![byte; BLOCK_USIZE]);
                }
            }
            CacheStep::Zeroes { block, count } => {
                store
                    .submit(request(Op::WriteZeroes {
                        offset: block * BLOCK,
                        len: count * BLOCK,
                    }))
                    .map_err(|e| e.to_string())?;
                for b in block..block + count {
                    blocks[at(b)].all.push(vec![0; BLOCK_USIZE]);
                }
            }
            // What a read gives is checked at the end: here it only
            // brings fills.
            CacheStep::Read { block, count } => store
                .submit(request(read_op(block, count)))
                .map_err(|e| e.to_string())?,
            CacheStep::Flush => {
                store
                    .submit(request(Op::Flush))
                    .map_err(|e| e.to_string())?;
                flushes.push((RequestId(id), blocks.iter().map(Versions::newest).collect()));
            }
            CacheStep::Poll => {
                store.poll(&mut done);
            }
            CacheStep::Hold(held) => control.hold(held),
            CacheStep::Kill if failing => break,
            CacheStep::Kill => {
                store.poll(&mut done);
                settle(&mut done, &mut blocks, &mut flushes, failing)?;
                drop(store);
                disk.kill();
                flushes.clear();
                (store, control) = start_cache(&disk, mutants, io, BOOT, false)?;
                for block in &mut blocks {
                    block.floor = block.newest();
                }
            }
        }
        settle(&mut done, &mut blocks, &mut flushes, failing)?;
    }
    while store.io_queue().in_flight > 0 {
        store.wait(&mut done, WAIT);
        settle(&mut done, &mut blocks, &mut flushes, failing)?;
    }
    drop(store);
    let boot = match ending {
        CacheEnding::Death => {
            disk.kill();
            BOOT
        }
        CacheEnding::Cut => {
            disk.power_cut(SeededCut::new(seed));
            LATER
        }
        CacheEnding::Failure | CacheEnding::SyncFailure => {
            disk.clear_faults();
            disk.kill();
            BOOT
        }
    };
    if ending == CacheEnding::Death {
        // A death loses nothing the device took: only the newest.
        for block in &mut blocks {
            block.floor = block.newest();
        }
    }
    // The start carries the defects too: some are of the take-up.
    let (mut store, _control) = start_cache(&disk, mutants, io, boot, failing)?;
    for (i, block) in blocks.iter().enumerate() {
        let b = FIRST + i as u64;
        let got = content(&mut store, b).map_err(|e| format!("block {b}: {e}"))?;
        let durable = &block.all[block.floor];
        let since = &block.all[block.floor + 1..];
        if let Err(sector) = volatile_cache_explains(&got, durable, since, false) {
            return Err(format!(
                "seed {seed}: block {b}, sector {sector}: {:#04x}, none of the versions {:?}",
                got[sector * 512],
                block.all[block.floor..]
                    .iter()
                    .map(|v| v[sector * 512])
                    .collect::<Vec<_>>()
            ));
        }
    }
    Ok(())
}

/// Acceptance, N1 on the store: after random programs of writes,
/// write-zeroes, reads that fill, flushes, fetches held and let go, and
/// deaths, ended by a death, a power cut, failed writes or failed
/// syncs, every block
/// of a `cache` volume holds what was promised of it, its base where
/// no write reached it.
#[test]
fn a_cache_volume_keeps_what_was_promised_after_a_death_or_a_power_cut() {
    for io in [IoMode::default(), OTHER_IO[1]] {
        for seed in 1..=120 {
            for ending in ENDINGS {
                if let Err(e) = cache_holds(seed, ending, 0, io) {
                    panic!("{io:?}, {ending:?}: {e}");
                }
            }
        }
    }
}

/// Each defect of the order N1 asks fails the test above. (A read of
/// absent blocks from the image is a defect of the reads during the
/// program, which this test does not check: its own test is
/// `the_read_test_notices_absent_blocks_read_from_the_image`. A mark
/// before its write is noticed only by a death between the two, which
/// the program's deaths, after everything submitted has ended, never
/// fall in: its own test is
/// `a_death_between_the_write_and_its_mark_leaves_the_block_absent`.)
#[test]
fn the_cache_test_notices_each_defect_of_the_order() {
    for mutant in [
        Mutants::CACHE_FIRM_BEFORE_SYNC,
        Mutants::CACHE_ACKNOWLEDGED_TRUSTED,
        Mutants::CACHE_FILL_OVER_PRESENT,
        Mutants::PRESENT_MARK_UNWRITTEN,
        Mutants::PRESENT_TENTATIVE_TRUSTED,
    ] {
        let caught = (1..=120).any(|seed| {
            ENDINGS
                .into_iter()
                .any(|ending| cache_holds(seed, ending, mutant, IoMode::default()).is_err())
        });
        assert!(caught, "the defect {mutant:#x} passed");
    }
}

/// The conformance suite passes on a `cache` volume, every block of
/// which is absent at its creation and read through the fetch: with
/// every capability (the disk's power cuts, each a start in another
/// boot, and a failing log), with one request at a time and with
/// sixteen, on the threads and on the caller's thread, holding cuts and
/// not.
#[test]
fn a_cache_volume_passes_the_conformance_suite() {
    let config = Config {
        cases: 32,
        ..Config::default()
    };
    for io in [IoMode::default(), OTHER_IO[1]] {
        for held_cuts in [false, true] {
            for harness in harnesses_io(0, io) {
                let mut harness = super::harness::InPlaceHarness {
                    cache: true,
                    held_cuts,
                    ..harness
                };
                let report = run_all(&mut harness, &config);
                assert!(report.passed(), "in {harness:?}:\n{report}");
                assert!(report.weaker().is_empty(), "{harness:?}:\n{report}");
            }
        }
    }
}

/// How the start that is cut short begins (F1, F2, F3 and E12 of #198's
/// review).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CutShort {
    /// In the boot that wrote the tentative marks.
    SameBoot,
    /// In another boot.
    OtherBoot,
    /// In the boot that wrote them, acknowledging the failure of a sync
    /// of the image, which may have dropped their data.
    Acknowledging,
    /// As `Acknowledging`, with the store's marker gone: the lifecycle's
    /// note without a marker, which the open acknowledges all the same
    /// (finding C of the next look on #198).
    AcknowledgingUnmarked,
}

/// How the start is cut short at its `k`th step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// The machine stops after `k` writes and syncs (`halt_after`): what
    /// was written stays written.
    Halt,
    /// The sync after `k` syncs fails (`fail_sync`), which may drop what
    /// it was to cover, and the process goes on (finding B of the next
    /// look on #198).
    FailedSync,
}

/// A start of a `cache` volume, cut short at its step `k` as `step`
/// says, on a disk of seed `disk_seed` (which chooses what a failed sync
/// drops), then a death (`cut` is `None`) or a power cut with seed
/// `cut`, then the next start in boot `next`, made as the lifecycle
/// makes it: plain, and acknowledging where the volume is still marked
/// or the lifecycle's note is still there.
/// Before it, with `flushed`: block 5 written and flushed, so firm.
/// Then blocks 3 and 300 written, so tentative, in both chunks of the
/// map and on its one page of slots. Without the flush the only durable
/// copy of that page is its first, the creation's, which a start's write
/// of the page can choose; with it, the flush's is the third. The next
/// start must serve, block 5 must hold its write, and blocks 3 and 300
/// their write or the base. Whether the start was cut short (`false`
/// once `k` is past its last step).
#[allow(clippy::too_many_arguments)]
fn start_cut_short(
    kind: CutShort,
    step: Step,
    flushed: bool,
    disk_seed: u64,
    k: u64,
    cut: Option<u64>,
    next: [u8; 16],
    mutants: u128,
) -> Result<bool, String> {
    let io = IoMode::default();
    let disk = cache_disk(disk_seed, 0);
    let (mut store, _control) = start_cache(&disk, mutants, io, BOOT, false)?;
    if flushed {
        write(&mut store, 5, 0x55).map_err(|e| e.to_string())?;
        run(&mut store, 10, Op::Flush)
            .result
            .map_err(|e| format!("the flush: {e}"))?;
    }
    write(&mut store, 3, 0x33).map_err(|e| e.to_string())?;
    write(&mut store, 300, 0x30).map_err(|e| e.to_string())?;
    if matches!(
        kind,
        CutShort::Acknowledging | CutShort::AcknowledgingUnmarked
    ) {
        disk.fail_sync_of(crate::store::HOME_NAME);
        if run(&mut store, 11, Op::Flush).result.is_ok() {
            return Err("the failing flush succeeded".into());
        }
    }
    drop(store);
    disk.kill();
    disk.clear_faults();
    if kind == CutShort::AcknowledgingUnmarked {
        crate::io::Dir::remove(&disk, crate::volume::MARKER_NAME)
            .and_then(|()| crate::io::Dir::sync(&disk))
            .map_err(|e| format!("removing the marker: {e}"))?;
    }
    let (boot, acknowledge) = match kind {
        CutShort::SameBoot => (BOOT, false),
        CutShort::OtherBoot => (LATER, false),
        CutShort::Acknowledging | CutShort::AcknowledgingUnmarked => (BOOT, true),
    };
    match step {
        Step::Halt => disk.halt_after(k),
        Step::FailedSync => disk.fail_sync(k, false),
    }
    // The open and the start apart: the lifecycle removes its failure
    // note once an open has returned, and until then each start
    // acknowledges it, marker or none.
    let options = OpenOptions {
        acknowledge_failure: acknowledge,
        io,
        ..OpenOptions::default()
    };
    let opened = lock(&disk).map_err(|e| e.to_string()).and_then(|lock| {
        Opened::open_with(disk.clone(), lock, options, Mutants(mutants))
            .map_err(|(e, _)| e.to_string())
    });
    let noted = acknowledge && opened.is_err();
    let short = match opened {
        Ok(mut opened) => {
            let (fetch, _control) = FakeFetch::new(base());
            opened.serve_cache(Box::new(fetch), boot);
            opened.start_with(None, Mutants(mutants)).is_err()
        }
        Err(_) => true,
    };
    match cut {
        None => disk.kill(),
        Some(seed) => disk.power_cut(SeededCut::new(seed)),
    }
    disk.clear_faults();
    let marked = matches!(
        Opened::open(
            disk.clone(),
            lock(&disk).map_err(|e| e.to_string())?,
            OpenOptions::default()
        ),
        Err((OpenError::MarkedFailed, _))
    );
    let (mut store, _control) = start_cache(&disk, mutants, io, next, marked || noted)
        .map_err(|e| format!("the next start is refused: {e}"))?;
    let got = content(&mut store, 5).map_err(|e| format!("block 5: {e}"))?;
    let want = if flushed {
        vec![0x55; BLOCK_USIZE]
    } else {
        base_of(5)
    };
    if got != want {
        return Err(format!(
            "block 5 reads {:#04x}, not what a flush covered",
            got[0]
        ));
    }
    for (block, byte) in [(3, 0x33), (300, 0x30)] {
        let got = content(&mut store, block).map_err(|e| format!("block {block}: {e}"))?;
        if got != base_of(block) && got != vec![byte; BLOCK_USIZE] {
            return Err(format!(
                "block {block} reads {:#04x}, neither the base nor its write",
                got[0]
            ));
        }
    }
    Ok(short)
}

/// Every way a start of a `cache` volume can be cut short, at each of
/// its writes and syncs by a halt and at each of its syncs by a failed
/// sync, then by a death or a power cut, and each next start:
/// in the same boot as the start cut short and in another after a death,
/// in another after a power cut.
fn every_start_cut_short(mutants: u128) -> Result<(), String> {
    const SEEDS: u64 = 24;
    /// The disk's seeds a death after a failed sync is tried with: a
    /// failed sync drops each unsynced sector or not at random, and only
    /// a death keeps the boot, so one seed tries one choice.
    const DISK_SEEDS: u64 = 24;
    let kinds = [
        CutShort::SameBoot,
        CutShort::OtherBoot,
        CutShort::Acknowledging,
        CutShort::AcknowledgingUnmarked,
    ];
    let cases = kinds.into_iter().flat_map(|kind| {
        [Step::Halt, Step::FailedSync]
            .into_iter()
            .flat_map(move |step| [(kind, step, false), (kind, step, true)])
    });
    for (kind, step, flushed) in cases {
        let after_death = match kind {
            CutShort::OtherBoot => LATER,
            CutShort::SameBoot | CutShort::Acknowledging | CutShort::AcknowledgingUnmarked => BOOT,
        };
        let mut k = 0;
        loop {
            let disk_seeds = match step {
                Step::Halt => 1,
                Step::FailedSync => DISK_SEEDS,
            };
            let deaths = (61..61 + disk_seeds)
                .flat_map(|disk| [(disk, None, after_death), (disk, None, THIRD)]);
            let ends = deaths.chain((1..=SEEDS).map(|seed| (61, Some(seed), THIRD)));
            let mut short = false;
            for (disk, cut, next) in ends {
                short |= start_cut_short(kind, step, flushed, disk, k, cut, next, mutants)
                    .map_err(|e| {
                        format!(
                            "{kind:?}, flushed {flushed}, {step:?} at {k}, disk {disk}, \
                             then {cut:?}: {e}"
                        )
                    })?;
            }
            if !short {
                break;
            }
            k += 1;
            if k > 40 {
                return Err(format!("{kind:?}, {step:?}: the start never ends"));
            }
        }
    }
    Ok(())
}

/// A start of a `cache` volume that dies, is refused or loses the power
/// at any of its writes and syncs leaves the volume as promised for the
/// next start: the firm marks of completed flushes kept, and no
/// tentative mark trusted that the start had stopped trusting (F1, F2,
/// F3 and E12 of #198's review).
#[test]
fn a_start_cut_short_at_any_step_leaves_what_was_promised() {
    if let Err(e) = every_start_cut_short(0) {
        panic!("{e}");
    }
}

/// Each defect of a start's order fails the test above.
#[test]
fn the_start_test_notices_each_defect_of_the_start() {
    for mutant in [
        Mutants::CACHE_ACKNOWLEDGED_TRUSTED,
        Mutants::PRESENT_READ_UNSYNCED,
        Mutants::PRESENT_HEADER_WITH_SLOTS,
        Mutants::CACHE_FIRM_BEFORE_START_SYNC,
        Mutants::CACHE_DISTRUST_UNSYNCED,
        Mutants::PRESENT_SLOTS_HEADER_ONE_SYNC,
        Mutants::CACHE_DISTRUST_IF_MARKED,
    ] {
        assert!(
            every_start_cut_short(mutant).is_err(),
            "the defect {mutant:#x} passed"
        );
    }
}

/// The cut the base-change tests record as pending.
const PENDING: PendingCut = PendingCut {
    cut: CommittedCut {
        state: [0x5a; 16],
        number: 4,
        group: 40,
    },
    token: Some(*b"the pending tokn"),
};
/// The commit those tests advance the base to.
const NEXT: [u8; 32] = [0xc1; 32];

/// Ask for `change` and wait for its end.
fn change_base(store: &mut InPlace<SimDisk>, change: BaseChange) -> io::Result<()> {
    store.change_cache_base(change)?;
    store
        .cache_base_changed(true)
        .unwrap_or_else(|| Err(io::Error::other("no change under way")))
}

/// What the present map names after a power cut that loses every
/// unsynced write, and the next start in another boot.
fn after_a_power_cut(disk: &SimDisk, store: InPlace<SimDisk>, mutants: u128) -> InPlace<SimDisk> {
    drop(store);
    disk.power_cut(crate::sim::LoseAll);
    start_cache(disk, mutants, IoMode::default(), LATER, false)
        .expect("the start after the cut")
        .0
}

/// M3.1c: a change of the base is durable once answered. The pending
/// cut, recorded before a head swap, survives a power cut; the advance
/// after it names the commit as the base and no cut pending. Each
/// defect fails it: an answer with no sync loses the record, and an
/// advance that keeps the pending cut leaves it named.
#[test]
fn a_change_of_the_base_is_durable_once_answered() {
    for mutants in [
        0,
        Mutants::CACHE_BASE_UNSYNCED,
        Mutants::CACHE_ADVANCE_KEEPS_PENDING,
    ] {
        let disk = cache_disk(81, 0);
        let (mut store, _control) =
            start_cache(&disk, mutants, IoMode::default(), BOOT, false).expect("a start");
        assert_eq!(store.cache_pending(), None);
        change_base(&mut store, BaseChange::Pending(PENDING)).expect("recorded");
        assert_eq!(store.cache_pending(), Some(PENDING));
        let mut store = after_a_power_cut(&disk, store, mutants);
        let kept = store.cache_pending() == Some(PENDING);
        assert_eq!(store.cache_base(), Some(COMMIT));
        change_base(&mut store, BaseChange::Advance(NEXT)).expect("advanced");
        let store = after_a_power_cut(&disk, store, 0);
        let advanced = store.cache_base() == Some(NEXT) && store.cache_pending().is_none();
        let caught = !(kept && advanced);
        assert_eq!(caught, mutants != 0, "mutants {mutants:#x}");
    }
}

/// M3.1c: the present map's file takes one sync at a time. A change of
/// the base asked while a flush's map sync is under way syncs after it;
/// a flush whose map sync comes while the header's is under way syncs
/// after that. Each ends, and a power cut after both keeps the pending
/// cut and the flushed write.
#[test]
fn a_change_of_the_base_and_a_flush_take_the_maps_sync_in_turn() {
    for header_first in [false, true] {
        let case = format!("header first: {header_first}");
        let disk = cache_disk(82, 0);
        let (mut store, _control) =
            start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("a start");
        assert!(run(&mut store, 1, write_op(3, 1, 0x33)).result.is_ok());
        disk.hold_syncs_of(PRESENT_NAME);
        let mut done = Vec::new();
        if header_first {
            store
                .change_cache_base(BaseChange::Pending(PENDING))
                .expect("asked");
            assert!(store.cache_base_changed(false).is_none(), "{case}");
            submit(&mut store, 2, Op::Flush);
        } else {
            submit(&mut store, 2, Op::Flush);
            // Until the image's sync has ended and the map's begun.
            let began = std::time::Instant::now();
            while !store.cache.as_ref().is_some_and(|cache| cache.syncing) {
                assert!(began.elapsed() < Duration::from_secs(10), "{case}");
                // No timeout: a wait with one waits for a held sync.
                store.wait(&mut done, Duration::ZERO);
            }
            store
                .change_cache_base(BaseChange::Pending(PENDING))
                .expect("asked");
        }
        for _ in 0..5 {
            store.wait(&mut done, Duration::ZERO);
        }
        assert!(done.is_empty(), "{case}: the flush waits for the map");
        assert!(store.cache_base_changed(false).is_none(), "{case}");
        disk.release_syncs();
        let flushed = completed(&mut store, &mut done, 2);
        assert!(flushed.result.is_ok(), "{case}");
        assert!(
            matches!(store.cache_base_changed(true), Some(Ok(()))),
            "{case}"
        );
        assert!(!store.is_failed(), "{case}");
        let mut store = after_a_power_cut(&disk, store, 0);
        assert_eq!(store.cache_pending(), Some(PENDING), "{case}");
        assert_eq!(
            content(&mut store, 3).expect("read"),
            vec![0x33; BLOCK_USIZE],
            "{case}"
        );
    }
}

/// M3.1c: a change of the base is refused on a volume that is not
/// `cache`, and while the end of the last is not taken; a sync of the
/// header that fails fails the volume, and the change with it.
#[test]
fn a_change_of_the_base_is_refused_or_fails_the_volume() {
    let complete = created_at(84, 0, 4096);
    let mut whole = start(&complete, 0, false).expect("a complete volume");
    assert_eq!(
        whole
            .change_cache_base(BaseChange::Advance(NEXT))
            .map_err(|e| e.kind()),
        Err(io::ErrorKind::InvalidInput)
    );
    assert_eq!(whole.cache_eviction_allowed(), None);
    let disk = cache_disk(83, 0);
    let (mut store, _control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("a start");
    disk.hold_syncs_of(PRESENT_NAME);
    store
        .change_cache_base(BaseChange::Pending(PENDING))
        .expect("asked");
    assert_eq!(
        store
            .change_cache_base(BaseChange::Advance(NEXT))
            .map_err(|e| e.kind()),
        Err(io::ErrorKind::InvalidInput)
    );
    disk.fail_sync_of(PRESENT_NAME);
    disk.release_syncs();
    assert!(matches!(store.cache_base_changed(true), Some(Err(_))));
    assert!(store.is_failed());
    assert!(store.cache_base_changed(true).is_none(), "taken");
    assert!(store.change_cache_base(BaseChange::Advance(NEXT)).is_err());
}

/// The four label areas of a 2 MiB volume, each with the content
/// `skyzfsd clone` would give it: a byte of its own, not the base's.
fn given_labels() -> Vec<(u64, Vec<u8>)> {
    let labels = skyzfs_uberblock::Labels::for_size(2 << 20);
    (0..skyzfs_uberblock::LABELS)
        .filter_map(|label| labels.label_offset(label))
        .enumerate()
        .map(|(i, at)| {
            let len = skyzfs_uberblock::LABEL_SIZE as usize;
            (at, vec![0x51 + i as u8; len])
        })
        .collect()
}

/// A `cache` volume made with blocks given (`skyzfsd clone` gives the
/// four labels before the first serve, M3 notes N2 row 2): they are
/// present and firm when it is made, the first start reads its rings
/// from them, a read of one fetches nothing and returns what was given,
/// and every other block is absent and fetched from the base.
#[test]
fn a_cache_volume_made_with_its_labels_reads_its_rings_at_the_first_start() {
    let disk = SimDisk::new(71);
    disk.set_write_unit(4096);
    disk.set_page_size(4096);
    disk.set_block_size(Some(4096));
    let config = VolumeConfig {
        volume: *b"a cloned volume.",
        size_mib: 2,
        base: Base::Empty,
        write_unit: 4096,
    };
    let given = given_labels();
    let ranges: Vec<(u64, &[u8])> = given.iter().map(|(at, d)| (*at, d.as_slice())).collect();
    create_cache_given(&disk, &config, COMMIT, &ranges, &|_| false).expect("a cache volume");
    // Made and synced: what a power cut leaves is what was given.
    disk.power_cut(LoseAll);
    let (mut store, control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("started");
    assert!(
        store.rings_unread().is_empty(),
        "{:?}",
        store.rings_unread()
    );
    let mut expected: Vec<u64> = given
        .iter()
        .flat_map(|(at, data)| at / BLOCK..(at + data.len() as u64) / BLOCK)
        .collect();
    expected.sort_unstable();
    assert_eq!(present_blocks(&store), expected);
    for (i, (at, data)) in given.iter().enumerate() {
        let done = run(
            &mut store,
            10 + i as u64,
            Op::Read {
                offset: *at,
                buf: Buf::zeroed(data.len() / BLOCK_USIZE),
            },
        );
        assert!(done.result.is_ok(), "{:?}", done.result);
        assert!(done.buf.expect("a buffer").to_vec() == *data, "label {i}");
    }
    assert!(control.asked().is_empty(), "{:?}", control.asked());
    let after = given[1].0 / BLOCK + skyzfs_uberblock::LABEL_SIZE / BLOCK;
    assert_eq!(content(&mut store, after).expect("reads"), base_of(after));
    assert_eq!(control.asked(), [(after, 1)]);
}

/// A bounded `cache` volume (M3.8, step 1) is made as an unbounded one
/// is, with the bound and the parameter it was given in its volume
/// file (version 3), and is served as before: the bound is only
/// recorded. With no bound the file is version 2, as before M3.8.
#[test]
fn a_bounded_cache_volume_records_its_bound_and_is_served_as_before() {
    let config = VolumeConfig {
        volume: *b"a cloned volume.",
        size_mib: 2,
        base: Base::Empty,
        write_unit: 4096,
    };
    let given = given_labels();
    let ranges: Vec<(u64, &[u8])> = given.iter().map(|(at, d)| (*at, d.as_slice())).collect();
    let bound = crate::volume::Bound {
        bytes: 3 << 30,
        dirty_data_max: 1 << 30,
    };
    for (seed, asked) in [(72, Some(bound)), (73, None)] {
        let disk = SimDisk::new(seed);
        disk.set_write_unit(4096);
        disk.set_page_size(4096);
        disk.set_block_size(Some(4096));
        let made = create_cache_bounded(&disk, &config, COMMIT, &ranges, &|_| false, asked)
            .expect("a cache volume");
        assert_eq!(made.bound, asked);
        disk.power_cut(LoseAll);
        let read = crate::volume::Volume::read(&disk).expect("its file");
        assert_eq!(read.policy, crate::volume::Policy::Cache);
        assert_eq!(read.bound, asked);
        let len = disk.open(crate::volume::VOLUME_NAME).expect("open").len();
        assert_eq!(len.expect("len"), if asked.is_some() { 80 } else { 64 });
        let (mut store, control) =
            start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("started");
        assert!(store.rings_unread().is_empty());
        let after = given[1].0 / BLOCK + skyzfs_uberblock::LABEL_SIZE / BLOCK;
        assert_eq!(content(&mut store, after).expect("reads"), base_of(after));
        assert_eq!(control.asked(), [(after, 1)]);
    }
}

/// A given range that is not whole blocks, or not within the volume, is
/// refused with nothing made.
#[test]
fn a_cache_volume_is_not_made_with_a_range_out_of_shape() {
    let config = VolumeConfig {
        volume: *b"a cloned volume.",
        size_mib: 2,
        base: Base::Empty,
        write_unit: 4096,
    };
    let block = vec![0x5a; BLOCK_USIZE];
    for (at, len) in [
        (1, BLOCK_USIZE),
        (0, 100),
        ((2 << 20) - BLOCK, 2 * BLOCK_USIZE),
    ] {
        let disk = SimDisk::new(72);
        disk.set_write_unit(4096);
        disk.set_page_size(4096);
        disk.set_block_size(Some(4096));
        let data = vec![0x5a; len];
        let refused =
            create_cache_given(&disk, &config, COMMIT, &[(0, &block), (at, &data)], &|_| {
                false
            });
        assert!(
            matches!(refused, Err(OpenError::InvalidConfig)),
            "{at} {len}: {:?}",
            refused.map(|_| ())
        );
        assert!(disk.list().expect("list").is_empty(), "{at} {len}");
    }
}

/// A file the caller names as kept beside the volume (`skyzfsd clone`'s
/// record, written first) does not make the creation refuse the
/// directory, and is left as it was; the same file not named, or any
/// other, is refused with nothing made.
#[test]
fn a_cache_volume_is_made_beside_the_files_the_caller_keeps() {
    let config = VolumeConfig {
        volume: *b"a cloned volume.",
        size_mib: 2,
        base: Base::Empty,
        write_unit: 4096,
    };
    let disk_with = |names: &[&str]| {
        let disk = SimDisk::new(73);
        disk.set_write_unit(4096);
        disk.set_page_size(4096);
        disk.set_block_size(Some(4096));
        for name in names {
            let mut file = disk.create(name).expect("a file");
            file.extend(4096).expect("extended");
            file.write_at(0, &[0x6b; 4096]).expect("written");
            file.sync().expect("synced");
        }
        disk.sync().expect("synced");
        disk
    };
    let block = vec![0x5a; BLOCK_USIZE];
    let given: &[(u64, &[u8])] = &[(0, &block)];

    let disk = disk_with(&["clone", "clone.new"]);
    let theirs = |name: &str| name == "clone" || name == "clone.new";
    create_cache_given(&disk, &config, COMMIT, given, &theirs)
        .expect("made beside the caller's files");
    for name in ["clone", "clone.new"] {
        let file = disk.open(name).expect("kept");
        let mut back = vec![0; 4096];
        file.read_at(0, &mut back).expect("read");
        assert!(back.iter().all(|b| *b == 0x6b), "{name} left as it was");
    }
    assert!(crate::volume::Volume::read(&disk).is_ok());

    for (names, beside) in [
        (&["clone"][..], &[][..]),
        (&["clone", "other"][..], &["clone"][..]),
    ] {
        let disk = disk_with(names);
        let refused = create_cache_given(&disk, &config, COMMIT, given, &|name: &str| {
            beside.contains(&name)
        });
        assert!(
            matches!(refused, Err(OpenError::NotEmpty)),
            "{names:?} beside {beside:?}: {:?}",
            refused.map(|_| ())
        );
        let mut left = disk.list().expect("list");
        left.sort_unstable();
        assert_eq!(left, names, "nothing made");
    }
}

/// A directory that gains a file between the creation's first listing
/// and its listing under the lock: `stage` is created at the end of the
/// first [`Dir::list`], as another clone's record being staged
/// beside this one (#221's review at 48d06c9, D1).
struct GainsAFile<'a> {
    inner: &'a SimDisk,
    stage: &'a str,
    lists: std::cell::Cell<u32>,
}

impl Dir for GainsAFile<'_> {
    type File = <SimDisk as Dir>::File;
    type Lock = <SimDisk as Dir>::Lock;
    fn create(&self, name: &str) -> io::Result<Self::File> {
        self.inner.create(name)
    }
    fn open(&self, name: &str) -> io::Result<Self::File> {
        self.inner.open(name)
    }
    fn remove(&self, name: &str) -> io::Result<()> {
        self.inner.remove(name)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.inner.rename(from, to)
    }
    fn list(&self) -> io::Result<Vec<String>> {
        let names = self.inner.list()?;
        self.lists.set(self.lists.get() + 1);
        if self.lists.get() == 1 {
            self.inner.create(self.stage)?;
        }
        Ok(names)
    }
    fn sync(&self) -> io::Result<()> {
        self.inner.sync()
    }
    fn block_size(&self) -> io::Result<u64> {
        self.inner.block_size()
    }
    fn page_size(&self) -> u64 {
        self.inner.page_size()
    }
    fn try_lock(&self) -> io::Result<Self::Lock> {
        self.inner.try_lock()
    }
}

/// The caller's names are asked at every listing, so a file of the
/// caller's kind that appears after the first is still the caller's,
/// and the volume is made (#221's review at 48d06c9, D1: a clone whose
/// record had landed was refused for another clone's staging file). A
/// file that is not the caller's appearing there is refused under the
/// lock, so the later listing is what is asked.
#[test]
fn a_file_of_the_callers_kind_that_appears_while_the_volume_is_made_is_kept() {
    let config = VolumeConfig {
        volume: *b"a cloned volume.",
        size_mib: 2,
        base: Base::Empty,
        write_unit: 4096,
    };
    let block = vec![0x5a; BLOCK_USIZE];
    let given: &[(u64, &[u8])] = &[(0, &block)];
    let theirs = |name: &str| name == "clone" || name.starts_with("clone.new.");
    for (stage, made) in [("clone.new.another", true), ("other", false)] {
        let disk = SimDisk::new(74);
        disk.set_write_unit(4096);
        disk.set_page_size(4096);
        disk.set_block_size(Some(4096));
        disk.create("clone").expect("the record");
        disk.sync().expect("synced");
        let gains = GainsAFile {
            inner: &disk,
            stage,
            lists: std::cell::Cell::new(0),
        };
        let result = create_cache_given(&gains, &config, COMMIT, given, &theirs);
        assert!(
            gains.lists.get() >= 2,
            "{stage}: listed again under the lock"
        );
        if made {
            assert!(result.is_ok(), "{stage}: {:?}", result.map(|_| ()));
            assert!(disk.open(stage).is_ok(), "{stage} left as it was");
        } else {
            assert!(
                matches!(result, Err(OpenError::NotEmpty)),
                "{stage}: {:?}",
                result.map(|_| ())
            );
        }
    }
}

/// N3's count (M3.8, step 2) worked out afresh, not from the store's
/// figures: from the present runs of the store's map, each chunk with a
/// present block its present bytes and at least 256 KiB (so not the
/// image's size on disk), and from the files on `disk`: `copies.img` at
/// its length, and the state, `present.map` and `intent.map` at theirs
/// with the small files' allowance of the least bound.
fn count_afresh(store: &InPlace<SimDisk>, disk: &SimDisk) -> (u64, u64, u64) {
    let mut chunks: std::collections::BTreeMap<u64, u64> = std::collections::BTreeMap::new();
    for block in present_blocks(store) {
        *chunks.entry(block / 256).or_default() += 1;
    }
    let image = chunks.values().map(|&n| (n * BLOCK).max(256 << 10)).sum();
    let len = |name: &str| match disk.open(name) {
        Ok(file) => file.len().expect("its length"),
        Err(e) if e.kind() == io::ErrorKind::NotFound => 0,
        Err(e) => panic!("{name}: {e}"),
    };
    let state = len(PRESENT_NAME) + len(intent::INTENT_NAME) + bound::SMALL_FILES;
    (image, len("copies.img"), state)
}

/// The store's count, by kind.
fn count_kept(store: &InPlace<SimDisk>) -> (u64, u64, u64) {
    let figures = store.cache_figures().expect("a cache volume");
    (figures.used_image, figures.used_copies, figures.used_state)
}

/// The store's count of a `cache` volume (M3 notes, "M3.8: design
/// note", item 1 point 1, build step 2) equals the count worked out
/// afresh ([`count_afresh`]) after writes, fills, a start in another
/// boot that drops tentative marks, copies of held cuts, a release, and
/// copies again into the slots the release freed (the file does not
/// grow, and the count does not either).
#[test]
fn the_stores_count_is_the_count_worked_out_afresh() {
    // Two chunks, no cuts: writes and fills in both, a chunk of fewer
    // than 64 blocks counted at 256 KiB, one of more at its bytes.
    let disk = cache_disk(91, 0);
    let (mut store, _control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("starts");
    assert_eq!(
        count_kept(&store),
        count_afresh(&store, &disk),
        "at the start"
    );
    assert_eq!(count_kept(&store).0, 0);
    assert!(run(&mut store, 1, write_op(3, 1, 0x33)).result.is_ok());
    let (image, _, _) = count_kept(&store);
    assert_eq!(image, 256 << 10, "one block counts 256 KiB, not 4 KiB");
    assert_eq!(count_kept(&store), count_afresh(&store, &disk), "a write");
    assert!(run(&mut store, 2, write_op(300, 100, 0x34)).result.is_ok());
    assert_eq!(
        count_kept(&store),
        count_afresh(&store, &disk),
        "a write of 100"
    );
    assert!(run(&mut store, 3, read_op(450, 4)).result.is_ok());
    assert_eq!(count_kept(&store), count_afresh(&store, &disk), "a fill");
    assert!(run(&mut store, 4, write_op(301, 2, 0x35)).result.is_ok());
    assert_eq!(count_kept(&store), count_afresh(&store, &disk), "present");
    assert_eq!(count_kept(&store).0, (256 << 10) + 104 * BLOCK);
    // Block 3's mark is synced; blocks 500 and 501 are written after the
    // flush, tentative, and a power cut's start in another boot drops
    // them.
    assert!(run(&mut store, 5, Op::Flush).result.is_ok());
    assert!(run(&mut store, 6, write_op(500, 2, 0x36)).result.is_ok());
    assert_eq!(count_kept(&store), count_afresh(&store, &disk), "tentative");
    drop(store);
    disk.power_cut(crate::sim::KeepAll);
    let (store, _control) = start_cache(&disk, 0, IoMode::default(), LATER, false).expect("starts");
    assert_eq!(
        count_kept(&store),
        count_afresh(&store, &disk),
        "another boot"
    );
    assert_eq!(count_kept(&store).0, (256 << 10) + 104 * BLOCK);
    drop(store);

    // One chunk, cuts held: copies, a release, and copies again.
    let disk = cut_cache_disk(93);
    let region = super::cuts::region();
    let mut store = start_cut_cache_on(&disk, &region, 0);
    assert_eq!(
        count_kept(&store),
        count_afresh(&store, &disk),
        "cuts: the start"
    );
    assert!(run(&mut store, 1, write_op(100, 8, 0x64)).result.is_ok());
    super::cuts::group(&mut store, 10, 7, 70);
    assert_eq!(count_kept(&store), count_afresh(&store, &disk), "a cut");
    // The held cut reads blocks 100 to 107: these writes copy them.
    assert!(run(&mut store, 20, write_op(100, 8, 0x65)).result.is_ok());
    let (_, copies, _) = count_kept(&store);
    assert!(copies >= 8 * BLOCK, "copies made: {copies}");
    assert_eq!(count_kept(&store), count_afresh(&store, &disk), "copies");
    // A restart while the copies are held: the start counts
    // `copies.img` as it finds it, not from nothing.
    let held = count_kept(&store);
    drop(store);
    disk.kill();
    let mut store = start_cut_cache_on(&disk, &region, 0);
    assert_eq!(store.cuts_at_start(), Some(&CutsTakenUp::TakenUp));
    assert_eq!(
        count_kept(&store),
        count_afresh(&store, &disk),
        "a restart with copies held"
    );
    assert_eq!(count_kept(&store), held, "a restart with copies held");
    assert!(store.release_cut(1));
    assert_eq!(count_kept(&store), count_afresh(&store, &disk), "a release");
    super::cuts::group(&mut store, 30, 8, 80);
    assert!(run(&mut store, 40, write_op(100, 8, 0x66)).result.is_ok());
    assert_eq!(
        count_kept(&store),
        count_afresh(&store, &disk),
        "copies again"
    );
    assert_eq!(
        count_kept(&store).1,
        copies,
        "the slots freed are taken again"
    );

    // A start that holds no cuts (`serve --serve-without-upload`) still
    // counts `copies.img` and `intent.map`, which are on the disk.
    drop(store);
    disk.kill();
    let (store, _control) = start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("starts");
    assert!(store.held_cuts().is_empty());
    let (_, unheld_copies, unheld_state) = count_kept(&store);
    assert_eq!(unheld_copies, copies, "no cuts held: copies.img counted");
    assert!(
        unheld_state > len_of_present(&store) + bound::SMALL_FILES,
        "no cuts held: intent.map counted"
    );
    assert_eq!(
        count_kept(&store),
        count_afresh(&store, &disk),
        "a start that holds no cuts"
    );
}

/// The present map's file length of `store`'s volume.
fn len_of_present(store: &InPlace<SimDisk>) -> u64 {
    store
        .cache
        .as_ref()
        .expect("a cache volume")
        .map
        .shape()
        .file_len()
}

/// A `cache` volume of 2 MiB on a simulated disk, made with `bound`.
fn bounded_cache_disk(seed: u64, bound: Option<crate::volume::Bound>) -> SimDisk {
    let disk = SimDisk::new(seed);
    disk.set_write_unit(4096);
    disk.set_page_size(4096);
    disk.set_block_size(Some(4096));
    let config = VolumeConfig {
        volume: *b"a cache volume..",
        size_mib: 2,
        base: Base::Empty,
        write_unit: 4096,
    };
    create_cache_bounded(&disk, &config, COMMIT, &[], &|_| false, bound).expect("a cache volume");
    disk
}

/// The store's figures of the bound (M3 notes, "M3.8: design note",
/// item 2, build step 2): the bound the volume file records (0
/// unbounded); `zfs_dirty_data_max` as `serve` last told it (0 not
/// readable, or not told); the floor *F* from that value, or from the
/// one the volume file recorded where none is readable, and the reserve
/// with it; whether the bound is under the least bound with the floor
/// now; and the overshoot, used less the bound where above 0.
#[test]
fn the_store_figures_the_bound_the_floor_and_the_overshoot() {
    const MIB: u64 = 1 << 20;
    let size = 2 * MIB;
    let figures = |store: &InPlace<SimDisk>| store.cache_figures().expect("a cache volume");
    // Unbounded: no bound, no overshoot, never under the floor; the
    // floor and the reserve only where the parameter is told.
    let disk = bounded_cache_disk(95, None);
    let (mut store, _control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("starts");
    let f = figures(&store);
    assert_eq!(
        (
            f.bound,
            f.dirty_data_max,
            f.floor,
            f.reserve,
            f.under_floor,
            f.overshoot
        ),
        (0, 0, 0, 0, false, 0)
    );
    store.set_dirty_data_max(Some(64 * MIB));
    let f = figures(&store);
    assert_eq!(
        (
            f.bound,
            f.dirty_data_max,
            f.floor,
            f.reserve,
            f.under_floor,
            f.overshoot
        ),
        (0, 64 * MIB, 192 * MIB, 192 * MIB, false, 0)
    );
    drop(store);

    // Bounded at exactly the least for the parameter it recorded.
    let recorded = 64 * MIB;
    let least = bound::least(size, recorded).total();
    let disk = bounded_cache_disk(
        96,
        Some(crate::volume::Bound {
            bytes: least,
            dirty_data_max: recorded,
        }),
    );
    let (mut store, _control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("starts");
    let f = figures(&store);
    // Not told: the floor from the value recorded.
    assert_eq!(
        (
            f.bound,
            f.dirty_data_max,
            f.floor,
            f.reserve,
            f.under_floor,
            f.overshoot
        ),
        (least, 0, 192 * MIB, 192 * MIB, false, 0)
    );
    // Raised by a region's worth and a byte: the floor grows by one
    // region, and the bound is under the least now.
    store.set_dirty_data_max(Some(recorded + 1));
    let f = figures(&store);
    assert_eq!(
        (f.dirty_data_max, f.floor, f.under_floor),
        (recorded + 1, 196 * MIB, true)
    );
    store.set_dirty_data_max(Some(recorded / 2));
    let f = figures(&store);
    assert_eq!(
        (f.dirty_data_max, f.floor, f.reserve, f.under_floor),
        (recorded / 2, 96 * MIB, 96 * MIB, false)
    );
    store.set_dirty_data_max(None);
    let f = figures(&store);
    assert_eq!(
        (f.dirty_data_max, f.floor, f.under_floor),
        (0, 192 * MIB, false)
    );
    drop(store);

    // A bound of 1 MiB, under everything (the store serves it all the
    // same; nothing evicts in this step): the overshoot is what is used
    // past it.
    let disk = bounded_cache_disk(
        97,
        Some(crate::volume::Bound {
            bytes: MIB,
            dirty_data_max: recorded,
        }),
    );
    let (mut store, _control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("starts");
    let f = figures(&store);
    assert!(f.under_floor);
    assert_eq!(f.overshoot, 0, "{f:?}");
    for (i, first) in (0..512).step_by(64).enumerate() {
        assert!(run(&mut store, i as u64, write_op(first, 64, 0x42))
            .result
            .is_ok());
    }
    let f = figures(&store);
    let used = f.used_image + f.used_copies + f.used_state;
    assert_eq!(f.used_image, size);
    assert_eq!(f.overshoot, used - MIB, "{f:?}");
}

/// The most overshoot since the start (`cache_overshoot_max`, M3 notes,
/// "M3.8: design note", item 2) keeps the peak: the overshoot rises with
/// writes past the bound, falls when marks are cleared (eviction's
/// clearing, step 4, done here by hand), and rises again less than
/// before; the most stays at the peak throughout, and a new peak raises
/// it. Plants: the most set to the overshoot now (reset by a fall), or
/// never raised.
#[test]
fn the_most_overshoot_keeps_the_peak_after_the_overshoot_falls() {
    const KIB: u64 = 1 << 10;
    let figures = |store: &InPlace<SimDisk>| store.cache_figures().expect("a cache volume");
    // A chunk is 256 blocks, 1 MiB; the volume has two.
    let write = |store: &mut InPlace<SimDisk>, id: u64, blocks: std::ops::Range<u64>| {
        for (i, first) in blocks.step_by(64).enumerate() {
            let done = run(store, id + i as u64, write_op(first, 64, 0x42));
            assert!(done.result.is_ok());
        }
    };
    let disk = bounded_cache_disk(
        98,
        Some(crate::volume::Bound {
            bytes: 256 * KIB,
            dirty_data_max: 64 << 20,
        }),
    );
    let (mut store, _control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("starts");
    // The state alone is under the bound.
    let f = figures(&store);
    assert_eq!((f.used_image, f.overshoot, f.overshoot_max), (0, 0, 0));
    // 1.5 MiB of image: the peak.
    write(&mut store, 0, 0..384);
    let f = figures(&store);
    let peak = f.overshoot;
    assert_eq!(peak, 1536 * KIB + f.used_state - 256 * KIB, "{f:?}");
    assert_eq!(f.overshoot_max, peak, "a rise raises the most");
    // Chunk 0 cleared: the overshoot falls by 1 MiB.
    store
        .cache
        .as_mut()
        .expect("a cache volume")
        .map
        .clear(0, 256);
    let f = figures(&store);
    assert_eq!(f.overshoot, peak - 1024 * KIB, "{f:?}");
    assert_eq!(f.overshoot_max, peak, "a fall leaves the most");
    // Half of chunk 0 again: a rise that stays under the peak.
    write(&mut store, 100, 0..128);
    let f = figures(&store);
    assert_eq!(f.overshoot, peak - 512 * KIB, "{f:?}");
    assert_eq!(f.overshoot_max, peak, "a rise under the peak leaves it");
    // The whole volume: a new peak.
    write(&mut store, 200, 0..512);
    let f = figures(&store);
    assert_eq!(f.overshoot, peak + 512 * KIB, "{f:?}");
    assert_eq!(f.overshoot_max, f.overshoot, "a new peak raises the most");
}

/// A store started over its bound shows the most overshoot at once, not
/// 0 until its first write (the review of #243: the start raises it
/// too). The volume is filled past its bound, flushed and started again:
/// before any request, the most is the overshoot.
#[test]
fn a_store_started_over_its_bound_shows_the_most_overshoot_at_once() {
    const KIB: u64 = 1 << 10;
    let figures = |store: &InPlace<SimDisk>| store.cache_figures().expect("a cache volume");
    let disk = bounded_cache_disk(
        99,
        Some(crate::volume::Bound {
            bytes: 256 * KIB,
            dirty_data_max: 64 << 20,
        }),
    );
    let (mut store, _control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("starts");
    for (i, first) in (0..384).step_by(64).enumerate() {
        let done = run(&mut store, i as u64, write_op(first, 64, 0x42));
        assert!(done.result.is_ok());
    }
    assert!(run(&mut store, 100, Op::Flush).result.is_ok(), "flushes");
    let before = figures(&store).overshoot;
    assert!(before > 0);
    drop(store);
    let (store, _control) = start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("starts");
    let f = figures(&store);
    assert_eq!(f.overshoot, before, "{f:?}");
    assert_eq!(f.overshoot_max, before, "the start raises the most: {f:?}");
}

/// Poll `store` for `ms` milliseconds, gathering what completes.
fn settle_for(store: &mut InPlace<SimDisk>, done: &mut Vec<Completion>, ms: u64) {
    let began = std::time::Instant::now();
    while began.elapsed() < Duration::from_millis(ms) {
        store.wait(done, Duration::from_millis(5));
        std::thread::yield_now();
    }
}

/// A write of an absent block that meets ENOSPC on a `cache` volume is
/// held and not failed (M3.8, step 3): its block stays absent while it
/// is held (it is marked only once written, N1), and the timer that
/// finds room writes it, marks it and answers it.
#[test]
fn a_cache_write_held_for_enospc_is_marked_once_written() {
    for io in [IoMode::default(), IoMode::for_tests(true, 0)] {
        let disk = cache_disk(101, 0);
        let (mut store, _control) = start_cache(&disk, 0, io, BOOT, false).expect("starts");
        let mut done = Vec::new();
        disk.fill_up(crate::store::HOME_NAME);
        submit(&mut store, 1, write_op(5, 1, 0x55));
        settle_for(&mut store, &mut done, 50);
        assert!(done.is_empty(), "{io:?}: answered while held: {done:?}");
        assert_eq!(store.space_figures().hold, Some(Hold::Enospc), "{io:?}");
        assert!(!present_blocks(&store).contains(&5), "{io:?}");
        disk.make_room();
        store.space_timer();
        let c = completed(&mut store, &mut done, 1);
        assert!(c.result.is_ok(), "{io:?}: {:?}", c.result);
        assert!(present_blocks(&store).contains(&5), "{io:?}");
        assert_eq!(content(&mut store, 5), Ok(vec![0x55; BLOCK_USIZE]));
        assert_eq!(store.space_figures().writes_held, 0);
        assert!(!store.is_failed());
    }
}

/// A 1 MiB `cache` volume made with `bound`, started holding cuts, so
/// that it keeps an intent map: the since-cut regions of the fallback.
fn bounded_cut_cache(seed: u64, bound: u64, mutants: u128) -> (SimDisk, InPlace<SimDisk>) {
    let disk = SimDisk::new(seed);
    disk.set_write_unit(4096);
    disk.set_page_size(4096);
    disk.set_block_size(Some(4096));
    let config = VolumeConfig {
        volume: *b"a cache volume..",
        size_mib: 1,
        base: Base::Empty,
        write_unit: 4096,
    };
    let bound = crate::volume::Bound {
        bytes: bound,
        dirty_data_max: 1 << 20,
    };
    create_cache_bounded(&disk, &config, COMMIT, &[], &|_| false, Some(bound))
        .expect("a cache volume");
    let store = start_cut_cache_on(&disk, &super::cuts::region(), mutants);
    (disk, store)
}

/// Under the reserve on a `cache` volume (M3.8, item 1, point 4): a
/// write that allocates is held for free space, on an unbounded volume
/// and on a bounded one within its bound, and one that allocates nothing
/// (its blocks present) goes on; a write of the fallback (over the
/// bound, the since-cut regions above the share) goes on into the
/// reserve (Q2). A planted defect that holds the fallback's write is
/// noticed.
fn cache_reserve(mutants: u128) -> Result<(), String> {
    const MIB: u64 = 1 << 20;
    // The floor of 1 MiB of dirty data: 3 MiB, in whole regions 4 MiB.
    let short = |disk: &SimDisk, store: &mut InPlace<SimDisk>| {
        store.set_dirty_data_max(Some(MIB));
        disk.set_free(Some(MIB));
        store.space_timer();
    };
    let held = |store: &mut InPlace<SimDisk>, id: u64, block: u64| -> Result<bool, String> {
        let mut done = Vec::new();
        submit(store, id, write_op(block, 1, 0x77));
        settle_for(store, &mut done, 30);
        match done.iter().find(|c| c.id.0 == id) {
            Some(c) if c.result.is_ok() => Ok(false),
            Some(c) => Err(format!("write {id} failed: {:?}", c.result)),
            None => Ok(true),
        }
    };
    // Unbounded.
    let disk = cache_disk(102, 0);
    let (mut store, _control) =
        start_cache(&disk, mutants, IoMode::default(), BOOT, false).map_err(|e| e.to_string())?;
    if run(&mut store, 1, write_op(7, 1, 0x07)).result.is_err() {
        return Err("a write with room".into());
    }
    short(&disk, &mut store);
    if store.space_figures().reserve != 4 * MIB {
        return Err(format!("the reserve: {:?}", store.space_figures()));
    }
    if held(&mut store, 2, 7)? {
        return Err("a write of a present block was held".into());
    }
    if !held(&mut store, 3, 9)? || store.space_figures().hold != Some(Hold::FreeSpace) {
        return Err("a write of an absent block under the reserve was not held".into());
    }
    drop(store);
    // Bounded, far within the bound: held.
    let (disk, mut store) = bounded_cut_cache(103, 1 << 40, mutants);
    short(&disk, &mut store);
    if !held(&mut store, 1, 9)? {
        return Err("a write within the bound under the reserve was not held".into());
    }
    drop(store);
    // Bounded at 256 KiB: the state alone is over it, and the share
    // (the bound less the copies' bound and the state) is 0, under any
    // since-cut region. The write is of the fallback.
    let (disk, mut store) = bounded_cut_cache(104, 256 << 10, mutants);
    short(&disk, &mut store);
    if held(&mut store, 1, 9)? {
        return Err("a write of the fallback was held under the reserve".into());
    }
    Ok(())
}

#[test]
fn a_cache_write_under_the_reserve_is_held_and_one_of_the_fallback_goes_into_it() {
    cache_reserve(0).unwrap_or_else(|e| panic!("{e}"));
    assert!(cache_reserve(Mutants::FALLBACK_HELD).is_err());
    assert!(cache_reserve(Mutants::RESERVE_IGNORED).is_err());
}

/// The fallback's edge with a share above 0 (Q1, point 4.2): over the
/// bound and under the reserve, a write of an absent block whose region
/// is not named yet counts that region with the regions named since the
/// cut; where they come to just over the share it is of the fallback
/// and goes on into the reserve, and where they come to the share or
/// just under it, it is held by the bound (eviction allowed: with none
/// allowed and no cut held, no check would come, and it would go on
/// past the bound and into the reserve too, M3.8 step 5). The bound puts the share where each case
/// needs it; the copies' length is set over the bound, as copies of a
/// volume larger than these tests' would make it, and the intent map
/// names region 0 alone, as after a cut committed with nothing changed
/// since but there (the write's block is in region 1).
fn fallback_edge(mutants: u128) -> Result<(), String> {
    const MIB: u64 = 1 << 20;
    const BLOCK_OF: u64 = 100;
    let started = |bound: u64| {
        let (disk, mut store) = bounded_cut_cache(107, bound, mutants);
        let intent = store.intent.as_mut().expect("holds cuts");
        intent.map.clear(|first, _| first == 0);
        store.allow_cache_eviction(true);
        (disk, store)
    };
    let figures = |store: &InPlace<SimDisk>| {
        let (_, _, state) = store.used_by_kind().expect("a cache volume");
        let intent = store.intent.as_ref().expect("holds cuts");
        let named = intent.map.named_count();
        let unnamed = intent.map.unnamed_of(BLOCK_OF, 1);
        let region = intent.map.shape().region_blocks * BLOCK;
        (state, (named + unnamed) * region, unnamed)
    };
    let (_disk, probe) = started(1 << 40);
    let (state, since_cut, unnamed) = figures(&probe);
    let region = probe.intent_figures().map_or(0, |f| f.region_bytes);
    drop(probe);
    if (unnamed, since_cut) != (1, 2 * region) {
        return Err(format!("the regions: {unnamed} unnamed, {since_cut} bytes"));
    }
    let copies_bound = super::state::default_bound(MIB);
    // (The share less the since-cut regions, whether the write is held.)
    for (past, held_expected) in [(-1i64, false), (0, true), (1, true)] {
        let share = since_cut.saturating_add_signed(past);
        let bound = copies_bound + state + share;
        let (disk, mut store) = started(bound);
        if figures(&store) != (state, since_cut, unnamed) {
            return Err(format!("the figures moved: {:?}", figures(&store)));
        }
        store.copies_len = bound + 1;
        store.set_dirty_data_max(Some(MIB));
        disk.set_free(Some(MIB));
        store.space_timer();
        let mut done = Vec::new();
        submit(&mut store, 1, write_op(BLOCK_OF, 1, 0x77));
        settle_for(&mut store, &mut done, 30);
        let held = match done.iter().find(|c| c.id.0 == 1) {
            Some(c) if c.result.is_ok() => false,
            Some(c) => return Err(format!("the write failed: {:?}", c.result)),
            None => true,
        };
        let hold = store.space_figures().hold;
        if held != held_expected || (held && hold != Some(Hold::Bound)) {
            return Err(format!(
                "share {share}, since-cut regions {since_cut}: held {held}, {hold:?}"
            ));
        }
    }
    Ok(())
}

#[test]
fn the_fallback_begins_just_over_a_share_above_0() {
    fallback_edge(0).unwrap_or_else(|e| panic!("{e}"));
}

/// A write held for free space, or for ENOSPC, starts no pass of
/// eviction (M3.8, item 1, point 3: only the bound's hold wakes one): on
/// a bounded volume over its bound, with eviction allowed, nothing
/// present is dropped and nothing in the image is written or punched
/// while it is held and the timer runs. Every chunk of this 1 MiB
/// volume holds a label, so no pass could evict one: the test with
/// candidates, and its planted defect, is `tests/evict.rs`'s (step 4).
#[test]
fn a_write_held_for_space_starts_no_pass() {
    let (disk, mut store) = bounded_cut_cache(105, 256 << 10, 0);
    for (i, first) in (0..256).step_by(64).enumerate() {
        assert!(run(&mut store, 10 + i as u64, write_op(first, 32, 0x42))
            .result
            .is_ok());
    }
    store.allow_cache_eviction(true);
    let present = present_blocks(&store);
    let figures = store.cache_figures().expect("a cache volume");
    assert!(figures.overshoot > 0, "{figures:?}");
    store.set_dirty_data_max(Some(1 << 20));
    disk.set_free(Some(0));
    store.space_timer();
    // Block 40 is absent: with the share at 0 its write is of the
    // fallback and goes on into the reserve, and meets the full file
    // system: the ENOSPC hold.
    disk.fill_up(crate::store::HOME_NAME);
    let mut done = Vec::new();
    submit(&mut store, 1, write_op(40, 1, 0x40));
    settle_for(&mut store, &mut done, 30);
    assert_eq!(store.space_figures().hold, Some(Hold::Enospc));
    let writes = disk.writes_of(crate::store::HOME_NAME);
    for _ in 0..5 {
        store.space_timer();
        settle_for(&mut store, &mut done, 10);
    }
    assert_eq!(present_blocks(&store), present);
    assert_eq!(disk.writes_of(crate::store::HOME_NAME), writes);
    assert!(done.is_empty(), "{done:?}");
    drop(store);
    // Free space: within a bound far off, the write is held for it.
    let (disk, mut store) = bounded_cut_cache(106, 1 << 40, 0);
    assert!(run(&mut store, 10, write_op(0, 64, 0x42)).result.is_ok());
    store.allow_cache_eviction(true);
    let present = present_blocks(&store);
    store.set_dirty_data_max(Some(1 << 20));
    disk.set_free(Some(0));
    store.space_timer();
    submit(&mut store, 1, write_op(100, 1, 0x40));
    settle_for(&mut store, &mut done, 30);
    assert_eq!(store.space_figures().hold, Some(Hold::FreeSpace));
    let writes = disk.writes_of(crate::store::HOME_NAME);
    for _ in 0..5 {
        store.space_timer();
        settle_for(&mut store, &mut done, 10);
    }
    assert_eq!(present_blocks(&store), present);
    assert_eq!(disk.writes_of(crate::store::HOME_NAME), writes);
    assert!(done.is_empty(), "{done:?}");
}

/// While a scrub is passed through (M3.8, step 6b; N3, "Scrub"), a miss
/// is fetched, returned and not stored: no block present, no slot, no
/// fill, no read-ahead, and the same block asked again is fetched again;
/// a hit is read from the image as usual; a read of present and absent
/// blocks together returns each as it is. With the scrub off again the
/// next miss fills, widened to its window. Each check says what it found
/// wrong, for the planted defects.
fn scrub_misses(mutants: u8) -> Result<(), String> {
    let disk = cache_disk(21, 0);
    let (mut store, control) = start_cache_with(&disk, 0, IoMode::default(), BOOT, false, None)?;
    store.plant_scrub(mutants);
    let check = |store: &mut InPlace<SimDisk>, id: u64, first: u64, want: Vec<Vec<u8>>| {
        let done = run(store, id, read_op(first, want.len() as u64));
        let got = done.buf.ok_or("no buffer")?;
        for (i, want) in want.iter().enumerate() {
            if got[i * BLOCK_USIZE..(i + 1) * BLOCK_USIZE] != want[..] {
                return Err(format!("read {id}: block {} is wrong", first + i as u64));
            }
        }
        Ok::<(), String>(())
    };
    if !run(&mut store, 1, write_op(20, 1, 0x20)).result.is_ok() {
        return Err("the write failed".into());
    }
    let before = store.cache_figures().expect("a cache volume");
    store.pass_scrub_through(true);
    if store.scrub_passed_through() != Some(true) {
        return Err("not passed through".into());
    }
    check(&mut store, 2, 70, vec![base_of(70), base_of(71)])?;
    if control.asked() != [(70, 2)] {
        return Err(format!("widened: {:?}", control.asked()));
    }
    let after = store.cache_figures().expect("a cache volume");
    if (after.present_blocks, after.slots_used, after.filled)
        != (before.present_blocks, before.slots_used, before.filled)
        || !store.present_runs(70, 2).is_empty()
    {
        return Err(format!("stored: {before:?} then {after:?}"));
    }
    if (after.scrub, after.passed, after.reads_waiting) != (true, 2, 0) {
        return Err(format!("the figures: {after:?}"));
    }
    // Not stored, so fetched again.
    check(&mut store, 3, 71, vec![base_of(71)])?;
    if control.asked() != [(70, 2), (71, 1)] {
        return Err(format!("asked again: {:?}", control.asked()));
    }
    // A hit is read from the image, and asks nothing.
    check(&mut store, 4, 20, vec![vec![0x20; BLOCK_USIZE]])?;
    // Present and absent together.
    check(
        &mut store,
        5,
        19,
        vec![base_of(19), vec![0x20; BLOCK_USIZE], base_of(21)],
    )?;
    if control.asked()[2..] != [(19, 1), (21, 1)] {
        return Err(format!("the mixed read asked {:?}", control.asked()));
    }
    let during = store.cache_figures().expect("a cache volume");
    if (during.present_blocks, during.passed) != (before.present_blocks, 5) {
        return Err(format!("stored: {during:?}"));
    }
    // The scrub off again: the next miss fills its window.
    store.pass_scrub_through(false);
    check(&mut store, 6, 70, vec![base_of(70)])?;
    if control.asked()[4..] != [(64, 64)] {
        return Err(format!("after the scrub: {:?}", control.asked()));
    }
    let off = store.cache_figures().expect("a cache volume");
    if off.scrub || off.present_blocks != before.present_blocks + 64 || off.passed != 5 {
        return Err(format!("after the scrub: {off:?}"));
    }
    Ok(())
}

#[test]
fn a_miss_during_a_scrub_is_returned_and_not_stored() {
    scrub_misses(0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_scrub_test_notices_a_miss_stored_or_widened() {
    for mutant in [ScrubMutants::STORES, ScrubMutants::WIDENS] {
        assert!(scrub_misses(mutant).is_err(), "mutant {mutant:#x}");
    }
}

/// A write that comes while a scrub's miss waits for its fetch does not
/// wait for it, and the read sees it (R3 allows it, as without a scrub;
/// R9: what it returns is the write, or the base, block by block); the
/// blocks the fetch brought stay absent and the write's is present.
/// Then a miss whose blocks a fetch begun before the scrub is bringing:
/// no second fetch, and once it ends during the scrub nothing of it is
/// stored, both reads answered.
#[test]
fn a_write_beside_a_passed_through_miss_is_seen_and_kept() {
    for io in [IoMode::default(), OTHER_IO[1]] {
        let disk = cache_disk(22, 0);
        let (mut store, control) =
            start_cache_with(&disk, 0, io, BOOT, false, None).expect("starts");
        store.pass_scrub_through(true);
        control.hold(true);
        let mut done = Vec::new();
        submit(&mut store, 1, read_op(10, 2));
        submit(&mut store, 2, write_op(11, 1, 0x77));
        assert!(completed(&mut store, &mut done, 2).result.is_ok());
        store.poll(&mut done);
        assert!(done.is_empty(), "the read waits for its fetch");
        control.hold(false);
        let c = completed(&mut store, &mut done, 1);
        assert!(c.result.is_ok());
        let got = c.buf.expect("a buffer");
        assert_eq!(&got[..BLOCK_USIZE], &base_of(10)[..]);
        assert_eq!(&got[BLOCK_USIZE..], &[0x77; BLOCK_USIZE][..]);
        assert_eq!(store.present_runs(0, 64), vec![(11, 1)]);
        assert_eq!(control.asked(), vec![(10, 2)]);
        assert_eq!(
            content(&mut store, 11).expect("reads"),
            vec![0x77; BLOCK_USIZE]
        );
        assert_eq!(content(&mut store, 10).expect("reads"), base_of(10));

        // A fetch begun before the scrub, widened, and held.
        store.pass_scrub_through(false);
        control.hold(true);
        submit(&mut store, 3, read_op(130, 1));
        store.poll(&mut done);
        assert_eq!(control.asked()[2..], [(128, 64)]);
        store.pass_scrub_through(true);
        submit(&mut store, 4, read_op(150, 2));
        store.poll(&mut done);
        assert_eq!(control.asked().len(), 3, "no second fetch");
        control.hold(false);
        let three = completed(&mut store, &mut done, 3);
        let four = completed(&mut store, &mut done, 4);
        assert_eq!(three.buf.expect("a buffer").to_vec(), base_of(130));
        let got = four.buf.expect("a buffer");
        assert_eq!(&got[..BLOCK_USIZE], &base_of(150)[..]);
        assert_eq!(&got[BLOCK_USIZE..], &base_of(151)[..]);
        assert!(store.present_runs(128, 64).is_empty(), "nothing stored");
        let f = store.cache_figures().expect("a cache volume");
        assert_eq!((f.passed, f.reads_waiting), (3 + 64, 0));
    }
}

/// A fetch of 100 ms during a scrub delays no read or write of present
/// blocks: the store asks for it and goes on, as without a scrub. The
/// planted defect waits for it on the queue's thread while a scrub is
/// passed through.
fn a_slow_scrub_fetch_delays(mutants: u8) -> Result<(), String> {
    let disk = cache_disk(23, 0);
    let (mut store, control) = start_cache(&disk, 0, IoMode::default(), BOOT, false)?;
    store.plant_scrub(mutants);
    for (id, block) in [(1, 10), (2, 11)] {
        if run(&mut store, id, write_op(block, 1, 0x77))
            .result
            .is_err()
        {
            return Err("a write failed".into());
        }
    }
    store.pass_scrub_through(true);
    control.delay(Some(Duration::from_millis(100)));
    let mut done = Vec::new();
    submit(&mut store, 3, read_op(300, 1));
    submit(&mut store, 4, read_op(10, 1));
    submit(&mut store, 5, write_op(11, 1, 0x78));
    let read = completed(&mut store, &mut done, 4);
    let write = completed(&mut store, &mut done, 5);
    let present_done = std::time::Instant::now();
    if read.buf.map(|b| b.to_vec()) != Some(vec![0x77; BLOCK_USIZE]) || write.result.is_err() {
        return Err("the present block's read or write went wrong".into());
    }
    let absent = completed(&mut store, &mut done, 3);
    if absent.buf.map(|b| b.to_vec()) != Some(base_of(300)) {
        return Err("the absent block read other than the base".into());
    }
    match control.ended_at().first() {
        Some(&ended) if present_done < ended => Ok(()),
        Some(_) => Err("the present block's read and write ended after the fetch".into()),
        None => Err("no fetch ended".into()),
    }
}

#[test]
fn a_slow_fetch_during_a_scrub_delays_no_request_on_present_blocks() {
    a_slow_scrub_fetch_delays(0).expect("not delayed");
}

#[test]
fn the_slow_scrub_fetch_test_notices_a_wait_on_the_queues_thread() {
    assert_eq!(
        a_slow_scrub_fetch_delays(ScrubMutants::WAITS),
        Err("the present block's read and write ended after the fetch".to_owned())
    );
}

/// The channel's read during a scrub is the agent's, not the scrub's:
/// the fetch of its blocks is filled, as without a scrub, and it is
/// answered.
#[test]
fn the_channels_read_during_a_scrub_fills_as_before() {
    let disk = cache_disk(24, 0);
    let (mut store, _control) =
        start_cache(&disk, 0, IoMode::default(), BOOT, false).expect("starts");
    store.pass_scrub_through(true);
    let mut buf = Buf::zeroed(2);
    let began = std::time::Instant::now();
    loop {
        match store.read_volume(40, &mut buf) {
            Ok(true) => break,
            Ok(false) => {}
            Err(e) => panic!("{e}"),
        }
        assert!(began.elapsed() < Duration::from_secs(10), "never read");
        store.wait(&mut Vec::new(), Duration::from_millis(5));
    }
    assert_eq!(&buf[..BLOCK_USIZE], &base_of(40)[..]);
    assert_eq!(store.present_runs(40, 2), vec![(40, 2)]);
    assert_eq!(store.cache_figures().expect("cache").passed, 0);
}

/// What ends a scrub's pass-through where the agent that said it runs
/// says nothing more (M3.8, step 6b, the lead's ruling): the agent says
/// `scrub running=yes` again every 30 s while its scrub runs, and the
/// store ends the pass-through [`SCRUB_EXPIRES`] (90 s) after the last
/// `yes`, counted in `scrub_expired`. On a fake clock: one `yes` and no
/// more is still passed through just before 90 s, ends at 90 s and
/// counts one expiry, and a later look counts none; a `yes` every 30 s
/// keeps it on well past 90 s, and its looks count none; `no` ends it
/// with no expiry counted, and a look past 90 s after it counts none.
/// Each check says what it found wrong, for the planted defects.
fn scrub_expiry(mutants: u8) -> Result<(), String> {
    let disk = cache_disk(23, 0);
    let (mut store, _control) = start_cache_with(&disk, 0, IoMode::default(), BOOT, false, None)?;
    store.plant_scrub(mutants);
    let figures = |store: &InPlace<SimDisk>| {
        let f = store.cache_figures().expect("a cache volume");
        (f.scrub, f.scrub_expired)
    };
    let secs = Duration::from_secs;
    let t0 = std::time::Instant::now();
    if SCRUB_EXPIRES != secs(90) {
        return Err(format!("the expiry is {SCRUB_EXPIRES:?}"));
    }
    // One `yes`, and no more.
    store.pass_scrub_through_at(true, t0);
    if store.scrub_timer(t0 + secs(90) - Duration::from_millis(1)) {
        return Err("ended before 90 s".into());
    }
    if figures(&store) != (true, 0) {
        return Err(format!("before 90 s: {:?}", figures(&store)));
    }
    if !store.scrub_timer(t0 + secs(90)) {
        return Err("not ended at 90 s with no `yes`".into());
    }
    if store.scrub_passed_through() != Some(false) || figures(&store) != (false, 1) {
        return Err(format!("at 90 s: {:?}", figures(&store)));
    }
    if store.scrub_timer(t0 + secs(200)) || figures(&store) != (false, 1) {
        return Err(format!("a later look: {:?}", figures(&store)));
    }
    // A `yes` every 30 s: still on at 150 s, no expiry counted.
    let t1 = t0 + secs(300);
    for k in 0..5u64 {
        let told = t1 + secs(30 * k);
        store.pass_scrub_through_at(true, told);
        for look in [secs(1), secs(29), secs(30) - Duration::from_millis(1)] {
            if store.scrub_timer(told + look) {
                return Err(format!(
                    "ended {look:?} after the `yes` at {} s, with a `yes` every 30 s",
                    30 * k
                ));
            }
        }
    }
    if store.scrub_passed_through() != Some(true) || figures(&store) != (true, 1) {
        return Err(format!("with a `yes` every 30 s: {:?}", figures(&store)));
    }
    // `no` ends it, and no expiry is counted then or later.
    store.pass_scrub_through_at(false, t1 + secs(150));
    for look in [secs(150), secs(240), secs(1000)] {
        if store.scrub_timer(t1 + look) {
            return Err(format!("an expiry counted after `no`, at {look:?}"));
        }
    }
    if store.scrub_passed_through() != Some(false) || figures(&store) != (false, 1) {
        return Err(format!("after `no`: {:?}", figures(&store)));
    }
    Ok(())
}

#[test]
fn a_scrub_passed_through_ends_90_s_after_the_last_yes() {
    scrub_expiry(0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_expiry_test_notices_no_expiry_or_a_yes_that_does_not_renew() {
    for mutant in [ScrubMutants::NEVER_EXPIRES, ScrubMutants::YES_NOT_RENEWED] {
        let found = scrub_expiry(mutant);
        assert!(found.is_err(), "mutant {mutant:#x}");
    }
    assert_eq!(
        scrub_expiry(ScrubMutants::NEVER_EXPIRES),
        Err("not ended at 90 s with no `yes`".into())
    );
    assert!(scrub_expiry(ScrubMutants::YES_NOT_RENEWED)
        .is_err_and(|e| e.contains("with a `yes` every 30 s")));
}

/// A `complete` volume has nothing to pass through, and so nothing to
/// end: the timer ends nothing.
#[test]
fn the_scrub_timer_ends_nothing_on_a_complete_volume() {
    let disk = created(24, 0);
    let mut store = start(&disk, 0, false).expect("starts");
    let t0 = std::time::Instant::now();
    store.pass_scrub_through_at(true, t0);
    assert!(!store.scrub_timer(t0 + Duration::from_secs(1000)));
    assert_eq!(store.scrub_passed_through(), None);
}
