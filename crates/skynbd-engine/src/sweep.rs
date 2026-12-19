//! The sweep of a SkyZFS volume (M4.4, `docs/skyzfs-m4-gc-design.md`):
//! a mark from roots read in one version of the refs object, the age
//! rule on the store's clock, and DELETEs top-down, phase by phase, in
//! parallel, under one limit on the whole stop.
//!
//! [`crate::Engine::gc`] stays SkyNBD's: its roots are refs alone, it
//! deletes bottom-up and one key at a time. This module is the sweep the
//! design note specifies; the roots themselves (which rows name which
//! commits) are the caller's ([`RootPolicy`]), since the rows' formats
//! are SkyZFS's and not the engine's.
//!
//! **The mark** (§3 of the note). The refs object is read once
//! ([`skynbd_refs::RefStore::rows`]; rows not read as one version are
//! refused). The reference time is the `LastModified` of exactly the
//! volume's `refs` key, listed right before the rows (§4; a time no
//! later than the rows' version, so that a reader that renews between
//! the two reads is never judged expired: finding 1 of Codex's review
//! of #313): a listing with no such entry, or one with no time, gives
//! the sweep up. The
//! policy turns the rows into roots; a rowless pin of a clone is
//! resolved here, by the commit that clone's `base` object names where
//! it names this volume, and refuses the sweep otherwise. Every commit
//! listed at or after the reference less the margin is a root too (a
//! young commit), and one whose closure cannot be walked gives the
//! sweep up. The walk remembers every node it has marked, across roots,
//! so that a node shared by many roots is fetched once (§9), and it
//! probes no data object: only `fsck` needs that.
//!
//! **The DELETEs** (§4). Only keys under `snap/`, `skyzfs/manifest/`,
//! `commit/`, `node/` and `seg/` of the volume's own prefix are
//! candidates, and only those not live and listed with a time older than
//! the reference less the margin. They go in four phases, top-down:
//! manifests, commits, nodes, segments; within a phase up to
//! [`SweepParams::concurrency`] are in flight, each with its own time
//! limit ([`SweepParams::delete_limit`]). **A phase begins only once
//! every DELETE of the one before has succeeded**: a DELETE given up,
//! refused by the gate or failed ends the sweep after its phase, so that
//! every commit left in the store keeps its whole closure, whatever
//! stopped the sweep. The whole stop, mark and DELETEs, has one limit
//! ([`SweepParams::limit`]): past it the DELETEs not yet sent are given
//! up. A sweep writes nothing, so a sweep run again is idempotent; and
//! it never resumes from an old mark.
//!
//! **The gate** ([`Gate`]) is asked before each DELETE is sent: the
//! uploader's says no once the lease left, measured on a monotonic
//! clock, is under the margin, or a renewal is unsure (§4, "the lease
//! margin"). It is told of each DELETE answered, which is where the
//! test-hooks build's `--kill-at-sweep` dies.
//!
//! **The dead slices** (§6): for each live segment, the union *L*ₛ of
//! its slices the roots reach, against its size *T*ₛ from the listing;
//! *D* = Σ (*T*ₛ − *L*ₛ) over live segments whose size is known. On an
//! encrypted volume the listing's size is of the stored bytes, and *T*ₛ is
//! its plaintext, n = T − 16·⌈T/(F+16)⌉ (the encryption note's §6, M4.5g),
//! so that *D* stays in the plaintext bytes *L*ₛ counts; a size that no
//! plaintext gives is counted as unsized.
//!
//! **An encrypted volume** (M4.5g, the encryption note's §6). The version
//! the roots come from may be read and judged by the caller
//! ([`SweepParams::version`], [`RootsVersion`]: the uploader's refs mark),
//! one GET whose rows are the ones the roots are read from; a refusal there
//! is the sweep's refusal, and a version with no verdict gives the sweep
//! up. Every commit and node is checked against its hash, as on a plain
//! volume; a rowless pin's clone `base` is opened sealed under the key for
//! the clone; manifests are never read (their rows keep them). A failure
//! of authentication anywhere in the mark (a hash, the refs object's tag, a
//! base's tag) gives the sweep up with nothing deleted, and the report
//! names its kind ([`SweepReport::auth`]).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use futures_util::stream::{StreamExt, TryStreamExt};
use skynbd_format::{CloneBase, Codec, Commit, Node};
use skynbd_refs::{refs_key, RefStore, Rows};
use skynbd_store::{Listed, ObjectStore, StoreError};
use skynbd_types::{CommitHash, NodeHash, SegmentId, VolumeId};
use tokio::time::Instant;

use crate::{auth_failed, keys, named_by, AuthFailed, Encryption, EngineError, Resolver, Result};

/// The DELETEs in flight at once within a phase: the walk's fan-out.
pub const DELETE_CONCURRENCY: usize = crate::WALK_CONCURRENCY;

/// The time limit of each DELETE, past which it counts as given up.
pub const DELETE_LIMIT: Duration = Duration::from_secs(5);

/// The one limit on the whole stop, mark and DELETEs together.
pub const STOP_LIMIT: Duration = Duration::from_secs(60);

/// The age rule's margin: a key is deleted only if its listed time is
/// older than the reference by more than this.
pub const AGE_MARGIN_MS: u64 = 15_000;

/// A phase of the DELETEs, in the order they run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
pub enum Phase {
    /// `snap/<SnapId>` and `skyzfs/manifest/<SnapId>`.
    Manifests,
    /// `commit/`.
    Commits,
    /// `node/`.
    Nodes,
    /// `seg/`.
    Segments,
}

impl Phase {
    /// The four, top-down.
    pub const ALL: [Phase; 4] = [
        Phase::Manifests,
        Phase::Commits,
        Phase::Nodes,
        Phase::Segments,
    ];

    /// Its short name, as `--kill-at-sweep` and the status say it.
    pub fn name(self) -> &'static str {
        match self {
            Phase::Manifests => "manifest",
            Phase::Commits => "commit",
            Phase::Nodes => "node",
            Phase::Segments => "seg",
        }
    }

    /// The phase named `name` ([`Phase::name`]).
    pub fn named(name: &str) -> Option<Phase> {
        Phase::ALL.into_iter().find(|p| p.name() == name)
    }

    fn index(self) -> usize {
        match self {
            Phase::Manifests => 0,
            Phase::Commits => 1,
            Phase::Nodes => 2,
            Phase::Segments => 3,
        }
    }

    /// The prefixes it lists, under the volume's own prefix.
    pub fn prefixes(self, vol: VolumeId) -> Vec<String> {
        let p = keys::volume_prefix(vol);
        match self {
            Phase::Manifests => vec![format!("{p}snap/"), format!("{p}skyzfs/manifest/")],
            Phase::Commits => vec![format!("{p}commit/")],
            Phase::Nodes => vec![format!("{p}node/")],
            Phase::Segments => vec![format!("{p}seg/")],
        }
    }
}

/// A pin with no row whose ref is gone, held by a clone: the commit the
/// clone's `base` object names roots it, where that object names this
/// volume; else the sweep is refused (§3, root 3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClonePin {
    /// The pin, as the refusal says it (`<ref> by <holder>`).
    pub pin: String,
    /// The clone's volume.
    pub clone: VolumeId,
}

/// What a sweep keeps, as the caller's policy reads it from the rows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RootSet {
    /// Commits whose closures are live.
    pub commits: Vec<CommitHash>,
    /// Commits whose closures are live and whose parents' are too, where
    /// the parent is still in the store (head, §3 root 1).
    pub with_parent: Vec<CommitHash>,
    /// Commits whose closures are live where the commit object is still
    /// in the store, each with the words that name it; one whose object
    /// is gone keeps nothing and is reported in the report's `stray` (a
    /// base pin row another instance left on a clone that was deleted).
    pub if_present: Vec<(CommitHash, String)>,
    /// Keys kept as they are (the manifests of live snapshots and of
    /// pending publishes).
    pub keys: Vec<String>,
    /// Rowless pins of clones whose refs are gone.
    pub clone_pins: Vec<ClonePin>,
    /// Where the policy refuses the sweep, why: nothing is deleted.
    pub refused: Option<String>,
    /// Pins that hold a commit no ref names: kept, and reported (Q7).
    pub stray: Vec<String>,
    /// Rows reported in the report's `stray` by their words and the age
    /// of the commit they name, whether that commit is kept or not (the
    /// design note's §6: a base pin row of an instance other than the
    /// sweeping daemon's, "reported by name and age"). Reporting only:
    /// what such a row keeps is given in `if_present`. One whose commit
    /// is gone is reported once, as `if_present` reports it.
    pub reported: Vec<(CommitHash, String)>,
}

/// Turns one version of the volume's rows into a [`RootSet`].
/// `reference_ms` is the sweep's reference time, on the store's clock,
/// against which a reader pin's expiry is judged.
pub trait RootPolicy: Send + Sync {
    /// The roots.
    fn roots(&self, vol: VolumeId, rows: &Rows, reference_ms: u64) -> RootSet;
}

/// Why a [`RootsVersion`] gave a sweep no rows: nothing is deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unread {
    /// The version was judged and refused (an authenticated verdict,
    /// recorded by the reader), or the reader may judge none: the sweep is
    /// refused.
    Refused(String),
    /// No verdict: the store did not answer, or the version did not open
    /// (`auth` names what failed its authentication, if anything did). The
    /// sweep gives up, and is made again at its next turn.
    NoVerdict {
        /// Why.
        why: String,
        /// What failed its authentication, where something did.
        auth: Option<AuthFailed>,
    },
}

/// The version of the refs a sweep reads its roots from, read and judged
/// by the caller (M4.5g: an encrypted volume's refs mark checks it by its
/// rules before any DELETE). One read: the rows it gives are the ones the
/// roots come from, and they must be of one version.
pub trait RootsVersion: Send + Sync {
    /// The rows of `vol`'s refs, of the version judged; or why none.
    fn read(
        &self,
        vol: VolumeId,
    ) -> Pin<Box<dyn Future<Output = std::result::Result<Rows, Unread>> + Send + '_>>;
}

/// Asked before each DELETE, told after each one answered.
pub trait Gate: Send + Sync {
    /// Whether a DELETE of `phase` may be sent now.
    fn may_delete(&self, phase: Phase) -> bool;
    /// The `n`th DELETE of `phase` in this sweep was answered, with
    /// success.
    fn answered(&self, phase: Phase, n: u64) {
        let _ = (phase, n);
    }
}

/// A gate that always says yes: a sweep under no lease (tests, a tool).
pub struct Open;

impl Gate for Open {
    fn may_delete(&self, _: Phase) -> bool {
        true
    }
}

/// Defects planted on purpose, for the tests that must catch each
/// (design note §8). None in a sweep that serves.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Plants(pub u32);

#[doc(hidden)]
impl Plants {
    /// The DELETEs bottom-up, as `Engine::gc` makes them.
    pub const BOTTOM_UP: u32 = 1 << 0;
    /// A phase begins whether or not every DELETE of the one before
    /// succeeded.
    pub const PHASE_NOT_DRAINED: u32 = 1 << 1;
    /// The stop's limit applied to the mark only.
    pub const LIMIT_MARK_ONLY: u32 = 1 << 2;
    /// No age rule: every key not live is deleted.
    pub const NO_AGE_RULE: u32 = 1 << 3;
    /// The reference taken from the node's clock.
    pub const NODE_CLOCK: u32 = 1 << 4;
    /// The reference taken from the newest key that begins with the
    /// `refs` key.
    pub const REFS_BY_PREFIX: u32 = 1 << 5;
    /// Young commits kept, and not walked.
    pub const YOUNG_NOT_ROOTED: u32 = 1 << 6;
    /// A young commit whose walk fails is skipped.
    pub const YOUNG_WALK_SKIPPED: u32 = 1 << 7;
    /// An engine with writes not committed is swept.
    pub const DIRTY_SWEPT: u32 = 1 << 8;
    /// No memory of the nodes marked across roots.
    pub const NO_MEMORY: u32 = 1 << 9;
    /// Rows not read as one version accepted.
    pub const ROWS_IN_PIECES: u32 = 1 << 10;
    /// The parent of a `with_parent` root not rooted.
    pub const PARENT_NOT_ROOTED: u32 = 1 << 11;
    /// A DELETE with no time limit of its own.
    pub const NO_DELETE_LIMIT: u32 = 1 << 12;
    /// A rowless clone pin ignored.
    pub const ROWLESS_IGNORED: u32 = 1 << 13;
    /// P18 `gc-unverified-walk` (the encryption note's §9.2): the walk
    /// takes commits and nodes without their hashes checked.
    pub const UNVERIFIED_WALK: u32 = 1 << 14;
    /// P19 `gc-skip-bad-root`: a refs object or a clone base that does
    /// not open is skipped (no rows, no pin), not given up.
    pub const SKIP_BAD_ROOT: u32 = 1 << 15;
    /// P-G2 `dead-slices-stored` (M4.5g): the dead slices taken from the
    /// listing's stored sizes, not their plaintext.
    pub const STORED_SIZES: u32 = 1 << 16;

    /// Whether `flag` is planted.
    pub fn has(self, flag: u32) -> bool {
        self.0 & flag != 0
    }
}

/// How a sweep runs.
#[derive(Clone)]
pub struct SweepParams {
    /// The age rule's margin, in ms ([`AGE_MARGIN_MS`]).
    pub age_margin_ms: u64,
    /// The one limit on the whole stop ([`STOP_LIMIT`]).
    pub limit: Duration,
    /// The DELETEs in flight at once within a phase.
    pub concurrency: usize,
    /// Each DELETE's limit ([`DELETE_LIMIT`]).
    pub delete_limit: Duration,
    /// The node's clock, in Unix ms: read only by the plant
    /// [`Plants::NODE_CLOCK`].
    pub node_clock: std::sync::Arc<dyn Fn() -> u64 + Send + Sync>,
    /// Where the version the roots come from is read and judged by the
    /// caller ([`RootsVersion`]; an encrypted volume's refs mark); `None`
    /// reads the rows from the refs store, as M4.4 does.
    pub version: Option<Arc<dyn RootsVersion>>,
    #[doc(hidden)]
    pub plants: Plants,
}

impl Default for SweepParams {
    fn default() -> Self {
        Self {
            age_margin_ms: AGE_MARGIN_MS,
            limit: STOP_LIMIT,
            concurrency: DELETE_CONCURRENCY,
            delete_limit: DELETE_LIMIT,
            node_clock: std::sync::Arc::new(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0)
            }),
            version: None,
            plants: Plants::default(),
        }
    }
}

impl std::fmt::Debug for SweepParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SweepParams")
            .field("age_margin_ms", &self.age_margin_ms)
            .field("limit", &self.limit)
            .field("concurrency", &self.concurrency)
            .field("delete_limit", &self.delete_limit)
            .field(
                "version",
                &self.version.as_ref().map(|_| "judged by the caller"),
            )
            .field("plants", &self.plants)
            .finish()
    }
}

/// Where a sweep was given up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum Stage {
    /// In the mark: the rows, the listings or the walk; nothing deleted.
    Mark,
    /// In this phase of the DELETEs.
    Phase(Phase),
}

impl Stage {
    /// Its short name: `mark`, or the phase's.
    pub fn name(self) -> &'static str {
        match self {
            Stage::Mark => "mark",
            Stage::Phase(p) => p.name(),
        }
    }
}

/// How a sweep ended.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum SweepEnd {
    /// Every DELETE of every phase succeeded.
    Done,
    /// Refused before any DELETE: the policy refused (a pin nothing
    /// explains), or the rows were not one version.
    Refused(String),
    /// Given up at `at`, for `why`; what the sweep deleted before stays
    /// deleted, and what it left waits for the next sweep.
    GaveUp {
        /// Where.
        at: Stage,
        /// Why.
        why: String,
    },
}

/// One phase's count.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct PhaseCount {
    /// The keys deleted (their DELETEs succeeded).
    pub deleted: u64,
    /// Their bytes, as listed (0 for a key listed with no size).
    pub bytes: u64,
    /// The DELETEs given up: not sent past the limit or refused by the
    /// gate, or sent and not answered within their own limit.
    pub given_up: u64,
    /// The DELETEs that failed on the store.
    pub failed: u64,
}

/// What a sweep did.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct SweepReport {
    /// How it ended; `None` only while it runs.
    pub ended: Option<SweepEnd>,
    /// The reference time, the store's clock (Unix ms).
    pub reference_ms: Option<u64>,
    /// How long the mark took.
    pub mark: Duration,
    /// How long the whole stop took.
    pub took: Duration,
    /// The root commits walked, young ones and parents included.
    pub roots: usize,
    /// Among them, the young commits.
    pub young: usize,
    /// The keys found live.
    pub live_objects: usize,
    /// The GETs the mark made of commits and nodes.
    pub gets: u64,
    /// Per phase, top-down ([`Phase::ALL`]).
    pub phases: [PhaseCount; 4],
    /// *L*: the live bytes of the live segments whose size is known.
    pub live_slice_bytes: u64,
    /// *D*: the dead bytes inside them.
    pub dead_slice_bytes: u64,
    /// The segment bytes left in the store after the sweep, as listed.
    pub segment_bytes: u64,
    /// The live segments listed with no size: not in *L* nor *D*.
    pub unsized_segments: u64,
    /// The stray pins (Q7).
    pub stray: Vec<String>,
    /// Where the sweep gave up on something that failed its
    /// authentication (a hash, a sealed object's tag), its kind (M4.5g):
    /// the uploader counts it in `auth_failures`.
    pub auth: Option<AuthFailed>,
}

impl SweepReport {
    /// The keys deleted, every phase.
    pub fn deleted(&self) -> u64 {
        self.phases.iter().map(|p| p.deleted).sum()
    }

    /// The bytes deleted, every phase.
    pub fn deleted_bytes(&self) -> u64 {
        self.phases.iter().map(|p| p.bytes).sum()
    }

    /// The count of `phase`.
    pub fn phase(&self, phase: Phase) -> &PhaseCount {
        &self.phases[phase.index()]
    }
}

/// The mark's state: what is live, and the memory of what was walked.
struct Mark<'a, S> {
    store: &'a S,
    resolver: &'a Resolver,
    vol: VolumeId,
    live: HashSet<String>,
    nodes: HashSet<NodeHash>,
    commits: HashSet<CommitHash>,
    /// Each decoded commit's parent, kept so that a `with_parent` root
    /// already walked as another root still roots its parent.
    parents: HashMap<CommitHash, CommitHash>,
    slices: BTreeMap<SegmentId, Vec<(u64, u64)>>,
    gets: u64,
    memory: bool,
    /// Whether each commit and node is checked against its hash: always,
    /// but under the plant P18.
    verify: bool,
    /// fsck's mode: probe each data object, and record what is missing
    /// rather than fail.
    probe: bool,
    missing: Vec<String>,
}

impl<'a, S: ObjectStore> Mark<'a, S> {
    fn new(store: &'a S, resolver: &'a Resolver, vol: VolumeId, memory: bool) -> Self {
        Self {
            verify: true,
            store,
            resolver,
            vol,
            live: HashSet::new(),
            nodes: HashSet::new(),
            commits: HashSet::new(),
            parents: HashMap::new(),
            slices: BTreeMap::new(),
            gets: 0,
            memory,
            probe: false,
            missing: Vec::new(),
        }
    }

    /// Mark `hash`'s closure; its commit object.
    async fn commit(&mut self, hash: &CommitHash) -> Result<Option<Commit>> {
        if self.memory && !self.commits.insert(*hash) {
            return Ok(None);
        }
        let h = *hash;
        self.gets += 1;
        let (key, bytes) = match self
            .resolver
            .get_with_key(self.store, &move |v| keys::commit(v, &h))
            .await
        {
            Ok(found) => found,
            Err(EngineError::Store(StoreError::NotFound(k))) if self.probe => {
                self.missing.push(k);
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        if self.verify {
            named_by(&bytes, hash, "commit")?;
        }
        let commit = Commit::decode(&bytes)?;
        if let Some(parent) = commit.parent {
            self.parents.insert(*hash, parent);
        }
        self.live.insert(key);
        self.nodes_from(&[commit.shard_index], true).await?;
        Ok(Some(commit))
    }

    /// Mark the nodes `hashes` and everything below them; `index` where
    /// they are a shard index.
    async fn nodes_from(&mut self, hashes: &[NodeHash], index: bool) -> Result<()> {
        let mut level: Vec<NodeHash> = hashes.to_vec();
        let mut is_index = index;
        while !level.is_empty() {
            let fresh: Vec<NodeHash> = if self.memory {
                let mut out = Vec::new();
                for h in level {
                    if self.nodes.insert(h) {
                        out.push(h);
                    }
                }
                out
            } else {
                level
            };
            self.gets += fresh.len() as u64;
            let resolver = self.resolver;
            let store = self.store;
            let probe = self.probe;
            let verify = self.verify;
            let fetched: Vec<std::result::Result<(String, bytes::Bytes), String>> =
                futures_util::stream::iter(fresh.iter().copied().map(|h| async move {
                    match resolver
                        .get_with_key(store, &move |v| keys::node(v, &h))
                        .await
                    {
                        Ok((k, b)) => {
                            if verify {
                                named_by(&b, &h, "node")?;
                            }
                            Ok(Ok((k, b)))
                        }
                        Err(EngineError::Store(StoreError::NotFound(k))) if probe => Ok(Err(k)),
                        Err(e) => Err(e),
                    }
                }))
                .buffered(resolver.walk)
                .try_collect()
                .await?;
            let mut next = Vec::new();
            for got in fetched {
                let (key, bytes) = match got {
                    Ok(found) => found,
                    Err(missing) => {
                        self.missing.push(missing);
                        continue;
                    }
                };
                self.live.insert(key);
                match Node::decode(&bytes)? {
                    Node::ShardIndex(shards) if is_index => {
                        next.extend(shards.iter().flatten().copied());
                    }
                    Node::ShardIndex(_) => {
                        return Err(EngineError::Corrupt("nested shard index".into()));
                    }
                    _ if is_index => {
                        return Err(EngineError::Corrupt(
                            "shard index is not a ShardIndex node".into(),
                        ));
                    }
                    Node::Internal(kids) => next.extend(kids.into_iter().map(|(_, h)| h)),
                    leaf @ Node::Leaf(_) => self.leaf(leaf.leaf_extents()?).await?,
                }
            }
            level = next;
            is_index = false;
        }
        Ok(())
    }

    async fn leaf(&mut self, extents: Vec<skynbd_types::Extent>) -> Result<()> {
        use skynbd_types::{DataRef, Target};
        for e in extents {
            let key = match e.target {
                Target::Zero => continue,
                Target::Data(DataRef::Seg { segment, offset }) => {
                    self.slices
                        .entry(segment)
                        .or_default()
                        .push((offset, e.len));
                    keys::segment(self.vol, segment)
                }
                Target::Data(DataRef::Cas { hash, .. }) => keys::cas_object(self.vol, &hash),
            };
            if self.live.insert(key) && self.probe {
                let dk = match e.target {
                    Target::Data(DataRef::Seg { segment, .. }) => {
                        crate::maintenance::DataKey::Seg(segment)
                    }
                    Target::Data(DataRef::Cas { hash, .. }) => {
                        crate::maintenance::DataKey::Cas(hash)
                    }
                    Target::Zero => continue,
                };
                if self
                    .resolver
                    .find(self.store, &move |v| dk.key(v))
                    .await?
                    .is_none()
                {
                    self.missing.push(dk.key(self.vol));
                }
            }
        }
        Ok(())
    }

    /// Each live segment's live bytes: the union of its slices.
    fn live_bytes(&self) -> HashMap<String, u64> {
        self.slices
            .iter()
            .map(|(seg, ranges)| {
                let mut ranges = ranges.clone();
                ranges.sort_unstable();
                let mut total = 0u64;
                let mut cur: Option<(u64, u64)> = None;
                for (start, len) in ranges {
                    let end = start + len;
                    match &mut cur {
                        Some((_, ce)) if start <= *ce => *ce = (*ce).max(end),
                        _ => {
                            if let Some((cs, ce)) = cur.take() {
                                total += ce - cs;
                            }
                            cur = Some((start, end));
                        }
                    }
                }
                if let Some((cs, ce)) = cur {
                    total += ce - cs;
                }
                (keys::segment(self.vol, *seg), total)
            })
            .collect()
    }
}

/// The reference time: the `LastModified` of exactly the volume's `refs`
/// key (§4), or, under the plants, something else.
async fn reference<S: ObjectStore>(
    store: &S,
    vol: VolumeId,
    params: &SweepParams,
) -> std::result::Result<u64, String> {
    if params.plants.has(Plants::NODE_CLOCK) {
        return Ok((params.node_clock)());
    }
    let key = refs_key(vol);
    let listed = store
        .list_with_mtime(&key)
        .await
        .map_err(|e| format!("the listing of the refs object: {e}"))?;
    let entry = if params.plants.has(Plants::REFS_BY_PREFIX) {
        listed.iter().max_by_key(|(_, m)| *m)
    } else {
        listed.iter().find(|(k, _)| *k == key)
    };
    match entry {
        Some((_, Some(m))) => Ok(*m),
        Some((_, None)) => Err("the refs object is listed with no time".into()),
        None => Err("the refs object is not listed".into()),
    }
}

/// Whether `listed` is old enough to delete.
fn old(listed: &Listed, reference: u64, params: &SweepParams) -> bool {
    if params.plants.has(Plants::NO_AGE_RULE) {
        return true;
    }
    match listed.mtime {
        Some(m) => m.saturating_add(params.age_margin_ms) < reference,
        None => false,
    }
}

/// The marked state of a volume: its live keys and its listing, as a
/// sweep and `fsck --exact` both need it.
struct Marked {
    live: HashSet<String>,
    keep: HashSet<String>,
    listed: [Vec<Listed>; 4],
    reference: u64,
    roots: usize,
    young: usize,
    gets: u64,
    live_bytes: HashMap<String, u64>,
    stray: Vec<String>,
    missing: Vec<String>,
}

enum MarkEnd {
    Refused(String),
    /// Why, and what failed its authentication where something did.
    GaveUp(String, Option<AuthFailed>),
}

impl MarkEnd {
    fn gave_up(why: impl Into<String>) -> Self {
        MarkEnd::GaveUp(why.into(), None)
    }
}

impl From<EngineError> for MarkEnd {
    fn from(e: EngineError) -> Self {
        MarkEnd::GaveUp(e.to_string(), auth_failed(&e))
    }
}

/// `vol`'s rows as the sweep reads its roots from them: through the
/// caller's [`RootsVersion`] where one is given, else from `refs`. A
/// version with no verdict, or one that does not open, gives the sweep up
/// (under P19 one that does not open is taken as no rows).
async fn rows_of<R: RefStore>(
    refs: &R,
    vol: VolumeId,
    params: &SweepParams,
) -> std::result::Result<Rows, MarkEnd> {
    let skip = params.plants.has(Plants::SKIP_BAD_ROOT);
    let none = || Rows {
        one_version: true,
        ..Rows::default()
    };
    match &params.version {
        Some(version) => match version.read(vol).await {
            Ok(rows) => Ok(rows),
            Err(Unread::Refused(why)) => Err(MarkEnd::Refused(why)),
            Err(Unread::NoVerdict { auth: Some(_), .. }) if skip => Ok(none()),
            Err(Unread::NoVerdict { why, auth }) => Err(MarkEnd::GaveUp(why, auth)),
        },
        None => match refs.rows(vol).await {
            Ok(rows) => Ok(rows),
            Err(e) => {
                let e = EngineError::Refs(e);
                if skip && auth_failed(&e).is_some() {
                    return Ok(none());
                }
                Err(e.into())
            }
        },
    }
}

/// A clone's `base` object as `enc` reads it: plain, or sealed for
/// `clone` (the volume under whose prefix it is) under the key.
fn open_base(bytes: &[u8], enc: &Encryption, clone: VolumeId) -> Result<CloneBase> {
    Ok(match enc {
        Encryption::Plain => CloneBase::decode(bytes)?,
        Encryption::Sealed(key) => CloneBase::open_sealed(bytes, key, clone)?,
    })
}

/// The plaintext of a segment stored in `stored` bytes (n = T −
/// 16·⌈T/(F+16)⌉ on an encrypted volume, the encryption note's §6), or
/// `None` where no plaintext gives it.
fn plain_size(stored: u64, enc: &Encryption, params: &SweepParams) -> Option<u64> {
    match enc {
        Encryption::Sealed(key) if !params.plants.has(Plants::STORED_SIZES) => {
            key.frame().plain_len(stored)
        }
        _ => Some(stored),
    }
}

/// The mark: rows, reference, roots, listings and walk.
#[allow(clippy::too_many_arguments)]
async fn mark<S: ObjectStore, R: RefStore>(
    store: &S,
    refs: &R,
    resolver: &Resolver,
    vol: VolumeId,
    enc: &Encryption,
    policy: &dyn RootPolicy,
    params: &SweepParams,
    probe: bool,
) -> std::result::Result<Marked, MarkEnd> {
    // The reference is read before the rows: a time of the store's clock
    // no later than the rows' own version, so that what the rows say (a
    // reader's expiry) is never judged at a time the refs object reached
    // only after a renewal the rows do not hold (finding 1 of Codex's
    // review of #313). An earlier reference is only more cautious: fewer
    // keys are old, more commits young, fewer readers expired.
    let reference = reference(store, vol, params)
        .await
        .map_err(MarkEnd::gave_up)?;
    let rows = rows_of(refs, vol, params).await?;
    if !rows.one_version && !params.plants.has(Plants::ROWS_IN_PIECES) {
        return Err(MarkEnd::Refused(
            "the refs store did not read its rows as one version".into(),
        ));
    }
    let roots = policy.roots(vol, &rows, reference);
    if let Some(why) = roots.refused {
        return Err(MarkEnd::Refused(why));
    }
    let mut commits: Vec<CommitHash> = roots.commits.clone();
    for pin in &roots.clone_pins {
        if params.plants.has(Plants::ROWLESS_IGNORED) {
            continue;
        }
        let base = match store.get(&keys::clone_base(pin.clone), None).await {
            Ok(bytes) => match open_base(&bytes, enc, pin.clone) {
                Ok(base) => base,
                Err(_) if params.plants.has(Plants::SKIP_BAD_ROOT) => continue,
                Err(e) => return Err(e.into()),
            },
            Err(StoreError::NotFound(_)) => {
                return Err(MarkEnd::Refused(format!(
                    "the pin {} has no row, its ref is gone, and the clone has no base object",
                    pin.pin
                )));
            }
            Err(e) => return Err(MarkEnd::gave_up(e.to_string())),
        };
        if base.base_vol != vol {
            return Err(MarkEnd::Refused(format!(
                "the pin {} has no row, its ref is gone, and the clone's base names another volume",
                pin.pin
            )));
        }
        commits.push(base.base_commit);
    }
    let mut listed: [Vec<Listed>; 4] = Default::default();
    for phase in Phase::ALL {
        for prefix in phase.prefixes(vol) {
            listed[phase.index()].extend(
                store
                    .list_sized(&prefix)
                    .await
                    .map_err(|e| MarkEnd::gave_up(e.to_string()))?,
            );
        }
    }
    let mut m = Mark::new(store, resolver, vol, !params.plants.has(Plants::NO_MEMORY));
    m.probe = probe;
    m.verify = !params.plants.has(Plants::UNVERIFIED_WALK);
    let mut walked = 0usize;
    for c in &commits {
        m.commit(c).await?;
        walked += 1;
    }
    let mut stray = roots.stray;
    for (c, what) in &roots.if_present {
        let missed = m.missing.len();
        match m.commit(c).await {
            // fsck's probe records a missing commit object rather than
            // fail: here it is stray, not missing.
            Ok(None) if m.missing.len() == missed + 1 && names_commit(&m.missing[missed], c) => {
                m.missing.pop();
                stray.push(format!("{what}: its commit is gone"));
            }
            Ok(_) => walked += 1,
            Err(EngineError::Store(StoreError::NotFound(k))) if names_commit(&k, c) => {
                stray.push(format!("{what}: its commit is gone"));
            }
            Err(e) => return Err(e.into()),
        }
    }
    for c in &roots.with_parent {
        walked += 1;
        // The parent is taken from the mark's record, not from what this
        // call decoded: a commit already walked as another root (a
        // snapshot at head, head in the known window) is not decoded
        // again, and its parent is a root all the same.
        m.commit(c).await?;
        let Some(parent) = m.parents.get(c).copied() else {
            continue;
        };
        if params.plants.has(Plants::PARENT_NOT_ROOTED) {
            continue;
        }
        // A parent gone (pruned before, or head set by a rollback) is
        // no root: there is nothing of it to keep. Only its commit object
        // gone is that: an object below a parent that is there, missing,
        // gives the sweep up (non-probe) or stays missing (fsck's probe),
        // as for a base pin (findings 2 and 3 of Codex's review of #313).
        let missed = m.missing.len();
        match m.commit(&parent).await {
            Ok(None)
                if m.missing.len() == missed + 1 && names_commit(&m.missing[missed], &parent) =>
            {
                m.missing.pop();
            }
            Ok(_) => walked += 1,
            Err(EngineError::Store(StoreError::NotFound(k))) if names_commit(&k, &parent) => {}
            Err(e) => return Err(e.into()),
        }
    }
    // Young commits: written at or after the reference less the margin
    // (a new holder's, or one being made), each a root with its closure.
    let mut young = 0usize;
    if !params.plants.has(Plants::YOUNG_NOT_ROOTED) {
        for l in &listed[Phase::Commits.index()] {
            if old(l, reference, params) || m.live.contains(&l.key) {
                continue;
            }
            let Some(hex) = l.key.rsplit('/').next() else {
                continue;
            };
            let Some(hash) = parse_hash(hex) else {
                continue;
            };
            young += 1;
            match m.commit(&hash).await {
                Ok(_) => {}
                Err(_) if params.plants.has(Plants::YOUNG_WALK_SKIPPED) => {}
                Err(e) => {
                    return Err(MarkEnd::GaveUp(
                        format!("the young commit {} cannot be walked: {e}", l.key),
                        auth_failed(&e),
                    ));
                }
            }
        }
    }
    // Rows reported by name and age (§6), kept or not; one whose commit
    // is gone was said above.
    for (c, what) in &roots.reported {
        let gone = format!("{what}: its commit is gone");
        if stray.contains(&gone) {
            continue;
        }
        let listed = listed[Phase::Commits.index()]
            .iter()
            .find(|l| names_commit(&l.key, c));
        stray.push(match listed {
            Some(l) => {
                let kept = if m.live.contains(&l.key) {
                    "kept"
                } else {
                    "not kept"
                };
                match l.mtime {
                    Some(put) => format!(
                        "{what}: {kept}; its commit put {} ms before the sweep's reference",
                        reference.saturating_sub(put)
                    ),
                    None => format!("{what}: {kept}; its commit listed with no time"),
                }
            }
            None => format!("{what}: its commit is not under this volume, its age unknown"),
        });
    }
    let live_bytes = m.live_bytes();
    Ok(Marked {
        live: m.live,
        keep: roots.keys.into_iter().collect(),
        listed,
        reference,
        roots: walked + young,
        young,
        gets: m.gets,
        live_bytes,
        stray,
        missing: m.missing,
    })
}

/// Whether the key `key` a lookup missed is the commit object of `hash`
/// (under any volume of the clone base chain), not an object it reaches.
fn names_commit(key: &str, hash: &CommitHash) -> bool {
    let own = keys::commit(VolumeId(ulid::Ulid::nil()), hash);
    let tail = own.rsplit_once('/').map_or(own.as_str(), |(_, t)| t);
    key.contains("/commit/") && key.rsplit_once('/').is_some_and(|(_, t)| t == tail)
}

fn parse_hash(hex: &str) -> Option<CommitHash> {
    if hex.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}

/// The outcome of one DELETE.
enum Sent {
    Deleted(u64),
    GivenUp,
    Failed,
}

/// Sweep `vol` (module docs). `resolver` resolves its closures; `enc` is
/// what its objects are.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn sweep<S: ObjectStore, R: RefStore>(
    store: &S,
    refs: &R,
    resolver: &Resolver,
    vol: VolumeId,
    enc: &Encryption,
    policy: &dyn RootPolicy,
    params: &SweepParams,
    gate: &dyn Gate,
) -> SweepReport {
    let began = Instant::now();
    let deadline = began + params.limit;
    let mut report = SweepReport::default();
    let marked = match tokio::time::timeout_at(
        deadline,
        mark(store, refs, resolver, vol, enc, policy, params, false),
    )
    .await
    {
        Ok(Ok(marked)) => marked,
        Ok(Err(MarkEnd::Refused(why))) => {
            report.ended = Some(SweepEnd::Refused(why));
            report.mark = began.elapsed();
            report.took = report.mark;
            return report;
        }
        Ok(Err(MarkEnd::GaveUp(why, auth))) => {
            report.ended = Some(SweepEnd::GaveUp {
                at: Stage::Mark,
                why,
            });
            report.auth = auth;
            report.mark = began.elapsed();
            report.took = report.mark;
            return report;
        }
        Err(_) => {
            report.ended = Some(SweepEnd::GaveUp {
                at: Stage::Mark,
                why: format!("the stop's limit of {:?} was reached", params.limit),
            });
            report.mark = began.elapsed();
            report.took = report.mark;
            return report;
        }
    };
    report.mark = began.elapsed();
    report.reference_ms = Some(marked.reference);
    report.roots = marked.roots;
    report.young = marked.young;
    report.live_objects = marked.live.len();
    report.gets = marked.gets;
    report.stray = marked.stray.clone();

    // The dead slices, from the live segments' sizes: in plaintext, as
    // the slices are (a stored size converted on an encrypted volume).
    let mut segment_sizes: HashMap<&str, Option<u64>> = HashMap::new();
    for l in &marked.listed[Phase::Segments.index()] {
        segment_sizes.insert(&l.key, l.size.and_then(|t| plain_size(t, enc, params)));
    }
    for (key, live) in &marked.live_bytes {
        match segment_sizes.get(key.as_str()) {
            Some(Some(size)) => {
                report.live_slice_bytes += live;
                report.dead_slice_bytes += size.saturating_sub(*live);
            }
            Some(None) => report.unsized_segments += 1,
            None => {}
        }
    }

    let order: Vec<Phase> = if params.plants.has(Plants::BOTTOM_UP) {
        Phase::ALL.into_iter().rev().collect()
    } else {
        Phase::ALL.to_vec()
    };
    let mut deleted: HashSet<String> = HashSet::new();
    let mut ended = SweepEnd::Done;
    for phase in order {
        let doomed: Vec<&Listed> = marked.listed[phase.index()]
            .iter()
            .filter(|l| !marked.live.contains(&l.key) && !marked.keep.contains(&l.key))
            .filter(|l| old(l, marked.reference, params))
            .collect();
        let answered = std::sync::atomic::AtomicU64::new(0);
        let answered = &answered;
        let outcomes: Vec<(Sent, &Listed)> =
            futures_util::stream::iter(doomed.into_iter().map(|l| async move {
                let now = Instant::now();
                let past = now >= deadline && !params.plants.has(Plants::LIMIT_MARK_ONLY);
                if past || !gate.may_delete(phase) {
                    return (Sent::GivenUp, l);
                }
                let limit = if params.plants.has(Plants::LIMIT_MARK_ONLY) {
                    params.delete_limit
                } else {
                    params
                        .delete_limit
                        .min(deadline.saturating_duration_since(now))
                };
                let sent = if params.plants.has(Plants::NO_DELETE_LIMIT) {
                    Ok(store.delete(&l.key).await)
                } else {
                    tokio::time::timeout(limit, store.delete(&l.key)).await
                };
                match sent {
                    Ok(Ok(())) => {
                        let n = answered.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                        gate.answered(phase, n);
                        (Sent::Deleted(l.size.unwrap_or(0)), l)
                    }
                    Ok(Err(_)) => (Sent::Failed, l),
                    Err(_) => (Sent::GivenUp, l),
                }
            }))
            .buffer_unordered(params.concurrency.max(1))
            .collect()
            .await;
        let count = &mut report.phases[phase.index()];
        for (sent, l) in outcomes {
            match sent {
                Sent::Deleted(bytes) => {
                    count.deleted += 1;
                    count.bytes += bytes;
                    deleted.insert(l.key.clone());
                }
                Sent::GivenUp => count.given_up += 1,
                Sent::Failed => count.failed += 1,
            }
        }
        if (count.given_up > 0 || count.failed > 0) && matches!(ended, SweepEnd::Done) {
            ended = SweepEnd::GaveUp {
                at: Stage::Phase(phase),
                why: format!(
                    "{} DELETEs given up and {} failed",
                    count.given_up, count.failed
                ),
            };
            if !params.plants.has(Plants::PHASE_NOT_DRAINED) {
                break;
            }
        }
    }
    report.segment_bytes = marked.listed[Phase::Segments.index()]
        .iter()
        .filter(|l| !deleted.contains(&l.key))
        .filter_map(|l| l.size)
        .sum();
    report.ended = Some(ended);
    report.took = began.elapsed();
    report
}

/// [`crate::Engine::sweep`] with no engine: the volume's base chain read
/// from the store. For a tool, or a test, that holds no writes.
///
/// `enc` is the volume's expectation (the engine plan's Q7): `refs` must
/// expect the same, before any request, and the base chain is read as an
/// open reads it.
pub async fn sweep_volume<S: ObjectStore, R: RefStore>(
    store: &S,
    refs: &R,
    vol: VolumeId,
    enc: &crate::Encryption,
    policy: &dyn RootPolicy,
    params: &SweepParams,
    gate: &dyn Gate,
) -> Result<SweepReport> {
    crate::refs_agree(enc, refs)?;
    let resolver = Resolver::for_volume(store, vol, enc).await?;
    Ok(sweep(store, refs, &resolver, vol, enc, policy, params, gate).await)
}

/// What `fsck --exact` found (design note §7).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct ExactReport {
    /// Objects the roots reach that are not in the store, and objects a
    /// commit left in the store reaches that are not: a commit with an
    /// incomplete closure is named here by what it misses.
    pub missing: Vec<String>,
    /// Keys under the volume's prefix that nothing reaches and that are
    /// not the fixed keys (`sb/`, `base`, `refs`).
    pub extra: Vec<String>,
    /// Where the check could not be made, why: it found nothing then.
    pub refused: Option<String>,
}

impl ExactReport {
    /// Whether the store holds exactly the closure of the roots.
    pub fn exact(&self) -> bool {
        self.missing.is_empty() && self.extra.is_empty() && self.refused.is_none()
    }
}

/// `fsck --exact`: every key under the volume's prefix is either a fixed
/// key or reached from the roots the policy reads in the rows, and every
/// object the roots reach is there; every commit left in the store,
/// reached or not, has its whole closure (what an interrupted sweep must
/// leave, §4). The age rule plays no part: young commits are roots like
/// any, but nothing young is kept for its age.
///
/// `enc` as [`sweep_volume`] takes it.
pub async fn fsck_exact<S: ObjectStore, R: RefStore>(
    store: &S,
    refs: &R,
    vol: VolumeId,
    enc: &crate::Encryption,
    policy: &dyn RootPolicy,
) -> Result<ExactReport> {
    crate::refs_agree(enc, refs)?;
    let resolver = Resolver::for_volume(store, vol, enc).await?;
    let params = SweepParams {
        age_margin_ms: 0,
        ..SweepParams::default()
    };
    let marked = match mark(store, refs, &resolver, vol, enc, policy, &params, true).await {
        Ok(m) => m,
        Err(MarkEnd::Refused(why) | MarkEnd::GaveUp(why, _)) => {
            return Ok(ExactReport {
                refused: Some(why),
                ..ExactReport::default()
            })
        }
    };
    let mut report = ExactReport {
        missing: marked.missing.clone(),
        ..ExactReport::default()
    };
    // Every commit left in the store has its closure, live or not.
    for l in &marked.listed[Phase::Commits.index()] {
        if marked.live.contains(&l.key) {
            continue;
        }
        let Some(hash) = l.key.rsplit('/').next().and_then(parse_hash) else {
            continue;
        };
        let mut m = Mark::new(store, &resolver, vol, true);
        m.probe = true;
        if let Err(e) = m.commit(&hash).await {
            // A commit left that cannot be read whole is what fsck is
            // for: it is reported, not an error of the check.
            report.missing.push(format!("{}: {e}", l.key));
        }
        report.missing.extend(m.missing);
    }
    let prefix = keys::volume_prefix(vol);
    let fixed = |k: &str| {
        k == refs_key(vol)
            || k == keys::clone_base(vol)
            || k.strip_prefix(&prefix)
                .is_some_and(|r| r.starts_with("sb/"))
    };
    for key in store.list(&prefix).await? {
        if !fixed(&key) && !marked.live.contains(&key) && !marked.keep.contains(&key) {
            report.extra.push(key);
        }
    }
    report.missing.sort();
    report.missing.dedup();
    Ok(report)
}

/// Delete every key under `vol`'s prefix, top-down (`snap/` and
/// `skyzfs/manifest/`, `commit/`, `node/`, `seg/`, then the rest but the
/// `refs` object), each phase whole before the next: the collection of a
/// deleted clone's namespace (Q6), which no root holds. A delete cut off
/// leaves only keys a commit left in the store still reaches whole, and
/// the same call made again collects them. The `refs` object is the
/// caller's to delete last. The count of keys deleted.
pub async fn delete_volume_top_down<S: ObjectStore>(
    store: &S,
    vol: VolumeId,
    params: &SweepParams,
    gate: &dyn Gate,
) -> Result<u64> {
    let mut total = 0u64;
    let prefix = keys::volume_prefix(vol);
    let refs = refs_key(vol);
    let mut phases: Vec<(Option<Phase>, Vec<String>)> = Vec::new();
    for phase in Phase::ALL {
        let mut keys = Vec::new();
        for p in phase.prefixes(vol) {
            keys.extend(store.list(&p).await?);
        }
        phases.push((Some(phase), keys));
    }
    let rest: Vec<String> = store
        .list(&prefix)
        .await?
        .into_iter()
        .filter(|k| *k != refs)
        .filter(|k| {
            !Phase::ALL
                .iter()
                .any(|p| p.prefixes(vol).iter().any(|pre| k.starts_with(pre)))
        })
        .collect();
    phases.push((None, rest));
    for (phase, keys) in phases {
        let results: Vec<bool> = futures_util::stream::iter(keys.iter().map(|k| async move {
            if let Some(p) = phase {
                if !gate.may_delete(p) {
                    return false;
                }
            }
            matches!(
                tokio::time::timeout(params.delete_limit, store.delete(k)).await,
                Ok(Ok(()))
            )
        }))
        .buffer_unordered(params.concurrency.max(1))
        .collect()
        .await;
        let ok = results.iter().filter(|r| **r).count() as u64;
        total += ok;
        if ok != keys.len() as u64 {
            return Err(EngineError::Corrupt(format!(
                "{} of {} DELETEs of {} did not succeed: run the delete again",
                keys.len() as u64 - ok,
                keys.len(),
                phase.map(Phase::name).unwrap_or("the rest")
            )));
        }
    }
    Ok(total)
}
