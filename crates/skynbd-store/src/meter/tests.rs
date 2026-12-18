use super::*;
use crate::{conformance, FaultOp, FaultStore, MemoryStore};

/// A classifier for these tests, by the engine's names. The table over
/// the engine's own key functions and `refs_key` is
/// `skynbd_engine::keys`'s test.
fn kind(key: &str) -> KeyKind {
    if key.contains("/seg/") {
        KeyKind::Segment
    } else if key.contains("/node/") {
        KeyKind::Node
    } else if key.contains("/commit/") {
        KeyKind::Commit
    } else if key.ends_with("/refs") {
        KeyKind::Refs
    } else {
        KeyKind::Other
    }
}

fn bytes(n: usize) -> Bytes {
    Bytes::from(vec![7u8; n])
}

/// The partition holds in `f`: every byte offered is in one bucket.
fn partitioned(f: &Figures) {
    assert_eq!(f.put_total(), f.partitioned(), "{f:?}");
}

/// Through every view, the store answers as the store beneath it: the
/// conformance cases, the conditional ones (`put_if`, `get_versioned`)
/// included, pass through the wrapper.
///
/// Plant: `put_if` (or `get_versioned`) not delegated, the trait's
/// default left in place: the conditional cases fail with `Unsupported`.
#[tokio::test]
async fn the_conformance_cases_pass_through_every_view() {
    for view in [View::Cut, View::Lease, View::Publish] {
        let meter = Meter::new(kind);
        let store = meter.view(MemoryStore::new(), view);
        conformance::exercise_object_store(&store).await;
        conformance::exercise_conditional_store(&store).await;
        // M4.4: the sizes of the store beneath, not the default's none.
        conformance::exercise_list_sized(&store, true).await;
        partitioned(&meter.figures());
    }
}

/// `list_with_mtime` is delegated: the mtime of the store beneath, not
/// the trait's default `None`.
///
/// Plant: `list_with_mtime` not delegated: the mtime reads `None`.
#[tokio::test]
async fn list_with_mtime_keeps_the_mtime() {
    let meter = Meter::new(kind);
    let store = meter.view(MemoryStore::new(), View::Cut);
    store.put("v/seg/a", bytes(3)).await.expect("put");
    let listed = store.list_with_mtime("v/").await.expect("list");
    assert_eq!(listed.len(), 1);
    assert!(listed[0].1.is_some(), "{listed:?}");
}

/// A key's kind is told by its name, never by its size: a large refs
/// object, a small segment and a node of a segment's size each land in
/// their own kind.
///
/// Plant: the kind told by the length (a large object taken for a
/// segment): the refs bytes land in `segment`.
#[tokio::test]
async fn the_kind_is_the_keys() {
    let meter = Meter::new(kind);
    let store = meter.view(MemoryStore::new(), View::Cut);
    store.put("v/seg/a", bytes(10)).await.expect("put");
    store.put("v/node/b", bytes(8 << 20)).await.expect("put");
    store.put("v/commit/c", bytes(300)).await.expect("put");
    store
        .put_if("v/refs", bytes(1 << 20), Precondition::IfNoneMatch)
        .await
        .expect("put_if");
    store.put("v/sb/0", bytes(5)).await.expect("put");
    let f = meter.figures();
    assert_eq!(f.put_bytes, [10, 8 << 20, 300, 1 << 20, 5]);
    partitioned(&f);
}

/// A PUT that fails is counted with its offered bytes; reads, lists,
/// deletes and `exists` count nothing.
///
/// Plants: the bytes counted only on success; a GET counted.
#[tokio::test]
async fn a_failed_put_counts_and_a_read_does_not() {
    let meter = Meter::new(kind);
    let faults = FaultStore::new(MemoryStore::new());
    let store = meter.view(faults.clone(), View::Cut);
    store.put("v/seg/a", bytes(100)).await.expect("put");
    faults.arm(FaultOp::Put, "", 0).await;
    assert!(store.put("v/seg/b", bytes(40)).await.is_err());
    assert!(store
        .put_if("v/refs", bytes(9), Precondition::IfNoneMatch)
        .await
        .is_err());
    faults.disarm().await;
    let before = meter.figures();
    assert_eq!(before.put_bytes, [140, 0, 0, 9, 0]);
    store.get("v/seg/a", None).await.expect("get");
    store.get("v/seg/a", Some(0..10)).await.expect("range");
    store.exists("v/seg/a").await.expect("exists");
    store.list("v/").await.expect("list");
    store.list_with_mtime("v/").await.expect("list");
    let _ = store.get_versioned("v/seg/a").await;
    store.delete("v/seg/a").await.expect("delete");
    assert_eq!(meter.figures(), before);
    partitioned(&before);
}

/// The ledger of an attempt: a key PUT again charges its earlier copy to
/// `lost_resent` and its last to the outcome, a `put_if` that lost its
/// race is `lost_resent` even in a committed cut, and the ledger is
/// empty after the close, whatever the outcome.
///
/// Plants: every copy charged to the outcome (the earlier copy in
/// `committed`); a lost race left out of `lost_resent` (charged to the
/// outcome as the key's last copy); the ledger not emptied at the close.
#[tokio::test]
async fn a_ledger_charges_repeats_and_races_to_lost_resent() {
    let meter = Meter::new(kind);
    let store = meter.view(MemoryStore::new(), View::Cut);
    store.put("v/seg/a", bytes(100)).await.expect("put");
    // The uploader's re-step PUTs it again.
    store.put("v/seg/a", bytes(100)).await.expect("put again");
    store.put("v/node/n", bytes(30)).await.expect("put");
    store
        .put_if("v/refs", bytes(50), Precondition::IfNoneMatch)
        .await
        .expect("the row");
    // Another writer got there first: the race is lost.
    let lost = store
        .put_if("v/refs", bytes(51), Precondition::IfNoneMatch)
        .await;
    assert!(matches!(lost, Err(StoreError::PreconditionFailed(_))));
    let open = meter.figures();
    assert_eq!(open.in_flight, 331);
    partitioned(&open);
    meter.close(Outcome::Committed { cut: Some(4) });
    let f = meter.figures();
    assert_eq!(f.in_flight, 0);
    assert_eq!(f.committed, [100, 30, 0, 50, 0]);
    assert_eq!(f.lost_resent, 100 + 51);
    assert_eq!((f.lost_cut, f.abandoned), (0, 0));
    assert_eq!((f.last_cut, f.last_cut_bytes), (4, [100, 30, 0, 50, 0]));
    partitioned(&f);

    // The next attempt ends before its commit: its last copies are
    // `lost_cut`, and the last cut stays.
    store.put("v/seg/b", bytes(20)).await.expect("put");
    store.put("v/seg/b", bytes(20)).await.expect("put again");
    store.put("v/commit/c", bytes(7)).await.expect("put");
    meter.close(Outcome::LostCut);
    let f = meter.figures();
    assert_eq!(f.in_flight, 0);
    assert_eq!(f.lost_cut, 27);
    assert_eq!(f.lost_resent, 151 + 20);
    assert_eq!(f.committed, [100, 30, 0, 50, 0]);
    assert_eq!(f.last_cut, 4);
    partitioned(&f);

    // A mismatch: whatever was open is abandoned (0 in the driver).
    store.put("v/seg/c", bytes(3)).await.expect("put");
    meter.close(Outcome::Abandoned);
    let f = meter.figures();
    assert_eq!((f.abandoned, f.in_flight), (3, 0));
    partitioned(&f);

    // A cut found committed: committed, not the last cut.
    meter.close(Outcome::Committed { cut: None });
    assert_eq!(meter.figures().last_cut, 4);
}

/// The lease's and the publishes' PUTs are counted in their own
/// buckets, never in the open ledger, whenever they fall: here between
/// two PUTs of a cut's attempt.
///
/// Plant: every view charged to the open ledger (attribution by time):
/// the renewal's bytes land in `committed`.
#[tokio::test]
async fn the_lease_and_the_publishes_are_not_in_the_ledger() {
    let meter = Meter::new(kind);
    let objects = MemoryStore::new();
    let cut = meter.view(objects.clone(), View::Cut);
    let lease = meter.view(objects.clone(), View::Lease);
    let publish = meter.view(objects, View::Publish);
    cut.put("v/seg/a", bytes(100)).await.expect("put");
    lease
        .put_if("v/refs", bytes(60), Precondition::IfNoneMatch)
        .await
        .expect("the lease");
    publish.put("v/snap/t", bytes(25)).await.expect("manifest");
    let lost = lease
        .put_if("v/refs", bytes(61), Precondition::IfNoneMatch)
        .await;
    assert!(lost.is_err(), "a lease's lost race is the lease's");
    cut.put("v/commit/c", bytes(9)).await.expect("put");
    assert_eq!(meter.figures().in_flight, 109);
    meter.close(Outcome::Committed { cut: Some(1) });
    let f = meter.figures();
    assert_eq!(f.committed, [100, 0, 9, 0, 0]);
    assert_eq!(f.lost_resent, 0);
    assert_eq!(f.not_a_cut_lease, 121);
    assert_eq!(f.not_a_cut_publish, 25);
    assert_eq!(f.put_bytes, [100, 0, 9, 121, 25]);
    partitioned(&f);
}

/// The SDK's resends are counted beside the partition, not in it. A cut
/// view's resend is staged with the open attempt and shows in
/// `sdk_extra_cut` only when the attempt closes, whatever its outcome,
/// so that a window of closed cuts holds no resend of a cut still open;
/// the others' resends show at once.
///
/// Plant: a cut's resend counted at once.
#[test]
fn resends_are_outside_the_partition() {
    let meter = Meter::new(kind);
    meter.sdk_resent(true, 10);
    meter.sdk_resent(false, 4);
    meter.sdk_counting(SdkCounting::Tagged);
    let f = meter.figures();
    assert_eq!(
        (f.sdk_extra_cut, f.sdk_extra_not_a_cut),
        (0, 4),
        "the cut's resend waits for its close"
    );
    partitioned(&f);
    meter.close(Outcome::LostCut);
    meter.sdk_resent(true, 5);
    let f = meter.figures();
    assert_eq!((f.sdk_extra_cut, f.sdk_extra_not_a_cut), (10, 4));
    meter.close(Outcome::Committed { cut: Some(1) });
    let f = meter.figures();
    assert_eq!(f.sdk_extra_cut, 15, "and the next attempt's at its own");
    assert_eq!(f.sdk_counting.code(), 1);
    assert_eq!(f.put_total(), 0);
    partitioned(&f);
}

/// A store that never answers a PUT: object storage that hangs.
struct Hanging;

#[async_trait::async_trait]
impl ObjectStore for Hanging {
    async fn put(&self, _: &str, _: Bytes) -> Result<()> {
        std::future::pending().await
    }
    async fn get(&self, key: &str, _: Option<Range<u64>>) -> Result<Bytes> {
        Err(StoreError::NotFound(key.into()))
    }
    async fn exists(&self, _: &str) -> Result<bool> {
        Ok(false)
    }
    async fn list(&self, _: &str) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn delete(&self, _: &str) -> Result<()> {
        Ok(())
    }
    async fn put_if(&self, _: &str, _: Bytes, _: Precondition) -> Result<String> {
        std::future::pending().await
    }
}

/// Poll `future` once and drop it: a caller's timeout that ends the PUT
/// in flight (the start's lease take, under its limit).
fn dropped_in_flight<T>(future: impl std::future::Future<Output = T>) {
    let mut future = std::pin::pin!(future);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(future.as_mut().poll(&mut cx).is_pending(), "in flight");
}

/// A PUT whose future is dropped while the store has not answered was
/// offered all the same, and is counted as a proxy in front of the store
/// counts it: by kind and in its view's bucket, the cut's in its ledger.
///
/// Plant: the bytes counted after the store answers.
#[test]
fn a_put_dropped_in_flight_is_counted() {
    let meter = Meter::new(kind);
    let cut = meter.view(Hanging, View::Cut);
    let lease = meter.view(Hanging, View::Lease);
    dropped_in_flight(cut.put("v/seg/a", bytes(100)));
    dropped_in_flight(cut.put_if("v/refs", bytes(30), Precondition::IfNoneMatch));
    dropped_in_flight(lease.put_if("v/refs", bytes(64), Precondition::IfNoneMatch));
    let f = meter.figures();
    assert_eq!(f.put_bytes, [100, 0, 0, 94, 0]);
    assert_eq!((f.in_flight, f.not_a_cut_lease), (130, 64));
    partitioned(&f);
    meter.close(Outcome::LostCut);
    let f = meter.figures();
    assert_eq!((f.lost_cut, f.in_flight, f.lost_resent), (130, 0, 0));
    partitioned(&f);
}

/// The walks of the open ledger's keys so far.
fn walks(meter: &Meter) -> u64 {
    meter
        .state()
        .ledger
        .walks
        .load(std::sync::atomic::Ordering::Relaxed)
}

/// A look at the figures walks nothing: the bytes in flight are a running
/// sum, kept by each PUT and each lost race, so that a status post on
/// every turn of a seed's upload, its ledger of thousands of keys open,
/// costs the same as on an empty one. The close checks the sum by one
/// walk.
///
/// Plant: `in_flight` recounted from the keys at each look.
#[tokio::test]
async fn a_look_at_the_figures_walks_no_key() {
    let meter = Meter::new(kind);
    let cut = meter.view(MemoryStore::new(), View::Cut);
    let mut offered = 0;
    for n in 0..2000u64 {
        let size = 1 + n % 7;
        cut.put(&format!("v/seg/{n}"), bytes(size as usize))
            .await
            .expect("put");
        offered += size;
        assert_eq!(meter.figures().in_flight, offered);
    }
    cut.put_if("v/refs", bytes(40), Precondition::IfMatch("none".into()))
        .await
        .expect_err("a lost race");
    offered += 40;
    for _ in 0..100 {
        partitioned(&meter.figures());
    }
    assert_eq!(meter.figures().in_flight, offered);
    assert_eq!(walks(&meter), 0, "no look walked the keys");
    meter.close(Outcome::Committed { cut: Some(1) });
    let f = meter.figures();
    assert_eq!((f.in_flight, f.lost_resent), (0, 40));
    partitioned(&f);
}

/// A crypto function for these tests: 16 per segment PUT, 48 per refs
/// PUT, 0 for the rest.
fn crypto() -> CryptoBytes {
    Arc::new(|key: &str, _stored: u64| match kind(key) {
        KeyKind::Segment => 16,
        KeyKind::Refs => 48,
        _ => 0,
    })
}

/// M4.5e6: the crypto bytes are the function's, of every PUT offered
/// through every view, failed ones and lost races included, as
/// `put_bytes` counts them; outside the partition. A meter made by
/// `new` counts none.
///
/// Plants: the crypto bytes counted only through the cut view; a lost
/// race's taken back.
#[tokio::test]
async fn the_crypto_bytes_are_the_functions() {
    let meter = Meter::with_crypto(kind, Some(crypto()));
    let objects = MemoryStore::new();
    let cut = meter.view(objects.clone(), View::Cut);
    let lease = meter.view(objects.clone(), View::Lease);
    cut.put("v/seg/a", bytes(100)).await.expect("put");
    cut.put("v/node/n", bytes(30)).await.expect("put");
    cut.put_if("v/refs", bytes(50), Precondition::IfNoneMatch)
        .await
        .expect("the row");
    lease
        .put_if("v/refs", bytes(51), Precondition::IfNoneMatch)
        .await
        .expect_err("a lost race");
    let f = meter.figures();
    assert_eq!(f.put_bytes_crypto, 16 + 48 + 48);
    partitioned(&f);
    meter.close(Outcome::Committed { cut: Some(1) });
    assert_eq!(meter.figures().put_bytes_crypto, 112, "the close keeps it");

    let plain = Meter::new(kind);
    let store = plain.view(MemoryStore::new(), View::Cut);
    store.put("v/seg/a", bytes(100)).await.expect("put");
    store
        .put_if("v/refs", bytes(50), Precondition::IfNoneMatch)
        .await
        .expect("the row");
    assert_eq!(plain.figures().put_bytes_crypto, 0);
}

/// M4.5e6: a segment's `put_if` refused 412 is a resend of its key, not
/// a lost race: an earlier attempt's copy, its reply lost, closed with a
/// lost cut; the next attempt's 412 is the segment's last copy, charged
/// to the committed cut. In one attempt, the earlier copy is
/// `lost_resent` and the 412's committed, as a `put` made again. A refs
/// object's 412 is still a lost race.
///
/// Plant: a segment's 412 moved to the lost races: the committed cut has
/// no segment bytes.
#[tokio::test]
async fn a_segments_412_is_a_resend() {
    let meter = Meter::new(kind);
    let store = meter.view(MemoryStore::new(), View::Cut);
    store
        .put_if("v/seg/a", bytes(100), Precondition::IfNoneMatch)
        .await
        .expect("the segment");
    meter.close(Outcome::LostCut);
    let lost = store
        .put_if("v/seg/a", bytes(100), Precondition::IfNoneMatch)
        .await;
    assert!(matches!(lost, Err(StoreError::PreconditionFailed(_))));
    store
        .put_if("v/refs", bytes(50), Precondition::IfNoneMatch)
        .await
        .expect("the row");
    let raced = store
        .put_if("v/refs", bytes(51), Precondition::IfNoneMatch)
        .await;
    assert!(matches!(raced, Err(StoreError::PreconditionFailed(_))));
    assert_eq!(meter.figures().in_flight, 201);
    meter.close(Outcome::Committed { cut: Some(2) });
    let f = meter.figures();
    assert_eq!(f.lost_cut, 100);
    assert_eq!(f.committed, [100, 0, 0, 50, 0]);
    assert_eq!(f.last_cut_bytes, [100, 0, 0, 50, 0]);
    assert_eq!(f.lost_resent, 51, "only the refs object's race");
    partitioned(&f);

    // In one attempt: the first copy landed, the second is refused.
    store
        .put_if("v/seg/b", bytes(20), Precondition::IfNoneMatch)
        .await
        .expect("the segment");
    store
        .put_if("v/seg/b", bytes(20), Precondition::IfNoneMatch)
        .await
        .expect_err("a 412");
    meter.close(Outcome::Committed { cut: Some(3) });
    let f = meter.figures();
    assert_eq!(f.last_cut_bytes, [20, 0, 0, 0, 0]);
    assert_eq!(f.lost_resent, 51 + 20);
    partitioned(&f);
}
