//! What the uploader asks of object storage, behind a small trait
//! ([`Remote`]) so that the crash matrix can drive the real engine over a
//! store that dies at any operation (the lead's condition on M2.4b).
//!
//! [`EngineRemote`] is the engine of `skynbd-engine` opened at the
//! volume's head, with the refs object for the row: the writes of a cut,
//! its sealed segments PUT as it goes (M2.4a), and one commit that swaps
//! head and the cut's row together. A publish (M2.5) PUTs the manifests
//! and makes one transaction of its own on the same refs, and a retire
//! (M2.7b) deletes what a publish made there.
//!
//! The publishes and retires go through a store and refs of their own
//! where the daemon gives them ([`EngineRemote::publishing_through`],
//! M4.1): its meter's publish view, so that their PUTs are not counted
//! as the cut's. The engine's are the cut view's.

use skynbd_engine::{Engine, EngineConfig, EngineError};
use skynbd_format::{CommitKind, SnapKind, SnapshotManifest};
use skynbd_refs::{RefError, RefOp, RefStore, TxnOutcome};
use skynbd_store::{ObjectStore, StoreError};
use skynbd_types::{CommitHash, VolumeId};
use skyzfs_local::inplace::CommittedCut;

use crate::publish::{
    decode_pin_row, manifest_key, pin_row_key, snap_ref, snap_row_key, Found, Snapshot,
};
use crate::row::{self, Token, ROW_KEY};

/// How many times [`Remote::retire`] reads `snap/<name>` and tries its
/// transaction, each try after a transaction refused because the ref
/// moved between the read and the transaction.
pub const RETIRE_TRIES: usize = 3;

/// The text of a retire refused for want of the volume's lease row.
const NO_LEASE_ROW: &str = "it has no lease row, which the daemon makes when it takes the lease";

/// What [`Remote::retire`] found and did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Retired {
    /// `snap/<name>` named the commit, and it and its row are deleted.
    Retired,
    /// There is no `snap/<name>`: nothing was deleted.
    Gone,
    /// `snap/<name>` names this other commit: nothing was deleted.
    Other(CommitHash),
    /// `snap/<name>` names the commit and is pinned for it by these
    /// holders (a clone's, `clone:<name>`): nothing was deleted (D1 of
    /// #210's review).
    Pinned(Vec<String>),
}

/// Why a call to object storage failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RemoteError {
    /// The commit's transaction was refused: head or the row was not as
    /// the commit expected, or a refs store that fences writes found no
    /// lease row for the volume (`LeaseLost` with no holder, which the
    /// engine maps to a conflict; G7 of #114's review). The daemon creates
    /// the row when it takes the lease (M2.4c), so the second is not
    /// expected there; either way a conflict is given up, and the
    /// uploader waits before the next ([`crate::backoff`]). The commit did
    /// not land, unless the error itself was a retry of a request that
    /// had landed (the uploader reads the row again to know).
    #[error("the commit was refused: head or the cut's row moved, or the volume has no lease row")]
    Conflict,
    /// The volume's lease is held by another holder: nothing is written
    /// under it until the daemon holds it again (M2.4c).
    #[error("the volume's lease is held by {holder:?} at epoch {epoch}")]
    Fenced {
        /// The holder.
        holder: String,
        /// Its epoch.
        epoch: u64,
    },
    /// The volume has no head ref, or its state cannot be read.
    #[error("the volume in object storage: {0}")]
    Volume(String),
    /// Any other failure: the store or the refs could not be reached, or
    /// answered with an error. A call made again may succeed.
    #[error("object storage: {0}")]
    Store(String),
    /// The operating system gave no random bytes for a segment id
    /// (`EngineError::NoRandomness`, M4.5b), and the engine changed
    /// nothing. Not the store's: a call made again is not expected to
    /// succeed, so the uploader stops rather than try again for ever
    /// (the second non-blocking item of #321's review).
    #[error("no random bytes from the operating system: {0}")]
    NoRandomness(String),
    /// What was read did not authenticate (M4.5f, the daemon plan's
    /// §1.10): a segment's frame, a sealed object (the refs object, a
    /// manifest, a base), a superblock, or a commit or node whose bytes
    /// are not those its hash names. Nothing of it was taken. Counted in
    /// the status by its kind ([`AuthFailure`]).
    #[error("{kind} failed its authentication: {why}")]
    Auth {
        /// What failed.
        kind: AuthFailure,
        /// The error's own words.
        why: String,
    },
    /// On an encrypted volume, a segment's conditional PUT found another
    /// object at its key (`EngineError::SegmentIdReused`, the daemon
    /// plan's §1.13): the driver redoes the cut under new ids, and stops
    /// at a second in a row on the same cut.
    #[error("segment id {0} reused: another object is at its key")]
    SegmentIdReused(String),
}

/// What failed its authentication ([`RemoteError::Auth`]): the four
/// `auth_failures_*` keys of the status (M4.5f, the daemon plan's §1.12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthFailure {
    /// A segment's frame: its GCM tag.
    Frame,
    /// A sealed small object (the refs object, a manifest, a base): its
    /// GCM tag, or a plain object where a sealed one is expected.
    Object,
    /// A superblock: its MAC (the start's step 8).
    Superblock,
    /// A commit or a node whose bytes are not those its hash names.
    Hash,
}

impl std::fmt::Display for AuthFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            AuthFailure::Frame => "a segment's frame",
            AuthFailure::Object => "a sealed object",
            AuthFailure::Superblock => "a superblock",
            AuthFailure::Hash => "a commit or node's hash",
        })
    }
}

impl From<skyzfs_crypt::AuthKind> for AuthFailure {
    fn from(kind: skyzfs_crypt::AuthKind) -> Self {
        match kind {
            skyzfs_crypt::AuthKind::Frame => AuthFailure::Frame,
            skyzfs_crypt::AuthKind::Object => AuthFailure::Object,
            skyzfs_crypt::AuthKind::Superblock => AuthFailure::Superblock,
        }
    }
}

impl From<skynbd_engine::AuthFailed> for AuthFailure {
    fn from(kind: skynbd_engine::AuthFailed) -> Self {
        match kind {
            skynbd_engine::AuthFailed::Frame => AuthFailure::Frame,
            skynbd_engine::AuthFailed::Object => AuthFailure::Object,
            skynbd_engine::AuthFailed::Superblock => AuthFailure::Superblock,
            skynbd_engine::AuthFailed::Hash => AuthFailure::Hash,
        }
    }
}

/// What failed its authentication in an engine error, if anything did
/// (the daemon plan's §1.10): the engine's one classification
/// ([`skynbd_engine::auth_failed`]), which the sweep's give-up uses too
/// (M4.5g). A refs object this daemon could not encode or seal
/// (`RefError::Encode`) is not: nothing was read.
pub fn auth_of(e: &EngineError) -> Option<AuthFailure> {
    skynbd_engine::auth_failed(e).map(Into::into)
}

impl From<EngineError> for RemoteError {
    fn from(e: EngineError) -> Self {
        if let Some(kind) = auth_of(&e) {
            return RemoteError::Auth {
                kind,
                why: e.to_string(),
            };
        }
        match e {
            EngineError::Conflict | EngineError::OpConflict { .. } => RemoteError::Conflict,
            EngineError::Fenced { holder, epoch } => RemoteError::Fenced { holder, epoch },
            EngineError::Corrupt(why) => RemoteError::Volume(why),
            EngineError::NoRandomness(why) => RemoteError::NoRandomness(why),
            EngineError::SegmentIdReused(id) => RemoteError::SegmentIdReused(id.to_string()),
            other => RemoteError::Store(other.to_string()),
        }
    }
}

impl From<RefError> for RemoteError {
    fn from(e: RefError) -> Self {
        RemoteError::from(EngineError::from(e))
    }
}

impl From<StoreError> for RemoteError {
    fn from(e: StoreError) -> Self {
        RemoteError::from(EngineError::from(e))
    }
}

/// A commit that landed: its hash, and the commit it was made onto, as
/// the commit records it (S2 of #207's review: a `cache` volume's base
/// advances to it only where that parent is the base).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Landed {
    /// The commit's hash.
    pub commit: CommitHash,
    /// The commit's parent; `None` for a volume's first commit.
    pub parent: Option<CommitHash>,
}

/// Head's row and head's commit, as read now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observed {
    /// The row's bytes; `None` where there is no row.
    pub row: Option<Vec<u8>>,
    /// The group of the commit in `head`, `None` for a commit with none:
    /// the engine's own where it is open (at head, or opened again), so
    /// that the group judged is that of the commit judged (L1 of the
    /// review of #134). Where the engine is left behind head (the branch
    /// with writes), it is read from that commit's object, not taken from
    /// the engine. The check reads it only under a row of version 1,
    /// which names no commit, or no row.
    pub head_group: Option<u64>,
    /// Whether the engine is open at head as read now. An engine with no
    /// writes is opened again where head has moved, so only one with
    /// writes (a commit that failed) can be left behind it. An engine
    /// opened again reads head a second time, and is not `current`
    /// where another writer moved head between the two reads.
    pub current: bool,
    /// Head's commit as the engine's next commit will find it: where the
    /// engine is open (it was at head, or was opened again), the commit
    /// it sits on, which its head swap expects; where it is left behind
    /// head, head as read now. The check judges this commit, so that the
    /// head it judged is the one a commit goes onto, even where another
    /// writer swapped head while the engine was opened again (B1 of the
    /// review of #134). Where the row names it, this is the cut's commit:
    /// this uploader moves the row only with head, in one transaction,
    /// and a writer that moves head alone leaves the row naming the
    /// commit it moved head from (F1).
    pub head: CommitHash,
    /// The parent `head`'s commit records, read as `head_group` is;
    /// `None` for a volume's first commit. The check of a `cache`
    /// volume reads it to know whether head is the commit of the cut
    /// recorded as pending onto its base (M3.1c, `check::descent`).
    pub head_parent: Option<CommitHash>,
}

/// Object storage, as the uploader reaches it.
// As for `Local`: one thread's runtime, and the crate's own trait.
#[allow(async_fn_in_trait)]
pub trait Remote {
    /// Read head's row and head, and open the engine at head where it has
    /// none or has moved and holds no writes.
    async fn observe(&mut self) -> Result<Observed, RemoteError>;

    /// Write `data` at `offset` into the engine, uncommitted.
    fn write(&mut self, offset: u64, data: &[u8]) -> Result<(), RemoteError>;

    /// Write `len` bytes of zeros at `offset`, as a zero extent.
    fn write_zeroes(&mut self, offset: u64, len: u64) -> Result<(), RemoteError>;

    /// PUT the segments sealed so far, so that a cut is not held in
    /// memory until its commit.
    async fn put_sealed(&mut self) -> Result<(), RemoteError>;

    /// Commit what was written, with `cut`'s group in the commit, swapping
    /// head and the cut's row in one transaction to a row that names `cut`
    /// and the commit's hash, and `token` where one is given (a `cache`
    /// volume's pending record's, [`row::encode`]); the commit and the
    /// parent it records. The row's swap expects `expected`: the row as
    /// the check read it, `None` for no row. After an error the engine
    /// keeps its writes for the commit made again, and the error does not
    /// say whether it landed.
    async fn commit(
        &mut self,
        cut: CommittedCut,
        expected: Option<Vec<u8>>,
        token: Option<Token>,
    ) -> Result<Landed, RemoteError>;

    /// `snap/<name>` and its row, `None` where there is no such ref.
    async fn snapshot(&mut self, name: &str) -> Result<Option<Found>, RemoteError>;

    /// Publish `snapshot` on `commit`, a commit that has landed: PUT the
    /// ZFS manifest and SkyNBD's framed manifest, then, in one
    /// transaction, create `snap/<name>` on `commit` (expecting none) and
    /// put the snapshot's row. [`RemoteError::Conflict`] where the ref
    /// exists. After any error the caller looks the ref up: no error
    /// says that the transaction did not land.
    async fn publish(
        &mut self,
        commit: CommitHash,
        snapshot: &Snapshot<'_>,
    ) -> Result<(), RemoteError>;

    /// Retire `snap/<name>` where it names `commit` (M2.7b): in one
    /// transaction, delete the ref, compared with the value read just
    /// before, and its row. A ref that moved between the read and the
    /// transaction is read again, at most [`RETIRE_TRIES`] times in all,
    /// and then the error is [`RemoteError::Conflict`]; a refs store that
    /// fences writes and has no lease row for the volume gives
    /// [`RemoteError::Volume`] (L5 of the next look at #175). As for a publish,
    /// no error says that the transaction did not land: asked again, a
    /// retire that landed finds [`Retired::Gone`]. The commit's blocks and
    /// the manifests stay, for garbage collection (M4).
    ///
    /// A ref pinned for its commit is not deleted ([`Retired::Pinned`]; D1
    /// of #210's review, the lead's ruling). Before each try's
    /// transaction the ref's pins are read, and each holder's row
    /// ([`crate::publish::pin_row_key`]): a pin whose row records another
    /// commit was taken on the name as published before, and does not
    /// hold this one; a pin with no row, or a row that cannot be read, is
    /// taken to hold it (the conservative reading: a pin of SkyNBD's own,
    /// or of a later version, holds what it pins). The refs store's
    /// transaction cannot carry "no pin" as its condition, so the check
    /// comes before it: a pin that lands between the check and the
    /// transaction is not seen here. The clone closes that window from its
    /// side, reading the ref again after its pin lands and letting the pin
    /// go where the ref no longer names the commit
    /// (`skyzfsd`'s `clone::place`); what is left is a pin whose re-read
    /// also comes before the transaction lands, recorded as bounded.
    async fn retire(&mut self, name: &str, commit: CommitHash) -> Result<Retired, RemoteError>;

    /// Sweep the volume's objects (M4.4): roots from one version of the
    /// refs object as `roots` reads them, with the uploader's own, and
    /// each DELETE asked of `gate`. Only at rest: the driver calls it
    /// with no cut under way. By default a remote does not sweep.
    async fn sweep(
        &mut self,
        roots: &crate::gc::Roots,
        params: &skynbd_engine::sweep::SweepParams,
        gate: &dyn skynbd_engine::sweep::Gate,
    ) -> Result<skynbd_engine::sweep::SweepReport, RemoteError> {
        let _ = (roots, params, gate);
        Err(RemoteError::Volume("this remote does not sweep".into()))
    }

    /// Write this instance's base pin row naming `base` in a transaction
    /// of its own, where it does not name it already (M4.4, design note §5,
    /// the upgrade window): a `cache` volume made before the build has no
    /// row until its first commit. By default nothing: a remote that is
    /// not a `cache` volume's pins no base.
    async fn pin_base(&mut self, base: CommitHash) -> Result<(), RemoteError> {
        let _ = base;
        Ok(())
    }

    /// Delete this instance's base pin row where there is one and this
    /// remote pins no base (M4.4, design note §5): a volume that is
    /// `complete` (promoted by `serve --hydrate`, or left so by a rebase)
    /// reads no base, and a row left from its days as `cache` would keep
    /// the old base's closure for good. Another instance's row is not
    /// touched (B2 of the review of #313). By default nothing.
    async fn unpin_base(&mut self) -> Result<(), RemoteError> {
        Ok(())
    }

    /// Drop the writes not committed.
    fn discard(&mut self);

    /// Drop the writes and the engine itself: the next
    /// [`Remote::observe`] opens it at head. After a conflict, whose
    /// engine has a head that is no longer the volume's.
    fn reset(&mut self);
}

/// The engine of `skynbd-engine`, opened at the volume's head when first
/// observed.
pub struct EngineRemote<S, R> {
    store: S,
    refs: R,
    /// The store and refs the publishes and retires go through: `store`
    /// and `refs` unless [`EngineRemote::publishing_through`] gave others.
    publish_store: S,
    publish_refs: R,
    vol: VolumeId,
    cfg: EngineConfig,
    engine: Option<Engine<S, R>>,
    /// The writer's instance, which keys its base pin row (M4.4:
    /// [`crate::gc::basepin_key`], [`EngineRemote::with_instance`]).
    instance: Option<String>,
    /// Whether each commit writes the instance's base pin row (a `cache`
    /// volume's, M4.4: [`EngineRemote::with_base_pin`]).
    base_pin: bool,
}

impl<S: Clone, R: Clone> EngineRemote<S, R> {
    /// The volume `vol` in `store`, its refs in `refs`, for the engine
    /// and the publishes alike. Nothing is read until the first
    /// [`Remote::observe`].
    pub fn new(store: S, refs: R, vol: VolumeId, cfg: EngineConfig) -> Self {
        Self {
            publish_store: store.clone(),
            publish_refs: refs.clone(),
            store,
            refs,
            vol,
            cfg,
            engine: None,
            instance: None,
            base_pin: false,
        }
    }
}

impl<S, R> EngineRemote<S, R> {
    /// The remote, its publishes and retires (their manifests, their
    /// transactions, their lookups) going through `store` and `refs`,
    /// and the engine's cuts through those it was made with (M4.1: the
    /// meter's publish view and its cut view).
    pub fn publishing_through(mut self, store: S, refs: R) -> Self {
        self.publish_store = store;
        self.publish_refs = refs;
        self
    }

    /// The remote of the writer `instance` (the lease's holder): the
    /// base pin row it writes and lets go is its own,
    /// [`crate::gc::basepin_key`]`(instance)`, and no other instance's
    /// (M4.4, B2 of the review of #313). With no instance a remote lets
    /// no row go.
    pub fn with_instance(mut self, instance: &str) -> Self {
        self.instance = Some(instance.to_owned());
        self
    }

    /// The remote of a `cache` volume served by the writer `instance`
    /// (M4.4, design note §5, Q2): each commit's transaction also puts
    /// the instance's base pin row ([`crate::gc::basepin_key`]), naming
    /// the commit it went onto, so that the row names head's parent until
    /// the base advances and head after the next commit; a sweep anywhere
    /// keeps that commit. Another instance's row is never written.
    pub fn with_base_pin(self, instance: &str) -> Self {
        let mut remote = self.with_instance(instance);
        remote.base_pin = true;
        remote
    }

    /// The key of this instance's base pin row, where it has one.
    fn base_pin_key(&self) -> Option<String> {
        self.instance.as_deref().map(crate::gc::basepin_key)
    }

    /// The engine, where one is open.
    fn engine(&mut self) -> Result<&mut Engine<S, R>, RemoteError> {
        self.engine
            .as_mut()
            .ok_or_else(|| RemoteError::Volume("no engine is open: observe first".into()))
    }
}

impl<S, R: RefStore> EngineRemote<S, R> {
    /// Remove the reader pin rows expired past `roots`' margin at the
    /// sweep's `reference` (the store's clock), each only where it is
    /// still as read (a compare of the row onto itself, then its delete,
    /// in one transaction), so that a reader that renewed meanwhile keeps
    /// its row (non-blocking 2 of the review of #313). The sweep ignores
    /// such a row already, and its reader's deadline is past; a reader
    /// killed mid-read no longer leaves its row for good, nor blocks
    /// `delete --clone`. Best effort: a row that cannot be read or
    /// removed now is left for the next sweep.
    async fn drop_expired_readers(&self, roots: &crate::gc::Roots, reference: u64) {
        if roots.plants.has(crate::gc::GcPlants::READER_NEVER_EXPIRES) {
            return;
        }
        let Ok(rows) = self
            .refs
            .meta_list(self.vol, crate::gc::READER_PREFIX)
            .await
        else {
            return;
        };
        for (key, value) in rows {
            let Some(row) = crate::gc::ReaderRow::decode(&value) else {
                continue;
            };
            if !row.expired(reference, roots.margin_ms) {
                continue;
            }
            let ops = vec![
                RefOp::MetaCas {
                    key: key.clone(),
                    expected: Some(value.clone()),
                    value,
                },
                RefOp::MetaDelete { key },
            ];
            // A conflict: the row moved (renewed), and stays.
            let _ = self.refs.transact(self.vol, ops).await;
        }
    }

    /// The holders of the pins on `ref_name` (`snap/<name>`) that hold
    /// `commit`: every pin but one whose row records another commit
    /// ([`Remote::retire`]).
    async fn pinned_for(
        &self,
        name: &str,
        ref_name: &str,
        commit: CommitHash,
    ) -> Result<Vec<String>, RemoteError> {
        let mut holding = Vec::new();
        for holder in self.publish_refs.pins(self.vol, ref_name).await? {
            let row = self
                .publish_refs
                .meta_get(self.vol, &pin_row_key(name, &holder))
                .await?;
            let pinned = row.as_deref().and_then(decode_pin_row);
            if pinned.is_none_or(|pinned| pinned == commit) {
                holding.push(holder);
            }
        }
        Ok(holding)
    }
}

impl<S, R> Remote for EngineRemote<S, R>
where
    S: ObjectStore + Clone,
    R: RefStore + Clone,
{
    async fn observe(&mut self) -> Result<Observed, RemoteError> {
        let row = self.refs.meta_get(self.vol, ROW_KEY).await?;
        let head = self
            .refs
            .get(self.vol, "head")
            .await?
            .ok_or_else(|| RemoteError::Volume("the volume has no head".into()))?;
        let at_head = |engine: &Engine<S, R>| engine.head_commit_hash() == head.commit;
        match &self.engine {
            Some(engine) if at_head(engine) => {}
            Some(engine) if !engine.is_clean() => {
                let head_group = engine.commit_group(&head.commit).await?;
                let head_parent = engine.commit_parent(&head.commit).await?;
                return Ok(Observed {
                    row,
                    head_group,
                    current: false,
                    head: head.commit,
                    head_parent,
                });
            }
            _ => {
                self.engine = None;
                let engine = Engine::open(
                    self.store.clone(),
                    self.refs.clone(),
                    self.vol,
                    self.cfg.clone(),
                )
                .await?;
                self.engine = Some(engine);
            }
        }
        let engine = self.engine()?;
        // Head as the engine sits on it, not as read above: an engine
        // opened again read head a second time, and its swap expects
        // that read (B1 of the review of #134).
        Ok(Observed {
            row,
            head_group: engine.head_group(),
            current: engine.head_commit_hash() == head.commit,
            head: engine.head_commit_hash(),
            head_parent: engine.head_parent(),
        })
    }

    fn write(&mut self, offset: u64, data: &[u8]) -> Result<(), RemoteError> {
        Ok(self.engine()?.write(offset, data)?)
    }

    fn write_zeroes(&mut self, offset: u64, len: u64) -> Result<(), RemoteError> {
        Ok(self.engine()?.write_zeroes(offset, len)?)
    }

    async fn put_sealed(&mut self) -> Result<(), RemoteError> {
        Ok(self.engine()?.put_sealed().await?)
    }

    async fn commit(
        &mut self,
        cut: CommittedCut,
        expected: Option<Vec<u8>>,
        token: Option<Token>,
    ) -> Result<Landed, RemoteError> {
        let base_pin = self.base_pin.then(|| self.base_pin_key()).flatten();
        let engine = self.engine()?;
        engine.set_group(Some(cut.group));
        // The base this commit goes onto: head as the engine sits on it.
        let onto = engine.head_commit_hash();
        // The row names the commit it lands with: the engine knows the
        // commit's hash before the swap, and builds the ops from it (F1).
        let ops = move |commit: CommitHash| {
            let mut ops = vec![RefOp::MetaCas {
                key: ROW_KEY.into(),
                expected,
                value: row::encode_with(&cut, &commit, token.as_ref()),
            }];
            if let Some(key) = base_pin {
                ops.push(RefOp::MetaPut {
                    key,
                    value: crate::gc::encode_basepin(&onto),
                });
            }
            ops
        };
        let commit = engine.commit_naming(CommitKind::Flush, ops).await?;
        // The engine's head is the commit now: its parent is the head the
        // swap went onto (S2 of #207's review).
        Ok(Landed {
            commit,
            parent: engine.head_parent(),
        })
    }

    async fn snapshot(&mut self, name: &str) -> Result<Option<Found>, RemoteError> {
        Ok(crate::look::find(&self.publish_refs, self.vol, name).await?)
    }

    async fn publish(
        &mut self,
        commit: CommitHash,
        snapshot: &Snapshot<'_>,
    ) -> Result<(), RemoteError> {
        let ref_name = snap_ref(snapshot.name);
        // The manifests first, as `Engine::snapshot_create` PUTs its own
        // before the ref: a ref never names a snapshot whose manifest is
        // missing. A death between them leaves garbage, no ref. Both go
        // through the engine's one function for each, with the volume's
        // expectation: plain, the bytes as before; sealed, `SZMN` and SSNP
        // v2 (the engine plan's §1.9; the uploader's key is M4.5f's).
        let enc = &self.cfg.encryption;
        let zfs = skynbd_engine::zfs_manifest_bytes(enc, snapshot.manifest, self.vol)
            .map_err(|e| RemoteError::Volume(format!("the snapshot's ZFS manifest: {e}")))?;
        self.publish_store
            .put(&manifest_key(self.vol, snapshot.snap), zfs.into())
            .await?;
        let manifest = SnapshotManifest {
            snap_id: snapshot.snap,
            vol_id: self.vol,
            ref_name: ref_name.clone(),
            commit,
            parent_snap: None,
            kind: SnapKind::Manual,
            created_at_ms: now_ms(),
        };
        let encoded = skynbd_engine::snapshot_manifest_bytes(enc, &manifest)
            .map_err(|e| RemoteError::Volume(format!("the snapshot's manifest: {e}")))?;
        self.publish_store
            .put(
                &skynbd_engine::keys::snapshot(self.vol, snapshot.snap),
                encoded.into(),
            )
            .await?;
        let ops = vec![
            RefOp::CasRef {
                name: ref_name,
                expected: None,
                new_commit: Some(commit),
            },
            RefOp::MetaPut {
                key: snap_row_key(snapshot.name),
                value: snapshot.row.encode(),
            },
        ];
        match self.publish_refs.transact(self.vol, ops).await? {
            TxnOutcome::Committed => Ok(()),
            TxnOutcome::Conflict { .. } => Err(RemoteError::Conflict),
        }
    }

    async fn retire(&mut self, name: &str, commit: CommitHash) -> Result<Retired, RemoteError> {
        let ref_name = snap_ref(name);
        let mut current = self.publish_refs.get(self.vol, &ref_name).await?;
        for _ in 0..RETIRE_TRIES {
            let Some(value) = current else {
                return Ok(Retired::Gone);
            };
            if value.commit != commit {
                return Ok(Retired::Other(value.commit));
            }
            let holders = self.pinned_for(name, &ref_name, commit).await?;
            if !holders.is_empty() {
                return Ok(Retired::Pinned(holders));
            }
            let ops = vec![
                RefOp::CasRef {
                    name: ref_name.clone(),
                    expected: Some(value),
                    new_commit: None,
                },
                RefOp::MetaDelete {
                    key: snap_row_key(name),
                },
            ];
            let outcome = self
                .publish_refs
                .transact(self.vol, ops)
                .await
                .map_err(|e| {
                    match RemoteError::from(e) {
                        // `LeaseLost` with no holder, which the engine maps
                        // to a conflict: not `snap/T` moving.
                        RemoteError::Conflict => RemoteError::Volume(NO_LEASE_ROW.into()),
                        other => other,
                    }
                })?;
            match outcome {
                TxnOutcome::Committed => return Ok(Retired::Retired),
                TxnOutcome::Conflict { actual, .. } => current = actual,
            }
        }
        Err(RemoteError::Conflict)
    }

    async fn sweep(
        &mut self,
        roots: &crate::gc::Roots,
        params: &skynbd_engine::sweep::SweepParams,
        gate: &dyn skynbd_engine::sweep::Gate,
    ) -> Result<skynbd_engine::sweep::SweepReport, RemoteError> {
        if self.engine.is_none() {
            self.observe().await?;
        }
        // This daemon's own base pin row is not reported as another's.
        let own;
        let roots = match (&roots.instance, &self.instance) {
            (None, Some(instance)) => {
                own = crate::gc::Roots {
                    instance: Some(instance.clone()),
                    ..roots.clone()
                };
                &own
            }
            _ => roots,
        };
        let engine = self.engine()?;
        let report = engine.sweep(roots, params, gate).await?;
        if report.ended == Some(skynbd_engine::sweep::SweepEnd::Done) {
            if let Some(reference) = report.reference_ms {
                self.drop_expired_readers(roots, reference).await;
            }
        }
        Ok(report)
    }

    async fn pin_base(&mut self, base: CommitHash) -> Result<(), RemoteError> {
        let Some(key) = self.base_pin_key().filter(|_| self.base_pin) else {
            return Ok(());
        };
        let current = self.refs.meta_get(self.vol, &key).await?;
        if current.as_deref().and_then(crate::gc::decode_basepin) == Some(base) {
            return Ok(());
        }
        let ops = vec![RefOp::MetaPut {
            key,
            value: crate::gc::encode_basepin(&base),
        }];
        match self.refs.transact(self.vol, ops).await? {
            skynbd_refs::TxnOutcome::Committed => Ok(()),
            skynbd_refs::TxnOutcome::Conflict { .. } => Err(RemoteError::Conflict),
        }
    }

    async fn unpin_base(&mut self) -> Result<(), RemoteError> {
        if self.base_pin {
            return Ok(());
        }
        let Some(key) = self.base_pin_key() else {
            return Ok(());
        };
        if self.refs.meta_get(self.vol, &key).await?.is_none() {
            return Ok(());
        }
        // The row is keyed by this writer's instance, and only this
        // instance writes it: the delete takes no other instance's row,
        // which keeps the base that instance reads (B2 of the review of
        // #313).
        let ops = vec![RefOp::MetaDelete { key }];
        match self.refs.transact(self.vol, ops).await? {
            skynbd_refs::TxnOutcome::Committed => Ok(()),
            skynbd_refs::TxnOutcome::Conflict { .. } => Err(RemoteError::Conflict),
        }
    }

    fn discard(&mut self) {
        if let Some(engine) = self.engine.as_mut() {
            engine.discard_uncommitted();
        }
    }

    fn reset(&mut self) {
        self.engine = None;
    }
}

/// Now, in milliseconds since the Unix epoch, for a manifest's
/// `created_at_ms` (0 where the clock is before the epoch).
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use skynbd_format::FormatError;
    use skyzfs_crypt::{AuthKind, CryptError};

    use super::*;
    use crate::driver::{AuthFailures, Figures};

    /// D-T17 of the daemon's encryption plan (M4.5f): each error of the
    /// plan's §1.10 is counted in `auth_failures` by its kind; a refs
    /// object this daemon could not encode or seal, a sealed object where
    /// a plain one is expected, and an error of the store are not, and
    /// a segment id reused is counted as itself.
    #[test]
    fn errors_are_counted_by_their_kind_of_authentication() {
        let auth = |kind| CryptError::Auth(kind);
        let plain_where_sealed = || FormatError::PlainWhereSealed {
            magic: *b"SREF",
            version: 1,
        };
        let cases: Vec<(EngineError, Option<AuthFailure>)> = vec![
            (
                EngineError::Crypt(auth(AuthKind::Frame)),
                Some(AuthFailure::Frame),
            ),
            (
                EngineError::Format(FormatError::Crypt(auth(AuthKind::Object))),
                Some(AuthFailure::Object),
            ),
            (
                RefError::Format(FormatError::Crypt(auth(AuthKind::Object))).into(),
                Some(AuthFailure::Object),
            ),
            (
                RefError::Format(plain_where_sealed()).into(),
                Some(AuthFailure::Object),
            ),
            // A refs object refused at its opening for any other reason,
            // a short header among them, as a start's check counts it.
            (
                RefError::Format(FormatError::Truncated).into(),
                Some(AuthFailure::Object),
            ),
            (
                EngineError::Format(plain_where_sealed()),
                Some(AuthFailure::Object),
            ),
            (
                EngineError::Format(FormatError::Crypt(auth(AuthKind::Superblock))),
                Some(AuthFailure::Superblock),
            ),
            (
                EngineError::Corrupt(format!(
                    "the commit {} {}",
                    "ab".repeat(32),
                    skynbd_engine::ANOTHER_HASH
                )),
                Some(AuthFailure::Hash),
            ),
            // Not authentication.
            (
                RefError::Encode(FormatError::Crypt(auth(AuthKind::Object))).into(),
                None,
            ),
            (
                EngineError::Format(FormatError::SealedWherePlain {
                    magic: *b"SREF",
                    version: 2,
                }),
                None,
            ),
            (
                RefError::Format(FormatError::SealedWherePlain {
                    magic: *b"SREF",
                    version: 2,
                })
                .into(),
                None,
            ),
            (EngineError::Corrupt("the volume has no head".into()), None),
            (StoreError::Backend("unreachable".into()).into(), None),
        ];
        let mut figures = Figures::default();
        let mut expected = AuthFailures::default();
        for (e, kind) in cases {
            let said = e.to_string();
            let remote = RemoteError::from(e);
            match kind {
                Some(kind) => {
                    assert!(
                        matches!(&remote, RemoteError::Auth { kind: k, why } if *k == kind && *why == said),
                        "{said}: {remote:?}"
                    );
                    expected.count(kind);
                }
                None => assert!(
                    !matches!(remote, RemoteError::Auth { .. }),
                    "{said}: {remote:?}"
                ),
            }
            figures.count_error(&remote);
        }
        assert_eq!(figures.auth_failures, expected);
        assert_eq!(
            (
                expected.frame,
                expected.object,
                expected.superblock,
                expected.hash
            ),
            (1, 5, 1, 1)
        );
        assert_eq!(figures.errors, 13);
        assert_eq!(figures.segment_id_reused, 0);

        let id = skynbd_types::SegmentId(ulid::Ulid::from(5u128));
        let reused = RemoteError::from(EngineError::SegmentIdReused(id));
        assert_eq!(reused, RemoteError::SegmentIdReused(id.to_string()));
        figures.count_error(&reused);
        assert_eq!(figures.segment_id_reused, 1);
        assert_eq!(figures.auth_failures, expected);
    }
}
