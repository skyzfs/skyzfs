//! The upload driver on a `cache` volume (M3.1c, the lead's ruling after
//! the review's vet, comment 213052078): a cut of its present blocks
//! goes onto head only where head descends from the present map's base
//! exactly. Around each head swap the map records the cut as pending
//! and syncs it, the swap is made, and the base is advanced to the
//! commit and synced; a death or a failure anywhere in it leaves the
//! next check able to tell. Anything else stops uploads and eviction.

mod common;

use common::*;
use skynbd_store::{FaultOp, FaultWhen};
use skyzfs_local::inplace::PRESENT_NAME;
use skyzfs_upload::{Checked, Doing, Driver, Local, Step};

/// Step `up` until its next step does `doing`, for at most a hundred
/// steps.
async fn step_until<L: Local>(up: &mut Driver<L, Remote>, doing: Doing) {
    for _ in 0..100 {
        if up.doing() == doing {
            return;
        }
        let step = up.step().await.expect("a step");
        assert_ne!(step, Step::Idle, "at rest before {doing:?}");
    }
    panic!("{doing:?} not reached in a hundred steps");
}

/// The steps of a run that are not reads.
fn told(steps: &[Step]) -> Vec<Step> {
    steps
        .iter()
        .filter(|step| !matches!(step, Step::Read { .. }))
        .cloned()
        .collect()
}

/// Each cut of a `cache` volume goes up onto its base, head then holds
/// the volume as the cache holds it (the present blocks written, every
/// other block the base's), and the base is advanced to the commit with
/// no cut left pending. Eviction is allowed once the check found head
/// to be the base.
#[tokio::test]
async fn a_cache_volumes_cuts_go_up_onto_its_base_and_advance_it() {
    let mut fx = Fixture::cache(31).await;
    let base = fx.base.expect("a base");
    let mut store = fx.start();
    assert_eq!(store.cache_base(), Some(base));
    fx.write(&mut store, 10, 0x10);
    fx.write(&mut store, 11, 0x00);
    fx.group(&mut store, 7);
    let mut up = fx.driver(store, 8);
    let steps = up.run().await.expect("the first upload");
    assert!(
        matches!(told(&steps).last(), Some(Step::Uploaded { number: 1, .. })),
        "{steps:?}"
    );
    let first = fx.assert_uploaded(7, "the first cut").await;
    assert_eq!(up.local().cache_base(), Some(first.head));
    assert_eq!(up.local().cache_pending(), None);
    assert_eq!(up.local().cache_eviction_allowed(), Some(true));

    fx.write(up.local(), 12, 0x12);
    fx.group(up.local(), 8);
    let steps = up.run().await.expect("the second upload");
    assert!(
        matches!(told(&steps).last(), Some(Step::Uploaded { number: 2, .. })),
        "{steps:?}"
    );
    let second = fx.assert_uploaded(8, "the second cut").await;
    assert_ne!(second.head, first.head);
    assert_eq!(up.local().cache_base(), Some(second.head));
    assert_eq!(up.local().cache_pending(), None);
    let figures = up.figures();
    assert_eq!(figures.bases_advanced, 2);
    assert_eq!(figures.eviction, Some(true));
    assert_eq!(figures.checked, Checked::Matched);
}

/// The cut is recorded as pending, and durable, before its head swap:
/// a swap that never lands leaves the cut pending and head the base,
/// and the next instance's check finds head to be the base and uploads
/// onto it. After a death, the next instance takes the cut up and
/// uploads it; after a power cut, which loses every unsynced write and
/// the cut state's region, the pending record is still there (it was
/// synced, not only written: B1 of #207's review) and the next state's
/// first cut, of every present block, goes up onto the base.
#[tokio::test]
async fn the_pending_cut_is_recorded_before_the_swap_and_a_swap_that_never_landed_leaves_the_base()
{
    for power in [false, true] {
        a_swap_that_never_landed(power).await;
    }
}

async fn a_swap_that_never_landed(power: bool) {
    let mut fx = Fixture::cache(32).await;
    let base = fx.base.expect("a base");
    let mut store = fx.start();
    fx.write(&mut store, 20, 0x20);
    fx.group(&mut store, 7);
    let mut up = fx.driver(store, 8);
    step_until(&mut up, Doing::Committing).await;
    let cut = up
        .local()
        .held_cuts()
        .first()
        .map(|cut| cut.number)
        .expect("a cut held");
    // The refs object's PUT is the head swap: it never happens.
    fx.store.arm(FaultOp::Put, "refs", 0).await;
    assert!(up.step().await.is_err(), "the swap fails");
    fx.store.disarm().await;
    assert_eq!(fx.uploaded().await.head, base, "head is still the base");
    let pending = up.local().cache_pending().expect("the cut is pending");
    assert_eq!(pending.number, cut);
    assert_eq!(up.local().cache_base(), Some(base));

    let group = if power {
        fx.power_cut(up);
        8
    } else {
        fx.died(up);
        7
    };
    let mut store = fx.start();
    assert_eq!(
        store.cache_pending(),
        Some(pending),
        "power {power}: durable before the swap"
    );
    assert_eq!(store.cache_base(), Some(base), "power {power}");
    if power {
        // The region was lost: the new state's first cut, of every
        // present block, is taken at the next group.
        assert!(store.held_cuts().is_empty(), "the cut state was lost");
        fx.write(&mut store, 21, 0x21);
        fx.group(&mut store, 8);
    }
    let mut up = fx.driver(store, 8);
    let steps = up.run().await.expect("the upload after the death");
    assert!(
        matches!(told(&steps).last(), Some(Step::Uploaded { .. })),
        "power {power}: {steps:?}"
    );
    let uploaded = fx.assert_uploaded(group, "the cut after the death").await;
    assert_eq!(
        up.local().cache_base(),
        Some(uploaded.head),
        "power {power}"
    );
    assert_eq!(up.local().cache_pending(), None, "power {power}");
    assert_eq!(up.figures().bases_advanced, 1, "power {power}");
}

/// A swap that landed, with a power cut before the base is advanced:
/// the pending record was synced before the swap, so the next instance
/// finds it, and its check finds head to be the pending cut's commit
/// onto the base and advances the base to it before anything else; the
/// next state's first cut goes up onto that commit (B1 of #207's
/// review).
///
/// Plant: the store answers the pending record with no sync.
#[tokio::test]
async fn a_power_cut_after_the_swap_landed_leaves_the_pending_cut_for_the_next_check() {
    let mut fx = Fixture::cache(37).await;
    let base = fx.base.expect("a base");
    let mut store = fx.start();
    fx.write(&mut store, 70, 0x70);
    fx.group(&mut store, 7);
    let mut up = fx.driver(store, 8);
    step_until(&mut up, Doing::Committing).await;
    let pending = up.local().cache_pending();
    fx.store
        .arm_when(FaultOp::Put, "refs", 0, FaultWhen::After)
        .await;
    assert!(up.step().await.is_err(), "the reply is lost");
    fx.store.disarm().await;
    let landed = fx.assert_uploaded(7, "the swap landed").await;
    let pending = pending.or(up.local().cache_pending());
    assert!(pending.is_some(), "the cut is pending");

    fx.power_cut(up);
    let mut store = fx.start();
    assert_eq!(store.cache_pending(), pending, "synced before the swap");
    assert_eq!(store.cache_base(), Some(base), "not advanced");
    fx.write(&mut store, 71, 0x71);
    fx.group(&mut store, 8);
    let mut up = fx.driver(store, 8);
    let steps = up.run().await.expect("the next instance");
    assert!(
        matches!(told(&steps).last(), Some(Step::Uploaded { .. })),
        "{steps:?}"
    );
    let next = fx.assert_uploaded(8, "the next state's cut").await;
    assert_ne!(next.head, landed.head);
    assert_eq!(up.local().cache_base(), Some(next.head));
    assert_eq!(up.local().cache_pending(), None);
    assert_eq!(
        up.figures().bases_advanced,
        2,
        "to the landed commit at the check, then to the next"
    );
}

/// A power cut once the base was advanced: the advance was synced
/// before it was answered, so the next instance starts at the commit,
/// with no cut pending, and its check finds head to be the base, with
/// nothing to advance (B1 of #207's review).
///
/// Plant: the store answers the advance with no sync.
#[tokio::test]
async fn a_power_cut_after_the_advance_leaves_the_base_at_the_commit() {
    let mut fx = Fixture::cache(38).await;
    let mut store = fx.start();
    fx.write(&mut store, 80, 0x80);
    fx.group(&mut store, 7);
    let mut up = fx.driver(store, 8);
    let steps = up.run().await.expect("the upload");
    assert!(
        matches!(told(&steps).last(), Some(Step::Uploaded { number: 1, .. })),
        "{steps:?}"
    );
    let first = fx.assert_uploaded(7, "the first cut").await;
    assert_eq!(up.local().cache_base(), Some(first.head));

    fx.power_cut(up);
    let mut store = fx.start();
    assert_eq!(store.cache_base(), Some(first.head), "synced when answered");
    assert_eq!(store.cache_pending(), None);
    fx.write(&mut store, 81, 0x81);
    fx.group(&mut store, 8);
    let mut up = fx.driver(store, 8);
    let steps = up.run().await.expect("the next instance");
    assert!(
        matches!(told(&steps).last(), Some(Step::Uploaded { .. })),
        "{steps:?}"
    );
    let next = fx.assert_uploaded(8, "the next state's cut").await;
    assert_eq!(up.local().cache_base(), Some(next.head));
    assert_eq!(
        up.figures().bases_advanced,
        1,
        "nothing to advance at the check"
    );
}

/// A swap that lands and whose reply is lost: the cut is the pending
/// one and head its commit, made onto the base. Retried, the commit is
/// found landed and the base advanced to it; after a death the next
/// instance's check finds head to be the pending cut's commit, advances
/// the base to it first, and then finds the cut committed.
#[tokio::test]
async fn a_swap_whose_reply_was_lost_advances_the_base_when_found_landed() {
    for died in [false, true] {
        let mut fx = Fixture::cache(33).await;
        let base = fx.base.expect("a base");
        let mut store = fx.start();
        fx.write(&mut store, 30, 0x30);
        fx.group(&mut store, 7);
        let mut up = fx.driver(store, 8);
        step_until(&mut up, Doing::Committing).await;
        fx.store
            .arm_when(FaultOp::Put, "refs", 0, FaultWhen::After)
            .await;
        assert!(up.step().await.is_err(), "died {died}: the reply is lost");
        fx.store.disarm().await;
        let landed = fx.assert_uploaded(7, "the swap landed").await;
        assert_ne!(landed.head, base);
        assert!(up.local().cache_pending().is_some(), "died {died}");
        assert_eq!(up.local().cache_base(), Some(base), "died {died}");
        if died {
            fx.died(up);
            up = fx.driver(fx.start(), 8);
        }
        let steps = up.run().await.expect("the next steps");
        let ended = told(&steps);
        assert!(
            matches!(
                ended.last(),
                Some(Step::Uploaded { number: 1, .. } | Step::FoundCommitted { number: 1 })
            ),
            "died {died}: {steps:?}"
        );
        assert_eq!(up.local().cache_base(), Some(landed.head), "died {died}");
        assert_eq!(up.local().cache_pending(), None, "died {died}");
        assert_eq!(up.figures().bases_advanced, 1, "died {died}");
        assert_eq!(up.figures().eviction, Some(true), "died {died}");
        assert!(up.local().held_cuts().is_empty(), "died {died}");
        assert_eq!(fx.uploaded().await.head, landed.head, "died {died}");
    }
}

/// A commit that failed is looked for again, and the row names the cut
/// on head, but head's parent is not the base: another writer's two
/// commits onto the base, the second of which its row binds to this
/// cut's identity. The commit found is not this cut's onto the base, so
/// the base is not advanced to it (the retry path's parent condition,
/// the gap under S1 of #207's review; one writer cannot make it false).
/// The cut is let go, and eviction, which the first check allowed,
/// stops: the cut's blocks are on a commit that is not the base.
///
/// Eviction stops before the cut is let go, not after: once eviction
/// runs beside the driver (M3.8), a block of the cut let go could
/// otherwise be evicted and read back from the old base (L2 of the next
/// look at #207). The store answers the driver through [`Racing`], which
/// records the flag at each release.
///
/// Plants: a retried commit found landed advances whatever head's parent
/// is; a cut let go with the base not advanced leaves eviction as it
/// was; eviction stops only after the release.
#[tokio::test]
async fn a_cut_found_named_on_a_head_whose_parent_is_not_the_base_does_not_advance_it() {
    let mut fx = Fixture::cache(39).await;
    let base = fx.base.expect("a base");
    let mut store = fx.start();
    fx.write(&mut store, 90, 0x90);
    fx.group(&mut store, 7);
    let mut up = Driver::with_slices(Racing::new(store), fx.remote(), 8);
    step_until(&mut up, Doing::Committing).await;
    fx.move_head().await;
    fx.move_head().await;
    assert!(up.step().await.is_err(), "the swap conflicts");
    assert!(up.local().eviction_at_release.is_empty(), "no release yet");
    let pending = up
        .local()
        .store
        .cache_pending()
        .expect("the cut is pending");
    fx.put_row_on_head(pending.state, pending.number, pending.group)
        .await;
    let moved = fx.uploaded().await.head;
    assert_eq!(
        up.figures().eviction,
        Some(true),
        "the first check allowed it"
    );
    let steps = up.run().await.expect("the steps after the conflict");
    assert!(
        matches!(steps[..], [Step::Uploaded { number: 1, .. }]),
        "{steps:?}"
    );
    assert_eq!(up.local().store.cache_base(), Some(base), "{steps:?}");
    assert_eq!(up.figures().bases_advanced, 0, "{steps:?}");
    assert_eq!(up.figures().eviction, Some(false), "{steps:?}");
    assert_eq!(up.local().store.cache_eviction_allowed(), Some(false));
    assert_eq!(
        up.local().eviction_at_release,
        [Some(false)],
        "eviction had stopped when the cut was let go"
    );
    assert!(up.local().store.held_cuts().is_empty(), "the cut is let go");
    assert_eq!(fx.uploaded().await.head, moved, "nothing more committed");
}

/// Head that does not descend from the base (another writer's commit
/// onto it) stops uploads and eviction for the rest of the instance:
/// nothing is committed, the store is told no eviction, and the driver
/// comes to rest.
#[tokio::test]
async fn a_head_that_does_not_descend_from_the_base_stops_uploads_and_eviction() {
    let mut fx = Fixture::cache(34).await;
    let mut store = fx.start();
    fx.write(&mut store, 40, 0x40);
    fx.group(&mut store, 7);
    fx.move_head().await;
    let moved = fx.uploaded().await.head;
    let mut up = fx.driver(store, 8);
    let steps = up.run().await.expect("the check");
    let base = fx.base.expect("a base");
    let [Step::NoDescent {
        number: 1,
        head,
        base: recorded,
        pending: None,
    }] = told(&steps)[..]
    else {
        panic!("{steps:?}");
    };
    assert_eq!((head, recorded), (moved, base), "what disagrees is named");
    assert_eq!(up.doing(), Doing::NoDescent);
    assert_eq!(up.figures().checked, Checked::NoDescent);
    assert_eq!(up.figures().eviction, Some(false));
    assert_eq!(up.local().cache_eviction_allowed(), Some(false));
    assert_eq!(up.step().await, Ok(Step::Idle), "at rest for good");
    assert_eq!(fx.uploaded().await.head, moved, "nothing committed");
    assert_eq!(up.local().held_cuts().len(), 1, "the cut stays held");
}

/// A pending cut the present map cannot record fails the volume and
/// stops the driver before the swap: head is still the base.
#[tokio::test]
async fn a_pending_cut_that_cannot_be_recorded_stops_the_driver_before_the_swap() {
    let mut fx = Fixture::cache(35).await;
    let base = fx.base.expect("a base");
    let mut store = fx.start();
    fx.write(&mut store, 50, 0x50);
    fx.group(&mut store, 7);
    let mut up = fx.driver(store, 8);
    step_until(&mut up, Doing::Committing).await;
    fx.disk.fail_sync_of(PRESENT_NAME);
    let step = up.step().await.expect("a step");
    assert!(
        matches!(step, Step::BaseNotSynced { number: 1, .. }),
        "{step:?}"
    );
    assert_eq!(up.doing(), Doing::Stopped);
    assert_eq!(up.step().await, Ok(Step::Idle));
    assert!(up.local().is_failed());
    assert_eq!(fx.uploaded().await.head, base, "no swap was made");
}

/// A base the present map cannot advance after the swap landed fails
/// the volume and stops the driver with the cut held; the next
/// instance, started once the operator acknowledged the failure, finds
/// head to be the pending cut's commit and advances the base to it
/// before anything else.
#[tokio::test]
async fn a_base_that_cannot_be_advanced_after_the_swap_is_advanced_by_the_next_instance() {
    let mut fx = Fixture::cache(36).await;
    let base = fx.base.expect("a base");
    let mut store = fx.start();
    fx.write(&mut store, 60, 0x60);
    fx.group(&mut store, 7);
    let mut up = fx.driver(store, 8);
    step_until(&mut up, Doing::Committing).await;
    fx.store
        .arm_when(FaultOp::Put, "refs", 0, FaultWhen::After)
        .await;
    assert!(up.step().await.is_err(), "the reply is lost");
    fx.store.disarm().await;
    let landed = fx.assert_uploaded(7, "the swap landed").await;
    // The header's write fails, so that the death leaves the map as it
    // was: the cut pending onto the old base.
    fx.disk.fail_write_of(PRESENT_NAME);
    let step = up.step().await.expect("a step");
    assert!(
        matches!(step, Step::BaseNotSynced { number: 1, .. }),
        "{step:?}"
    );
    assert_eq!(up.doing(), Doing::Stopped);
    assert!(up.local().is_failed());
    assert_eq!(up.local().held_cuts().len(), 1, "the cut stays held");

    fx.died(up);
    fx.disk.clear_faults();
    let store = fx.start_acknowledging(true);
    assert_eq!(store.cache_base(), Some(base), "not advanced");
    assert!(store.cache_pending().is_some(), "the cut still pending");
    // The acknowledged start begins a state of its own: the next cut is
    // of group 8, and its check advances the base first.
    let mut up = fx.driver(store, 8);
    assert_eq!(up.step().await, Ok(Step::Idle), "no cut held");
    fx.write(up.local(), 61, 0x61);
    fx.group(up.local(), 8);
    let steps = up.run().await.expect("the next instance");
    assert!(
        matches!(told(&steps).last(), Some(Step::Uploaded { .. })),
        "{steps:?}"
    );
    let next = fx.assert_uploaded(8, "the next cut").await;
    assert_eq!(up.local().cache_base(), Some(next.head));
    assert_eq!(up.local().cache_pending(), None);
    assert_eq!(
        up.figures().bases_advanced,
        2,
        "to the landed commit at the check, then to the next"
    );
    assert_ne!(next.head, landed.head);
}

/// A clone (M3.2, B4 of the M3 notes' amendments): its volume in object
/// storage has one commit, made from its source's head, of no group and
/// with no row, and the cache volume's base is that commit. Its first
/// cut is not a mismatch for want of a row: it goes up as a delta of the
/// present blocks onto that commit, head then reads the volume through
/// the clone's base (the absent blocks the source's), and the base is
/// advanced to the new commit. The source is not touched.
#[tokio::test]
async fn a_clones_first_cut_goes_up_as_a_delta_onto_its_first_commit() {
    let mut fx = Fixture::clone(37).await;
    let base = fx.base.expect("a base");
    let (source, source_head) = fx.source.expect("a source");
    assert_ne!(fx.vol, source);
    let first = fx.uploaded().await;
    assert_eq!(first.head, base, "the clone's first commit is the base");
    assert_eq!((first.group, first.row, first.parent), (None, None, None));
    let mut store = fx.start();
    assert_eq!(store.cache_base(), Some(base));
    fx.write(&mut store, 70, 0x70);
    fx.write(&mut store, 71, 0x00);
    fx.group(&mut store, 7);
    let mut up = fx.driver(store, 8);
    let steps = up.run().await.expect("the first upload");
    assert!(
        matches!(told(&steps).last(), Some(Step::Uploaded { number: 1, .. })),
        "{steps:?}"
    );
    assert_eq!(up.figures().mismatches, 0, "{steps:?}");
    let uploaded = fx.assert_uploaded(7, "the clone's first cut").await;
    assert_eq!(uploaded.parent, Some(base), "a delta onto the first commit");
    assert_eq!(up.local().cache_base(), Some(uploaded.head));
    assert_eq!(up.local().cache_pending(), None);
    assert_eq!(up.figures().bases_advanced, 1);
    assert_eq!(up.figures().eviction, Some(true));
    let source_now = fx.uploaded_of(source).await;
    assert_eq!(source_now.head, source_head, "the source is not touched");
}
