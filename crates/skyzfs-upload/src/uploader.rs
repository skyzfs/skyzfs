//! The uploader's loop (M2.4c): the driver, the volume's lease and the
//! backoff, turned by the daemon's uploader thread.
//!
//! Each [`Uploader::turn`] does one bounded piece of work and says how
//! long to wait before the next:
//!
//! 1. **The lease**, when its time comes ([`crate::lease`]). No lease, no
//!    upload: until the first take succeeds the driver is not even made,
//!    and the store abandons its cuts at the bound as it does with no
//!    uploader. A first take that fails is tried again after the backoff.
//!    A renewal comes every third of the lease's time; one that fails on
//!    the store leaves the uploads going under the epoch last held. A
//!    lease lost stops the uploads for the rest of the instance, and not
//!    the serving. A renewal that falls due while a step is under way is
//!    made beside the step, which goes on meanwhile (F4 of #117's
//!    review): a step longer than two thirds of the lease, a slow PUT
//!    or a slow turn of the queue, cannot let the row lapse. Neither the
//!    step nor the renewal is dropped half done.
//! 2. **One step of the driver** ([`Driver::step`]), made at the first
//!    take with a remote fenced by its epoch: a renewal keeps the epoch or
//!    loses the lease, so the driver is never made again. Two waits, each
//!    one second doubling to five minutes ([`crate::backoff`]); the lead's
//!    decision on F3 of #117's review:
//!    - **A step that fails on object storage** (a PUT, a read) waits,
//!      and the driver makes the same step again after it: nothing of the
//!      cut is lost. That wait is reset by any step that succeeds, so a
//!      store that fails now and then costs a second for each failure.
//!    - **A commit refused** (a conflict) is followed at once by a step
//!      that reads the row and head again, and that step gives the cut up
//!      (or finds that it landed). The wait comes at the give-up, once a
//!      cycle, and is reset only when a cut is committed or found
//!      committed: a store that refuses every commit does not have the
//!      whole cut uploaded again at every cycle (G7 of #114's review).
//!
//!    - **A whole cut that goes before its commit** (abandoned at the
//!      bound, or its read or its sync failed) is followed by a wait of
//!      its own before the next cut's check: one minute, doubling to
//!      fifteen ([`crate::backoff::WHOLE_FIRST`]; the lead's decision
//!      for M2.4f). One that a rewind of the pool took, or a return to
//!      the history one abandoned, is not (`Step::Lost`'s `rewound`): no
//!      load made it go, and each such loss needs another rewind, so the
//!      next cut goes up at once. The wait is reset only when a cut is committed or found
//!      committed. Under a load that fills the bound of copies before a
//!      whole cut can be read, every attempt is abandoned and leaves the
//!      segments it PUT in object storage, in no commit; the wait bounds
//!      them to one attempt's in each wait, and once the load drops the
//!      seed begins within fifteen minutes. The lease and the publishes
//!      go on meanwhile. A delta cut that goes before its commit does
//!      not wait: its heir goes up onto the same base at once, as before
//!      (the lead's decision names whole cuts only).
//!
//!    A commit refused by the fence (`RemoteError::Fenced`) loses the
//!    lease. A cut the store kept at its release (`Step::Kept`) stops the
//!    driver for good.
//!
//!    **A publish** (M2.5) takes its step ([`Driver::step_publish`])
//!    when it has one and the cut's step is not due. While both are due
//!    they share the time: the side that has had less of it while both
//!    were due takes the next step, the publishes on a tie when the cut
//!    stepped last. Time counts only while both are due, so neither side
//!    is owed the time of a step it took alone, nor the other's waits;
//!    but a wait does not wipe what one side is owed from before it (F7
//!    of the review of #126). The count starts again from nothing only
//!    at an idle cut's step, when the cut has nothing left to do. So
//!    while both have work, each has half the time, give or take one step
//!    of the other's: publishes whose steps fail slowly, however many,
//!    slow the cut to half its pace and no more, and slow steps of the
//!    cut slow the publishes the same way. Neither paces the other a step
//!    at a time (F1 and F4 of the review of #126). A publish has a wait
//!    of its own (F3 of #122's review): a publish whose step fails takes
//!    no step for one second, doubling to five minutes at each failure
//!    of it
//!    ([`crate::publish::Publishing::wait_after`]). The wait is that
//!    publish's alone (D2 of the review of #122): the other publishes
//!    step meanwhile, oldest first, and a publish that ends, however it
//!    ends, takes its wait with it. Its lookup does not reset it, since
//!    the lookup can succeed while the transaction cannot be made. The
//!    cut's steps go on meanwhile, and their wait is not touched by a
//!    publish's: publishes that cannot be made hold up no other publish,
//!    and slow the uploads to half their pace at most. A publish refused
//!    by the fence loses the lease, as a commit does.
//! 3. With no cut to upload, the next turn comes after [`IDLE`].
//!
//! An uploader that will upload nothing more (its lease lost, or its
//! driver stopped) publishes nothing more either: its publishes pending
//! end refused, and so does every request after
//! ([`crate::publish::Publishing::stop`], F4 of #122's review). Each
//! turn first ends the publishes whose time is up
//! ([`crate::publish::Publishing::expire`]), whatever the turn does
//! next: before the lease is held, and while the uploader is idle.
//!
//! **The daemon's channel** (M2.5-2) reaches the uploader through
//! [`Uploader::run_with`]: a request ([`Control`]) is answered between
//! two turns, never in the middle of one, so it waits at most for the
//! step under way. The answer reads the publishes as they stand when it
//! is given: those whose time is up are ended first. A publish accepted
//! ends the sleep, and the next turn begins at once, so that a publish
//! asked of an idle uploader is looked up then and not after the sleep.
//! A request whose asker has stopped waiting is not taken: the asker was
//! told that no answer came, and would not hear of it. A withdrawal is
//! made all the same, since it ends a publish and makes none.
//!
//! An answer calls neither the store nor object storage
//! ([`Uploader::control`] does not wait), so a request between two turns
//! holds back neither the lease's renewal nor the next step (F1 of the
//! review of #127): the lease is kept as #117's F4 has it. A publish is
//! judged against the cut state given at the start
//! ([`Publishing::set_state`]), which is the store's: a store's state
//! changes only at a start. The count of cuts is not the uploader's to
//! answer: the channel asks it of the store at the desk
//! (`queued::Desk::cuts_now`), beside the uploader's calls.
//!
//! **A retire** (M2.7b, the agent's retention) is the one request that
//! calls object storage: it is not answered between two turns but
//! queued ([`Control::Retire`]), and taken at the next turn as a step of
//! its own, before the publishes' and the cut's, under the lease and
//! the fence as they are ([`Driver::retire`]). It is answered after
//! that step. It is refused at once where the uploader steps no more,
//! or where a publish of the name pends. One whose asker has stopped
//! waiting is dropped unanswered, when it is asked or at its turn, and
//! taken when it is asked again; one asked before the lease is first
//! held waits for it, and a stop answers each retire that waits
//! `stopped`. A retire
//! that lands, or finds no `snap/T`, ends what the uploader kept of the
//! name's publish ([`Publishing::retired`]).
//!
//! **A sweep** (M4.4, `docs/skyzfs-m4-gc-design.md` §4), where the
//! uploader is given sweeps ([`Uploader::with_sweeps`]), is a step of its
//! own, taken in a turn before the publishes' and the cut's when the
//! cadence says one is due ([`crate::gc::Cadence`]: by growth of the
//! bytes PUT, at most a day after a retire no sweep has followed, the
//! first ten minutes after the lease is first held, or asked through
//! the channel, [`Control::Sweep`]; never sooner than ten minutes after
//! the last began unless forced), the driver is at rest
//! ([`Driver::at_rest`]) and the lease left is more than the margin. It
//! runs with the lease kept beside it, as a step does; each DELETE is
//! asked of the lease's gate ([`crate::gc::LeaseGate`]). Its figures are
//! the status's ([`SweepFigures`]).
//!
//! [`Uploader::run`] turns it until it is told to stop, and takes it by
//! value: a turn dropped at the stop can leave the driver half way
//! through a step (`Driver::step` is not made to be dropped at an
//! await), so nothing may turn it again (F2 of #117's review). It gives
//! back the lease's keeper, for the caller to let go.

use std::collections::VecDeque;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

use skynbd_refs::RefStore;
use skynbd_store::Meter;

use crate::backoff::{self, Backoff};
use crate::check::Rule;
use crate::driver::{Doing, Driver, Figures, Step};
use crate::lease::{Keeper, LeaseState, Refused};
use crate::local::Local;
use crate::mark::Mark;
use crate::plant::{planted, Plant};
use crate::publish::{Answer, Progress, PublishFigures, Publishing, Request};
use crate::remote::{Remote, RemoteError, Retired};
use crate::row::Named;
use skynbd_types::CommitHash;
use skyzfs_local::inplace::PendingCut;

/// How long an idle uploader waits before it asks the store again for a
/// cut: a round trip to the queue's thread four times a second.
pub const IDLE: Duration = Duration::from_millis(250);

/// The wait of an uploader that will do nothing more: its lease is lost
/// or its driver stopped. It still turns, for the status.
pub const AT_REST: Duration = Duration::from_secs(60);

/// How often an uploader whose refs are refused by its mark looks again
/// (M4.5f step f4): an `accept-refs` on the channel clears the refusal in
/// the mark, and the uploads go on at the next look.
pub const REFUSED_LOOK: Duration = Duration::from_secs(1);

/// Whose step comes next, a publish's or the cut's ([module docs](self)):
/// while both are due, the side that has had less time since both became
/// due; on a tie, the side that did not step last.
#[derive(Debug, Clone, Copy, Default)]
struct Turns {
    /// The time the publishes' steps have taken since both became due.
    publish: Duration,
    /// The time the cut's steps have taken since both became due.
    cut: Duration,
    /// The last step chosen was a publish's.
    published_last: bool,
    /// Both were due when the last step was chosen, so its time counts.
    shared: bool,
}

impl Turns {
    /// Whether the next step is a publish's, given which are due: `None`
    /// when neither is. While only one is due, its steps are not counted,
    /// and the count from before is kept: a side waiting out its own wait
    /// still has work, and what it is owed outlives the wait.
    fn next(&mut self, publish_due: bool, cut_due: bool) -> Option<bool> {
        self.shared = publish_due && cut_due;
        let publish = if self.shared {
            match self.publish.cmp(&self.cut) {
                std::cmp::Ordering::Less => true,
                std::cmp::Ordering::Greater => false,
                std::cmp::Ordering::Equal => !self.published_last,
            }
        } else {
            if !publish_due && !cut_due {
                return None;
            }
            publish_due
        };
        self.published_last = publish;
        Some(publish)
    }

    /// The step [`Turns::next`] chose took `time`.
    fn took(&mut self, time: Duration) {
        if !self.shared {
            return;
        }
        let side = if self.published_last {
            &mut self.publish
        } else {
            &mut self.cut
        };
        *side = side.saturating_add(time);
    }

    /// The cut has nothing to do (an idle cut's step): the count starts
    /// again.
    fn restart(&mut self) {
        self.publish = Duration::ZERO;
        self.cut = Duration::ZERO;
    }
}

/// What the uploader is doing, for the status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// No lease is held yet, and why. Nothing is uploaded.
    NoLease(String),
    /// The lease is lost for good: the row names `holder` at `epoch`.
    /// Nothing more is uploaded by this instance.
    LeaseLost {
        /// The holder.
        holder: String,
        /// Its epoch.
        epoch: u64,
    },
    /// No cut to upload.
    Idle,
    /// The driver at work, and the cut under way.
    Working(Doing, Option<u64>),
    /// Waiting after a step that failed or a commit given up: why, and
    /// how long the wait was when it began.
    Backoff {
        /// The error, or the commit given up.
        why: String,
        /// The wait.
        wait: Duration,
    },
    /// Waiting after a whole cut went before its commit (M2.4f): no
    /// whole cut can be uploaded now (under a load that fills the bound
    /// on copies before one is committed, say, or after its copies' sync
    /// failed). Why, and how long the wait was when it began.
    WholeLost {
        /// The cut, and why it went.
        why: String,
        /// The wait.
        wait: Duration,
    },
    /// The store kept a committed cut ([`Step::Kept`]), or a `cache`
    /// volume's present map could not record a change of its base
    /// ([`Step::BaseNotSynced`], M3.1c), or the operating system gave no
    /// random bytes for a segment id ([`RemoteError::NoRandomness`]):
    /// nothing more is uploaded by this instance. Why, as
    /// [`stopped_why`] or the error says it (S-1 of #212's review).
    Stopped(String),
    /// A `cache` volume's head does not descend from its base
    /// ([`Step::NoDescent`], M3.1c): nothing is uploaded nor evicted by
    /// this instance. Why, as [`no_descent_why`] says it.
    NoDescent(String),
    /// The start check before the lease's first take refused (M4.5f: an
    /// encrypted volume's step 8, the superblock in the bucket against
    /// `sb.copy`; [`crate::lease::Refused::StartCheck`]): nothing is
    /// uploaded by this instance, and the pool is still served. Why.
    SbRefused(String),
    /// An encrypted volume's refs were refused by its mark (M4.5f step
    /// f4, [`crate::mark`]): no commit, publish, retire, renewal or sweep
    /// is made, the pool is still served, and a `cache` volume's store is
    /// told a check is to come and no eviction, so that a write past its
    /// bound is held and not put into the reserve. Until `accept-refs`
    /// clears the refusal. Why, as [`crate::mark::Refusal::said`] says.
    RefsRefused(String),
}

/// The uploader as the status shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// What it is doing.
    pub state: State,
    /// The lease.
    pub lease: LeaseState,
    /// The driver's figures: zero until the driver is made.
    pub figures: Figures,
    /// The publishes (M2.5-2).
    pub publishes: PublishesShown,
    /// The sweeps (M4.4); `None` where the uploader does not sweep.
    pub sweeps: Option<SweepFigures>,
}

/// The publishes, as the status shows them (M2.5-2).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PublishesShown {
    /// The publishes pending.
    pub pending: usize,
    /// The oldest pending: its name, and how long it has pended.
    pub oldest: Option<(String, Duration)>,
    /// The figures since the uploader began.
    pub figures: PublishFigures,
    /// The publishes that ended since the last post of
    /// [`Uploader::run_with`], in the order they ended, each with how it
    /// ended ([`Publishing::take_ended`]). Empty in what
    /// [`Uploader::shown`] gives.
    pub ended: Vec<(String, Progress)>,
}

/// A request of the daemon's channel (M2.5-2), answered by
/// [`Uploader::control`] between two turns of [`Uploader::run_with`].
#[derive(Debug)]
pub enum Control {
    /// Ask for a publish ([`Publishing::ask`]), with the store's rewind
    /// mark as the channel read it at the desk just before
    /// ([`crate::CutsNow::rewound`]). The uploader takes the mark first
    /// ([`Publishing::set_rewound`]): its own is given at each check of
    /// a cut, and can be a rewind behind the store's for as long as a
    /// cut uploads (B3 of the review of #140).
    Ask {
        /// The request.
        request: Request,
        /// The store's rewind mark, read at the desk.
        rewound: u64,
        /// Where the answer goes.
        reply: oneshot::Sender<Answer>,
    },
    /// How the publish of a name stands ([`Publishing::progress`]).
    Progress(String, oneshot::Sender<Progress>),
    /// Withdraw the publish of a name ([`Publishing::withdraw`]).
    Withdraw(String, oneshot::Sender<Progress>),
    /// Retire `snap/<name>` where it names `commit` ([`Remote::retire`];
    /// the agent's retention, M2.7b): a step of its own, taken at the
    /// next turn before the publishes' and the cut's, under the lease
    /// and the fence as theirs are, and answered after it. Refused at
    /// once where the uploader steps no more, or where a publish of the
    /// name pends on it; one asked before the lease is first held waits
    /// for it.
    Retire {
        /// The snapshot's name.
        name: String,
        /// The commit its ref must name.
        commit: CommitHash,
        /// Where the answer goes.
        reply: oneshot::Sender<Result<Retired, RetireRefused>>,
    },
    /// Make a sweep due (M4.4): at once where `force`, else once ten
    /// minutes have passed since the last began. Answered at once; the
    /// sweep runs at the first turn the driver is at rest.
    Sweep {
        /// Whether the floor since the last sweep is passed over.
        force: bool,
        /// Where the answer goes.
        reply: oneshot::Sender<SweepAsked>,
    },
}

/// The answer to a sweep asked through the channel ([`Control::Sweep`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SweepAsked {
    /// Due now (forced), or once the floor since the last sweep has
    /// passed; it runs at the first turn the driver is at rest.
    Accepted,
    /// This uploader does not sweep ([`Uploader::with_sweeps`] not given).
    NotSweeping,
    /// The uploader steps no more.
    Stopped,
}

/// How the uploader sweeps (M4.4).
pub struct Sweeps {
    /// When a sweep is due.
    pub cadence: crate::gc::Cadence,
    /// How a sweep runs.
    pub params: skynbd_engine::sweep::SweepParams,
    /// The lease margin: no sweep is begun, and no DELETE sent, with this
    /// much of the lease left or less.
    pub margin: Duration,
    /// Told of each DELETE answered (the test-hooks build's
    /// `--kill-at-sweep`).
    pub answered: Option<Arc<dyn Fn(skynbd_engine::sweep::Phase, u64) + Send + Sync>>,
    /// The wall clock, Unix ms: only a plant reads it.
    pub wall: Arc<dyn Fn() -> u64 + Send + Sync>,
    #[doc(hidden)]
    pub plants: crate::gc::GcPlants,
}

impl Sweeps {
    /// Sweeps by `cadence`, with the default parameters and a margin of
    /// half the lease's time of `ttl_ms`.
    pub fn new(cadence: crate::gc::CadenceConfig, ttl_ms: u64) -> Self {
        Self {
            cadence: crate::gc::Cadence::new(cadence),
            params: skynbd_engine::sweep::SweepParams::default(),
            margin: Duration::from_millis(ttl_ms / 2),
            answered: None,
            wall: Arc::new(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0)
            }),
            plants: crate::gc::GcPlants::default(),
        }
    }

    /// These sweeps, each reading its roots from a version `version`
    /// reads and judges (M4.5g: an encrypted volume's refs mark,
    /// [`crate::mark::SweepCheck`]).
    pub fn checked_by(mut self, version: Arc<dyn skynbd_engine::sweep::RootsVersion>) -> Self {
        self.params.version = Some(version);
        self
    }
}

/// Why an uploader with a refs mark and sweeps not checked by it sweeps
/// nothing (M4.5g): the safer default.
pub const SWEEP_NOT_CHECKED: &str =
    "an encrypted volume's sweep reads its roots from a version its refs mark checks, \
     and these sweeps were given no such check: nothing is swept";

/// The sweeps' figures since the uploader began, for the status (M4.4,
/// design note §7: what the soak records per sweep).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SweepFigures {
    /// The sweeps begun.
    pub sweeps: u64,
    /// Those that ended with every DELETE made.
    pub done: u64,
    /// Those given up, in the mark or in a phase.
    pub given_up: u64,
    /// Those refused before any DELETE (a pin nothing explains).
    pub refused: u64,
    /// Those that failed: the engine refused (writes not committed) or
    /// object storage could not be reached to begin.
    pub failed: u64,
    /// Sweeps given up in a row, now: three say that stopping the world
    /// is too slow for this volume (Q4).
    pub given_up_in_a_row: u64,
    /// The keys deleted, every sweep.
    pub deleted: u64,
    /// Their bytes, as listed.
    pub deleted_bytes: u64,
    /// The longest a sweep held the uploads up.
    pub longest: Duration,
    /// When the last sweep began, on the monotonic clock.
    pub last_began: Option<Instant>,
    /// When it began, Unix milliseconds of the node's wall clock.
    pub last_began_unix_ms: Option<u64>,
    /// Whether the last sweep failed to begin (no report).
    pub last_failed: bool,
    /// Why the last sweep was due.
    pub last_why: Option<&'static str>,
    /// The last sweep's report.
    pub last: Option<skynbd_engine::sweep::SweepReport>,
    /// The retires that landed since the last sweep began.
    pub retired_since: u64,
    /// A sweep asked through the channel and not yet run.
    pub asked: bool,
}

/// Why the uploader retired nothing ([`Control::Retire`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RetireRefused {
    /// The uploader steps no more ([`Publishing::stopped`]): its lease
    /// lost, a transaction refused by the fence, or the store keeping a
    /// cut. Asked before it stopped, the retire was not made.
    Stopped,
    /// A publish of the name pends on this uploader.
    Asked,
    /// Object storage answered with an error, or `snap/T` moved at each
    /// of [`crate::remote::RETIRE_TRIES`] tries: the transaction may have
    /// landed, and asking again tells. The text says which, whole: it
    /// names object storage itself, so a caller adds no prefix.
    Store(String),
}

/// `bytes` in lower-case hexadecimal, for a reason in the status.
fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

/// Why a `cache` volume's cut waits ([`State::NoDescent`]), short enough
/// for the status's text of 128 bytes (L1 of the next look at #207): the
/// facts first, and head and the base by their first 16 hexadecimal
/// digits. It fits while the cut's, the pending cut's and the group's
/// numbers have ten digits or fewer; past that the status cuts its end.
///
/// Where head's row, `on_head`, names the pending cut with head as its
/// commit but under another token than the pending record's, head is
/// another live instance's swap of the same cut (S-2 of #212's review),
/// and the reason says so in place of the pending cut's group, to stay
/// within the 128 bytes.
///
/// At the start check, with no cut held (`number` `None`, M3.8), the
/// reason begins "no cut held" in place of the cut that waits.
pub fn no_descent_why(
    number: Option<u64>,
    head: &CommitHash,
    base: &CommitHash,
    pending: Option<PendingCut>,
    on_head: Option<Named>,
) -> String {
    let pending = match pending {
        Some(pending)
            if on_head
                .is_some_and(|named| named.cut == pending.cut && named.token != pending.token) =>
        {
            format!(
                "another instance's swap of pending cut {}",
                pending.cut.number
            )
        }
        Some(PendingCut { cut, .. }) => {
            format!("pending cut {} group {}", cut.number, cut.group)
        }
        None => "no cut pending".to_string(),
    };
    let who = match number {
        Some(number) => format!("cut {number} waits"),
        None => "no cut held".to_string(),
    };
    format!(
        "{who}: head {} not from base {}, {pending}",
        hex(&head[..8]),
        hex(&base[..8])
    )
}

/// Why the uploader stopped for good ([`State::Stopped`]), for the
/// status: the cut the store kept, or what the present map could not
/// record, in the step's own words (S-1 of #212's review).
pub fn stopped_why(step: &Step) -> Option<String> {
    match step {
        Step::Kept { number } => Some(format!("the store kept cut {number}")),
        Step::BaseNotSynced {
            number: Some(number),
            why,
        } => Some(format!("cut {number}: the base not recorded: {why}")),
        Step::BaseNotSynced { number: None, why } => {
            Some(format!("the start check: the base not recorded: {why}"))
        }
        _ => None,
    }
}

/// The text of a retire that failed for [`RetireRefused::Store`]. A
/// conflict of a retire is `snap/T` moving under it at each try, not the
/// head or a cut's row as for a publish ([`RemoteError::Conflict`]'s own
/// text): [`crate::remote::Remote::retire`] gives a missing lease row as
/// [`RemoteError::Volume`] (L5 of the next look at #175).
fn retire_failed(e: &RemoteError) -> String {
    match e {
        RemoteError::Conflict => format!(
            "object storage: snap/T moved under each of {} tries",
            crate::remote::RETIRE_TRIES
        ),
        other => other.to_string(),
    }
}

/// A retire asked, waiting for its turn.
#[derive(Debug)]
struct RetireAsk {
    name: String,
    commit: CommitHash,
    reply: oneshot::Sender<Result<Retired, RetireRefused>>,
}

/// The driver, the lease and the backoff. `M` makes the remote, fenced by
/// the epoch it is given, at the first take of the lease.
pub struct Uploader<L, R, F, M> {
    lease: Keeper<F>,
    make: M,
    local: Option<L>,
    driver: Option<Driver<L, R>>,
    slice_blocks: usize,
    /// After a step that failed on object storage.
    errors: Backoff,
    /// After a commit given up.
    refused: Backoff,
    /// After a whole cut went before its commit (M2.4f).
    whole_lost: Backoff,
    /// A commit was refused, and the step after it, which reads the row
    /// and head again, has not ended yet.
    rereading: bool,
    /// For the first take of the lease.
    lease_backoff: Backoff,
    state: State,
    /// When the lease is next kept.
    lease_at: Instant,
    /// When the driver may next take a cut's step.
    step_at: Instant,
    /// Whose step comes next, a publish's or the cut's.
    turns: Turns,
    /// The publishes asked before the driver is made, which it then takes
    /// ([`Uploader::publishing`]).
    publishing: Option<Publishing>,
    /// The retires asked and not yet taken ([`Control::Retire`]).
    retires: VecDeque<RetireAsk>,
    /// The meter the driver, once made, charges each attempt's bytes on
    /// ([`Uploader::with_meter`]).
    meter: Option<Arc<Meter>>,
    /// Whether the driver, once made, makes its start check
    /// ([`Uploader::skip_start_check`]).
    #[cfg(feature = "test-hooks")]
    start_check: bool,
    /// How it sweeps, where it does (M4.4).
    sweeps: Option<Sweeps>,
    /// The sweeps' figures.
    swept: SweepFigures,
    /// An encrypted volume's refs mark (M4.5f step f4,
    /// [`Uploader::with_mark`]).
    mark: Option<Arc<Mark>>,
}

impl<L, R, F, M> Uploader<L, R, F, M>
where
    L: Local,
    R: Remote,
    F: RefStore,
    M: FnMut(u64) -> R,
{
    /// An uploader of the store `local` under `lease`, with slices of
    /// [`crate::SLICE_BLOCKS`].
    pub fn new(local: L, lease: Keeper<F>, make: M) -> Self {
        Self::with_slices(local, lease, make, crate::SLICE_BLOCKS)
    }

    /// As [`Uploader::new`], with slices of `blocks` blocks.
    pub fn with_slices(local: L, lease: Keeper<F>, make: M, blocks: usize) -> Self {
        let now = Instant::now();
        Self {
            lease,
            make,
            local: Some(local),
            driver: None,
            slice_blocks: blocks,
            errors: Backoff::new(),
            refused: Backoff::new(),
            whole_lost: Backoff::between(backoff::WHOLE_FIRST, backoff::WHOLE_LAST),
            rereading: false,
            lease_backoff: Backoff::new(),
            state: State::NoLease("not tried yet".into()),
            lease_at: now,
            step_at: now,
            turns: Turns::default(),
            publishing: Some(Publishing::default()),
            retires: VecDeque::new(),
            meter: None,
            #[cfg(feature = "test-hooks")]
            start_check: true,
            sweeps: None,
            swept: SweepFigures::default(),
            mark: None,
        }
    }

    /// The uploader of an encrypted volume, whose refs `mark` guards
    /// (M4.5f step f4): while the mark records a refusal, the uploader
    /// makes no request of the refs ([`State::RefsRefused`]), and the mark
    /// is written at an orderly stop. The guard itself is on the refs
    /// stores the caller built, and its start check on the keeper.
    pub fn with_mark(mut self, mark: Arc<Mark>) -> Self {
        self.mark = Some(mark);
        self
    }

    /// The store: the driver's once it is made, the one it will take
    /// before.
    pub fn local(&mut self) -> Option<&mut L> {
        match self.driver {
            Some(ref mut driver) => Some(driver.local()),
            None => self.local.as_mut(),
        }
    }

    /// The uploader, sweeping the volume's objects by `sweeps` (M4.4,
    /// [module docs](self)).
    pub fn with_sweeps(mut self, sweeps: Sweeps) -> Self {
        self.sweeps = Some(sweeps);
        self
    }

    /// The sweeps' figures.
    pub fn sweep_figures(&self) -> &SweepFigures {
        &self.swept
    }

    /// The uploader, its driver charging each cut's attempt on `meter`
    /// (M4.1, [`Driver::with_meter`]), whether it is made already or at
    /// the first take of the lease.
    pub fn with_meter(mut self, meter: Arc<Meter>) -> Self {
        if let Some(driver) = self.driver.take() {
            self.driver = Some(driver.with_meter(Arc::clone(&meter)));
        }
        self.meter = Some(meter);
        self
    }

    /// The test build's `skyzfsd serve --plant no-start-check`: the
    /// driver, made now or at the first take of the lease, makes no start
    /// check ([`Driver::skip_start_check`]). Only in a build with the
    /// feature `test-hooks`.
    #[cfg(feature = "test-hooks")]
    pub fn skip_start_check(&mut self) {
        self.start_check = false;
        if let Some(driver) = self.driver.as_mut() {
            driver.skip_start_check();
        }
    }

    /// The publishes (M2.5): the driver's once it is made, and before
    /// that, those it takes when it is. A publish asked while the lease is
    /// not held yet waits as accepted; one asked of an uploader that will
    /// upload nothing more is refused ([module docs](self)).
    pub fn publishing(&mut self) -> &mut Publishing {
        match self.driver {
            Some(ref mut driver) => driver.publishing(),
            None => self.publishing.get_or_insert_with(Publishing::default),
        }
    }

    /// The uploader as the status shows it.
    pub fn shown(&self) -> Shown {
        let publishes = match (&self.driver, &self.publishing) {
            (Some(driver), _) => Some(driver.publishes()),
            (None, publishing) => publishing.as_ref(),
        };
        let publishes = publishes
            .map(|publishing| {
                let (pending, oldest) = publishing.pending();
                PublishesShown {
                    pending,
                    oldest: oldest.map(|(name, age)| (name.to_string(), age)),
                    figures: publishing.figures().clone(),
                    ended: Vec::new(),
                }
            })
            .unwrap_or_default();
        Shown {
            state: self.state.clone(),
            lease: self.lease.state().clone(),
            figures: self
                .driver
                .as_ref()
                .map(|d| d.figures().clone())
                .unwrap_or_default(),
            publishes,
            sweeps: self.sweeps.as_ref().map(|s| SweepFigures {
                asked: s.cadence.asked(),
                ..self.swept.clone()
            }),
        }
    }

    /// Answer a request of the daemon's channel ([module docs](self)), and
    /// say whether the next turn should begin at once: a publish was
    /// accepted. It waits on nothing: no call of the store and none of
    /// object storage.
    pub fn control(&mut self, control: Control) -> bool {
        // The publishes as they stand now: those whose time is up end
        // before anything is answered.
        self.publishing().expire(Instant::now());
        match control {
            Control::Ask {
                request,
                rewound,
                reply,
            } => {
                if reply.is_closed() {
                    return false;
                }
                self.publishing().set_rewound(rewound);
                let answer = self.publishing().ask(request);
                let accepted = answer == Answer::Accepted;
                let _ = reply.send(answer);
                accepted
            }
            Control::Progress(name, reply) => {
                let _ = reply.send(self.publishing().progress(&name));
                false
            }
            Control::Withdraw(name, reply) => {
                let _ = reply.send(self.publishing().withdraw(&name));
                false
            }
            Control::Retire {
                name,
                commit,
                reply,
            } => {
                if reply.is_closed() {
                    return false;
                }
                if self.publishing().stopped() {
                    let _ = reply.send(Err(RetireRefused::Stopped));
                    return false;
                }
                if self.publishing().progress(&name) == Progress::Pending {
                    let _ = reply.send(Err(RetireRefused::Asked));
                    return false;
                }
                self.retires.push_back(RetireAsk {
                    name,
                    commit,
                    reply,
                });
                true
            }
            Control::Sweep { force, reply } => {
                let answer = if self.publishing().stopped() {
                    SweepAsked::Stopped
                } else if let Some(sweeps) = self.sweeps.as_mut() {
                    sweeps.cadence.ask(force);
                    SweepAsked::Accepted
                } else {
                    SweepAsked::NotSweeping
                };
                let _ = reply.send(answer);
                answer == SweepAsked::Accepted
            }
        }
    }

    /// Answer every retire that waits [`RetireRefused::Stopped`]: the
    /// uploader steps no more.
    fn refuse_retires(&mut self) {
        for ask in self.retires.drain(..) {
            let _ = ask.reply.send(Err(RetireRefused::Stopped));
        }
    }

    /// What the status shows, with the publishes ended since the last
    /// post, for `publish`.
    fn post(&mut self, publish: &mut impl FnMut(Shown)) {
        let mut shown = self.shown();
        shown.publishes.ended = self.publishing().take_ended();
        publish(shown);
    }

    /// A turn with the refs refused by the mark ([`State::RefsRefused`]):
    /// the store told that a check is to come and that no eviction may go
    /// on, so that a `cache` volume holds a write past its bound (not into
    /// the reserve) and is not failed; the publishes wait, and are not
    /// stopped.
    async fn refs_refused(&mut self, why: String) -> Duration {
        if planted(Plant::RefusalStopsServe) {
            self.state = State::Stopped(why);
            self.publishing().stop();
            return AT_REST;
        }
        self.state = State::RefsRefused(why);
        let pending = !planted(Plant::RefusalSaysNoCheck);
        match self.driver.as_mut() {
            Some(driver) => driver.refs_refused(pending).await,
            None => {
                if let Some(local) = self.local.as_mut() {
                    local.check_pending(pending).await;
                    local.allow_eviction(false).await;
                }
            }
        }
        REFUSED_LOOK
    }

    /// The lease.
    pub fn lease(&mut self) -> &mut Keeper<F> {
        &mut self.lease
    }

    /// The driver, once made.
    pub fn driver(&mut self) -> Option<&mut Driver<L, R>> {
        self.driver.as_mut()
    }

    /// One bounded piece of work; how long to wait before the next turn.
    ///
    /// The lease is kept first when its renewal is due, and beside the
    /// step when it falls due during the step. The clock is read again
    /// after each call that waits on the store or object storage: a wait
    /// is counted from when that call came back, so a backoff starts at
    /// the failure and a slow take's wait at the take's end.
    pub async fn turn(&mut self) -> Duration {
        let wait = self.turn_once().await;
        // A stop during the turn, or before it, answers the retires that
        // wait: none will be taken.
        if self.publishing().stopped() {
            self.refuse_retires();
        }
        // The lease lost, whether a renewal or the fence found it, or the
        // uploads stopped: no check of a held cut will come from this
        // instance, so the store holds no write over the bound for one
        // (M3.8, step 5). A driver that stopped itself has told the
        // store already, and telling it again changes nothing.
        if matches!(
            self.state,
            State::LeaseLost { .. } | State::Stopped(_) | State::SbRefused(_)
        ) {
            if let Some(driver) = self.driver.as_mut() {
                driver.no_check_to_come().await;
            }
        }
        wait
    }

    /// [`Uploader::turn`], with the retires that wait left as they are.
    async fn turn_once(&mut self) -> Duration {
        let mut now = Instant::now();
        // Publishes whose time is up end now, whatever the uploader does
        // next, so that `publish?` says so as soon as it is so.
        self.publishing().expire(now);
        // The refs refused by the mark (M4.5f step f4): no request of the
        // refs at all, the lease's renewal included, until accept-refs.
        if let Some(refusal) = self.mark.as_ref().and_then(|mark| mark.refused()) {
            return self.refs_refused(refusal.said()).await;
        }
        if now >= self.lease_at {
            self.lease_at = Self::keep_lease(&mut self.lease, &mut self.lease_backoff, now).await;
            now = Instant::now();
        }
        // The keeper refused before any request (M4.5f): a refs store of
        // the other expectation, or the start check (step 8). Nothing is
        // uploaded by this instance.
        if let Some(refused) = self.lease.refused() {
            self.state = match refused {
                Refused::StartCheck(why) => State::SbRefused(why.clone()),
                Refused::Expectation(why) => State::Stopped(why.clone()),
            };
            self.publishing().stop();
            return AT_REST;
        }
        let epoch = match self.lease.state() {
            LeaseState::Lost { holder, epoch } => {
                self.state = State::LeaseLost {
                    holder: holder.clone(),
                    epoch: *epoch,
                };
                self.publishing().stop();
                return AT_REST;
            }
            LeaseState::None(why) => {
                self.state = State::NoLease(why.clone());
                return self.lease_at.saturating_duration_since(now);
            }
            LeaseState::Held { epoch, .. } | LeaseState::Unsure { epoch, .. } => *epoch,
        };
        if let Some(sweeps) = self.sweeps.as_mut() {
            sweeps.cadence.held(now);
        }
        if self.driver.is_none() {
            if let Some(local) = self.local.take() {
                let remote = (self.make)(epoch);
                let publishing = self.publishing.take().unwrap_or_default();
                let mut driver = Driver::with_slices(local, remote, self.slice_blocks)
                    .with_publishing(publishing);
                if let Some(meter) = &self.meter {
                    driver = driver.with_meter(Arc::clone(meter));
                }
                self.driver = Some(driver);
                #[cfg(feature = "test-hooks")]
                if !self.start_check {
                    if let Some(driver) = self.driver.as_mut() {
                        driver.skip_start_check();
                    }
                }
            }
        }
        let Some(driver) = self.driver.as_mut() else {
            return AT_REST;
        };
        // Stopped for good: by the driver (a cut the store kept, a base
        // not recorded), or by the uploader where the operating system
        // gave no random bytes, which leaves the driver as it was.
        if driver.doing() == Doing::Stopped || matches!(self.state, State::Stopped(_)) {
            // The step that stopped the driver set the state with its
            // reason; a driver stopped before this uploader saw a step of
            // it has none to give.
            if !matches!(self.state, State::Stopped(_)) {
                self.state = State::Stopped("the driver stopped".to_string());
            }
            driver.publishing().stop();
            return AT_REST;
        }
        if driver.doing() == Doing::NoDescent {
            driver.publishing().stop();
            return AT_REST;
        }
        // A retire asked is taken first, and alone in its turn: the agent
        // asks one at a time and waits for its answer.
        while let Some(ask) = self.retires.pop_front() {
            if ask.reply.is_closed() {
                // The agent stopped waiting: asked again, it is taken then.
                continue;
            }
            let (retired, _) = Self::keeping(
                driver.retire(&ask.name, ask.commit),
                &mut self.lease,
                &mut self.lease_backoff,
                &mut self.lease_at,
            )
            .await;
            return match retired {
                Ok(retired) => {
                    if retired == Retired::Retired {
                        self.swept.retired_since += 1;
                        if let Some(sweeps) = self.sweeps.as_mut() {
                            sweeps.cadence.retired(Instant::now());
                            if sweeps.plants.has(crate::gc::GcPlants::SWEEP_PER_ROUND) {
                                sweeps.cadence.ask(true);
                            }
                        }
                    }
                    let _ = ask.reply.send(Ok(retired));
                    Duration::ZERO
                }
                Err(RemoteError::Fenced { holder, epoch }) => {
                    let _ = ask.reply.send(Err(RetireRefused::Stopped));
                    self.fenced(holder, epoch)
                }
                Err(e) => {
                    let _ = ask.reply.send(Err(RetireRefused::Store(retire_failed(&e))));
                    Duration::ZERO
                }
            };
        }
        // A sweep, where one is due, the driver at rest, and the lease
        // more than its margin from its end (M4.4).
        if let Some(sweeps) = self.sweeps.as_mut() {
            let put = self
                .meter
                .as_ref()
                .map(|m| m.figures().cut_bytes())
                .unwrap_or(0);
            if let Some(why) = sweeps.cadence.due(now, put) {
                let watch = self.lease.watch();
                let gate = crate::gc::LeaseGate {
                    watch: &watch,
                    margin: sweeps.margin,
                    wall: sweeps.wall.as_ref(),
                    answered: sweeps.answered.as_deref(),
                    plants: sweeps.plants,
                };
                if gate.lease_allows() && driver.at_rest().await {
                    sweeps.cadence.began(now, put);
                    self.swept.sweeps += 1;
                    self.swept.last_began = Some(now);
                    self.swept.last_began_unix_ms = Some((sweeps.wall)());
                    self.swept.last_why = Some(why);
                    self.swept.retired_since = 0;
                    let margin_ms = sweeps.margin.as_millis() as u64;
                    // An encrypted volume's sweep reads its roots only
                    // from a version its mark checks (M4.5g).
                    let unchecked = self.mark.is_some() && sweeps.params.version.is_none();
                    let (result, ended) = if unchecked {
                        let report = skynbd_engine::sweep::SweepReport {
                            ended: Some(skynbd_engine::sweep::SweepEnd::Refused(
                                SWEEP_NOT_CHECKED.into(),
                            )),
                            ..Default::default()
                        };
                        (Ok(Some(report)), Instant::now())
                    } else {
                        Self::keeping(
                            driver.sweep(&sweeps.params, &gate, margin_ms, sweeps.plants),
                            &mut self.lease,
                            &mut self.lease_backoff,
                            &mut self.lease_at,
                        )
                        .await
                    };
                    let took = ended.saturating_duration_since(now);
                    self.swept.longest = self.swept.longest.max(took);
                    match result {
                        Ok(Some(report)) => {
                            use skynbd_engine::sweep::SweepEnd;
                            match &report.ended {
                                Some(SweepEnd::Done) => {
                                    self.swept.done += 1;
                                    self.swept.given_up_in_a_row = 0;
                                }
                                Some(SweepEnd::Refused(_)) => self.swept.refused += 1,
                                Some(SweepEnd::GaveUp { .. }) | None => {
                                    self.swept.given_up += 1;
                                    self.swept.given_up_in_a_row += 1;
                                }
                            }
                            self.swept.deleted += report.deleted();
                            self.swept.deleted_bytes += report.deleted_bytes();
                            let known = report.reference_ms.map(|_| report.segment_bytes);
                            sweeps.cadence.ended(known);
                            self.swept.last = Some(report);
                            self.swept.last_failed = false;
                        }
                        Ok(None) => {}
                        Err(RemoteError::Fenced { holder, epoch }) => {
                            return self.fenced(holder, epoch);
                        }
                        Err(_) => {
                            self.swept.failed += 1;
                            self.swept.last = None;
                            self.swept.last_failed = true;
                        }
                    }
                    return Duration::ZERO;
                }
            }
        }
        // A publish and the cut share the time while both are due:
        // several publishes whose steps fail slowly, each with its own
        // wait, would otherwise always have one due (F1 and F4 of the
        // review of #126).
        let Some(publish) = self.turns.next(driver.publish_due(), now >= self.step_at) else {
            return self.next_wait(now, self.step_at);
        };
        let began = now;
        let (step, ended) = Self::step_keeping(
            driver,
            publish,
            &mut self.lease,
            &mut self.lease_backoff,
            &mut self.lease_at,
        )
        .await;
        let now = Instant::now();
        self.turns.took(ended.saturating_duration_since(began));
        if publish {
            return self.after_publish(step, ended);
        }
        let (doing, under_way) = (driver.doing(), driver.under_way());
        if step.is_ok() {
            self.errors.succeeded();
        }
        let rereading = std::mem::take(&mut self.rereading);
        match step {
            Ok(Step::Idle) => {
                self.turns.restart();
                self.state = State::Idle;
                self.next_wait(now, ended + IDLE)
            }
            Ok(step @ (Step::Kept { .. } | Step::BaseNotSynced { .. })) => {
                self.state = State::Stopped(stopped_why(&step).unwrap_or_default());
                driver.publishing().stop();
                AT_REST
            }
            Ok(Step::NoDescent {
                number,
                head,
                base,
                pending,
                on_head,
            }) => {
                self.state =
                    State::NoDescent(no_descent_why(number, &head, &base, pending, on_head));
                driver.publishing().stop();
                AT_REST
            }
            Ok(Step::GaveUp { number }) => {
                let wait = self.refused.failed();
                self.wait_after(
                    wait,
                    ended,
                    now,
                    format!("commit of cut {number} refused: conflict"),
                )
            }
            Ok(Step::Lost {
                number,
                rule: Rule::Whole,
                rewound: false,
                why,
            }) => {
                let wait = self.whole_lost.failed();
                self.step_at = ended + wait;
                self.state = State::WholeLost {
                    why: format!("whole cut {number} went before its commit: {why}"),
                    wait,
                };
                self.next_wait(now, self.step_at)
            }
            Ok(step) => {
                // A whole cut that a rewind took is here too: the next is
                // taken at once, and it counts neither as a whole cut lost
                // nor as one committed.
                //
                // Only a cut committed, or found committed, ends the wait
                // of a refusal or of a whole cut lost: a read that goes on
                // after a refused commit is not a success, or the whole
                // cut would go up again at every cycle.
                if matches!(
                    step,
                    Step::Uploaded { .. }
                        | Step::UploadedNotHeld { .. }
                        | Step::FoundCommitted { .. }
                ) {
                    self.refused.succeeded();
                    self.whole_lost.succeeded();
                }
                self.state = State::Working(doing, under_way);
                Duration::ZERO
            }
            Err(RemoteError::Fenced { holder, epoch }) => self.fenced(holder, epoch),
            // No random bytes for a segment id: trying again is not
            // expected to help, so the uploads stop for the rest of the
            // instance, as for a cut the store kept; the pool is still
            // served, and a restart tries afresh.
            Err(e @ RemoteError::NoRandomness(_)) => {
                self.state = State::Stopped(e.to_string());
                driver.publishing().stop();
                AT_REST
            }
            // A segment id reused (M4.5f, the daemon plan's §1.13): the
            // driver redoes the cut under new ids at once, with no wait;
            // a second in a row on the same cut stopped it, and the
            // uploads stop as for no random bytes.
            Err(e @ RemoteError::SegmentIdReused(_)) => {
                if doing == Doing::Stopped {
                    let on = driver
                        .reused_on()
                        .map(|number| format!(" on cut {number}"))
                        .unwrap_or_default();
                    self.state = State::Stopped(format!("{e}: twice in a row{on}"));
                    driver.publishing().stop();
                    AT_REST
                } else {
                    self.state = State::Working(doing, under_way);
                    Duration::ZERO
                }
            }
            // A commit refused: the next step reads the row and head
            // again at once, and the wait comes at its give-up. Only at
            // the commit, where the driver stays to read them, and only
            // once in a row: a conflict anywhere else, or from that read
            // (which does not return one), is an error like any other, so
            // that no conflict makes the uploader turn twice without a
            // wait.
            Err(RemoteError::Conflict) if doing == Doing::Committing && !rereading => {
                self.rereading = true;
                self.state = State::Working(doing, under_way);
                Duration::ZERO
            }
            Err(e) => {
                let wait = self.errors.failed();
                self.wait_after(wait, ended, now, e.to_string())
            }
        }
    }

    /// After a publish's step that ended at `ended`: where it failed, the
    /// wait of that publish alone; nothing else waits on it ([module
    /// docs](self)). A publish that ends takes its wait with it.
    fn after_publish(&mut self, step: Result<Step, RemoteError>, ended: Instant) -> Duration {
        match step {
            Ok(_) => {}
            Err(RemoteError::Fenced { holder, epoch }) => return self.fenced(holder, epoch),
            Err(_) => {
                if let Some(driver) = self.driver.as_mut() {
                    driver.publish_failed(ended);
                }
            }
        }
        Duration::ZERO
    }

    /// A transaction refused by the fence: `holder` holds the lease at
    /// `epoch`, and nothing more is uploaded or published.
    fn fenced(&mut self, holder: String, epoch: u64) -> Duration {
        self.lease.fenced(holder.clone(), epoch);
        self.state = State::LeaseLost { holder, epoch };
        self.publishing().stop();
        AT_REST
    }

    /// One step of the driver, a publish's where `publish`, else the
    /// cut's, and when it came back, with the lease kept beside it each
    /// time its renewal falls due while the step goes on. The step is
    /// polled throughout, and neither it nor a renewal is dropped half
    /// done: a step that ends during a renewal waits for the renewal to
    /// end, and its wait is still counted from its own end.
    ///
    /// A renewal that loses the lease does not stop the step: the step
    /// cannot be dropped, and a commit it makes is refused by the fence,
    /// which is what decides. The next turn finds the lease lost.
    async fn step_keeping(
        driver: &mut Driver<L, R>,
        publish: bool,
        lease: &mut Keeper<F>,
        lease_backoff: &mut Backoff,
        lease_at: &mut Instant,
    ) -> (Result<Step, RemoteError>, Instant) {
        let step = async {
            if publish {
                driver.step_publish().await
            } else {
                driver.step_cut().await
            }
        };
        Self::keeping(step, lease, lease_backoff, lease_at).await
    }

    /// Run `step` with the lease kept beside it, as
    /// [`Uploader::step_keeping`] says; its output, and when it came back.
    async fn keeping<T>(
        step: impl Future<Output = T>,
        lease: &mut Keeper<F>,
        lease_backoff: &mut Backoff,
        lease_at: &mut Instant,
    ) -> (T, Instant) {
        let mut step = std::pin::pin!(step);
        loop {
            tokio::select! {
                biased;
                step = &mut step => return (step, Instant::now()),
                () = tokio::time::sleep_until(*lease_at) => {}
            }
            let mut keep = std::pin::pin!(Self::keep_lease(lease, lease_backoff, Instant::now()));
            tokio::select! {
                biased;
                at = &mut keep => *lease_at = at,
                step = &mut step => {
                    let ended = Instant::now();
                    *lease_at = keep.await;
                    return (step, ended);
                }
            }
        }
    }

    /// Take or renew the lease; when to keep it next. `before` is when
    /// the take was sent. The next renewal is counted from then: the
    /// store set the row's expiry at some time after it, so the renewal
    /// comes a third of the lease after that at the latest. A failed
    /// take's backoff and the rest after a lost lease are counted from
    /// when the take came back.
    async fn keep_lease(
        lease: &mut Keeper<F>,
        lease_backoff: &mut Backoff,
        before: Instant,
    ) -> Instant {
        let renew = Duration::from_millis((lease.ttl_ms() / 3).max(1));
        let kept = lease.keep().await;
        let after = Instant::now();
        match kept {
            LeaseState::None(_) => after + lease_backoff.failed(),
            LeaseState::Held { .. } | LeaseState::Unsure { .. } => {
                lease_backoff.succeeded();
                before + renew
            }
            LeaseState::Lost { .. } => after + AT_REST,
        }
    }

    /// A step failed or a commit was given up, at `ended`: wait `wait`,
    /// from then. `now` is when the turn ends.
    fn wait_after(
        &mut self,
        wait: Duration,
        ended: Instant,
        now: Instant,
        why: String,
    ) -> Duration {
        self.step_at = ended + wait;
        self.state = State::Backoff { why, wait };
        self.next_wait(now, self.step_at)
    }

    /// The wait until `until`, or until the lease is next kept, or a
    /// publish with a step to take may take it, if that comes first.
    fn next_wait(&self, now: Instant, until: Instant) -> Duration {
        let mut until = until.min(self.lease_at);
        if let Some(at) = self.driver.as_ref().and_then(Driver::publish_due_at) {
            until = until.min(at);
        }
        until.saturating_duration_since(now)
    }

    /// Turn until `stop` resolves, giving `publish` what the status shows
    /// after each turn and sleeping between turns as each turn asks; then
    /// the lease's keeper, for the caller to let go or keep. A turn under
    /// way at the stop is dropped, and the uploader with it: nothing can
    /// turn a driver left half way through a step. [`Uploader::run_with`]
    /// with no request.
    pub async fn run(
        self,
        stop: impl std::future::Future<Output = ()>,
        publish: impl FnMut(Shown),
    ) -> Keeper<F> {
        let (_, requests) = mpsc::channel(1);
        self.run_with(stop, requests, publish).await
    }

    /// As [`Uploader::run`], and answering each request from `requests`
    /// between two turns ([`Uploader::control`]), with what the status
    /// shows given to `publish` after each. A publish accepted begins
    /// the next turn at once; any other request leaves the sleep as it
    /// was. Once every sender of `requests` is dropped, it turns as
    /// [`Uploader::run`] does.
    pub async fn run_with(
        mut self,
        stop: impl std::future::Future<Output = ()>,
        mut requests: mpsc::Receiver<Control>,
        mut publish: impl FnMut(Shown),
    ) -> Keeper<F> {
        let mut stop = std::pin::pin!(stop);
        let mut open = true;
        'turns: loop {
            // The stop first: once it has come, no other turn begins.
            let wait = tokio::select! {
                biased;
                () = &mut stop => break,
                wait = self.turn() => wait,
            };
            self.post(&mut publish);
            let until = Instant::now() + wait;
            loop {
                tokio::select! {
                    biased;
                    () = &mut stop => break 'turns,
                    control = requests.recv(), if open => {
                        let Some(control) = control else {
                            open = false;
                            continue;
                        };
                        let now = self.control(control);
                        self.post(&mut publish);
                        if now {
                            continue 'turns;
                        }
                    }
                    () = tokio::time::sleep_until(until) => continue 'turns,
                }
            }
        }
        // An orderly stop writes the mark as it stands.
        if let Some(mark) = &self.mark {
            let _ = mark.flush();
        }
        self.lease
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    /// `steps` steps of `turns` while both are due, a publish's taking
    /// `publish` and the cut's `cut`: whose each was, `P` or `C`.
    fn run(turns: &mut Turns, steps: usize, publish: Duration, cut: Duration) -> String {
        (0..steps)
            .map(|_| {
                let p = turns.next(true, true).expect("both are due");
                turns.took(if p { publish } else { cut });
                if p {
                    'P'
                } else {
                    'C'
                }
            })
            .collect()
    }

    #[test]
    fn steps_of_the_same_time_take_turns() {
        assert_eq!(run(&mut Turns::default(), 6, S, S), "PCPCPC");
        let zero = Duration::ZERO;
        assert_eq!(run(&mut Turns::default(), 6, zero, zero), "PCPCPC");
    }

    /// F4 of the review of #126: after a publish's step of 20 s, the cut
    /// has the next 20 s, however many steps that is.
    #[test]
    fn a_slow_step_of_a_publish_gives_the_cut_as_long() {
        let mut turns = Turns::default();
        let cuts = "C".repeat(20);
        let expected = format!("P{cuts}P{cuts}P");
        assert_eq!(run(&mut turns, expected.len(), 20 * S, S), expected);
    }

    /// F5 of the review of #126: after a cut's step of 10 s, the
    /// publishes have the next 10 s.
    #[test]
    fn a_slow_step_of_the_cut_gives_the_publishes_as_long() {
        let mut turns = Turns::default();
        let expected = format!("PC{}C{}C", "P".repeat(9), "P".repeat(10));
        assert_eq!(run(&mut turns, expected.len(), S, 10 * S), expected);
    }

    /// Over a long run each side has half the time, give or take one step
    /// of the longer.
    #[test]
    fn each_side_has_half_the_time_give_or_take_a_step() {
        let mut turns = Turns::default();
        let (publish, cut) = (7 * S, 3 * S);
        let (mut p, mut c) = (Duration::ZERO, Duration::ZERO);
        for step in 0..1000 {
            if turns.next(true, true).expect("both are due") {
                turns.took(publish);
                p += publish;
            } else {
                turns.took(cut);
                c += cut;
            }
            let apart = p.abs_diff(c);
            assert!(apart <= publish, "step {step}: {p:?} and {c:?}");
        }
    }

    /// Time taken while only one side was due is not owed to it, nor is
    /// a wait owed to anyone; but what one side was owed before a wait is
    /// kept across it (F7 of the review of #126). Only an idle cut's step
    /// starts the count again.
    #[test]
    fn a_wait_keeps_the_count_and_an_idle_cuts_step_starts_it_again() {
        let c20 = "C".repeat(20);
        // The publishes alone, the cut waiting in its backoff: the cut is
        // still owed the publish's step of 20 s from before.
        let mut turns = Turns::default();
        assert_eq!(run(&mut turns, 1, 20 * S, S), "P");
        assert_eq!(turns.next(true, false), Some(true));
        turns.took(20 * S);
        assert_eq!(run(&mut turns, 22, S, S), format!("{c20}PC"));
        // The cut alone, no publish due (one waiting out its wait, say):
        // the publishes are still owed 19 s of the cut's step from before,
        // the tie then goes to the cut, and the turns go on.
        let mut turns = Turns::default();
        assert_eq!(run(&mut turns, 2, S, 20 * S), "PC");
        assert_eq!(turns.next(false, true), Some(false));
        turns.took(20 * S);
        assert_eq!(run(&mut turns, 21, S, S), format!("{}CP", "P".repeat(19)));
        // Neither due.
        let mut turns = Turns::default();
        assert_eq!(run(&mut turns, 1, 20 * S, S), "P");
        assert_eq!(turns.next(false, false), None);
        assert_eq!(run(&mut turns, 22, S, S), format!("{c20}PC"));
        // An idle cut's step.
        let mut turns = Turns::default();
        assert_eq!(run(&mut turns, 1, 20 * S, S), "P");
        turns.restart();
        assert_eq!(run(&mut turns, 4, S, S), "CPCP");
    }

    /// A retire given up after its tries is worded as a retire's
    /// conflict, naming object storage once; any other error keeps its
    /// own text (G6 of the next look at #175, its scratch test S5).
    ///
    /// Mutants: the conflict worded as a publish's, or with no "object
    /// storage".
    #[test]
    fn a_retire_that_gave_up_is_worded_as_a_retire() {
        let text = retire_failed(&RemoteError::Conflict);
        assert_eq!(
            text,
            format!(
                "object storage: snap/T moved under each of {} tries",
                crate::remote::RETIRE_TRIES
            )
        );
        assert_eq!(
            retire_failed(&RemoteError::Store("down".into())),
            "object storage: down"
        );
    }
}
