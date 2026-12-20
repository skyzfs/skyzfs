//! The volume's lease, as the uploader keeps it (M2.4c).
//!
//! The lease is a row of the volume's refs object: a holder, an epoch and
//! an expiry (`skynbd_refs::Lease`). The uploader's commits are fenced by
//! the holder and the epoch (`skynbd_refs::ActingRefStore`), not by the
//! clock: a commit made under an epoch that is no longer the row's lands
//! nothing. The expiry says only how long another holder waits before it
//! may take the lease.
//!
//! The rules, the lead's on the plan of M2.4c:
//!
//! - **The first take** acquires the lease the way any start would: the
//!   row is created if it is absent, renewed if it is this holder's, and
//!   taken with the epoch bumped if another holder's has expired. Another
//!   holder's lease that has not expired is [`LeaseState::Lost`]: at the
//!   start that refuses the serve (M2.4c-2); later, when the start could
//!   not reach the store, it stops the uploads for the rest of the
//!   instance.
//! - **A renewal** (every third of the lease's time, and each commit
//!   renews it too) renews the row only where it names this holder at the
//!   epoch it last held, in one conditional write of the refs store
//!   (`RefStore::lease_renew`; before F5 of the review of M2.4c-1 it was a
//!   read and then a take, and another holder's take between the two
//!   could be stolen back at a newer epoch). Expired or
//!   not: a store out of reach for longer than the lease's time must not
//!   end the uploads for good. Any other holder, or another epoch, is
//!   [`LeaseState::Lost`], and the lease is never taken back from it,
//!   even where its own has expired: that would let a whole cut of this
//!   image go up onto the head of a node that served the volume in
//!   between. A restart is the operator's call.
//! - **A renewal that fails** on the store leaves the lease
//!   [`LeaseState::Unsure`]: the uploads go on, since a commit is fenced
//!   by the epoch, and the next renewal decides.
//! - **A commit refused by the fence** ([`Keeper::fenced`]) is lost too.
//! - **Before the first request** (M4.5f, the daemon plan's §1.10 and
//!   the engine plan's B2): a keeper told what the volume's refs are
//!   ([`Keeper::expecting`]) compares its refs store's expectation with
//!   it, and a store of the other expectation is refused with no request
//!   made. A keeper given a start check ([`Keeper::with_start_check`],
//!   the encrypted volume's step 8) makes it before the first take, and
//!   again before each take until it passes; one that refuses ends the
//!   keeper's work for the instance ([`Keeper::refused`]). The check is
//!   kept until a take ends (the lease held, or held by another), and a
//!   check that passed is made again before a take where it asks to be
//!   ([`StartCheck::again`]): the refs mark's, where its guard was
//!   disarmed in the start's window (M4.5g, H′ across a kill;
//!   [`crate::mark`]). A check made again is not passed until it passes
//!   again, and is made before each take until it does.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use skynbd_refs::{LeaseOutcome, RefExpectation, RefStore, RenewOutcome};
use skynbd_types::VolumeId;
use tokio::time::Instant;

use crate::plant::{planted, Plant};

/// Where the lease stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeaseState {
    /// No lease is held yet, and why: not tried, or the store could not
    /// be reached. Nothing is uploaded.
    None(String),
    /// Held at `epoch`, with `expires_at_ms` the expiry the last take or
    /// renewal wrote into the row. That expiry is this node's wall clock
    /// at the write plus the lease's time (`skynbd_refs::system_clock`),
    /// not a time of the store's clock: another holder takes the lease
    /// once *its own* wall clock passes it. No one clock says how much of
    /// the lease is left, so what relies on it (the sweep's DELETEs,
    /// M4.4) measures it on a monotonic clock from the send of the last
    /// take or renewal that succeeded ([`LeaseWatch`]).
    Held {
        /// The fence's epoch.
        epoch: u64,
        /// The row's expiry, in Unix milliseconds of the writer's wall
        /// clock.
        expires_at_ms: u64,
    },
    /// The last renewal failed on the store, and why. The lease was last
    /// held at `epoch`, and the uploads go on under it: a commit is fenced
    /// by the epoch, so one made after the lease went lands nothing.
    Unsure {
        /// The epoch last held.
        epoch: u64,
        /// The renewal's error.
        why: String,
    },
    /// Lost for good: the row names `holder` at `epoch`. Nothing more is
    /// uploaded by this instance. `holder` is empty, and `epoch` 0, where
    /// the row has gone.
    Lost {
        /// The holder the row names.
        holder: String,
        /// Its epoch.
        epoch: u64,
    },
}

impl LeaseState {
    /// The epoch the uploads go on under: held, or unsure.
    pub fn epoch(&self) -> Option<u64> {
        match self {
            LeaseState::Held { epoch, .. } | LeaseState::Unsure { epoch, .. } => Some(*epoch),
            LeaseState::None(_) | LeaseState::Lost { .. } => None,
        }
    }
}

/// What the lease's keeper last knew, shared with whoever must not act
/// once the lease may have gone (the sweep's gate, M4.4): the send of
/// the last take or renewal that succeeded, on the monotonic clock, while
/// the lease is held. Unsure, lost or not held, it knows no time left.
#[derive(Debug, Clone, Default)]
pub struct LeaseWatch(Arc<Mutex<Watched>>);

#[derive(Debug, Clone, Copy, Default)]
struct Watched {
    /// The send of the last take or renewal that succeeded, while the
    /// lease is held or unsure.
    sent: Option<Instant>,
    ttl_ms: u64,
    expires_at_ms: u64,
    /// Held, not unsure.
    held: bool,
}

impl LeaseWatch {
    fn set(&self, watched: Watched) {
        if let Ok(mut w) = self.0.lock() {
            *w = watched;
        }
    }

    fn get(&self) -> Watched {
        self.0.lock().map(|w| *w).unwrap_or_default()
    }

    /// The lease left at `now`, as if it began at the send of the last
    /// take or renewal that succeeded; `None` where it is not held (not
    /// taken, unsure after a renewal that failed, lost, or let go).
    pub fn left(&self, now: Instant) -> Option<Duration> {
        let w = self.get();
        if !w.held {
            return None;
        }
        Self::from_send(&w, now)
    }

    fn from_send(w: &Watched, now: Instant) -> Option<Duration> {
        let sent = w.sent?;
        Some(Duration::from_millis(w.ttl_ms).saturating_sub(now.saturating_duration_since(sent)))
    }

    /// [`LeaseWatch::left`], unsure or not: for the plant that sends
    /// DELETEs while a renewal has failed.
    #[doc(hidden)]
    pub fn left_even_unsure(&self, now: Instant) -> Option<Duration> {
        Self::from_send(&self.get(), now)
    }

    /// Whether the lease is lost or let go, for good or for now: no
    /// take or renewal that succeeded is known.
    pub fn gone(&self) -> bool {
        self.get().sent.is_none()
    }

    /// The expiry the row was last written with, while held or unsure:
    /// the writer's wall clock (for the plant that measures the lease
    /// left on it).
    #[doc(hidden)]
    pub fn expires_at_ms(&self) -> Option<u64> {
        let w = self.get();
        w.sent.map(|_| w.expires_at_ms)
    }
}

/// What a start check found ([`StartCheck`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartChecked {
    /// The volume may be uploaded to: the lease is taken.
    Passed,
    /// Nothing could be judged (the store did not answer): nothing is
    /// recorded, and the check is made again before the next take.
    Retry(String),
    /// The volume must not be uploaded to by this instance, and why.
    Refused(String),
}

/// A check made before the lease's first take (M4.5f: the encrypted
/// volume's step 8, the superblock in the bucket against `sb.copy`).
pub trait StartCheck: Send {
    /// Make the check.
    fn check(&mut self) -> Pin<Box<dyn Future<Output = StartChecked> + Send + '_>>;

    /// Whether the check, once passed, must be made again before the next
    /// take: the refs mark's, where its guard was disarmed in the start's
    /// window ([`crate::mark::MarkCheck`]). Never, by default.
    fn again(&self) -> bool {
        false
    }
}

/// Start checks made one after the other (M4.5f: step 8, then the refs
/// mark's): each that passes is not made again, unless it asks to be
/// ([`StartCheck::again`]), and then it and those after it are made again;
/// the first that does not pass ends the check with its answer.
pub struct Chain {
    checks: Vec<Box<dyn StartCheck>>,
    /// How many of `checks`, from the first, have passed.
    passed: usize,
}

impl Chain {
    /// The checks, made in this order.
    pub fn new(checks: Vec<Box<dyn StartCheck>>) -> Self {
        Self { checks, passed: 0 }
    }
}

impl StartCheck for Chain {
    fn check(&mut self) -> Pin<Box<dyn Future<Output = StartChecked> + Send + '_>> {
        Box::pin(async move {
            if let Some(first) = self.checks[..self.passed].iter().position(|c| c.again()) {
                self.passed = first;
            }
            while let Some(next) = self.checks.get_mut(self.passed) {
                match next.check().await {
                    StartChecked::Passed => self.passed += 1,
                    other => return other,
                }
            }
            StartChecked::Passed
        })
    }

    fn again(&self) -> bool {
        self.checks[..self.passed].iter().any(|c| c.again())
    }
}

/// Why a keeper does nothing more ([`Keeper::refused`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The refs store does not expect what the volume's refs are: no
    /// request was made.
    Expectation(String),
    /// The start check refused ([`StartChecked::Refused`]).
    StartCheck(String),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Expectation(why) | Refused::StartCheck(why) => f.write_str(why),
        }
    }
}

/// The volume's lease for one holder.
pub struct Keeper<R> {
    refs: R,
    vol: VolumeId,
    holder: String,
    ttl_ms: u64,
    state: LeaseState,
    watch: LeaseWatch,
    /// What the volume's refs are, where the keeper was told
    /// ([`Keeper::expecting`]).
    expect: Option<RefExpectation>,
    /// The check before the first take, until a take ends.
    start_check: Option<Box<dyn StartCheck>>,
    /// Whether `start_check` has passed: it is made again only where it
    /// asks ([`StartCheck::again`]), and is not passed while it is made
    /// again.
    start_passed: bool,
    /// Why the keeper does nothing more, where it does not.
    refused: Option<Refused>,
}

impl<R: RefStore> Keeper<R> {
    /// The lease of `vol` in `refs` for `holder`, for `ttl_ms` at each
    /// take. Nothing is read until [`Keeper::keep`].
    pub fn new(refs: R, vol: VolumeId, holder: impl Into<String>, ttl_ms: u64) -> Self {
        Self {
            refs,
            vol,
            holder: holder.into(),
            ttl_ms,
            state: LeaseState::None("not tried yet".into()),
            watch: LeaseWatch::default(),
            expect: None,
            start_check: None,
            start_passed: false,
            refused: None,
        }
    }

    /// The keeper, its refs store compared with `expect`, what the
    /// volume's refs are, before its first request ([module
    /// docs](self)).
    pub fn expecting(mut self, expect: RefExpectation) -> Self {
        self.expect = Some(expect);
        self
    }

    /// The keeper, making `check` before its first take ([module
    /// docs](self)).
    pub fn with_start_check(mut self, check: Box<dyn StartCheck>) -> Self {
        self.start_check = Some(check);
        self
    }

    /// Why the keeper does nothing more, where it does not: its refs
    /// store expects other refs than the volume's, or its start check
    /// refused. No request is made after.
    pub fn refused(&self) -> Option<&Refused> {
        self.refused.as_ref()
    }

    /// Before a take: the expectation compared, and the start check made.
    /// `Some` where the take must not be made now: the state to stand.
    async fn before_take(&mut self) -> Option<LeaseState> {
        if let Some(expect) = &self.expect {
            let refs = self.refs.expectation();
            if refs != *expect {
                let why = format!(
                    "the refs store expects {refs:?} and the volume's refs are {expect:?}: \
                     no request made"
                );
                self.refused = Some(Refused::Expectation(why.clone()));
                return Some(LeaseState::None(why));
            }
        }
        if let Some(check) = self
            .start_check
            .as_mut()
            .filter(|c| !self.start_passed || c.again())
        {
            // Not passed until it passes again: a check made again that
            // does not pass is made at the next take, whether or not it
            // still asks (a chain no longer counts it as passed).
            if !planted(Plant::StartPassedKept) {
                self.start_passed = false;
            }
            match check.check().await {
                StartChecked::Passed => self.start_passed = true,
                StartChecked::Retry(why) => return Some(LeaseState::None(why)),
                StartChecked::Refused(why) => {
                    self.refused = Some(Refused::StartCheck(why.clone()));
                    return Some(LeaseState::None(why));
                }
            }
        }
        None
    }

    /// What the keeper knows of the time left, shared ([`LeaseWatch`]).
    pub fn watch(&self) -> LeaseWatch {
        self.watch.clone()
    }

    /// Tell the watch where the lease stands, after a take or renewal
    /// sent at `sent`.
    fn watched(&self, sent: Option<Instant>) {
        let watched = match (&self.state, sent) {
            (LeaseState::Held { expires_at_ms, .. }, Some(sent)) => Watched {
                sent: Some(sent),
                ttl_ms: self.ttl_ms,
                expires_at_ms: *expires_at_ms,
                held: true,
            },
            (LeaseState::Unsure { .. }, Some(_)) => Watched {
                held: false,
                ..self.watch.get()
            },
            _ => Watched::default(),
        };
        self.watch.set(watched);
    }

    /// The holder.
    pub fn holder(&self) -> &str {
        &self.holder
    }

    /// The lease's time.
    pub fn ttl_ms(&self) -> u64 {
        self.ttl_ms
    }

    /// Where the lease stands.
    pub fn state(&self) -> &LeaseState {
        &self.state
    }

    /// Take the lease, or renew it, by the module's rules. Nothing is done
    /// once it is lost.
    pub async fn keep(&mut self) -> &LeaseState {
        if self.refused.is_some() {
            return &self.state;
        }
        if matches!(self.state, LeaseState::None(_)) {
            if let Some(state) = self.before_take().await {
                self.state = state;
                self.watched(None);
                return &self.state;
            }
        }
        let sent = Instant::now();
        self.state = match &self.state {
            LeaseState::Lost { .. } => return &self.state,
            LeaseState::None(_) => {
                let taken = self.take().await;
                if !matches!(taken, LeaseState::None(_)) {
                    // The take ended: held (it landed, and the refs mark's
                    // start window with it), or held by another.
                    self.start_check = None;
                }
                taken
            }
            LeaseState::Held { epoch, .. } | LeaseState::Unsure { epoch, .. } => {
                let epoch = *epoch;
                self.renew(epoch).await
            }
        };
        self.watched(Some(sent));
        &self.state
    }

    /// A commit was refused by the fence: the row names `holder` at
    /// `epoch`.
    pub fn fenced(&mut self, holder: String, epoch: u64) {
        self.state = LeaseState::Lost { holder, epoch };
        self.watched(None);
    }

    /// Let the lease go, where it is held (at a clean stop, M2.4c-2), so
    /// that another holder need not wait out its time. The row keeps the
    /// holder and the epoch: the next taker bumps the epoch.
    pub async fn release(&mut self) -> Result<(), String> {
        if self.state.epoch().is_none() {
            return Ok(());
        }
        self.refs
            .lease_release(self.vol, &self.holder)
            .await
            .map_err(|e| e.to_string())?;
        self.state = LeaseState::None("released".into());
        self.watched(None);
        Ok(())
    }

    /// The first take.
    async fn take(&self) -> LeaseState {
        match self
            .refs
            .lease_acquire(self.vol, &self.holder, self.ttl_ms)
            .await
        {
            Ok(LeaseOutcome::Acquired(lease)) => LeaseState::Held {
                epoch: lease.epoch,
                expires_at_ms: lease.expires_at_ms,
            },
            Ok(LeaseOutcome::Held(lease)) => LeaseState::Lost {
                holder: lease.holder,
                epoch: lease.epoch,
            },
            Err(e) => LeaseState::None(e.to_string()),
        }
    }

    /// A renewal of the lease last held at `epoch`: one conditional write
    /// in the refs store, which renews the row only where it names this
    /// holder at this epoch, expired or not, and otherwise writes nothing
    /// (`RefStore::lease_renew`). There is no read before it, so another
    /// holder's take cannot fall between a read and a take: a row taken by
    /// another, even one whose own lease has expired since, stays that
    /// holder's (F5 of the review of M2.4c-1).
    async fn renew(&self, epoch: u64) -> LeaseState {
        match self
            .refs
            .lease_renew(self.vol, &self.holder, epoch, self.ttl_ms)
            .await
        {
            Ok(RenewOutcome::Renewed(lease)) => LeaseState::Held {
                epoch,
                expires_at_ms: lease.expires_at_ms,
            },
            Ok(RenewOutcome::NotHeld(Some(lease))) => LeaseState::Lost {
                holder: lease.holder,
                epoch: lease.epoch,
            },
            Ok(RenewOutcome::NotHeld(None)) => LeaseState::Lost {
                holder: String::new(),
                epoch: 0,
            },
            Err(e) => LeaseState::Unsure {
                epoch,
                why: e.to_string(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::Arc;

    use skynbd_refs::ObjectRefStore;
    use skynbd_store::{FaultOp, FaultStore, MemoryStore, ObjectStore, StoreError};

    use super::*;

    const TTL: u64 = 30_000;

    struct World {
        store: FaultStore<MemoryStore>,
        now: Arc<AtomicU64>,
        vol: VolumeId,
    }

    impl World {
        fn new() -> Self {
            Self {
                store: FaultStore::new(MemoryStore::new()),
                now: Arc::new(AtomicU64::new(1_000_000)),
                vol: VolumeId(ulid::Ulid::from(7u128)),
            }
        }

        fn refs(&self) -> ObjectRefStore<FaultStore<MemoryStore>> {
            let now = Arc::clone(&self.now);
            ObjectRefStore::new(self.store.clone())
                .with_clock(Arc::new(move || now.load(Ordering::SeqCst)))
        }

        fn keeper(&self, holder: &str) -> Keeper<ObjectRefStore<FaultStore<MemoryStore>>> {
            Keeper::new(self.refs(), self.vol, holder, TTL)
        }

        fn pass(&self, ms: u64) {
            self.now.fetch_add(ms, Ordering::SeqCst);
        }

        async fn row(&self) -> Option<(String, u64)> {
            let lease = self.refs().lease_get(self.vol).await.unwrap()?;
            Some((lease.holder, lease.epoch))
        }

        /// Another holder takes the lease, as it would at a start.
        async fn taken_by(&self, holder: &str) -> LeaseOutcome {
            self.refs()
                .lease_acquire(self.vol, holder, TTL)
                .await
                .unwrap()
        }
    }

    fn held(epoch: u64) -> impl Fn(&LeaseState) -> bool {
        move |s| matches!(s, LeaseState::Held { epoch: e, .. } if *e == epoch)
    }

    #[tokio::test]
    async fn the_first_take_creates_the_row_and_a_renewal_keeps_its_epoch() {
        let w = World::new();
        let mut k = w.keeper("a");
        assert_eq!(k.state(), &LeaseState::None("not tried yet".into()));
        assert!(held(1)(k.keep().await));
        assert_eq!(w.row().await, Some(("a".into(), 1)));
        let LeaseState::Held { expires_at_ms, .. } = k.state().clone() else {
            panic!("held")
        };
        w.pass(10_000);
        let LeaseState::Held {
            epoch,
            expires_at_ms: later,
        } = k.keep().await.clone()
        else {
            panic!("held")
        };
        assert_eq!(epoch, 1);
        assert_eq!(later, expires_at_ms + 10_000);
    }

    #[tokio::test]
    async fn another_holders_lease_at_the_first_take_is_lost_and_left_alone() {
        let w = World::new();
        assert!(matches!(w.taken_by("b").await, LeaseOutcome::Acquired(_)));
        let mut k = w.keeper("a");
        assert_eq!(
            k.keep().await,
            &LeaseState::Lost {
                holder: "b".into(),
                epoch: 1
            }
        );
        assert_eq!(w.row().await, Some(("b".into(), 1)));
        // Lost is for good: nothing more is read or taken, even once the
        // other's lease has expired.
        w.pass(TTL * 2);
        assert!(matches!(k.keep().await, LeaseState::Lost { .. }));
        assert_eq!(w.row().await, Some(("b".into(), 1)));
    }

    #[tokio::test]
    async fn an_expired_lease_of_another_holder_is_taken_at_the_first_take() {
        let w = World::new();
        w.taken_by("b").await;
        w.pass(TTL + 1);
        let mut k = w.keeper("a");
        assert!(held(2)(k.keep().await));
        assert_eq!(w.row().await, Some(("a".into(), 2)));
    }

    #[tokio::test]
    async fn a_store_out_of_reach_at_the_first_take_leaves_no_lease_and_a_later_take_holds() {
        let w = World::new();
        w.store.arm(FaultOp::Any, "", 0).await;
        let mut k = w.keeper("a");
        assert!(matches!(k.keep().await, LeaseState::None(why) if why.contains("injected")));
        assert_eq!(k.state().epoch(), None);
        w.store.disarm().await;
        assert!(held(1)(k.keep().await));
    }

    #[tokio::test]
    async fn an_outage_longer_than_the_lease_does_not_lose_it_where_nobody_else_took_it() {
        let w = World::new();
        let mut k = w.keeper("a");
        k.keep().await;
        w.store.arm(FaultOp::Any, "", 0).await;
        assert!(matches!(
            k.keep().await,
            LeaseState::Unsure { epoch: 1, .. }
        ));
        assert_eq!(k.state().epoch(), Some(1));
        w.pass(TTL * 4);
        assert!(matches!(
            k.keep().await,
            LeaseState::Unsure { epoch: 1, .. }
        ));
        w.store.disarm().await;
        assert!(held(1)(k.keep().await));
        assert_eq!(w.row().await, Some(("a".into(), 1)));
    }

    #[tokio::test]
    async fn a_lease_another_holder_took_during_an_outage_is_lost_and_never_taken_back() {
        let w = World::new();
        let mut k = w.keeper("a");
        k.keep().await;
        w.store.arm(FaultOp::Any, "", 0).await;
        k.keep().await;
        w.pass(TTL + 1);
        w.store.disarm().await;
        assert!(matches!(w.taken_by("b").await, LeaseOutcome::Acquired(_)));
        // The other holder's lease expires too before this one's renewal:
        // a take would steal it. The renewal does not take.
        w.pass(TTL + 1);
        assert_eq!(
            k.keep().await,
            &LeaseState::Lost {
                holder: "b".into(),
                epoch: 2
            }
        );
        assert_eq!(w.row().await, Some(("b".into(), 2)));
    }

    #[tokio::test]
    async fn this_holders_name_at_another_epoch_is_lost() {
        // Another instance under the same name took the lease after a
        // third holder had it: the epoch says it is not this one's.
        let w = World::new();
        let mut k = w.keeper("a");
        k.keep().await;
        w.pass(TTL + 1);
        w.taken_by("b").await;
        w.pass(TTL + 1);
        assert!(matches!(w.taken_by("a").await, LeaseOutcome::Acquired(l) if l.epoch == 3));
        assert_eq!(
            k.keep().await,
            &LeaseState::Lost {
                holder: "a".into(),
                epoch: 3
            }
        );
        assert_eq!(w.row().await, Some(("a".into(), 3)));
    }

    #[tokio::test]
    async fn a_fenced_commit_loses_the_lease_and_a_release_lets_a_held_one_go() {
        let w = World::new();
        let mut k = w.keeper("a");
        k.keep().await;
        k.release().await.unwrap();
        assert_eq!(k.state(), &LeaseState::None("released".into()));
        // Released: another holder takes it at once, with the epoch bumped.
        assert!(matches!(w.taken_by("b").await, LeaseOutcome::Acquired(l) if l.epoch == 2));
        let mut k = w.keeper("c");
        k.fenced("b".into(), 2);
        assert_eq!(
            k.keep().await,
            &LeaseState::Lost {
                holder: "b".into(),
                epoch: 2
            }
        );
        // Nothing held: nothing to release.
        k.release().await.unwrap();
        assert_eq!(w.row().await, Some(("b".into(), 2)));
    }

    /// The refs object, where another holder takes the lease just before
    /// this holder's renewal reaches the store, and the clock then moves
    /// on by `jump` (past the other's expiry, or not). Before F5 of the
    /// review of M2.4c-1 the renewal was a read and then a take, and this
    /// take fell between the two. It is one conditional write now, so a
    /// take can fall only before it here; a take between the store's own
    /// read and its write is `skynbd-refs`'s test
    /// `a_take_between_the_renewals_read_and_its_write_is_not_undone`.
    struct Racing {
        inner: ObjectRefStore<FaultStore<MemoryStore>>,
        other: ObjectRefStore<FaultStore<MemoryStore>>,
        now: Arc<AtomicU64>,
        armed: std::sync::atomic::AtomicBool,
        jump: u64,
    }

    impl Racing {
        fn new(w: &World, jump: u64) -> Self {
            Self {
                inner: w.refs(),
                other: w.refs(),
                now: Arc::clone(&w.now),
                armed: std::sync::atomic::AtomicBool::new(false),
                jump,
            }
        }
    }

    #[async_trait::async_trait]
    impl RefStore for Racing {
        fn expectation(&self) -> skynbd_refs::RefExpectation {
            self.inner.expectation()
        }

        async fn get(
            &self,
            vol: VolumeId,
            name: &str,
        ) -> skynbd_refs::Result<Option<skynbd_refs::RefValue>> {
            self.inner.get(vol, name).await
        }
        async fn compare_and_swap(
            &self,
            vol: VolumeId,
            name: &str,
            expected: Option<skynbd_refs::RefValue>,
            new_commit: Option<skynbd_types::CommitHash>,
        ) -> skynbd_refs::Result<skynbd_refs::CasOutcome> {
            self.inner
                .compare_and_swap(vol, name, expected, new_commit)
                .await
        }
        async fn list(
            &self,
            vol: VolumeId,
        ) -> skynbd_refs::Result<Vec<(String, skynbd_refs::RefValue)>> {
            self.inner.list(vol).await
        }
        fn watch(&self) -> tokio::sync::broadcast::Receiver<skynbd_refs::RefEvent> {
            self.inner.watch()
        }
        async fn transact(
            &self,
            vol: VolumeId,
            ops: Vec<skynbd_refs::RefOp>,
        ) -> skynbd_refs::Result<skynbd_refs::TxnOutcome> {
            self.inner.transact(vol, ops).await
        }
        async fn transact_as(
            &self,
            vol: VolumeId,
            ops: Vec<skynbd_refs::RefOp>,
            holder: &str,
            epoch: u64,
        ) -> skynbd_refs::Result<skynbd_refs::TxnOutcome> {
            self.inner.transact_as(vol, ops, holder, epoch).await
        }
        async fn pins(&self, vol: VolumeId, name: &str) -> skynbd_refs::Result<Vec<String>> {
            self.inner.pins(vol, name).await
        }
        async fn meta_get(&self, vol: VolumeId, key: &str) -> skynbd_refs::Result<Option<Vec<u8>>> {
            self.inner.meta_get(vol, key).await
        }
        async fn meta_list(
            &self,
            vol: VolumeId,
            prefix: &str,
        ) -> skynbd_refs::Result<Vec<(String, Vec<u8>)>> {
            self.inner.meta_list(vol, prefix).await
        }
        async fn lease_acquire(
            &self,
            vol: VolumeId,
            holder: &str,
            ttl_ms: u64,
        ) -> skynbd_refs::Result<LeaseOutcome> {
            self.inner.lease_acquire(vol, holder, ttl_ms).await
        }
        async fn lease_renew(
            &self,
            vol: VolumeId,
            holder: &str,
            epoch: u64,
            ttl_ms: u64,
        ) -> skynbd_refs::Result<RenewOutcome> {
            if self.armed.swap(false, Ordering::SeqCst) {
                let taken = self.other.lease_acquire(vol, "b", TTL).await.unwrap();
                assert!(matches!(taken, LeaseOutcome::Acquired(_)), "{taken:?}");
                self.now.fetch_add(self.jump, Ordering::SeqCst);
            }
            self.inner.lease_renew(vol, holder, epoch, ttl_ms).await
        }
        async fn lease_release(&self, vol: VolumeId, holder: &str) -> skynbd_refs::Result<()> {
            self.inner.lease_release(vol, holder).await
        }
        async fn lease_get(
            &self,
            vol: VolumeId,
        ) -> skynbd_refs::Result<Option<skynbd_refs::Lease>> {
            self.inner.lease_get(vol).await
        }
    }

    /// Another holder takes this holder's expired lease, and lets its own
    /// run out too, before this holder's renewal: the renewal writes
    /// nothing, the lease is lost to that holder, and that holder still
    /// has it at its epoch (F5 of the review of M2.4c-1: the renewal's
    /// take used to steal it back at a newer epoch and give it back, and
    /// neither holder had it).
    #[tokio::test]
    async fn a_lease_another_took_and_let_run_out_before_the_renewal_stays_with_it() {
        let w = World::new();
        let mut k = Keeper::new(Racing::new(&w, 2 * TTL), w.vol, "a", TTL);
        assert!(held(1)(k.keep().await));
        // This holder's lease runs out (an outage), and the race is armed.
        w.pass(2 * TTL);
        k.refs.armed.store(true, Ordering::SeqCst);
        let state = k.keep().await.clone();
        assert_eq!(
            state,
            LeaseState::Lost {
                holder: "b".into(),
                epoch: 2
            }
        );
        // The other holder's row stands, not released.
        let row = w.refs().lease_get(w.vol).await.unwrap().expect("the row");
        assert_eq!((row.holder.as_str(), row.epoch), ("b", 2));
        assert_ne!(row.expires_at_ms, 0);
        // Its next renewal keeps its epoch, so its commits are not fenced.
        assert!(matches!(w.taken_by("b").await, LeaseOutcome::Acquired(l) if l.epoch == 2));
        // And this holder never takes it again.
        assert_eq!(k.keep().await.clone(), state);
        assert_eq!(w.row().await, Some(("b".into(), 2)));
    }

    /// The race again, with the other holder's lease still live at this
    /// holder's renewal (K5 of #117's review): the lease is lost to that
    /// holder, not unsure.
    #[tokio::test]
    async fn a_lease_another_holder_took_before_the_renewal_is_lost_to_it() {
        let w = World::new();
        let mut k = Keeper::new(Racing::new(&w, 0), w.vol, "a", TTL);
        assert!(held(1)(k.keep().await));
        w.pass(2 * TTL);
        k.refs.armed.store(true, Ordering::SeqCst);
        assert_eq!(
            k.keep().await,
            &LeaseState::Lost {
                holder: "b".into(),
                epoch: 2
            }
        );
        assert_eq!(w.row().await, Some(("b".into(), 2)));
    }

    /// A row that names another holder at this holder's epoch is not this
    /// holder's (K2 of #117's review). The refs object deleted under a
    /// holding keeper, and the lease taken anew by another holder, makes
    /// one: a new row begins again at epoch 1. The renewal writes nothing.
    #[tokio::test]
    async fn a_row_of_another_name_at_this_holders_epoch_is_lost() {
        let w = World::new();
        let mut k = w.keeper("a");
        assert!(held(1)(k.keep().await));
        w.store.delete(&skynbd_refs::refs_key(w.vol)).await.unwrap();
        assert!(matches!(w.taken_by("b").await, LeaseOutcome::Acquired(l) if l.epoch == 1));
        let before = w.refs().lease_get(w.vol).await.unwrap();
        w.pass(TTL / 3);
        assert_eq!(
            k.keep().await,
            &LeaseState::Lost {
                holder: "b".into(),
                epoch: 1
            }
        );
        assert_eq!(
            w.refs().lease_get(w.vol).await.unwrap(),
            before,
            "nothing written"
        );
    }

    /// A commit the fence refused loses a held lease at once, naming the
    /// row's holder, and nothing is taken after (K8 of #117's review).
    #[tokio::test]
    async fn a_fenced_commit_loses_a_held_lease_at_once() {
        let w = World::new();
        let mut k = w.keeper("a");
        assert!(held(1)(k.keep().await));
        k.fenced("b".into(), 2);
        let lost = LeaseState::Lost {
            holder: "b".into(),
            epoch: 2,
        };
        assert_eq!(k.state(), &lost);
        assert_eq!(k.state().epoch(), None, "no epoch to upload under");
        w.pass(TTL / 3);
        assert_eq!(k.keep().await, &lost);
        assert_eq!(w.row().await, Some(("a".into(), 1)), "nothing taken");
    }

    /// An unsure lease is let go at a release as a held one is (K9 of
    /// #117's review): the row may still be this holder's.
    #[tokio::test]
    async fn an_unsure_lease_is_let_go_at_a_release() {
        let w = World::new();
        let mut k = w.keeper("a");
        k.keep().await;
        w.store.arm(FaultOp::Any, "", 0).await;
        assert!(matches!(
            k.keep().await,
            LeaseState::Unsure { epoch: 1, .. }
        ));
        w.store.disarm().await;
        k.release().await.unwrap();
        assert_eq!(k.state(), &LeaseState::None("released".into()));
        let row = w.refs().lease_get(w.vol).await.unwrap().expect("the row");
        assert_eq!(
            (row.holder.as_str(), row.epoch, row.expires_at_ms),
            ("a", 1, 0)
        );
    }

    /// A renewal whose write fails on the store, after its read found
    /// the row this holder's, leaves the lease unsure, not lost (K13 of
    /// #117's review): nothing says that anyone else holds it.
    #[tokio::test]
    async fn a_renewal_whose_write_fails_after_its_read_is_unsure() {
        let w = World::new();
        let mut k = w.keeper("a");
        k.keep().await;
        w.store.arm(FaultOp::Put, "", 0).await;
        assert!(matches!(
            k.keep().await,
            LeaseState::Unsure { epoch: 1, .. }
        ));
        w.store.disarm().await;
        assert!(held(1)(k.keep().await));
    }

    /// Object storage that counts the requests made of it.
    #[derive(Clone, Default)]
    struct Counted {
        inner: MemoryStore,
        requests: Arc<AtomicU64>,
    }

    impl Counted {
        fn requests(&self) -> u64 {
            self.requests.load(Ordering::SeqCst)
        }
        fn one(&self) {
            self.requests.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[async_trait::async_trait]
    impl ObjectStore for Counted {
        async fn put(&self, key: &str, data: bytes::Bytes) -> Result<(), StoreError> {
            self.one();
            self.inner.put(key, data).await
        }
        async fn get(
            &self,
            key: &str,
            range: Option<std::ops::Range<u64>>,
        ) -> Result<bytes::Bytes, StoreError> {
            self.one();
            self.inner.get(key, range).await
        }
        async fn exists(&self, key: &str) -> Result<bool, StoreError> {
            self.one();
            self.inner.exists(key).await
        }
        async fn list(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
            self.one();
            self.inner.list(prefix).await
        }
        async fn delete(&self, key: &str) -> Result<(), StoreError> {
            self.one();
            self.inner.delete(key).await
        }
        async fn list_with_mtime(
            &self,
            prefix: &str,
        ) -> Result<Vec<(String, Option<u64>)>, StoreError> {
            self.one();
            self.inner.list_with_mtime(prefix).await
        }
        async fn list_sized(&self, prefix: &str) -> Result<Vec<skynbd_store::Listed>, StoreError> {
            self.one();
            self.inner.list_sized(prefix).await
        }
        async fn get_versioned(&self, key: &str) -> Result<(bytes::Bytes, String), StoreError> {
            self.one();
            self.inner.get_versioned(key).await
        }
        async fn put_if(
            &self,
            key: &str,
            data: bytes::Bytes,
            pre: skynbd_store::Precondition,
        ) -> Result<String, StoreError> {
            self.one();
            self.inner.put_if(key, data, pre).await
        }
    }

    fn a_key() -> Arc<skyzfs_crypt::LineageKey> {
        Arc::new(skyzfs_crypt::LineageKey::new(
            skyzfs_crypt::VolumeKey::from_bytes(&core::array::from_fn(|i| i as u8)),
            core::array::from_fn(|i| 0x40 + i as u8),
            skyzfs_crypt::KeyId(1),
            skyzfs_crypt::Suite::One,
            skyzfs_crypt::FrameSize::K64,
        ))
    }

    /// D-T16 of the daemon's encryption plan (M4.5f), the lease's
    /// keeper: a refs store of the other expectation than the volume's
    /// is refused before any request, at every keep after; one of the
    /// same expectation takes the lease (the control).
    #[tokio::test]
    async fn a_keeper_of_the_other_expectation_is_refused_before_any_request() {
        let vol = VolumeId(ulid::Ulid::from(9u128));
        let key = a_key();
        let sealed = RefExpectation::of_key(&key);
        for (refs_key, expect, refused) in [
            (None, sealed, true),
            (Some(Arc::clone(&key)), RefExpectation::Plain, true),
            (None, RefExpectation::Plain, false),
            (Some(Arc::clone(&key)), sealed, false),
        ] {
            let store = Counted::default();
            let refs = ObjectRefStore::expecting(store.clone(), refs_key);
            let mut k = Keeper::new(refs, vol, "a", TTL).expecting(expect);
            let state = k.keep().await.clone();
            if refused {
                assert!(
                    matches!(&state, LeaseState::None(why) if why.contains("no request made")),
                    "{state:?}"
                );
                assert!(matches!(k.refused(), Some(Refused::Expectation(_))));
                k.keep().await;
                assert_eq!(store.requests(), 0, "{expect:?}");
            } else {
                assert!(held(1)(&state), "{expect:?}: {state:?}");
                assert_eq!(k.refused(), None);
                assert!(store.requests() > 0);
            }
        }
    }

    /// A start check that answers what it is told, counting its calls.
    struct Told {
        answers: Arc<Mutex<Vec<StartChecked>>>,
        calls: Arc<AtomicU64>,
    }

    impl StartCheck for Told {
        fn check(&mut self) -> Pin<Box<dyn Future<Output = StartChecked> + Send + '_>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let answer = self.answers.lock().expect("answers").remove(0);
            Box::pin(async move { answer })
        }
    }

    /// The start check (step 8 of an encrypted volume) is made before the
    /// first take, and again before each take while it cannot judge; once
    /// passed it is not made again. Refused, the keeper makes no request,
    /// at that keep or any after.
    #[tokio::test]
    async fn the_start_check_comes_before_the_first_take() {
        let vol = VolumeId(ulid::Ulid::from(10u128));
        let calls = Arc::new(AtomicU64::new(0));
        let store = Counted::default();
        let told = Told {
            answers: Arc::new(Mutex::new(vec![
                StartChecked::Retry("sb/0 not read".into()),
                StartChecked::Passed,
            ])),
            calls: Arc::clone(&calls),
        };
        let mut k = Keeper::new(ObjectRefStore::new(store.clone()), vol, "a", TTL)
            .with_start_check(Box::new(told));
        assert_eq!(k.keep().await, &LeaseState::None("sb/0 not read".into()));
        assert_eq!(store.requests(), 0);
        assert!(held(1)(k.keep().await));
        assert!(held(1)(k.keep().await));
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(k.refused(), None);

        let calls = Arc::new(AtomicU64::new(0));
        let store = Counted::default();
        let told = Told {
            answers: Arc::new(Mutex::new(vec![StartChecked::Refused(
                "sb/0 older than sb.copy".into(),
            )])),
            calls: Arc::clone(&calls),
        };
        let mut k = Keeper::new(ObjectRefStore::new(store.clone()), vol, "a", TTL)
            .with_start_check(Box::new(told));
        k.keep().await;
        k.keep().await;
        assert_eq!(
            k.refused(),
            Some(&Refused::StartCheck("sb/0 older than sb.copy".into()))
        );
        assert_eq!(store.requests(), 0);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    /// A start check that passes each time, counting its calls, and asks
    /// to be made again while `again` is set (the refs mark's, its guard
    /// disarmed in the start's window).
    struct Asks {
        calls: Arc<AtomicU64>,
        again: Arc<AtomicBool>,
    }

    impl StartCheck for Asks {
        fn check(&mut self) -> Pin<Box<dyn Future<Output = StartChecked> + Send + '_>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.again.store(false, Ordering::SeqCst);
            Box::pin(async { StartChecked::Passed })
        }

        fn again(&self) -> bool {
            self.again.load(Ordering::SeqCst)
        }
    }

    /// A chain makes again, before the next take, the check that asks and
    /// those after it, and not those before it; the keeper keeps its check
    /// until a take ends, and drops it then (M4.5g, H′ across a kill).
    #[tokio::test]
    async fn a_check_that_asks_is_made_again_before_the_next_take() {
        let vol = VolumeId(ulid::Ulid::from(11u128));
        let (first, second) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let asks = Arc::new(AtomicBool::new(false));
        let chain = Chain::new(vec![
            Box::new(Asks {
                calls: Arc::clone(&first),
                again: Arc::new(AtomicBool::new(false)),
            }),
            Box::new(Asks {
                calls: Arc::clone(&second),
                again: Arc::clone(&asks),
            }),
        ]);
        let store = FaultStore::new(MemoryStore::new());
        let mut k = Keeper::new(ObjectRefStore::new(store.clone()), vol, "a", TTL)
            .with_start_check(Box::new(chain));
        // The take fails on the store: the check passed is not made again.
        store.arm(FaultOp::Any, "", 0).await;
        assert!(matches!(k.keep().await, LeaseState::None(_)));
        assert!(matches!(k.keep().await, LeaseState::None(_)));
        assert_eq!(
            (first.load(Ordering::SeqCst), second.load(Ordering::SeqCst)),
            (1, 1)
        );
        // The second asks: it alone is made again before the next take.
        asks.store(true, Ordering::SeqCst);
        assert!(matches!(k.keep().await, LeaseState::None(_)));
        assert_eq!(
            (first.load(Ordering::SeqCst), second.load(Ordering::SeqCst)),
            (1, 2)
        );
        store.disarm().await;
        assert!(held(1)(k.keep().await));
        // Held: the check is dropped, and never made again.
        asks.store(true, Ordering::SeqCst);
        assert!(held(1)(k.keep().await));
        assert_eq!(
            (first.load(Ordering::SeqCst), second.load(Ordering::SeqCst)),
            (1, 2)
        );
    }
}
