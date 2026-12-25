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
use skyzfs_local::inplace::CutsTakenUp;

/// The volume: 512 blocks, eight regions of the intent map. The labels
/// are in the first two and the last two.
const MIB: u64 = 2;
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

/// The volume with block [`DATA`] committed by group 7's cut and a hole
/// in group 9's, the pool rewound by `rewind`, the state lost by `loss`,
/// and the next group's cut uploaded by the start after: it must hold
/// the volume as it was at its instant, the block's bytes with it. What
/// object storage holds in the block's first byte instead, where not.
async fn rewound_then_lost(rewind: Rewind, loss: Loss) -> Option<u8> {
    let case = format!("{rewind:?}, {loss:?}");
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
        fx.assert_uploaded(txg, &case).await;
    }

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
            fx.start()
        }
        Loss::PowerCut => {
            fx.power_cut_of_the_map(up);
            fx.start()
        }
        Loss::Failure => {
            fx.fail_at(up.local(), LABEL);
            fx.died(up);
            fx.start_acknowledging(true)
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
    let block = fx.uploaded().await.content[(DATA * BLOCK) as usize];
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
