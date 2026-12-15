//! The bytes PUT, counted by the meter (M4.1,
//! `docs/skyzfs-m4-metrics-plan.md` §1 and §4): the driver on a cut view,
//! the lease's keeper on a lease view and the publishes on a publish
//! view, all three over one meter, each over a store of the test's own
//! that adds up what it was offered ([`Under`]), with no help from the
//! meter.
//!
//! Each attempt of a cut is charged once, by the step that ends it, to
//! the bucket of that step: what the driver's figures count, the meter
//! charges in bytes. The partition holds after every step: every byte
//! offered is committed, resent or lost to a race, in a lost cut, in an
//! abandoned attempt, the lease's, a publish's, or in flight.

mod common;

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use common::*;
use skynbd_refs::ObjectRefStore;
use skynbd_store::meter::Figures;
use skynbd_store::{
    FaultOp, FaultWhen, Meter, MeteredStore, ObjectStore, Precondition, StoreError, View,
};
use skyzfs_local::inplace::{CommittedCut, InPlace, PRESENT_NAME};
use skyzfs_local::sim::SimDisk;
use skyzfs_upload::publish::{Publishing, EXPIRY_DEFAULT};
use skyzfs_upload::{row, Answer, Doing, Driver, EngineRemote, Keeper, LeaseState, Request, Step};

/// What [`Under`] saw: each PUT's key and bytes, in order, and whether
/// it was a race the store made it lose; the bytes of
/// the `put_if`s it made lose their race, and those of the PUTs the
/// store beneath it refused.
#[derive(Debug, Default)]
struct Seen {
    puts: Vec<(String, u64, bool)>,
    raced: u64,
    failed: u64,
}

/// The store beneath a view: it writes down every `put` and `put_if`
/// offered to it, failed or not, and, when armed, makes the next
/// `put_if` of the refs object lose its race (another writer's PUT of
/// the same bytes moves the object's version first), as object storage
/// does under a concurrent writer.
#[derive(Clone)]
struct Under {
    inner: Store,
    seen: Arc<Mutex<Seen>>,
    race: Arc<AtomicBool>,
}

impl Under {
    fn new(inner: Store) -> Self {
        Self {
            inner,
            seen: Arc::default(),
            race: Arc::default(),
        }
    }

    fn note(&self, key: &str, bytes: u64, raced: bool) {
        let mut seen = self.seen.lock().expect("seen");
        seen.puts.push((key.to_string(), bytes, raced));
        if raced {
            seen.raced += bytes;
        }
    }

    /// Every byte offered.
    fn offered(&self) -> u64 {
        let seen = self.seen.lock().expect("seen");
        seen.puts.iter().map(|(_, bytes, _)| bytes).sum()
    }

    /// The bytes offered at a key that was offered again later, from the
    /// `from`th PUT on, the races lost aside.
    fn repeated_since(&self, from: usize) -> u64 {
        let seen = self.seen.lock().expect("seen");
        let mut last: BTreeMap<&str, u64> = BTreeMap::new();
        let mut repeated = 0;
        for (key, bytes, _) in seen.puts[from..].iter().filter(|put| !put.2) {
            if let Some(earlier) = last.insert(key, *bytes) {
                repeated += earlier;
            }
        }
        repeated
    }

    fn puts(&self) -> usize {
        self.seen.lock().expect("seen").puts.len()
    }

    fn raced(&self) -> u64 {
        self.seen.lock().expect("seen").raced
    }

    fn failed(&self) -> u64 {
        self.seen.lock().expect("seen").failed
    }

    /// `bytes` refused where `result` is an error.
    fn refused<T>(&self, bytes: u64, result: &Result<T, StoreError>) {
        if result.is_err() {
            self.seen.lock().expect("seen").failed += bytes;
        }
    }

    /// The bytes offered, by the test's own reading of each key's kind:
    /// segment, node, commit, refs, other.
    fn by_kind(&self) -> [u64; 5] {
        let seen = self.seen.lock().expect("seen");
        let mut kinds = [0; 5];
        for (key, bytes, _) in &seen.puts {
            let at = if key.contains("/seg/") {
                0
            } else if key.contains("/node/") {
                1
            } else if key.contains("/commit/") {
                2
            } else if key.ends_with("/refs") {
                3
            } else {
                4
            };
            kinds[at] += bytes;
        }
        kinds
    }
}

#[async_trait::async_trait]
impl ObjectStore for Under {
    async fn put(&self, key: &str, data: Bytes) -> Result<(), StoreError> {
        let bytes = data.len() as u64;
        self.note(key, bytes, false);
        let result = self.inner.put(key, data).await;
        self.refused(bytes, &result);
        result
    }
    async fn get(&self, key: &str, range: Option<Range<u64>>) -> Result<Bytes, StoreError> {
        self.inner.get(key, range).await
    }
    async fn exists(&self, key: &str) -> Result<bool, StoreError> {
        self.inner.exists(key).await
    }
    async fn list(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        self.inner.list(prefix).await
    }
    async fn delete(&self, key: &str) -> Result<(), StoreError> {
        self.inner.delete(key).await
    }
    async fn list_with_mtime(
        &self,
        prefix: &str,
    ) -> Result<Vec<(String, Option<u64>)>, StoreError> {
        self.inner.list_with_mtime(prefix).await
    }
    async fn get_versioned(&self, key: &str) -> Result<(Bytes, String), StoreError> {
        self.inner.get_versioned(key).await
    }
    async fn put_if(
        &self,
        key: &str,
        data: Bytes,
        pre: Precondition,
    ) -> Result<String, StoreError> {
        let bytes = data.len() as u64;
        if key.ends_with("/refs") && self.race.swap(false, Ordering::SeqCst) {
            let theirs = self.inner.get(key, None).await?;
            self.inner.put(key, theirs).await?;
            self.note(key, bytes, true);
            return self.inner.put_if(key, data, pre).await;
        }
        self.note(key, bytes, false);
        let result = self.inner.put_if(key, data, pre).await;
        self.refused(bytes, &result);
        result
    }
}

type MStore = MeteredStore<Under>;
type MRefs = Arc<ObjectRefStore<MStore>>;
type MRemote = EngineRemote<MStore, MRefs>;
type MUp = Driver<InPlace<SimDisk>, MRemote>;

/// One meter and its three views over the fixture's object storage, as
/// the daemon's `connect_views` builds them.
struct Views {
    meter: Arc<Meter>,
    cut: Under,
    lease: Under,
    publish: Under,
}

/// Where an attempt's bytes went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bucket {
    Committed,
    LostCut,
    Abandoned,
}

/// The counters and the cut view's PUTs at one instant.
#[derive(Debug, Clone, Copy)]
struct Mark {
    figures: Figures,
    puts: usize,
    offered: u64,
    raced: u64,
}

impl Views {
    fn new(fx: &Fixture) -> Self {
        Self {
            meter: Meter::new(skynbd_engine::keys::kind_of),
            cut: Under::new(fx.store.clone()),
            lease: Under::new(fx.store.clone()),
            publish: Under::new(fx.store.clone()),
        }
    }

    /// Object storage as the driver reaches it: the engine and its refs
    /// on the cut view, the publishes on the publish view.
    fn remote(&self, fx: &Fixture) -> MRemote {
        let cut = self.meter.view(self.cut.clone(), View::Cut);
        let refs = Arc::new(ObjectRefStore::new(cut.clone()));
        let publish = self.meter.view(self.publish.clone(), View::Publish);
        let publish_refs = Arc::new(ObjectRefStore::new(publish.clone()));
        EngineRemote::new(cut, refs, fx.vol, cfg()).publishing_through(publish, publish_refs)
    }

    /// A driver of `store` on the views, slices of `blocks` blocks,
    /// charging the meter's ledger.
    fn driver(&self, fx: &Fixture, store: InPlace<SimDisk>, blocks: usize) -> MUp {
        Driver::with_slices(store, self.remote(fx), blocks).with_meter(Arc::clone(&self.meter))
    }

    /// The lease's keeper on the lease view.
    fn keeper(&self, fx: &Fixture) -> Keeper<MRefs> {
        let lease = self.meter.view(self.lease.clone(), View::Lease);
        Keeper::new(
            Arc::new(ObjectRefStore::new(lease)),
            fx.vol,
            "node-a",
            30_000,
        )
    }

    fn mark(&self) -> Mark {
        Mark {
            figures: self.meter.figures(),
            puts: self.cut.puts(),
            offered: self.cut.offered(),
            raced: self.cut.raced(),
        }
    }

    /// The partition, and each view's part of it against what its store
    /// was offered.
    fn assert_partition(&self, case: &str) {
        let f = self.meter.figures();
        assert_eq!(f.put_total(), f.partitioned(), "{case}: the partition");
        assert_eq!(
            self.cut.offered(),
            f.cut_bytes() + f.in_flight,
            "{case}: the cut view's bytes"
        );
        assert_eq!(
            self.lease.offered(),
            f.not_a_cut_lease,
            "{case}: the lease's"
        );
        assert_eq!(
            self.publish.offered(),
            f.not_a_cut_publish,
            "{case}: the publishes'"
        );
        let mut kinds = self.cut.by_kind();
        for (kind, (lease, publish)) in kinds
            .iter_mut()
            .zip(self.lease.by_kind().into_iter().zip(self.publish.by_kind()))
        {
            *kind += lease + publish;
        }
        assert_eq!(f.put_bytes, kinds, "{case}: by kind");
    }

    /// The step after `before` ended an attempt as `bucket`: nothing is in
    /// flight, the partition holds, every byte the cut view was offered
    /// since `before` went to `bucket` but those offered again at a key
    /// of the attempt and the races lost, which went to `lost_resent`,
    /// and no other bucket moved. The bytes charged to `bucket`.
    fn closed(&self, before: &Mark, bucket: Bucket, case: &str) -> u64 {
        let f = self.meter.figures();
        let b = before.figures;
        assert_eq!(f.in_flight, 0, "{case}: in flight");
        self.assert_partition(case);
        let resent = self.cut.repeated_since(before.puts) + self.cut.raced() - before.raced;
        assert_eq!(
            f.lost_resent - b.lost_resent,
            resent,
            "{case}: the earlier copies and the races"
        );
        let attempt = self.cut.offered() - before.offered;
        let moved = [
            (Bucket::Committed, f.committed_total() - b.committed_total()),
            (Bucket::LostCut, f.lost_cut - b.lost_cut),
            (Bucket::Abandoned, f.abandoned - b.abandoned),
        ];
        let mut charged = 0;
        for (to, bytes) in moved {
            if to == bucket {
                assert_eq!(bytes, attempt - resent, "{case}: charged to {to:?}");
                charged = bytes;
            } else {
                assert_eq!(bytes, 0, "{case}: nothing to {to:?}");
            }
        }
        charged
    }
}

/// Step `up`'s cut until its next step does `doing`, within a hundred
/// steps (a publish due waits),
/// checking after each that no attempt was closed while under way: the
/// partition holds, and nothing left the ledger.
async fn step_until(views: &Views, up: &mut MUp, doing: Doing) {
    for _ in 0..100 {
        if up.doing() == doing {
            return;
        }
        let before = views.meter.figures();
        let step = up.step_cut().await.expect("a step");
        assert_ne!(step, Step::Idle, "at rest before {doing:?}");
        views.assert_partition("under way");
        let after = views.meter.figures();
        assert_eq!(
            after.cut_bytes(),
            before.cut_bytes(),
            "{step:?} closed nothing"
        );
    }
    panic!("{doing:?} not reached in a hundred steps");
}

/// The driver's counts, as the status file shows them, that a step can
/// move.
fn counts(up: &MUp) -> [u64; 7] {
    let f = up.figures();
    [
        f.uploaded,
        f.not_held,
        f.kept,
        f.lost,
        f.gave_up,
        f.mismatches,
        f.found_committed,
    ]
}

/// The counts `step` moves by one each: uploaded, not held, kept, lost,
/// given up, mismatches, found committed.
fn moved(before: [u64; 7], after: [u64; 7]) -> [u64; 7] {
    std::array::from_fn(|i| after[i] - before[i])
}

/// Test 3 of the plan (B2): one attempt ended by each step that ends
/// one, charged to the bucket the step's own count says, the bytes equal
/// to what the cut view was offered for the attempt, nothing left in
/// flight, the partition whole after each. `Uploaded`, `UploadedNotHeld`
/// and `Kept` are committed with their counts; `Lost` (a failed sync of
/// the copies, and the bound) and `GaveUp` are `lost_cut` with theirs;
/// `Mismatch` is abandoned, 0 bytes, counted as a mismatch.
///
/// Plants: `Lost` charged to abandoned (a bound or read failure); the
/// ledger closed at each step (by time) rather than by the step that
/// ends the attempt; the commit's landing not recorded (`last_cut` not
/// set). The earlier copy charged to committed is
/// [`a_cut_that_commits_charges_its_resends_and_its_race_to_lost_resent`]'s.
#[tokio::test]
async fn each_step_that_ends_an_attempt_charges_its_own_bucket() {
    quiet_deaths();
    // Uploaded.
    let mut fx = Fixture::new(401).await;
    let views = Views::new(&fx);
    let mut store = fx.start();
    fx.write(&mut store, 20, 0x20);
    fx.group(&mut store, 7);
    let mut up = views.driver(&fx, store, 16);
    let before = views.mark();
    let counted = counts(&up);
    step_until(&views, &mut up, Doing::Committing).await;
    assert!(views.meter.figures().in_flight > 0, "the cut's PUTs open");
    let step = up.step().await.expect("the commit");
    assert!(matches!(step, Step::Uploaded { number: 1, .. }), "{step:?}");
    assert_eq!(moved(counted, counts(&up)), [1, 0, 0, 0, 0, 0, 0]);
    let bytes = views.closed(&before, Bucket::Committed, "uploaded");
    assert!(bytes > 0, "uploaded: the cut's bytes");
    let f = views.meter.figures();
    assert_eq!(f.lost_resent, 0, "uploaded: nothing offered twice");
    assert_eq!((f.last_cut, f.last_cut_bytes), (1, f.committed), "last cut");
    fx.assert_uploaded(7, "uploaded").await;

    // Mismatch: another writer's row; the attempt PUT nothing.
    fx.write(up.local(), 21, 0x21);
    fx.group(up.local(), 8);
    let theirs = row::encode(
        &CommittedCut {
            state: *b"another writer's",
            number: 9,
            group: 0,
        },
        &[0xab; 32],
    );
    fx.put_row(theirs).await;
    let before = views.mark();
    let counted = counts(&up);
    let step = up.step().await.expect("the check");
    assert!(matches!(step, Step::Mismatch { .. }), "{step:?}");
    assert_eq!(moved(counted, counts(&up)), [0, 0, 0, 0, 0, 1, 0]);
    assert_eq!(
        views.closed(&before, Bucket::Abandoned, "mismatch"),
        0,
        "mismatch: nothing of an attempt PUT before its check"
    );

    // Lost: a failed sync of the copies.
    let mut fx = Fixture::new(402).await;
    let views = Views::new(&fx);
    let mut store = fx.start();
    fx.write(&mut store, 20, 0x20);
    fx.group(&mut store, 7);
    let mut up = views.driver(&fx, store, 64);
    let before = views.mark();
    assert!(matches!(up.step().await, Ok(Step::Began { number: 1, .. })));
    fx.write(up.local(), 20, 0x21);
    fx.group(up.local(), 8);
    step_until(&views, &mut up, Doing::Syncing).await;
    fx.disk.fail_sync_of("copies.img");
    let counted = counts(&up);
    let step = up.step().await.expect("the sync");
    assert!(matches!(step, Step::Lost { number: 1, .. }), "{step:?}");
    assert_eq!(moved(counted, counts(&up)), [0, 0, 0, 1, 0, 0, 0]);
    assert!(views.closed(&before, Bucket::LostCut, "lost at the sync") > 0);
    // Its heir goes up whole: committed.
    fx.disk.clear_faults();
    let before = views.mark();
    let steps = up.run().await.expect("the heir");
    assert!(
        matches!(steps.last(), Some(Step::Uploaded { number: 2, .. })),
        "{steps:?}"
    );
    assert!(views.closed(&before, Bucket::Committed, "the heir") > 0);

    // Lost: the bound took the cut between two slices.
    let mut fx = Fixture::new(403).await;
    let views = Views::new(&fx);
    let mut store = fx.start();
    for block in 0..32 {
        fx.write(&mut store, block, 0x40 | block as u8);
    }
    fx.group(&mut store, 7);
    let mut up = views.driver(&fx, store, 8);
    let before = views.mark();
    assert!(matches!(up.step().await, Ok(Step::Began { number: 1, .. })));
    assert!(matches!(up.step().await, Ok(Step::Read { .. })));
    assert!(matches!(up.step().await, Ok(Step::Read { .. })));
    assert!(views.meter.figures().in_flight > 0, "slices PUT");
    for block in 0..(BOUND / BLOCK) + 8 {
        fx.write(up.local(), 100 + block, 0x55);
    }
    fx.group(up.local(), 8);
    let counted = counts(&up);
    let step = up.step().await.expect("the next slice");
    assert!(matches!(step, Step::Lost { number: 1, .. }), "{step:?}");
    assert_eq!(moved(counted, counts(&up)), [0, 0, 0, 1, 0, 0, 0]);
    assert!(views.closed(&before, Bucket::LostCut, "lost at the bound") > 0);

    // GaveUp: the row moved before the commit.
    let mut fx = Fixture::new(404).await;
    let views = Views::new(&fx);
    let mut store = fx.start();
    fx.group(&mut store, 7);
    let mut up = views.driver(&fx, store, 64);
    let before = views.mark();
    step_until(&views, &mut up, Doing::Committing).await;
    let theirs = row::encode(
        &CommittedCut {
            state: *b"another writer's",
            number: 9,
            group: 0,
        },
        &[0xab; 32],
    );
    fx.put_row(theirs).await;
    assert!(up.step().await.is_err(), "the commit fails on the row");
    views.assert_partition("the commit failed");
    let counted = counts(&up);
    assert_eq!(up.step().await, Ok(Step::GaveUp { number: 1 }));
    assert_eq!(moved(counted, counts(&up)), [0, 0, 0, 0, 1, 0, 0]);
    assert!(views.closed(&before, Bucket::LostCut, "given up") > 0);

    // UploadedNotHeld: the commit's reply lost, then the bound takes the
    // cut before it is let go.
    let mut fx = Fixture::new(405).await;
    let views = Views::new(&fx);
    let mut store = fx.start();
    fx.group(&mut store, 7);
    let mut up = views.driver(&fx, store, 64);
    up.run().await.expect("cut 1");
    for block in 0..OVER {
        fx.write(up.local(), 100 + block, 0x22);
    }
    fx.group(up.local(), 8);
    let before = views.mark();
    step_until(&views, &mut up, Doing::Committing).await;
    fx.store
        .arm_when(FaultOp::Put, "refs", 0, FaultWhen::After)
        .await;
    assert!(
        up.step().await.is_err(),
        "the reply to cut 2's swap is lost"
    );
    fx.store.disarm().await;
    for block in 0..OVER {
        fx.write(up.local(), 100 + block, 0x33);
    }
    fx.group(up.local(), 9);
    let counted = counts(&up);
    assert_eq!(
        up.step().await,
        Ok(Step::UploadedNotHeld {
            number: 2,
            named: true
        })
    );
    assert_eq!(moved(counted, counts(&up)), [1, 1, 0, 0, 0, 0, 0]);
    assert!(views.closed(&before, Bucket::Committed, "not held") > 0);
    assert_eq!(views.meter.figures().last_cut, 2, "not held: the last cut");

    // Kept: the intent map's write fails at the release.
    let mut fx = Fixture::new(406).await;
    let views = Views::new(&fx);
    let mut store = fx.start();
    fx.group(&mut store, 7);
    let mut up = views.driver(&fx, store, 64);
    let before = views.mark();
    step_until(&views, &mut up, Doing::Committing).await;
    fx.disk.fail_write_of("intent.map");
    let counted = counts(&up);
    assert_eq!(up.step().await, Ok(Step::Kept { number: 1 }));
    assert_eq!(moved(counted, counts(&up)), [1, 0, 1, 0, 0, 0, 0]);
    assert!(views.closed(&before, Bucket::Committed, "kept") > 0);
    assert_eq!(views.meter.figures().last_cut, 1, "kept: the last cut");
}

/// `BaseNotSynced` ends an attempt with no count of its own before the
/// swap, and after `uploaded` where the swap landed: its bytes go to
/// `lost_cut` before the swap and to committed after it, by whether the
/// attempt's own commit landed. The one step whose bucket no status
/// count matches: before the swap the counts do not move and the bytes
/// are `lost_cut`'s.
///
/// Plants: `BaseNotSynced` left unmapped (the ledger stays in flight);
/// `BaseNotSynced` charged to `lost_cut` whatever landed; the commit's
/// landing not recorded.
#[tokio::test]
async fn base_not_synced_is_charged_by_whether_its_commit_landed() {
    quiet_deaths();
    // Before the swap: the present map cannot record the pending cut.
    let mut fx = Fixture::cache(407).await;
    let views = Views::new(&fx);
    let mut store = fx.start();
    fx.write(&mut store, 50, 0x50);
    fx.group(&mut store, 7);
    let mut up = views.driver(&fx, store, 8);
    let before = views.mark();
    step_until(&views, &mut up, Doing::Committing).await;
    fx.disk.fail_sync_of(PRESENT_NAME);
    let counted = counts(&up);
    let step = up.step().await.expect("a step");
    assert!(
        matches!(
            step,
            Step::BaseNotSynced {
                number: Some(1),
                ..
            }
        ),
        "{step:?}"
    );
    assert_eq!(
        moved(counted, counts(&up)),
        [0; 7],
        "before the swap: no status count moves (the exception)"
    );
    assert!(views.closed(&before, Bucket::LostCut, "before the swap") > 0);
    assert_eq!(views.meter.figures().last_cut, 0);

    // After the swap: the base cannot be advanced to the landed commit.
    let mut fx = Fixture::cache(408).await;
    let views = Views::new(&fx);
    let mut store = fx.start();
    fx.write(&mut store, 60, 0x60);
    fx.group(&mut store, 7);
    let mut up = views.driver(&fx, store, 8);
    let before = views.mark();
    step_until(&views, &mut up, Doing::Committing).await;
    fx.store
        .arm_when(FaultOp::Put, "refs", 0, FaultWhen::After)
        .await;
    assert!(up.step().await.is_err(), "the reply is lost");
    fx.store.disarm().await;
    fx.disk.fail_write_of(PRESENT_NAME);
    let counted = counts(&up);
    let step = up.step().await.expect("a step");
    assert!(
        matches!(
            step,
            Step::BaseNotSynced {
                number: Some(1),
                ..
            }
        ),
        "{step:?}"
    );
    assert_eq!(moved(counted, counts(&up)), [1, 0, 0, 0, 0, 0, 0]);
    assert!(views.closed(&before, Bucket::Committed, "after the swap") > 0);
    assert_eq!(views.meter.figures().last_cut, 1);
}

/// A segment PUT three times (two failed) and a `put_if` of the refs
/// object that lost its race, in a cut that commits: the two earlier
/// copies and the race are `lost_resent`, the last copy and the rest
/// committed, once each.
///
/// Plants: the earlier copy charged to committed; the race charged to
/// committed.
#[tokio::test]
async fn a_cut_that_commits_charges_its_resends_and_its_race_to_lost_resent() {
    let mut fx = Fixture::new(409).await;
    let views = Views::new(&fx);
    let mut store = fx.start();
    for block in 0..BLOCKS {
        fx.write(&mut store, block, (block as u8) | 1);
    }
    fx.group(&mut store, 7);
    let mut up = views.driver(&fx, store, 16);
    let before = views.mark();
    assert!(matches!(up.step().await, Ok(Step::Began { .. })));
    assert!(matches!(up.step().await, Ok(Step::Read { .. })));
    fx.store
        .arm_when(FaultOp::Put, "/seg/", 0, FaultWhen::Before)
        .await;
    assert!(up.step().await.is_err(), "the slice's PUT fails");
    assert!(up.step().await.is_err(), "and the PUT made again first");
    fx.store.disarm().await;
    views.assert_partition("after the failed PUTs");
    views.cut.race.store(true, Ordering::SeqCst);
    let steps = up.run().await.expect("the upload goes on");
    assert!(
        matches!(steps.last(), Some(Step::Uploaded { number: 1, .. })),
        "{steps:?}"
    );
    assert!(!views.cut.race.load(Ordering::SeqCst), "the race was run");
    let raced = views.cut.raced();
    assert!(raced > 0, "a put_if lost its race");
    let repeated = views.cut.repeated_since(before.puts);
    assert!(repeated > 0, "a segment offered again");
    views.closed(&before, Bucket::Committed, "resent and raced");
    assert_eq!(views.meter.figures().lost_resent, repeated + raced);
    fx.assert_uploaded(7, "resent and raced").await;
}

/// Test 2 of the plan (B1): a lease renewal and a publish's transaction
/// made while a cut's PUTs are open go to their own buckets and never to
/// the cut's; between cuts they still land in theirs. The cut's ledger
/// holds only the cut view's PUTs.
///
/// Plant: the ledger by time window (a renewal or a publish inside a
/// cut charged to the cut).
#[tokio::test]
async fn a_renewal_and_a_publish_inside_a_cut_are_not_the_cuts() {
    const ATTACHMENT: [u8; 16] = *b"the attachment..";
    let mut fx = Fixture::new(410).await;
    let views = Views::new(&fx);
    let mut keeper = views.keeper(&fx);
    assert!(matches!(keeper.keep().await, LeaseState::Held { .. }));
    let lease = views.meter.figures().not_a_cut_lease;
    assert!(lease > 0, "the lease taken between cuts is the lease's");
    views.assert_partition("the lease taken");

    let mut store = fx.start();
    fx.write(&mut store, 100, 0x51);
    fx.group(&mut store, 51);
    let mut up = views.driver(&fx, store, 8);
    let state = up.local().cut_state_id().expect("a cut state");
    *up.publishing() = Publishing::new(Some(ATTACHMENT), Some(state));
    up.run().await.expect("cut 1");
    let after = up.local().cuts().count;
    let asked = Request {
        name: "t".into(),
        attachment: ATTACHMENT,
        state,
        after,
        group: 51,
        manifest: b"the ZFS manifest of pool@t".to_vec(),
        expiry: EXPIRY_DEFAULT,
    };
    assert_eq!(up.publishing().ask(asked), Answer::Accepted);
    assert_eq!(
        up.step_publish().await,
        Ok(Step::PublishLooked { name: "t".into() })
    );
    // Cut 2 carries the publish.
    fx.write(up.local(), 101, 0x52);
    fx.group(up.local(), 52);
    loop {
        let step = up.step_cut().await.expect("cut 2");
        if matches!(step, Step::Uploaded { .. }) {
            break;
        }
    }
    assert!(up.publish_due(), "the publish waits for its transaction");

    // Cut 3's PUTs are open when the renewal and the publish come.
    for block in 0..40 {
        fx.write(up.local(), 120 + block, 0x53);
    }
    fx.group(up.local(), 53);
    let before = views.mark();
    step_until(&views, &mut up, Doing::Committing).await;
    let open = views.meter.figures().in_flight;
    assert!(open > 0, "cut 3's PUTs are open");
    let published = views.publish.offered();
    let step = up.step_publish().await.expect("the publish");
    assert!(
        matches!(step, Step::Published { number: 2, .. }),
        "{step:?}"
    );
    assert!(matches!(keeper.keep().await, LeaseState::Held { .. }));
    let f = views.meter.figures();
    assert_eq!(f.in_flight, open, "nothing of theirs in cut 3's ledger");
    assert!(f.not_a_cut_lease > lease, "the renewal is the lease's");
    assert!(
        f.not_a_cut_publish > published,
        "the transaction is the publish's"
    );
    views.assert_partition("inside cut 3");
    let steps = up.run().await.expect("cut 3");
    assert!(
        matches!(steps.last(), Some(Step::Uploaded { number: 3, .. })),
        "{steps:?}"
    );
    views.closed(&before, Bucket::Committed, "cut 3");

    // Between cuts: still theirs.
    let f = views.meter.figures();
    assert!(matches!(keeper.keep().await, LeaseState::Held { .. }));
    let now = views.meter.figures();
    assert!(now.not_a_cut_lease > f.not_a_cut_lease);
    assert_eq!(now.cut_bytes(), f.cut_bytes(), "a renewal between cuts");
    assert_eq!(now.in_flight, 0);
    views.assert_partition("between cuts");
}

/// Test 4 of the plan: on one run with a segment PUT again, a lost cut,
/// a mismatch, renewals and a publish, every counter equals what the
/// stores beneath the views were offered, added up with no help from the
/// meter: by kind over every view, the cut view's against the cut
/// buckets, the lease's and the publishes' against theirs, and the
/// earlier copies against the keys offered again.
///
/// Plants: a kind told by the key's length; a PUT that failed not
/// counted.
#[tokio::test]
async fn the_counters_equal_an_independent_count() {
    const ATTACHMENT: [u8; 16] = *b"the attachment..";
    let mut fx = Fixture::new(411).await;
    let views = Views::new(&fx);
    let mut keeper = views.keeper(&fx);
    assert!(matches!(keeper.keep().await, LeaseState::Held { .. }));
    let mut store = fx.start();
    for block in 0..BLOCKS {
        fx.write(&mut store, block, (block as u8) | 1);
    }
    fx.group(&mut store, 7);
    let mut up = views.driver(&fx, store, 16);
    let state = up.local().cut_state_id().expect("a cut state");
    *up.publishing() = Publishing::new(Some(ATTACHMENT), Some(state));
    // Cut 1, a segment PUT again.
    assert!(matches!(up.step().await, Ok(Step::Began { .. })));
    assert!(matches!(up.step().await, Ok(Step::Read { .. })));
    fx.store
        .arm_when(FaultOp::Put, "/seg/", 0, FaultWhen::Before)
        .await;
    assert!(up.step().await.is_err(), "the slice's PUT fails");
    fx.store.disarm().await;
    assert!(matches!(keeper.keep().await, LeaseState::Held { .. }));
    up.run().await.expect("cut 1");
    // A publish on cut 2.
    let after = up.local().cuts().count;
    let asked = Request {
        name: "t".into(),
        attachment: ATTACHMENT,
        state,
        after,
        group: 7,
        manifest: b"the ZFS manifest of pool@t".to_vec(),
        expiry: EXPIRY_DEFAULT,
    };
    assert_eq!(up.publishing().ask(asked), Answer::Accepted);
    fx.write(up.local(), 30, 0x30);
    fx.group(up.local(), 8);
    let steps = up.run().await.expect("cut 2 and its publish");
    assert!(
        steps
            .iter()
            .any(|step| matches!(step, Step::Published { number: 2, .. })),
        "{steps:?}"
    );
    // A lost cut: a failed sync of the copies.
    fx.write(up.local(), 31, 0x31);
    fx.group(up.local(), 9);
    assert!(matches!(up.step().await, Ok(Step::Began { number: 3, .. })));
    fx.write(up.local(), 31, 0x32);
    fx.group(up.local(), 10);
    step_until(&views, &mut up, Doing::Syncing).await;
    fx.disk.fail_sync_of("copies.img");
    assert!(matches!(up.step().await, Ok(Step::Lost { number: 3, .. })));
    fx.disk.clear_faults();
    up.run().await.expect("its heir");
    // A mismatch.
    fx.write(up.local(), 32, 0x33);
    fx.group(up.local(), 11);
    fx.put_row_on_head(*b"another writer's", 9, 11).await;
    let steps = up.run().await.expect("the mismatch and the whole cut");
    assert!(
        matches!(steps.first(), Some(Step::Mismatch { .. })),
        "{steps:?}"
    );
    assert!(matches!(keeper.keep().await, LeaseState::Held { .. }));

    let f = views.meter.figures();
    assert_eq!(f.in_flight, 0, "at rest");
    views.assert_partition("the run");
    assert_eq!(
        f.put_total(),
        views.cut.offered() + views.lease.offered() + views.publish.offered()
    );
    assert!(views.cut.failed() > 0, "a PUT refused");
    assert_eq!(
        f.lost_resent,
        views.cut.failed(),
        "the resends: each refused PUT was made again"
    );
    let figures = up.figures();
    assert_eq!((figures.lost, figures.mismatches), (1, 1));
    assert!(f.lost_cut > 0 && f.not_a_cut_publish > 0 && f.not_a_cut_lease > 0);
    assert_eq!(f.abandoned, 0, "the mismatch's tripwire");
}
