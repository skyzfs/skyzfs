//! Garbage collection of a SkyZFS volume's objects (M4.4,
//! `docs/skyzfs-m4-gc-design.md`): the root set read from the refs
//! object's rows ([`Roots`]), the two kinds of pin the build adds (the
//! base pin of a `cache` volume and a reader's pin), and the sweep's
//! cadence ([`Cadence`]). The sweep itself is the engine's
//! (`skynbd_engine::sweep`); where it runs, at rest in the uploader of
//! the daemon that holds the lease, is the driver's and the uploader's.
//!
//! **The root set** (§3 of the note), from one version of the rows:
//!
//! 1. every ref's commit, and head's parent;
//! 2. every pin row's commit (`skyzfs/pin/<t>/<holder>`), whether or not
//!    `snap/<t>` still names it: one that it does not is a stray pin,
//!    kept and reported (Q7);
//! 3. a pin with no row: where its ref exists, held by 1; where it is
//!    gone, a clone's (`clone:<name>`) is resolved by the engine through
//!    that clone's `base` object, and any other refuses the sweep;
//! 4. every base pin row's commit ([`BASEPIN_PREFIX`]);
//! 5. every reader pin row's commits ([`READER_PREFIX`]) until the
//!    sweep's reference is past its expiry and the margin;
//! 6. the uploader's own roots ([`InProcess`]): the publishes' window of
//!    known cuts, every `Ready` or `Recheck` publish's commit, each
//!    pending publish's manifests, and the base the fetcher reads;
//! 7. young commits (the engine's);
//! 8. the manifests (`snap/<SnapId>`, `skyzfs/manifest/<SnapId>`) of
//!    every snapshot row whose ref names the row's commit.
//!
//! A row this build cannot read (a pin, base pin, reader pin or
//! snapshot row of another version) refuses the sweep: what it holds
//! cannot be told, and nothing is deleted on a guess.
//!
//! **A reader's pin** (§5, mechanism A). A row `skyzfs/reader/<id>`
//! naming the commits read and an expiry on the store's clock, put in
//! one transaction with a `MetaCas` of the row the lookup read onto
//! itself (the snapshot's row for a snapshot, the cut row for head or a
//! commit by hash): never a `CasRef` of a ref onto itself, which would
//! bump its generation and make the uploader's next commit fail
//! ([`ReaderPin`]). The expiry is the `LastModified` of the refs object
//! as read before the row's write plus the time to live; the reader
//! counts its own deadline on a monotonic clock from just before that
//! write, less what the store's clock had run since that time, so that
//! while it reads no sweep's reference can be past the expiry.

use std::time::Duration;

use skynbd_engine::sweep::{ClonePin, RootPolicy, RootSet};
use skynbd_refs::{refs_key, RefError, RefOp, RefStore, Rows, TxnOutcome};
use skynbd_store::ObjectStore;
use skynbd_types::{CommitHash, SnapId, VolumeId};
use tokio::time::Instant;

use crate::publish::{decode_pin_row, manifest_key, SnapRow, PIN_ROW_PREFIX, SNAP_ROW_PREFIX};

/// The prefix of a base pin's row (§5, Q2).
pub const BASEPIN_PREFIX: &str = "skyzfs/basepin/";

/// The version of a base pin's row this build writes and reads.
pub const BASEPIN_VERSION: u16 = 1;

/// The length of a base pin's row of version 1: the version, the commit.
pub const BASEPIN_LEN: usize = 2 + 32;

/// The prefix of a reader's pin row (§5, mechanism A).
pub const READER_PREFIX: &str = "skyzfs/reader/";

/// The version of a reader's pin row this build writes and reads.
pub const READER_VERSION: u16 = 1;

/// The most commits one reader's pin holds.
pub const READER_COMMITS_MAX: usize = 8;

/// The margin past a reader pin's expiry, ms of the store's clock, after
/// which a command that runs no sweep (`skyzfsd delete --clone`) sets the
/// row aside: a sweep's margin with the lease's default time to live
/// (half of 30 s). A reader's deadline is never later than its expiry, so
/// any margin is safe; this one matches the sweep's.
pub const READER_MARGIN_MS: u64 = 15_000;

/// The base pin row of the writer `instance` (the lease's holder that
/// serves this copy of the volume), in the volume's own refs object: one
/// per instance, so that another writer of the volume (a second `cache`
/// copy, or a `complete` one) never overwrites or deletes this one's
/// row (B2 of the review of #313). Every instance's row is a root.
pub fn basepin_key(instance: &str) -> String {
    format!("{BASEPIN_PREFIX}{instance}")
}

/// A base pin's row (version 1, little endian): bytes 0..2 the version,
/// 2..34 the commit the volume's absent blocks are read from.
pub fn encode_basepin(base: &CommitHash) -> Vec<u8> {
    let mut row = Vec::with_capacity(BASEPIN_LEN);
    row.extend_from_slice(&BASEPIN_VERSION.to_le_bytes());
    row.extend_from_slice(base);
    row
}

/// The commit of a base pin's row; `None` where it is not version 1 of
/// its length.
pub fn decode_basepin(bytes: &[u8]) -> Option<CommitHash> {
    let (version, commit) = bytes.split_first_chunk::<2>()?;
    if u16::from_le_bytes(*version) != BASEPIN_VERSION {
        return None;
    }
    commit.try_into().ok()
}

/// The row of the reader `id`'s pin.
pub fn reader_key(id: &str) -> String {
    format!("{READER_PREFIX}{id}")
}

/// A reader's pin row (version 1, little endian): bytes 0..2 the version,
/// 2..10 the expiry in Unix ms of the store's clock, 10 the count of
/// commits (1 to [`READER_COMMITS_MAX`]), then the commits, 32 bytes each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderRow {
    /// The expiry, the store's clock.
    pub expires_ms: u64,
    /// The commits held.
    pub commits: Vec<CommitHash>,
}

impl ReaderRow {
    /// Its bytes.
    pub fn encode(&self) -> Vec<u8> {
        let mut row = Vec::with_capacity(11 + 32 * self.commits.len());
        row.extend_from_slice(&READER_VERSION.to_le_bytes());
        row.extend_from_slice(&self.expires_ms.to_le_bytes());
        row.push(self.commits.len() as u8);
        for c in &self.commits {
            row.extend_from_slice(c);
        }
        row
    }

    /// The row in `bytes`; `None` where it is not version 1 of its
    /// length.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let (version, rest) = bytes.split_first_chunk::<2>()?;
        if u16::from_le_bytes(*version) != READER_VERSION {
            return None;
        }
        let (expires, rest) = rest.split_first_chunk::<8>()?;
        let (count, rest) = rest.split_first()?;
        let count = *count as usize;
        if count == 0 || count > READER_COMMITS_MAX || rest.len() != 32 * count {
            return None;
        }
        let commits: Vec<CommitHash> = rest.as_chunks::<32>().0.to_vec();
        Some(Self {
            expires_ms: u64::from_le_bytes(*expires),
            commits,
        })
    }

    /// Whether the pin is past its expiry and `margin_ms` at
    /// `reference_ms`, a time of the store's clock (a sweep's reference,
    /// the refs object's `LastModified`): its reader reads no more, and
    /// the row keeps nothing.
    pub fn expired(&self, reference_ms: u64, margin_ms: u64) -> bool {
        reference_ms > self.expires_ms.saturating_add(margin_ms)
    }
}

/// The volume id of the volume named `name`: the first 16 bytes of the
/// name's BLAKE3 hash (as `skyzfsd` names a volume in the bucket).
pub fn volume_id(name: &str) -> VolumeId {
    let hash = blake3::hash(name.as_bytes());
    let mut first = [0u8; 16];
    first.copy_from_slice(&hash.as_bytes()[..16]);
    VolumeId(ulid::Ulid::from(u128::from_be_bytes(first)))
}

/// The roots only the sweeping uploader knows (§3, root 6).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InProcess {
    /// Commits a publish may still name: the known window's, and every
    /// `Ready` or `Recheck` publish's; and the base the fetcher reads.
    pub commits: Vec<CommitHash>,
    /// The snapshot ids of the pending publishes, whose manifests may be
    /// in the store before their transaction.
    pub snaps: Vec<SnapId>,
}

/// Defects planted on purpose, for the tests that must catch each.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GcPlants(pub u32);

#[doc(hidden)]
impl GcPlants {
    /// Pin rows not rooted.
    pub const PINS_NOT_ROOTED: u32 = 1 << 0;
    /// The publishes' known window not rooted.
    pub const KNOWN_NOT_ROOTED: u32 = 1 << 1;
    /// A `Ready` or `Recheck` publish's commit not rooted.
    pub const READY_NOT_ROOTED: u32 = 1 << 2;
    /// A pending publish's manifests not rooted.
    pub const PENDING_MANIFESTS_NOT_ROOTED: u32 = 1 << 3;
    /// The manifests kept by ref name, whatever commit the row names.
    pub const MANIFESTS_BY_NAME: u32 = 1 << 4;
    /// Base pin rows not rooted.
    pub const BASEPIN_NOT_ROOTED: u32 = 1 << 5;
    /// A reader pin's expiry not judged: kept for ever.
    pub const READER_NEVER_EXPIRES: u32 = 1 << 6;
    /// The reader's expiry ignored by the reader: it reads on.
    pub const READER_IGNORES_EXPIRY: u32 = 1 << 7;
    /// The reader's pin compared by a `CasRef` of the ref onto itself.
    pub const PIN_BY_SELF_SWAP: u32 = 1 << 8;
    /// A reader that opens the commit at its lookup, before its pin
    /// lands, and reads what it opened whatever the pin then holds
    /// (design note §8, tests 1 and 2): planted in `skyzfs-nodeb get`.
    pub const READER_OPENS_BEFORE_PIN: u32 = 1 << 9;
    /// DELETEs sent after the lease is lost.
    pub const LOST_IGNORED: u32 = 1 << 10;
    /// DELETEs sent while a renewal has failed (`Unsure`).
    pub const UNSURE_IGNORED: u32 = 1 << 11;
    /// The lease left measured on the wall clock, against the expiry.
    pub const LEASE_BY_WALL_CLOCK: u32 = 1 << 12;
    /// A sweep after each retire round, whatever the cadence.
    pub const SWEEP_PER_ROUND: u32 = 1 << 13;
    /// Reader pin rows not rooted, expired or not: a reader's commits
    /// are swept under its valid pin (the sweep rig's S4).
    pub const READER_NOT_ROOTED: u32 = 1 << 14;

    /// Whether `flag` is planted.
    pub fn has(self, flag: u32) -> bool {
        self.0 & flag != 0
    }
}

/// The SkyZFS root policy (module docs).
#[derive(Debug, Clone, Default)]
pub struct Roots {
    /// The uploader's own roots.
    pub in_process: InProcess,
    /// The margin past a reader pin's expiry before it is ignored, ms.
    pub margin_ms: u64,
    /// The sweeping daemon's own instance (its lease's holder,
    /// [`basepin_key`]): every other instance's base pin row is reported
    /// in the report's `stray` by its holder and its commit's age, kept
    /// or not (the design note's §6). `None`: every row is another's.
    /// [`crate::EngineRemote`] fills it with its own where it is `None`.
    pub instance: Option<String>,
    #[doc(hidden)]
    pub plants: GcPlants,
}

impl RootPolicy for Roots {
    fn roots(&self, vol: VolumeId, rows: &Rows, reference_ms: u64) -> RootSet {
        let mut set = RootSet::default();
        let refs: std::collections::BTreeMap<&str, CommitHash> = rows
            .refs
            .iter()
            .map(|(n, v)| (n.as_str(), v.commit))
            .collect();
        let meta: std::collections::BTreeMap<&str, &[u8]> = rows
            .meta
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_slice()))
            .collect();
        let refuse = |set: &mut RootSet, why: String| {
            if set.refused.is_none() {
                set.refused = Some(why);
            }
        };
        // 1. Every ref; head with its parent.
        for (name, commit) in &refs {
            if *name == "head" {
                set.with_parent.push(*commit);
            } else {
                set.commits.push(*commit);
            }
        }
        for (key, value) in &meta {
            // 2. Pin rows.
            if let Some(rest) = key.strip_prefix(PIN_ROW_PREFIX) {
                let Some(commit) = decode_pin_row(value) else {
                    refuse(&mut set, format!("the pin row {key} cannot be read"));
                    continue;
                };
                if !self.plants.has(GcPlants::PINS_NOT_ROOTED) {
                    set.commits.push(commit);
                }
                let name = rest.split('/').next().unwrap_or("");
                if refs.get(format!("snap/{name}").as_str()) != Some(&commit) {
                    set.stray.push(format!("pin {rest}"));
                }
            }
            // 4. Base pins, every instance's; one whose commit is gone
            // keeps nothing and is stray. Every row but the sweeping
            // daemon's own is reported by name and age (§6).
            if let Some(instance) = key.strip_prefix(BASEPIN_PREFIX) {
                match decode_basepin(value) {
                    Some(c) => {
                        let words = format!("base pin {instance}");
                        if self.instance.as_deref() != Some(instance) {
                            set.reported.push((c, words.clone()));
                        }
                        if !self.plants.has(GcPlants::BASEPIN_NOT_ROOTED) {
                            set.if_present.push((c, words));
                        }
                    }
                    None => refuse(&mut set, format!("the base pin row {key} cannot be read")),
                }
            }
            // 5. Reader pins, until expired.
            if key.starts_with(READER_PREFIX) {
                match ReaderRow::decode(value) {
                    Some(row) => {
                        let expired = row.expired(reference_ms, self.margin_ms)
                            && !self.plants.has(GcPlants::READER_NEVER_EXPIRES);
                        if !expired && !self.plants.has(GcPlants::READER_NOT_ROOTED) {
                            set.commits.extend(row.commits);
                        }
                    }
                    None => refuse(&mut set, format!("the reader pin row {key} cannot be read")),
                }
            }
            // 8. The manifests of live snapshots.
            if let Some(name) = key.strip_prefix(SNAP_ROW_PREFIX) {
                let Ok(row) = SnapRow::decode(value) else {
                    refuse(&mut set, format!("the snapshot row {key} cannot be read"));
                    continue;
                };
                let named = refs.get(format!("snap/{name}").as_str());
                let live = if self.plants.has(GcPlants::MANIFESTS_BY_NAME) {
                    named.is_some()
                } else {
                    named == Some(&row.commit)
                };
                if live {
                    set.keys.push(manifest_key(vol, row.snap));
                    set.keys.push(skynbd_engine::keys::snapshot(vol, row.snap));
                }
            }
        }
        // 3. Pins with no row.
        for (name, holder) in &rows.pins {
            let row = name
                .strip_prefix("snap/")
                .map(|t| crate::publish::pin_row_key(t, holder));
            if row.as_deref().is_some_and(|k| meta.contains_key(k)) {
                continue;
            }
            if refs.contains_key(name.as_str()) {
                continue;
            }
            match holder.strip_prefix("clone:") {
                Some(clone) => set.clone_pins.push(ClonePin {
                    pin: format!("{name} by {holder}"),
                    clone: volume_id(clone),
                }),
                None => refuse(
                    &mut set,
                    format!("the pin of {name} by {holder} has no row and its ref is gone"),
                ),
            }
        }
        // 6. The uploader's own.
        set.commits.extend(self.in_process.commits.iter().copied());
        for snap in &self.in_process.snaps {
            set.keys.push(manifest_key(vol, *snap));
            set.keys.push(skynbd_engine::keys::snapshot(vol, *snap));
        }
        set
    }
}

/// Why a reader's pin was not taken, or not kept.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PinError {
    /// The row compared moved between the lookup and the pin: look up
    /// again.
    #[error("the row {0} moved since it was read: look up again")]
    Moved(String),
    /// The pin's row is not there, or names other commits: another
    /// writer removed it, or it expired and was taken.
    #[error("the pin {0} is gone")]
    Gone(String),
    /// The refs object or its listing could not be read or written.
    #[error("object storage: {0}")]
    Store(String),
    /// More commits than a pin holds, or none.
    #[error("a reader's pin holds 1 to {READER_COMMITS_MAX} commits")]
    Commits,
}

impl From<RefError> for PinError {
    fn from(e: RefError) -> Self {
        PinError::Store(e.to_string())
    }
}

/// A reader's pin in a volume's refs object (module docs). Take it with
/// [`ReaderPin::take`] right after the lookup, read only while
/// [`ReaderPin::valid`], renew it before it runs out
/// ([`ReaderPin::renew`]), and let it go at the read's end
/// ([`ReaderPin::release`]).
pub struct ReaderPin<S, R> {
    store: S,
    refs: R,
    vol: VolumeId,
    id: String,
    commits: Vec<CommitHash>,
    ttl_ms: u64,
    deadline: Instant,
    plants: GcPlants,
}

/// The `LastModified` of exactly the volume's `refs` object, the store's
/// clock.
pub async fn refs_time<S: ObjectStore>(store: &S, vol: VolumeId) -> Result<u64, PinError> {
    let key = refs_key(vol);
    let listed = store
        .list_with_mtime(&key)
        .await
        .map_err(|e| PinError::Store(e.to_string()))?;
    match listed.into_iter().find(|(k, _)| *k == key) {
        Some((_, Some(t))) => Ok(t),
        _ => Err(PinError::Store(
            "the refs object is not listed with a time".into(),
        )),
    }
}

impl<S: ObjectStore, R: RefStore> ReaderPin<S, R> {
    /// Pin `commits` of `vol` for the reader `id`, atomically with the
    /// lookup that found them: the meta row `compare` must still hold
    /// `seen` (the bytes the lookup read), and is put back onto itself
    /// in the pin's transaction. `None` for `seen` compares the row's
    /// absence. [`PinError::Moved`] where it moved: nothing was pinned.
    #[allow(clippy::too_many_arguments)]
    pub async fn take(
        store: S,
        refs: R,
        vol: VolumeId,
        id: impl Into<String>,
        commits: Vec<CommitHash>,
        compare: (&str, Option<Vec<u8>>),
        ttl: Duration,
        plants: GcPlants,
    ) -> Result<Self, PinError> {
        if commits.is_empty() || commits.len() > READER_COMMITS_MAX {
            return Err(PinError::Commits);
        }
        let mut pin = Self {
            store,
            refs,
            vol,
            id: id.into(),
            commits,
            ttl_ms: ttl.as_millis() as u64,
            deadline: Instant::now(),
            plants,
        };
        let (key, seen) = compare;
        let compared = if plants.has(GcPlants::PIN_BY_SELF_SWAP) {
            // The plant: head swapped onto itself, which bumps its
            // generation.
            let head = pin.refs.get(vol, "head").await?;
            RefOp::CasRef {
                name: "head".into(),
                expected: head,
                new_commit: head.map(|h| h.commit),
            }
        } else {
            match seen {
                Some(value) => RefOp::MetaCas {
                    key: key.into(),
                    expected: Some(value.clone()),
                    value,
                },
                None => RefOp::MetaCas {
                    key: key.into(),
                    expected: None,
                    value: Vec::new(),
                },
            }
        };
        let absent = matches!(&compared, RefOp::MetaCas { expected: None, .. });
        let mut ops = vec![compared];
        if absent {
            // Absence compared: the row made empty is deleted again in
            // the same transaction, after the compare.
            ops.push(RefOp::MetaDelete { key: key.into() });
        }
        pin.write(ops, key).await?;
        Ok(pin)
    }

    /// Write the pin's row with an expiry from the refs object's time,
    /// in a transaction with `ops` first; the deadline counted from just
    /// before the write.
    ///
    /// The refs object's time before a write is that of its last write,
    /// which may be long past (a quiet volume, or the pin's own last
    /// write): an expiry counted from it would not reach past the one
    /// before, and a renewal would extend nothing. So the row is written
    /// twice: once with `ops`, then, guarded by the row it just wrote,
    /// from the time that write gave the refs object.
    async fn write(&mut self, mut ops: Vec<RefOp>, compared: &str) -> Result<(), PinError> {
        let key = reader_key(&self.id);
        // A listing that fails ends the write before anything is written:
        // an expiry counted from no time would be already past, and a
        // sweep would ignore a pin whose reader still reads under its
        // last deadline (non-blocking 1 of the review of #313).
        let mut before = refs_time(&self.store, self.vol).await?;
        for round in 0..2 {
            let expires_ms = before.saturating_add(self.ttl_ms);
            let row = ReaderRow {
                expires_ms,
                commits: self.commits.clone(),
            }
            .encode();
            ops.push(RefOp::MetaPut {
                key: key.clone(),
                value: row.clone(),
            });
            let sent = Instant::now();
            match self.refs.transact(self.vol, ops).await? {
                TxnOutcome::Committed => {}
                TxnOutcome::Conflict { .. } if round == 0 => {
                    return Err(PinError::Moved(compared.to_string()))
                }
                TxnOutcome::Conflict { .. } => return Err(PinError::Gone(key)),
            }
            // The store's time now is at least the refs object's time
            // after the write: the expiry is that far from then at most.
            let after = refs_time(&self.store, self.vol).await?;
            let left = expires_ms.saturating_sub(after);
            self.deadline = sent + Duration::from_millis(left);
            if after <= before {
                break;
            }
            before = after;
            ops = vec![RefOp::MetaCas {
                key: key.clone(),
                expected: Some(row.clone()),
                value: row,
            }];
        }
        Ok(())
    }

    /// Renew the pin: its row written again, with a new expiry, only
    /// where it is still there naming the same commits.
    pub async fn renew(&mut self) -> Result<(), PinError> {
        let key = reader_key(&self.id);
        let current = self.refs.meta_get(self.vol, &key).await?;
        let Some(current) = current else {
            return Err(PinError::Gone(key));
        };
        match ReaderRow::decode(&current) {
            Some(row) if row.commits == self.commits => {}
            _ => return Err(PinError::Gone(key)),
        }
        let ops = vec![RefOp::MetaCas {
            key: key.clone(),
            expected: Some(current.clone()),
            value: current,
        }];
        self.write(ops, &key).await
    }

    /// Whether the reader may still read under the pin: before its
    /// deadline, on the monotonic clock.
    pub fn valid(&self) -> bool {
        self.plants.has(GcPlants::READER_IGNORES_EXPIRY) || Instant::now() < self.deadline
    }

    /// When the reader stops reading, unless it renews.
    pub fn deadline(&self) -> Instant {
        self.deadline
    }

    /// Whether a renewal is due: a third of the time to live or less is
    /// left.
    pub fn renewal_due(&self) -> bool {
        self.deadline.saturating_duration_since(Instant::now())
            <= Duration::from_millis(self.ttl_ms / 3)
    }

    /// The commits held.
    pub fn commits(&self) -> &[CommitHash] {
        &self.commits
    }

    /// Let the pin go: its row deleted.
    pub async fn release(self) -> Result<(), PinError> {
        self.refs
            .transact(
                self.vol,
                vec![RefOp::MetaDelete {
                    key: reader_key(&self.id),
                }],
            )
            .await?;
        Ok(())
    }
}

/// The gate of the uploader's sweep (§4, "the lease margin"): a DELETE
/// is sent only while the lease left, measured on a monotonic clock from
/// the send of the last take or renewal that succeeded, is more than
/// the margin; none while the lease is unsure, lost or let go. Each
/// DELETE answered is told to `answered` (the test-hooks build's
/// `--kill-at-sweep`).
pub struct LeaseGate<'a> {
    /// What the lease's keeper knows.
    pub watch: &'a crate::lease::LeaseWatch,
    /// The margin.
    pub margin: Duration,
    /// The wall clock, Unix ms: read only by the plant
    /// [`GcPlants::LEASE_BY_WALL_CLOCK`].
    pub wall: &'a (dyn Fn() -> u64 + Send + Sync),
    /// Told of each DELETE answered.
    pub answered: Option<&'a (dyn Fn(skynbd_engine::sweep::Phase, u64) + Send + Sync)>,
    #[doc(hidden)]
    pub plants: GcPlants,
}

impl LeaseGate<'_> {
    /// Whether the lease allows a DELETE now.
    pub fn lease_allows(&self) -> bool {
        let now = Instant::now();
        if self.plants.has(GcPlants::LOST_IGNORED) && self.watch.gone() {
            return true;
        }
        if self.plants.has(GcPlants::LEASE_BY_WALL_CLOCK) {
            return self
                .watch
                .expires_at_ms()
                .is_some_and(|e| e.saturating_sub((self.wall)()) > self.margin.as_millis() as u64);
        }
        let left = if self.plants.has(GcPlants::UNSURE_IGNORED) {
            self.watch.left_even_unsure(now)
        } else {
            self.watch.left(now)
        };
        left.is_some_and(|left| left > self.margin)
    }
}

impl skynbd_engine::sweep::Gate for LeaseGate<'_> {
    fn may_delete(&self, _: skynbd_engine::sweep::Phase) -> bool {
        self.lease_allows()
    }

    fn answered(&self, phase: skynbd_engine::sweep::Phase, n: u64) {
        if let Some(answered) = self.answered {
            answered(phase, n);
        }
    }
}

/// The sweep's cadence (§4, B4 and the second vet of #308).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CadenceConfig {
    /// A sweep is due once the bytes PUT since the last began reach this
    /// fraction of the store's bytes at the last sweep's end, in
    /// quarters by default: numerator. The store's bytes are its segment
    /// bytes only, as the last sweep listed them
    /// ([`Cadence::ended`]): its nodes, commits and manifests are not
    /// counted, so the threshold is somewhat lower than a quarter of
    /// everything the volume holds.
    pub growth_num: u64,
    /// Its denominator.
    pub growth_den: u64,
    /// The bytes PUT that make a sweep due however small the store.
    pub growth_min: u64,
    /// Never sooner than this after the last sweep began.
    pub floor: Duration,
    /// At most this long after a retire that no sweep has followed.
    pub after_retire: Duration,
    /// The first sweep after a start: this long after the lease is first
    /// held.
    pub first: Duration,
}

impl Default for CadenceConfig {
    fn default() -> Self {
        Self {
            growth_num: 1,
            growth_den: 4,
            growth_min: 1 << 30,
            floor: Duration::from_secs(600),
            after_retire: Duration::from_secs(24 * 3600),
            first: Duration::from_secs(600),
        }
    }
}

/// When the next sweep is due ([`CadenceConfig`]): by growth, after an
/// unswept retire, or forced through the channel; never sooner than the
/// floor unless forced; the first one after the lease is first held.
#[derive(Debug, Clone)]
pub struct Cadence {
    config: CadenceConfig,
    /// When the lease was first held; `None` before.
    held_at: Option<Instant>,
    /// When the last sweep began; `None` before the first.
    last_began: Option<Instant>,
    /// The bytes PUT, as counted, when the last sweep began.
    put_at_last: u64,
    /// The store's segment and node bytes at the last sweep's end;
    /// `None` before one ended.
    store_bytes: Option<u64>,
    /// The first retire since the last sweep began.
    retired_at: Option<Instant>,
    /// A sweep asked through the channel: `Some(force)`.
    asked: Option<bool>,
}

impl Cadence {
    /// A cadence by `config`.
    pub fn new(config: CadenceConfig) -> Self {
        Self {
            config,
            held_at: None,
            last_began: None,
            put_at_last: 0,
            store_bytes: None,
            retired_at: None,
            asked: None,
        }
    }

    /// The configuration.
    pub fn config(&self) -> &CadenceConfig {
        &self.config
    }

    /// The lease is held, at `now`: the first time starts the first
    /// sweep's wait.
    pub fn held(&mut self, now: Instant) {
        self.held_at.get_or_insert(now);
    }

    /// A retire landed at `now`.
    pub fn retired(&mut self, now: Instant) {
        self.retired_at.get_or_insert(now);
    }

    /// A sweep asked through the channel; `force` passes the floor.
    pub fn ask(&mut self, force: bool) {
        self.asked = Some(self.asked.unwrap_or(false) || force);
    }

    /// Whether a sweep is asked through the channel and not yet run.
    pub fn asked(&self) -> bool {
        self.asked.is_some()
    }

    /// When the last sweep began.
    pub fn last_began(&self) -> Option<Instant> {
        self.last_began
    }

    /// Why a sweep is due at `now`, with `put` the bytes PUT so far;
    /// `None` where none is.
    pub fn due(&self, now: Instant, put: u64) -> Option<&'static str> {
        let held = self.held_at?;
        if self.asked == Some(true) {
            return Some("forced");
        }
        if let Some(last) = self.last_began {
            if now.saturating_duration_since(last) < self.config.floor {
                return None;
            }
        }
        if self.asked == Some(false) {
            return Some("asked");
        }
        match (self.last_began, self.store_bytes) {
            (None, _) => (now.saturating_duration_since(held) >= self.config.first)
                .then_some("first after the start"),
            (Some(_), store) => {
                let grown = put.saturating_sub(self.put_at_last);
                let threshold = store
                    .map(|b| {
                        b.saturating_mul(self.config.growth_num) / self.config.growth_den.max(1)
                    })
                    .unwrap_or(0)
                    .max(self.config.growth_min);
                if grown >= threshold {
                    return Some("growth");
                }
                self.retired_at
                    .filter(|r| now.saturating_duration_since(*r) >= self.config.after_retire)
                    .map(|_| "after a retire")
            }
        }
    }

    /// A sweep began at `now`, with `put` the bytes PUT so far.
    pub fn began(&mut self, now: Instant, put: u64) {
        self.last_began = Some(now);
        self.put_at_last = put;
        self.retired_at = None;
        self.asked = None;
    }

    /// The sweep ended with `store_bytes` the segment bytes left (the
    /// figure the next growth counts from); `None` where it was given
    /// up before it knew.
    pub fn ended(&mut self, store_bytes: Option<u64>) {
        if store_bytes.is_some() {
            self.store_bytes = store_bytes;
        }
    }
}
