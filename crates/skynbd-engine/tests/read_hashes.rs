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

/// The error a read of another object's bytes under a name must be.
fn assert_refused<T: std::fmt::Debug>(got: Result<T, EngineError>) {
    match got {
        Err(EngineError::Corrupt(why)) => assert!(why.contains("hash"), "{why}"),
        Err(e) => panic!("another error: {e}"),
        Ok(v) => panic!("accepted: {v:?}"),
    }
}

/// One shard of 4 MiB; its blocks are written as below.
const WIDE: u64 = 4 * 1024 * KIB;
/// Every other block: extents that do not merge, more than a leaf holds.
const EXTENTS: u64 = 300;

fn wide_cfg() -> EngineConfig {
    EngineConfig {
        shard_bytes: WIDE,
        ..EngineConfig::default()
    }
}

fn fill(i: u64) -> u8 {
    (i % 250) as u8 + 1
}

/// A volume of one shard whose root is an internal node over two
/// leaves, and its one commit.
async fn wide_shard() -> (
    Arc<MemoryStore>,
    Arc<dyn RefStore>,
    VolumeId,
    CommitHash,
    Vec<(u64, [u8; 32])>,
) {
    let mem = Arc::new(MemoryStore::new());
    let refs: Arc<dyn RefStore> = Arc::new(MemoryRefStore::new());
    let vol = VolumeId(ulid::Ulid::from(78u128));
    let mut e = Engine::create_volume(
        Arc::clone(&mem) as Arc<dyn ObjectStore>,
        Arc::clone(&refs),
        vol,
        WIDE,
        wide_cfg(),
    )
    .await
    .unwrap();
    for i in 0..EXTENTS {
        e.write(i * 8 * KIB, &[fill(i); 4096]).unwrap();
    }
    let at = e.commit(CommitKind::Flush).await.unwrap();
    let root = shard_root(&mem, vol, &at).await;
    let bytes = mem.get(&keys::node(vol, &root), None).await.unwrap();
    let Node::Internal(leaves) = Node::decode(&bytes).unwrap() else {
        panic!("shard 0's root is not an internal node");
    };
    assert_eq!(leaves.len(), 2, "{EXTENTS} extents in two leaves");
    (mem, refs, vol, at, leaves)
}

/// A shard of more extents than a leaf holds has an internal root whose
/// leaves are read together (`fetch_nodes`). A leaf that holds another
/// leaf's bytes decodes, and only the hash can tell (finding 7 of the
/// review of M3.1b).
#[tokio::test]
async fn a_leaf_under_an_internal_root_whose_bytes_are_another_leafs_is_refused() {
    let (mem, refs, vol, at, leaves) = wide_shard().await;
    let open = || {
        Engine::open_at_commit(
            Arc::clone(&mem) as Arc<dyn ObjectStore>,
            Arc::clone(&refs),
            vol,
            at,
            wide_cfg(),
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
    assert_refused(e.read(last, 4096).await.map(|b| b[..4].to_vec()));
}

/// The clone's open reads its base's commit (the review of M3.1b,
/// finding 7).
#[tokio::test]
async fn a_clone_of_a_commit_whose_bytes_are_another_commits_is_refused() {
    let (mem, refs, vol, first, second) = two_commits().await;
    let other = mem.get(&keys::commit(vol, &first), None).await.unwrap();
    mem.put(&keys::commit(vol, &second), other).await.unwrap();
    let got = Engine::clone_volume(
        Arc::clone(&mem) as Arc<dyn ObjectStore>,
        Arc::clone(&refs),
        VolumeId(ulid::Ulid::from(79u128)),
        128 * KIB,
        vol,
        second,
        cfg(),
    )
    .await;
    assert_refused(got.map(|_| ()));
}

/// `commit_group` reads a commit of the volume (the review of M3.1b,
/// finding 7).
#[tokio::test]
async fn the_group_of_a_commit_whose_bytes_are_another_commits_is_refused() {
    let (mem, refs, vol, first, second) = two_commits().await;
    let e = open_at(&mem, &refs, vol, second).await.unwrap();
    assert_eq!(e.commit_group(&first).await.unwrap(), None);
    let other = mem.get(&keys::commit(vol, &second), None).await.unwrap();
    mem.put(&keys::commit(vol, &first), other).await.unwrap();
    assert_refused(e.commit_group(&first).await);
}

/// A commit reads the shard index of the commit before it (the review
/// of M3.1b, finding 7).
#[tokio::test]
async fn a_commit_over_a_shard_index_whose_bytes_are_another_is_refused() {
    let (mem, refs, vol, first, second) = two_commits().await;
    let index_of = |c: CommitHash| {
        let mem = Arc::clone(&mem);
        async move {
            let bytes = mem.get(&keys::commit(vol, &c), None).await.unwrap();
            Commit::decode(&bytes).unwrap().shard_index
        }
    };
    let (old, new) = (index_of(first).await, index_of(second).await);
    let mut e = Engine::open(
        Arc::clone(&mem) as Arc<dyn ObjectStore>,
        Arc::clone(&refs),
        vol,
        cfg(),
    )
    .await
    .unwrap();
    let other = mem.get(&keys::node(vol, &old), None).await.unwrap();
    mem.put(&keys::node(vol, &new), other).await.unwrap();
    e.write(4096, &[3; 4096]).unwrap();
    assert_refused(e.commit(CommitKind::Flush).await);
}

/// fsck's comparison of an emap with the tree walks a commit, its shard
/// index, each shard's root and the leaves under an internal root
/// (`maintenance::commit_extents`; the review of M3.1b, finding 7).
#[tokio::test]
async fn the_walk_of_a_commits_extents_checks_what_it_reads() {
    let (mem, _refs, vol, first, second) = two_commits().await;
    let walk = |c: CommitHash| {
        let mem = Arc::clone(&mem);
        async move {
            skynbd_engine::maintenance::commit_extents(
                &*mem,
                vol,
                &skynbd_engine::Encryption::Plain,
                &c,
            )
            .await
        }
    };
    walk(second).await.unwrap();
    let other = mem.get(&keys::commit(vol, &first), None).await.unwrap();
    mem.put(&keys::commit(vol, &second), other).await.unwrap();
    assert_refused(walk(second).await);

    // Its shard index, and the root of a shard, each another's.
    let index_of = |mem: Arc<MemoryStore>, vol: VolumeId, c: CommitHash| async move {
        let bytes = mem.get(&keys::commit(vol, &c), None).await.unwrap();
        Commit::decode(&bytes).unwrap().shard_index
    };
    let (mem, _refs, vol, first, second) = two_commits().await;
    let walk = |c: CommitHash| {
        let mem = Arc::clone(&mem);
        async move {
            skynbd_engine::maintenance::commit_extents(
                &*mem,
                vol,
                &skynbd_engine::Encryption::Plain,
                &c,
            )
            .await
        }
    };
    let (old, new) = (
        index_of(Arc::clone(&mem), vol, first).await,
        index_of(Arc::clone(&mem), vol, second).await,
    );
    let other = mem.get(&keys::node(vol, &old), None).await.unwrap();
    mem.put(&keys::node(vol, &new), other).await.unwrap();
    assert_refused(walk(second).await);

    let (mem, _refs, vol, first, second) = two_commits().await;
    let (old, new) = (
        shard_root(&mem, vol, &first).await,
        shard_root(&mem, vol, &second).await,
    );
    let other = mem.get(&keys::node(vol, &old), None).await.unwrap();
    mem.put(&keys::node(vol, &new), other).await.unwrap();
    assert_refused(
        skynbd_engine::maintenance::commit_extents(
            &*mem,
            vol,
            &skynbd_engine::Encryption::Plain,
            &second,
        )
        .await,
    );

    let (mem, _refs, vol, at, leaves) = wide_shard().await;
    let walk = || {
        skynbd_engine::maintenance::commit_extents(
            &*mem,
            vol,
            &skynbd_engine::Encryption::Plain,
            &at,
        )
    };
    assert_eq!(walk().await.unwrap().len() as u64, EXTENTS);
    let first = mem.get(&keys::node(vol, &leaves[0].1), None).await.unwrap();
    mem.put(&keys::node(vol, &leaves[1].1), first)
        .await
        .unwrap();
    assert_refused(walk().await);
}

/// Puts at `emap/<at>` the emap of `from`, re-encoded to name `at`: an
/// emap that decodes, passes `load_emap`'s checks of commit and grid,
/// and maps `from`'s extents.
async fn forge_emap(mem: &dyn ObjectStore, vol: VolumeId, from: CommitHash, at: CommitHash) {
    let raw = mem.get(&keys::emap(vol, &from), None).await.unwrap();
    let header = skynbd_format::decode_emap_header(&raw).unwrap();
    let end = skynbd_format::emap_header_end(&raw).unwrap();
    let shards = header
        .shards
        .iter()
        .map(|&(off, len)| {
            let at = end + off as usize;
            (len > 0)
                .then(|| skynbd_format::decode_emap_shard(&raw[at..at + len as usize]).unwrap())
        })
        .collect();
    let bytes = skynbd_format::encode_emap(at, header.shard_bytes, header.objects, shards).unwrap();
    mem.put(&keys::emap(vol, &at), bytes.into()).await.unwrap();
}

/// An emap's shard columns are tied to no node's hash, so an engine that
/// takes one checks none of that shard's nodes; `use_emap: false` walks
/// the tree (finding 4 of the review of M3.1b). The control: the same
/// open with emaps taken reads the forged map.
#[tokio::test]
async fn an_open_that_takes_no_emap_reads_the_tree_and_not_a_forged_map() {
    let (mem, refs, vol, first, second) = two_commits().await;
    open_at(&mem, &refs, vol, first)
        .await
        .unwrap()
        .write_emap()
        .await
        .unwrap();
    forge_emap(&*mem, vol, first, second).await;
    let taken = open_at(&mem, &refs, vol, second).await.unwrap();
    assert_eq!(
        taken.read(0, 4096).await.unwrap(),
        vec![1; 4096],
        "the control: an open that takes the emap reads the forged map"
    );
    let walked = Engine::open_at_commit(
        Arc::clone(&mem) as Arc<dyn ObjectStore>,
        Arc::clone(&refs),
        vol,
        second,
        EngineConfig {
            use_emap: false,
            ..cfg()
        },
    )
    .await
    .unwrap();
    assert_eq!(walked.read(0, 4096).await.unwrap(), vec![2; 4096]);
}
