//! The read path checks the content address of what it reads (design
//! D8, the review's vet of it: "the read path checks commit and node
//! hashes"). A commit and a tree node are named by the BLAKE3 hash of
//! their bytes; an object whose bytes are not the ones its name hashes
//! to is refused as `Corrupt`, on every read and not only by fsck's
//! walk. Each test puts the bytes of another valid object under a
//! name, so that the bytes decode and only the hash can tell.

use std::sync::Arc;

use skynbd_engine::{keys, Engine, EngineConfig, EngineError};
use skynbd_format::{Codec, Commit, CommitKind, Node};
use skynbd_refs::{MemoryRefStore, RefStore};
use skynbd_store::{MemoryStore, ObjectStore};
use skynbd_types::{CommitHash, VolumeId};

const KIB: u64 = 1024;

fn cfg() -> EngineConfig {
    EngineConfig {
        shard_bytes: 64 * KIB,
        ..EngineConfig::default()
    }
}

/// A volume of two shards with two commits: the first writes 1s at the
/// start of shard 0, the second 2s there.
async fn two_commits() -> (
    Arc<MemoryStore>,
    Arc<dyn RefStore>,
    VolumeId,
    CommitHash,
    CommitHash,
) {
    let mem = Arc::new(MemoryStore::new());
    let refs: Arc<dyn RefStore> = Arc::new(MemoryRefStore::new());
    let vol = VolumeId(ulid::Ulid::from(77u128));
    let mut e = Engine::create_volume(
        Arc::clone(&mem) as Arc<dyn ObjectStore>,
        Arc::clone(&refs),
        vol,
        128 * KIB,
        cfg(),
    )
    .await
    .unwrap();
    e.write(0, &[1; 4096]).unwrap();
    let first = e.commit(CommitKind::Flush).await.unwrap();
    e.write(0, &[2; 4096]).unwrap();
    let second = e.commit(CommitKind::Flush).await.unwrap();
    (mem, refs, vol, first, second)
}

async fn open_at(
    mem: &Arc<MemoryStore>,
    refs: &Arc<dyn RefStore>,
    vol: VolumeId,
    at: CommitHash,
) -> Result<Engine<Arc<dyn ObjectStore>, Arc<dyn RefStore>>, EngineError> {
    Engine::open_at_commit(
        Arc::clone(mem) as Arc<dyn ObjectStore>,
        Arc::clone(refs),
        vol,
        at,
        cfg(),
    )
    .await
}

/// Shard 0's root node of `commit`.
async fn shard_root(mem: &MemoryStore, vol: VolumeId, commit: &CommitHash) -> [u8; 32] {
    let bytes = mem.get(&keys::commit(vol, commit), None).await.unwrap();
    let index = Commit::decode(&bytes).unwrap().shard_index;
    let bytes = mem.get(&keys::node(vol, &index), None).await.unwrap();
    let Node::ShardIndex(roots) = Node::decode(&bytes).unwrap() else {
        panic!("not a shard index");
    };
    roots[0].expect("shard 0 holds data")
}

#[tokio::test]
async fn a_commit_whose_bytes_are_another_commits_is_refused() {
    let (mem, refs, vol, first, second) = two_commits().await;
    // Unchanged, each opens and reads its own content.
    let e = open_at(&mem, &refs, vol, first).await.unwrap();
    assert_eq!(e.read(0, 4096).await.unwrap(), vec![1; 4096]);
    let other = mem.get(&keys::commit(vol, &first), None).await.unwrap();
    mem.put(&keys::commit(vol, &second), other).await.unwrap();
    match open_at(&mem, &refs, vol, second).await {
        Err(EngineError::Corrupt(why)) => assert!(why.contains("hash"), "{why}"),
        Err(e) => panic!("another error: {e}"),
        Ok(e) => panic!(
            "opened, and reads {:?} where the commit wrote 2s",
            &e.read(0, 4096).await.unwrap()[..4]
        ),
    }
}

#[tokio::test]
async fn a_node_whose_bytes_are_another_nodes_is_refused() {
    let (mem, refs, vol, first, second) = two_commits().await;
    let (old, new) = (
        shard_root(&mem, vol, &first).await,
        shard_root(&mem, vol, &second).await,
    );
    assert_ne!(old, new);
    let other = mem.get(&keys::node(vol, &old), None).await.unwrap();
    mem.put(&keys::node(vol, &new), other).await.unwrap();
    // The open reads the commit and the shard index, which are whole;
    // the read of shard 0 reads its root.
    let e = open_at(&mem, &refs, vol, second).await.unwrap();
    match e.read(0, 4096).await {
        Err(EngineError::Corrupt(why)) => assert!(why.contains("hash"), "{why}"),
        Err(e) => panic!("another error: {e}"),
        Ok(bytes) => panic!("read {:?} where the commit wrote 2s", &bytes[..4]),
    }
}

#[tokio::test]
async fn a_shard_index_whose_bytes_are_another_is_refused() {
    let (mem, refs, vol, first, second) = two_commits().await;
    let index_of = |c: CommitHash| {
        let mem = Arc::clone(&mem);
        async move {
            let bytes = mem.get(&keys::commit(vol, &c), None).await.unwrap();
            Commit::decode(&bytes).unwrap().shard_index
        }
    };
    let (old, new) = (index_of(first).await, index_of(second).await);
    assert_ne!(old, new);
    let other = mem.get(&keys::node(vol, &old), None).await.unwrap();
    mem.put(&keys::node(vol, &new), other).await.unwrap();
    match open_at(&mem, &refs, vol, second).await {
        Err(EngineError::Corrupt(why)) => assert!(why.contains("hash"), "{why}"),
        Err(e) => panic!("another error: {e}"),
        Ok(e) => panic!(
            "opened, and reads {:?} where the commit wrote 2s",
            &e.read(0, 4096).await.unwrap()[..4]
        ),
    }
}

/// A shard of more extents than a leaf holds has an internal root whose
/// leaves are read together (`fetch_nodes`). A leaf that holds another
/// leaf's bytes decodes, and only the hash can tell (finding 7 of the
/// review of M3.1b).
#[tokio::test]
async fn a_leaf_under_an_internal_root_whose_bytes_are_another_leafs_is_refused() {
    const SHARD: u64 = 4 * 1024 * KIB;
    let cfg = || EngineConfig {
        shard_bytes: SHARD,
        ..EngineConfig::default()
    };
    let mem = Arc::new(MemoryStore::new());
    let refs: Arc<dyn RefStore> = Arc::new(MemoryRefStore::new());
    let vol = VolumeId(ulid::Ulid::from(78u128));
    let mut e = Engine::create_volume(
        Arc::clone(&mem) as Arc<dyn ObjectStore>,
        Arc::clone(&refs),
        vol,
        SHARD,
        cfg(),
    )
    .await
    .unwrap();
    // Every other block: 300 extents that do not merge, two leaves.
    const EXTENTS: u64 = 300;
    let fill = |i: u64| (i % 250) as u8 + 1;
    for i in 0..EXTENTS {
        e.write(i * 8 * KIB, &[fill(i); 4096]).unwrap();
    }
    let at = e.commit(CommitKind::Flush).await.unwrap();
    let root = shard_root(&mem, vol, &at).await;
    let bytes = mem.get(&keys::node(vol, &root), None).await.unwrap();
    let Node::Internal(leaves) = Node::decode(&bytes).unwrap() else {
        panic!("shard 0's root is not an internal node");
    };
    assert_eq!(leaves.len(), 2, "{} extents in two leaves", EXTENTS);
    let open = || {
        Engine::open_at_commit(
            Arc::clone(&mem) as Arc<dyn ObjectStore>,
            Arc::clone(&refs),
            vol,
            at,
            cfg(),
        )
    };
    let last = (EXTENTS - 1) * 8 * KIB;
    // Unchanged, the last block (in the second leaf) reads back.
    let whole = open().await.unwrap();
    assert_eq!(
        whole.read(last, 4096).await.unwrap(),
        vec![fill(EXTENTS - 1); 4096]
    );
    let first = mem.get(&keys::node(vol, &leaves[0].1), None).await.unwrap();
    mem.put(&keys::node(vol, &leaves[1].1), first)
        .await
        .unwrap();
    let e = open().await.unwrap();
    match e.read(last, 4096).await {
        Err(EngineError::Corrupt(why)) => assert!(why.contains("hash"), "{why}"),
        Err(e) => panic!("another error: {e}"),
        Ok(bytes) => panic!(
            "read {:?} where the commit wrote {}s",
            &bytes[..4],
            fill(EXTENTS - 1)
        ),
    }
}
