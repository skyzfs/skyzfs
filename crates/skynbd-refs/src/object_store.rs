//! `ObjectRefStore`: the refs store *in* the object store (design D-M1,
//! D-M2) — the piece that makes multi-node correct, because every server
//! that can reach the bucket sees the same head.
//!
//! One `SREF` object per volume holds all of that volume's refs, pins and
//! meta rows; every mutation is read → apply → conditional PUT, so the
//! single write is the D13/I8 multi-op transaction and a concurrent
//! writer *loses the PUT* rather than diverging. An etag race (the PUT
//! lost but the caller's CAS expectations may still hold against the new
//! state) re-reads and re-applies; a real conflict surfaces exactly as it
//! does from the in-memory store.
//!
//! `watch()` is a local broadcast, as D-M1 argues it can be: under
//! single-writer-per-volume the owner makes every change, so its own
//! committed CASes are the change stream. A second process's writes are
//! not observed here — exclusivity is the D-M3 lease's job, not this
//! type's.
//!
//! Semantics are defined by `exercise_ref_store`, the same conformance
//! the in-memory store passes; the two-instance race tests in
//! `tests/object_refs.rs` are what this store adds over it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use skynbd_format::{Codec, FormatError, RefsObject, SealedRefs, FRAME_LEN};
use skynbd_store::{ObjectStore, Precondition, StoreError};
use skynbd_types::VolumeId;
use skyzfs_crypt::LineageKey;

use crate::plant::{planted, Plant};
use crate::{
    lease, CasOutcome, Clock, Lease, LeaseConfig, LeaseOutcome, RefError, RefEvent, RefExpectation,
    RefOp, RefStore, RefValue, RenewOutcome, Result, TxnOutcome, WATCH_CAPACITY,
};

/// The volume's refs object (design §5.1). Lives beside `sb/` and `base`
/// at the volume root, which GC never sweeps (it collects only the
/// content prefixes).
pub fn refs_key(vol: VolumeId) -> String {
    format!("skynbd/v1/{vol}/refs")
}

/// Retries for pure etag races — writers colliding on the *object*, not
/// on a ref. Each retry re-reads and re-evaluates, so a genuine CAS
/// conflict exits the loop as `Conflict` on its first re-evaluation;
/// only live interleaving consumes attempts.
const RACE_RETRIES: usize = 16;

/// A volume's rows in transferable form (hydration and export, D-M4).
#[derive(Debug, Default, Clone)]
pub(crate) struct VolumeRows {
    pub(crate) refs: Vec<(String, RefValue)>,
    pub(crate) pins: Vec<(String, String)>,
    pub(crate) meta: Vec<(String, Vec<u8>)>,
}

/// A volume's decoded state plus the version that guards its next write.
#[derive(Debug, Default, Clone)]
struct VolumeState {
    refs: BTreeMap<String, RefValue>,
    pins: BTreeMap<String, BTreeSet<String>>,
    meta: BTreeMap<String, Vec<u8>>,
    owner: Option<(String, u64, u64)>,
    /// The `seq` of the sealed object read (SREF v2); 0 where there was
    /// no object, or the store is plain.
    seq: u64,
    /// The digest of the body read ([`RefsVersion::digest`]); zeros where
    /// there was no object.
    digest: [u8; 32],
}

/// A refusal of the refs object's bytes: `RefError::Format`, never the
/// store's `Backend` (the engine plan's Q4), so that a caller can tell an
/// object that fails its tag from a store that does not answer.
fn refused(e: FormatError) -> RefError {
    if planted(Plant::AuthAsBackend) {
        return RefError::Backend(e.to_string());
    }
    RefError::Format(e)
}

/// A refs object that could not be written: `RefError::Encode`, a local
/// failure (the rows' encode, the seal and its salt's randomness, a `seq`
/// at its end), never `RefError::Format`, which is a verdict on stored
/// bytes (the review of #339).
fn unwritten(e: FormatError) -> RefError {
    RefError::Encode(e)
}

/// `bytes` opened as `vol`'s refs object under the expectation `key`
/// (plain where `None`): its rows and its `seq`, 0 for a plain object.
/// Each decoder refuses the other's objects by their version
/// (`SealedWherePlain`, `PlainWhereSealed`); nothing here looks at the
/// object to choose.
fn open_refs(bytes: &[u8], key: Option<&LineageKey>, vol: VolumeId) -> Result<(RefsObject, u64)> {
    match key {
        None => Ok((RefsObject::decode(bytes).map_err(refused)?, 0)),
        Some(key) => {
            let sealed = SealedRefs::open(bytes, key, vol).map_err(refused)?;
            Ok((sealed.rows, sealed.seq))
        }
    }
}

/// The digest of a version's plaintext body ([`RefsVersion::digest`]):
/// for a sealed object (`sealed`), postcard of its rows and then `seq`,
/// as `SealedRefs::seal` encodes it, made again from what was opened; for
/// a plain one, its bytes after the frame.
fn body_digest(sealed: bool, bytes: &[u8], rows: &RefsObject, seq: u64) -> Result<[u8; 32]> {
    let digest = if sealed {
        let body = postcard::to_allocvec(&(rows, seq))
            .map_err(|e| refused(FormatError::Encode(e.to_string())))?;
        blake3::hash(&body)
    } else {
        blake3::hash(bytes.get(FRAME_LEN..).unwrap_or_default())
    };
    Ok(*digest.as_bytes())
}

impl VolumeState {
    fn decode(bytes: &[u8], key: Option<&LineageKey>, vol: VolumeId) -> Result<Self> {
        let (obj, seq) = open_refs(bytes, key, vol)?;
        let digest = body_digest(key.is_some(), bytes, &obj, seq)?;
        let mut state = Self {
            owner: obj.owner,
            seq,
            digest,
            ..Self::default()
        };
        for (name, commit, generation) in obj.refs {
            state.refs.insert(name, RefValue { commit, generation });
        }
        for (name, holder) in obj.pins {
            state.pins.entry(name).or_default().insert(holder);
        }
        state.meta = obj.meta.into_iter().collect();
        Ok(state)
    }

    /// The rows as the refs object holds them.
    fn rows(&self) -> RefsObject {
        RefsObject {
            refs: self
                .refs
                .iter()
                .map(|(n, v)| (n.clone(), v.commit, v.generation))
                .collect(),
            pins: self
                .pins
                .iter()
                .flat_map(|(n, hs)| hs.iter().map(move |h| (n.clone(), h.clone())))
                .collect(),
            meta: self
                .meta
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            owner: self.owner.clone(),
        }
    }

    /// `rows` as the next write seals them: at `seq` 1 where no object
    /// was read, else at the `seq` read plus one, whoever wrote it (the
    /// formats plan's Q7, the note's §6).
    fn to_seal(&self, rows: RefsObject) -> Result<SealedRefs> {
        let read = SealedRefs {
            rows,
            seq: self.seq,
        };
        let seq = if planted(Plant::SeqKept) {
            read.seq
        } else if planted(Plant::SeqRestarts) || read.seq == 0 {
            1
        } else {
            read.next_seq().map_err(unwritten)?
        };
        Ok(SealedRefs { seq, ..read })
    }

    /// The state as `vol`'s refs object: SREF v1 where `key` is `None`,
    /// else SREF v2 sealed for `vol` at the next `seq`; with the version
    /// it is (M4.5f), its `seq` and its body's digest.
    fn encode(
        &self,
        key: Option<&LineageKey>,
        vol: VolumeId,
    ) -> Result<(bytes::Bytes, u64, [u8; 32])> {
        let rows = self.rows();
        let (bytes, seq, digest) = match key {
            None => {
                let bytes = rows.encode().map_err(unwritten)?;
                let digest = body_digest(false, &bytes, &rows, 0)?;
                (bytes, 0, digest)
            }
            Some(key) => {
                let sealed = self.to_seal(rows)?;
                let digest = body_digest(true, &[], &sealed.rows, sealed.seq)?;
                let seq = sealed.seq;
                (sealed.seal(key, vol).map_err(unwritten)?, seq, digest)
            }
        };
        Ok((bytes.into(), seq, digest))
    }

    /// The rows as a version holds them (M4.5f).
    fn view_rows(&self) -> RefsRows {
        RefsRows {
            refs: self.refs.clone(),
            pins: self.pins.clone(),
            meta: self.meta.clone(),
        }
    }

    /// The version read, as a guard is shown it.
    fn read_view(&self) -> VersionView {
        VersionView {
            seq: self.seq,
            digest: self.digest,
            rows: self.view_rows(),
        }
    }

    /// The transaction semantics of [`crate::MemoryRefStore::transact`],
    /// verbatim: every CAS validates against the pre-transaction state,
    /// then all ops apply. Returns the events a commit should broadcast.
    fn apply(
        &mut self,
        vol: VolumeId,
        ops: &[RefOp],
    ) -> std::result::Result<Vec<RefEvent>, TxnOutcome> {
        for (i, op) in ops.iter().enumerate() {
            match op {
                RefOp::CasRef { name, expected, .. } => {
                    let current = self.refs.get(name).copied();
                    if current != *expected {
                        return Err(TxnOutcome::Conflict {
                            op_index: i,
                            actual: current,
                        });
                    }
                }
                RefOp::MetaCas { key, expected, .. } if self.meta.get(key) != expected.as_ref() => {
                    return Err(TxnOutcome::Conflict {
                        op_index: i,
                        actual: None,
                    });
                }
                RefOp::MetaNoneUnder { prefix }
                    if self
                        .meta
                        .range(prefix.clone()..)
                        .next()
                        .is_some_and(|(key, _)| key.starts_with(prefix.as_str())) =>
                {
                    return Err(TxnOutcome::Conflict {
                        op_index: i,
                        actual: None,
                    });
                }
                _ => {}
            }
        }
        let mut events = Vec::new();
        for op in ops {
            match op {
                RefOp::CasRef {
                    name,
                    expected,
                    new_commit,
                } => {
                    let stored = match new_commit {
                        Some(commit) => {
                            let generation = expected.map(|e| e.generation + 1).unwrap_or(0);
                            let v = RefValue {
                                commit: *commit,
                                generation,
                            };
                            self.refs.insert(name.clone(), v);
                            Some(v)
                        }
                        None => {
                            self.refs.remove(name);
                            None
                        }
                    };
                    events.push(RefEvent {
                        vol,
                        name: name.clone(),
                        value: stored,
                    });
                }
                RefOp::Pin { name, holder } => {
                    self.pins
                        .entry(name.clone())
                        .or_default()
                        .insert(holder.clone());
                }
                RefOp::Unpin { name, holder } => {
                    if let Some(set) = self.pins.get_mut(name) {
                        set.remove(holder);
                        if set.is_empty() {
                            self.pins.remove(name);
                        }
                    }
                }
                RefOp::MetaPut { key, value } | RefOp::MetaCas { key, value, .. } => {
                    self.meta.insert(key.clone(), value.clone());
                }
                RefOp::MetaDelete { key } => {
                    self.meta.remove(key);
                }
                RefOp::MetaNoneUnder { .. } => {}
            }
        }
        Ok(events)
    }
}

pub struct ObjectRefStore<S> {
    store: S,
    events: tokio::sync::broadcast::Sender<RefEvent>,
    clock: Clock,
    /// The identity this store writes under. `Some` makes every mutation
    /// fenced (design D-M3): a volume owned by anyone else refuses the
    /// write with `LeaseLost` — checked against the freshly-read state on
    /// every attempt, which is exactly the moment a thief's etag bump
    /// forces a re-read. `None` (default) trusts the caller: single-node
    /// mode and tests.
    owner: Option<LeaseConfig>,
    /// The lineage key the refs objects are sealed under (SREF v2), or
    /// `None` for plain ones (SREF v1): the instance's expectation, for
    /// every volume it is asked about (the engine plan's §1.7, Q3).
    key: Option<Arc<LineageKey>>,
    /// The guard every write passes (M4.5f's `refs.mark`,
    /// [`RefsGuard`]); `None`: no guard.
    guard: Option<Arc<dyn RefsGuard>>,
}

/// A refs object's rows, as one version holds them (M4.5f): its refs,
/// its pins and its meta rows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RefsRows {
    /// The refs, by name.
    pub refs: BTreeMap<String, RefValue>,
    /// The pins: each ref's holders.
    pub pins: BTreeMap<String, BTreeSet<String>>,
    /// The meta rows, by key.
    pub meta: BTreeMap<String, Vec<u8>>,
}

impl RefsRows {
    /// The commit `head` names, where it names one.
    pub fn head(&self) -> Option<skynbd_types::CommitHash> {
        self.refs.get("head").map(|v| v.commit)
    }
}

/// One version of a volume's refs object with its rows, from one GET
/// ([`ObjectRefStore::version_view`]): what M4.5f's `refs.mark` judges
/// (the daemon plan's §1.11.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionView {
    /// The object's write count (SREF v2); 0 for a plain object.
    pub seq: u64,
    /// BLAKE3 of the plaintext body, as [`RefsVersion::digest`].
    pub digest: [u8; 32],
    /// The rows the version holds.
    pub rows: RefsRows,
}

/// A guard's refusal of a write ([`RefsGuard::admit`]): the write is not
/// sent, and the caller is told [`RefError::Refused`] with these words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub String);

/// A guard's answer to a write it does not refuse ([`RefsGuard::admit`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admitted {
    /// The write is sent.
    Yes,
    /// The version read is below one that a write through the same guard
    /// landed while the read was in flight: no verdict on it, and the
    /// write is not sent. It is made again on a fresh read, as after a
    /// lost etag race, which its PUT would have lost.
    Moved,
}

/// What every write of a guarded [`ObjectRefStore`] passes (M4.5f, the
/// daemon plan's §1.11.2): `before_read` before the version the write is
/// made on is read, `admit` after it has been read and opened (never on a
/// store error, nor on an object that fails its tag) and before its PUT,
/// and `landed` once the PUT has landed, with the version written. A
/// write refused by `admit` sends nothing, and so does one it finds
/// [`Admitted::Moved`]. Where no refs object is read, the store refuses
/// the write itself and `admit` is not called: an absent object is no
/// version, and a guard records verdicts on authenticated versions only.
pub trait RefsGuard: Send + Sync {
    /// Where the guard stands as a write's read of `vol` begins (for the
    /// refs mark, its `seq`), handed back to `admit` with the version
    /// read: a version that the guard's own writes moved past while the
    /// read was in flight is then told from a replay (M4.5g, B1).
    fn before_read(&self, vol: VolumeId) -> u64;

    /// Whether a write may be made on `read`, the version of `vol` read
    /// from a read begun with the guard at `since` ([`Self::before_read`]),
    /// whose rows the write makes `after`.
    fn admit(
        &self,
        vol: VolumeId,
        read: &VersionView,
        since: u64,
        after: &RefsRows,
    ) -> std::result::Result<Admitted, Refused>;

    /// The write landed: `written` is the version it wrote.
    fn landed(&self, vol: VolumeId, written: &VersionView);
}

/// One version of a volume's refs object, as [`ObjectRefStore::version`]
/// reads it (M4.5e; for M4.5f's `refs.mark`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefsVersion {
    /// The object's write count (SREF v2); 0 for a plain object, which
    /// has none.
    pub seq: u64,
    /// BLAKE3 of the plaintext body: a sealed object's opened plaintext
    /// (postcard of its rows and `seq`, as `SealedRefs::seal` encodes
    /// it), or a plain object's bytes after its frame.
    pub digest: [u8; 32],
}

impl<S: ObjectStore> ObjectRefStore<S> {
    /// A store of plain refs objects (SREF v1); a sealed one is refused
    /// as `RefError::Format(SealedWherePlain)`.
    pub fn new(store: S) -> Self {
        Self::expecting(store, None)
    }

    /// A store of sealed refs objects (SREF v2) under `key`, each sealed
    /// for the volume it is the refs of; a plain one is refused as
    /// `RefError::Format(PlainWhereSealed)`, one that fails its tag as
    /// `RefError::Format(Crypt(Auth(Object)))`. Every write seals the
    /// next `seq` of the version it read, 1 for the first.
    pub fn sealed(store: S, key: Arc<LineageKey>) -> Self {
        Self::expecting(store, Some(key))
    }

    /// The one constructor for a volume whose expectation the caller
    /// holds: [`Self::new`] for `None`, [`Self::sealed`] for `Some`, so
    /// that a caller that builds refs stores for plain and encrypted
    /// volumes names the key at each and cannot forget it.
    pub fn expecting(store: S, key: Option<Arc<LineageKey>>) -> Self {
        Self {
            store,
            events: tokio::sync::broadcast::channel(WATCH_CAPACITY).0,
            clock: crate::system_clock(),
            owner: None,
            key,
            guard: None,
        }
    }

    /// The store, every write of it passing `guard` (M4.5f, [`RefsGuard`]).
    pub fn with_guard(mut self, guard: Arc<dyn RefsGuard>) -> Self {
        self.guard = Some(guard);
        self
    }

    /// The volume's refs object's version with its rows, from one GET
    /// (M4.5f): `None` where there is no object. Refused as the other
    /// reads are. Not guarded: a read changes nothing.
    pub async fn version_view(&self, vol: VolumeId) -> Result<Option<VersionView>> {
        let bytes = match self.store.get(&refs_key(vol), None).await {
            Ok(bytes) => bytes,
            Err(StoreError::NotFound(_)) => return Ok(None),
            Err(e) => return Err(RefError::Backend(e.to_string())),
        };
        Ok(Some(
            VolumeState::decode(&bytes, self.key.as_deref(), vol)?.read_view(),
        ))
    }

    /// `state`'s write, as read: passed by the guard (M4.5f), encoded,
    /// and PUT under `pre`; the guard told where it landed. `read` is the
    /// version the write is made on, `None` where no refs object was read:
    /// a guarded store then refuses the write without asking its guard,
    /// since nothing was opened that it could judge, and never makes a
    /// refs object anew. `since` is where the guard stood before the read
    /// ([`RefsGuard::before_read`]); a version it finds moved past is
    /// answered as a lost etag race, and the caller reads again.
    async fn put_guarded(
        &self,
        vol: VolumeId,
        read: Option<&VersionView>,
        since: u64,
        state: &VolumeState,
        pre: Precondition,
    ) -> Result<std::result::Result<(), StoreError>> {
        if let Some(guard) = &self.guard {
            let Some(read) = read else {
                return Err(RefError::Refused(format!(
                    "no refs object for {vol} was read: a guarded store judges and \
                     writes none"
                )));
            };
            let admitted = guard
                .admit(vol, read, since, &state.view_rows())
                .map_err(|Refused(why)| RefError::Refused(why))?;
            if admitted == Admitted::Moved {
                return Ok(Err(StoreError::PreconditionFailed(format!(
                    "{}: a write through the same guard landed during the read",
                    refs_key(vol)
                ))));
            }
        }
        let (bytes, seq, digest) = state.encode(self.key.as_deref(), vol)?;
        match self.store.put_if(&refs_key(vol), bytes, pre).await {
            Ok(_) => {
                if let Some(guard) = &self.guard {
                    let written = VersionView {
                        seq,
                        digest,
                        rows: state.view_rows(),
                    };
                    guard.landed(vol, &written);
                }
                Ok(Ok(()))
            }
            Err(e) => Ok(Err(e)),
        }
    }

    /// The volume's refs object's version, from one GET: its `seq` and
    /// the digest of its plaintext body; `None` where there is no
    /// object. Refused as the other reads are.
    pub async fn version(&self, vol: VolumeId) -> Result<Option<RefsVersion>> {
        let bytes = match self.store.get(&refs_key(vol), None).await {
            Ok(bytes) => bytes,
            Err(StoreError::NotFound(_)) => return Ok(None),
            Err(e) => return Err(RefError::Backend(e.to_string())),
        };
        let (rows, seq) = open_refs(&bytes, self.key.as_deref(), vol)?;
        // Of every object `seal` wrote, its body byte for byte.
        let digest = body_digest(self.key.is_some(), &bytes, &rows, seq)?;
        Ok(Some(RefsVersion { seq, digest }))
    }

    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    /// Fence all writes to `cfg.holder`'s leases, and renew for free: any
    /// successful write by the recorded owner pushes its expiry out by
    /// `cfg.ttl_ms` — the object is being rewritten anyway (D-M3's
    /// "every commit renews the lease").
    pub fn with_owner(mut self, cfg: LeaseConfig) -> Self {
        self.owner = Some(cfg);
        self
    }

    /// Startup capability check: a backend without conditional writes
    /// cannot host refs, and that must fail at boot with a clear message
    /// rather than mid-transaction.
    pub async fn probe(store: &S) -> Result<()> {
        let key = "skynbd/v1/.cond-probe";
        match store
            .put_if(
                key,
                bytes::Bytes::from_static(b"probe"),
                Precondition::IfNoneMatch,
            )
            .await
        {
            Ok(_) | Err(StoreError::PreconditionFailed(_)) => {
                let _ = store.delete(key).await;
                Ok(())
            }
            Err(StoreError::Unsupported(what)) => Err(RefError::Backend(format!(
                "object store lacks conditional writes ({what}); \
                 refs cannot live there — use redb"
            ))),
            Err(e) => Err(RefError::Backend(format!("conditional probe: {e}"))),
        }
    }

    /// The volume's full row set, verbatim — the cadence tier's
    /// hydration read (design D-M4). Generations and pin holders carry
    /// over exactly, so a cache seeded from this is indistinguishable
    /// from the authority it mirrors.
    pub(crate) async fn volume_rows(&self, vol: VolumeId) -> Result<VolumeRows> {
        let state = self.load(vol).await?.0;
        Ok(VolumeRows {
            refs: state.refs.into_iter().collect(),
            pins: state
                .pins
                .into_iter()
                .flat_map(|(n, hs)| hs.into_iter().map(move |h| (n.clone(), h)))
                .collect(),
            meta: state.meta.into_iter().collect(),
        })
    }

    /// Replace the volume's refs/pins/meta wholesale — the cadence
    /// tier's export write. Fenced like any other mutation (a foreign
    /// owner is `LeaseLost`), renews the lease for free, and preserves
    /// the freshly-read owner row rather than what the cache believes.
    /// Emits no events: the exporting cache already broadcast them.
    pub(crate) async fn replace_volume(&self, vol: VolumeId, rows: VolumeRows) -> Result<()> {
        self.update_inner(vol, true, replace_rows(rows)).await
    }

    /// [`Self::replace_volume`] under an explicit principal (task 15h):
    /// the export write of a volume whose lease a *node* holds — fenced
    /// against exactly that `(holder, epoch)` instead of the ambient
    /// `cfg.holder`.
    pub(crate) async fn replace_volume_as(
        &self,
        vol: VolumeId,
        rows: VolumeRows,
        holder: &str,
        epoch: u64,
    ) -> Result<()> {
        self.update_as(vol, holder, epoch, replace_rows(rows)).await
    }

    /// The version a guarded write is made on: `None` with no guard, and
    /// where no refs object was read (`IfNoneMatch`: [`Self::load`] made
    /// an empty state, which is no version).
    fn read_for_guard(&self, state: &VolumeState, pre: &Precondition) -> Option<VersionView> {
        match pre {
            Precondition::IfMatch(_) => self.guard.as_ref().map(|_| state.read_view()),
            Precondition::IfNoneMatch => None,
        }
    }

    /// Current state + the precondition for replacing it. An absent
    /// object is an empty volume created with `IfNoneMatch`.
    async fn load(&self, vol: VolumeId) -> Result<(VolumeState, Precondition)> {
        match self.store.get_versioned(&refs_key(vol)).await {
            Ok((bytes, etag)) => Ok((
                VolumeState::decode(&bytes, self.key.as_deref(), vol)?,
                Precondition::IfMatch(etag),
            )),
            Err(StoreError::NotFound(_)) => Ok((VolumeState::default(), Precondition::IfNoneMatch)),
            Err(e) => Err(RefError::Backend(e.to_string())),
        }
    }

    /// Read → mutate → conditional write, retrying pure etag races.
    /// `mutate` runs against fresh state on every attempt, so its own
    /// conflict answers stay correct under interleaving.
    async fn update<T>(
        &self,
        vol: VolumeId,
        mutate: impl FnMut(&mut VolumeState) -> std::result::Result<(T, Vec<RefEvent>), T>,
    ) -> Result<T> {
        self.update_inner(vol, true, mutate).await
    }

    /// `fenced: false` is for the lease operations themselves — stealing
    /// is precisely a write by a non-owner, and [`lease::acquire`] is its
    /// own authority on when that is legal.
    async fn update_inner<T>(
        &self,
        vol: VolumeId,
        fenced: bool,
        mut mutate: impl FnMut(&mut VolumeState) -> std::result::Result<(T, Vec<RefEvent>), T>,
    ) -> Result<T> {
        for _ in 0..RACE_RETRIES {
            let since = self.guard.as_ref().map_or(0, |g| g.before_read(vol));
            let (mut state, pre) = self.load(vol).await?;
            let read = self.read_for_guard(&state, &pre);
            // The D-M3 fence. A thief's steal bumped the object's etag, so
            // our next put_if fails, we land back here with fresh state,
            // and see the foreign owner. This is the moment the design
            // describes as "its next commit's CAS fails".
            if fenced {
                if let (Some(cfg), Some((h, epoch, _))) = (&self.owner, &state.owner) {
                    if h != &cfg.holder {
                        return Err(RefError::LeaseLost {
                            vol,
                            holder: h.clone(),
                            epoch: *epoch,
                        });
                    }
                }
            }
            let (out, events) = match mutate(&mut state) {
                Ok(v) => v,
                // The mutation itself says no (CAS conflict): nothing to
                // write, the answer is final for the state we read.
                Err(out) => return Ok(out),
            };
            // Renew for free: this write is the owner's heartbeat.
            if fenced {
                if let (Some(cfg), Some((h, _, expires))) = (&self.owner, &mut state.owner) {
                    if h == &cfg.holder {
                        *expires = (self.clock)().saturating_add(cfg.ttl_ms);
                    }
                }
            }
            match self
                .put_guarded(vol, read.as_ref(), since, &state, pre)
                .await?
            {
                Ok(()) => {
                    for ev in events {
                        let _ = self.events.send(ev);
                    }
                    return Ok(out);
                }
                Err(StoreError::PreconditionFailed(_)) => continue,
                Err(e) => return Err(RefError::Backend(e.to_string())),
            }
        }
        Err(RefError::Backend(format!(
            "refs object for {vol} contended beyond {RACE_RETRIES} retries"
        )))
    }

    /// [`Self::update_inner`] fenced under an **explicit** `(holder,
    /// epoch)` principal (Invariant F, task 15h) instead of the ambient
    /// `cfg.holder`: unless the freshly-read owner row matches exactly,
    /// the mutation fails with `LeaseLost` carrying the actual owner.
    /// The explicit fence supersedes the ambient one — a server
    /// executing a node's transaction acts under the node's identity.
    /// A matching write still renews the lease for free when this store
    /// knows a TTL (D-M3: every commit is the owner's heartbeat).
    async fn update_as<T>(
        &self,
        vol: VolumeId,
        holder: &str,
        epoch: u64,
        mut mutate: impl FnMut(&mut VolumeState) -> std::result::Result<(T, Vec<RefEvent>), T>,
    ) -> Result<T> {
        for _ in 0..RACE_RETRIES {
            let since = self.guard.as_ref().map_or(0, |g| g.before_read(vol));
            let (mut state, pre) = self.load(vol).await?;
            let read = self.read_for_guard(&state, &pre);
            let current = state.owner.as_ref().map(tuple_to_lease);
            lease::fence(current.as_ref(), vol, holder, epoch)?;
            let (out, events) = match mutate(&mut state) {
                Ok(v) => v,
                Err(out) => return Ok(out),
            };
            if let (Some(cfg), Some((_, _, expires))) = (&self.owner, &mut state.owner) {
                *expires = (self.clock)().saturating_add(cfg.ttl_ms);
            }
            match self
                .put_guarded(vol, read.as_ref(), since, &state, pre)
                .await?
            {
                Ok(()) => {
                    for ev in events {
                        let _ = self.events.send(ev);
                    }
                    return Ok(out);
                }
                Err(StoreError::PreconditionFailed(_)) => continue,
                Err(e) => return Err(RefError::Backend(e.to_string())),
            }
        }
        Err(RefError::Backend(format!(
            "refs object for {vol} contended beyond {RACE_RETRIES} retries"
        )))
    }
}

/// The `replace_volume` mutation, shared by the ambient and explicit
/// export paths.
fn replace_rows(
    rows: VolumeRows,
) -> impl FnMut(&mut VolumeState) -> std::result::Result<((), Vec<RefEvent>), ()> {
    move |state| {
        state.refs = rows.refs.iter().cloned().collect();
        state.pins.clear();
        for (name, holder) in &rows.pins {
            state
                .pins
                .entry(name.clone())
                .or_default()
                .insert(holder.clone());
        }
        state.meta = rows.meta.iter().cloned().collect();
        Ok(((), vec![]))
    }
}

#[async_trait::async_trait]
impl<S: ObjectStore> RefStore for ObjectRefStore<S> {
    fn expectation(&self) -> RefExpectation {
        match &self.key {
            None => RefExpectation::Plain,
            Some(key) => RefExpectation::of_key(key),
        }
    }

    async fn get(&self, vol: VolumeId, name: &str) -> Result<Option<RefValue>> {
        Ok(self.load(vol).await?.0.refs.get(name).copied())
    }

    async fn compare_and_swap(
        &self,
        vol: VolumeId,
        name: &str,
        expected: Option<RefValue>,
        new_commit: Option<skynbd_types::CommitHash>,
    ) -> Result<CasOutcome> {
        let op = RefOp::CasRef {
            name: name.to_string(),
            expected,
            new_commit,
        };
        self.update(vol, |state| {
            let ops = std::slice::from_ref(&op);
            match state.apply(vol, ops) {
                Ok(events) => {
                    let stored = state.refs.get(name).copied();
                    Ok((CasOutcome::Committed(stored), events))
                }
                Err(TxnOutcome::Conflict { actual, .. }) => Err(CasOutcome::Conflict(actual)),
                Err(TxnOutcome::Committed) => unreachable!("apply never returns Committed"),
            }
        })
        .await
    }

    async fn list(&self, vol: VolumeId) -> Result<Vec<(String, RefValue)>> {
        Ok(self.load(vol).await?.0.refs.into_iter().collect())
    }

    fn watch(&self) -> tokio::sync::broadcast::Receiver<RefEvent> {
        self.events.subscribe()
    }

    async fn transact(&self, vol: VolumeId, ops: Vec<RefOp>) -> Result<TxnOutcome> {
        self.update(vol, |state| match state.apply(vol, &ops) {
            Ok(events) => Ok((TxnOutcome::Committed, events)),
            Err(conflict) => Err(conflict),
        })
        .await
    }

    async fn transact_as(
        &self,
        vol: VolumeId,
        ops: Vec<RefOp>,
        holder: &str,
        epoch: u64,
    ) -> Result<TxnOutcome> {
        self.update_as(vol, holder, epoch, |state| match state.apply(vol, &ops) {
            Ok(events) => Ok((TxnOutcome::Committed, events)),
            Err(conflict) => Err(conflict),
        })
        .await
    }

    async fn pins(&self, vol: VolumeId, name: &str) -> Result<Vec<String>> {
        Ok(self
            .load(vol)
            .await?
            .0
            .pins
            .get(name)
            .map(|s| s.iter().cloned().collect())
            .unwrap_or_default())
    }

    async fn meta_get(&self, vol: VolumeId, key: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.load(vol).await?.0.meta.get(key).cloned())
    }

    /// One GET of the refs object: one version.
    async fn rows(&self, vol: VolumeId) -> Result<crate::Rows> {
        let rows = self.volume_rows(vol).await?;
        Ok(crate::Rows {
            refs: rows.refs,
            pins: rows.pins,
            meta: rows.meta,
            one_version: true,
        })
    }

    async fn meta_list(&self, vol: VolumeId, prefix: &str) -> Result<Vec<(String, Vec<u8>)>> {
        Ok(self
            .load(vol)
            .await?
            .0
            .meta
            .range(prefix.to_string()..)
            .take_while(|(k, _)| k.starts_with(prefix))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect())
    }

    async fn lease_acquire(
        &self,
        vol: VolumeId,
        holder: &str,
        ttl_ms: u64,
    ) -> Result<LeaseOutcome> {
        let holder = holder.to_string();
        let clock = std::sync::Arc::clone(&self.clock);
        self.update_inner(vol, false, move |state| {
            let current = state.owner.as_ref().map(tuple_to_lease);
            let (write, outcome) = lease::acquire(current.as_ref(), &holder, ttl_ms, clock());
            match write {
                Some(l) => {
                    state.owner = Some((l.holder.clone(), l.epoch, l.expires_at_ms));
                    Ok((outcome, vec![]))
                }
                // Held: nothing to write, the answer is final.
                None => Err(outcome),
            }
        })
        .await
    }

    async fn lease_renew(
        &self,
        vol: VolumeId,
        holder: &str,
        epoch: u64,
        ttl_ms: u64,
    ) -> Result<RenewOutcome> {
        let holder = holder.to_string();
        let clock = std::sync::Arc::clone(&self.clock);
        // Unfenced as the other lease operations: the rule is its own
        // authority. The read and the write are one conditional PUT on the
        // object's etag, so a take in between makes the PUT fail and the
        // rule is judged again on the row the take wrote.
        self.update_inner(vol, false, move |state| {
            let current = state.owner.as_ref().map(tuple_to_lease);
            let (write, outcome) = lease::renew(current.as_ref(), &holder, epoch, ttl_ms, clock());
            match write {
                Some(l) => {
                    state.owner = Some((l.holder.clone(), l.epoch, l.expires_at_ms));
                    Ok((outcome, vec![]))
                }
                // Not held: nothing to write, the answer is final.
                None => Err(outcome),
            }
        })
        .await
    }

    async fn lease_release(&self, vol: VolumeId, holder: &str) -> Result<()> {
        let holder = holder.to_string();
        self.update_inner(vol, false, move |state| {
            let current = state.owner.as_ref().map(tuple_to_lease);
            match lease::release(current.as_ref(), &holder) {
                Some(l) => {
                    state.owner = Some((l.holder.clone(), l.epoch, l.expires_at_ms));
                    Ok(((), vec![]))
                }
                None => Err(()),
            }
        })
        .await
    }

    async fn lease_get(&self, vol: VolumeId) -> Result<Option<Lease>> {
        Ok(self.load(vol).await?.0.owner.as_ref().map(tuple_to_lease))
    }
}

fn tuple_to_lease((holder, epoch, expires_at_ms): &(String, u64, u64)) -> Lease {
    Lease {
        holder: holder.clone(),
        epoch: *epoch,
        expires_at_ms: *expires_at_ms,
    }
}
