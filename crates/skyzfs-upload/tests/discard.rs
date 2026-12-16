//! The upload of discards (M4.2): a block a cut holds as discarded goes
//! up as a hole, a zero extent with nothing read, and object storage
//! reads zeros for it. The two kinds of hole are counted apart: over
//! content committed before (`discard_holes`), and over content written
//! in the cut's epochs (`discard_saved_blocks`, a read and a PUT saved).

mod common;

use common::*;
use skyzfs_upload::{Figures, Rule, Step};

/// What the second cut is in each case. The blocks are in label 0's
/// configuration, away from the rings, where the groups' uberblocks go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Second {
    /// Block 20 written; nothing discarded.
    Plain,
    /// Block 20 written, and blocks 10 to 13, which cut 1 committed with
    /// content, discarded: holes over committed content.
    OldDiscarded,
    /// Block 20 written, and blocks 16 to 19 written with content then
    /// discarded, in the same epoch.
    WrittenDiscarded,
    /// Block 20 written, and blocks 16 to 19 written with content, kept.
    WrittenKept,
}

/// Cut 1 holds blocks 10 to 13 with content; cut 2 is `second`. The
/// segment bytes cut 2 added, the steps of its upload, and the figures.
async fn second_cut(seed: u64, second: Second) -> (u64, Vec<Step>, Figures) {
    let mut fx = Fixture::new(seed).await;
    let mut store = fx.start();
    for block in 10..14 {
        fx.write(&mut store, block, 0x10 + block as u8);
    }
    fx.group(&mut store, 7);
    let mut up = fx.driver(store, 8);
    up.run().await.expect("the first upload");
    fx.assert_uploaded(7, "the first cut").await;
    let before = fx.segment_bytes().await;

    fx.write(up.local(), 20, 0x20);
    match second {
        Second::Plain => {}
        Second::OldDiscarded => fx.discard(up.local(), 10, 4),
        Second::WrittenDiscarded | Second::WrittenKept => {
            for block in 16..20 {
                fx.write(up.local(), block, 0x30 + block as u8);
            }
            if second == Second::WrittenDiscarded {
                fx.discard(up.local(), 16, 4);
            }
        }
    }
    fx.group(up.local(), 8);
    let steps = up.run().await.expect("the second upload");
    fx.assert_uploaded(8, &format!("{second:?}")).await;
    (
        fx.segment_bytes().await - before,
        steps,
        up.figures().clone(),
    )
}

/// The blocks the steps say were written as holes of discards.
fn discards(steps: &[Step]) -> u64 {
    steps
        .iter()
        .map(|step| match step {
            Step::Read { discards, .. } => *discards,
            _ => 0,
        })
        .sum()
}

/// A discard of blocks committed with content before: cut 2 writes them
/// as a zero extent, reads none of them, and object storage reads zeros
/// there. No segment byte is added for them (a zero extent changes only
/// the tree), and they are counted as holes, with no read saved.
#[tokio::test]
async fn a_discard_of_committed_blocks_goes_up_as_a_hole() {
    let (plain, _, plain_figures) = second_cut(80, Second::Plain).await;
    let (bytes, steps, figures) = second_cut(80, Second::OldDiscarded).await;
    assert!(
        steps.iter().any(|step| matches!(
            step,
            Step::Uploaded {
                number: 2,
                rule: Rule::Delta,
                ..
            }
        )),
        "{steps:?}"
    );
    assert_eq!(discards(&steps), 4, "{steps:?}");
    assert_eq!(bytes, plain, "the holes add no segment bytes");
    assert_eq!(
        (figures.discard_holes, figures.discard_saved_blocks),
        (4, 0)
    );
    assert_eq!(figures.blocks, plain_figures.blocks, "nothing more is read");
}

/// Blocks written with content and discarded in one epoch go up as a
/// hole: their read is saved, and the PUT of their content, so cut 2
/// adds fewer segment bytes than the same writes kept; they are counted
/// as reads saved, not as holes.
#[tokio::test]
async fn blocks_written_then_discarded_go_up_as_a_hole_and_save_their_put() {
    let (kept, _, kept_figures) = second_cut(81, Second::WrittenKept).await;
    let (bytes, steps, figures) = second_cut(81, Second::WrittenDiscarded).await;
    assert_eq!(discards(&steps), 4);
    assert!(
        bytes < kept,
        "{bytes} segment bytes, and {kept} with the writes kept"
    );
    assert_eq!(
        (figures.discard_holes, figures.discard_saved_blocks),
        (0, 4)
    );
    assert_eq!(figures.blocks + 4, kept_figures.blocks, "four reads saved");
}
