//! The upload driver on a `cache` volume after an operator's
//! `skyzfsd rebase --discard-local` (M3.8 Q8): the discard empties the
//! present map, sets its base to the head the operator approved and
//! marks the header "rebased" with that head and its row. Every block
//! then reads as that head's content, the held cuts are gone, and the
//! next state's first cut, whole, goes up onto that head under the
//! narrow rule (`check::judge`): head the base and the approved head,
//! the row the approved row. The first advance of the base ends it.
//! After a `--keep-local` (M3.10) the header is marked the same, every
//! block present with the volume's own content, and the same rule takes
//! its first cut, unchanged.

mod common;

use std::ops::ControlFlow;

use common::*;
use skynbd_store::{FaultOp, FaultWhen};
use std::sync::Arc;

use skyzfs_local::fetch::{BaseContent, FakeFetch};
use skyzfs_local::inplace::rebase::keep::{keep, KeepRun, Kept, KEEP_BATCH};
use skyzfs_local::inplace::rebase::{begin, finish, Discarded, Mode, Record, Stated};
use skyzfs_local::inplace::{Approved, ApprovedRow, InPlace, PRESENT_NAME};
use skyzfs_local::sim::SimDisk;
use skyzfs_local::volume::{identity_of, start_token};
use skyzfs_upload::{Checked, Doing, Rule, Step};

/// The steps of a run that are not reads.
fn told(steps: &[Step]) -> Vec<Step> {
    steps
        .iter()
        .filter(|step| !matches!(step, Step::Read { .. }))
        .cloned()
        .collect()
}

/// A `cache` volume stopped with no descent: cut 1 (block 10, group 7)
/// went up onto the base and advanced it, cut 2 (block 11, group 8) is
/// held, and another writer then moved head (block 0), leaving the row.
/// The daemon died. Head as it is then, and the volume's content there.
async fn stopped(seed: u64) -> (Fixture, Uploaded) {
    let mut fx = Fixture::cache(seed).await;
    let mut store = fx.start();
    fx.write(&mut store, 10, 0x10);
    fx.group(&mut store, 7);
    let mut up = fx.driver(store, 8);
    let steps = up.run().await.expect("the first upload");
    assert!(
        matches!(told(&steps).last(), Some(Step::Uploaded { number: 1, .. })),
        "{steps:?}"
    );
    fx.write(up.local(), 11, 0x11);
    fx.group(up.local(), 8);
    fx.move_head().await;
    let steps = up.run().await.expect("the check");
    assert!(
        matches!(
            told(&steps)[..],
            [Step::NoDescent {
                number: Some(2),
                ..
            }]
        ),
        "{steps:?}"
    );
    assert_eq!(up.doing(), Doing::NoDescent);
    assert!(!up.local().held_cuts().is_empty(), "cut 2 is held");
    fx.died(up);
    let head = fx.uploaded().await;
    (fx, head)
}

/// What the operator approves: head as read, and its row.
fn approved(head: &Uploaded) -> Approved {
    Approved {
        head: head.head,
        row: head.row.map(|named| ApprovedRow {
            cut: named.cut,
            commit: named.commit,
            token: named.token,
        }),
    }
}

/// The discard of the volume on `disk`, run to its end, onto `approved`.
fn discard(disk: &SimDisk, old_base: [u8; 32], approved: Approved) {
    let record = Record {
        identity: identity_of(disk).expect("a volume"),
        mode: Mode::Discard,
        old_base,
        old_pending: None,
        approved,
        stated: Stated::Agent,
        start: None,
    };
    let mut go_on = |_| ControlFlow::Continue(());
    assert!(begin(disk, &record, &mut go_on).expect("R1"));
    let done = finish(disk, &record, &mut go_on).expect("R2 to R6");
    assert!(matches!(done, Discarded::Done { .. }), "{done:?}");
}

/// The keep of the volume on `disk`, run to its end, onto `approved`:
/// its absent blocks fetched from the old base, block `b` full of
/// [`old_byte`]`(b)` (cut 1's commit, the base the map records now,
/// changed only blocks the volume holds).
fn kept(disk: &SimDisk, approved: Approved) {
    let stored = skyzfs_local::inplace::rebase::stored(disk).expect("stored");
    let record = Record {
        identity: identity_of(disk).expect("a volume"),
        mode: Mode::Keep,
        old_base: stored.base,
        old_pending: stored.pending,
        approved,
        stated: Stated::Agent,
        start: start_token(disk),
    };
    let mut go_on = |_| ControlFlow::Continue(());
    assert!(begin(disk, &record, &mut go_on).expect("R1"));
    let base: BaseContent = Arc::new(|block, into: &mut [u8]| into.fill(old_byte(block)));
    let mut fetch = FakeFetch::new(base).0;
    let done = keep(
        disk,
        &record,
        KeepRun {
            fetch: &mut fetch,
            boot: *b"a keep's boot...",
            batch_bytes: KEEP_BATCH,
            say: &mut |_| {},
            reached: &mut |_| ControlFlow::Continue(()),
        },
    )
    .expect("R2 to R6'");
    assert!(matches!(done, Kept::Done { .. }), "{done:?}");
}

/// The version of the newest copy of the present map's header on disk.
fn header_version(disk: &SimDisk) -> u32 {
    const PAGE: usize = 4096;
    let bytes = disk
        .image()
        .into_iter()
        .find(|(name, _)| name == PRESENT_NAME)
        .map(|(_, bytes)| bytes)
        .expect("the present map");
    (0..3)
        .map(|c| &bytes[c * PAGE..(c + 1) * PAGE])
        .max_by_key(|copy| u64::from_le_bytes(copy[8..16].try_into().unwrap()))
        .map(|copy| u32::from_le_bytes(copy[24..28].try_into().unwrap()))
        .expect("a copy")
}

/// Started after the discard: every block reads as head's content,
/// fetched under head as the base, nothing is present, no cut is held.
fn started(fx: &mut Fixture, head: &Uploaded) -> InPlace<SimDisk> {
    let (mut store, control) = fx.start_serving(head.content.clone());
    assert_eq!(store.cache_base(), Some(head.head));
    assert_eq!(store.cache_pending(), None);
    assert_eq!(store.cache_rebased(), Some(approved(head)));
    assert!(store.held_cuts().is_empty(), "the held cuts were dropped");
    let figures = store.cache_figures().expect("a cache volume");
    assert_eq!(figures.present_blocks, 0);
    assert_eq!(figures.used_image, 0, "cache_used");
    let read = fx.read_all(&mut store);
    assert!(
        read == head.content,
        "every block reads as head's{}",
        differing(&read, &head.content)
    );
    assert_eq!(control.base(), Some(head.head), "fetched under head");
    fx.now = head.content.clone();
    store
}

/// The discard, then a start: every block reads as the approved head's
/// content, and the first cut goes up whole onto that head (a row that
/// names another cut, a commit that is not head's), the row names it,
/// the base advances, the header is version 3 again with no mark, and
/// eviction resumes. The next cut is a delta, as on any volume.
#[tokio::test]
async fn after_a_discard_the_first_cut_goes_up_whole_onto_the_approved_head() {
    let (mut fx, head) = stopped(91).await;
    let old_base = fx.base.expect("a base");
    assert_ne!(head.row.and_then(|row| row.commit), Some(head.head));
    discard(&fx.disk, old_base, approved(&head));
    assert_eq!(header_version(&fx.disk), 4);
    let mut store = started(&mut fx, &head);
    fx.write(&mut store, 12, 0x12);
    fx.group(&mut store, 9);
    let mut up = fx.driver(store, 8);
    let steps = up.run().await.expect("the upload");
    let said = told(&steps);
    assert!(
        said.contains(&Step::Began {
            number: 1,
            rule: Rule::Whole
        }),
        "{steps:?}"
    );
    assert!(
        matches!(said.last(), Some(Step::Uploaded { number: 1, .. })),
        "{steps:?}"
    );
    let uploaded = fx
        .assert_uploaded(9, "the first cut after the discard")
        .await;
    assert_eq!(uploaded.parent, Some(head.head), "onto the approved head");
    assert_eq!(up.local().cache_base(), Some(uploaded.head));
    assert_eq!(up.local().cache_rebased(), None, "the advance cleared it");
    assert_eq!(up.figures().eviction, Some(true));
    assert_eq!(up.figures().checked, Checked::Matched);

    fx.write(up.local(), 13, 0x13);
    fx.group(up.local(), 10);
    let steps = up.run().await.expect("the next upload");
    assert!(
        told(&steps).contains(&Step::Began {
            number: 2,
            rule: Rule::Delta
        }),
        "{steps:?}"
    );
    fx.assert_uploaded(10, "the next cut").await;
    fx.died(up);
    assert_eq!(header_version(&fx.disk), 3);
}

/// The keep, then a start: every block is present and reads as the
/// volume's own content (the old base's, with its writes, those of the
/// held cut given up too), nothing is fetched, no cut is held; the
/// first cut goes up whole onto the approved head under the narrow rule
/// unchanged, its tree the volume's content, and its advance ends the
/// mark (`check.rs` needs no change for a keep).
#[tokio::test]
async fn after_a_keep_the_first_cut_goes_up_whole_onto_the_approved_head() {
    let (mut fx, head) = stopped(93).await;
    let own = fx.now.clone();
    assert!(own != head.content, "head moved away from the volume");
    kept(&fx.disk, approved(&head));
    assert_eq!(header_version(&fx.disk), 4);
    let (mut store, _control) = fx.start_serving(head.content.clone());
    assert_eq!(store.cache_base(), Some(head.head));
    assert_eq!(store.cache_pending(), None);
    assert_eq!(store.cache_rebased(), Some(approved(&head)));
    assert!(store.held_cuts().is_empty(), "the held cuts were given up");
    let figures = store.cache_figures().expect("a cache volume");
    assert_eq!(figures.present_blocks, BLOCKS);
    let read = fx.read_all(&mut store);
    assert!(
        read == own,
        "every block reads as the volume's own{}",
        differing(&read, &own)
    );
    fx.write(&mut store, 12, 0x12);
    fx.group(&mut store, 9);
    let mut up = fx.driver(store, 8);
    let steps = up.run().await.expect("the upload");
    let said = told(&steps);
    assert!(
        said.contains(&Step::Began {
            number: 1,
            rule: Rule::Whole
        }),
        "{steps:?}"
    );
    let uploaded = fx.assert_uploaded(9, "the first cut after the keep").await;
    assert_eq!(uploaded.parent, Some(head.head), "onto the approved head");
    assert_eq!(up.local().cache_rebased(), None, "the advance cleared it");
    fx.died(up);
    assert_eq!(header_version(&fx.disk), 3);
}

/// The start check (#267) after a complete discard: a restart with no
/// cut held judges head against the base the map records, which is the
/// approved head with no pending cut, so descent is `Base` and the
/// check changes nothing in the map. It allows eviction, advances no
/// base, and the "rebased" mark and the approved row stay (header
/// version 4), at this start and at the next. The first cut, made after
/// the checks, then goes up whole onto the approved head under the
/// narrow rule, and its advance ends the mark.
///
/// Plant: the start check records an advance to head where it finds
/// head the base (which clears the mark): caught at the first start.
#[tokio::test]
async fn a_start_check_after_a_discard_keeps_the_mark_for_the_first_cut() {
    let (mut fx, head) = stopped(97).await;
    discard(&fx.disk, fx.base.expect("a base"), approved(&head));
    let mut store = Some(started(&mut fx, &head));
    let mut up = None;
    for restart in [false, true] {
        let store = match store.take() {
            Some(store) => store,
            None => {
                fx.died(up.take().expect("the first start's driver"));
                fx.start_serving(head.content.clone()).0
            }
        };
        assert_eq!(store.cache_rebased(), Some(approved(&head)));
        assert_eq!(store.cache_eviction_allowed(), Some(false));
        let mut driver = fx.driver(store, 8);
        assert_eq!(driver.step().await, Ok(Step::Idle), "the start check");
        assert_eq!(
            driver.local().cache_eviction_allowed(),
            Some(true),
            "restart {restart}: the start check judged head the base"
        );
        assert_eq!(driver.figures().bases_advanced, 0, "restart {restart}");
        assert_eq!(driver.local().cache_base(), Some(head.head));
        assert_eq!(driver.local().cache_pending(), None);
        assert_eq!(
            driver.local().cache_rebased(),
            Some(approved(&head)),
            "restart {restart}: the start check kept the mark"
        );
        assert_eq!(header_version(&fx.disk), 4, "restart {restart}");
        assert_eq!(driver.step().await, Ok(Step::Idle), "judged once");
        up = Some(driver);
    }
    let mut up = up.expect("the restart's driver");
    fx.write(up.local(), 12, 0x12);
    fx.group(up.local(), 9);
    let steps = up.run().await.expect("the first cut after the checks");
    assert!(
        told(&steps).contains(&Step::Began {
            number: 1,
            rule: Rule::Whole
        }),
        "{steps:?}"
    );
    let uploaded = fx.assert_uploaded(9, "the first cut").await;
    assert_eq!(uploaded.parent, Some(head.head), "onto the approved head");
    assert_eq!(up.local().cache_rebased(), None, "the advance cleared it");
    fx.died(up);
    assert_eq!(header_version(&fx.disk), 3);
}

/// Head moved after the approval: no descent again, and nothing goes
/// onto a head nobody approved.
#[tokio::test]
async fn a_head_moved_after_the_approval_stops_the_volume_again() {
    let (mut fx, head) = stopped(92).await;
    discard(&fx.disk, fx.base.expect("a base"), approved(&head));
    fx.move_head().await;
    let moved = fx.uploaded().await.head;
    let mut store = started(&mut fx, &head);
    fx.write(&mut store, 12, 0x12);
    fx.group(&mut store, 9);
    let mut up = fx.driver(store, 8);
    let steps = up.run().await.expect("the check");
    assert!(
        matches!(told(&steps)[..], [Step::NoDescent { .. }]),
        "{steps:?}"
    );
    assert_eq!(fx.uploaded().await.head, moved, "nothing committed");
    assert_eq!(up.local().cache_rebased(), Some(approved(&head)));
}

/// A death between the pending record and the head swap (the swap never
/// lands) leaves head and the row as approved: the cut is judged by the
/// same rule again and goes up. The pending record kept the mark.
#[tokio::test]
async fn a_swap_that_never_landed_is_judged_by_the_same_rule_again() {
    for power in [false, true] {
        let (mut fx, head) = stopped(93 + power as u64).await;
        discard(&fx.disk, fx.base.expect("a base"), approved(&head));
        let mut store = started(&mut fx, &head);
        fx.write(&mut store, 12, 0x12);
        fx.group(&mut store, 9);
        let mut up = fx.driver(store, 8);
        step_until(&mut up, Doing::Committing).await;
        fx.store.arm(FaultOp::Put, "refs", 0).await;
        assert!(up.step().await.is_err(), "the swap fails");
        fx.store.disarm().await;
        assert!(up.local().cache_pending().is_some(), "power {power}");
        assert_eq!(up.local().cache_rebased(), Some(approved(&head)));
        let group = if power {
            fx.power_cut(up);
            10
        } else {
            fx.died(up);
            9
        };
        assert_eq!(header_version(&fx.disk), 4, "power {power}");
        let (mut store, _) = fx.start_serving(head.content.clone());
        assert_eq!(store.cache_rebased(), Some(approved(&head)));
        if power {
            fx.write(&mut store, 13, 0x13);
            fx.group(&mut store, 10);
        }
        let mut up = fx.driver(store, 8);
        let steps = up.run().await.expect("the upload after the death");
        assert!(
            told(&steps).iter().any(|step| matches!(
                step,
                Step::Began {
                    rule: Rule::Whole,
                    ..
                }
            )),
            "power {power}: {steps:?}"
        );
        let uploaded = fx.assert_uploaded(group, "after the death").await;
        assert_eq!(uploaded.parent, Some(head.head), "power {power}");
        assert_eq!(up.local().cache_rebased(), None, "power {power}");
    }
}

/// The re-vet's sequence: the first commit lands on the approved head,
/// its advance is lost, and an operator rolls head back to the approved
/// head (which leaves the row). Descent is `Base` again, but the row is
/// no longer the approved one: the next whole cut is a mismatch (head
/// moved), and nothing goes over the rollback. Without the rollback,
/// the check's advance to the landed commit clears the mark, pinned
/// right after the check, before the upload's own advance.
#[tokio::test]
async fn the_rule_does_not_outlive_the_approved_row() {
    for rolled_back in [true, false] {
        let (mut fx, _) = stopped(95 + rolled_back as u64).await;
        // A snapshot of head, which an operator can roll back to.
        snapshot(&fx, "h").await;
        let head = fx.uploaded().await;
        discard(&fx.disk, fx.base.expect("a base"), approved(&head));
        let mut store = started(&mut fx, &head);
        fx.write(&mut store, 12, 0x12);
        fx.group(&mut store, 9);
        let mut up = fx.driver(store, 8);
        step_until(&mut up, Doing::Committing).await;
        fx.store
            .arm_when(FaultOp::Put, "refs", 0, FaultWhen::After)
            .await;
        assert!(up.step().await.is_err(), "the reply is lost");
        fx.store.disarm().await;
        let landed = fx.assert_uploaded(9, "the swap landed").await;
        assert_eq!(landed.parent, Some(head.head));
        fx.power_cut(up);
        let (mut store, _) = fx.start_serving(head.content.clone());
        assert_eq!(store.cache_base(), Some(head.head), "the advance was lost");
        assert_eq!(store.cache_rebased(), Some(approved(&head)));
        if rolled_back {
            fx.rollback("h").await;
            assert_eq!(fx.uploaded().await.head, head.head, "rolled back");
        }
        fx.now = head.content.clone();
        fx.write(&mut store, 13, 0x13);
        fx.group(&mut store, 10);
        let mut up = fx.driver(store, 8);
        if !rolled_back {
            // The check's own advance (`Descent::Pending`), pinned
            // before the upload's advance could hide a defect of it.
            assert_eq!(up.doing(), Doing::Checking);
            up.step().await.expect("the check");
            assert_eq!(up.figures().bases_advanced, 1, "the check's advance");
            assert_eq!(up.local().cache_base(), Some(landed.head));
            assert_eq!(up.local().cache_pending(), None);
            assert_eq!(up.local().cache_rebased(), None, "the check's advance");
            assert_eq!(header_version(&fx.disk), 3, "the check's advance");
        }
        let steps = up.run().await.expect("the check");
        if rolled_back {
            assert!(
                told(&steps).iter().any(|step| matches!(
                    step,
                    Step::Mismatch {
                        why: skyzfs_upload::Mismatch::HeadMoved,
                        ..
                    }
                )),
                "{steps:?}"
            );
            assert!(
                !told(&steps)
                    .iter()
                    .any(|step| matches!(step, Step::Uploaded { .. })),
                "{steps:?}"
            );
            assert_eq!(fx.uploaded().await.head, head.head, "nothing went over it");
            assert_eq!(up.local().cache_rebased(), Some(approved(&head)));
        } else {
            assert_eq!(up.figures().bases_advanced, 2, "{steps:?}");
            assert_eq!(up.local().cache_rebased(), None, "the upload's advance");
            fx.died(up);
            assert_eq!(header_version(&fx.disk), 3);
        }
    }
}

/// Step `up` until its next step does `doing`, for at most a hundred
/// steps.
async fn step_until(up: &mut Up, doing: Doing) {
    for _ in 0..100 {
        if up.doing() == doing {
            return;
        }
        let step = up.step().await.expect("a step");
        assert_ne!(step, Step::Idle, "at rest before {doing:?}");
    }
    panic!("{doing:?} not reached in a hundred steps");
}

/// Snapshot `name` of head, made as an operator makes one.
async fn snapshot(fx: &Fixture, name: &str) {
    use skynbd_engine::Engine;
    use skynbd_refs::ObjectRefStore;
    let inner = fx.store.inner().clone();
    let refs = ObjectRefStore::new(inner.clone());
    let mut engine = Engine::open(inner, refs, fx.vol, cfg())
        .await
        .expect("the engine");
    engine.snapshot_create(name).await.expect("the snapshot");
}
