//! The read-ahead's cap (M3 notes, "M3.8: design note", item 5; build
//! step 7): the read-ahead under way (`ahead_bytes`) is capped per
//! volume; a miss whose window would take it past the cap fetches its
//! own blocks only, is answered as soon as they come, and the dropped
//! read-ahead is counted (`ahead_dropped`); a fetch's end gives its
//! read-ahead back, and the next miss is widened again. Reaching the
//! cap while writes are held by the bound holds nothing they need: a
//! miss is answered from its own blocks, a write that allocates nothing
//! goes on, and an `allow_cache_eviction(true)` or a `release_cut` lets
//! the held writes go at once, with the read-ahead's fetches still held.
//! Each rule has a planted defect that fails its test. A scrub passed
//! through (step 6b) takes no read-ahead: its misses are never widened.
//!
//! The volume is 16 MiB, sixteen chunks of 256 blocks: chunks 0 and 15
//! hold the labels. The read-ahead window is 16 blocks, and the cap two
//! one-block misses' read-ahead (15 blocks each). The misses are in
//! chunk 8, which nothing writes; their read-ahead's fetches are held
//! by the fake fetch ([`FakeControl::hold_block`]) on a block outside
//! the miss.

use std::sync::Arc;
use std::time::Instant;

use super::*;
use crate::fetch::{BaseContent, FakeControl, FakeFetch};
use crate::inplace::cache::CacheFigures;

/// The base's commit at the creation, and the commits cuts 1 and 2
/// make.
const COMMIT: [u8; 32] = [0xa0; 32];
const NEXT: [u8; 32] = [0xa1; 32];
const THEN: [u8; 32] = [0xa2; 32];
/// The tests' boot.
const BOOT: [u8; 16] = *b"read-ahead boot.";
/// The volume, in MiB and in blocks; a chunk, in blocks.
const VOLUME_MIB: u64 = 16;
const VOLUME_BLOCKS: u64 = VOLUME_MIB * 256;
const CHUNK: u64 = 256;
/// The read-ahead window, in blocks, and what a one-block miss at the
/// head of its window adds to the read-ahead under way.
const WINDOW: u64 = 16;
const AHEAD: u64 = WINDOW - 1;
/// The cap: two misses' read-ahead.
const CAP: u64 = 2 * AHEAD * BLOCK;
/// The misses: two whose read-ahead is held, reaching the cap, then the
/// one past it, then the one after a held fetch has ended.
const FIRST: u64 = 8 * CHUNK;
const SECOND: u64 = FIRST + WINDOW;
const PAST: u64 = FIRST + 2 * WINDOW;
const AFTER: u64 = FIRST + 3 * WINDOW;
/// How soon a request that nothing holds is answered, at most.
const AT_ONCE: Duration = Duration::from_secs(1);
/// The cut state's bound: larger than the tests' writes.
const CUT_BOUND: u64 = 4096 * BLOCK;

/// The base: no block of it is zeros.
fn base_block(block: u64, into: &mut [u8]) {
    for (i, byte) in into.iter_mut().enumerate() {
        *byte = (block as u8).wrapping_mul(37) ^ (i as u8) ^ 0x3c | 0x01;
    }
}

fn base_of(block: u64) -> Vec<u8> {
    let mut bytes = vec![0; BLOCK_USIZE];
    base_block(block, &mut bytes);
    bytes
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

/// Wait, for at most [`AT_ONCE`], until request `id` is among `done`.
fn answered(store: &mut InPlace<SimDisk>, done: &mut Vec<Completion>, id: u64) -> bool {
    let began = Instant::now();
    while !done.iter().any(|c| c.id.0 == id) {
        if began.elapsed() > AT_ONCE {
            return false;
        }
        store.wait(done, Duration::from_millis(5));
    }
    true
}

fn figures(store: &InPlace<SimDisk>) -> CacheFigures {
    store.cache_figures().expect("a cache volume")
}

/// A `cache` volume of [`VOLUME_MIB`] that holds its cuts, started with
/// the window and the cap above and the store's defects `mutants`.
fn started(seed: u64, mutants: u128) -> (InPlace<SimDisk>, FakeControl) {
    let disk = SimDisk::new(seed);
    disk.set_write_unit(4096);
    disk.set_page_size(4096);
    disk.set_block_size(Some(4096));
    let config = VolumeConfig {
        volume: *b"a capped volume.",
        size_mib: VOLUME_MIB,
        base: Base::Empty,
        write_unit: 4096,
    };
    create_cache(&disk, &config, COMMIT).expect("a cache volume");
    let region = state::MemRegion::new(state::words_for(
        VOLUME_BLOCKS,
        state::records_for(CUT_BOUND),
    ));
    let options = OpenOptions {
        io: OTHER_IO[1],
        read_ahead: Some(WINDOW * BLOCK),
        read_ahead_cap: Some(CAP),
        hold_cuts: Some(HoldCuts {
            region: CutRegion::Memory(region),
            boot: BOOT,
            bound: Some(CUT_BOUND),
            intent_region: Some(super::cuts::TEST_INTENT_REGION),
            intent_header_sync: false,
        }),
        ..OpenOptions::default()
    };
    let lock = lock(&disk).expect("locked");
    let mut opened = Opened::open_with(disk.clone(), lock, options, Mutants(mutants))
        .map_err(|(e, _)| e.to_string())
        .expect("opened");
    let base: BaseContent = Arc::new(base_block);
    let (fetch, control) = FakeFetch::new(base);
    opened.serve_cache(Box::new(fetch), BOOT);
    let store = opened.start_with(None, Mutants(mutants)).expect("started");
    (store, control)
}

/// Read-ahead under way up to the cap: misses at [`FIRST`] and
/// [`SECOND`], each widened to its window, whose fetches are held on a
/// block of their read-ahead, so that both reads wait (ids 1 and 2).
fn up_to_the_cap(store: &mut InPlace<SimDisk>, control: &FakeControl) -> Result<(), String> {
    control.hold_block(FIRST + 1, true);
    control.hold_block(SECOND + 1, true);
    submit(store, 1, read_op(FIRST, 1));
    submit(store, 2, read_op(SECOND, 1));
    let asked = control.asked();
    if !asked.ends_with(&[(FIRST, WINDOW), (SECOND, WINDOW)]) {
        return Err(format!("the misses up to the cap asked {asked:?}"));
    }
    let f = figures(store);
    if (f.ahead_bytes, f.ahead_cap, f.ahead_dropped) != (CAP, CAP, 0) {
        return Err(format!("up to the cap: {f:?}"));
    }
    Ok(())
}

/// The miss past the cap (id `id`, at [`PAST`]): it asks for its own
/// block only, is answered within [`AT_ONCE`] of its submit with the
/// base, and its read-ahead is counted as dropped; the read-ahead under
/// way stays at the cap.
fn miss_past_the_cap(
    store: &mut InPlace<SimDisk>,
    control: &FakeControl,
    done: &mut Vec<Completion>,
    id: u64,
) -> Result<(), String> {
    let began = Instant::now();
    submit(store, id, read_op(PAST, 1));
    if !answered(store, done, id) || began.elapsed() > AT_ONCE {
        return Err(format!(
            "the miss past the cap was not answered at once ({:?})",
            began.elapsed()
        ));
    }
    let at = done.iter().position(|c| c.id.0 == id).expect("there");
    let read = done.remove(at);
    if read.result.is_err() || read.buf.map(|b| b.to_vec()) != Some(base_of(PAST)) {
        return Err("the miss past the cap read other than the base".into());
    }
    let asked = control.asked();
    if asked.last() != Some(&(PAST, 1)) {
        return Err(format!("the miss past the cap asked {asked:?}"));
    }
    let f = figures(store);
    if (f.ahead_bytes, f.ahead_dropped) != (CAP, 1) {
        return Err(format!("past the cap: {f:?}"));
    }
    Ok(())
}

/// The cap (item 5): with read-ahead under way up to it, a further miss
/// fetches its own blocks only, is answered as soon as they come, and
/// `ahead_dropped` counts it; when a held fetch ends `ahead_bytes`
/// falls, its read is answered, and the next miss is widened again.
fn the_cap(mutants: u128) -> Result<(), String> {
    let (mut store, control) = started(7001, mutants);
    let mut done = Vec::new();
    up_to_the_cap(&mut store, &control)?;
    miss_past_the_cap(&mut store, &control, &mut done, 3)?;
    if !done.is_empty() {
        return Err(format!("a held miss was answered: {done:?}"));
    }
    control.hold_block(FIRST + 1, false);
    if !answered(&mut store, &mut done, 1) {
        return Err("the first miss not answered once its fetch ended".into());
    }
    let f = figures(&store);
    if f.ahead_bytes != AHEAD * BLOCK {
        return Err(format!("a held fetch ended: {f:?}"));
    }
    submit(&mut store, 4, read_op(AFTER, 1));
    let asked = control.asked();
    if asked.last() != Some(&(AFTER, WINDOW)) {
        return Err(format!("the next miss asked {asked:?}"));
    }
    if !answered(&mut store, &mut done, 4) {
        return Err("the next miss not answered".into());
    }
    let f = figures(&store);
    if (f.ahead_bytes, f.ahead_dropped) != (AHEAD * BLOCK, 1) {
        return Err(format!("after the next miss: {f:?}"));
    }
    control.hold_block(SECOND + 1, false);
    if !answered(&mut store, &mut done, 2) || figures(&store).ahead_bytes != 0 {
        return Err(format!("the end: {:?}", figures(&store)));
    }
    Ok(())
}

#[test]
fn past_the_cap_a_miss_fetches_its_own_blocks_and_a_fetch_ended_gives_room_back() {
    the_cap(0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_cap_test_notices_each_defect_of_the_cap() {
    for mutant in [
        Mutants::CACHE_AHEAD_UNCAPPED,
        Mutants::CACHE_AHEAD_WAITS,
        Mutants::CACHE_AHEAD_KEPT,
    ] {
        assert!(the_cap(mutant).is_err(), "mutant {mutant:#x} not noticed");
    }
}

/// The channel's reads ([`InPlace::read_volume`], M3.1c) ask for their
/// own blocks only and count as no read-ahead (finding 3 of the review
/// of #259): a channel read of a whole window, its fetch held, leaves
/// `ahead_bytes` at 0, and a miss after it is still widened to its
/// window (were the channel's 16 blocks counted, the miss's 15 would
/// pass the cap of 30 and be dropped). Once the fetches end, the
/// channel's read gives the base and the read-ahead under way is 0.
fn the_channels_reads(mutants: u128) -> Result<(), String> {
    let (mut store, control) = started(7003, mutants);
    let mut done = Vec::new();
    control.hold_block(FIRST + 1, true);
    control.hold_block(SECOND + 1, true);
    let mut buf = Buf::filled(WINDOW as usize, 0xEE);
    if store
        .read_volume(FIRST, &mut buf)
        .map_err(|e| e.to_string())?
    {
        return Err("the channel's read of absent blocks was answered at once".into());
    }
    let asked = control.asked();
    if asked.last() != Some(&(FIRST, WINDOW)) {
        return Err(format!("the channel's read asked {asked:?}"));
    }
    let f = figures(&store);
    if (f.ahead_bytes, f.ahead_dropped) != (0, 0) {
        return Err(format!("the channel's read under way: {f:?}"));
    }
    submit(&mut store, 1, read_op(SECOND, 1));
    let asked = control.asked();
    if asked.last() != Some(&(SECOND, WINDOW)) {
        return Err(format!("the miss after the channel's read asked {asked:?}"));
    }
    let f = figures(&store);
    if (f.ahead_bytes, f.ahead_dropped) != (AHEAD * BLOCK, 0) {
        return Err(format!("the miss after the channel's read: {f:?}"));
    }
    control.hold_block(FIRST + 1, false);
    control.hold_block(SECOND + 1, false);
    if !answered(&mut store, &mut done, 1) {
        return Err("the miss not answered once its fetch ended".into());
    }
    let began = Instant::now();
    while !store
        .read_volume(FIRST, &mut buf)
        .map_err(|e| e.to_string())?
    {
        if began.elapsed() > AT_ONCE {
            return Err("the channel's read not answered once its fetch ended".into());
        }
        store.wait(&mut done, Duration::from_millis(5));
    }
    let base: Vec<u8> = (FIRST..FIRST + WINDOW).flat_map(base_of).collect();
    if buf.to_vec() != base {
        return Err("the channel's read read other than the base".into());
    }
    let f = figures(&store);
    if (f.ahead_bytes, f.ahead_dropped) != (0, 0) {
        return Err(format!("the end: {f:?}"));
    }
    Ok(())
}

#[test]
fn the_channels_reads_count_as_no_read_ahead() {
    the_channels_reads(0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_channels_reads_test_notices_their_blocks_counted_as_read_ahead() {
    assert!(the_channels_reads(Mutants::CACHE_CHANNEL_AHEAD).is_err());
}

/// Set the image's share of the bound to `share`, white-box (as in the
/// eviction's tests): the bound is the copies' bound, the state and the
/// share, and the copies' length is their bound.
fn set_share(store: &mut InPlace<SimDisk>, share: u64) {
    let copies = state::default_bound(store.geometry.size_bytes());
    let (_, _, state) = store.used_by_kind().expect("a cache volume");
    store.copies_len = copies;
    store.cache.as_mut().expect("a cache volume").bound = Some(crate::volume::Bound {
        bytes: copies + state + share,
        dirty_data_max: 1 << 20,
    });
}

/// Commit held cut `number` of group `group` as `commit`: the pending
/// cut, the advance, the release.
fn commit(store: &mut InPlace<SimDisk>, number: u64, group: u64, commit: [u8; 32]) {
    let pending = PendingCut {
        cut: CommittedCut {
            state: [0x5b; 16],
            number,
            group,
        },
        token: Some(*b"the pending tokn"),
    };
    for change in [BaseChange::Pending(pending), BaseChange::Advance(commit)] {
        store.change_cache_base(change).expect("asked");
        store
            .cache_base_changed(true)
            .expect("under way")
            .expect("changed");
    }
    assert!(store.release_cut(number));
}

/// What lets the held writes go in [`cap_while_held`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LetGo {
    /// Eviction allowed (`allow_cache_eviction(true)`), with cut 2
    /// held.
    Allowed,
    /// The release of cut 2, once committed, with eviction allowed: its
    /// regions hold the only candidates.
    Released,
}

/// The cap reached while writes are held by the bound (item 5, the
/// "why" of points 1 to 4): step 5's setup, a write held by the bound
/// (`cache_hold` 1), with read-ahead held up to the cap. A miss is then
/// answered from its own blocks, a write that allocates nothing goes
/// on, and what `let_go` names lets the held write go at once, with the
/// read-ahead's fetches still held.
///
/// The labels' chunks are read whole first, so that the image holds
/// more than the regions since the cut: the held write is the bound's
/// and not the fallback's. Chunks 1 to 6 are written, 64 blocks each,
/// taken as cut 1 and committed, which clears the regions the start
/// named. Cut 2 is taken and held, and the store told that the driver's
/// check of it is to come (`uploader_check_pending`), as in step 5's
/// tests: with no check to come, a write the bound would hold while
/// eviction is not allowed goes past it. With [`LetGo::Allowed`]
/// eviction is not allowed. With [`LetGo::Released`] chunks 1 to 6 are written again
/// before cut 2 is taken, and eviction is allowed: the pass the held
/// write wakes finds no candidate until cut 2's release.
fn cap_while_held(mutants: u128, let_go: LetGo) -> Result<(), String> {
    let (mut store, control) = started(7101, mutants);
    set_share(&mut store, 1 << 40);
    for (id, chunk) in [(100, 0), (101, VOLUME_BLOCKS / CHUNK - 1)] {
        if run(&mut store, id, read_op(chunk * CHUNK, CHUNK))
            .result
            .is_err()
        {
            return Err(format!("the read of chunk {chunk}"));
        }
    }
    for chunk in 1..=6 {
        let done = run(
            &mut store,
            110 + chunk,
            write_op(chunk * CHUNK, 64, chunk as u8),
        );
        if done.result.is_err() {
            return Err(format!("the write of chunk {chunk}"));
        }
    }
    super::cuts::group(&mut store, 200, 7, 70);
    commit(&mut store, 1, 7, NEXT);
    if let_go == LetGo::Released {
        for chunk in 1..=6 {
            let done = run(&mut store, 120 + chunk, write_op(chunk * CHUNK, 64, 0x20));
            if done.result.is_err() {
                return Err(format!("the second write of chunk {chunk}"));
            }
        }
    }
    super::cuts::group(&mut store, 300, 8, 80);
    // The driver's check of cut 2 is to come: without it, a write the
    // bound would hold while eviction is not allowed goes past the bound
    // (`BoundCheck::NoCheck`).
    store.uploader_check_pending(true);
    if let_go == LetGo::Released {
        store.allow_cache_eviction(true);
    }
    let mut done = Vec::new();
    up_to_the_cap(&mut store, &control)?;
    // The held write: 64 new blocks of chunk 10, one region, past a
    // share that the image fills.
    let image = store.used_by_kind().expect("a cache volume").0;
    set_share(&mut store, image);
    store.clock_mut().expect("a cache volume").stop_unarmed();
    let held = 10 * CHUNK;
    submit(&mut store, 10, write_op(held, 64, 0x6a));
    for _ in 0..3 {
        store.space_timer();
        store.wait(&mut done, Duration::from_millis(5));
    }
    let f = store.space_figures();
    if (f.hold, f.writes_held) != (Some(Hold::Bound), 1) || !done.is_empty() {
        return Err(format!(
            "{let_go:?}: not held by the bound: {f:?}, {done:?}"
        ));
    }
    miss_past_the_cap(&mut store, &control, &mut done, 11)?;
    // A write that allocates nothing: block 0 of chunk 1 is present.
    submit(&mut store, 12, write_op(CHUNK, 1, 0x7b));
    if !answered(&mut store, &mut done, 12) {
        return Err(format!(
            "{let_go:?}: the write that allocates nothing waited"
        ));
    }
    if done.iter().any(|c| c.id.0 == 10) || store.space_figures().writes_held != 1 {
        return Err(format!("{let_go:?}: the held write went on by itself"));
    }
    let began = Instant::now();
    match let_go {
        LetGo::Allowed => store.allow_cache_eviction(true),
        LetGo::Released => commit(&mut store, 2, 8, THEN),
    }
    if !answered(&mut store, &mut done, 10) || began.elapsed() > AT_ONCE {
        return Err(format!(
            "{let_go:?}: the held write not let go at once: {:?}, {:?}",
            store.space_figures(),
            store.evict_figures()
        ));
    }
    let at = done.iter().position(|c| c.id.0 == 10).expect("there");
    if done[at].result.is_err() {
        return Err(format!("{let_go:?}: the held write failed"));
    }
    let f = figures(&store);
    if control.pending() != 2 || f.ahead_bytes != CAP || done.iter().any(|c| c.id.0 <= 2) {
        return Err(format!(
            "{let_go:?}: the read-ahead's fetches not held: {} pending, {f:?}",
            control.pending()
        ));
    }
    let content = run(&mut store, 13, read_op(held, 1));
    if content.buf.map(|b| b.to_vec()) != Some(vec![0x6a; BLOCK_USIZE]) {
        return Err(format!(
            "{let_go:?}: the held write reads other than written"
        ));
    }
    control.hold_block(FIRST + 1, false);
    control.hold_block(SECOND + 1, false);
    for id in [1, 2] {
        if !answered(&mut store, &mut done, id) {
            return Err(format!("{let_go:?}: miss {id} not answered at the end"));
        }
    }
    Ok(())
}

#[test]
fn the_cap_reached_while_writes_are_held_holds_nothing_they_need() {
    for let_go in [LetGo::Allowed, LetGo::Released] {
        cap_while_held(0, let_go).unwrap_or_else(|e| panic!("{e}"));
    }
}

#[test]
fn the_held_writes_test_notices_a_cap_that_waits_or_is_not_applied() {
    for mutant in [Mutants::CACHE_AHEAD_WAITS, Mutants::CACHE_AHEAD_UNCAPPED] {
        for let_go in [LetGo::Allowed, LetGo::Released] {
            assert!(
                cap_while_held(mutant, let_go).is_err(),
                "mutant {mutant:#x} not noticed ({let_go:?})"
            );
        }
    }
}

/// A scrub's misses take no read-ahead (M3.8, step 6b, with step 7's
/// cap): a miss widened before the scrub, its fetch held, holds
/// [`AHEAD`] blocks of read-ahead under way; while a scrub is passed
/// through, two misses each ask for their own block only, so the
/// read-ahead under way stays at what the first holds and nothing is
/// dropped (widened, the second would reach the cap and the third pass
/// it). The first fetch, ended during the scrub, is passed through and
/// gives its read-ahead back as a fill would; every read gives the base
/// and nothing is filled. With the scrub off, the next miss is widened
/// again.
fn scrub_takes_no_read_ahead(mutants: u128, scrub: u8) -> Result<(), String> {
    let (mut store, control) = started(7005, mutants);
    store.plant_scrub(scrub);
    let mut done = Vec::new();
    control.hold_block(FIRST + 1, true);
    submit(&mut store, 1, read_op(FIRST, 1));
    if figures(&store).ahead_bytes != AHEAD * BLOCK {
        return Err(format!("before the scrub: {:?}", figures(&store)));
    }
    store.pass_scrub_through(true);
    for (id, block) in [(2, SECOND), (3, PAST)] {
        control.hold_block(block, true);
        submit(&mut store, id, read_op(block, 1));
        let asked = control.asked();
        if asked.last() != Some(&(block, 1)) {
            return Err(format!("miss {id} during the scrub asked {asked:?}"));
        }
        let f = figures(&store);
        if (f.ahead_bytes, f.ahead_dropped) != (AHEAD * BLOCK, 0) {
            return Err(format!("miss {id} during the scrub: {f:?}"));
        }
    }
    let filled = figures(&store).filled;
    control.hold_block(FIRST + 1, false);
    if !answered(&mut store, &mut done, 1) {
        return Err("the first miss not answered once its fetch ended".into());
    }
    let f = figures(&store);
    if (f.ahead_bytes, f.passed) != (0, WINDOW) {
        return Err(format!("the first fetch ended during the scrub: {f:?}"));
    }
    for block in [SECOND, PAST] {
        control.hold_block(block, false);
    }
    for id in [2, 3] {
        if !answered(&mut store, &mut done, id) {
            return Err(format!("miss {id} not answered"));
        }
    }
    for (id, block) in [(1, FIRST), (2, SECOND), (3, PAST)] {
        let read = done.iter().find(|c| c.id.0 == id).expect("there");
        if read.result.is_err() || read.buf.as_ref().map(|b| b.to_vec()) != Some(base_of(block)) {
            return Err(format!("miss {id} read other than the base"));
        }
    }
    let f = figures(&store);
    if (f.ahead_bytes, f.ahead_dropped, f.passed, f.filled) != (0, 0, WINDOW + 2, filled) {
        return Err(format!("after the scrub's misses: {f:?}"));
    }
    store.pass_scrub_through(false);
    submit(&mut store, 4, read_op(AFTER, 1));
    let asked = control.asked();
    if asked.last() != Some(&(AFTER, WINDOW)) {
        return Err(format!("the miss after the scrub asked {asked:?}"));
    }
    if !answered(&mut store, &mut done, 4) {
        return Err("the miss after the scrub not answered".into());
    }
    Ok(())
}

#[test]
fn a_scrubs_misses_take_no_read_ahead_and_a_passed_fetch_gives_it_back() {
    scrub_takes_no_read_ahead(0, 0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_scrub_read_ahead_test_notices_a_widened_miss_or_read_ahead_kept() {
    use crate::inplace::cache::ScrubMutants;
    assert!(scrub_takes_no_read_ahead(0, ScrubMutants::WIDENS).is_err());
    assert!(scrub_takes_no_read_ahead(Mutants::CACHE_AHEAD_KEPT, 0).is_err());
}
