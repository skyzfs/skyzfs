//! The free-space and ENOSPC holds (M3 notes, "M3.8: design note",
//! item 1, points 4 to 6; build step 3) on a `complete` volume: a write
//! that meets a full file system is held and tried again, never failed,
//! and a write under the reserve is held until there is room; a release
//! and the timer each let them go; random programs with both holds keep
//! what the volatile-cache disk promises (R9). The `cache` volume's are
//! in `cache.rs`.

use super::*;

/// What `steps` takes of a `cache` volume's tests: poll the store for
/// `ms` milliseconds, gathering what completes.
fn settle_for(store: &mut InPlace<SimDisk>, done: &mut Vec<Completion>, ms: u64) {
    let began = std::time::Instant::now();
    while began.elapsed() < Duration::from_millis(ms) {
        store.wait(done, Duration::from_millis(5));
        std::thread::yield_now();
    }
}

/// Wait, for at most a second, until request `id` is among `done`: the
/// tests' requests end at once once nothing holds them, and a planted
/// defect that never answers one is told in a second, not ten.
fn answered(store: &mut InPlace<SimDisk>, done: &mut Vec<Completion>, id: u64) -> bool {
    let began = std::time::Instant::now();
    while !done.iter().any(|c| c.id.0 == id) {
        if began.elapsed() > Duration::from_secs(1) {
            return false;
        }
        store.wait(done, Duration::from_millis(5));
    }
    true
}

/// Wait, for at most 10 s, until `store` holds `n` writes.
fn until_held(store: &mut InPlace<SimDisk>, done: &mut Vec<Completion>, n: usize) {
    let began = std::time::Instant::now();
    while store.writes_held() < n {
        assert!(
            began.elapsed() < Duration::from_secs(10),
            "{} writes held, not {n}",
            store.writes_held()
        );
        store.wait(done, Duration::from_millis(5));
    }
}

fn write_op(block: u64, byte: u8) -> Op {
    Op::Write {
        offset: block * BLOCK,
        data: Buf::filled(1, byte),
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

/// The I/O modes these tests run on: the daemon's, and each of the
/// others.
fn each_io() -> impl Iterator<Item = IoMode> {
    [IoMode::default()].into_iter().chain(OTHER_IO)
}

/// A write that returns ENOSPC from the image is held, not failed: the
/// requests that do not overlap it go on (a write that allocates
/// nothing, a read, a flush, which does not wait for it), the status
/// says the ENOSPC hold with the line for the first held write, and
/// the timer tries it again, while the file system is still full and
/// once it has room, when it is written and answered.
fn enospc_held(mutants: u128, io: IoMode) -> Result<(), String> {
    let disk = created(81, 0);
    let mut store = start_io(&disk, mutants, false, io).map_err(|e| e.to_string())?;
    let mut done = Vec::new();
    disk.fill_up(HOME_NAME);
    submit(&mut store, 1, write_op(5, 0x55));
    settle_for(&mut store, &mut done, 50);
    if let Some(c) = done.iter().find(|c| c.id.0 == 1) {
        return Err(format!("the write was answered while held: {:?}", c.result));
    }
    let f = store.space_figures();
    if (f.hold, f.writes_held, f.writes_held_max) != (Some(Hold::Enospc), 1, 1) {
        return Err(format!("not held for ENOSPC: {f:?}"));
    }
    let said = store
        .take_hold_said()
        .ok_or("no line at the first held write")?;
    if !said.contains("ENOSPC") || store.take_hold_said().is_some() {
        return Err(format!("the line, once: {said}"));
    }
    // Block 3 was written at the creation: its write allocates nothing.
    if run(&mut store, 2, write_op(3, 0x34)).result.is_err() {
        return Err("a write that allocates nothing did not go on".into());
    }
    if read(&mut store, 7).map_err(|e| e.to_string())? != vec![0; BLOCK_USIZE] {
        return Err("a read beside the held write".into());
    }
    if run(&mut store, 3, Op::Flush).result.is_err() {
        return Err("a flush did not pass the held write".into());
    }
    // Still full: tried again and held again, with its age kept.
    std::thread::sleep(Duration::from_millis(20));
    store.space_timer();
    settle_for(&mut store, &mut done, 20);
    let f = store.space_figures();
    if f.writes_held != 1 || f.held_oldest_ms < 20 {
        return Err(format!("held again: {f:?}"));
    }
    disk.make_room();
    store.space_timer();
    if !answered(&mut store, &mut done, 1) {
        return Err("the write was not answered once there was room".into());
    }
    let c = done.iter().find(|c| c.id.0 == 1).ok_or("gone")?;
    if c.result.is_err() {
        return Err(format!("the held write failed: {:?}", c.result));
    }
    if read(&mut store, 5).map_err(|e| e.to_string())? != vec![0x55; BLOCK_USIZE] {
        return Err("the held write did not reach the image".into());
    }
    // The hold's word stays `enospc` a while yet (its latch, below).
    let f = store.space_figures();
    if (f.writes_held, f.writes_held_max) != (0, 1) || store.is_failed() {
        return Err(format!("after the hold: {f:?}"));
    }
    Ok(())
}

#[test]
fn a_write_that_meets_enospc_is_held_and_tried_again_on_the_timer() {
    for io in each_io() {
        enospc_held(0, io).unwrap_or_else(|e| panic!("{io:?}: {e}"));
    }
}

/// Each defect of the ENOSPC hold fails its test: ENOSPC that fails
/// the volume as before M3.8; a held write lost, or answered before it
/// is written; a timer that does not try the held writes again.
#[test]
fn the_enospc_test_notices_each_defect_of_the_hold() {
    for mutant in [
        Mutants::ENOSPC_FAILS,
        Mutants::HELD_LOST,
        Mutants::HELD_ACKED,
        Mutants::TIMER_NOT_RETRYING,
    ] {
        for io in each_io() {
            assert!(
                enospc_held(mutant, io).is_err(),
                "mutant {mutant:#x} not noticed on {io:?}"
            );
        }
    }
}

/// The status's word `enospc` is latched (skyzfs/skyzfs#246, the lead's
/// ruling): the status is written at most every 100 ms, and the timer's
/// next turn, which finds the file system under the reserve, holds the
/// write again for free space, so a word that followed the oldest held
/// write would often never be posted. It is shown from the ENOSPC for at
/// least `ENOSPC_SHOWN` (1 s), and for as long as a
/// write that met ENOSPC is not answered, whichever is later. Here a
/// look between the ENOSPC and the timer's turn, one after the turn, one
/// after the retry has succeeded, and one half a second after the ENOSPC
/// each find `enospc`; one after the second has passed finds none.
fn enospc_latched(mutants: u128, io: IoMode) -> Result<(), String> {
    let disk = created(88, 0);
    let mut store = start_io(&disk, mutants, false, io).map_err(|e| e.to_string())?;
    let mut done = Vec::new();
    store.set_dirty_data_max(Some(DIRTY));
    disk.set_free(Some(RESERVE));
    store.space_timer();
    disk.fill_up(HOME_NAME);
    submit(&mut store, 1, write_op(5, 0x55));
    until_held(&mut store, &mut done, 1);
    let met = std::time::Instant::now();
    let hold = |store: &InPlace<SimDisk>| store.space_figures().hold;
    if hold(&store) != Some(Hold::Enospc) {
        return Err(format!("before the timer: {:?}", store.space_figures()));
    }
    // The timer's turn finds the file system under the reserve: the
    // write is held again, for free space, and the word stays.
    disk.set_free(Some(RESERVE - 1));
    store.space_timer();
    settle_for(&mut store, &mut done, 10);
    if store.writes_held() != 1 || hold(&store) != Some(Hold::Enospc) {
        return Err(format!("after the timer: {:?}", store.space_figures()));
    }
    // Room: the retry succeeds, and the word stays for the second.
    disk.make_room();
    disk.set_free(Some(RESERVE));
    store.space_timer();
    if !answered(&mut store, &mut done, 1) {
        return Err("not answered once there was room".into());
    }
    if store.writes_held() != 0 || hold(&store) != Some(Hold::Enospc) {
        return Err(format!("after the retry: {:?}", store.space_figures()));
    }
    let until = |at: Duration| {
        if let Some(left) = at.checked_sub(met.elapsed()) {
            std::thread::sleep(left);
        }
    };
    until(Duration::from_millis(500));
    if hold(&store) != Some(Hold::Enospc) {
        return Err(format!("half a second on: {:?}", store.space_figures()));
    }
    until(crate::inplace::space::ENOSPC_SHOWN + Duration::from_millis(100));
    if hold(&store).is_some() {
        return Err(format!("after the second: {:?}", store.space_figures()));
    }
    Ok(())
}

#[test]
fn the_enospc_word_is_latched_for_a_second_or_until_its_write_is_answered() {
    for io in [IoMode::default(), OTHER_IO[1]] {
        enospc_latched(0, io).unwrap_or_else(|e| panic!("{io:?}: {e}"));
    }
}

/// Each defect of the latch fails its test: no latch (the word flips at
/// the timer's turn), a latch never released, a latch of 300 ms.
#[test]
fn the_latch_test_notices_each_defect_of_the_latch() {
    for mutant in [
        Mutants::ENOSPC_UNLATCHED,
        Mutants::ENOSPC_LATCH_KEPT,
        Mutants::ENOSPC_LATCH_SHORT,
    ] {
        assert!(
            enospc_latched(mutant, IoMode::default()).is_err(),
            "mutant {mutant:#x} not noticed"
        );
    }
}

/// `zfs_dirty_data_max` as these tests tell the store: 1 MiB, so the
/// reserve is the floor of 3 MiB in whole regions, 4 MiB.
const DIRTY: u64 = 1 << 20;
const RESERVE: u64 = 4 << 20;

/// A write that allocates is held while the free space the timer read
/// is under the reserve, the floor *F*; one that allocates nothing goes
/// on; with no value of `zfs_dirty_data_max` known a `complete` volume
/// has no reserve and holds nothing (Q6). The timer that finds room
/// lets it go.
fn reserve_held(mutants: u128, io: IoMode) -> Result<(), String> {
    let disk = created(82, 0);
    let mut store = start_io(&disk, mutants, false, io).map_err(|e| e.to_string())?;
    let mut done = Vec::new();
    // No reserve: nothing held whatever the free space.
    disk.set_free(Some(0));
    store.space_timer();
    if store.space_figures().reserve != 0 || run(&mut store, 1, write_op(9, 0x99)).result.is_err() {
        return Err("held with no reserve".into());
    }
    store.set_dirty_data_max(Some(DIRTY));
    disk.set_free(Some(RESERVE - 1));
    store.space_timer();
    submit(&mut store, 2, write_op(5, 0x55));
    settle_for(&mut store, &mut done, 50);
    if done.iter().any(|c| c.id.0 == 2) {
        return Err("a write under the reserve was not held".into());
    }
    let f = store.space_figures();
    let want = (Some(Hold::FreeSpace), 1, RESERVE - 1, RESERVE);
    if (f.hold, f.writes_held, f.fs_free, f.reserve) != want {
        return Err(format!("not held for free space: {f:?}"));
    }
    if !store
        .take_hold_said()
        .is_some_and(|said| said.contains("free-space hold"))
    {
        return Err("no line at the first held write".into());
    }
    if run(&mut store, 3, write_op(9, 0x9a)).result.is_err() {
        return Err("a write that allocates nothing did not go on".into());
    }
    // A write behind it, on its block, waits for it.
    submit(&mut store, 4, write_op(5, 0x56));
    settle_for(&mut store, &mut done, 20);
    if done.iter().any(|c| c.id.0 == 4) {
        return Err("a write passed the held write on its block".into());
    }
    disk.set_free(Some(RESERVE));
    store.space_timer();
    for id in [2, 4] {
        if !answered(&mut store, &mut done, id) {
            return Err(format!("write {id} not answered once there was room"));
        }
    }
    if done.iter().any(|c| c.result.is_err()) {
        return Err(format!("a write failed: {done:?}"));
    }
    if read(&mut store, 5).map_err(|e| e.to_string())? != vec![0x56; BLOCK_USIZE] {
        return Err("the two writes of block 5 out of order".into());
    }
    Ok(())
}

#[test]
fn a_write_under_the_reserve_is_held_until_there_is_room() {
    for io in each_io() {
        reserve_held(0, io).unwrap_or_else(|e| panic!("{io:?}: {e}"));
    }
}

/// A write under the reserve that is not held is noticed, as are a
/// held write lost or answered early.
#[test]
fn the_reserve_test_notices_each_defect_of_the_hold() {
    for mutant in [
        Mutants::RESERVE_IGNORED,
        Mutants::HELD_LOST,
        Mutants::HELD_ACKED,
        Mutants::TIMER_NOT_RETRYING,
    ] {
        for io in each_io() {
            assert!(
                reserve_held(mutant, io).is_err(),
                "mutant {mutant:#x} not noticed on {io:?}"
            );
        }
    }
}

/// The bytes request `id` read, once answered: `None` while it is not.
fn read_of(done: &[Completion], id: u64) -> Option<Result<Vec<u8>, BlkError>> {
    let c = done.iter().find(|c| c.id.0 == id)?;
    Some(
        c.result
            .map(|()| c.buf.as_ref().map_or_else(Vec::new, |b| b.to_vec())),
    )
}

/// During a hold only what overlaps a held write waits (the held lane,
/// N3): a read of a present block and a write that allocates nothing,
/// received after a request that waits for a held write, are answered
/// at once; a write over the held one, a read of the held block, and a
/// read of a block that only the waiting write covers wait, and are
/// answered after the release in the order they came.
fn unrelated_go_on(io: IoMode) -> Result<(), String> {
    let disk = created(86, 0);
    let mut store = start_io(&disk, 0, false, io).map_err(|e| e.to_string())?;
    let mut done = Vec::new();
    store.set_dirty_data_max(Some(DIRTY));
    disk.set_free(Some(RESERVE - 1));
    store.space_timer();
    submit(&mut store, 1, write_op(5, 0x55));
    until_held(&mut store, &mut done, 1);
    // Blocks 5 and 6: over the held write, so it waits for it.
    submit(
        &mut store,
        2,
        Op::Write {
            offset: 5 * BLOCK,
            data: Buf::filled(2, 0x56),
        },
    );
    // Block 3 was written at the creation: present, and its write
    // allocates nothing.
    submit(&mut store, 3, read_op(3));
    if !answered(&mut store, &mut done, 3) {
        return Err("a read of a present block waited for the hold".into());
    }
    if read_of(&done, 3) != Some(Ok(vec![0x33; BLOCK_USIZE])) {
        return Err(format!("the read of block 3: {:?}", read_of(&done, 3)));
    }
    submit(&mut store, 4, write_op(3, 0x34));
    if !answered(&mut store, &mut done, 4) {
        return Err("a write that allocates nothing waited for the hold".into());
    }
    // A flush passes the held write (N3), and so the write that waits
    // for it; a read behind the flush goes on too.
    submit(&mut store, 7, Op::Flush);
    if !answered(&mut store, &mut done, 7) {
        return Err("a flush waited for a write that waits for the hold".into());
    }
    submit(&mut store, 8, read_op(3));
    if read_of(&done, 7).is_some_and(|r| r.is_err()) || !answered(&mut store, &mut done, 8) {
        return Err("a read behind the flush waited for the hold".into());
    }
    // Overlapping: the held block, and block 6, which only the waiting
    // write covers.
    submit(&mut store, 5, read_op(5));
    submit(&mut store, 6, read_op(6));
    settle_for(&mut store, &mut done, 30);
    if let Some(id) = [1, 2, 5, 6]
        .into_iter()
        .find(|id| done.iter().any(|c| c.id.0 == *id))
    {
        return Err(format!("request {id} passed the held write it overlaps"));
    }
    disk.set_free(Some(RESERVE));
    store.space_timer();
    for id in [1, 2, 5, 6] {
        if !answered(&mut store, &mut done, id) {
            return Err(format!("request {id} not answered once there was room"));
        }
    }
    if done.iter().any(|c| c.result.is_err()) {
        return Err(format!("a request failed: {done:?}"));
    }
    for id in [5, 6] {
        if read_of(&done, id) != Some(Ok(vec![0x56; BLOCK_USIZE])) {
            return Err(format!("read {id} out of order: {:?}", read_of(&done, id)));
        }
    }
    Ok(())
}

#[test]
fn during_a_hold_only_what_overlaps_a_held_write_waits() {
    for io in each_io() {
        unrelated_go_on(io).unwrap_or_else(|e| panic!("{io:?}: {e}"));
    }
}

/// The requests that wait behind a held write go on, when it does, in
/// one pass of the deferred queue, and in the order they came where
/// they overlap (#245's review: the reverse-order and skip-next mutants
/// of `run_deferred` survived). On the caller's thread, where each runs
/// to its end at once: after the timer's turn that lets the held write
/// go, and before any poll, nothing waits, the answers are in the order
/// the requests came, and each read sees the write before it. Plants:
/// the deferred run from the back; one skipped after each that runs.
fn deferred_in_one_pass(mutants: u128) -> Result<(), String> {
    let disk = created(89, 0);
    let mut store = start_io(&disk, mutants, false, OTHER_IO[1]).map_err(|e| e.to_string())?;
    let mut done = Vec::new();
    store.set_dirty_data_max(Some(DIRTY));
    disk.set_free(Some(RESERVE - 1));
    store.space_timer();
    submit(&mut store, 1, write_op(5, 0x01));
    until_held(&mut store, &mut done, 1);
    submit(&mut store, 2, write_op(5, 0x02));
    submit(&mut store, 3, read_op(5));
    submit(&mut store, 4, write_op(5, 0x04));
    submit(&mut store, 5, read_op(5));
    submit(&mut store, 6, read_op(5));
    if store.deferred.len() != 5 || !done.is_empty() {
        return Err(format!(
            "not all waiting: {} {done:?}",
            store.deferred.len()
        ));
    }
    disk.set_free(Some(RESERVE));
    store.space_timer();
    if !store.deferred.is_empty() {
        let left: Vec<u64> = store.deferred.iter().map(|r| r.id.0).collect();
        return Err(format!("left waiting after the pass: {left:?}"));
    }
    store.poll(&mut done);
    let order: Vec<u64> = done.iter().map(|c| c.id.0).collect();
    if order != [1, 2, 3, 4, 5, 6] {
        return Err(format!("answered in the order {order:?}"));
    }
    for (id, byte) in [(3, 0x02), (5, 0x04), (6, 0x04)] {
        if read_of(&done, id) != Some(Ok(vec![byte; BLOCK_USIZE])) {
            return Err(format!("read {id}: {:?}", read_of(&done, id)));
        }
    }
    Ok(())
}

#[test]
fn what_waits_behind_a_held_write_goes_on_in_one_pass_and_in_order() {
    deferred_in_one_pass(0).unwrap_or_else(|e| panic!("{e}"));
    for mutant in [Mutants::DEFERRED_REVERSED, Mutants::DEFERRED_SKIPS_NEXT] {
        assert!(
            deferred_in_one_pass(mutant).is_err(),
            "mutant {mutant:#x} not noticed"
        );
    }
}

/// A flush passes a chain of writes that wait for a held write: one
/// that overlaps the held write, and one that overlaps only that one.
/// What waits ahead is looked at in the order it came, so the second is
/// known to wait for the hold through the first (#245's review: the
/// reverse-order mutant of `waits_behind` survived). Plant: what waits
/// ahead looked at from the back, which takes the second for a write
/// the flush must wait for, and the flush waits for the hold.
fn flush_passes_a_chain(mutants: u128, io: IoMode) -> Result<(), String> {
    let disk = created(90, 0);
    let mut store = start_io(&disk, mutants, false, io).map_err(|e| e.to_string())?;
    let mut done = Vec::new();
    store.set_dirty_data_max(Some(DIRTY));
    disk.set_free(Some(RESERVE - 1));
    store.space_timer();
    submit(&mut store, 1, write_op(5, 0x01));
    until_held(&mut store, &mut done, 1);
    let two = |block: u64, byte: u8| Op::Write {
        offset: block * BLOCK,
        data: Buf::filled(2, byte),
    };
    submit(&mut store, 2, two(5, 0x02));
    submit(&mut store, 3, two(6, 0x03));
    submit(&mut store, 4, Op::Flush);
    if !answered(&mut store, &mut done, 4) {
        return Err("the flush waited for the hold".into());
    }
    if let Some(c) = done.iter().find(|c| c.id.0 != 4) {
        return Err(format!("request {} passed the held write", c.id.0));
    }
    disk.set_free(Some(RESERVE));
    store.space_timer();
    for id in [1, 2, 3] {
        if !answered(&mut store, &mut done, id) {
            return Err(format!("request {id} not answered once there was room"));
        }
    }
    Ok(())
}

#[test]
fn a_flush_passes_a_chain_of_writes_that_wait_for_a_held_write() {
    for io in each_io() {
        flush_passes_a_chain(0, io).unwrap_or_else(|e| panic!("{io:?}: {e}"));
        assert!(
            flush_passes_a_chain(Mutants::WAITS_BEHIND_REVERSED, io).is_err(),
            "the reverse-order mutant not noticed on {io:?}"
        );
    }
}

/// A request deferred behind a busy request on the threads, and queued
/// behind one that waits for a held write it does not overlap, is
/// answered once the busy one ends, not when the hold does: the
/// deferred queue is run past what must still wait. The write that
/// waits for the hold is still not answered then. On the I/O with
/// threads, where a request can be busy while others are received. A
/// store left with a request that waits is leaked, not dropped: its
/// drop would wait for it, and the test would hang, not fail.
fn deferred_go_on_past_the_held(io: IoMode) -> Result<(), String> {
    let disk = created(88, 0);
    let mut store = start_io(&disk, 0, false, io).map_err(|e| e.to_string())?;
    let result = deferred_go_on_with(&disk, &mut store);
    if result.is_err() {
        disk.release_direct_io();
        std::mem::forget(store);
    }
    result
}

fn deferred_go_on_with(disk: &SimDisk, store: &mut InPlace<SimDisk>) -> Result<(), String> {
    let mut done = Vec::new();
    store.set_dirty_data_max(Some(DIRTY));
    disk.set_free(Some(RESERVE - 1));
    store.space_timer();
    submit(store, 1, write_op(5, 0x55));
    until_held(store, &mut done, 1);
    // Over the held write: it waits, first in the deferred queue.
    submit(store, 2, write_op(5, 0x56));
    // A write that allocates nothing (block 3 was written at the
    // creation), kept busy on a thread.
    disk.hold_direct_io(1);
    let _release = Releases(disk);
    submit(store, 3, write_op(3, 0x34));
    super::until_held(disk);
    // A read of block 3: it waits for the busy write, behind write 2.
    submit(store, 4, read_op(3));
    settle_for(store, &mut done, 20);
    if let Some(id) = [2, 3, 4]
        .into_iter()
        .find(|id| done.iter().any(|c| c.id.0 == *id))
    {
        return Err(format!("request {id} answered while it had to wait"));
    }
    disk.release_direct_io();
    for id in [3, 4] {
        if !answered(store, &mut done, id) {
            return Err(format!("request {id} waited for the hold"));
        }
    }
    if read_of(&done, 4) != Some(Ok(vec![0x34; BLOCK_USIZE])) {
        return Err(format!("the read of block 3: {:?}", read_of(&done, 4)));
    }
    if done.iter().any(|c| c.id.0 == 2) {
        return Err("write 2 passed the held write it overlaps".into());
    }
    disk.set_free(Some(RESERVE));
    store.space_timer();
    for id in [1, 2] {
        if !answered(store, &mut done, id) {
            return Err(format!("write {id} not answered once there was room"));
        }
    }
    if done.iter().any(|c| c.result.is_err()) {
        return Err(format!("a request failed: {done:?}"));
    }
    if read(store, 5).map_err(|e| e.to_string())? != vec![0x56; BLOCK_USIZE] {
        return Err("the two writes of block 5 out of order".into());
    }
    Ok(())
}

#[test]
fn a_request_deferred_behind_a_busy_one_goes_on_past_one_that_waits_for_a_hold() {
    for io in each_io().filter(|io| io.threads > 0) {
        deferred_go_on_past_the_held(io).unwrap_or_else(|e| panic!("{io:?}: {e}"));
    }
}

/// One line per hold, not per turn of the timer: a hold lasts from the
/// first held write until none is held (a write tried again on a thread
/// is still held until it is answered). Several turns of the timer
/// during one hold give one line; a hold after the lane emptied gives
/// another. For each hold, on each I/O.
fn one_line_per_hold(hold: Hold, io: IoMode) -> Result<(), String> {
    let disk = created(87, 0);
    let mut store = start_io(&disk, 0, false, io).map_err(|e| e.to_string())?;
    let mut done = Vec::new();
    store.set_dirty_data_max(Some(DIRTY));
    let mut lines = 0;
    for (round, (first, second)) in [(1, 2), (3, 4)].into_iter().enumerate() {
        match hold {
            Hold::Enospc => disk.fill_up(HOME_NAME),
            Hold::FreeSpace => disk.set_free(Some(RESERVE - 1)),
            Hold::Bound => unreachable!("a complete volume has no bound"),
        }
        store.space_timer();
        submit(&mut store, first, write_op(5 + round as u64 * 4, 0x55));
        until_held(&mut store, &mut done, 1);
        submit(&mut store, second, write_op(6 + round as u64 * 4, 0x56));
        for _ in 0..5 {
            settle_for(&mut store, &mut done, 10);
            lines += usize::from(store.take_hold_said().is_some());
            store.space_timer();
        }
        settle_for(&mut store, &mut done, 10);
        lines += usize::from(store.take_hold_said().is_some());
        if lines != round + 1 {
            return Err(format!("{lines} lines after hold {}", round + 1));
        }
        disk.make_room();
        disk.set_free(Some(RESERVE * 4));
        store.space_timer();
        for id in [first, second] {
            if !answered(&mut store, &mut done, id) {
                return Err(format!("write {id} not answered once there was room"));
            }
        }
        lines += usize::from(store.take_hold_said().is_some());
    }
    if lines != 2 {
        return Err(format!("{lines} lines for two holds"));
    }
    Ok(())
}

#[test]
fn a_hold_says_its_line_once_however_many_turns_it_lasts() {
    for hold in [Hold::FreeSpace, Hold::Enospc] {
        for io in each_io() {
            one_line_per_hold(hold, io).unwrap_or_else(|e| panic!("{hold:?} {io:?}: {e}"));
        }
    }
}

/// A release of a cut runs the held writes again at once, without the
/// timer (item 1, point 6: a release never waits on ZFS, nor on the
/// timer).
fn released(mutants: u128, io: IoMode) -> Result<(), String> {
    let disk = created(83, 0);
    let region = super::cuts::region();
    let mut store = super::cuts::start_on(&disk, mutants, &region, io);
    write(&mut store, 5, 0x55).map_err(|e| e.to_string())?;
    super::cuts::group(&mut store, 100, 7, 70);
    let mut done = Vec::new();
    disk.fill_up(HOME_NAME);
    submit(&mut store, 1, write_op(9, 0x99));
    until_held(&mut store, &mut done, 1);
    disk.make_room();
    if !store.release_cut(1) {
        return Err("cut 1 not released".into());
    }
    settle_for(&mut store, &mut done, 50);
    match done.iter().find(|c| c.id.0 == 1) {
        Some(c) if c.result.is_ok() => Ok(()),
        Some(c) => Err(format!("the held write failed: {:?}", c.result)),
        None => Err("the release did not run the held write again".into()),
    }
}

#[test]
fn a_release_runs_the_held_writes_again() {
    for io in each_io() {
        released(0, io).unwrap_or_else(|e| panic!("{io:?}: {e}"));
    }
    for io in each_io() {
        assert!(
            released(Mutants::RELEASE_NOT_RETRYING, io).is_err(),
            "a release that waits for the timer is not noticed on {io:?}"
        );
    }
}

/// A cut is frozen while `op`, a change of block 9 to `content`, is held
/// in `hold`. When the change goes on, the cut state is told of it again,
/// in the new epoch: cut 2 reads what it read while the change was held,
/// and cut 3 holds the change, though cut 2 was let go without it.
fn frozen_during_a_hold(hold: Hold, op: Op, content: u8, io: IoMode) {
    let case = format!("{hold:?}, {op:?}, {io:?}");
    let nine = |store: &mut InPlace<SimDisk>, cut: u64| {
        let mut buf = Buf::filled(1, 0xEE);
        let held = store.read_cut(cut, 9, &mut buf).expect("reads");
        held.then(|| buf.to_vec())
    };
    let disk = created(89, 0);
    let region = super::cuts::region();
    let mut store = super::cuts::start_on(&disk, 0, &region, io);
    // The groups' uberblocks go to one slot, which has its space now.
    let group = |store: &mut InPlace<SimDisk>, number: u64| {
        let txg = 7 + number * super::cuts::RING_SLOTS;
        super::cuts::group(store, 100 * number, txg, 70 + number);
        assert_eq!(store.cuts().count, number, "{case}");
    };
    group(&mut store, 1);
    assert!(store.release_cut(1), "{case}");
    match hold {
        Hold::Enospc => disk.fill_up(HOME_NAME),
        _ => {
            store.set_dirty_data_max(Some(DIRTY));
            disk.set_free(Some(RESERVE - 1));
            store.space_timer();
        }
    }
    let mut done = Vec::new();
    submit(&mut store, 1, op);
    until_held(&mut store, &mut done, 1);
    group(&mut store, 2);
    assert_eq!(store.space_figures().hold, Some(hold), "{case}");
    let at_the_instant = nine(&mut store, 2);

    disk.make_room();
    disk.set_free(Some(RESERVE));
    store.space_timer();
    assert!(until_done(&mut store, &mut done, 1), "{case}");
    assert!(done.iter().all(|c| c.result.is_ok()), "{case}: {done:?}");
    assert_eq!(nine(&mut store, 2), at_the_instant, "{case}: cut 2");
    assert!(store.release_cut(2), "{case}");
    group(&mut store, 3);
    let changed = Some(vec![content; BLOCK_USIZE]);
    assert_eq!(nine(&mut store, 3), changed, "{case}: cut 3");
}

/// A write or a write-zeroes held for space, with a cut frozen
/// meanwhile, passes through the cut state again before it begins. The
/// defect (A7 of `docs/fip-0001-stage2-model.md`, §3.4): it is tried
/// again without that, so cut 2 reads content written after its instant,
/// and cut 3 lacks the change.
#[test]
fn a_change_held_across_a_cut_is_told_to_the_cut_state_again() {
    for hold in [Hold::FreeSpace, Hold::Enospc] {
        for io in each_io() {
            frozen_during_a_hold(hold, write_op(9, 0x99), 0x99, io);
            // Through the cache zeros are a deallocation, never held.
            if io.direct {
                let (offset, len) = (9 * BLOCK, BLOCK);
                frozen_during_a_hold(hold, Op::WriteZeroes { offset, len }, 0, io);
            }
        }
    }
}

/// A failed volume fails its held writes with it, and a drop with
/// writes held, and a write waiting behind one, ends: both are left
/// undone, as a kill leaves them, for the kernel to hand to the next
/// server.
#[test]
fn held_writes_fail_with_the_volume_and_a_drop_leaves_them() {
    let disk = created(84, 0);
    let mut store = start_io(&disk, 0, false, IoMode::default()).expect("starts");
    let mut done = Vec::new();
    disk.fill_up(HOME_NAME);
    submit(&mut store, 1, write_op(5, 0x55));
    until_held(&mut store, &mut done, 1);
    store.fail_now();
    assert!(until_done(&mut store, &mut done, 1));
    assert_eq!(done[0].result, Err(BlkError::Failed));
    assert_eq!(store.writes_held(), 0);
    drop(store);

    let disk = created(85, 0);
    let mut store = start_io(&disk, 0, false, IoMode::default()).expect("starts");
    disk.fill_up(HOME_NAME);
    submit(&mut store, 1, write_op(5, 0x55));
    until_held(&mut store, &mut done, 1);
    submit(&mut store, 2, write_op(5, 0x56));
    submit(&mut store, 3, read_op(5));
    let began = std::time::Instant::now();
    drop(store);
    assert!(began.elapsed() < Duration::from_secs(5));
}

fn read_op(block: u64) -> Op {
    Op::Read {
        offset: block * BLOCK,
        buf: Buf::filled(1, 0xEE),
    }
}

/// A step of a program with the space faults.
#[derive(Debug, Clone, Copy)]
enum SpaceStep {
    Write {
        block: u64,
        count: u64,
        byte: u8,
    },
    Zeroes {
        block: u64,
        count: u64,
    },
    Flush,
    Wait,
    /// The image's file system fills ([`SimDisk::fill_up`]).
    Fill,
    /// It has room again.
    Room,
    /// Its free space falls under the reserve.
    Short,
    /// Its free space is above the reserve.
    Plenty,
    /// The free-space timer.
    Timer,
}

/// The blocks a space program works in: more than [`WINDOW`], so that
/// more of its writes allocate.
const SPACE_WINDOW: u64 = 48;

fn space_steps(seed: u64, n: usize) -> Vec<SpaceStep> {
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
            let block = (z >> 16) % (SPACE_WINDOW - count + 1);
            match z % 20 {
                0..=6 => SpaceStep::Write {
                    block,
                    count,
                    byte: (z >> 24) as u8 | 1,
                },
                7 => SpaceStep::Zeroes { block, count },
                8..=10 => SpaceStep::Flush,
                11 | 12 => SpaceStep::Wait,
                13 => SpaceStep::Fill,
                14 => SpaceStep::Room,
                15 => SpaceStep::Short,
                16 => SpaceStep::Plenty,
                _ => SpaceStep::Timer,
            }
        })
        .collect()
}

/// A block's versions, oldest first, with the newest acknowledged and
/// the one a completed flush covers.
struct Versions {
    all: Vec<Vec<u8>>,
    acked: usize,
    floor: usize,
}

/// A random program of writes, write-zeroes and flushes with the image's
/// file system filling and emptying and its free space falling under
/// the reserve and rising, the timer between, then room, the timer
/// until everything held is answered, and the simulated disk's power
/// cut. No request may fail, and every block must be explained by the
/// volatile-cache disk (R9): a flush covers what was acknowledged when
/// it was received, which a held write is not, so a flush that passes
/// one does not promise it.
fn space_program(seed: u64, mutants: u128, io: IoMode) -> Result<[bool; 2], String> {
    let disk = created(seed, 3);
    let mut store = start_io(&disk, mutants, false, io).map_err(|e| e.to_string())?;
    store.set_dirty_data_max(Some(DIRTY));
    let mut blocks: Vec<Versions> = (0..SPACE_WINDOW)
        .map(|b| Versions {
            all: vec![vec![if b == 3 { 0x33 } else { 0 }; BLOCK_USIZE]],
            acked: 0,
            floor: 0,
        })
        .collect();
    let mut writes: BTreeMap<RequestId, Vec<(usize, usize)>> = BTreeMap::new();
    let mut flushes: BTreeMap<RequestId, Vec<usize>> = BTreeMap::new();
    let mut done = Vec::new();
    // Whether the program held a write for ENOSPC, and for free space.
    let mut seen = [false; 2];
    let settle = |done: &mut Vec<Completion>,
                  blocks: &mut Vec<Versions>,
                  writes: &mut BTreeMap<RequestId, Vec<(usize, usize)>>,
                  flushes: &mut BTreeMap<RequestId, Vec<usize>>|
     -> Result<(), String> {
        for c in done.drain(..) {
            if let Err(e) = c.result {
                return Err(format!("seed {seed}: request {} failed: {e}", c.id.0));
            }
            for (b, version) in writes.remove(&c.id).unwrap_or_default() {
                blocks[b].acked = blocks[b].acked.max(version);
            }
            for (b, mark) in flushes
                .remove(&c.id)
                .unwrap_or_default()
                .into_iter()
                .enumerate()
            {
                blocks[b].floor = blocks[b].floor.max(mark);
            }
        }
        Ok(())
    };
    for (id, step) in (1u64..).zip(space_steps(seed, 60)) {
        let request = |op| Request {
            id: RequestId(id),
            op,
        };
        let mut version = |blocks: &mut Vec<Versions>, block: u64, count: u64, byte: u8| {
            let mut mine = Vec::new();
            for b in block..block + count {
                let versions = &mut blocks[b as usize].all;
                versions.push(vec![byte; BLOCK_USIZE]);
                mine.push((b as usize, versions.len() - 1));
            }
            writes.insert(RequestId(id), mine);
        };
        match step {
            SpaceStep::Write { block, count, byte } => {
                version(&mut blocks, block, count, byte);
                store
                    .submit(request(Op::Write {
                        offset: block * BLOCK,
                        data: Buf::filled(count as usize, byte),
                    }))
                    .map_err(|e| e.to_string())?;
            }
            SpaceStep::Zeroes { block, count } => {
                version(&mut blocks, block, count, 0);
                store
                    .submit(request(Op::WriteZeroes {
                        offset: block * BLOCK,
                        len: count * BLOCK,
                    }))
                    .map_err(|e| e.to_string())?;
            }
            SpaceStep::Flush => {
                flushes.insert(RequestId(id), blocks.iter().map(|b| b.acked).collect());
                store
                    .submit(request(Op::Flush))
                    .map_err(|e| e.to_string())?;
            }
            SpaceStep::Wait => {
                store.wait(&mut done, Duration::from_millis(5));
            }
            SpaceStep::Fill => disk.fill_up(HOME_NAME),
            SpaceStep::Room => disk.make_room(),
            SpaceStep::Short => disk.set_free(Some(RESERVE / 2)),
            SpaceStep::Plenty => disk.set_free(Some(RESERVE * 4)),
            SpaceStep::Timer => store.space_timer(),
        }
        store.poll(&mut done);
        settle(&mut done, &mut blocks, &mut writes, &mut flushes)?;
        match store.space_figures().hold {
            Some(Hold::Enospc) => seen[0] = true,
            Some(Hold::FreeSpace) => seen[1] = true,
            Some(Hold::Bound) => return Err("a bound's hold on a complete volume".into()),
            None => {}
        }
    }
    disk.make_room();
    disk.set_free(Some(RESERVE * 4));
    let began = std::time::Instant::now();
    while store.in_flight() > 0 {
        if began.elapsed() > Duration::from_secs(10) {
            let left = (store.in_flight(), store.writes_held());
            std::mem::forget(store);
            return Err(format!(
                "seed {seed}: (in flight, held) {left:?} after room"
            ));
        }
        store.space_timer();
        store.wait(&mut done, Duration::from_millis(5));
        settle(&mut done, &mut blocks, &mut writes, &mut flushes)?;
    }
    if store.is_failed() {
        return Err(format!("seed {seed}: the volume failed"));
    }
    drop(store);
    disk.power_cut(SeededCut::new(seed));
    let mut store = start_io(&disk, 0, false, io).map_err(|e| e.to_string())?;
    for (b, block) in blocks.iter().enumerate() {
        let got = read(&mut store, b as u64).map_err(|e| e.to_string())?;
        let durable = &block.all[block.floor];
        let since = &block.all[block.floor + 1..];
        if let Err(sector) = volatile_cache_explains(&got, durable, since, false) {
            return Err(format!(
                "seed {seed}: block {b}, sector {sector}: {:#04x}, none of {:?}",
                got[sector * 512],
                block.all[block.floor..]
                    .iter()
                    .map(|v| v[sector * 512])
                    .collect::<Vec<_>>()
            ));
        }
    }
    Ok(seen)
}

/// Acceptance (R9 against the model): programs with both holds fail no
/// request and keep what was promised, with each I/O; among them,
/// programs that held writes for ENOSPC and for free space.
#[test]
fn held_writes_keep_what_the_volatile_cache_disk_promises() {
    for io in each_io() {
        let mut seen = [0; 2];
        for seed in 1..=60 {
            let held = space_program(seed, 0, io).unwrap_or_else(|e| panic!("{io:?}: {e}"));
            for (count, held) in seen.iter_mut().zip(held) {
                *count += u32::from(held);
            }
        }
        assert!(seen.iter().all(|&n| n >= 10), "{io:?}: holds seen {seen:?}");
    }
}

/// The programs notice each defect of the holds.
#[test]
fn the_space_programs_notice_each_defect_of_the_holds() {
    for mutant in [
        Mutants::ENOSPC_FAILS,
        Mutants::HELD_LOST,
        Mutants::HELD_ACKED,
        Mutants::TIMER_NOT_RETRYING,
    ] {
        let noticed = (1..=60).any(|seed| space_program(seed, mutant, IoMode::default()).is_err());
        assert!(noticed, "mutant {mutant:#x} not noticed");
    }
}

/// `serve --plant hold-error` (M3.8, step 4c) on a `complete` volume: a
/// write under the reserve, and one that meets ENOSPC, are held with
/// the plant off; with it on each fails with the volume instead, as an
/// ENOSPC did before step 3, and nothing is held. `None` where the
/// write was held, else its answer.
fn hold_error(plant: bool, hold: Hold, io: IoMode) -> Result<Option<Result<(), BlkError>>, String> {
    let disk = created(84, 0);
    let mut store = start_io(&disk, 0, false, io).map_err(|e| e.to_string())?;
    if plant && !store.plant(Plant::HoldError) {
        return Err("not planted".into());
    }
    match hold {
        Hold::FreeSpace => {
            store.set_dirty_data_max(Some(DIRTY));
            disk.set_free(Some(RESERVE - 1));
            store.space_timer();
        }
        _ => disk.fill_up(HOME_NAME),
    }
    let mut done = Vec::new();
    submit(&mut store, 1, write_op(5, 0x55));
    settle_for(&mut store, &mut done, 50);
    let f = store.space_figures();
    let answer = done.iter().find(|c| c.id.0 == 1).map(|c| c.result);
    let held = (f.hold, f.writes_held) == (Some(hold), 1);
    if held == answer.is_some() || store.is_failed() != answer.is_some() {
        return Err(format!("{f:?}, {done:?}, failed {}", store.is_failed()));
    }
    Ok(answer)
}

#[test]
fn the_plant_hold_error_fails_a_write_instead_of_holding_it() {
    for hold in [Hold::FreeSpace, Hold::Enospc] {
        for io in each_io() {
            let what = format!("{hold:?} {io:?}");
            assert_eq!(hold_error(false, hold, io), Ok(None), "{what}");
            assert_eq!(
                hold_error(true, hold, io),
                Ok(Some(Err(BlkError::Failed))),
                "{what}"
            );
        }
    }
}

/// `serve --plant no-wake` (M3.8, step 4c) on a `complete` volume: the
/// release of [`released`] no longer runs the held write again; the
/// timer's turn still does.
#[test]
fn the_plant_no_wake_leaves_a_write_held_past_a_release_to_the_timer() {
    for io in each_io() {
        let disk = created(85, 0);
        let region = super::cuts::region();
        let mut store = super::cuts::start_on(&disk, 0, &region, io);
        assert!(store.plant(Plant::NoWake));
        assert_eq!(store.planted(), [Plant::NoWake]);
        write(&mut store, 5, 0x55).expect("written");
        super::cuts::group(&mut store, 100, 7, 70);
        let mut done = Vec::new();
        disk.fill_up(HOME_NAME);
        submit(&mut store, 1, write_op(9, 0x99));
        until_held(&mut store, &mut done, 1);
        disk.make_room();
        assert!(store.release_cut(1), "{io:?}");
        settle_for(&mut store, &mut done, 50);
        assert!(done.is_empty(), "{io:?}: the release ran it: {done:?}");
        store.space_timer();
        assert!(answered(&mut store, &mut done, 1), "{io:?}: the timer");
        assert!(done[0].result.is_ok(), "{io:?}: {done:?}");
    }
}

/// The plants' names, as `serve --plant` takes them; the three of a
/// `cache` volume plant nothing on a `complete` one.
#[test]
fn the_plants_are_named_and_those_of_a_cache_volume_refused_on_a_complete_one() {
    let names: Vec<_> = Plant::ALL.iter().map(|plant| plant.name()).collect();
    assert_eq!(
        names,
        [
            "hold-error",
            "no-fallback",
            "no-evict",
            "no-wake",
            "punch-first"
        ]
    );
    for plant in Plant::ALL {
        assert_eq!(Plant::named(plant.name()), Some(plant));
    }
    assert_eq!(Plant::named("no-evict "), None);
    assert_eq!(Plant::named("punch"), None);
    let disk = created(86, 0);
    let mut store = start_io(&disk, 0, false, IoMode::default()).expect("started");
    for plant in Plant::ALL {
        assert_eq!(store.plant(plant), !plant.cache_only(), "{plant:?}");
    }
    assert_eq!(store.planted(), [Plant::HoldError, Plant::NoWake]);
}

/// The longest a write was held (`cache_held_longest_ms`, G2's figure,
/// M3.9's preparation) is kept once the write is answered, where the
/// oldest held write's age (`cache_held_oldest_ms`) goes back to 0;
/// while a write is held it is at least that age.
fn held_longest(more: u32) -> Result<(), String> {
    let disk = created(81, 0);
    let mut store = start_io(&disk, 0, false, IoMode::default()).map_err(|e| e.to_string())?;
    store.plant_more(more);
    let mut done = Vec::new();
    if store.space_figures().held_longest_ms != 0 {
        return Err(format!("before a hold: {:?}", store.space_figures()));
    }
    disk.fill_up(HOME_NAME);
    submit(&mut store, 1, write_op(5, 0x55));
    until_held(&mut store, &mut done, 1);
    std::thread::sleep(Duration::from_millis(30));
    let f = store.space_figures();
    if f.held_oldest_ms < 30 || f.held_longest_ms < f.held_oldest_ms {
        return Err(format!("while held: {f:?}"));
    }
    disk.make_room();
    store.space_timer();
    if !answered(&mut store, &mut done, 1) {
        return Err("not answered once there was room".into());
    }
    let f = store.space_figures();
    if f.writes_held != 0 || f.held_oldest_ms != 0 {
        return Err(format!("after the answer: {f:?}"));
    }
    if f.held_longest_ms < 30 {
        return Err(format!("the longest hold not kept: {f:?}"));
    }
    Ok(())
}

#[test]
fn the_longest_a_write_was_held_is_kept_after_its_answer() {
    held_longest(0).unwrap_or_else(|e| panic!("{e}"));
}

/// Mutant: the hold's length not kept at the write's answer.
#[test]
fn the_longest_hold_test_notices_the_length_not_kept() {
    let said = held_longest(MoreMutants::HELD_LONGEST_NOT_KEPT).expect_err("caught");
    assert!(said.contains("the longest hold not kept"), "{said}");
}
