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
/// of the fall and fires the rewind (every held cut abandoned, cut 4
/// with them, the open epoch whole, every discard bit gone, block 20's
/// included), so cut 5 is whole; the cuts after it, still marked by rule
/// (R) until the pool passes group 12, do not fire again. A second `-T`
/// inside that marked run (back to 10 after 11) fires again though its
/// cut is not the first of a fall: its group is not above the cut before
/// it. A trigger by the top alone (`REWIND_BY_TOP_ONLY`) misses it; a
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
    assert!(seen[3].1.is_empty(), "every cut abandoned: {:?}", seen[3]);
    assert_eq!(seen[4].1, [5]);
    assert!(seen[4].2, "the cut after the rewind is whole");
    assert!(seen[4].3.is_empty(), "with no discard: {:?}", seen[4]);
    assert!(seen[5].1.is_empty() && seen[6].1 == [7] && seen[6].2);

    let top_only = rewinds_over(&groups, MoreMutants::REWIND_BY_TOP_ONLY);
    assert_eq!(
        top_only.iter().map(|s| s.0).collect::<Vec<_>>(),
        [0, 0, 0, 1, 1, 1, 1],
        "a second rewind inside a marked run missed: not noticed"
    );
    let kept = rewinds_over(&groups, MoreMutants::REWIND_KEEPS_D);
    assert_eq!(
        kept[4].3,
        [20],
        "a rewind that keeps the discards: not noticed"
    );
    let not_whole = rewinds_over(&groups, MoreMutants::REWIND_NOT_WHOLE);
    assert!(
        !not_whole[4].2,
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

/// How a store started after a death in a rewind's step comes up:
/// `before` writes groups to the store, `kill` arms the kill point
/// between the rewind's freeze and its whole mark; then the store is
/// lost, and the next one is started with `more` planted for its start.
/// What the start did (`start_whole`), the cuts it holds, and whether
/// the next cut, group 13's, is whole.
fn start_after(
    before: &dyn Fn(&mut InPlace<SimDisk>),
    kill: bool,
    more: u32,
) -> (u64, Vec<u64>, bool) {
    state::tests::quiet_deaths();
    let disk = created(64, 0);
    let region = region();
    let mut store = start_on(&disk, 0, &region, ON_CALLER);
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
    let mut opened = Opened::open(disk.clone(), lock(&disk).expect("the lock"), options)
        .map_err(|(e, _)| e)
        .expect("opens");
    opened.device_taken_over();
    opened.plant_more(more);
    let mut store = opened
        .start_with(None, Mutants(0))
        .expect("the in-place store");
    let start_whole = store.discard_figures().start_whole;
    let held: Vec<u64> = store.held_cuts().iter().map(|c| c.number).collect();
    group(&mut store, 9000, 13, 130);
    let newest = store.held_cuts().last().map_or(0, |c| c.number);
    (start_whole, held, store.cut_is_whole(newest))
}

/// Groups 10 to 12, then an import by `-T` back to 10: the daemon is
/// lost between cut 4's freeze and the whole mark its rewind stores.
fn rewind_by_t(store: &mut InPlace<SimDisk>) {
    for (step, (txg, root)) in [(10, 1), (11, 2), (12, 3), (10, 4)].into_iter().enumerate() {
        group(store, 100 * (step as u64 + 1), txg, root);
    }
}

/// Group 12, then an import by `-F`: group 12 again in another state,
/// with a later time, to labels 0 and 1 and the flush after them. The
/// rings hold both states of group 12, so rule (R)'s top names none.
fn rewind_by_f(store: &mut InPlace<SimDisk>) {
    group(store, 100, 11, 1);
    group(store, 200, 12, 2);
    for label in 0..2 {
        let write = slot_write(
            ring(label) + 12 * super::cuts::SLOT,
            stamped(12, 9, 9_999_999),
        );
        assert!(run(store, 300 + label as u64, write).result.is_ok());
    }
    assert!(run(store, 310, Op::Flush).result.is_ok());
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

/// A death between a rewind's freeze and its whole mark leaves the first
/// cut after the rewind as the newest cut held, with nothing stored that
/// says a rewind was seen: the next start finds that cut below the
/// rings' top (`-T`), or under a top seen in two states (`-F`), and acts
/// as the trigger would. Every held cut goes, and the next cut is
/// whole. No such check at a start (`NO_REWIND_START_CHECK`) is noticed.
/// A daemon lost between an applied uberblock and its flush, the pool
/// going on, leaves the newest cut below the rings' top too, but the top
/// is the state of the mark held: no fire.
#[test]
fn a_start_after_a_death_in_a_rewind_makes_the_next_cut_whole() {
    for (name, before) in [
        ("-T", &rewind_by_t as &dyn Fn(&mut InPlace<SimDisk>)),
        ("-F", &rewind_by_f),
    ] {
        let (start_whole, held, whole) = start_after(before, true, 0);
        assert_eq!(start_whole, 1, "{name}");
        assert!(held.is_empty(), "{name}: {held:?}");
        assert!(whole, "{name}: the next cut is whole");
        let (start_whole, held, whole) =
            start_after(before, true, MoreMutants::NO_REWIND_START_CHECK);
        assert!(
            start_whole == 0 && !held.is_empty() && !whole,
            "{name}: no rewind check at a start: not noticed"
        );
    }
    let (start_whole, held, _) = start_after(&mark_not_cut, false, 0);
    assert_eq!(start_whole, 0, "an uberblock applied and not cut fired");
    assert_eq!(held, [1, 2]);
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
