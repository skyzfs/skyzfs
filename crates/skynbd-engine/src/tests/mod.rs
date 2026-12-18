//! The encryption's engine, steps e2 to e6 (the engine plan's §5):
//! E-T5 to E-T9 in `encrypted`, E-T10 to E-T14 in `segments`, E-T15 and
//! E-T16 in `clones`, E-T17 and E-T18 in `emap_cas`, E-T19 in `rebuild`,
//! E-T20 and E-T21 in `manifests`, E-T22 in `meter`, the
//! review of e2's items in `refusals`, the widened read at every byte
//! about a frame's edge and a segment's end in `byte_edges` (the review
//! of e3), the plants' meta-test in `plants`. Each property a
//! plant must break is a `check_*` function that says what failed; its
//! test calls it with no plant set and `plants` calls it with one, where
//! it must fail with the failure it names. Each check runs on a
//! current-thread runtime of its own, on the calling thread, so that a
//! plant (a thread-local) reaches every step (Q15).
//!
//! The key and the ids are the crates' test constants (the formats
//! plan's §4.1): VK 00..1f, lineage 40..4f, key id 1; volumes count up
//! from 60..6f. Encrypted volumes are made here by hand, object by
//! object, as M4.5f's create will make them; `segments` and `clones`
//! make theirs by `create_reserved` and `clone_volume_new`.

mod byte_edges;
mod clones;
mod emap_cas;
mod encrypted;
mod manifests;
mod meter;
mod plants;
mod rebuild;
mod refusals;
mod segments;

use std::future::Future;
use std::ops::Range;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use skynbd_format::{CloneBase, Codec, Commit, CommitKind, NewSuperblock, Node, Superblock};
use skynbd_refs::RefStore;
use skynbd_store::{Listed, MemoryStore, ObjectStore, Precondition};
use skynbd_types::{CommitHash, NodeHash, VolumeId};
use skyzfs_crypt::{
    make_passphrase_slot, CryptError, FrameSize, Kdf, KeyId, LineageKey, Passphrase, Slot,
    SlotParams, SlotPosition, Suite, VolumeKey, KDF_OUT_LEN, SALT_LEN, SLOT_POSITIONS,
};

use crate::{keys, Encryption, EngineConfig};

/// A test volume's size: 1 MiB.
const SIZE: u64 = 1 << 20;
/// Its shard size: 256 KiB, so four shards.
const SHARD: u64 = 256 << 10;

/// Sixteen bytes counting up from `from`.
fn id(from: u8) -> [u8; 16] {
    core::array::from_fn(|i| from + i as u8)
}

/// The volume whose ULID's bytes count up from `from`.
fn vol(from: u8) -> VolumeId {
    VolumeId(ulid::Ulid::from_bytes(id(from)))
}

/// A key of the lineage whose id counts up from `lineage`, suite 1,
/// 64 KiB frames, whose VK counts up from `vk_from`, under `key_id`.
fn key_of(vk_from: u8, lineage: u8, key_id: u32) -> Arc<LineageKey> {
    Arc::new(LineageKey::new(
        VolumeKey::from_bytes(&core::array::from_fn(|i| vk_from.wrapping_add(i as u8))),
        id(lineage),
        KeyId(key_id),
        Suite::One,
        FrameSize::K64,
    ))
}

/// The test key: VK 00..1f, lineage 40..4f, key id 1.
fn key() -> Arc<LineageKey> {
    key_of(0x00, 0x40, 1)
}

/// A config that expects `key`'s volumes.
fn sealed_cfg(key: &Arc<LineageKey>) -> EngineConfig {
    EngineConfig {
        encryption: Encryption::Sealed(Arc::clone(key)),
        ..EngineConfig::default()
    }
}

/// `f` run to its end on a current-thread runtime on this thread.
fn run<F: Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a current-thread runtime")
        .block_on(f)
}

/// `r`, its error said with `step`.
fn named<T, E: std::fmt::Debug>(step: &str, r: Result<T, E>) -> Result<T, String> {
    r.map_err(|e| format!("{step}: {e:?}"))
}

/// A stand-in KDF: BLAKE3 of the passphrase and the salt, extended to
/// the KDF's length. Only slots are made with it here; no test of this
/// crate unlocks one.
struct Stand;

impl Kdf for Stand {
    fn derive(
        &self,
        passphrase: &Passphrase,
        salt: &[u8; SALT_LEN],
        _: SlotParams,
        out: &mut [u8; KDF_OUT_LEN],
    ) -> Result<(), CryptError> {
        let mut h = blake3::Hasher::new();
        h.update(passphrase.as_bytes());
        h.update(salt);
        h.finalize_xof().fill(out);
        Ok(())
    }
}

/// The plain fields of a test volume's superblock.
fn plain(vol: VolumeId) -> Superblock {
    Superblock {
        vol_id: vol,
        size: SIZE,
        format_major: 1,
        created_at_ms: 1_753_000_000_000,
        shard_bytes: SHARD,
    }
}

/// An SSUP v3 of `vol` under `key`, generation 1, one passphrase slot
/// at position 0. Each call draws a new salt, so two calls give two
/// superblocks (two attempts of a create).
fn sealed_sb(key: &LineageKey, vol: VolumeId) -> Vec<u8> {
    let at = SlotPosition::new(0).expect("a position");
    let pass = Passphrase::new(b"the operator's passphrase".to_vec());
    let slot: Slot =
        make_passphrase_slot(&Stand, &pass, key, at, SlotParams::DEFAULT).expect("a slot");
    let mut slots: [Option<Slot>; SLOT_POSITIONS] = Default::default();
    slots[0] = Some(slot);
    NewSuperblock {
        plain: plain(vol),
        generation: 1,
        slots,
    }
    .encode(key, vol)
    .expect("an SSUP v3")
}

/// An SSUP v2 of `vol`.
fn plain_sb(vol: VolumeId) -> Vec<u8> {
    plain(vol).encode().expect("an SSUP v2")
}

/// `clone`'s base, `base` at `commit`, sealed for `clone` under `key`.
fn sealed_base(key: &LineageKey, clone: VolumeId, base: VolumeId, commit: CommitHash) -> Vec<u8> {
    CloneBase {
        base_vol: base,
        base_commit: commit,
        created_at_ms: 1_753_000_000_000,
    }
    .seal(key, clone)
    .expect("an SCLN v2")
}

/// PUT `bytes` at `key` of `store`.
async fn put<S: ObjectStore>(store: &S, key: &str, bytes: Vec<u8>) -> Result<(), String> {
    named(key, store.put(key, bytes.into()).await)
}

/// A commit of `vol` on `index`, PUT; its hash. `flush_seq` tells two
/// commits on one index apart.
async fn commit_on<S: ObjectStore>(
    store: &S,
    vol: VolumeId,
    index: NodeHash,
    flush_seq: u64,
) -> Result<CommitHash, String> {
    let commit = Commit {
        vol_id: vol,
        parent: None,
        shard_index: index,
        segments: vec![],
        flush_seq,
        created_at_ms: 1_753_000_000_000,
        kind: CommitKind::Checkpoint,
        group: None,
        epoch: 0,
    };
    let hash = named("a commit's hash", commit.content_hash())?;
    let bytes = named("a commit", commit.encode())?;
    put(store, &keys::commit(vol, &hash), bytes).await?;
    Ok(hash)
}

/// A volume made by hand: `sb` as its `sb/0`, an empty shard index, a
/// first commit, and its head from none through `refs`. Its head and
/// its index.
async fn make_root<S: ObjectStore, R: RefStore>(
    store: &S,
    refs: &R,
    vol: VolumeId,
    sb: Vec<u8>,
) -> Result<(CommitHash, NodeHash), String> {
    put(store, &keys::superblock(vol, 0), sb).await?;
    let index = Node::ShardIndex(vec![None; SIZE.div_ceil(SHARD) as usize]);
    let index_hash = named("an index's hash", index.content_hash())?;
    let bytes = named("an index", index.encode())?;
    put(store, &keys::node(vol, &index_hash), bytes).await?;
    let head = commit_on(store, vol, index_hash, 0).await?;
    named(
        "a root's head",
        refs.compare_and_swap(vol, "head", None, Some(head)).await,
    )?;
    Ok((head, index_hash))
}

/// A clone made by hand: `sb` and `base` as its `sb/0` and `base`, a
/// first commit on its base's `index`, and its head through `refs`.
async fn make_clone<S: ObjectStore, R: RefStore>(
    store: &S,
    refs: &R,
    vol: VolumeId,
    sb: Vec<u8>,
    base: Vec<u8>,
    index: NodeHash,
) -> Result<CommitHash, String> {
    put(store, &keys::superblock(vol, 0), sb).await?;
    put(store, &keys::clone_base(vol), base).await?;
    let head = commit_on(store, vol, index, 0).await?;
    named(
        "a clone's head",
        refs.compare_and_swap(vol, "head", None, Some(head)).await,
    )?;
    Ok(head)
}

/// A store in memory that records every request it is asked, in order:
/// `GET key` (whole), `GET key a..b` (ranged), `GETV key` (a versioned GET), `PUT key`,
/// `PUTIF key`, `EXISTS key`, `LIST prefix`, `DELETE key`. The test
/// writes its setup through `inner`, which records nothing.
#[derive(Clone)]
struct Recording {
    inner: MemoryStore,
    log: Arc<Mutex<Vec<String>>>,
}

impl Recording {
    fn new() -> Self {
        Self {
            inner: MemoryStore::new(),
            log: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn note(&self, what: &str, key: &str) {
        self.log
            .lock()
            .expect("the log")
            .push(format!("{what} {key}"));
    }

    /// The requests since the last [`Recording::clear`].
    fn log(&self) -> Vec<String> {
        self.log.lock().expect("the log").clone()
    }

    fn clear(&self) {
        self.log.lock().expect("the log").clear();
    }

    /// The writes among the requests: PUTs, conditional or not, and
    /// DELETEs.
    fn writes(&self) -> Vec<String> {
        (self.log().into_iter())
            .filter(|r| r.starts_with("PUT") || r.starts_with("DELETE"))
            .collect()
    }
}

#[async_trait::async_trait]
impl ObjectStore for Recording {
    async fn put(&self, k: &str, d: Bytes) -> skynbd_store::Result<()> {
        self.note("PUT", k);
        self.inner.put(k, d).await
    }
    async fn get(&self, k: &str, r: Option<Range<u64>>) -> skynbd_store::Result<Bytes> {
        match &r {
            None => self.note("GET", k),
            Some(r) => self.note("GET", &format!("{k} {}..{}", r.start, r.end)),
        }
        self.inner.get(k, r).await
    }
    async fn exists(&self, k: &str) -> skynbd_store::Result<bool> {
        self.note("EXISTS", k);
        self.inner.exists(k).await
    }
    async fn list(&self, p: &str) -> skynbd_store::Result<Vec<String>> {
        self.note("LIST", p);
        self.inner.list(p).await
    }
    async fn delete(&self, k: &str) -> skynbd_store::Result<()> {
        self.note("DELETE", k);
        self.inner.delete(k).await
    }
    async fn list_with_mtime(&self, p: &str) -> skynbd_store::Result<Vec<(String, Option<u64>)>> {
        self.note("LIST", p);
        self.inner.list_with_mtime(p).await
    }
    async fn list_sized(&self, p: &str) -> skynbd_store::Result<Vec<Listed>> {
        self.note("LIST", p);
        self.inner.list_sized(p).await
    }
    async fn get_versioned(&self, k: &str) -> skynbd_store::Result<(Bytes, String)> {
        self.note("GETV", k);
        self.inner.get_versioned(k).await
    }
    async fn put_if(&self, k: &str, d: Bytes, pre: Precondition) -> skynbd_store::Result<String> {
        self.note("PUTIF", k);
        self.inner.put_if(k, d, pre).await
    }
}
