//! A plain `ObjectRefStore` writes the bytes it wrote before M4.5e (the
//! review of #339): the SREF v1 objects of a fixed sequence of writes,
//! compared byte for byte with goldens taken from a build of `main` at
//! d8b365f6, before step e1 changed the store. Sealed refs objects
//! (SREF v2) are an encrypted volume's alone; a plain volume's refs
//! object must not change by a byte, so that an older daemon still reads
//! it.

use std::sync::Arc;

use skynbd_refs::{refs_key, Clock, ObjectRefStore, RefOp, RefStore};
use skynbd_store::{MemoryStore, ObjectStore};
use skynbd_types::VolumeId;

/// The SREF v1 after the head's creation.
const AFTER_HEAD: &str =
    "5352454601000000010468656164111111111111111111111111111111111111111111111111111111111111111100000000";
/// After a transaction: a snapshot ref, a pin of it and a meta row.
const AFTER_TXN: &str =
    "535245460100000002046865616411111111111111111111111111111111111111111111111111111111111111110006736e61702f612222222222222222222222222222222222222222222222222222222222222222000106736e61702f6106726561646572010a736b797a66732f6375740301020300";
/// After a lease is taken at the fixed clock.
const AFTER_LEASE: &str =
    "535245460100000002046865616411111111111111111111111111111111111111111111111111111111111111110006736e61702f612222222222222222222222222222222222222222222222222222222222222222000106736e61702f6106726561646572010a736b797a66732f6375740301020301066e6f64652d6101b0dec6b78233";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[tokio::test]
async fn a_plain_refs_object_keeps_its_bytes() {
    let bucket = MemoryStore::new();
    let clock: Clock = Arc::new(|| 1_753_000_000_000);
    let refs = ObjectRefStore::new(bucket.clone()).with_clock(clock);
    let vol = VolumeId(ulid::Ulid::from_bytes(core::array::from_fn(|i| {
        0x60 + i as u8
    })));
    let stored = || async {
        hex(&bucket
            .get(&refs_key(vol), None)
            .await
            .expect("the refs object"))
    };

    refs.compare_and_swap(vol, "head", None, Some([0x11; 32]))
        .await
        .expect("the head");
    let head = stored().await;

    refs.transact(
        vol,
        vec![
            RefOp::CasRef {
                name: "snap/a".into(),
                expected: None,
                new_commit: Some([0x22; 32]),
            },
            RefOp::Pin {
                name: "snap/a".into(),
                holder: "reader".into(),
            },
            RefOp::MetaPut {
                key: "skyzfs/cut".into(),
                value: vec![1, 2, 3],
            },
        ],
    )
    .await
    .expect("the transaction");
    let txn = stored().await;

    refs.lease_acquire(vol, "node-a", 30_000)
        .await
        .expect("the lease");
    let lease = stored().await;

    assert_eq!(
        (head.as_str(), txn.as_str(), lease.as_str()),
        (AFTER_HEAD, AFTER_TXN, AFTER_LEASE),
        "a plain refs object's bytes changed"
    );
}
