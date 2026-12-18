//! The bytes a serve PUTs, counted at the [`ObjectStore`] boundary (M4.1,
//! `docs/skyzfs-m4-metrics-plan.md` §1).
//!
//! A [`Meter`] is shared by **views**: a [`MeteredStore`] around each
//! store a caller PUTs through, tagged with whose PUTs it carries
//! ([`View`]). Each PUT is attributed by its caller, never by when it
//! happens: the lease's renewal runs beside a cut's step, and a publish's
//! steps alternate with a cut's.
//!
//! - Every `put` and `put_if` adds its **offered** bytes (`data.len()` at
//!   the call, whatever the call returns) to `put_bytes` by the key's
//!   [`KeyKind`], from every view. They are counted **before** the call
//!   is awaited, so that a PUT whose future is dropped in flight (a
//!   timeout around it) is counted as a proxy in front of the store
//!   would count it.
//! - Through the [`View::Cut`] view, the bytes also go into the **ledger**
//!   of the cut's attempt under way, by key; a `put_if` that lost its race
//!   (`PreconditionFailed`, but a segment's: below) is moved out of its
//!   key's attempts when the answer comes and kept apart as a lost race. The ledger is
//!   charged once, when the driver ends the attempt ([`Meter::close`]):
//!   for each key, every attempt but the last is `lost_resent`, and the
//!   last goes to the attempt's [`Outcome`]; every lost race is
//!   `lost_resent`. Each byte lands in exactly one bucket.
//! - Through the [`View::Lease`] and [`View::Publish`] views, the bytes go
//!   into their own buckets (`not_a_cut_lease`, `not_a_cut_publish`):
//!   they are not part of any cut.
//!
//! So that, in any one [`Meter::figures`]:
//!
//! `sum(put_bytes) = sum(committed) + lost_resent + lost_cut + abandoned
//! + not_a_cut_lease + not_a_cut_publish + in_flight`,
//!
//! with `in_flight` the bytes of the open ledger, kept as a running sum
//! (a look at the figures walks nothing). The SDK's own resends (an
//! attempt of one call sent again below this boundary) are counted apart
//! ([`Meter::sdk_resent`]) and are outside that sum. A cut view's resends
//! are staged in the open ledger and charged to `sdk_extra_cut` at its
//! close, with the attempt's own bytes, so that a window of closed cuts
//! holds no resend of a cut still open; the lease's and the publishes'
//! are counted at once.
//!
//! The kinds are told by the key: which function tells them is given to
//! [`Meter::new`], since this crate knows no key scheme (the daemon gives
//! `skynbd_engine::keys::kind_of`, which reads the engine's keys and the
//! refs object's).
//!
//! **Crypto bytes** (M4.5e6, the engine plan's §1.10): on an encrypted
//! volume `put_bytes` counts stored bytes, ciphertext and tags. The bytes
//! that encryption adds within them (a segment's tags, a sealed object's
//! salt and tag) are counted beside them in [`Figures::put_bytes_crypto`],
//! by a function of the key and the stored length that the caller gives
//! ([`Meter::with_crypto`]; `skynbd_engine::keys::crypto_bytes` for a
//! volume's expectation): this crate cannot tell them from a key and a
//! length alone. A meter made by [`Meter::new`] counts 0. They are inside
//! `put_bytes`, not a bucket of the partition.
//!
//! **A segment's 412 is a resend.** An encrypted volume's segments are
//! PUT with `IfNoneMatch`. A segment is written once by its id, so a
//! `put_if` of a [`KeyKind::Segment`] refused `PreconditionFailed` met an
//! earlier attempt's bytes (its reply lost; or a reused id, which fails
//! the cut): it lost no race to another writer. Its bytes stay with its
//! key's attempts, as a `put` made again does, and the close charges them
//! as it charges any key's (every attempt but the last `lost_resent`, the
//! last to the outcome). A `put_if` of any other kind that is refused
//! (the refs object's, which other writers swap) is a lost race.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard};

use bytes::Bytes;

use crate::{ObjectStore, Precondition, Result, StoreError};

/// What a key holds, by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum KeyKind {
    /// A data segment (`.../seg/<id>`).
    Segment,
    /// A tree node (`.../node/<hash>`).
    Node,
    /// A commit (`.../commit/<hash>`).
    Commit,
    /// The volume's refs object, replaced at every commit and lease write.
    Refs,
    /// Anything else (`sb/`, `snap/`, `obj/`, `emap/`, `base`, `index/`,
    /// the publishes' manifests), so that the kinds sum to the total.
    Other,
}

impl KeyKind {
    /// Every kind, in the order of the counters' arrays.
    pub const ALL: [KeyKind; KINDS] = [
        KeyKind::Segment,
        KeyKind::Node,
        KeyKind::Commit,
        KeyKind::Refs,
        KeyKind::Other,
    ];

    /// The kind's place in the counters' arrays.
    pub fn index(self) -> usize {
        match self {
            KeyKind::Segment => 0,
            KeyKind::Node => 1,
            KeyKind::Commit => 2,
            KeyKind::Refs => 3,
            KeyKind::Other => 4,
        }
    }

    /// The kind as the status and the metrics name it.
    pub fn name(self) -> &'static str {
        match self {
            KeyKind::Segment => "segment",
            KeyKind::Node => "node",
            KeyKind::Commit => "commit",
            KeyKind::Refs => "refs",
            KeyKind::Other => "other",
        }
    }
}

/// The kinds a counter is split by.
pub const KINDS: usize = 5;

/// Tells a key's kind by its name.
pub type Classify = fn(&str) -> KeyKind;

/// Tells the bytes encryption added to a PUT, by its key and the length
/// stored ([module docs](self)): the tags, salts and envelopes within it.
pub type CryptoBytes = Arc<dyn Fn(&str, u64) -> u64 + Send + Sync>;

/// Whose PUTs a [`MeteredStore`] carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// The engine of the cut under way: its segments, nodes, commit and
    /// the refs row its commit swaps. Charged to the open ledger.
    Cut,
    /// The lease: its take, renewals and release. Not part of a cut.
    Lease,
    /// The publishes and retires. Not part of a cut.
    Publish,
}

impl View {
    /// Whether the view's PUTs are part of a cut (in U, the upload
    /// criterion's bytes).
    pub fn is_cut(self) -> bool {
        self == View::Cut
    }
}

/// How the driver ended a cut's attempt: where its ledger is charged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The cut is committed. `cut` is its number where this attempt's own
    /// commit landed (it becomes `last_cut`); `None` where the cut was
    /// found committed, by an earlier instance.
    Committed {
        /// The cut, where this attempt committed it.
        cut: Option<u64>,
    },
    /// The attempt ended before its commit: the cut died (lost at the
    /// bound, a read or a sync that failed), its commit was given up, or
    /// the driver stopped before the swap.
    LostCut,
    /// The held cuts were abandoned at a mismatch. No PUT of an attempt
    /// comes before its check, so this charges 0 in the driver as built:
    /// a tripwire, not a measurement.
    Abandoned,
}

/// What the SDK's resends are counted as ([`Meter::sdk_counting`]):
/// `put_sdk_interceptor` in the status.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SdkCounting {
    /// Not counted: the bytes handed to the store are all that is known.
    #[default]
    NotCounted,
    /// Counted, and told apart by view.
    Tagged,
    /// Counted, not told apart: every resend is in the cut's bucket, an
    /// upper bound on the cuts' part.
    Untagged,
}

impl SdkCounting {
    /// The status's code: 0 not counted, 1 tagged, 2 untagged.
    pub fn code(self) -> u64 {
        match self {
            SdkCounting::NotCounted => 0,
            SdkCounting::Tagged => 1,
            SdkCounting::Untagged => 2,
        }
    }
}

/// The meter's counters at one instant, every byte since it was made.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Figures {
    /// Every byte offered to `put` and `put_if`, by kind, every view.
    pub put_bytes: [u64; KINDS],
    /// The committed attempts' bytes, by kind, without repeats.
    pub committed: [u64; KINDS],
    /// Earlier copies of a key PUT again in one attempt, and `put_if`s
    /// that lost their race, in attempts of any outcome. A segment's 412
    /// is a copy of its key, not a lost race ([module docs](self)).
    pub lost_resent: u64,
    /// The last copies of the attempts that ended before their commit.
    pub lost_cut: u64,
    /// The last copies of the attempts ended by a mismatch: 0 in the
    /// driver as built ([`Outcome::Abandoned`]).
    pub abandoned: u64,
    /// The lease view's bytes.
    pub not_a_cut_lease: u64,
    /// The publish view's bytes.
    pub not_a_cut_publish: u64,
    /// The SDK's resends of the cut view's PUTs: the bodies of attempts
    /// after the first of one call, charged when the cut's attempt is
    /// closed ([`Meter::sdk_resent`]).
    pub sdk_extra_cut: u64,
    /// The SDK's resends of the lease and publish views' PUTs.
    pub sdk_extra_not_a_cut: u64,
    /// How the SDK's resends are counted.
    pub sdk_counting: SdkCounting,
    /// The last cut this meter's driver committed; 0 before the first.
    pub last_cut: u64,
    /// That cut's committed bytes, by kind.
    pub last_cut_bytes: [u64; KINDS],
    /// The bytes encryption added within `put_bytes` (the tags, salts and
    /// envelopes), every view, offered as `put_bytes` is: 0 on a plain
    /// volume, and outside the partition ([module docs](self)).
    pub put_bytes_crypto: u64,
    /// The bytes of the open ledger: PUT for the attempt under way, and
    /// not charged yet.
    pub in_flight: u64,
}

impl Figures {
    /// Every byte offered, all kinds.
    pub fn put_total(&self) -> u64 {
        self.put_bytes.iter().sum()
    }

    /// The committed bytes, all kinds.
    pub fn committed_total(&self) -> u64 {
        self.committed.iter().sum()
    }

    /// U's part of these figures at the boundary: committed, lost and
    /// abandoned, without the SDK's resends.
    pub fn cut_bytes(&self) -> u64 {
        self.committed_total() + self.lost_resent + self.lost_cut + self.abandoned
    }

    /// The sum the partition says equals [`Figures::put_total`].
    pub fn partitioned(&self) -> u64 {
        self.cut_bytes() + self.not_a_cut_lease + self.not_a_cut_publish + self.in_flight
    }
}

/// The open ledger: the cut view's PUTs since the last close.
#[derive(Debug, Default)]
struct Ledger {
    /// Each key's attempts, in order, with its kind.
    keys: BTreeMap<String, (KeyKind, Vec<u64>)>,
    /// The bytes of `put_if`s that lost their race.
    races: u64,
    /// The bytes of `keys` and `races`, kept as they change: the bytes in
    /// flight, read without a walk.
    bytes: u64,
    /// The SDK's resends of the attempt's PUTs, charged at the close.
    sdk_extra: u64,
    /// The walks of `keys` (tests: a look at the figures makes none).
    #[cfg(test)]
    walks: std::sync::atomic::AtomicU64,
}

impl Ledger {
    /// The bytes of `keys` and `races`, by a walk of every key: the check
    /// of the running sum at a close.
    fn recount(&self) -> u64 {
        #[cfg(test)]
        self.walks
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.races
            + self
                .keys
                .values()
                .map(|(_, sizes)| sizes.iter().sum::<u64>())
                .sum::<u64>()
    }
}

#[derive(Debug, Default)]
struct State {
    figures: Figures,
    ledger: Ledger,
}

/// The counters of one serve, shared by its views ([module docs](self)).
pub struct Meter {
    classify: Classify,
    crypto: Option<CryptoBytes>,
    state: Mutex<State>,
}

impl std::fmt::Debug for Meter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Meter")
            .field("crypto", &self.crypto.is_some())
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl Meter {
    /// A meter that tells a key's kind with `classify`, and counts no
    /// crypto bytes (a plain volume's).
    pub fn new(classify: Classify) -> Arc<Self> {
        Self::with_crypto(classify, None)
    }

    /// A meter that tells a key's kind with `classify` and the crypto
    /// bytes of each PUT with `crypto`, where given ([module docs](self)).
    pub fn with_crypto(classify: Classify, crypto: Option<CryptoBytes>) -> Arc<Self> {
        Arc::new(Self {
            classify,
            crypto,
            state: Mutex::new(State::default()),
        })
    }

    /// `inner`, its PUTs counted on this meter as `view`'s.
    pub fn view<S>(self: &Arc<Self>, inner: S, view: View) -> MeteredStore<S> {
        MeteredStore {
            inner,
            meter: Arc::clone(self),
            view,
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // A counter's state stays whole whatever panicked while it was
        // held: each change is made under one lock.
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The kind `classify` tells for `key`.
    pub fn kind_of(&self, key: &str) -> KeyKind {
        (self.classify)(key)
    }

    /// A PUT of `bytes` at `key` through `view`, offered: counted before
    /// the store is awaited.
    fn offered(&self, view: View, key: &str, bytes: u64) {
        let kind = self.kind_of(key);
        let crypto = self.crypto.as_ref().map_or(0, |crypto| crypto(key, bytes));
        let mut state = self.state();
        state.figures.put_bytes[kind.index()] += bytes;
        state.figures.put_bytes_crypto += crypto;
        match view {
            View::Lease => state.figures.not_a_cut_lease += bytes,
            View::Publish => state.figures.not_a_cut_publish += bytes,
            View::Cut => {
                let ledger = &mut state.ledger;
                ledger.bytes += bytes;
                ledger
                    .keys
                    .entry(key.to_string())
                    .or_insert_with(|| (kind, Vec::new()))
                    .1
                    .push(bytes);
            }
        }
    }

    /// The `put_if` of `bytes` at `key` through `view`, offered before,
    /// lost its race: through the cut view, its bytes leave the key's
    /// attempts for the lost races. Where the ledger was closed in
    /// between, they stay where the close charged them.
    fn raced(&self, view: View, key: &str, bytes: u64) {
        if view != View::Cut {
            return;
        }
        let mut state = self.state();
        let ledger = &mut state.ledger;
        let Some((_, sizes)) = ledger.keys.get_mut(key) else {
            return;
        };
        let Some(at) = sizes.iter().rposition(|size| *size == bytes) else {
            return;
        };
        sizes.remove(at);
        if sizes.is_empty() {
            ledger.keys.remove(key);
        }
        ledger.races += bytes;
    }

    /// The driver ended the attempt under way as `outcome`: charge its
    /// ledger and open a new one ([module docs](self)). A ledger with
    /// nothing in it charges nothing, but a committed cut of this
    /// attempt's own commit is still the last cut.
    pub fn close(&self, outcome: Outcome) {
        let mut state = self.state();
        let ledger = std::mem::take(&mut state.ledger);
        debug_assert_eq!(ledger.bytes, ledger.recount(), "the running sum");
        let f = &mut state.figures;
        f.sdk_extra_cut += ledger.sdk_extra;
        f.lost_resent += ledger.races;
        let mut cut_bytes = [0u64; KINDS];
        for (_, (kind, mut sizes)) in ledger.keys {
            let last = sizes.pop().unwrap_or(0);
            f.lost_resent += sizes.iter().sum::<u64>();
            match outcome {
                Outcome::Committed { .. } => {
                    f.committed[kind.index()] += last;
                    cut_bytes[kind.index()] += last;
                }
                Outcome::LostCut => f.lost_cut += last,
                Outcome::Abandoned => f.abandoned += last,
            }
        }
        if let Outcome::Committed { cut: Some(cut) } = outcome {
            f.last_cut = cut;
            f.last_cut_bytes = cut_bytes;
        }
    }

    /// The SDK sent a PUT's body of `bytes` again, for a call of a view
    /// whose PUTs are part of a cut where `cut`: staged in the open
    /// ledger and charged to `sdk_extra_cut` at its close, or counted at
    /// once in `sdk_extra_not_a_cut`.
    pub fn sdk_resent(&self, cut: bool, bytes: u64) {
        let mut state = self.state();
        if cut {
            state.ledger.sdk_extra += bytes;
        } else {
            state.figures.sdk_extra_not_a_cut += bytes;
        }
    }

    /// How the SDK's resends are counted from now on.
    pub fn sdk_counting(&self, counting: SdkCounting) {
        self.state().figures.sdk_counting = counting;
    }

    /// The counters now, all from one instant.
    pub fn figures(&self) -> Figures {
        let state = self.state();
        Figures {
            in_flight: state.ledger.bytes,
            ..state.figures
        }
    }
}

/// An [`ObjectStore`] whose PUTs are counted on a [`Meter`] as one
/// [`View`]'s. Every method of the trait is delegated, those with a
/// default included: a default left in place would answer `Unsupported`
/// (`put_if`, `get_versioned`) or lose the mtime (`list_with_mtime`) and
/// break the refs and the lease above it.
#[derive(Debug, Clone)]
pub struct MeteredStore<S> {
    inner: S,
    meter: Arc<Meter>,
    view: View,
}

impl<S> MeteredStore<S> {
    /// The store beneath.
    pub fn inner(&self) -> &S {
        &self.inner
    }

    /// The meter.
    pub fn meter(&self) -> &Arc<Meter> {
        &self.meter
    }

    /// The view its PUTs are counted as.
    pub fn view(&self) -> View {
        self.view
    }
}

#[async_trait::async_trait]
impl<S: ObjectStore> ObjectStore for MeteredStore<S> {
    async fn put(&self, key: &str, data: Bytes) -> Result<()> {
        self.meter.offered(self.view, key, data.len() as u64);
        self.inner.put(key, data).await
    }

    async fn get(&self, key: &str, range: Option<Range<u64>>) -> Result<Bytes> {
        self.inner.get(key, range).await
    }

    async fn exists(&self, key: &str) -> Result<bool> {
        self.inner.exists(key).await
    }

    async fn list(&self, prefix: &str) -> Result<Vec<String>> {
        self.inner.list(prefix).await
    }

    async fn delete(&self, key: &str) -> Result<()> {
        self.inner.delete(key).await
    }

    async fn list_with_mtime(&self, prefix: &str) -> Result<Vec<(String, Option<u64>)>> {
        self.inner.list_with_mtime(prefix).await
    }

    async fn list_sized(&self, prefix: &str) -> Result<Vec<crate::Listed>> {
        self.inner.list_sized(prefix).await
    }

    async fn get_versioned(&self, key: &str) -> Result<(Bytes, String)> {
        self.inner.get_versioned(key).await
    }

    async fn put_if(&self, key: &str, data: Bytes, pre: Precondition) -> Result<String> {
        let bytes = data.len() as u64;
        self.meter.offered(self.view, key, bytes);
        let result = self.inner.put_if(key, data, pre).await;
        // A segment's 412 is a resend of its key, not a lost race
        // ([module docs](self)): its bytes stay with its attempts.
        if matches!(result, Err(StoreError::PreconditionFailed(_)))
            && self.meter.kind_of(key) != KeyKind::Segment
        {
            self.meter.raced(self.view, key, bytes);
        }
        result
    }
}

#[cfg(test)]
mod tests;
