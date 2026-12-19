//! Volume engine — the single durability path (design §6, §7).
//!
//! Everything that becomes durable goes through one [`Engine::commit`],
//! implementing the sequence of design §6.3:
//!
//! ```text
//! seal open segment → PUT segments → fold overlay into shard trees →
//! PUT changed nodes → PUT commit → CAS head ref
//! ```
//!
//! Invariants exercised by this crate's tests (design §6.2):
//! - **I1** reachability-before-visibility: a ref may only move to a
//!   commit whose closure is already durable — established by the commit
//!   sequence (the CAS is last), verified at publish and by `fsck`. Open
//!   does *not* re-walk the closure (design D-M8).
//! - **I2** linear head history: every commit CASes from the exact
//!   `(commit, generation)` it loaded.
//! - **I3** read-your-writes: acked writes are readable pre-commit (overlay).
//! - **I4/I7** flush durability & crash equivalence: the crash-point
//!   matrix kills the commit at every stage and asserts reopened content
//!   equals the last acked flush.
//!
//! Serving model (design §7.2, D-M8/D-M10): opening a volume records its
//! commit's shard roots and nothing else; each shard's extents
//! materialize into an immutable columnar index on first touch, and a
//! commit rewrites only the shards it folds into. The persistent COW
//! nodes are the durability format; the in-memory index is a cache over
//! them.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use bytes::{Bytes, BytesMut};
use skynbd_format::{
    CloneBase, Codec, Commit, CommitKind, FormatError, Node, SnapKind, SnapshotManifest,
    Superblock, UnverifiedSuperblock, VerifiedSuperblock,
};
use skynbd_refs::{CasOutcome, RefExpectation, RefOp, RefStore, RefValue, TxnOutcome};
use skynbd_store::ObjectStore;
use skynbd_tree::ExtentMap;
use skynbd_types::{
    CommitHash, DataRef, Extent, NodeHash, SegmentId, SnapId, Target, VolumeId, SECTOR,
};
use skyzfs_crypt::LineageKey;

use crate::plant::{planted, Plant};

pub mod index;
pub mod keys;
pub mod maintenance;
pub mod manifests;
mod plant;
pub mod prepared;
pub mod sweep;
#[cfg(test)]
mod tests;
pub use maintenance::{
    commit_extents, fsck, fsck_with, has_history, rebuild_refs, recover_head, recover_head_with,
    FsckReport, GcReport, RebuildReport,
};
pub use manifests::{snapshot_manifest_bytes, zfs_manifest_bytes};

/// `LeaseLost` (design D-M3) is the same I2 self-fence as a lost head
/// CAS — drop the overlay, `NBD_ESHUTDOWN` — whether the head moved
/// under us or the volume's ownership did. Mapped here so every write
/// path inherits it without knowing leases exist. When the refs layer
/// knows the actual owner, the mapping keeps it ([`EngineError::Fenced`])
/// so the API can answer with the structured 409 `lease_lost` instead
/// of an opaque conflict; an owner-less refusal (no lease row) stays
/// the plain [`EngineError::Conflict`].
impl From<skynbd_refs::RefError> for EngineError {
    fn from(e: skynbd_refs::RefError) -> Self {
        match e {
            skynbd_refs::RefError::LeaseLost { holder, epoch, .. } if !holder.is_empty() => {
                EngineError::Fenced { holder, epoch }
            }
            skynbd_refs::RefError::LeaseLost { .. } => EngineError::Conflict,
            other => EngineError::Refs(other),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("store: {0}")]
    Store(#[from] skynbd_store::StoreError),
    #[error("refs: {0}")]
    Refs(skynbd_refs::RefError),
    #[error("format: {0}")]
    Format(#[from] skynbd_format::FormatError),
    #[error("invalid io: {0}")]
    InvalidIo(String),
    #[error("head CAS conflict: lease lost (I2)")]
    Conflict,
    /// A fenced write (Invariant F, task 15h) refused with the actual
    /// owner known: the write's epoch (explicit request epoch, or the
    /// store's ambient identity) is superseded — the volume is owned by
    /// `holder` at `epoch` now. Carries the owner so the API can answer
    /// with the distinguishable 409 `lease_lost` body; a refusal whose
    /// owner is unknown stays [`Self::Conflict`]. To the NBD frontend
    /// both are the same I2 self-fence (`ESHUTDOWN`).
    #[error("fenced: volume is owned by {holder:?} at epoch {epoch} (Invariant F)")]
    Fenced { holder: String, epoch: u64 },
    #[error("snapshot already exists: {0}")]
    SnapshotExists(String),
    #[error("snapshot not found: {0}")]
    SnapshotNotFound(String),
    #[error("rollback refused: un-flushed writes present (flush or discard first)")]
    DirtyRollback,
    #[error("gc refused: un-flushed writes present (flush first)")]
    DirtyGc,
    #[error("emap refused: un-flushed writes present (flush first)")]
    DirtyEmap,
    #[error("snapshot is pinned: {0}")]
    Pinned(String),
    #[error("prepared snapshot not found: {0}")]
    PreparedNotFound(String),
    #[error("corrupt volume state: {0}")]
    Corrupt(String),
    /// An op given to [`Engine::commit_with`] did not hold (a `MetaCas`
    /// whose row differs, a `CasRef` whose ref moved): `op_index` is its
    /// index among those ops. Nothing landed, and the engine keeps its
    /// writes and its group for the commit made again.
    #[error("commit refused: op {op_index} of its transaction did not hold")]
    OpConflict { op_index: usize },
    /// [`Engine::clone_volume_new`] found a superblock or a clone base of
    /// the volume that another creation wrote: nothing was written.
    #[error("the volume exists: {0}")]
    VolumeExists(String),
    /// The operating system gave no random bytes ([`new_segment_id`]).
    #[error("no random bytes: {0}")]
    NoRandomness(String),
    /// Refused on an encrypted volume ([`Encryption::Sealed`]), before
    /// any request: what was asked, and why.
    #[error("refused on an encrypted volume: {0}")]
    Encrypted(&'static str),
    /// The refs store's expectation is not the config's (the engine
    /// plan's §1.7, B2 of its vet): a sealed engine over a plain refs
    /// store would take a head from a plain refs object a bucket writer
    /// put there. Nothing was read or written.
    #[error("the refs store expects {refs:?} and the engine {engine:?}")]
    RefsExpectation {
        /// The engine's, from its config.
        engine: RefExpectation,
        /// The refs store's ([`RefStore::expectation`]).
        refs: RefExpectation,
    },
    /// On an encrypted volume, a segment's conditional PUT found another
    /// object at the segment's key (the engine plan's §1.5): its id was
    /// drawn twice. The commit failed: the head did not move and the
    /// engine keeps its writes, as after any failed commit.
    #[error("segment id {0} reused: another object is at its key")]
    SegmentIdReused(SegmentId),
    /// A segment of an encrypted volume that could not be sealed, or whose
    /// stored bytes did not open: a frame that fails its tag, bytes that
    /// end before the plaintext asked, or bytes that are not a segment's
    /// frames (the engine plan's §1.6). Never other bytes; the kind of
    /// authentication failure is kept.
    #[error("crypt: {0}")]
    Crypt(skyzfs_crypt::CryptError),
}

/// What an engine expects of a volume's objects (the engine plan's §1.1;
/// the encryption note's B1): the plain decoders, which refuse every
/// sealed object, or a verified volume key with its context, under which
/// the superblock, the clone bases, the segments and the snapshot
/// manifests are sealed and checked and which refuses every plain one. The
/// expectation comes from outside the bucket, never from what `sb/0`
/// holds.
#[derive(Debug, Clone, Default)]
pub enum Encryption {
    /// A plain volume (the default): SSUP v2, SCLN v1.
    #[default]
    Plain,
    /// An encrypted volume of the key's lineage: SSUP v3 MACed under the
    /// key, sealed clone bases. Shared, never copied: the key is cleared
    /// when the last holder drops it.
    Sealed(Arc<LineageKey>),
}

impl Encryption {
    /// Whether the volume is encrypted.
    pub fn is_sealed(&self) -> bool {
        matches!(self, Encryption::Sealed(_))
    }

    /// The expectation a refs store must have to serve an engine of this
    /// one: plain for plain, the key's lineage and key id for sealed.
    pub fn refs_expectation(&self) -> RefExpectation {
        match self {
            Encryption::Plain => RefExpectation::Plain,
            Encryption::Sealed(key) => RefExpectation::of_key(key),
        }
    }
}

/// [`EngineError::RefsExpectation`] where `refs` does not expect what
/// `enc` does. Called before any request at every open and create and in
/// the free functions that take a refs store, so that one plant (P-E14)
/// removes it everywhere.
pub(crate) fn refs_agree<R: RefStore + ?Sized>(enc: &Encryption, refs: &R) -> Result<()> {
    if planted(Plant::RefsStoreUnchecked) {
        return Ok(());
    }
    let (engine, refs) = (enc.refs_expectation(), refs.expectation());
    if engine == refs {
        Ok(())
    } else {
        Err(EngineError::RefsExpectation { engine, refs })
    }
}

/// `vol`'s superblock, its bytes decoded as `enc` expects (the open's
/// steps 1 and 2, the engine plan's §1.2): plain by the plain decoder, or
/// parsed and verified under the key for `vol`, the plain fields read
/// only from the verified superblock.
pub(crate) async fn read_superblock<S: ObjectStore>(
    store: &S,
    vol: VolumeId,
    enc: &Encryption,
) -> Result<Superblock> {
    let bytes = store.get(&keys::superblock(vol, 0), None).await?;
    decode_superblock(&bytes, vol, enc)
}

/// [`read_superblock`]'s decode of `bytes`, the superblock of `vol`.
fn decode_superblock(bytes: &[u8], vol: VolumeId, enc: &Encryption) -> Result<Superblock> {
    Ok(verify_superblock(bytes, vol, enc)?.0)
}

/// [`decode_superblock`], and on a sealed config the verified superblock
/// the plain fields were read from (a clone's is made from its source's,
/// [`VerifiedSuperblock::for_clone`]).
fn verify_superblock(
    bytes: &[u8],
    vol: VolumeId,
    enc: &Encryption,
) -> Result<(Superblock, Option<VerifiedSuperblock>)> {
    // The plant: the decoder chosen by the version the bytes hold.
    let plain_version = bytes.get(4..6) == Some(&2u16.to_le_bytes()[..]);
    if planted(Plant::TrustBucketScheme) && plain_version {
        return Ok((Superblock::decode(bytes)?, None));
    }
    match enc {
        Encryption::Plain => Ok((Superblock::decode(bytes)?, None)),
        Encryption::Sealed(key) => {
            let verified = UnverifiedSuperblock::parse(bytes)?.verify(key, vol, None)?;
            Ok((verified.plain().clone(), Some(verified)))
        }
    }
}

/// The superblock of `base`, a base of a sealed chain (the open's step
/// 3): there, and verified under the chain's key for `base`. A base with
/// no `sb/0` is refused.
async fn base_superblock<S: ObjectStore>(
    store: &S,
    base: VolumeId,
    enc: &Encryption,
) -> Result<()> {
    match read_superblock(store, base, enc).await {
        Ok(_) => Ok(()),
        Err(EngineError::Store(skynbd_store::StoreError::NotFound(_))) => Err(
            EngineError::Corrupt(format!("the base {base} of the chain has no superblock")),
        ),
        Err(EngineError::Format(FormatError::PlainWhereSealed { .. }))
            if planted(Plant::MixedChain) =>
        {
            Ok(())
        }
        Err(e) => Err(e),
    }
}

/// Whether an open with `cfg` takes its commit's emap: never on an
/// encrypted volume (the engine plan's §1.8, Q8: an emap is not
/// authenticated), else as [`EngineConfig::use_emap`] says.
fn takes_emap(cfg: &EngineConfig) -> bool {
    cfg.use_emap && (!cfg.encryption.is_sealed() || planted(Plant::EmapTaken))
}

pub type Result<T> = std::result::Result<T, EngineError>;

#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// Seal threshold for the open segment (design D2).
    pub segment_max_bytes: u64,
    /// Logical shard size (design D3), chosen at create and recorded in
    /// the superblock: an engine that opens a volume adopts the volume's,
    /// whatever this says. A nonzero multiple of the sector. Tests shrink
    /// this to force multi-shard commits.
    ///
    /// A shard's tree holds at most [`MAX_SHARD_EXTENTS`] extents today
    /// (one level of internal nodes; deeper trees are not built), and a
    /// commit that would need more fails. A volume written in 4 KiB
    /// blocks never meets that limit with shards of at most 256 MiB, which
    /// is why SkyZFS is to create its volumes with 128 MiB shards (decided
    /// for M2.4).
    pub shard_bytes: u64,
    /// Fence epoch stamped into every commit this engine writes (design
    /// D-M5): the volume's lease epoch at acquisition. Fixed for the
    /// engine's lifetime — if the lease moves, this engine gets fenced
    /// and dies; the re-acquirer opens a fresh engine at the new epoch.
    /// 0 = unowned (single-node, tests).
    pub epoch: u64,
    /// Store GETs one `read` keeps in flight (issue #97 item 4). A read
    /// spanning N cold segments or CAS objects costs ~N / `read_fanout`
    /// round trips instead of N. 0 is treated as 1 (serial).
    pub read_fanout: usize,
    /// Node fetches and existence probes a tree walk keeps in flight
    /// (open, shard materialization, closure walks, `ensure`) — see
    /// [`WALK_CONCURRENCY`], the default. 0 is treated as 1.
    pub walk_concurrency: usize,
    /// Data GETs reads keep in flight together: the shared cap
    /// `read_fanout` alone is not, since requests on many connections (and
    /// many per connection, issue #97 item 3) each fan out. Default
    /// [`MAX_READ_GETS`]; 0 is treated as 1, and values above 65536 are
    /// clamped to it. Shared by every engine holding the same
    /// [`EngineConfig::read_gets`]; an engine without one gets its own.
    pub max_read_gets: usize,
    /// The data-GET permits this engine draws from. `None` (the default):
    /// its own `max_read_gets` of them. A served volume sets one with
    /// [`EngineConfig::share_read_gets`], and every engine opened from
    /// that config or its [`EngineConfig::tuning`] — the head, the
    /// snapshot/rpo/origin exports, snapshot-data and diff readers — draws
    /// from the same permits, so the cap holds for the volume's reads
    /// together, not per engine.
    pub read_gets: Option<ReadGets>,
    /// Whether an open takes its commit's emap (D-M7) when there is one.
    /// Nothing ties an emap's shard columns to the shard roots' hashes,
    /// so a shard materialized from one has none of its nodes checked
    /// (design D8: the read path checks commit and node hashes). `false`
    /// walks the tree instead, one GET per node as before D-M7, and each
    /// node is checked. The fetcher of a cache volume opens its base so
    /// (finding 4 of the review of M3.1b: option (a), which the lead
    /// chose). Default `true`. Never taken on an encrypted volume,
    /// whatever this says ([`Encryption::Sealed`]).
    pub use_emap: bool,
    /// What the engine expects of the volume's objects: plain (the
    /// default) or a verified volume key (the engine plan's §1.1). The
    /// expectation comes from outside the bucket; every open checks the
    /// volume's superblock against it before any other request, and the
    /// refs store's expectation against it before any request at all.
    pub encryption: Encryption,
}

/// A shared pool of data-GET permits ([`EngineConfig::read_gets`]).
#[derive(Debug, Clone)]
pub struct ReadGets(std::sync::Arc<tokio::sync::Semaphore>);

/// Two handles are equal when they are the same pool.
impl PartialEq for ReadGets {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

impl ReadGets {
    /// `max` permits, clamped to 1..=65536.
    pub fn new(max: usize) -> Self {
        Self(std::sync::Arc::new(tokio::sync::Semaphore::new(
            max.clamp(1, 1 << 16),
        )))
    }
}

/// The most extents one shard's tree holds: an internal node over leaves
/// of [`skynbd_format::MAX_NODE_ENTRIES`] each. See
/// [`EngineConfig::shard_bytes`].
pub const MAX_SHARD_EXTENTS: usize =
    skynbd_format::MAX_NODE_ENTRIES * skynbd_format::MAX_NODE_ENTRIES;

/// Upper bound for [`EngineConfig::read_fanout`] and
/// [`EngineConfig::walk_concurrency`]; larger values are clamped.
pub const MAX_FANOUT: usize = 256;

/// Default [`EngineConfig::max_read_gets`]: a volume's reads together
/// stay well under S3's ~5.5k GET/s per-prefix ceiling at typical
/// latencies, however many requests are in flight.
pub const MAX_READ_GETS: usize = 256;

impl EngineConfig {
    /// Only the fan-out knobs of `self` (and its shared GET permits, if
    /// any), on defaults: what an auxiliary reader of the volume — a
    /// snapshot-data or diff reader — takes from the volume's config
    /// without inheriting its geometry or fence epoch. (Prepared sessions
    /// read no data; they take only the walk width.) The encryption is
    /// carried: it is not geometry, and an auxiliary reader of an
    /// encrypted volume opened plain would only fail.
    pub fn tuning(&self) -> EngineConfig {
        let encryption = if planted(Plant::TuningDropsKey) {
            Encryption::Plain
        } else {
            self.encryption.clone()
        };
        EngineConfig {
            read_fanout: self.read_fanout,
            walk_concurrency: self.walk_concurrency,
            max_read_gets: self.max_read_gets,
            read_gets: self.read_gets.clone(),
            encryption,
            ..EngineConfig::default()
        }
    }

    /// Give this config one pool of `max_read_gets` permits, to be shared
    /// by every engine opened from it (and its [`Self::tuning`]). Kept if
    /// it already has one.
    pub fn share_read_gets(mut self) -> Self {
        if self.read_gets.is_none() {
            self.read_gets = Some(ReadGets::new(self.max_read_gets));
        }
        self
    }
}

/// Default [`EngineConfig::read_fanout`]: with NBD servicing many
/// requests per connection, 16 per read keeps a busy volume well under
/// S3's per-prefix GET ceiling while flattening a large cold read.
pub const READ_FANOUT: usize = 16;

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            segment_max_bytes: 8 << 20,
            shard_bytes: 1 << 30,
            epoch: 0,
            read_fanout: READ_FANOUT,
            walk_concurrency: WALK_CONCURRENCY,
            max_read_gets: MAX_READ_GETS,
            read_gets: None,
            use_emap: true,
            encryption: Encryption::Plain,
        }
    }
}

/// Overlay/committed map value: a target whose `DataRef` offsets are valid
/// at `lba0`. When `ExtentMap` splits a run, the clone keeps `lba0`, so a
/// reader recovers the correct offset as `offset + (run.start - lba0)`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Placed {
    lba0: u64,
    target: Target,
}

impl Placed {
    /// The target re-based to `at` (adjusting data offsets by the split).
    fn rebased(&self, at: u64) -> Target {
        let delta = at - self.lba0;
        match &self.target {
            Target::Zero => Target::Zero,
            Target::Data(DataRef::Seg { segment, offset }) => Target::Data(DataRef::Seg {
                segment: *segment,
                offset: offset + delta,
            }),
            Target::Data(DataRef::Cas { hash, offset }) => Target::Data(DataRef::Cas {
                hash: *hash,
                offset: offset + delta,
            }),
        }
    }
}

/// Namespace fall-through for clone volumes (CSI design §4.1 option A):
/// object keys resolve in the volume's own namespace first, then along
/// the base chain (nearest base first). Every object kind resolved this
/// way is content-addressed or ULID-unique, so the first hit is *the*
/// object. A location cache remembers where each key was found, so the
/// hot read path pays the miss round-trips once per object, not per IO.
pub(crate) struct Resolver {
    /// `vols[0]` is the volume itself; the rest is its base chain.
    vols: Vec<VolumeId>,
    cache: std::sync::RwLock<HashMap<String, usize>>,
    /// Fan-out of the walks resolved through this resolver
    /// ([`EngineConfig::walk_concurrency`]; ≥ 1). Carried here because
    /// every walk already takes the resolver, engine-owned or not.
    pub(crate) walk: usize,
}

impl Resolver {
    pub(crate) fn new(vol: VolumeId, base_chain: Vec<VolumeId>) -> Self {
        let mut vols = vec![vol];
        vols.extend(base_chain);
        Self {
            vols,
            cache: std::sync::RwLock::new(HashMap::new()),
            walk: WALK_CONCURRENCY,
        }
    }

    /// Set the walk fan-out, clamped to `1..=`[`MAX_FANOUT`].
    pub(crate) fn walk(mut self, n: usize) -> Self {
        self.walk = n.clamp(1, MAX_FANOUT);
        self
    }

    /// Build a resolver for a volume by loading its base chain from the
    /// store (maintenance entry points that have no engine in hand), each
    /// link under `enc`. On a sealed config the volume's own superblock is
    /// read and verified first, so that nothing but superblocks and bases
    /// is fetched before every superblock of the chain has passed (the
    /// engine plan's §1.2). A plain config reads no superblock, as before.
    pub(crate) async fn for_volume<S: ObjectStore>(
        store: &S,
        vol: VolumeId,
        enc: &Encryption,
    ) -> Result<Self> {
        if enc.is_sealed() {
            read_superblock(store, vol, enc).await?;
        }
        Ok(Self::new(vol, load_base_chain(store, vol, enc).await?))
    }

    fn is_clone(&self) -> bool {
        self.vols.len() > 1
    }

    pub(crate) fn own_vol(&self) -> VolumeId {
        self.vols[0]
    }

    /// GET with fall-through on `NotFound`. `make_key` builds the key for
    /// a given namespace; the cache is keyed by the own-namespace key.
    pub(crate) async fn get<S: ObjectStore>(
        &self,
        store: &S,
        make_key: &(dyn Fn(VolumeId) -> String + Sync),
        range: Option<Range<u64>>,
    ) -> Result<Bytes> {
        Ok(self.get_in(store, make_key, range).await?.1)
    }

    /// [`Resolver::get`], and the namespace the object was found in: the
    /// volume of the chain under whose prefix it is, which an encrypted
    /// segment's frames are opened under (the engine plan's §1.6).
    pub(crate) async fn get_in<S: ObjectStore>(
        &self,
        store: &S,
        make_key: &(dyn Fn(VolumeId) -> String + Sync),
        range: Option<Range<u64>>,
    ) -> Result<(VolumeId, Bytes)> {
        let own_key = make_key(self.vols[0]);
        let cached = self.cache.read().expect("lock").get(&own_key).copied();
        if let Some(i) = cached {
            let vol = self.vols[i];
            return Ok((vol, store.get(&make_key(vol), range).await?));
        }
        for (i, vol) in self.vols.iter().enumerate() {
            match store.get(&make_key(*vol), range.clone()).await {
                Ok(bytes) => {
                    if self.is_clone() {
                        self.cache.write().expect("lock").insert(own_key, i);
                    }
                    return Ok((*vol, bytes));
                }
                Err(skynbd_store::StoreError::NotFound(_)) if i + 1 < self.vols.len() => {}
                Err(e) => return Err(e.into()),
            }
        }
        unreachable!("loop returns on last namespace");
    }

    /// The commit named `hash`, whose bytes must hash to its name: a
    /// commit is content-addressed, and one whose bytes are another's
    /// is refused as `Corrupt` on every read, not only by fsck (design
    /// D8: the read path checks commit and node hashes).
    pub(crate) async fn get_commit<S: ObjectStore>(
        &self,
        store: &S,
        hash: &CommitHash,
    ) -> Result<Bytes> {
        let bytes = self.get(store, &|v| keys::commit(v, hash), None).await?;
        named_by(&bytes, hash, "commit")?;
        Ok(bytes)
    }

    /// The tree node named `hash`, checked as [`Resolver::get_commit`]
    /// checks a commit.
    pub(crate) async fn get_node<S: ObjectStore>(
        &self,
        store: &S,
        hash: &NodeHash,
    ) -> Result<Bytes> {
        // Copied, not borrowed, into the key closure: see `fetch_nodes`
        // on the `Send` bound of the walk.
        let hash = *hash;
        let bytes = self
            .get(store, &move |v| keys::node(v, &hash), None)
            .await?;
        named_by(&bytes, &hash, "node")?;
        Ok(bytes)
    }

    /// Like [`Resolver::get`], but also reports the key where the object
    /// was found (closure walks verify content addresses against it).
    pub(crate) async fn get_with_key<S: ObjectStore>(
        &self,
        store: &S,
        make_key: &(dyn Fn(VolumeId) -> String + Sync),
    ) -> Result<(String, Bytes)> {
        for (i, vol) in self.vols.iter().enumerate() {
            let k = make_key(*vol);
            match store.get(&k, None).await {
                Ok(bytes) => return Ok((k, bytes)),
                Err(skynbd_store::StoreError::NotFound(_)) if i + 1 < self.vols.len() => {}
                Err(e) => return Err(e.into()),
            }
        }
        unreachable!("loop returns on last namespace");
    }

    /// The first namespace's key under which the object exists, if any.
    pub(crate) async fn find<S: ObjectStore>(
        &self,
        store: &S,
        make_key: &(dyn Fn(VolumeId) -> String + Sync),
    ) -> Result<Option<String>> {
        for vol in &self.vols {
            let k = make_key(*vol);
            if store.exists(&k).await? {
                return Ok(Some(k));
            }
        }
        Ok(None)
    }
}

/// Fan-out for the tree walks. These walks are pure round-trip latency —
/// a 50 GiB volume's map is thousands of small nodes, and fetching them
/// one at a time costs tens of seconds against S3 while moving only a few
/// MiB. Ordered (`buffered`, not `buffer_unordered`) so a walk's output is
/// a function of the tree alone; well under S3's per-prefix request
/// ceiling even with several volumes opening at once. The default for
/// [`EngineConfig::walk_concurrency`].
pub const WALK_CONCURRENCY: usize = 32;

/// The words that end an [`EngineError::Corrupt`] of a commit or a node
/// whose bytes are not those its content address names (`named_by`):
/// what [`fails_its_hash`] reads (M4.5f, the uploader's
/// `auth_failures_hash`).
pub const ANOTHER_HASH: &str = "holds bytes of another hash";

/// Whether `e` is a commit or a node that failed its hash: an
/// [`EngineError::Corrupt`] of `named_by`, and no other.
pub fn fails_its_hash(e: &EngineError) -> bool {
    matches!(e, EngineError::Corrupt(why) if why.ends_with(ANOTHER_HASH))
}

/// What failed its authentication, where an error says that something
/// did (M4.5g): the kinds of the uploader's `auth_failures`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum AuthFailed {
    /// A segment's frame: its GCM tag.
    Frame,
    /// A sealed small object (the refs object, a manifest, a clone
    /// base): its GCM tag, or a plain object where a sealed one is
    /// expected.
    Object,
    /// A superblock: its MAC.
    Superblock,
    /// A commit or a node whose bytes are not those its hash names.
    Hash,
}

impl From<skyzfs_crypt::AuthKind> for AuthFailed {
    fn from(kind: skyzfs_crypt::AuthKind) -> Self {
        match kind {
            skyzfs_crypt::AuthKind::Frame => AuthFailed::Frame,
            skyzfs_crypt::AuthKind::Object => AuthFailed::Object,
            skyzfs_crypt::AuthKind::Superblock => AuthFailed::Superblock,
        }
    }
}

/// What failed its authentication in a format error, if anything did: a
/// tag or MAC, or a plain object where a sealed one is expected. A sealed
/// object where a plain one is expected is not (a plain volume's).
fn auth_failed_format(e: &skynbd_format::FormatError) -> Option<AuthFailed> {
    match e {
        skynbd_format::FormatError::Crypt(skyzfs_crypt::CryptError::Auth(kind)) => {
            Some((*kind).into())
        }
        skynbd_format::FormatError::PlainWhereSealed { .. } => Some(AuthFailed::Object),
        _ => None,
    }
}

/// What failed its authentication in `e`, if anything did (the daemon
/// plan's §1.10; M4.5g for the sweep's give-up). A refs object that could
/// not be encoded or sealed (`RefError::Encode`) is not: nothing was read.
/// A refs object refused at its opening (`RefError::Format`) is a sealed
/// object that failed, whatever refused it (its tag, a header too short,
/// a body that does not decode), as a start's check counts it: the error
/// does not tell a forger from a store's fault. The one exception is a
/// sealed refs object where a plain volume's is expected, which no
/// encrypted volume can meet and which is not one (a plain volume's).
pub fn auth_failed(e: &EngineError) -> Option<AuthFailed> {
    match e {
        EngineError::Crypt(skyzfs_crypt::CryptError::Auth(kind)) => Some((*kind).into()),
        EngineError::Format(f) => auth_failed_format(f),
        EngineError::Refs(skynbd_refs::RefError::Format(f)) => match f {
            FormatError::SealedWherePlain { .. } => None,
            f => auth_failed_format(f).or(Some(AuthFailed::Object)),
        },
        e if fails_its_hash(e) => Some(AuthFailed::Hash),
        _ => None,
    }
}

/// Whether `bytes` are the ones the content address `hash` names.
fn named_by(bytes: &[u8], hash: &[u8; 32], what: &str) -> Result<()> {
    if blake3::hash(bytes).as_bytes() == hash {
        Ok(())
    } else {
        let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
        Err(EngineError::Corrupt(format!(
            "the {what} {hex} {ANOTHER_HASH}"
        )))
    }
}

/// Fetch tree nodes concurrently, preserving `hashes` order. Resolution
/// still falls through the clone base chain per node, and each node's
/// bytes are checked against its name ([`Resolver::get_node`]).
pub(crate) async fn fetch_nodes<S: ObjectStore>(
    store: &S,
    resolver: &Resolver,
    hashes: &[NodeHash],
) -> Result<Vec<Bytes>> {
    use futures_util::stream::{StreamExt, TryStreamExt};
    futures_util::stream::iter(hashes.iter().copied().map(|h| async move {
        // `h` is copied into the future rather than borrowed: a closure
        // capturing a reference here makes the walk's `Send` bound
        // higher-ranked, which callers inside `tokio::spawn` cannot prove.
        resolver.get_node(store, &h).await
    }))
    .buffered(resolver.walk)
    .try_collect()
    .await
}

/// Steps 1 to 3 of every open (the engine plan's §1.2), and nothing
/// else: the refs store's expectation against the config's before any
/// request; `vol`'s superblock, checked as the config expects; the base
/// chain, each link (and on a sealed config each base's superblock)
/// checked. The caller reads the ref, and the commit, only after.
async fn opened<S: ObjectStore, R: RefStore>(
    store: &S,
    refs: &R,
    vol: VolumeId,
    cfg: &EngineConfig,
) -> Result<(Superblock, Resolver)> {
    refs_agree(&cfg.encryption, refs)?;
    if planted(Plant::ActBeforeMac) {
        let _ = refs.get(vol, "head").await;
    }
    let sb = read_superblock(store, vol, &cfg.encryption).await?;
    let chain = load_base_chain(store, vol, &cfg.encryption).await?;
    Ok((sb, Resolver::new(vol, chain).walk(cfg.walk_concurrency)))
}

/// A volume of `size` bytes in shards of `shard_bytes`, each a nonzero
/// multiple of the sector, or [`EngineError::InvalidIo`].
fn geometry(size: u64, shard_bytes: u64) -> Result<()> {
    if size == 0 || !size.is_multiple_of(SECTOR) {
        return Err(EngineError::InvalidIo(format!("bad volume size {size}")));
    }
    if shard_bytes == 0 || !shard_bytes.is_multiple_of(SECTOR) {
        return Err(EngineError::InvalidIo(format!(
            "bad shard size {shard_bytes}: a nonzero multiple of {SECTOR}"
        )));
    }
    Ok(())
}

/// Write `bytes` at `key` only where nothing is there: `None` where this
/// write made the object, else the bytes there.
async fn put_where_none<S: ObjectStore>(
    store: &S,
    key: &str,
    bytes: Vec<u8>,
) -> Result<Option<bytes::Bytes>> {
    match store
        .put_if(key, bytes.into(), skynbd_store::Precondition::IfNoneMatch)
        .await
    {
        Ok(_) => Ok(None),
        Err(skynbd_store::StoreError::PreconditionFailed(_)) => {
            Ok(Some(store.get(key, None).await?))
        }
        Err(e) => Err(e.into()),
    }
}

/// Load a volume's clone base chain (nearest base first) by following
/// the per-volume `base` objects. Cycle-guarded.
///
/// Each link is read as `enc` expects: a plain `base` by the plain
/// decoder; a sealed one opened under the key for `cur`, the volume
/// under whose prefix it was asked for (never a field of the object),
/// and then the base's own `sb/0`, verified under the key for the base
/// before the base's own `base` is read. So a sealed chain holds
/// encrypted volumes of the key's lineage only: a plain base, a base of
/// another key and a base with no superblock are refused. A plain chain
/// reads no base's superblock (the engine plan's Q6).
pub(crate) async fn load_base_chain<S: ObjectStore>(
    store: &S,
    vol: VolumeId,
    enc: &Encryption,
) -> Result<Vec<VolumeId>> {
    let mut chain = Vec::new();
    let mut seen = std::collections::HashSet::from([vol]);
    let mut cur = vol;
    loop {
        match store.get(&keys::clone_base(cur), None).await {
            Ok(bytes) => {
                let cb = match enc {
                    Encryption::Plain => CloneBase::decode(&bytes)?,
                    Encryption::Sealed(key) => CloneBase::open_sealed(&bytes, key, cur)?,
                };
                if !seen.insert(cb.base_vol) {
                    return Err(EngineError::Corrupt(format!(
                        "clone base cycle at {}",
                        cb.base_vol
                    )));
                }
                if enc.is_sealed() && !planted(Plant::BaseSbUnread) {
                    base_superblock(store, cb.base_vol, enc).await?;
                }
                chain.push(cb.base_vol);
                cur = cb.base_vol;
            }
            Err(skynbd_store::StoreError::NotFound(_)) => break,
            Err(e) => return Err(e.into()),
        }
    }
    Ok(chain)
}

/// A new segment's id: the time now and 80 random bits drawn from the
/// operating system at each call (getrandom(2) on Linux).
///
/// Not `Ulid::new`, whose random part comes from rand's thread generator:
/// its state is in the process's memory, so a fork or a virtual machine's
/// snapshot restored draws the same ids again, and the encryption design
/// (§3.3) keys each segment by its id, so an id must never name two
/// segments. Fails only where the system gives no random bytes.
pub fn new_segment_id() -> Result<SegmentId> {
    let mut random = [0u8; 10];
    getrandom::fill(&mut random)
        .map_err(|e| EngineError::NoRandomness(format!("a segment id: {e}")))?;
    let random = random
        .iter()
        .fold(0u128, |acc, b| (acc << 8) | u128::from(*b));
    Ok(SegmentId(ulid::Ulid::from_parts(now_ms(), random)))
}

/// The segment that writes go into until it seals. Its id is drawn at its
/// first write ([`new_segment_id`]), which can fail, so the engine holds
/// none while nothing is written into one.
struct OpenSegment {
    id: SegmentId,
    buf: BytesMut,
}

impl OpenSegment {
    fn new() -> Result<Self> {
        Ok(Self {
            id: new_segment_id()?,
            buf: BytesMut::new(),
        })
    }
}

/// The permits an engine's reads draw from: its config's shared pool,
/// or a pool of its own.
fn read_gets(cfg: &EngineConfig) -> std::sync::Arc<tokio::sync::Semaphore> {
    let pool = cfg
        .read_gets
        .clone()
        .unwrap_or_else(|| ReadGets::new(cfg.max_read_gets));
    pool.0
}

/// A store-resident piece of a read: `len` bytes at `offset` in `obj`,
/// destined for `out[dst..]` (see [`Engine::read`]).
struct ColdRange {
    obj: maintenance::DataKey,
    offset: u64,
    len: u64,
    dst: usize,
}

/// One GET of a read (see [`Engine::read`]): the pieces of `out` it fills,
/// all in `obj`'s bytes `[start, end)`, and `get`, the range asked of the
/// store for them: `[start, end)` itself on a plain volume, the frames
/// that hold it on an encrypted one.
struct Fetch {
    obj: maintenance::DataKey,
    start: u64,
    end: u64,
    get: Range<u64>,
    pieces: Vec<ColdRange>,
}

/// The GETs of a read's cold ranges. Plain: one per range, as before. On
/// an encrypted volume (the engine plan's §1.6) each range is widened to
/// the frames that hold it, and the ranges of one segment whose frames
/// share a frame are merged into one GET first, so that a frame is
/// fetched once per read; ranges in frames that only touch stay apart, as
/// plain ones do. A CAS piece on an encrypted volume is refused before
/// any GET.
fn fetches(cold: Vec<ColdRange>, enc: &Encryption) -> Result<Vec<Fetch>> {
    let Encryption::Sealed(key) = enc else {
        return Ok(cold
            .into_iter()
            .map(|c| Fetch {
                obj: c.obj,
                start: c.offset,
                end: c.offset + c.len,
                get: c.offset..c.offset + c.len,
                pieces: vec![c],
            })
            .collect());
    };
    let frame = key.frame();
    let mut widened = Vec::with_capacity(cold.len());
    // The plant: a CAS piece GET as a plain one.
    let mut cas = Vec::new();
    for c in cold {
        let maintenance::DataKey::Seg(segment) = c.obj else {
            if planted(Plant::CasAllowed) {
                cas.push(Fetch {
                    obj: c.obj,
                    start: c.offset,
                    end: c.offset + c.len,
                    get: c.offset..c.offset + c.len,
                    pieces: vec![c],
                });
                continue;
            }
            return Err(EngineError::Encrypted("a CAS extent"));
        };
        let frames = (frame.widen(c.offset..c.offset + c.len))
            .map_err(EngineError::Crypt)?
            .frames;
        widened.push((segment, frames, c));
    }
    widened.sort_by_key(|(segment, frames, _)| (*segment, frames.start));
    let mut merged: Vec<(SegmentId, u64, Fetch)> = Vec::with_capacity(widened.len());
    for (segment, frames, c) in widened {
        if let Some((seg, last_end, f)) = merged.last_mut() {
            let shares = *seg == segment && frames.start < *last_end;
            if shares && !planted(Plant::FramesFetchedTwice) {
                *last_end = (*last_end).max(frames.end);
                f.start = f.start.min(c.offset);
                f.end = f.end.max(c.offset + c.len);
                f.pieces.push(c);
                continue;
            }
        }
        let f = Fetch {
            obj: c.obj,
            start: c.offset,
            end: c.offset + c.len,
            get: 0..0,
            pieces: vec![c],
        };
        merged.push((segment, frames.end, f));
    }
    merged
        .into_iter()
        .map(|(_, _, mut f)| {
            f.get = if planted(Plant::ReadNotWidened) {
                f.start..f.end
            } else {
                (frame.widen(f.start..f.end))
                    .map_err(EngineError::Crypt)?
                    .stored
            };
            Ok(f)
        })
        .chain(cas.into_iter().map(Ok))
        .collect()
}

pub struct Engine<S, R> {
    store: S,
    refs: R,
    /// The engine-wide cap on in-flight data GETs
    /// ([`EngineConfig::max_read_gets`]), shared by every read.
    read_gets: std::sync::Arc<tokio::sync::Semaphore>,
    cfg: EngineConfig,
    vol_id: VolumeId,
    size: u64,
    /// The ref this engine commits to: "head" for volumes, a hidden
    /// "prepared/{id}" for prepared snapshots (design D12).
    target_ref: String,
    head: RefValue,
    head_commit: Commit,
    /// Committed state, fully materialized (M1 model).
    /// The volume's shard size, adopted from its superblock. Fixed for
    /// the volume's lifetime: the shard index is positional, so changing
    /// it would silently re-interpret every root already written.
    /// `EngineConfig::shard_bytes` only chooses it at create.
    shard_bytes: u64,
    committed: index::CommittedIndex,
    /// Un-committed writes since the last commit.
    overlay: ExtentMap<Placed>,
    /// `None` until a write after the last seal, commit or discard.
    open_seg: Option<OpenSegment>,
    /// Bytes of sealed segments not yet PUT, served for reads and PUT by
    /// [`Engine::put_sealed`] or the commit.
    pending_segments: HashMap<SegmentId, Bytes>,
    /// The keys of `pending_segments`, in the order they sealed.
    sealed_order: Vec<SegmentId>,
    /// Sealed segments already PUT by [`Engine::put_sealed`] and not yet
    /// committed, in the order they sealed. Their bytes are not held:
    /// reads of them go to the store. The next commit lists them first.
    stored_segments: Vec<skynbd_format::SegmentMeta>,
    /// The group the next commit records ([`Engine::set_group`]).
    next_group: Option<u64>,
    /// Own-namespace-first key resolution; falls through the clone base
    /// chain (design §4.1). Trivial (single namespace) for non-clones.
    resolver: Resolver,
}

impl<S: ObjectStore, R: RefStore> Engine<S, R> {
    // ---------------------------------------------------------- lifecycle

    /// Create a volume: superblock + empty commit + head ref (design §12).
    ///
    /// Plain configs only: the superblock is PUT unconditionally, which
    /// an encrypted volume's never is (the encryption note's B2). On a
    /// sealed config it is refused before any request,
    /// [`EngineError::Encrypted`]; [`Engine::create_reserved`] creates an
    /// encrypted volume on the superblock its create put there.
    pub async fn create_volume(
        store: S,
        refs: R,
        vol_id: VolumeId,
        size: u64,
        cfg: EngineConfig,
    ) -> Result<Self> {
        refs_agree(&cfg.encryption, &refs)?;
        if cfg.encryption.is_sealed() && !planted(Plant::UnconditionalSb) {
            return Err(EngineError::Encrypted(
                "create_volume writes its superblock unconditionally: create_reserved takes the one reserved",
            ));
        }
        geometry(size, cfg.shard_bytes)?;
        let sb = Superblock {
            vol_id,
            size,
            format_major: 1,
            created_at_ms: now_ms(),
            shard_bytes: cfg.shard_bytes,
        };
        store
            .put(&keys::superblock(vol_id, 0), sb.encode()?.into())
            .await?;
        let shard_bytes = cfg.shard_bytes;
        Self::created(store, refs, vol_id, size, shard_bytes, cfg).await
    }

    /// Create an encrypted volume on the superblock its create reserved
    /// (the engine plan's §1.3, B2): `sb/0` must be there and byte for
    /// byte `reserved`, and pass its parse and its MAC under the config's
    /// key for `vol_id`. Then the empty shard index, the first commit and
    /// the head's compare-and-swap from none (into the sealed refs
    /// object, at `seq` 1), as [`Engine::create_volume`] makes them, on
    /// the verified superblock's geometry, never the config's. It never
    /// PUTs `sb/0`, and a refused create writes nothing: no superblock
    /// reserved, another create's superblock there (another key, or
    /// another attempt's bytes), or one that does not verify.
    ///
    /// Sealed configs only: a plain config is refused
    /// ([`EngineError::InvalidIo`]) before any request.
    pub async fn create_reserved(
        store: S,
        refs: R,
        vol_id: VolumeId,
        reserved: &[u8],
        cfg: EngineConfig,
    ) -> Result<Self> {
        refs_agree(&cfg.encryption, &refs)?;
        let Encryption::Sealed(key) = &cfg.encryption else {
            return Err(EngineError::InvalidIo(
                "create_reserved takes an encrypted volume's superblock; a plain config creates with create_volume".into(),
            ));
        };
        let at = keys::superblock(vol_id, 0);
        let there = match store.get(&at, None).await {
            Ok(bytes) => bytes,
            Err(skynbd_store::StoreError::NotFound(_)) => {
                return Err(EngineError::InvalidIo(format!(
                    "no superblock is reserved at {at}"
                )))
            }
            Err(e) => return Err(e.into()),
        };
        if there[..] != *reserved {
            return Err(EngineError::VolumeExists(format!(
                "the superblock at {at} is another create's"
            )));
        }
        let sb = UnverifiedSuperblock::parse(&there)?
            .verify(key, vol_id, None)?
            .plain()
            .clone();
        geometry(sb.size, sb.shard_bytes)?;
        Self::created(store, refs, vol_id, sb.size, sb.shard_bytes, cfg).await
    }

    /// What a create makes after the superblock: the empty shard index,
    /// the first commit and the head from none.
    async fn created(
        store: S,
        refs: R,
        vol_id: VolumeId,
        size: u64,
        shard_bytes: u64,
        cfg: EngineConfig,
    ) -> Result<Self> {
        let shard_count = size.div_ceil(shard_bytes) as usize;
        let index = Node::ShardIndex(vec![None; shard_count]);
        let index_hash = index.content_hash()?;
        store
            .put(&keys::node(vol_id, &index_hash), index.encode()?.into())
            .await?;

        let commit = Commit {
            vol_id,
            parent: None,
            shard_index: index_hash,
            segments: vec![],
            flush_seq: 0,
            created_at_ms: now_ms(),
            kind: CommitKind::Checkpoint,
            group: None,
            epoch: cfg.epoch,
        };
        let commit_hash = commit.content_hash()?;
        store
            .put(&keys::commit(vol_id, &commit_hash), commit.encode()?.into())
            .await?;

        let head = match refs
            .compare_and_swap(vol_id, "head", None, Some(commit_hash))
            .await?
        {
            CasOutcome::Committed(Some(rv)) => rv,
            CasOutcome::Conflict(_) => return Err(EngineError::Conflict),
            CasOutcome::Committed(None) => unreachable!("created a value"),
        };

        let committed = index::CommittedIndex::empty(size, shard_bytes);
        let walk = cfg.walk_concurrency;
        Ok(Self {
            store,
            refs,
            read_gets: read_gets(&cfg),
            cfg,
            vol_id,
            size,
            target_ref: "head".to_string(),
            head,
            head_commit: commit,
            shard_bytes,
            committed,
            overlay: ExtentMap::new(),
            open_seg: None,
            pending_segments: HashMap::new(),
            sealed_order: vec![],
            stored_segments: vec![],
            next_group: None,
            resolver: Resolver::new(vol_id, vec![]).walk(walk),
        })
    }

    /// Create a fast clone (CSI design §4.1 option A): a new volume whose
    /// initial commit points at `base_commit`'s shard index — O(1) in
    /// data, true sharing. Reads fall through to the base namespace via
    /// the clone-base marker; new writes land in the clone's own.
    ///
    /// The caller must pin the source snapshot ref (holder
    /// `clone:<name>`) *before* calling this, so the source's GC cannot
    /// sweep the shared closure, and release the pin when the clone is
    /// deleted.
    ///
    /// Plain configs only: its superblock and clone base are PUT
    /// unconditionally, and on a sealed config it is refused before any
    /// request ([`EngineError::Encrypted`]); [`Engine::clone_volume_new`]
    /// is the one clone of an encrypted volume.
    pub async fn clone_volume(
        store: S,
        refs: R,
        vol_id: VolumeId,
        size: u64,
        base_vol: VolumeId,
        base_commit_hash: CommitHash,
        cfg: EngineConfig,
    ) -> Result<Self> {
        refs_agree(&cfg.encryption, &refs)?;
        if cfg.encryption.is_sealed() {
            return Err(EngineError::Encrypted(
                "clone_volume writes its superblock unconditionally: clone_volume_new writes it where there is none",
            ));
        }
        Self::clone_with(
            store,
            refs,
            vol_id,
            size,
            base_vol,
            base_commit_hash,
            cfg,
            false,
        )
        .await
    }

    /// [`Engine::clone_volume`], whose superblock and clone base are
    /// written only where there are none (a conditional write, design
    /// D8's note for M3.2): where one is there, it is taken only if it is
    /// what this clone writes, but for the time it was made (a clone of
    /// the same id cut off before its head), and otherwise the clone is
    /// refused with [`EngineError::VolumeExists`] and nothing written.
    /// The head is made by a compare-and-swap from none, as ever: where a
    /// head is there, [`EngineError::Conflict`]. The superblock is
    /// written and checked before the clone base, so a refusal over it
    /// writes no clone base.
    ///
    /// On a sealed config (the engine plan's §1.4) the source's superblock
    /// is verified under the key for `base_vol`, and its chain link by
    /// link, before anything else is read or written. The clone's
    /// superblock is [`VerifiedSuperblock::for_clone`] of the source's:
    /// its suite, F, lineage id, key id, KCV, generation and eight
    /// positions byte for byte, the clone's plain fields, MACed for
    /// `vol_id`. Its clone base is sealed for `vol_id`
    /// ([`CloneBase::seal`]), so that it cannot be moved to another clone
    /// of the lineage. A retried clone (Q12) takes a superblock there that
    /// verifies under the key for `vol_id` with this clone's size, format
    /// and shard size, whatever its slots and generation (the source's
    /// slots may have changed between the attempts); anything else there
    /// is [`EngineError::VolumeExists`]. A clone base there is taken where
    /// it opens sealed for `vol_id` and names this base and commit. The
    /// head goes into the clone's sealed refs object.
    pub async fn clone_volume_new(
        store: S,
        refs: R,
        vol_id: VolumeId,
        size: u64,
        base_vol: VolumeId,
        base_commit_hash: CommitHash,
        cfg: EngineConfig,
    ) -> Result<Self> {
        Self::clone_with(
            store,
            refs,
            vol_id,
            size,
            base_vol,
            base_commit_hash,
            cfg,
            true,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn clone_with(
        store: S,
        refs: R,
        vol_id: VolumeId,
        size: u64,
        base_vol: VolumeId,
        base_commit_hash: CommitHash,
        cfg: EngineConfig,
        conditional: bool,
    ) -> Result<Self> {
        refs_agree(&cfg.encryption, &refs)?;
        // The source's superblock first, checked as the config expects:
        // a plain config refuses an encrypted source here (an SSUP v3 is
        // `SealedWherePlain`), before anything is written; a sealed one
        // verifies it under the key for the source.
        let source = store.get(&keys::superblock(base_vol, 0), None).await?;
        let (base_sb, base_verified) = verify_superblock(&source, base_vol, &cfg.encryption)?;
        if size < base_sb.size {
            return Err(EngineError::InvalidIo(format!(
                "clone size {size} below source size {}; clones may only grow",
                base_sb.size
            )));
        }
        if !size.is_multiple_of(SECTOR) {
            return Err(EngineError::InvalidIo(format!("bad volume size {size}")));
        }

        // The base may itself be a clone: the new chain is base + its chain
        // (on a sealed config, each link's superblock verified).
        let mut base_chain = vec![base_vol];
        base_chain.extend(load_base_chain(&store, base_vol, &cfg.encryption).await?);
        let base_resolver =
            Resolver::new(base_vol, base_chain[1..].to_vec()).walk(cfg.walk_concurrency);
        let base_commit =
            Commit::decode(&base_resolver.get_commit(&store, &base_commit_hash).await?)?;

        // A clone's first commit points at the base's shard index
        // verbatim, so it must read that array on the base's grid. Its
        // geometry is inherited, not configured.
        let shard_bytes = base_sb.shard_bytes;
        let sb = Superblock {
            vol_id,
            size,
            format_major: 1,
            created_at_ms: now_ms(),
            shard_bytes,
        };
        let cb = CloneBase {
            base_vol,
            base_commit: base_commit_hash,
            created_at_ms: now_ms(),
        };
        // The bytes of both: plain, encoded; sealed (the engine plan's
        // §1.4), the clone's superblock made from the source's for the
        // clone's id and its base sealed for the clone.
        let (sb_bytes, cb_bytes) = match (&cfg.encryption, &base_verified) {
            (Encryption::Sealed(key), Some(source)) => {
                let sb_bytes = if planted(Plant::CloneSbCopied) {
                    source.bytes().to_vec()
                } else {
                    source.for_clone(key, sb.clone())?
                };
                (sb_bytes, cb.seal(key, vol_id)?)
            }
            (Encryption::Sealed(_), None) => {
                return Err(EngineError::Encrypted(
                    "a clone's source superblock that is not verified",
                ))
            }
            (Encryption::Plain, _) => (sb.encode()?, cb.encode()?),
        };
        if conditional {
            let key = keys::superblock(vol_id, 0);
            if let Some(there) = put_where_none(&store, &key, sb_bytes).await? {
                let there = match &cfg.encryption {
                    Encryption::Plain => Superblock::decode(&there)?,
                    // Taken only where it verifies under the key for this
                    // clone (Q12); its slots and generation may be other
                    // than this attempt's.
                    Encryption::Sealed(k) => match UnverifiedSuperblock::parse(&there)
                        .and_then(|u| u.verify(k, vol_id, None))
                    {
                        Ok(verified) => verified.plain().clone(),
                        Err(e) => {
                            return Err(EngineError::VolumeExists(format!(
                                "{key} is not this lineage's superblock for {vol_id}: {e}"
                            )))
                        }
                    },
                };
                let same = (
                    there.vol_id,
                    there.size,
                    there.format_major,
                    there.shard_bytes,
                ) == (sb.vol_id, sb.size, sb.format_major, sb.shard_bytes);
                if !same {
                    return Err(EngineError::VolumeExists(format!(
                        "{key} names volume {} of {} bytes in shards of {}, not this clone's",
                        there.vol_id, there.size, there.shard_bytes
                    )));
                }
            }
            let key = keys::clone_base(vol_id);
            if let Some(there) = put_where_none(&store, &key, cb_bytes).await? {
                let there = match &cfg.encryption {
                    Encryption::Plain => CloneBase::decode(&there)?,
                    Encryption::Sealed(k) => CloneBase::open_sealed(&there, k, vol_id)?,
                };
                if (there.base_vol, there.base_commit) != (cb.base_vol, cb.base_commit) {
                    return Err(EngineError::VolumeExists(format!(
                        "{key} names base volume {} at another commit, or another volume",
                        there.base_vol
                    )));
                }
            }
        } else {
            store
                .put(&keys::superblock(vol_id, 0), sb_bytes.into())
                .await?;
            store
                .put(&keys::clone_base(vol_id), cb_bytes.into())
                .await?;
        }

        // Initial commit: the base's shard index, verbatim. History starts
        // fresh (`parent: None`) — provenance lives in the clone-base
        // object, not the commit chain.
        let commit = Commit {
            vol_id,
            parent: None,
            shard_index: base_commit.shard_index,
            segments: vec![],
            flush_seq: 0,
            created_at_ms: now_ms(),
            kind: CommitKind::Import,
            group: None,
            epoch: cfg.epoch,
        };
        let commit_hash = commit.content_hash()?;
        store
            .put(&keys::commit(vol_id, &commit_hash), commit.encode()?.into())
            .await?;

        let head = match refs
            .compare_and_swap(vol_id, "head", None, Some(commit_hash))
            .await?
        {
            CasOutcome::Committed(Some(rv)) => rv,
            CasOutcome::Conflict(_) => return Err(EngineError::Conflict),
            CasOutcome::Committed(None) => unreachable!("created a value"),
        };

        let resolver = Resolver::new(vol_id, base_chain).walk(cfg.walk_concurrency);
        let (head_commit, committed) = load_commit_state(
            &store,
            &resolver,
            &commit_hash,
            size,
            shard_bytes,
            takes_emap(&cfg),
        )
        .await?;
        Ok(Self {
            store,
            refs,
            read_gets: read_gets(&cfg),
            cfg,
            vol_id,
            size,
            target_ref: "head".to_string(),
            head,
            head_commit,
            shard_bytes: sb.shard_bytes,
            committed,
            overlay: ExtentMap::new(),
            open_seg: None,
            pending_segments: HashMap::new(),
            sealed_order: vec![],
            stored_segments: vec![],
            next_group: None,
            resolver,
        })
    }

    /// Open from durable state: superblock, head commit, shard index —
    /// three reads, no closure walk (D-M8). Reachability is verified by
    /// `fsck`, not re-proven at every open; a broken closure surfaces at
    /// the read that touches it, as the store error it is.
    ///
    /// The order (the engine plan's §1.2): the refs store's expectation
    /// against the config's, before any request; the volume's `sb/0`,
    /// checked as the config expects (on a sealed config, its MAC);
    /// the base chain, each link and, on a sealed config, each base's
    /// superblock; only then the head from the refs store, and its
    /// commit.
    pub async fn open(store: S, refs: R, vol_id: VolumeId, cfg: EngineConfig) -> Result<Self> {
        let (sb, resolver) = opened(&store, &refs, vol_id, &cfg).await?;
        let head = refs
            .get(vol_id, "head")
            .await?
            .ok_or_else(|| EngineError::Corrupt("missing head ref".into()))?;
        let (head_commit, committed) = load_commit_state(
            &store,
            &resolver,
            &head.commit,
            sb.size,
            sb.shard_bytes,
            takes_emap(&cfg),
        )
        .await?;

        Ok(Self {
            store,
            refs,
            read_gets: read_gets(&cfg),
            cfg,
            vol_id,
            size: sb.size,
            target_ref: "head".to_string(),
            head,
            head_commit,
            shard_bytes: sb.shard_bytes,
            committed,
            overlay: ExtentMap::new(),
            open_seg: None,
            pending_segments: HashMap::new(),
            sealed_order: vec![],
            stored_segments: vec![],
            next_group: None,
            resolver,
        })
    }

    /// Open an engine bound to an arbitrary existing ref (prepared
    /// snapshots, design D12). Commits CAS that ref.
    pub async fn open_ref(
        store: S,
        refs: R,
        vol_id: VolumeId,
        ref_name: &str,
        cfg: EngineConfig,
    ) -> Result<Self> {
        let (sb, resolver) = opened(&store, &refs, vol_id, &cfg).await?;
        let head = refs
            .get(vol_id, ref_name)
            .await?
            .ok_or_else(|| EngineError::Corrupt(format!("missing ref {ref_name}")))?;
        let (head_commit, committed) = load_commit_state(
            &store,
            &resolver,
            &head.commit,
            sb.size,
            sb.shard_bytes,
            takes_emap(&cfg),
        )
        .await?;
        Ok(Self {
            store,
            refs,
            read_gets: read_gets(&cfg),
            cfg,
            vol_id,
            size: sb.size,
            target_ref: ref_name.to_string(),
            head,
            head_commit,
            shard_bytes: sb.shard_bytes,
            committed,
            overlay: ExtentMap::new(),
            open_seg: None,
            pending_segments: HashMap::new(),
            sealed_order: vec![],
            stored_segments: vec![],
            next_group: None,
            resolver,
        })
    }

    /// Open a read-only view of an arbitrary commit — the serving path
    /// for snapshot exports (design §7.3: snapshot reads walk immutable
    /// trees and never touch the writer). Any `commit()` on this engine
    /// fails with `Conflict` by construction (sentinel generation).
    pub async fn open_at_commit(
        store: S,
        refs: R,
        vol_id: VolumeId,
        commit_hash: CommitHash,
        cfg: EngineConfig,
    ) -> Result<Self> {
        let (sb, resolver) = opened(&store, &refs, vol_id, &cfg).await?;
        let (commit, committed) = load_commit_state(
            &store,
            &resolver,
            &commit_hash,
            sb.size,
            sb.shard_bytes,
            takes_emap(&cfg),
        )
        .await?;
        Ok(Self {
            store,
            refs,
            read_gets: read_gets(&cfg),
            cfg,
            vol_id,
            size: sb.size,
            target_ref: "head".to_string(),
            head: RefValue {
                commit: commit_hash,
                generation: u64::MAX,
            },
            head_commit: commit,
            shard_bytes: sb.shard_bytes,
            committed,
            overlay: ExtentMap::new(),
            open_seg: None,
            pending_segments: HashMap::new(),
            sealed_order: vec![],
            stored_segments: vec![],
            next_group: None,
            resolver,
        })
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn flush_seq(&self) -> u64 {
        self.head_commit.flush_seq
    }

    /// The volume's shard size: the one recorded at create.
    pub fn shard_bytes(&self) -> u64 {
        self.shard_bytes
    }

    /// The group the head's commit records ([`Engine::set_group`]); `None`
    /// for a commit made with none.
    pub fn head_group(&self) -> Option<u64> {
        self.head_commit.group
    }

    /// The parent the head's commit records; `None` for a volume's first
    /// commit. SkyZFS's uploader reads it to know whether head descends
    /// from a `cache` volume's base by one commit (M3.1c).
    pub fn head_parent(&self) -> Option<CommitHash> {
        self.head_commit.parent
    }

    /// The parent commit `hash` of this volume records, as
    /// [`Engine::commit_group`] reads its group: one read of the commit's
    /// object. A commit that is not there is an error.
    pub async fn commit_parent(&self, hash: &CommitHash) -> Result<Option<CommitHash>> {
        let bytes = self.resolver.get_commit(&self.store, hash).await?;
        Ok(Commit::decode(&bytes)?.parent)
    }

    /// The group commit `hash` of this volume records
    /// ([`Engine::set_group`]); `None` for a commit made with none. One
    /// read of the commit's object, found through the volume's base chain
    /// as every read is. For a caller whose engine is behind head and
    /// cannot be opened again, since it holds writes: SkyZFS's uploader,
    /// after a commit that failed, to know whether head is still the
    /// cut's (F1 of #122's review). A commit that is not there is an
    /// error.
    pub async fn commit_group(&self, hash: &CommitHash) -> Result<Option<u64>> {
        let bytes = self.resolver.get_commit(&self.store, hash).await?;
        Ok(Commit::decode(&bytes)?.group)
    }

    /// Bytes of written data this engine holds in memory: the open
    /// segment's and those of the sealed segments not yet PUT
    /// ([`Engine::put_sealed`]).
    pub fn held_segment_bytes(&self) -> u64 {
        self.open_seg.as_ref().map_or(0, |s| s.buf.len() as u64)
            + self
                .pending_segments
                .values()
                .map(|b| b.len() as u64)
                .sum::<u64>()
    }

    /// The commit this engine currently serves.
    pub fn head_commit_hash(&self) -> CommitHash {
        self.head.commit
    }

    pub fn vol_id(&self) -> VolumeId {
        self.vol_id
    }

    pub(crate) fn refs(&self) -> &R {
        &self.refs
    }

    /// [`EngineError::Encrypted`] of `what` on an encrypted volume: a
    /// path that is plain-only (an emap, a CAS object, the old gc; the
    /// engine plan's §1.8) refuses before any request rather than run
    /// plain.
    fn plain_only(&self, what: &'static str) -> Result<()> {
        if self.cfg.encryption.is_sealed() {
            Err(EngineError::Encrypted(what))
        } else {
            Ok(())
        }
    }

    /// `manifest`'s bytes as this volume stores them: SSNP v1 plain, SSNP
    /// v2 sealed for the volume on an encrypted one (the engine plan's
    /// §1.9). Every snapshot manifest the engine writes goes through it.
    pub(crate) fn manifest_bytes(&self, manifest: &SnapshotManifest) -> Result<Vec<u8>> {
        Ok(snapshot_manifest_bytes(&self.cfg.encryption, manifest)?)
    }

    /// This engine's walk fan-out ([`EngineConfig::walk_concurrency`]).
    pub(crate) fn walk_concurrency(&self) -> usize {
        self.resolver.walk
    }

    pub(crate) fn store(&self) -> &S {
        &self.store
    }

    // ---------------------------------------------------------- snapshots

    /// Create snapshot `name` (design §9.1, D10): force a commit, PUT the
    /// manifest, then CAS-create `snap/<name>`. Manifest-before-ref
    /// ordering guarantees a ref never dangles (§9.1). O(1) beyond the
    /// forced commit: on a clean volume this writes exactly one object.
    ///
    /// On an encrypted volume the manifest is sealed
    /// ([`snapshot_manifest_bytes`]) and no emap is written (the engine
    /// plan's §1.8, Q8: an emap is not authenticated).
    pub async fn snapshot_create(&mut self, name: &str) -> Result<(SnapId, CommitHash)> {
        validate_snapshot_name(name)?;
        let ref_name = format!("snap/{name}");
        if self.refs.get(self.vol_id, &ref_name).await?.is_some() {
            return Err(EngineError::SnapshotExists(name.to_string()));
        }

        let commit_hash = self.commit(CommitKind::SnapshotForced).await?;

        let snap_id = SnapId(ulid::Ulid::new());
        let manifest = SnapshotManifest {
            snap_id,
            vol_id: self.vol_id,
            ref_name: ref_name.clone(),
            commit: commit_hash,
            // Lineage arrives with diff/send (M5) and ingestion (M6).
            parent_snap: None,
            kind: SnapKind::Manual,
            created_at_ms: now_ms(),
        };
        self.store
            .put(
                &keys::snapshot(self.vol_id, snap_id),
                self.manifest_bytes(&manifest)?.into(),
            )
            .await?;

        match self
            .refs
            .compare_and_swap(self.vol_id, &ref_name, None, Some(commit_hash))
            .await?
        {
            CasOutcome::Committed(_) if self.cfg.encryption.is_sealed() => {
                Ok((snap_id, commit_hash))
            }
            CasOutcome::Committed(_) => {
                // The D-M7 cadence: each snapshot leaves its commit's
                // materialized map behind, so this snapshot's export —
                // and the head, until it moves — opens in one GET.
                // Best-effort: the snapshot is published either way.
                if let Err(e) = self.write_emap().await {
                    tracing::warn!(volume = %self.vol_id, error = %e, "emap write failed");
                }
                Ok((snap_id, commit_hash))
            }
            // Lost a race: the manifest is harmless garbage (GC, §10).
            CasOutcome::Conflict(_) => Err(EngineError::SnapshotExists(name.to_string())),
        }
    }

    /// List snapshots as `(name, commit)` from the ref store.
    pub async fn snapshot_list(&self) -> Result<Vec<(String, CommitHash)>> {
        let mut out: Vec<(String, CommitHash)> = self
            .refs
            .list(self.vol_id)
            .await?
            .into_iter()
            .filter_map(|(name, rv)| {
                name.strip_prefix("snap/")
                    .map(|n| (n.to_string(), rv.commit))
            })
            .collect();
        out.sort();
        Ok(out)
    }

    /// Delete snapshot `name`: the ref goes away now; space returns at GC
    /// (design D4, §9.6). TODO(M6): refuse while pinned (I8).
    pub async fn snapshot_delete(&mut self, name: &str) -> Result<()> {
        let ref_name = format!("snap/{name}");
        let holders = self.refs.pins(self.vol_id, &ref_name).await?;
        if !holders.is_empty() {
            return Err(EngineError::Pinned(format!(
                "{name} (holders: {holders:?})"
            )));
        }
        let Some(cur) = self.refs.get(self.vol_id, &ref_name).await? else {
            return Err(EngineError::SnapshotNotFound(name.to_string()));
        };
        match self
            .refs
            .compare_and_swap(self.vol_id, &ref_name, Some(cur), None)
            .await?
        {
            CasOutcome::Committed(_) => Ok(()),
            CasOutcome::Conflict(_) => Err(EngineError::Conflict),
        }
    }

    /// Alias snapshot `from` under a second name `to` (CSI 6h-2: a
    /// generation snapshot published by the agent cycle gains the
    /// CSI-requested name). The alias is a full snapshot ref to the
    /// *same commit* — it lists, serves, clones, and deletes like any
    /// snapshot, and either name keeps the commit's closure alive for
    /// GC. Manifest-before-ref ordering as in [`Self::snapshot_create`].
    /// Idempotent when `to` already points at `from`'s commit.
    pub async fn snapshot_alias(&mut self, from: &str, to: &str) -> Result<CommitHash> {
        validate_snapshot_name(to)?;
        let from_ref = format!("snap/{from}");
        let Some(src) = self.refs.get(self.vol_id, &from_ref).await? else {
            return Err(EngineError::SnapshotNotFound(from.to_string()));
        };
        let to_ref = format!("snap/{to}");
        if let Some(cur) = self.refs.get(self.vol_id, &to_ref).await? {
            if cur.commit == src.commit {
                return Ok(src.commit);
            }
            return Err(EngineError::SnapshotExists(to.to_string()));
        }
        let manifest = SnapshotManifest {
            snap_id: SnapId(ulid::Ulid::new()),
            vol_id: self.vol_id,
            ref_name: to_ref.clone(),
            commit: src.commit,
            parent_snap: None,
            kind: SnapKind::Manual,
            created_at_ms: now_ms(),
        };
        // The plant: an SSNP v1 on an encrypted volume.
        let bytes = if planted(Plant::ManifestPlain) {
            manifest.encode()?
        } else {
            self.manifest_bytes(&manifest)?
        };
        self.store
            .put(&keys::snapshot(self.vol_id, manifest.snap_id), bytes.into())
            .await?;
        match self
            .refs
            .compare_and_swap(self.vol_id, &to_ref, None, Some(src.commit))
            .await?
        {
            CasOutcome::Committed(_) => Ok(src.commit),
            CasOutcome::Conflict(_) => Err(EngineError::SnapshotExists(to.to_string())),
        }
    }

    /// CAS the head to a snapshot's commit (design §9.6). Refuses with
    /// un-flushed writes (no silent data loss). Connection-level fencing
    /// of live writers is the API layer's job (design §17 open question).
    /// A group set for the next commit ([`Engine::set_group`]) is cleared:
    /// the commits after a rollback are not the cut it was set for.
    pub async fn rollback(&mut self, name: &str) -> Result<CommitHash> {
        if !self.overlay.is_empty() {
            return Err(EngineError::DirtyRollback);
        }
        let ref_name = format!("snap/{name}");
        let Some(snap) = self.refs.get(self.vol_id, &ref_name).await? else {
            return Err(EngineError::SnapshotNotFound(name.to_string()));
        };

        let (commit, committed) = load_commit_state(
            &self.store,
            &self.resolver,
            &snap.commit,
            self.size,
            self.shard_bytes,
            takes_emap(&self.cfg),
        )
        .await?;
        let new_head = match self
            .refs
            .compare_and_swap(self.vol_id, "head", Some(self.head), Some(snap.commit))
            .await?
        {
            CasOutcome::Committed(Some(rv)) => rv,
            CasOutcome::Conflict(_) => return Err(EngineError::Conflict),
            CasOutcome::Committed(None) => unreachable!("swapped in a value"),
        };

        self.head = new_head;
        self.head_commit = commit;
        self.committed = committed;
        self.overlay = ExtentMap::new();
        self.pending_segments.clear();
        self.sealed_order.clear();
        self.stored_segments.clear();
        self.next_group = None;
        self.open_seg = None;
        Ok(snap.commit)
    }

    /// Whether [`Engine::rpo_advance`] would be a no-op: nothing
    /// un-committed and the `rpo` ref already at head. Needs only `&self`,
    /// so a periodic caller can check under a shared lock and take the
    /// exclusive one only when there is something to advance.
    pub async fn rpo_is_current(&self) -> Result<bool> {
        if !self.overlay.is_empty() {
            return Ok(false);
        }
        let cur = self.refs.get(self.vol_id, "rpo").await?;
        Ok(cur.is_some_and(|rv| rv.commit == self.head.commit))
    }

    /// Advance the `rpo` ref (design §9.3): same snapshot path with
    /// `ref_name = "rpo"`, replacing the previous manifest's ref. No-ops
    /// when nothing changed since the current rpo commit.
    pub async fn rpo_advance(&mut self) -> Result<Option<CommitHash>> {
        let cur = self.refs.get(self.vol_id, "rpo").await?;
        if self.overlay.is_empty() {
            if let Some(rv) = cur {
                if rv.commit == self.head.commit {
                    return Ok(None);
                }
            }
        }
        let commit_hash = self.commit(CommitKind::SnapshotForced).await?;
        if let Some(rv) = cur {
            if rv.commit == commit_hash {
                return Ok(None);
            }
        }

        let snap_id = SnapId(ulid::Ulid::new());
        let manifest = SnapshotManifest {
            snap_id,
            vol_id: self.vol_id,
            ref_name: "rpo".to_string(),
            commit: commit_hash,
            parent_snap: None,
            kind: SnapKind::Rpo,
            created_at_ms: now_ms(),
        };
        self.store
            .put(
                &keys::snapshot(self.vol_id, snap_id),
                self.manifest_bytes(&manifest)?.into(),
            )
            .await?;
        match self
            .refs
            .compare_and_swap(self.vol_id, "rpo", cur, Some(commit_hash))
            .await?
        {
            CasOutcome::Committed(_) => Ok(Some(commit_hash)),
            CasOutcome::Conflict(_) => Err(EngineError::Conflict),
        }
    }

    /// Drop every un-committed byte (overlay, pending segments). The
    /// transactional-apply error path (design §9.4: a torn stream changes
    /// nothing) and abort flows use this; acked-but-unflushed NBD writes
    /// are the caller's responsibility to fence first. A group set for the
    /// next commit ([`Engine::set_group`]) goes with the writes: the cut it
    /// was set for is given up.
    pub fn discard_uncommitted(&mut self) {
        self.overlay = ExtentMap::new();
        self.pending_segments.clear();
        self.sealed_order.clear();
        self.stored_segments.clear();
        self.next_group = None;
        self.open_seg = None;
    }

    /// True when no un-committed writes exist.
    pub fn is_clean(&self) -> bool {
        self.overlay.is_empty()
    }

    // ---------------------------------------------------------------- emap

    /// Write the head commit's materialized extent map (design D-M7):
    /// `emap/{hex(head)}`, the object that turns the next open's
    /// thousands of node GETs into one. Called on clean unstage and on
    /// the snapshot cadence, never per commit — the object is the size
    /// of the whole map. Requires a clean overlay: the map must state
    /// exactly what the head commit states.
    pub async fn write_emap(&self) -> Result<()> {
        self.plain_only("write_emap: an emap is not authenticated")?;
        if !self.overlay.is_empty() {
            return Err(EngineError::DirtyEmap);
        }
        let (objects, shards) = self.committed.to_emap(&self.store, &self.resolver).await?;
        let bytes =
            skynbd_format::encode_emap(self.head.commit, self.shard_bytes, objects, shards)?;
        self.store
            .put(&keys::emap(self.vol_id, &self.head.commit), bytes.into())
            .await?;
        Ok(())
    }

    // ------------------------------------------------------------------ gc

    /// Mark-and-sweep GC (design §10). Runs with the engine held, so no
    /// commit can race the sweep (single-writer model; epochs arrive with
    /// M6 ingestion — see maintenance module docs). Requires a clean
    /// overlay so the head ref covers all acked state (I6).
    pub async fn gc(&mut self) -> Result<GcReport> {
        // The plant: the old gc on an encrypted volume.
        if !planted(Plant::OldGcAllowed) {
            self.plain_only("the old gc would delete every sealed manifest")?;
        }
        if !self.overlay.is_empty() {
            return Err(EngineError::DirtyGc);
        }
        let refs = self.refs.list(self.vol_id).await?;
        let ref_names: std::collections::HashSet<String> =
            refs.iter().map(|(n, _)| n.clone()).collect();

        let mut live: std::collections::HashSet<String> = std::collections::HashSet::new();
        live.insert(keys::superblock(self.vol_id, 0));
        // Clone provenance is permanent state, never garbage.
        live.insert(keys::clone_base(self.vol_id));
        // The walk doubles as the repack measurement (task 15f): every
        // live (segment, offset, len) slice, unioned ACROSS refs — two
        // snapshots referencing the same slice count it once — against
        // the totals the introducing commits recorded.
        let mut seg_ranges: std::collections::BTreeMap<skynbd_types::SegmentId, Vec<(u64, u64)>> =
            std::collections::BTreeMap::new();
        let mut seg_totals: std::collections::HashMap<skynbd_types::SegmentId, u64> =
            std::collections::HashMap::new();
        for (_, rv) in &refs {
            let c = maintenance::closure(&self.store, &self.resolver, &rv.commit, false).await?;
            for k in c.keys {
                live.insert(k);
            }
            for (seg, off, len) in c.seg_slices {
                seg_ranges.entry(seg).or_default().push((off, len));
            }
            for m in c.seg_meta {
                seg_totals.insert(m.id, m.len);
            }
        }

        // EnsureObject promises (design §10.2 resurrection rule): every
        // prepared session's pending CAS set is a root.
        for (_key, bytes) in self.refs.meta_list(self.vol_id, "prepared/").await? {
            if let Ok(pm) = postcard::from_bytes::<crate::prepared::PreparedMeta>(&bytes) {
                for h in pm.pending_cas {
                    live.insert(keys::cas_object(self.vol_id, &h));
                }
            }
        }

        // Manifests stay live while their ref exists (design §9.1: a ref
        // never dangles; a deleted ref tombstones its manifest).
        let snap_prefix = format!("{}snap/", keys::volume_prefix(self.vol_id));
        for key in self.store.list(&snap_prefix).await? {
            let bytes = self.store.get(&key, None).await?;
            match skynbd_format::SnapshotManifest::decode(&bytes) {
                Ok(m) if ref_names.contains(&m.ref_name) => {
                    live.insert(key);
                }
                // A sealed manifest this plain reader cannot open would
                // be skipped and so deleted: refused, before any delete.
                Err(e @ FormatError::SealedWherePlain { .. }) => return Err(e.into()),
                _ => {}
            }
        }

        // An emap lives exactly as long as the commit that names it
        // (D-M7): derive the live emap keys from the live commit keys.
        let commit_prefix = format!("{}commit/", keys::volume_prefix(self.vol_id));
        let emap_prefix = format!("{}emap/", keys::volume_prefix(self.vol_id));
        let live_emaps: Vec<String> = live
            .iter()
            .filter_map(|k| k.strip_prefix(&commit_prefix))
            .map(|hex| format!("{emap_prefix}{hex}"))
            .collect();
        live.extend(live_emaps);

        let mut swept = 0usize;
        for sub in ["seg/", "node/", "commit/", "obj/", "snap/", "emap/"] {
            let prefix = format!("{}{}", keys::volume_prefix(self.vol_id), sub);
            for key in self.store.list(&prefix).await? {
                if !live.contains(&key) {
                    self.store.delete(&key).await?;
                    swept += 1;
                }
            }
        }
        // Merge each segment's slices into disjoint ranges; the sum is
        // its live bytes. `total_bytes` is None when the introducing
        // commit was thinned while slivers remain — the exact shape a
        // repack pass exists to collect.
        let segments = seg_ranges
            .into_iter()
            .map(|(seg, mut ranges)| {
                ranges.sort_unstable();
                let mut live_bytes = 0u64;
                let mut cur: Option<(u64, u64)> = None;
                for (start, len) in ranges {
                    let end = start + len;
                    match &mut cur {
                        Some((_, ce)) if start <= *ce => *ce = (*ce).max(end),
                        _ => {
                            if let Some((cs, ce)) = cur.take() {
                                live_bytes += ce - cs;
                            }
                            cur = Some((start, end));
                        }
                    }
                }
                if let Some((cs, ce)) = cur {
                    live_bytes += ce - cs;
                }
                maintenance::SegmentLiveness {
                    segment: seg.to_string(),
                    total_bytes: seg_totals.get(&seg).copied(),
                    live_bytes,
                }
            })
            .collect();
        Ok(GcReport {
            refs_scanned: refs.len(),
            live_objects: live.len(),
            swept_objects: swept,
            segments,
        })
    }

    /// The sweep of a SkyZFS volume (M4.4, [`sweep`] module docs):
    /// roots from one version of the refs object as `policy` reads them,
    /// the age rule on the store's clock, the DELETEs top-down under one
    /// limit, each asked of `gate`. Refused while this engine holds
    /// anything not committed: writes in its overlay, or segments sealed
    /// or PUT that no commit names yet (they are in no root).
    pub async fn sweep(
        &mut self,
        policy: &dyn sweep::RootPolicy,
        params: &sweep::SweepParams,
        gate: &dyn sweep::Gate,
    ) -> Result<sweep::SweepReport> {
        let dirty = !self.overlay.is_empty()
            || !self.stored_segments.is_empty()
            || !self.pending_segments.is_empty();
        if dirty && !params.plants.has(sweep::Plants::DIRTY_SWEPT) {
            return Err(EngineError::DirtyGc);
        }
        Ok(sweep::sweep(
            &self.store,
            &self.refs,
            &self.resolver,
            self.vol_id,
            &self.cfg.encryption,
            policy,
            params,
            gate,
        )
        .await)
    }

    // ----------------------------------------------------------------- io

    fn check_io(&self, off: u64, len: u64) -> Result<()> {
        if len == 0 {
            return Err(EngineError::InvalidIo("zero-length io".into()));
        }
        if !off.is_multiple_of(SECTOR) || !len.is_multiple_of(SECTOR) {
            return Err(EngineError::InvalidIo(format!(
                "unaligned io off={off} len={len}"
            )));
        }
        if off.checked_add(len).is_none_or(|end| end > self.size) {
            return Err(EngineError::InvalidIo(format!(
                "io out of bounds off={off} len={len} size={}",
                self.size
            )));
        }
        Ok(())
    }

    /// NBD WRITE (design §7.1): ack after overlay insert; durability at
    /// the next flush (D1). The first write into a new open segment
    /// draws its id ([`new_segment_id`]), and fails with
    /// [`EngineError::NoRandomness`], having changed nothing, where the
    /// system gives no random bytes.
    pub fn write(&mut self, off: u64, data: &[u8]) -> Result<()> {
        self.check_io(off, data.len() as u64)?;
        let seg = match &mut self.open_seg {
            Some(seg) => seg,
            None => self.open_seg.insert(OpenSegment::new()?),
        };
        let seg_off = seg.buf.len() as u64;
        seg.buf.extend_from_slice(data);
        let (segment, sealing) = (seg.id, seg.buf.len() as u64 >= self.cfg.segment_max_bytes);
        self.overlay.insert(
            off,
            data.len() as u64,
            Placed {
                lba0: off,
                target: Target::Data(DataRef::Seg {
                    segment,
                    offset: seg_off,
                }),
            },
        );
        if sealing {
            self.seal_open_segment();
        }
        Ok(())
    }

    /// Ingestion attach (design §9A.3): map a range onto a CAS object.
    /// Alignment/bounds validated; object existence is verified at
    /// publish (closure walk) rather than per-attach.
    pub fn attach_cas(
        &mut self,
        off: u64,
        len: u64,
        hash: [u8; 32],
        obj_offset: u64,
    ) -> Result<()> {
        self.plain_only("attach_cas: a CAS object is not sealed")?;
        self.check_io(off, len)?;
        self.overlay.insert(
            off,
            len,
            Placed {
                lba0: off,
                target: Target::Data(DataRef::Cas {
                    hash,
                    offset: obj_offset,
                }),
            },
        );
        Ok(())
    }

    /// NBD TRIM / WRITE_ZEROES (design §7.1): both map to `Zero` extents.
    pub fn write_zeroes(&mut self, off: u64, len: u64) -> Result<()> {
        self.check_io(off, len)?;
        self.overlay.insert(
            off,
            len,
            Placed {
                lba0: off,
                target: Target::Zero,
            },
        );
        Ok(())
    }

    /// NBD READ (design §7.2): overlay over committed; holes read zero.
    ///
    /// Two passes (issue #97 item 4): resolve every run first — copying
    /// open/pending-segment bytes in place and coalescing store-resident
    /// pieces that are contiguous both in their object and in `out` into
    /// one ranged GET — then fetch those up to
    /// [`EngineConfig::read_fanout`] at a time. A large cold read pays
    /// ~N / fan-out round trips, not N chained ones.
    ///
    /// On an encrypted volume each GET asks for the frames that hold its
    /// pieces, pieces that share a frame in one GET, and opens them under
    /// the namespace the segment was found in; a frame that fails its tag,
    /// or stored bytes that end before the plaintext asked, are
    /// [`EngineError::Crypt`], never other bytes (the engine plan's §1.6).
    pub async fn read(&self, off: u64, len: u64) -> Result<Vec<u8>> {
        self.check_io(off, len)?;
        let mut out = vec![0u8; len as usize];
        let mut cold: Vec<ColdRange> = Vec::new();
        for run in self.overlay.query(off, len) {
            let dst = (run.start - off) as usize;
            match run.value {
                Some(placed) => {
                    self.place(placed.rebased(run.start), run.len, dst, &mut out, &mut cold);
                }
                None => {
                    // Not written since last commit: consult the committed
                    // index, which materializes the touched shards.
                    for crun in self
                        .committed
                        .query(&self.store, &self.resolver, run.start, run.len)
                        .await?
                    {
                        if let Some(target) = crun.value {
                            let dst = (crun.start - off) as usize;
                            self.place(target, crun.len, dst, &mut out, &mut cold);
                        } // None = hole = already zero
                    }
                }
            }
        }
        self.read_cold(cold, &mut out).await?;
        Ok(out)
    }

    /// The second pass of [`Engine::read`]: the store-resident pieces
    /// `cold` fetched (on an encrypted volume, widened to their frames,
    /// merged where they share one, and opened, [`fetches`]) and each
    /// copied into `out[dst..]`. On byte ranges: a piece's offset and
    /// length are any bytes of its object, which is how the widened read
    /// is tested at every byte about a frame's edge and a segment's end
    /// (the engine's own I/O is in sectors).
    async fn read_cold(&self, cold: Vec<ColdRange>, out: &mut [u8]) -> Result<()> {
        use futures_util::stream::StreamExt;
        let (store, resolver) = (&self.store, &self.resolver);
        let (gets, enc) = (&self.read_gets, &self.cfg.encryption);
        let planned = fetches(cold, enc)?;
        let mut fetched = futures_util::stream::iter(planned.into_iter().map(|f| async move {
            // `f` moves into the future and the key closure captures a
            // copy: borrowing it would make the `Send` bound higher-ranked
            // (see `fetch_nodes`), and the NBD server services reads
            // inside spawned tasks.
            let obj = f.obj;
            // The engine-wide cap: whatever this read's own fan-out, all
            // reads together hold at most `max_read_gets` GETs.
            let _permit = gets.acquire().await.expect("read_gets is never closed");
            let (namespace, bytes) = resolver
                .get_in(store, &move |v| obj.key(v), Some(f.get))
                .await?;
            let namespace = if planted(Plant::NamespaceOwn) {
                resolver.own_vol()
            } else {
                namespace
            };
            // An encrypted segment's frames are opened under the namespace
            // the object was found in: a clone reads its base's segments
            // under the base's id, which they were sealed for.
            let data = match (enc, obj) {
                (Encryption::Sealed(key), maintenance::DataKey::Seg(segment)) => Bytes::from(
                    key.open_segment_range(
                        &skynbd_format::crypt_id(namespace),
                        &segment.0.to_bytes(),
                        f.start..f.end,
                        &bytes,
                    )
                    .map_err(EngineError::Crypt)?,
                ),
                _ => bytes,
            };
            if data.len() as u64 != f.end - f.start {
                return Err(EngineError::Corrupt(format!(
                    "short ranged read: {} of {} bytes",
                    data.len(),
                    f.end - f.start
                )));
            }
            Ok((f.pieces, f.start, data))
        }))
        .buffer_unordered(self.cfg.read_fanout.clamp(1, MAX_FANOUT));
        while let Some(one) = fetched.next().await {
            let (pieces, start, data) = one?;
            for p in pieces {
                let at = (p.offset - start) as usize;
                out[p.dst..p.dst + p.len as usize].copy_from_slice(&data[at..at + p.len as usize]);
            }
        }
        Ok(())
    }

    /// First pass of [`Engine::read`] for one already-rebased target:
    /// zero and in-memory data are settled now; store-resident data is
    /// queued in `cold`, merged into the previous entry when it simply
    /// continues it (runs arrive in ascending `dst` order).
    fn place(
        &self,
        target: Target,
        len: u64,
        dst: usize,
        out: &mut [u8],
        cold: &mut Vec<ColdRange>,
    ) {
        let (obj, offset) = match target {
            Target::Zero => return, // out pre-zeroed
            Target::Data(DataRef::Seg { segment, offset }) => {
                let open = self.open_seg.as_ref().filter(|s| s.id == segment);
                let src = if let Some(open) = open {
                    Some(&open.buf[..])
                } else {
                    self.pending_segments.get(&segment).map(|b| &b[..])
                };
                if let Some(src) = src {
                    out[dst..dst + len as usize]
                        .copy_from_slice(&src[offset as usize..(offset + len) as usize]);
                    return;
                }
                (maintenance::DataKey::Seg(segment), offset)
            }
            Target::Data(DataRef::Cas { hash, offset }) => {
                (maintenance::DataKey::Cas(hash), offset)
            }
        };
        if let Some(last) = cold.last_mut() {
            if last.obj == obj
                && last.offset + last.len == offset
                && last.dst + last.len as usize == dst
            {
                last.len += len;
                return;
            }
        }
        cold.push(ColdRange {
            obj,
            offset,
            len,
            dst,
        });
    }

    /// Allocation runs for `BLOCK_STATUS` (design §8.3): `(len, allocated)`
    /// covering `[off, off+len)` in order, adjacent same-status runs
    /// merged. Holes *and* explicit `Zero` extents report unallocated —
    /// both read as zeros, which is what `base:allocation` describes.
    pub async fn block_status(&self, off: u64, len: u64) -> Result<Vec<(u64, bool)>> {
        self.check_io(off, len)?;
        let mut raw: Vec<(u64, bool)> = Vec::new();
        for run in self.overlay.query(off, len) {
            match run.value {
                Some(p) => raw.push((run.len, matches!(p.target, Target::Data(_)))),
                None => {
                    for c in self
                        .committed
                        .query(&self.store, &self.resolver, run.start, run.len)
                        .await?
                    {
                        raw.push((c.len, matches!(c.value, Some(Target::Data(_)))));
                    }
                }
            }
        }
        let mut out: Vec<(u64, bool)> = Vec::new();
        for (l, a) in raw {
            match out.last_mut() {
                Some(last) if last.1 == a => last.0 += l,
                _ => out.push((l, a)),
            }
        }
        Ok(out)
    }

    // ------------------------------------------------------------- commit

    fn seal_open_segment(&mut self) {
        let Some(seg) = self.open_seg.take() else {
            return;
        };
        if seg.buf.is_empty() {
            return;
        }
        self.pending_segments.insert(seg.id, seg.buf.freeze());
        self.sealed_order.push(seg.id);
    }

    /// PUT every sealed segment not yet in the store, in the order they
    /// sealed, and drop its bytes from memory (SkyZFS M2.4: the first
    /// upload of a whole volume is not held in memory until its commit).
    /// The overlay still points into each segment: reads of it go to the
    /// store from now on, and the next commit lists it without a second
    /// PUT. The open segment stays open; it is PUT once it has sealed, by
    /// a later call or by the commit.
    ///
    /// A failed PUT ends the call: that segment and those sealed after it
    /// keep their bytes, and the next call or the commit PUTs them. Each
    /// segment moves from the sealed to the PUT the moment its PUT ends,
    /// with no wait between, so a call dropped at a PUT (a time limit
    /// around it) leaves every segment in one list or the other and none
    /// in both.
    ///
    /// A segment PUT and never committed (the process died, or the writes
    /// were discarded) is an orphan for GC, as a failed commit's segments
    /// are. This engine's [`Engine::gc`] refuses to run while it has
    /// uncommitted writes. A GC through another handle on the volume
    /// would sweep segments PUT early and not yet committed, since no
    /// ref's tree reaches them: a GC on a volume with an upload under way
    /// must hold the volume's lease or wait for the upload (the review of
    /// #110; for M4's GC).
    pub async fn put_sealed(&mut self) -> Result<()> {
        while let Some(&id) = self.sealed_order.first() {
            let meta = self.put_segment(id, &self.pending_segments[&id]).await?;
            self.sealed_order.remove(0);
            self.pending_segments.remove(&id);
            self.stored_segments.push(meta);
        }
        Ok(())
    }

    /// PUT segment `id`, whose plaintext is `plain`, and return its
    /// [`skynbd_format::SegmentMeta`], of the bytes stored (the engine
    /// plan's §1.5; review N4): the one place that PUTs a segment, for
    /// `put_sealed` and the commit alike.
    ///
    /// Plain: the plaintext, with `put`, as always. Encrypted: the
    /// segment sealed under this volume's namespace (deterministic, so a
    /// commit made again seals the same bytes) and PUT only where nothing
    /// is (`IfNoneMatch`, Q10). A 412 is settled by reading the object
    /// there back whole and comparing it with the bytes sent, never
    /// opening it: equal, an earlier attempt landed and its reply was
    /// lost, and the segment counts as PUT; different, the id was drawn
    /// twice, [`EngineError::SegmentIdReused`], and the commit fails with
    /// the head unmoved and the writes kept.
    async fn put_segment(
        &self,
        id: SegmentId,
        plain: &Bytes,
    ) -> Result<skynbd_format::SegmentMeta> {
        let key = keys::segment(self.vol_id, id);
        let Encryption::Sealed(lineage) = &self.cfg.encryption else {
            self.store.put(&key, plain.clone()).await?;
            return Ok(segment_meta(id, plain));
        };
        let namespace = skynbd_format::crypt_id(self.vol_id);
        let stored = Bytes::from(
            (lineage.seal_segment(&namespace, &id.0.to_bytes(), plain))
                .map_err(EngineError::Crypt)?,
        );
        let meta = if planted(Plant::PlaintextSegMeta) {
            segment_meta(id, plain)
        } else {
            segment_meta(id, &stored)
        };
        if planted(Plant::SegPutOverwrite) {
            self.store.put(&key, stored).await?;
            return Ok(meta);
        }
        let precondition = skynbd_store::Precondition::IfNoneMatch;
        match self.store.put_if(&key, stored.clone(), precondition).await {
            Ok(_) => Ok(meta),
            Err(skynbd_store::StoreError::PreconditionFailed(_)) => {
                if planted(Plant::Seg412Taken) {
                    return Ok(meta);
                }
                if self.store.get(&key, None).await? == stored {
                    Ok(meta)
                } else {
                    Err(EngineError::SegmentIdReused(id))
                }
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Record `group` in the next commit this engine makes (Commit v2's
    /// `group`). SkyZFS records there the ZFS transaction group of the cut
    /// the commit uploads (M2.4). It is for that commit alone: a commit
    /// that lands clears it, and one that fails keeps it for the commit
    /// made again. `None` clears it. While a group is set, a commit is
    /// made even with nothing written since the last one.
    ///
    /// The group is not carried over to later commits, so that no commit
    /// claims a cut's group it was not made for (the conservative reading
    /// of the M2.4 plan, which names a setter and not its lifetime). For
    /// the same reason [`Engine::discard_uncommitted`] and
    /// [`Engine::rollback`] clear it.
    ///
    /// While a group is set, [`Engine::is_clean`], `rpo_is_current`,
    /// `rollback` and `gc` still ask only whether anything is written: a
    /// group with nothing written counts as clean, although `commit` is
    /// then not a no-op.
    pub fn set_group(&mut self, group: Option<u64>) {
        self.next_group = group;
    }

    /// The single durability path (design §6.3). Maps NBD FLUSH/FUA.
    /// No-ops (returning the current head) when nothing changed and no
    /// group is set ([`Engine::set_group`]).
    pub async fn commit(&mut self, kind: CommitKind) -> Result<CommitHash> {
        self.commit_inner(kind, None::<fn(CommitHash) -> Vec<RefOp>>)
            .await
    }

    /// [`Engine::commit`], with `ops` applied in the same refs transaction
    /// as the swap of the ref this engine commits to: the swap and the
    /// ops land together or not at all (design D13). SkyZFS puts the
    /// cut's identity there, in the meta row `skyzfs/cut` (M2.4). The ops
    /// may not touch that ref ([`EngineError::InvalidIo`], before anything
    /// is written). A commit with ops is made even with nothing written
    /// since the last one: the ops are what it records. So is one with an
    /// empty list of ops: `commit_with(kind, vec![])` is never a no-op.
    ///
    /// When the ref moved, the error is [`EngineError::Conflict`]; when
    /// one of `ops` did not hold, [`EngineError::OpConflict`]. After any
    /// error the engine keeps its writes and its group for the commit
    /// made again. No error proves that nothing landed: a reply lost
    /// after the swap leaves this commit as the head, and so does an S3
    /// retry of a conditional PUT that had landed, which answers 412 and
    /// reads as `Conflict`. A caller that must know reads the ref or its
    /// row again (the review of #110).
    pub async fn commit_with(&mut self, kind: CommitKind, ops: Vec<RefOp>) -> Result<CommitHash> {
        self.own_ref_untouched(&ops)?;
        self.commit_inner(kind, Some(move |_| ops)).await
    }

    /// [`Engine::commit_with`], with the ops made by `ops` from the hash
    /// of the commit they land with, which is known only once the commit
    /// is built: SkyZFS's cut row names the commit that holds the cut (F1
    /// of the review of #122). `ops` is called once, after the commit's
    /// objects are PUT and before the swap. Ops that touch the engine's
    /// ref are refused then ([`EngineError::InvalidIo`]): nothing is
    /// swapped, and the objects PUT are referenced by no ref.
    pub async fn commit_naming<F>(&mut self, kind: CommitKind, ops: F) -> Result<CommitHash>
    where
        F: FnOnce(CommitHash) -> Vec<RefOp> + Send,
    {
        self.commit_inner(kind, Some(ops)).await
    }

    /// [`EngineError::InvalidIo`] where one of `ops` swaps the ref this
    /// engine commits to.
    fn own_ref_untouched(&self, ops: &[RefOp]) -> Result<()> {
        match ops.iter().find_map(|op| match op {
            RefOp::CasRef { name, .. } if *name == self.target_ref => Some(name),
            _ => None,
        }) {
            Some(own) => Err(EngineError::InvalidIo(format!(
                "the ops of a commit may not swap {own:?}, the ref it commits to"
            ))),
            None => Ok(()),
        }
    }

    /// [`Engine::commit`] (`ops: None`: the swap alone, by compare and
    /// swap, as always), or [`Engine::commit_with`] and
    /// [`Engine::commit_naming`] (`Some`: the swap and the ops, made from
    /// the commit's hash, in one transaction).
    async fn commit_inner<F>(&mut self, kind: CommitKind, ops: Option<F>) -> Result<CommitHash>
    where
        F: FnOnce(CommitHash) -> Vec<RefOp> + Send,
    {
        if self.overlay.is_empty() && self.next_group.is_none() && ops.is_none() {
            return Ok(self.head.commit);
        }
        self.seal_open_segment();

        // 1. PUT the segments not yet PUT, recording integrity metadata
        //    (D9). Those `put_sealed` PUT come first: they sealed first.
        let mut seg_metas = self.stored_segments.clone();
        for id in &self.sealed_order {
            seg_metas.push(self.put_segment(*id, &self.pending_segments[id]).await?);
        }

        // 2. Group the overlay by shard, splitting runs that straddle a
        //    boundary — a shard is the unit the tree and the committed
        //    index are both rewritten in.
        let mut overlay_by_shard: std::collections::BTreeMap<usize, Vec<Extent>> =
            std::collections::BTreeMap::new();
        for (start, len, placed) in self.overlay.iter() {
            let mut cursor = start;
            while cursor < start + len {
                let no = (cursor / self.shard_bytes) as usize;
                let stop = ((no as u64 + 1) * self.shard_bytes).min(start + len);
                let e = Extent::new(cursor, stop - cursor, placed.rebased(cursor))
                    .map_err(|e| EngineError::Corrupt(e.to_string()))?;
                overlay_by_shard.entry(no).or_default().push(e);
                cursor = stop;
            }
        }

        // 3. Rewrite touched shards as content-addressed nodes.
        let shard_count = self.size.div_ceil(self.shard_bytes) as usize;
        // The previous index may live in the base namespace (fresh clone).
        let index_hash = self.head_commit.shard_index;
        let old_index_bytes = self.resolver.get_node(&self.store, &index_hash).await?;
        let Node::ShardIndex(mut shard_roots) = Node::decode(&old_index_bytes)? else {
            return Err(EngineError::Corrupt(
                "shard index is not a ShardIndex node".into(),
            ));
        };
        // Growth is legitimate — a clone may be larger than its base, and
        // it starts from the base's index. Shrinkage is not: `resize`
        // would *truncate*, dropping roots and the extents under them,
        // and GC would then reclaim what they referenced. That can only
        // mean the stored geometry and this engine's disagree, which the
        // superblock is supposed to make impossible.
        if shard_roots.len() > shard_count {
            return Err(EngineError::Corrupt(format!(
                "shard index has {} roots but this volume's geometry implies \
                 {shard_count}; refusing to truncate",
                shard_roots.len()
            )));
        }
        shard_roots.resize(shard_count, None);

        // Each touched shard is rewritten from its own extents merged with
        // the overlay's — one sweep over one shard, rather than rebuilding
        // the whole map. `merge` coalesces as it goes (design §7.2): the
        // overlay records one extent per IO, so a sequential writer would
        // otherwise leave one per IO forever, and extent count multiplies
        // leaf nodes, open-walk width and resident memory. The merge is
        // maximal and deterministic, which makes the tree a function of
        // content rather than write history — so equal content yields
        // equal nodes and dedupes across snapshots.
        let mut rebuilt: Vec<(usize, Vec<Extent>, Option<NodeHash>)> =
            Vec::with_capacity(overlay_by_shard.len());
        for (shard_no, overlay) in overlay_by_shard {
            let base = self
                .committed
                .extents(shard_no, &self.store, &self.resolver)
                .await?;
            let merged = index::merge(&base, &overlay);
            let root = self.write_shard_nodes(&merged).await?;
            shard_roots[shard_no] = root;
            rebuilt.push((shard_no, merged, root));
        }
        // Untouched shards are shared, not copied.
        let folded = self.committed.with_shards(rebuilt)?;

        // 4. PUT new shard index + commit object.
        let index = Node::ShardIndex(shard_roots);
        let index_hash = index.content_hash()?;
        self.store
            .put(
                &keys::node(self.vol_id, &index_hash),
                index.encode()?.into(),
            )
            .await?;

        let commit = Commit {
            vol_id: self.vol_id,
            parent: Some(self.head.commit),
            shard_index: index_hash,
            segments: seg_metas,
            flush_seq: self.head_commit.flush_seq + 1,
            created_at_ms: now_ms(),
            kind,
            group: self.next_group,
            epoch: self.cfg.epoch,
        };
        let commit_hash = commit.content_hash()?;
        self.store
            .put(
                &keys::commit(self.vol_id, &commit_hash),
                commit.encode()?.into(),
            )
            .await?;

        // 5. CAS the head ref — the visibility point (I1, I2) — alone, or
        //    with the caller's ops in one transaction.
        let new_head = match ops {
            None => match self
                .refs
                .compare_and_swap(
                    self.vol_id,
                    &self.target_ref,
                    Some(self.head),
                    Some(commit_hash),
                )
                .await?
            {
                CasOutcome::Committed(Some(rv)) => rv,
                CasOutcome::Conflict(actual) => return Err(self.ref_moved(actual)),
                CasOutcome::Committed(None) => unreachable!("swapped in a value"),
            },
            Some(ops) => {
                let ops = ops(commit_hash);
                self.own_ref_untouched(&ops)?;
                let mut txn = Vec::with_capacity(ops.len() + 1);
                txn.push(RefOp::CasRef {
                    name: self.target_ref.clone(),
                    expected: Some(self.head),
                    new_commit: Some(commit_hash),
                });
                txn.extend(ops);
                match self.refs.transact(self.vol_id, txn).await? {
                    // The generation a store assigns is the store contract
                    // (`expected.generation + 1`), as `ActingRefStore`
                    // reconstructs it.
                    TxnOutcome::Committed => RefValue {
                        commit: commit_hash,
                        generation: self.head.generation + 1,
                    },
                    TxnOutcome::Conflict {
                        op_index: 0,
                        actual,
                    } => return Err(self.ref_moved(actual)),
                    TxnOutcome::Conflict { op_index, .. } => {
                        return Err(EngineError::OpConflict {
                            op_index: op_index - 1,
                        })
                    }
                }
            }
        };

        // 6. Only now adopt the new state (a failure above leaves acked
        //    state untouched and the head unmoved — I7).
        self.head = new_head;
        self.head_commit = commit;
        self.committed = folded;
        self.overlay = ExtentMap::new();
        self.pending_segments.clear();
        self.sealed_order.clear();
        self.stored_segments.clear();
        self.next_group = None;
        Ok(commit_hash)
    }

    /// The error of a commit whose ref moved behind this engine. The
    /// conflict names both sides: the error itself is one opaque line
    /// ("head CAS conflict"), and when this fired in CI the logs could not
    /// say whose commit had moved the ref; the hashes identify the
    /// foreign writer.
    fn ref_moved(&self, actual: Option<RefValue>) -> EngineError {
        tracing::warn!(
            vol = %self.vol_id.0,
            target = %self.target_ref,
            expected = ?(&self.head.commit[..4], self.head.generation),
            actual = ?actual.as_ref().map(|a| (&a.commit[..4], a.generation)),
            "head CAS conflict: the ref moved behind this engine handle"
        );
        EngineError::Conflict
    }

    /// Serialize one shard's extents into leaf/internal nodes; returns the
    /// shard root hash (None for an empty shard).
    async fn write_shard_nodes(&self, extents: &[Extent]) -> Result<Option<NodeHash>> {
        if extents.is_empty() {
            return Ok(None);
        }
        let mut leaf_refs: Vec<(u64, NodeHash)> = Vec::new();
        for chunk in extents.chunks(skynbd_format::MAX_NODE_ENTRIES) {
            let leaf = Node::leaf_from_extents(chunk)?;
            let hash = leaf.content_hash()?;
            self.store
                .put(&keys::node(self.vol_id, &hash), leaf.encode()?.into())
                .await?;
            leaf_refs.push((chunk[0].lba_start, hash));
        }
        if leaf_refs.len() == 1 {
            return Ok(Some(leaf_refs[0].1));
        }
        if leaf_refs.len() > skynbd_format::MAX_NODE_ENTRIES {
            // 256 × 256 extents per shard exceeded — deeper trees are M2+.
            return Err(EngineError::Corrupt(format!(
                "shard needs {} leaves; deeper trees not yet implemented",
                leaf_refs.len()
            )));
        }
        let internal = Node::Internal(leaf_refs);
        let hash = internal.content_hash()?;
        self.store
            .put(&keys::node(self.vol_id, &hash), internal.encode()?.into())
            .await?;
        Ok(Some(hash))
    }
}

/// A sealed segment's integrity metadata (design D9), as its commit
/// records it.
fn segment_meta(id: SegmentId, bytes: &Bytes) -> skynbd_format::SegmentMeta {
    skynbd_format::SegmentMeta {
        id,
        len: bytes.len() as u64,
        blake3: *blake3::hash(bytes).as_bytes(),
    }
}

/// Size recorded in a volume's superblock (provisioners default clone
/// sizes from the source without opening an engine).
pub async fn volume_size<S: ObjectStore>(store: &S, vol: VolumeId) -> Result<u64> {
    let sb = Superblock::decode(&store.get(&keys::superblock(vol, 0), None).await?)?;
    Ok(sb.size)
}

/// Load a commit and the *unmaterialized* index over its shard roots —
/// three object reads regardless of volume size (design D-M8). Shared by
/// `open`, `open_ref`, `open_at_commit`, `clone_volume`, and `rollback`.
///
/// Nothing walks the closure here: shards materialize on first touch, and
/// reachability is `fsck`'s job (I1 is *established* by the commit
/// sequence and *verified* at publish and by fsck — §6.2). Resolution
/// still falls through the clone base chain for every object.
async fn load_commit_state<S: ObjectStore>(
    store: &S,
    resolver: &Resolver,
    commit_hash: &CommitHash,
    size: u64,
    shard_bytes: u64,
    use_emap: bool,
) -> Result<(Commit, index::CommittedIndex)> {
    let commit_bytes = resolver.get_commit(store, commit_hash).await?;
    let commit = Commit::decode(&commit_bytes)?;

    let index_bytes = resolver.get_node(store, &commit.shard_index).await?;
    let Node::ShardIndex(shards) = Node::decode(&index_bytes)? else {
        return Err(EngineError::Corrupt(
            "shard index is not a ShardIndex node".into(),
        ));
    };
    let index = index::CommittedIndex::from_roots(size, shard_bytes, shards)?;
    // The D-M7 shortcut: one GET for the commit's materialized map,
    // where materializing from the tree costs a GET per node. Absent or
    // unusable → the walk, exactly as before; the emap can make an open
    // faster, never wrong and never failing.
    // Not taken where the config says so ([`EngineConfig::use_emap`]).
    if !use_emap {
        return Ok((commit, index));
    }
    let index = match load_emap(store, resolver, commit_hash, shard_bytes).await {
        Ok(Some(src)) => index.with_emap(src),
        Ok(None) => index,
        Err(e) => {
            tracing::warn!(error = %e, "emap unusable; opens will walk the tree");
            index
        }
    };
    Ok((commit, index))
}

/// Fetch and verify a commit's emap object, if present.
async fn load_emap<S: ObjectStore>(
    store: &S,
    resolver: &Resolver,
    commit_hash: &CommitHash,
    shard_bytes: u64,
) -> Result<Option<index::EmapSource>> {
    let hash = *commit_hash;
    let raw = match resolver
        .get(store, &move |v| keys::emap(v, &hash), None)
        .await
    {
        Ok(bytes) => bytes,
        Err(EngineError::Store(skynbd_store::StoreError::NotFound(_))) => return Ok(None),
        Err(e) => return Err(e),
    };
    let header = skynbd_format::decode_emap_header(&raw)?;
    if header.commit != *commit_hash {
        return Err(EngineError::Corrupt(
            "emap names a different commit than its key".into(),
        ));
    }
    if header.shard_bytes != shard_bytes {
        return Err(EngineError::Corrupt(format!(
            "emap shard grid {} disagrees with the volume's {shard_bytes}",
            header.shard_bytes
        )));
    }
    Ok(Some(index::EmapSource::new(header, raw)?))
}

pub(crate) fn validate_snapshot_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= 128
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if ok {
        Ok(())
    } else {
        Err(EngineError::InvalidIo(format!(
            "bad snapshot name {name:?}: 1-128 chars of [A-Za-z0-9._-]"
        )))
    }
}

pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
