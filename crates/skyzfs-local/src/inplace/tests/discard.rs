//! Discard tracking (M4.2, `docs/skyzfs-m4-discard-plan.md`): through
//! the store, each rule with the planted defect it catches. The rules of
//! the discard plane in the cut state alone are `state/tests.rs`'s.

use super::cuts::{
    cut_block, group, region, ring, slot_write, stamped, start_on, uberblock_write, ON_CALLER,
    TEST_BOUND, TEST_INTENT_REGION,
};
use super::*;

/// The discard of blocks `first` to `first + count`, as an `Op`.
fn discard(first: u64, count: u64) -> Op {
    Op::Discard {
        offset: first * BLOCK,
        len: count * BLOCK,
    }
}

/// Block `block` of held cut `number` (or of the held cuts before it).
fn byte_of(store: &mut InPlace<SimDisk>, number: u64, block: u64) -> u8 {
    cut_block(store, number, block)[0]
}

/// Every run of discards held cut `number`'s slices name, and the
/// blocks they say are saved reads, read four blocks a slice.
fn sliced_discards(store: &mut InPlace<SimDisk>, number: u64) -> (Vec<(u64, u64)>, u64, Vec<u64>) {
    let mut buf = Buf::filled(4, 0);
    let mut from = 0;
    let (mut runs, mut saved, mut read) = (Vec::new(), 0, Vec::new());
    loop {
        let slice = store.read_cut_from(number, from, &mut buf).expect("reads");
        runs.extend(slice.discards.iter().copied());
        saved += slice.discard_saved;
        read.extend(slice.blocks.iter().copied());
        match slice.next {
            Some(next) => from = next,
            None => break,
        }
    }
    (runs, saved, read)
}

/// What cut 2 holds of a volume where, after cut 1, block 10 was written
/// and blocks 10 to 12 discarded, block 12 written again, block 14
/// discarded and block 13 written: the blocks cut 2 holds as discarded,
/// the runs of its slices, the reads saved, the blocks its slices read,
/// cut 2's bytes of blocks 10, 12 and 13, and the store's figures.
#[allow(clippy::type_complexity)]
fn cut_after_discards(
    more: u32,
) -> (
    Vec<u64>,
    Vec<(u64, u64)>,
    u64,
    Vec<u64>,
    [u8; 3],
    DiscardFigures,
) {
    let disk = created(60, 0);
    let region = region();
    let mut store = start_on(&disk, 0, &region, ON_CALLER);
    store.plant_more(more);
    write(&mut store, 10, 0xA0).unwrap();
    group(&mut store, 100, 7, 70);
    write(&mut store, 10, 0xAA).unwrap();
    assert!(run(&mut store, 200, discard(10, 3)).result.is_ok());
    write(&mut store, 12, 0xBB).unwrap();
    assert!(run(&mut store, 201, discard(14, 1)).result.is_ok());
    write(&mut store, 13, 0xCC).unwrap();
    group(&mut store, 300, 8, 80);
    let held: Vec<u64> = store.held_cuts().iter().map(|c| c.number).collect();
    assert_eq!(held, [1, 2]);
    let discarded = store.cut_discarded(2);
    let (runs, saved, read) = sliced_discards(&mut store, 2);
    let bytes = [10, 12, 13].map(|block| byte_of(&mut store, 2, block));
    (discarded, runs, saved, read, bytes, store.discard_figures())
}

/// A discard goes into the next cut as a hole: cut 2 reads zeros for
/// blocks 10, 11 and 14, its slices name them as runs of discards and
/// read none of them, and block 10, written in the epoch before its
/// discard, counts as a read saved. A write after a discard wins (block
/// 12), and a block beside a discard is not one (block 13). Cut 1,
/// whose instant came before them, still reads block 10 as written then.
/// A discard noted at the next cut and not this one, and a write that
/// leaves the bit, are each noticed.
#[test]
fn a_discard_is_a_hole_in_the_next_cut_and_a_write_after_it_wins() {
    let (discarded, runs, saved, read, bytes, figures) = cut_after_discards(0);
    assert_eq!(discarded, [10, 11, 14]);
    assert_eq!(runs, [(10, 2), (14, 1)]);
    assert_eq!(
        saved, 1,
        "block 10 was written in the epoch, then discarded"
    );
    for block in [10, 11, 14] {
        assert!(!read.contains(&block), "block {block} is read: {read:?}");
    }
    assert!(read.contains(&12) && read.contains(&13), "{read:?}");
    assert_eq!(bytes, [0, 0xBB, 0xCC]);
    assert_eq!((figures.ops, figures.blocks), (2, 4));
    assert_eq!((figures.rewinds, figures.start_whole), (0, 0));

    let (discarded, _, _, _, bytes, _) = cut_after_discards(MoreMutants::DISCARD_NOT_FROZEN);
    assert!(
        discarded.is_empty() && bytes[0] == 0xAA,
        "the open map's discards left to the next cut: not noticed"
    );
    let (discarded, _, _, _, bytes, _) = cut_after_discards(MoreMutants::DISCARD_KEEPS_ON_WRITE);
    assert!(
        discarded.contains(&12) && bytes[1] == 0,
        "a write that keeps the discard bit: not noticed"
    );
}

/// What cut 2, which discarded block 20 (written 0x11 before cut 1),
/// reads for it after block 20 is written again: before a restart, and
/// after one, which forgets the discard bits.
fn copy_of_a_discarded_block(more: u32) -> (u8, u8) {
    let disk = created(61, 0);
    let region = region();
    let mut store = start_on(&disk, 0, &region, ON_CALLER);
    store.plant_more(more);
    write(&mut store, 20, 0x11).unwrap();
    group(&mut store, 100, 7, 70);
    assert!(run(&mut store, 200, discard(20, 1)).result.is_ok());
    group(&mut store, 300, 8, 80);
    write(&mut store, 20, 0x22).unwrap();
    let before = byte_of(&mut store, 2, 20);
    drop(store);
    disk.kill();
    let mut store = start_on(&disk, 0, &region, ON_CALLER);
    let held: Vec<u64> = store.held_cuts().iter().map(|c| c.number).collect();
    assert_eq!(held, [1, 2], "a restart takes the held cuts up");
    assert!(store.cut_discarded(2).is_empty(), "a restart forgets them");
    (before, byte_of(&mut store, 2, 20))
}

/// A held cut that discarded a block still gets its copy at the block's
/// next change, as any block does (copies by the changed bit alone): it
/// reads zeros through its discard bit, and after a restart, which
/// forgets that bit, the copy, never the bytes written after its
/// instant. No copy for a discarded block is noticed.
#[test]
fn a_discarded_block_is_copied_at_its_next_change() {
    assert_eq!(copy_of_a_discarded_block(0), (0, 0x11));
    assert_eq!(
        copy_of_a_discarded_block(MoreMutants::DISCARD_COPY_SKIPPED),
        (0, 0x22),
        "no copy for a discarded block: not noticed"
    );
}

/// A discard received behind a flush that waits for a sync under way
/// belongs to the cut after that flush's, as a write would: it is noted
/// when executed, on the queue's thread, after the flush's freeze. Cut 2
/// is group 8's; the discard of block 20 comes after its flush and is
/// not cut 2's (cut 3, which takes cut 2's map, holds it). Noted as
/// received (the defect `DISCARD_AT_RECEIPT`), it is in cut 2.
fn discard_behind_a_flush(more: u32) -> (Vec<u64>, Vec<u64>) {
    let disk = created(62, 0);
    let region = region();
    let mut store = start_on(&disk, 0, &region, OTHER_IO[0]);
    store.plant_more(more);
    group(&mut store, 100, 7, 70);
    for label in 0..skyzfs_uberblock::LABELS - 1 {
        let done = run(
            &mut store,
            200 + label as u64,
            uberblock_write(label, 8, 80),
        );
        assert!(done.result.is_ok());
    }
    let submit = |store: &mut InPlace<SimDisk>, id: u64, op: Op| {
        store
            .submit(Request {
                id: RequestId(id),
                op,
            })
            .unwrap()
    };
    // The last label's write is held on the thread; the flush after it
    // waits for it, and the discard waits behind the flush.
    disk.hold_direct_io(1);
    let _release = Releases(&disk);
    submit(
        &mut store,
        209,
        uberblock_write(skyzfs_uberblock::LABELS - 1, 8, 80),
    );
    until_held(&disk);
    submit(&mut store, 210, Op::Flush);
    submit(&mut store, 211, discard(20, 1));
    let mut done = Vec::new();
    let store = &mut release_and_drain(&disk, store, &mut done);
    assert!(done.iter().all(|c| c.result.is_ok()) && done.len() == 3);
    let held: Vec<u64> = store.held_cuts().iter().map(|c| c.number).collect();
    assert_eq!(held, [1, 2]);
    let two = store.cut_discarded(2);
    // Cut 3 takes cut 2's map, which waits, when its flush completes.
    group(store, 300, 9, 90);
    let held: Vec<u64> = store.held_cuts().iter().map(|c| c.number).collect();
    assert_eq!(held, [1, 3]);
    (two, store.cut_discarded(3))
}

#[test]
fn a_discard_behind_a_waiting_flush_belongs_to_the_next_cut() {
    assert_eq!(discard_behind_a_flush(0), (vec![], vec![20]));
    assert_eq!(
        discard_behind_a_flush(MoreMutants::DISCARD_AT_RECEIPT),
        (vec![20], vec![20]),
        "a discard noted as received: not noticed"
    );
}

/// The groups of a store's cuts, each `(txg, root)`, with a discard of
/// block 20 before the fourth: after each cut, the rewinds fired, the
/// held cuts, and whether the newest is whole.
fn rewinds_over(groups: &[(u64, u64)], more: u32) -> Vec<(u64, Vec<u64>, bool, Vec<u64>)> {
    let disk = created(63, 0);
    let region = region();
    let mut store = start_on(&disk, 0, &region, ON_CALLER);
    store.plant_more(more);
    let mut seen = Vec::new();
    for (step, &(txg, root)) in groups.iter().enumerate() {
        if step == 3 {
            assert!(run(&mut store, 5000, discard(20, 1)).result.is_ok());
        }
        group(&mut store, 100 * (step as u64 + 1), txg, root);
        let held: Vec<u64> = store.held_cuts().iter().map(|c| c.number).collect();
        let newest = held.last().copied().unwrap_or(0);
        seen.push((
            store.discard_figures().rewinds,
            held,
            store.cut_is_whole(newest),
            store.cut_discarded(newest),
        ));
    }
    seen
}

/// An import by `-T` back to group 10 after group 12: cut 4 is the first
/// of the fall and fires the rewind before its freeze (every held cut
/// abandoned, the open epoch whole, every discard bit gone, block 20's
/// included), so cut 4 is whole and alone held; the cuts after it,
/// still marked by rule (R) until the pool passes group 12, do not fire
/// again. A second `-T` inside that marked run (back to 10 after 11)
/// fires again though its cut is not the first of a fall: its group is
/// not above the cut before it. A trigger by the top alone (`REWIND_BY_TOP_ONLY`) misses it; a
/// rewind that keeps the discard bits, or clears them and marks nothing,
/// is noticed.
#[test]
fn a_rewind_abandons_every_cut_and_makes_the_next_whole() {
    let groups = [
        (10, 1),
        (11, 2),
        (12, 3),
        (10, 4),
        (11, 5),
        (10, 6),
        (11, 7),
    ];
    let seen = rewinds_over(&groups, 0);
    let rewinds: Vec<u64> = seen.iter().map(|s| s.0).collect();
    assert_eq!(rewinds, [0, 0, 0, 1, 1, 2, 2]);
    assert_eq!(seen[3].1, [4], "every cut before it abandoned");
    assert!(seen[3].2, "the first cut after the rewind is whole");
    assert!(seen[3].3.is_empty(), "with no discard: {:?}", seen[3]);
    assert!(!seen[4].2, "the next is not: {:?}", seen[4]);
    assert!(seen[5].1 == [6] && seen[5].2, "{:?}", seen[5]);

    let top_only = rewinds_over(&groups, MoreMutants::REWIND_BY_TOP_ONLY);
    assert_eq!(
        top_only.iter().map(|s| s.0).collect::<Vec<_>>(),
        [0, 0, 0, 1, 1, 1, 1],
        "a second rewind inside a marked run missed: not noticed"
    );
    let kept = rewinds_over(&groups, MoreMutants::REWIND_KEEPS_D);
    assert_eq!(
        kept[3].3,
        [20],
        "a rewind that keeps the discards: not noticed"
    );
    let not_whole = rewinds_over(&groups, MoreMutants::REWIND_NOT_WHOLE);
    assert!(
        !not_whole[3].2,
        "a rewind that marks nothing whole: not noticed"
    );
}

/// A pool made anew on the volume, below the old pool's top: its first
/// cut fires (the first of the fall), its next cuts, marked by rule (R)
/// until a restart, do not, and a `-T` on the new pool fires again.
#[test]
fn a_rewind_on_a_pool_made_anew_fires() {
    let groups = [(100, 1), (101, 2), (102, 3), (5, 4), (6, 5), (7, 6), (5, 7)];
    let rewinds: Vec<u64> = rewinds_over(&groups, 0).iter().map(|s| s.0).collect();
    assert_eq!(rewinds, [0, 0, 0, 1, 1, 1, 2]);
}

/// Whether each cut of a pool that writes `groups`, each `(txg, root)`,
/// fires the rewind trigger, with `mutants` planted. A cut that fires
/// must be whole and held alone.
fn fired_over(groups: &[(u64, u64)], mutants: u128) -> Vec<bool> {
    let disk = created(75, 0);
    let mut store = start_on(&disk, mutants, &region(), ON_CALLER);
    let mut fired = Vec::new();
    for (step, &(txg, root)) in groups.iter().enumerate() {
        let before = store.discard_figures().rewinds;
        group(&mut store, 100 * (step as u64 + 1), txg, root);
        let fires = store.discard_figures().rewinds > before;
        if fires {
            let number = step as u64 + 1;
            let held: Vec<u64> = store.held_cuts().iter().map(|c| c.number).collect();
            assert_eq!(held, [number], "{groups:?}: every cut before it abandoned");
            assert!(store.cut_is_whole(number), "{groups:?}: cut {number}");
        }
        fired.push(fires);
    }
    fired
}

/// The pool rewound by `-T`, going on, and then imported back to the
/// history the rewind abandoned: the first cut there fires the trigger
/// again. Blocks trimmed since the rewind, whose holes are committed, are
/// blocks that history reaches. A plain import takes the abandoned top
/// and writes above every group seen; `-T` to a lower group of it writes
/// below the top; and the top can be on the pool's log device alone, its
/// slot in this volume's rings written over by the group 32 below it.
/// Each test of where it can go back to has a defect that is noticed.
#[test]
fn a_return_to_the_abandoned_history_makes_the_next_cut_whole() {
    let plain = [(10, 1), (12, 2), (14, 3), (8, 4), (9, 5), (15, 6), (16, 7)];
    let lower = [(10, 1), (12, 2), (14, 3), (8, 4), (9, 5), (13, 6), (14, 7)];
    let covered = [(77, 1), (110, 2), (78, 3), (79, 4), (111, 5), (112, 6)];
    let (yes, no) = (true, false);
    let seven = [no, no, no, yes, no, yes, no];
    assert_eq!(fired_over(&plain, 0), seven);
    assert_eq!(fired_over(&lower, 0), seven);
    assert_eq!(fired_over(&covered, 0), [no, no, yes, no, yes, no]);

    let missed = [no, no, no, yes, no, no, no];
    for groups in [&plain, &lower] {
        assert_eq!(
            fired_over(groups, Mutants::RETURN_UNSEEN),
            missed,
            "{groups:?}: a return not seen: not noticed"
        );
    }
    assert_eq!(
        fired_over(&lower, Mutants::RETURN_BY_TOP_ONLY),
        missed,
        "a return below the top: not noticed"
    );
    assert_eq!(
        fired_over(&covered, Mutants::RETURN_BY_RINGS_ONLY),
        [no, no, yes, no, no, no],
        "a return to a top not in the rings: not noticed"
    );
}

/// The new history after a `-T`, going on past the abandoned top, fires
/// nothing after its first cut, whether it writes every group or, as a
/// pool that is idle at times, passes over some that the abandoned
/// history did not write either. Where it passes over one that is still
/// in the rings (12, then 14) the cut cannot be told from a return, and
/// fires: the price, once for each. Nor does a pool that never was
/// rewound fire where it passes over groups.
#[test]
fn a_pool_that_goes_on_after_a_rewind_fires_no_more() {
    let first = |groups: &[(u64, u64)]| -> Vec<u64> {
        let fired = fired_over(groups, 0);
        let all = groups.iter().zip(fired);
        all.filter(|(_, fires)| *fires).map(|(g, _)| g.0).collect()
    };
    let old = [(10, 1), (12, 2), (14, 3)];
    let then = |new: &[u64]| -> Vec<(u64, u64)> {
        let new = new.iter().map(|&txg| (txg, 100 + txg));
        old.into_iter().chain(new).collect()
    };
    let every: Vec<u64> = (8..18).collect();
    assert_eq!(first(&then(&every)), [8]);
    assert_eq!(first(&then(&[7, 9, 10, 12, 14, 17, 20])), [7]);
    assert_eq!(first(&then(&[8, 10, 11, 13, 15, 19])), [8, 13, 15]);
    assert_eq!(first(&[(10, 1), (12, 2), (20, 3), (33, 4)]), []);
}

/// The start after a daemon was lost, on the device taken over where
/// `taken_over`, else on a device created anew, with `more` planted for
/// it.
fn start_planted(
    disk: &SimDisk,
    region: &state::MemRegion,
    more: u32,
    taken_over: bool,
) -> InPlace<SimDisk> {
    let options = OpenOptions {
        io: ON_CALLER,
        hold_cuts: Some(HoldCuts {
            region: CutRegion::Memory(region.clone()),
            boot: state::tests::BOOT,
            bound: Some(TEST_BOUND),
            intent_region: Some(TEST_INTENT_REGION),
            intent_header_sync: false,
        }),
        ..OpenOptions::default()
    };
    let mut opened = Opened::open(disk.clone(), lock(disk).expect("the lock"), options)
        .map_err(|(e, _)| e)
        .expect("opens");
    if taken_over {
        opened.device_taken_over();
    }
    opened.plant_more(more);
    let mut store = opened
        .start_with(None, Mutants(0))
        .expect("the in-place store");
    // Imported, and seen to go on (`tests/imports.rs`).
    store.as_if_imported();
    store
}

/// How a store started after a death in a rewind's step comes up, where
/// the daemon lost stored nothing at the rewind's first uberblock (one from
/// before it did, which leaves the start's check of the rings alone):
/// `before` writes groups to the store, `kill` arms the kill point where
/// the rewind's trigger fires, before its whole mark and its cut's
/// freeze; then the store is lost, and the next one is started on the
/// device it took over, with `more` planted for its start. What the
/// start did (`start_whole`), the cuts it holds, and whether the next
/// cut, group `next`'s, is whole.
fn start_after(
    before: &dyn Fn(&mut InPlace<SimDisk>),
    kill: bool,
    more: u32,
    next: u64,
) -> (u64, Vec<u64>, bool) {
    start_after_on(before, kill, more, true, next)
}

/// [`start_after`], the next start on the device taken over where
/// `taken_over`, else on a device created anew (a re-import after a
/// reboot).
fn start_after_on(
    before: &dyn Fn(&mut InPlace<SimDisk>),
    kill: bool,
    more: u32,
    taken_over: bool,
    next: u64,
) -> (u64, Vec<u64>, bool) {
    state::tests::quiet_deaths();
    let disk = created(64, 0);
    let region = region();
    let mut store = start_on(&disk, 0, &region, ON_CALLER);
    store.plant_more(MoreMutants::REWIND_NOT_NAMED);
    if kill {
        store.kill_at_freeze_mark(Box::new(|_| std::panic::panic_any(state::Lost)));
    }
    let lived = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| before(&mut store)));
    match lived {
        Ok(()) => assert!(!kill || !store.kill_at_freeze_armed(), "no rewind fired"),
        Err(payload) if payload.downcast_ref::<state::Lost>().is_some() => assert!(kill),
        Err(payload) => std::panic::resume_unwind(payload),
    }
    drop(store);
    disk.kill();
    let mut store = start_planted(&disk, &region, more, taken_over);
    let start_whole = store.discard_figures().start_whole;
    let held: Vec<u64> = store.held_cuts().iter().map(|c| c.number).collect();
    group(&mut store, 9000, next, next * 10);
    let newest = store.held_cuts().last().map_or(0, |c| c.number);
    (start_whole, held, store.cut_is_whole(newest))
}

/// Groups 10 to 12, then an import by `-T` back to 10 and its flush,
/// which counts cut 4 and fires the trigger.
fn rewind_by_t(store: &mut InPlace<SimDisk>) {
    for (step, (txg, root)) in [(10, 1), (11, 2), (12, 3), (10, 4)].into_iter().enumerate() {
        group(store, 100 * (step as u64 + 1), txg, root);
    }
}

/// Group 12 again in another state, with a later time, as the first
/// group of an import by `-F` writes it: to its slot in every label, as
/// ZFS writes each uberblock, so the rings no longer hold the state
/// before it and rule (R)'s top is the new state.
fn group_12_anew(store: &mut InPlace<SimDisk>) {
    for label in 0..skyzfs_uberblock::LABELS {
        let write = slot_write(
            ring(label) + 12 * super::cuts::SLOT,
            stamped(12, 9, 9_999_999),
        );
        assert!(run(store, 300 + label as u64, write).result.is_ok());
    }
}

/// Groups 11 and 12, then an import by `-F`: group 12 anew
/// ([`group_12_anew`]) and the flush after it.
fn rewind_by_f(store: &mut InPlace<SimDisk>) {
    group(store, 100, 11, 1);
    group(store, 200, 12, 2);
    group_12_anew(store);
    assert!(run(store, 310, Op::Flush).result.is_ok());
}

/// Groups 11 and 12, then an import by `-F` whose group 12 anew is
/// applied to every label, and the daemon lost before its flush: the
/// mark held is the new state, and so is the rings' top.
fn rewind_by_f_not_cut(store: &mut InPlace<SimDisk>) {
    group(store, 100, 11, 1);
    group(store, 200, 12, 2);
    group_12_anew(store);
}

/// Groups 10 and 11 cut, then group 12's uberblock written to every
/// label and applied, and its flush never received: the daemon is lost
/// with the mark recorded and no cut of it.
fn mark_not_cut(store: &mut InPlace<SimDisk>) {
    group(store, 100, 10, 1);
    group(store, 200, 11, 2);
    for label in 0..skyzfs_uberblock::LABELS {
        let id = 300 + label as u64;
        assert!(run(store, id, uberblock_write(label, 12, 3)).result.is_ok());
    }
}

/// A death where a rewind's trigger fires, before its whole mark and
/// its cut's freeze, leaves the newest cut held from before the rewind
/// and nothing stored that says a rewind was seen. After `-F` that cut
/// is group 12 in the state before it, under a top of group 12 in the
/// new state: the start acts as the trigger would, every held cut goes,
/// and the next cut, group 13's, is whole; no such check at a start
/// (`NO_REWIND_START_CHECK`) is noticed. After `-T` back to 10 the
/// newest cut is group 12, the top: the rings say nothing, and the
/// pool's next group, 11, is below that cut and fires the trigger
/// itself; the mark held, group 10's, says that a rewind began, and the
/// start goes on with it. A daemon lost between an applied uberblock and its flush,
/// the pool going on, leaves the newest cut below the rings' top too:
/// the start cannot tell it from the first group of an import by `-F`
/// applied and not cut, and fires.
#[test]
fn a_start_after_a_death_in_a_rewind_makes_the_next_cut_whole() {
    let (start_whole, held, whole) = start_after(&rewind_by_f, true, 0, 13);
    assert_eq!(start_whole, 1, "-F");
    assert!(held.is_empty(), "-F: {held:?}");
    assert!(whole, "-F: the next cut is whole");
    let (start_whole, held, whole) =
        start_after(&rewind_by_f, true, MoreMutants::NO_REWIND_START_CHECK, 13);
    assert!(
        start_whole == 0 && !held.is_empty() && !whole,
        "-F: no rewind check at a start: not noticed"
    );
    let forgotten = MoreMutants::REWIND_FORGOTTEN_AT_START;
    let (start_whole, held, whole) = start_after(&rewind_by_t, true, forgotten, 11);
    assert_eq!(
        (start_whole, held.last()),
        (0, Some(&3)),
        "-T: group 12's cut is the newest held"
    );
    assert!(whole, "-T: the cut of group 11 fires and is whole");
    let (start_whole, held, whole) = start_after(&rewind_by_t, true, 0, 11);
    assert_eq!(
        (start_whole, held, whole),
        (0, vec![], true),
        "-T: the mark held says a rewind began"
    );
    let (start_whole, held, whole) = start_after(&mark_not_cut, false, 0, 13);
    assert_eq!(
        (start_whole, held, whole),
        (1, vec![], true),
        "an uberblock applied and not cut"
    );
}

/// A daemon lost after the first group of an import by `-F` was applied
/// to every label and before its flush, then started on a device made
/// anew (a re-import): the mark held is that group's new state, and so
/// is the rings' top, but the newest cut held is the same group in the
/// state before the rewind. The start acts as the trigger would: every
/// held cut goes and the next cut is whole.
#[test]
fn a_start_after_a_death_before_the_first_flush_of_an_import_by_f_fires() {
    for taken_over in [false, true] {
        let (start_whole, held, whole) =
            start_after_on(&rewind_by_f_not_cut, false, 0, taken_over, 13);
        assert_eq!(start_whole, 1, "taken over: {taken_over}");
        assert!(held.is_empty(), "taken over: {taken_over}: {held:?}");
        assert!(whole, "taken over: {taken_over}: the next cut is whole");
        let (start_whole, _, whole) = start_after_on(
            &rewind_by_f_not_cut,
            false,
            MoreMutants::NO_REWIND_START_CHECK,
            taken_over,
            13,
        );
        assert!(
            start_whole == 0 && !whole,
            "taken over: {taken_over}: no rewind check at a start: not noticed"
        );
    }
}

/// The regions the intent map names now.
fn named(store: &InPlace<SimDisk>) -> u64 {
    store.intent_figures().expect("an intent map").named
}

/// Groups 11 and 12 cut and committed, so that the map names no region
/// (the volume has four, each with a label's ring).
fn committed_two(disk: &SimDisk, region: &state::MemRegion, more: u32) -> InPlace<SimDisk> {
    let mut store = start_on(disk, 0, region, ON_CALLER);
    store.plant_more(more);
    for (cut, txg) in [(1, 11), (2, 12)] {
        group(&mut store, 100 * cut, txg, cut);
        assert!(store.release_cut(cut));
    }
    assert_eq!(named(&store), 0, "nothing changed after cut 2");
    store
}

/// The write of block `block` full of `byte`.
fn write_of(block: u64, byte: u8) -> Op {
    Op::Write {
        offset: block * BLOCK,
        data: Buf::filled(1, byte),
    }
}

/// Request `id`, taken by the store and not waited for.
fn submit(store: &mut InPlace<SimDisk>, id: u64, op: Op) {
    let id = RequestId(id);
    store.submit(Request { id, op }).expect("submitted");
}

/// Label 0's uberblock of group `txg` with `root`, at a later time.
fn label_0_anew(txg: u64, root: u64) -> Op {
    slot_write(
        ring(0) + txg * super::cuts::SLOT,
        stamped(txg, root, 9_999_999),
    )
}

/// The uberblock that begins a rewind is written only once the intent
/// map names every region durably: a state begun after it, in another
/// boot or for any other reason, then counts every block. While the disk
/// holds the map's sync, the uberblock is not on the image, though its
/// own region is named durably already; a write elsewhere in that region
/// goes on. The defects that name no more than the write's region, or do
/// not wait, are noticed. The uberblock of a group above the top, and a
/// repeat of the newest cut's behind it, as a multihost write brings one
/// late, name their own region alone.
#[test]
fn a_rewinds_first_uberblock_waits_until_every_region_is_named_durably() {
    let seen = |more: u32, writes: &[(u64, u64)]| {
        let disk = created(70, 0);
        let mut store = committed_two(&disk, &region(), more);
        assert!(run(&mut store, 300, write_of(5, 0x55)).result.is_ok());
        assert_eq!(named(&store), 1, "label 0's region, durably");
        disk.hold_syncs_of(intent::INTENT_NAME);
        let mut done = Vec::new();
        for (id, &(txg, root)) in (301..).zip(writes) {
            submit(&mut store, id, label_0_anew(txg, root));
        }
        submit(&mut store, 400, write_of(6, 0x66));
        store.poll(&mut done);
        let early: Vec<u64> = done.iter().map(|c| c.id.0).collect();
        let names = named(&store);
        disk.release_syncs();
        while done.len() < writes.len() + 1 {
            store.wait(&mut done, Duration::from_secs(60));
        }
        assert!(done.iter().all(|c| c.result.is_ok()));
        (early, names)
    };
    // `-F` (group 12 in another state) and `-T` (below the top).
    for rewind in [(12, 9), (11, 9)] {
        assert_eq!(seen(0, &[rewind]), (vec![400], 4), "{rewind:?}");
        assert_eq!(
            seen(MoreMutants::REWIND_NOT_NAMED, &[rewind]),
            (vec![301, 400], 1),
            "{rewind:?}: not named: not noticed"
        );
        assert_eq!(
            seen(MoreMutants::REWIND_NAMED_UNSYNCED, &[rewind]),
            (vec![301, 400], 4),
            "{rewind:?}: not waited for: not noticed"
        );
    }
    assert_eq!(seen(0, &[(13, 3), (12, 2)]), (vec![301, 302, 400], 1));
}

/// The first uberblock of a rewind, before it is written, has every cut
/// held from before it abandoned and the next cut whole. So no release
/// comes between that uberblock and the rewind's first cut to clear a
/// region; the release of that cut clears them. Where the cut state is
/// told nothing, the cut before is let go and clears regions: noticed.
#[test]
fn a_rewinds_first_uberblock_abandons_the_cuts_from_before_it() {
    let names = |more: u32| {
        let disk = created(71, 0);
        let mut store = committed_two(&disk, &region(), more);
        group(&mut store, 300, 13, 3);
        assert!(run(&mut store, 310, label_0_anew(13, 9)).result.is_ok());
        let begun = (named(&store), store.held_cuts().len());
        let released = (store.release_cut(3), named(&store));
        assert!(run(&mut store, 311, Op::Flush).result.is_ok());
        assert!(store.cut_is_whole(4));
        assert!(store.release_cut(4));
        (begun, released, named(&store))
    };
    assert_eq!(names(0), ((4, 0), (false, 4), 0));
    assert_eq!(
        names(MoreMutants::REWIND_NOT_STORED),
        ((4, 1), (true, 1), 0)
    );
}

/// While the newest cut is in a fall no release clears a region: a
/// state begun anew there, as after a reboot, is told by the map alone
/// that a cut of it must hold every block, since the pool's next group
/// may be the abandoned history's, above every group before it. After a
/// `-T` from group 12 the cuts of groups 8 to 11 are released, and
/// every region stays named, also where a reboot or a power cut that
/// loses what no sync covered comes then.
/// The release of group 12's, where the new history has written over the
/// abandoned top, clears them. The defect that clears them in the fall is
/// noticed; with it a return's first uberblock names every region again
/// before it is on the disk, and lets the cut held go, as any rewind's
/// does; the next cut is whole after three starts in between. One that
/// sees no return does neither.
#[test]
fn a_release_in_a_fall_clears_no_region() {
    let names = |more: u32| {
        let disk = created(76, 0);
        let mut store = committed_two(&disk, &region(), more);
        let mut seen = Vec::new();
        for (cut, txg) in [(3, 8), (4, 9), (5, 10), (6, 11), (7, 12)] {
            group(&mut store, 100 * cut, txg, 100 + cut);
            assert!(store.release_cut(cut));
            seen.push(named(&store));
        }
        seen
    };
    assert_eq!(names(0), [4, 4, 4, 4, 0]);
    assert_eq!(
        names(MoreMutants::FALL_NAMES_CLEARED),
        [0, 0, 0, 0, 0],
        "cleared in the fall: not noticed"
    );

    let lost = |more: u32, power_cut: bool| {
        let disk = created(77, 0);
        let mut store = committed_two(&disk, &region(), more);
        group(&mut store, 300, 8, 9);
        assert!(store.release_cut(3));
        drop(store);
        if power_cut {
            disk.power_cut(crate::sim::LoseAll);
        } else {
            disk.kill();
        }
        named(&start_on(&disk, 0, &super::cuts::region(), ON_CALLER))
    };
    assert_eq!((lost(0, false), lost(0, true)), (4, 4));
    assert!(
        lost(MoreMutants::FALL_NAMES_CLEARED, false) < 4,
        "not noticed"
    );

    let named_again = |mutants: u128, hold: bool| {
        let disk = created(78, 0);
        let cuts = region();
        let mut store = start_on(&disk, mutants, &cuts, ON_CALLER);
        store.plant_more(MoreMutants::FALL_NAMES_CLEARED);
        for (cut, txg) in [(1, 11), (2, 12), (3, 8)] {
            group(&mut store, 100 * cut, txg, cut);
            assert!(store.release_cut(cut));
        }
        assert_eq!(named(&store), 0);
        // The next cut held, or not: its labels name every region.
        if hold {
            group(&mut store, 400, 9, 4);
        }
        assert!(run(&mut store, 500, label_0_anew(13, 9)).result.is_ok());
        let regions = named(&store);
        let held = store.held_cuts().len();
        drop(store);
        disk.kill();
        // Killed before a mark says so: the next start is told by the cut
        // state, on a created device too.
        for _ in 0..2 {
            let store = start_planted(&disk, &cuts, 0, false);
            drop(store);
            disk.kill();
        }
        let mut store = start_planted(&disk, &cuts, 0, false);
        group(&mut store, 600, 14, 9);
        (regions, held, store.cut_is_whole(store.cuts().count))
    };
    assert_eq!(named_again(0, false), (4, 0, true));
    assert_eq!(named_again(0, true), (4, 0, true));
    let unseen = Mutants::RETURN_UNSEEN;
    assert_eq!(named_again(unseen, false).0, 1, "not named: not noticed");
    assert_eq!(named_again(unseen, true).1, 1, "a cut held: not noticed");
}

/// A return's whole cut mends what the rewind's own left out, so a test
/// of the latter passes over no abandoned group: the defect that keeps
/// the discard bits at a rewind leaves block 20 a hole in the first cut
/// after `-T`, committed, and no cut after it carries the block while the
/// groups follow each other; one that passes over the abandoned 12 is
/// whole again and carries it (the publish rig's control `ptrimkd`, run
/// 51878011270). On the store as built the first whole cut carries it.
#[test]
fn a_whole_cut_at_a_group_passed_over_mends_the_one_before() {
    // Each cut after the rewind: whether whole, and with block 20 a hole.
    let cuts = |more: u32, groups: &[u64]| {
        let disk = created(81, 0);
        let mut store = committed_two(&disk, &region(), more);
        assert!(run(&mut store, 300, write_of(20, 7)).result.is_ok());
        assert!(run(&mut store, 301, discard(20, 1)).result.is_ok());
        let mut seen = Vec::new();
        for (&txg, cut) in groups.iter().zip(3..) {
            group(&mut store, 200 * cut, txg, 100 + cut);
            seen.push((store.cut_is_whole(cut), store.cut_discarded(cut) == [20]));
            assert!(store.release_cut(cut));
        }
        seen
    };
    let (delta, mends) = ((false, false), (true, false));
    let keeps = MoreMutants::REWIND_KEEPS_D;
    let in_turn = [9, 10, 11, 12, 13];
    let over_12 = [9, 10, 11, 13, 14];
    assert_eq!(cuts(0, &in_turn), [mends, delta, delta, delta, delta]);
    assert_eq!(cuts(0, &over_12), [mends, delta, delta, mends, delta]);
    let hole = (true, true);
    assert_eq!(cuts(keeps, &in_turn), [hole, delta, delta, delta, delta]);
    assert_eq!(cuts(keeps, &over_12), [hole, delta, delta, mends, delta]);
}

/// The fall ends at the release of a cut out of it, whose flush has
/// ended, and not when such a cut is counted. After a `-T` from group 12
/// the cut of group 11 is let go while the flush of group 12 anew is at
/// its sync: every region stays named, and a power cut that loses what no
/// sync covered leaves the abandoned group 12 the highest. The defect
/// that asks the newest cut clears them. A cut of group 12 counted while
/// only one label had it, with a time no later than the abandoned one's,
/// is no way out either: an import may take the one still in the other
/// labels.
#[test]
fn a_fall_ends_with_a_cut_whose_flush_has_ended() {
    let held = |more: u32| {
        let disk = created(79, 0);
        let mut store = committed_two(&disk, &region(), more);
        group(&mut store, 300, 11, 9);
        disk.hold_syncs_of("home.img");
        assert!(run(&mut store, 400, label_0_anew(12, 9)).result.is_ok());
        submit(&mut store, 401, Op::Flush);
        let mut done = Vec::new();
        store.poll(&mut done);
        assert_eq!((done.len(), store.cuts().count), (0, 4), "not ended");
        assert!(store.release_cut(3));
        let names = named(&store);
        disk.release_syncs();
        names
    };
    assert_eq!(held(0), 4);
    assert!(
        held(MoreMutants::FALL_ENDS_AT_THE_COUNT) < 4,
        "ended at the count: not noticed"
    );

    let disk = created(80, 0);
    let mut store = committed_two(&disk, &region(), 0);
    group(&mut store, 300, 11, 9);
    let no_later = super::cuts::uberblock_write(1, 12, 9);
    assert!(run(&mut store, 400, no_later).result.is_ok());
    assert!(run(&mut store, 401, Op::Flush).result.is_ok());
    assert!(store.release_cut(3));
    assert!(store.release_cut(4));
    assert_eq!(
        named(&store),
        4,
        "the abandoned group 12 is in the other labels"
    );
    group(&mut store, 500, 13, 9);
    assert!(store.release_cut(5));
    assert_eq!(named(&store), 0);
}

/// A rewind by `-T` whose groups pass the abandoned top before a flush
/// is received: the first cut after it is whole all the same, though its
/// group is above every group seen. Before the fix its mark hid the
/// rewind.
#[test]
fn a_rewind_that_passes_the_top_with_no_flush_makes_the_next_cut_whole() {
    let whole = |more: u32| {
        let disk = created(72, 0);
        let mut store = committed_two(&disk, &region(), more);
        for (id, txg) in [(300, 11), (301, 12), (302, 13)] {
            assert!(run(&mut store, id, label_0_anew(txg, 9)).result.is_ok());
        }
        assert!(run(&mut store, 303, Op::Flush).result.is_ok());
        assert_eq!(store.cuts().newest.map(|cut| cut.group), Some(13));
        (store.cut_is_whole(3), store.discard_figures().rewinds)
    };
    assert_eq!(whole(0), (true, 1));
    assert_eq!(whole(MoreMutants::REWIND_NOT_NAMED), (false, 0));
}

/// A start that takes up a state with a whole cut held, whose intent map
/// names less, names every region, durably: a daemon from before the fix
/// leaves that at a rewind. A mismatch stands in for the rewind here,
/// since it makes the next cut whole and names nothing on a `complete`
/// volume. Where the cut held is a delta the map stays as it is.
#[test]
fn a_start_that_takes_up_a_whole_cut_names_every_region() {
    let names = |whole: bool| {
        let disk = created(73, 0);
        let region = region();
        let mut store = committed_two(&disk, &region, 0);
        if whole {
            store.abandon_all_cuts();
        }
        assert!(run(&mut store, 300, label_0_anew(13, 9)).result.is_ok());
        assert!(run(&mut store, 301, Op::Flush).result.is_ok());
        assert_eq!((named(&store), store.cut_is_whole(3)), (1, whole));
        drop(store);
        disk.kill();
        let store = start_on(&disk, 0, &region, ON_CALLER);
        assert_eq!(store.cuts_at_start(), Some(&CutsTakenUp::TakenUp));
        assert_eq!(store.cut_is_whole(3), whole);
        assert_eq!(store.discard_figures().start_whole, 0);
        // Durably: a power cut that loses what no sync covered.
        drop(store);
        disk.power_cut(crate::sim::LoseAll);
        named(&start_on(&disk, 0, &super::cuts::region(), ON_CALLER))
    };
    assert_eq!(names(true), 4);
    assert_eq!(names(false), 1);
}

/// A daemon lost between a `-T`'s first uberblock and its flush: the next
/// goes on with the rewind, on the device taken over or on one created
/// anew. Before it serves, every region is named, durably, and the cut
/// held from before the rewind is gone; the next cut is whole, and is
/// marked for the publishes, though the pool has passed the abandoned
/// top. The same after a daemon from before the fix, which named label
/// 0's region alone: the mark it held says so, and a start that does not
/// look is noticed.
#[test]
fn a_start_goes_on_with_a_rewind_that_has_no_cut_yet() {
    let names = |first: u32, more: u32, taken_over: bool| {
        let disk = created(74, 0);
        let region = region();
        let mut store = committed_two(&disk, &region, first);
        assert!(run(&mut store, 300, label_0_anew(13, 3)).result.is_ok());
        assert!(run(&mut store, 301, Op::Flush).result.is_ok());
        assert!(run(&mut store, 302, label_0_anew(11, 9)).result.is_ok());
        drop(store);
        disk.kill();
        let mut store = start_planted(&disk, &region, more, taken_over);
        assert_eq!(store.cuts_at_start(), Some(&CutsTakenUp::TakenUp));
        assert_eq!(store.discard_figures().start_whole, 0);
        let released = store.release_cut(3);
        let named = named(&store);
        // The pool goes on past the abandoned top before its next flush.
        assert!(run(&mut store, 400, label_0_anew(14, 9)).result.is_ok());
        assert!(run(&mut store, 401, Op::Flush).result.is_ok());
        let marked = store.cuts().rewound == 4;
        (released, named, store.cut_is_whole(4), marked)
    };
    let old = MoreMutants::REWIND_NOT_NAMED;
    let forgotten = MoreMutants::REWIND_FORGOTTEN_AT_START;
    for taken_over in [true, false] {
        for first in [0, old] {
            assert_eq!(
                names(first, 0, taken_over),
                (false, 4, true, true),
                "first {first:#x}, taken over {taken_over}"
            );
        }
        assert_eq!(
            names(old, forgotten, taken_over),
            (true, 1, false, false),
            "taken over {taken_over}: forgotten at the start: not noticed"
        );
        // What the daemon that saw the rewind begin stored is enough for
        // the content, not for the publishes.
        assert_eq!(names(0, forgotten, taken_over), (false, 4, true, false));
    }
}

/// A daemon killed when the uberblocks of a `-F`'s first group are on the
/// disk and before it took their results, so that it recorded no mark, in
/// a cut state with no cut yet and a change in every region (the review
/// of #407): the rings hold the new state alone, the kernel hands the
/// writes to the next daemon again, and the pool goes on. The next cut is
/// whole, by what was stored before the first of them was written; where
/// nothing was, it is not: noticed.
#[test]
fn a_death_before_a_rewinds_uberblock_is_taken_does_not_forget_it() {
    let whole = |more: u32| {
        let disk = created(75, 0);
        drop(committed_two(&disk, &region(), 0));
        disk.kill();
        // Another cut state, begun from an intent map that names nothing.
        let region = region();
        let mut store = start_on(&disk, 0, &region, IoMode::default());
        store.plant_more(more);
        for of in 0..4 {
            assert!(run(&mut store, 300 + of, write_of(64 * of + 1, 1))
                .result
                .is_ok());
        }
        assert_eq!(named(&store), 4);
        let anew = |label: usize| {
            let at = ring(label) + 12 * super::cuts::SLOT;
            slot_write(at, stamped(12, 9, 9_999_999))
        };
        let before = disk.writes_of(crate::store::HOME_NAME);
        for label in 0..skyzfs_uberblock::LABELS {
            submit(&mut store, 310 + label as u64, anew(label));
        }
        let all = before + skyzfs_uberblock::LABELS as u64;
        let limit = std::time::Instant::now() + Duration::from_secs(60);
        while disk.writes_of(crate::store::HOME_NAME) < all {
            assert!(std::time::Instant::now() < limit, "the uberblocks' writes");
            std::thread::sleep(Duration::from_millis(1));
        }
        store.abandon();
        disk.kill();

        let mut store = start_on(&disk, 0, &region, ON_CALLER);
        assert_eq!(store.cuts_at_start(), Some(&CutsTakenUp::TakenUp));
        for label in 0..skyzfs_uberblock::LABELS {
            assert!(run(&mut store, 400 + label as u64, anew(label))
                .result
                .is_ok());
        }
        assert!(run(&mut store, 410, Op::Flush).result.is_ok());
        store.cut_is_whole(1)
    };
    assert!(whole(0));
    assert!(!whole(MoreMutants::REWIND_NOT_STORED), "not noticed");
}

/// A discard across a word of the map (blocks 60 to 67, around 64) and
/// one of the volume's last block: every block of each goes into the
/// next cut as a discard, none beside them, and the slices' runs name
/// each once. The volume is 1 MiB, 256 blocks; neither range holds the ring
/// slot of group 8.
#[test]
fn a_discard_across_a_word_and_of_the_last_block_is_noted_whole() {
    let disk = created(64, 0);
    let region = region();
    let mut store = start_on(&disk, 0, &region, ON_CALLER);
    group(&mut store, 100, 7, 70);
    assert!(run(&mut store, 200, discard(60, 8)).result.is_ok());
    assert!(run(&mut store, 201, discard(255, 1)).result.is_ok());
    group(&mut store, 300, 8, 80);
    let held: Vec<u64> = store.held_cuts().iter().map(|c| c.number).collect();
    assert_eq!(held, [1, 2]);
    let want: Vec<u64> = (60..68).chain([255]).collect();
    assert_eq!(store.cut_discarded(2), want);
    let (runs, saved, read) = sliced_discards(&mut store, 2);
    // A slice reads four blocks: its runs end at its edges.
    let ran: Vec<u64> = runs.iter().flat_map(|&(f, n)| f..f + n).collect();
    assert_eq!(ran, want);
    assert_eq!(saved, 0, "nothing was written in the epoch");
    assert!(read.iter().all(|b| !want.contains(b)), "{read:?}");
    for block in want {
        assert_eq!(byte_of(&mut store, 2, block), 0, "block {block}");
    }
    let figures = store.discard_figures();
    assert_eq!((figures.ops, figures.blocks), (2, 9));
}
