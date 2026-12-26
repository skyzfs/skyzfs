//! A rewind of the pool whose cut state is lost before its whole cut is
//! committed: what object storage holds after the next cut.
//!
//! The case. A block is committed with content, then discarded, and the
//! discard is committed: object storage holds a hole there, and the
//! image keeps the bytes (rule R6). The pool is rewound to a group that
//! reaches the block. The cut after a rewind is whole, which puts the
//! bytes back; the word that it is whole is in the cut state, which a
//! reboot empties. A state begun anew counts the regions that the intent
//! map names and no others as changed, so the map has to name every
//! region from before the rewind's first uberblock is applied until that
//! whole cut is committed, and durably.

mod common;

use common::*;
use skynbd_store::{FaultOp, FaultWhen};
use skyzfs_local::inplace::{CutsTakenUp, InPlace, Plant};
use skyzfs_local::sim::SimDisk;
use skyzfs_upload::Step;

/// The volume: 2048 blocks, 32 regions of the intent map. The labels are in
/// the first two and the last two, and the pool's root blocks in the
/// seventeenth and after.
const MIB: u64 = 8;
/// A block in a region with no part of a label, and its byte.
const DATA: u64 = 300;
const BYTE: u8 = 0xD1;
/// A block of label 0's configuration.
const LABEL: u64 = 5;

/// How the pool is rewound, and what it wrote after.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rewind {
    /// `-T` back to group 7: group 8 anew, cut, and no more. The
    /// abandoned top, group 9, is still in the rings.
    TCut,
    /// The same, and the pool goes on to group 10, past the abandoned
    /// top, with nothing committed.
    TPastTheTop,
    /// `-F`: group 9 anew, in every label, and its flush.
    FCut,
    /// The same, and no flush.
    FNotCut,
}

/// How the cut state is lost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Loss {
    /// A reboot with nothing in flight.
    Reboot,
    /// A power cut that keeps every write but the intent map's that no
    /// sync covered.
    PowerCut,
    /// The volume failed, and the start acknowledges it.
    Failure,
}

/// The volume with block [`DATA`] committed by group 7's cut, and a hole
/// in group 9's, the newest committed.
async fn trimmed(case: &str) -> (Fixture, Up) {
    let mut fx = Fixture::sized(90, MIB).await;
    let store = fx.start();
    let mut up = fx.driver(store, 16);
    fx.write(up.local(), DATA, BYTE);
    for txg in 7..10 {
        if txg == 9 {
            fx.discard(up.local(), DATA, 1);
        }
        fx.group(up.local(), txg);
        up.run().await.expect("an upload before the rewind");
        fx.assert_uploaded(txg, case).await;
    }
    (fx, up)
}

/// A driver of the store started after a loss of the cut state
/// ([`Fixture::start_imported`]).
fn imported(fx: &mut Fixture) -> Up {
    let store = fx.start_imported(false);
    fx.driver(store, 16)
}

/// The first byte of block [`DATA`] in object storage.
async fn data_uploaded(fx: &Fixture) -> u8 {
    fx.uploaded().await.content[(DATA * BLOCK) as usize]
}

/// The volume with block [`DATA`] committed by group 7's cut and a hole
/// in group 9's, the pool rewound by `rewind`, the state lost by `loss`,
/// and the next group's cut uploaded by the start after: it must hold
/// the volume as it was at its instant, the block's bytes with it. What
/// object storage holds in the block's first byte instead, where not.
async fn rewound_then_lost(rewind: Rewind, loss: Loss) -> Option<u8> {
    let case = format!("{rewind:?}, {loss:?}");
    let (mut fx, mut up) = trimmed(&case).await;

    // The pool is rewound: it reaches the block again, and the image
    // holds its bytes.
    fx.wrote(DATA, BYTE);
    let next = match rewind {
        Rewind::TCut => {
            fx.group_anew(up.local(), 8);
            9
        }
        Rewind::TPastTheTop => {
            for txg in 8..11 {
                fx.group_anew(up.local(), txg);
            }
            11
        }
        Rewind::FCut => {
            fx.group_anew(up.local(), 9);
            10
        }
        Rewind::FNotCut => {
            fx.labels_anew(up.local(), 9);
            10
        }
    };
    let held = fx.read_all(up.local());
    assert!(held == fx.now, "{case}: the image keeps the block");

    let store = match loss {
        Loss::Reboot => {
            fx.state_lost(up);
            fx.start_imported(false)
        }
        Loss::PowerCut => {
            fx.power_cut_of_the_map(up);
            fx.start_imported(false)
        }
        Loss::Failure => {
            fx.fail_at(up.local(), LABEL);
            fx.died(up);
            fx.start_imported(true)
        }
    };
    assert!(
        matches!(store.cuts_at_start(), Some(CutsTakenUp::Begun(_))),
        "{case}: {:?}",
        store.cuts_at_start()
    );
    let mut up = fx.driver(store, 16);
    fx.group_anew(up.local(), next);
    up.run().await.expect("the upload after the loss");
    let block = data_uploaded(&fx).await;
    if block != BYTE {
        return Some(block);
    }
    fx.assert_uploaded(next, &case).await;
    None
}

/// The rewinds after which a state lost by `loss` has object storage
/// hold something else, with what.
async fn wrong(loss: Loss) -> Vec<(Rewind, u8)> {
    let mut wrong = Vec::new();
    for rewind in REWINDS {
        if let Some(byte) = rewound_then_lost(rewind, loss).await {
            wrong.push((rewind, byte));
        }
    }
    wrong
}

const REWINDS: [Rewind; 4] = [
    Rewind::TCut,
    Rewind::TPastTheTop,
    Rewind::FCut,
    Rewind::FNotCut,
];

/// After a reboot, the cut of a state begun anew holds what the rewound
/// pool reaches.
#[tokio::test]
async fn a_reboot_after_a_rewind_uploads_every_block_the_rewound_pool_reaches() {
    assert_eq!(wrong(Loss::Reboot).await, []);
}

/// The same after a power cut that takes what no sync of the intent map
/// covered: the map is durable before the rewind's first uberblock is.
#[tokio::test]
async fn a_power_cut_after_a_rewind_uploads_every_block_the_rewound_pool_reaches() {
    assert_eq!(wrong(Loss::PowerCut).await, []);
}

/// The same where the state is refused for another reason in the same
/// boot: the start acknowledges a failure.
#[tokio::test]
async fn a_failure_after_a_rewind_uploads_every_block_the_rewound_pool_reaches() {
    assert_eq!(wrong(Loss::Failure).await, []);
}

/// A kill between a rewind's first uberblock and its first cut, with a
/// cut from before the rewind held: the daemon that takes over must not
/// clear a region of the map by a release of that cut. The rewind let it
/// go, so nothing is uploaded before the rewind's first cut. The pool goes
/// on past the abandoned top, and a reboot takes the state before the
/// whole cut is committed.
#[tokio::test]
async fn a_kill_before_a_rewinds_first_cut_does_not_forget_the_rewind() {
    let case = "killed, then a release";
    let (mut fx, mut up) = trimmed(case).await;
    fx.group(up.local(), 10);
    fx.wrote(DATA, BYTE);
    fx.labels_anew(up.local(), 8);
    fx.died(up);

    let mut up = fx.driver(fx.start(), 16);
    assert_eq!(
        up.local().cuts_at_start(),
        Some(&CutsTakenUp::TakenUp),
        "{case}"
    );
    up.run().await.expect("nothing to upload");
    assert_eq!(fx.uploaded().await.group, Some(9), "{case}");
    fx.flush(up.local(), 8);
    for txg in 9..12 {
        fx.group_anew(up.local(), txg);
    }
    fx.state_lost(up);

    let mut up = imported(&mut fx);
    fx.group_anew(up.local(), 12);
    up.run().await.expect("the upload after the reboot");
    assert_eq!(data_uploaded(&fx).await, BYTE, "{case}");
    fx.assert_uploaded(12, case).await;
}

/// The same where the cut held from before the rewind is a whole one: it
/// holds the block's trim, and its commit had landed, and it was not let
/// go, when the rewind began. While it was held the state counted the
/// whole volume as changed since the committed cut, which says nothing of
/// the next cut.
#[tokio::test]
async fn a_whole_cut_held_from_before_a_rewind_does_not_hide_it() {
    let case = "a whole cut held";
    let (mut fx, up) = trimmed(case).await;
    // A state with nothing known: its first cut is whole. The pool trims
    // the block again, so that cut holds it as a hole.
    fx.rebooted(up);
    let mut up = imported(&mut fx);
    fx.discard(up.local(), DATA, 1);
    fx.group(up.local(), 10);
    assert!(up.local().cut_is_whole(1), "{case}");
    fx.store
        .arm_when(FaultOp::Put, "refs", 0, FaultWhen::After)
        .await;
    let _ = up.run().await;
    fx.store.disarm().await;
    assert_eq!(fx.uploaded().await.group, Some(10), "{case}: it landed");
    fx.wrote(DATA, BYTE);
    fx.labels_anew(up.local(), 8);
    fx.died(up);

    let mut up = fx.driver(fx.start(), 16);
    up.run().await.expect("nothing to upload");
    assert_eq!(up.local().held_cuts(), [], "{case}");
    fx.flush(up.local(), 8);
    for txg in 9..12 {
        fx.group_anew(up.local(), txg);
    }
    fx.state_lost(up);

    let mut up = imported(&mut fx);
    fx.group_anew(up.local(), 12);
    up.run().await.expect("the upload after the reboot");
    assert_eq!(data_uploaded(&fx).await, BYTE, "{case}");
    fx.assert_uploaded(12, case).await;
}

/// A rewind by `-F` in a cut state that has made no cut yet (the machine
/// was restarted, then the pool imported), and a kill before its first
/// flush: the state has no newest cut to compare the rings with, and
/// counts little as changed. The first cut the next daemon makes must
/// hold every block all the same. Both ways the pool can go on: with the
/// flush, and with the next group, by a device taken over.
#[tokio::test]
async fn a_kill_before_the_first_cut_of_a_state_does_not_forget_the_rewind() {
    for flush in [true, false] {
        let case = format!("no cut yet, the flush {flush}");
        let (mut fx, up) = trimmed(&case).await;
        fx.state_lost(up);
        let mut up = imported(&mut fx);
        fx.wrote(DATA, BYTE);
        fx.labels_anew(up.local(), 9);
        fx.died(up);

        let mut up = fx.driver(fx.start(), 16);
        let next = if flush {
            fx.flush(up.local(), 9);
            9
        } else {
            fx.group_anew(up.local(), 10);
            10
        };
        up.run().await.expect("the upload after the kill");
        assert_eq!(data_uploaded(&fx).await, BYTE, "{case}");
        fx.assert_uploaded(next, &case).await;
    }
}

/// The same after two starts, the first on a device created anew, which
/// drops the mark, where the rewound pool has changed a block in every
/// region: then neither a mark nor the intent map's names tell the second
/// start that a rewind began, the rings hold the new group alone, and the
/// cut state itself must say it (the review of #407).
#[tokio::test]
async fn two_starts_before_the_first_cut_of_a_state_do_not_forget_the_rewind() {
    let case = "two starts, every region changed";
    let (mut fx, up) = trimmed(case).await;
    fx.state_lost(up);
    let mut up = imported(&mut fx);
    fx.wrote(DATA, BYTE);
    for region in 0..MIB * SIZE / BLOCK / 64 {
        fx.write(up.local(), region * 64 + 1, 0x77);
    }
    fx.labels_anew(up.local(), 9);
    fx.died(up);
    let up = fx.driver(fx.start_created(), 16);
    fx.died(up);

    let mut up = fx.driver(fx.start(), 16);
    fx.group_anew(up.local(), 10);
    up.run().await.expect("the upload after the second start");
    assert_eq!(data_uploaded(&fx).await, BYTE, "{case}");
    fx.assert_uploaded(10, case).await;
}

/// What an operator does to have the next cut hold the whole volume, on
/// one whose object storage may be wrong already: stop the daemon, move
/// `intent.map` away, start it. It can do nothing: where the cut held had
/// been committed and not let go when the daemon stopped, the start finds
/// it committed, no mismatch is counted, and the next cut is a delta. The
/// figure that says it worked is `uploaded_whole`; the same steps again,
/// with that cut gone, work.
#[tokio::test]
async fn moving_the_intent_map_away_is_repeated_until_a_whole_cut_is_uploaded() {
    let case = "the operator's steps";
    let (mut fx, mut up) = trimmed(case).await;
    fx.group(up.local(), 10);
    // The commit's swap lands, and its reply is lost with the daemon.
    fx.store
        .arm_when(FaultOp::Put, "refs", 0, FaultWhen::After)
        .await;
    let _ = up.run().await;
    fx.store.disarm().await;
    assert_eq!(fx.uploaded().await.group, Some(10), "{case}: it landed");
    fx.map_moved_away(up);

    let mut up = fx.driver(fx.start(), 16);
    let steps = up.run().await.expect("the first try");
    assert_eq!(steps, [Step::FoundCommitted { number: 4 }], "{case}");
    fx.group(up.local(), 11);
    up.run().await.expect("the next cut");
    let figures = up.figures();
    assert_eq!(
        (
            figures.found_committed,
            figures.mismatches,
            figures.uploaded,
            figures.uploaded_whole
        ),
        (1, 0, 1, 0),
        "{case}: the first try did nothing"
    );
    fx.map_moved_away(up);

    let mut up = fx.driver(fx.start(), 16);
    for txg in 12..14 {
        fx.group(up.local(), txg);
        up.run().await.expect("the second try");
    }
    let figures = up.figures();
    assert_eq!(
        (figures.mismatches, figures.uploaded_whole),
        (1, 1),
        "{case}: the second try"
    );
}

/// How the pool comes back to the history that a rewind abandoned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Return {
    /// A plain import: of the uberblocks in the rings it takes the
    /// highest, the abandoned top, group 12, and writes group 13.
    Plain,
    /// `-T` to a group of the abandoned history below its top, group 10:
    /// group 11 in a third state, still below the top.
    Within,
}

/// What happens to the daemon around the return.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Around {
    /// It serves throughout.
    Served,
    /// Killed before the return, the cut state kept.
    KilledBefore,
    /// A reboot before the return: the cut state is lost.
    RebootBefore,
    /// A power cut before it that keeps nothing of the intent map that no
    /// sync covered.
    PowerCutBefore,
    /// A reboot before it, and a kill before the state begun then has
    /// made a cut.
    RebootAndKillBefore,
    /// A reboot in the new history, which goes on in the state begun then
    /// and trims the block again; then another before the return.
    RebootTwice,
    /// Killed after the return's first uberblock, before its flush.
    KilledUncut,
    /// A reboot there.
    RebootUncut,
    /// A reboot after the return's first cut, not uploaded.
    RebootCut,
}

const AROUND: [Around; 9] = [
    Around::Served,
    Around::KilledBefore,
    Around::RebootBefore,
    Around::PowerCutBefore,
    Around::RebootAndKillBefore,
    Around::RebootTwice,
    Around::KilledUncut,
    Around::RebootUncut,
    Around::RebootCut,
];

/// The volume at group 12, whose pool holds block [`DATA`]; the pool
/// rewound to group 7, its groups 8 and 9 committed, the block trimmed
/// between them, so that object storage holds a hole there; and the pool
/// back at the abandoned history, which reaches the block. What object
/// storage holds in its first byte after the next upload, where that is
/// not the block's.
async fn returned(back: Return, around: Around) -> Option<u8> {
    let case = format!("{back:?}, {around:?}");
    let mut fx = Fixture::sized(91, MIB).await;
    let mut up = fx.driver(fx.start(), 16);
    fx.write(up.local(), DATA, BYTE);
    for txg in 7..13 {
        fx.group(up.local(), txg);
        up.run().await.expect("an upload before the rewind");
    }
    fx.group_anew(up.local(), 8);
    up.run().await.expect("the rewind's whole cut");
    fx.assert_uploaded(8, &case).await;
    fx.discard(up.local(), DATA, 1);
    fx.group_anew(up.local(), 9);
    up.run().await.expect("the trim");
    fx.assert_uploaded(9, &case).await;
    assert_eq!(data_uploaded(&fx).await, 0, "{case}: the hole");

    let mut up = match around {
        Around::KilledBefore => {
            fx.died(up);
            fx.driver(fx.start(), 16)
        }
        Around::RebootBefore => {
            fx.state_lost(up);
            imported(&mut fx)
        }
        Around::PowerCutBefore => {
            fx.power_cut_of_the_map(up);
            imported(&mut fx)
        }
        Around::RebootAndKillBefore => {
            fx.state_lost(up);
            let up = imported(&mut fx);
            fx.died(up);
            fx.driver(fx.start(), 16)
        }
        Around::RebootTwice => {
            fx.state_lost(up);
            let mut up = imported(&mut fx);
            fx.group_anew(up.local(), 10);
            up.run().await.expect("the new history goes on");
            fx.discard(up.local(), DATA, 1);
            fx.group_anew(up.local(), 11);
            up.run().await.expect("the second trim");
            fx.assert_uploaded(11, &case).await;
            fx.state_lost(up);
            imported(&mut fx)
        }
        _ => up,
    };
    fx.wrote(DATA, BYTE);
    let first = match back {
        Return::Plain => 13,
        Return::Within => 11,
    };
    if around == Around::RebootTwice && back == Return::Within {
        // The new history has written group 11 itself.
        return None;
    }
    fx.labels_anew(up.local(), first);
    let mut up = match around {
        Around::KilledUncut => {
            fx.died(up);
            fx.driver(fx.start(), 16)
        }
        Around::RebootUncut => {
            fx.state_lost(up);
            imported(&mut fx)
        }
        Around::RebootCut => {
            fx.flush(up.local(), first);
            fx.state_lost(up);
            imported(&mut fx)
        }
        _ => {
            fx.flush(up.local(), first);
            up
        }
    };
    let held = fx.read_all(up.local());
    assert!(held == fx.now, "{case}: the image keeps the block");
    let last = match around {
        Around::KilledUncut | Around::RebootUncut | Around::RebootCut => {
            fx.group_anew(up.local(), first + 1);
            first + 1
        }
        _ => first,
    };
    up.run().await.expect("the upload after the return");
    let block = data_uploaded(&fx).await;
    if block != BYTE {
        return Some(block);
    }
    fx.assert_uploaded(last, &case).await;
    None
}

/// The pool rewound, its whole cut and a trim after it committed, and
/// then imported back to the history the rewind abandoned: the next cut
/// must hold what that history reaches, whether its groups are above
/// every group before them (a plain import takes the abandoned top) or
/// not, and wherever the daemon or its cut state is lost on the way.
#[tokio::test]
async fn a_return_to_the_abandoned_history_uploads_every_block_it_reaches() {
    let mut wrong = Vec::new();
    for back in [Return::Plain, Return::Within] {
        for around in AROUND {
            if let Some(byte) = returned(back, around).await {
                wrong.push((back, around, byte));
            }
        }
    }
    assert_eq!(wrong, []);
}

/// A rewind of one group, from 12 to 11, writes group 13, above every group
/// seen, and an import back to group 12 before the pool has written another
/// writes group 14. The groups' numbers show neither (`inplace/cuts.rs`,
/// "What the groups' numbers do not show"); what each import reads does
/// (`inplace/imports.rs`), so each makes the next cut whole, and object
/// storage holds the block that a trim made in the new history took from
/// group 12, which reaches it.
#[tokio::test]
async fn a_rewind_of_one_group_and_the_import_back_are_seen() {
    assert_eq!(rewound_by_one_group(false).await, [(BYTE, true, true); 5]);
}

/// The defect: with the check off (`serve --plant no-import-check`) neither
/// is seen, and object storage reads zeros there.
#[tokio::test]
async fn a_rewind_of_one_group_is_missed_with_no_check_of_the_imports() {
    assert_eq!(rewound_by_one_group(true).await, [(0, false, false); 5]);
}

/// What becomes of the daemon before the import back
/// ([`rewound_by_one_group`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Then {
    /// It serves on.
    ServesOn,
    /// It is killed between the import back and its uberblock.
    Killed,
    /// It dies and its cut state is lost, the pool in use.
    StateLost,
    /// The machine is restarted: the state is lost, and the device is made
    /// anew.
    Rebooted,
}

/// The cases of [`a_rewind_of_one_group_and_the_import_back_are_seen`], with
/// the check of the imports off where `off`: the byte that object storage
/// holds of the block, and whether the rewind and the import back moved the
/// publish mark. The trim comes before the rewind's cut and is committed
/// with it, or after it and is committed with the import's: there a start
/// in between forgets the trim, and the import's cut has the content.
async fn rewound_by_one_group(off: bool) -> [(u8, bool, bool); 5] {
    let mut read = [(0, false, false); 5];
    let cases = [
        (true, Then::ServesOn),
        (true, Then::Killed),
        (true, Then::StateLost),
        (true, Then::Rebooted),
        (false, Then::ServesOn),
    ];
    for (read, (before, then)) in read.iter_mut().zip(cases) {
        *read = rewound_by_one_group_and_back(before, then, off).await;
    }
    read
}

/// `store` with the check of the imports off, where `off`.
fn checking(mut store: InPlace<SimDisk>, off: bool) -> InPlace<SimDisk> {
    if off {
        assert!(store.plant(Plant::NoImportCheck));
    }
    store
}

/// One of [`rewound_by_one_group`]'s cases.
async fn rewound_by_one_group_and_back(before: bool, then: Then, off: bool) -> (u8, bool, bool) {
    let case = format!("trim before the cut: {before}, {then:?}, off: {off}");
    let mut fx = Fixture::sized(93, MIB).await;
    let mut up = fx.driver(checking(fx.start(), off), 16);
    fx.write(up.local(), DATA, BYTE);
    for txg in 7..13 {
        fx.group(up.local(), txg);
        up.run().await.expect("an upload before the rewind");
    }
    fx.import(up.local(), 11, false);
    if before {
        fx.discard(up.local(), DATA, 1);
    }
    let mark = up.local().cuts().rewound;
    fx.group_anew(up.local(), 13);
    let rewind_marked = up.local().cuts().rewound != mark;
    up.run().await.expect("the cut after the rewind");
    if !before {
        fx.discard(up.local(), DATA, 1);
    }
    if matches!(then, Then::StateLost | Then::Rebooted) {
        fx.state_lost(up);
        let store = if then == Then::StateLost {
            fx.start()
        } else {
            fx.start_created()
        };
        up = fx.driver(checking(store, off), 16);
    }
    fx.import(up.local(), 12, false);
    if then == Then::Killed {
        fx.died(up);
        up = fx.driver(checking(fx.start(), off), 16);
    }
    let mark = up.local().cuts().rewound;
    fx.wrote(DATA, BYTE);
    fx.group_anew(up.local(), 14);
    up.run().await.expect("the cut after the import back");
    let held = fx.read_all(up.local());
    assert!(held == fx.now, "{case}: the image keeps the block");
    let return_marked = up.local().cuts().rewound != mark;
    // Head is the import's cut, so the byte is that cut's and not left
    // from the one before.
    let uploaded = fx.uploaded().await;
    assert_eq!(uploaded.group, Some(14), "{case}: head's group");
    let byte = uploaded.content[(DATA * BLOCK) as usize];
    if !off {
        fx.assert_uploaded(14, &case).await;
    }
    (byte, rewind_marked, return_marked)
}

/// The new history reaches the abandoned top, group 12, or passes it,
/// and its uberblock is not on the disk yet: the flush that cuts it has
/// not ended. Meanwhile the cut before it is uploaded and let go. A power
/// cut then loses that uberblock and keeps what was written to the
/// intent map, so the rings hold the abandoned group 12 as their highest
/// again, and a plain import takes it. The map must still name every
/// region: only a cut that is out of the abandoned history's reach *and*
/// whose flush has ended may clear one, and that is the cut let go, not
/// the newest counted.
#[tokio::test]
async fn a_power_cut_before_the_new_top_is_durable_does_not_forget_the_abandoned_one() {
    let mut wrong = Vec::new();
    for top in [12, 14] {
        let case = format!("group {top} not durable");
        let mut fx = Fixture::sized(92, MIB).await;
        let mut up = fx.driver(fx.start(), 16);
        fx.write(up.local(), DATA, BYTE);
        for txg in 7..13 {
            fx.group(up.local(), txg);
            up.run().await.expect("an upload before the rewind");
        }
        for txg in 8..11 {
            if txg == 10 {
                fx.discard(up.local(), DATA, 1);
            }
            fx.group_anew(up.local(), txg);
            up.run().await.expect("the new history");
        }
        assert_eq!(data_uploaded(&fx).await, 0, "{case}: the hole");
        fx.group_anew(up.local(), 11);
        fx.group_anew_not_synced(up.local(), top);
        up.run().await.expect("the cut of group 11");
        fx.power_cut_of_the_image(up);

        let mut up = imported(&mut fx);
        fx.now = fx.read_all(up.local());
        assert_eq!(fx.now[(DATA * BLOCK) as usize], BYTE, "{case}: kept");
        fx.group_anew(up.local(), 13);
        up.run().await.expect("the upload after the plain import");
        let block = data_uploaded(&fx).await;
        if block == BYTE {
            fx.assert_uploaded(13, &case).await;
        } else {
            wrong.push((top, block));
        }
    }
    assert_eq!(wrong, []);
}
