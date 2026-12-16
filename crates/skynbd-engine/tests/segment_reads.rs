//! How segments are read (M4.5b, the encryption design's §1 and §3.4).
//!
//! - A segment cut short in the store reads as an error where the tree
//!   points past the cut, and never as other bytes: the store clamps a
//!   range that ends past an object (the one contract of every store,
//!   `skynbd_store::conformance::exercise_ranges_past_the_end`), and
//!   `Engine::read` refuses a short answer.

use std::sync::Arc;

use bytes::Bytes;
use skynbd_engine::{keys, Engine, EngineConfig, EngineError};
use skynbd_format::CommitKind;
use skynbd_refs::{MemoryRefStore, RefStore};
use skynbd_store::{MemoryStore, ObjectStore, StoreError};
use skynbd_types::VolumeId;

const KIB: u64 = 1024;

fn cfg() -> EngineConfig {
    EngineConfig {
        shard_bytes: 64 * KIB,
        ..EngineConfig::default()
    }
}

fn pattern(len: usize, seed: u8) -> Vec<u8> {
    (0..len).map(|i| seed.wrapping_add(i as u8)).collect()
}

/// The keys of the volume's segments.
async fn segments(store: &MemoryStore, vol: VolumeId) -> Vec<String> {
    store
        .list(&format!("{}seg/", keys::volume_prefix(vol)))
        .await
        .unwrap()
}

#[tokio::test]
async fn a_segment_cut_short_reads_as_an_error_and_never_as_other_bytes() {
    let store = MemoryStore::new();
    let refs: Arc<dyn RefStore> = Arc::new(MemoryRefStore::new());
    let vol = VolumeId(ulid::Ulid::from(0x5e9u128));
    let data = pattern(8192, 3);
    let mut e = Engine::create_volume(store.clone(), Arc::clone(&refs), vol, 64 * KIB, cfg())
        .await
        .unwrap();
    e.write(0, &data).unwrap();
    e.commit(CommitKind::Flush).await.unwrap();
    let seg = segments(&store, vol).await;
    assert_eq!(seg.len(), 1, "{seg:?}");
    let whole = store.get(&seg[0], None).await.unwrap();

    // Cut inside the second block: the first reads, the second does not.
    store.put(&seg[0], whole.slice(..4096 + 100)).await.unwrap();
    let e = Engine::open(store.clone(), Arc::clone(&refs), vol, cfg())
        .await
        .unwrap();
    assert_eq!(e.read(0, 4096).await.unwrap(), data[..4096]);
    let past = e.read(0, 8192).await;
    assert!(
        matches!(past, Err(EngineError::Corrupt(ref why)) if why.contains("short ranged read")),
        "{past:?}"
    );
    let past = e.read(4096, 4096).await;
    assert!(matches!(past, Err(EngineError::Corrupt(_))), "{past:?}");

    // Cut at the second block's start: a range that starts at the end.
    store.put(&seg[0], whole.slice(..4096)).await.unwrap();
    let e = Engine::open(store.clone(), Arc::clone(&refs), vol, cfg())
        .await
        .unwrap();
    let past = e.read(4096, 4096).await;
    assert!(
        matches!(past, Err(EngineError::Store(StoreError::BadRange { .. }))),
        "{past:?}"
    );

    // Whole again, it reads.
    store.put(&seg[0], Bytes::clone(&whole)).await.unwrap();
    let e = Engine::open(store, refs, vol, cfg()).await.unwrap();
    assert_eq!(e.read(0, 8192).await.unwrap(), data);
}
