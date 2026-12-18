//! The planner (the plan of M2.6, §3): given a publish under way and
//! what the agent sees now of the pool, the daemon and `snap/<t>`, the
//! one thing to do next. It is a pure function: the engine (M2.6b2) does
//! the action, records what it changed, looks again and asks again, so
//! that one table (this module's tests) holds every rule, and a crash
//! anywhere is met by planning from what is seen.
//!
//! # The rules
//!
//! - **Intent** (the name chosen and the count read): with no `pool@t`
//!   and the daemon here, take it ([`Action::Take`], with the count read
//!   anew), unless the pool's premise is refused, which gives the name up
//!   with nothing taken ([`Why::Premise`]; S1 of #142's review); with the
//!   daemon away, wait. With a `pool@t`, the agent's own take landed and
//!   was not recorded (its command killed at its limit, or the agent
//!   stopped after it): [`Action::Adopt`] (the lead's rule for M2.6c-2b),
//!   unless the publish is too old. The names are the agent's own, chosen
//!   and recorded at Intent before the take, and one agent holds the
//!   pool's lock. The engine adopts it only where it is one whole take
//!   and its members are as read before the take in this process;
//!   otherwise, as after a restart, it destroys the take and takes the
//!   next name, and gives the publish up ([`Why::ManifestLost`]) where
//!   the destroy fails.
//! - **The snapshot broken** (from Taken on): `pool@t` gone
//!   ([`Why::Destroyed`]), a member's `@t` not the manifest's
//!   ([`Why::Replaced`]), or the pool's premise refused
//!   ([`Why::Premise`]): release the hold if it is there, then give up.
//!   A request that pends is withdrawn first. Members are compared by
//!   their snapshots' GUIDs alone ([`same_snapshot`]): a dataset renamed
//!   since keeps its `@t` (S3 of #142's review).
//! - **The hold**: placed after the manifest is on disk, and placed again
//!   where it is not there. Only with the hold there, the members
//!   verified and `load_guid` as read with the count is the publish
//!   recorded held ([`Action::Held`]).
//! - **Asking**: the first request with the count read before the
//!   snapshot ([`Action::Ask`]); after that, and wherever `load_guid` has
//!   changed (rule (L)), with a count read anew after the hold is
//!   verified ([`Action::AskAnew`], "The rule for AskAnew").
//! - **Pending**: withdrawn where the hold is not there, the snapshot
//!   is broken, or `load_guid` changed. Otherwise, with no qualifying
//!   cut [`ASSIST_AFTER`] after `accepted`, `zpool sync`
//!   ([`Action::Assist`]), one at a time: [`ASSIST_QUICK`] of them
//!   [`ASSIST_PAUSE`] apart, then [`ASSIST_AFTER`] apart. With a
//!   qualifying cut, a sync once [`ASSIST_AFTER`] has passed since the
//!   last one, and no sooner than twice [`ASSIST_AFTER`] after
//!   `accepted` (`assist_due`): the daemon's `cuts` counts the newest
//!   cut and does not say whether it was abandoned, and one abandoned on
//!   an idle pool would otherwise stop every sync until the request
//!   expires (Codex on #142; the lead's D3). Where the cut lands, the
//!   request ends and so do the syncs. The engine's sync writes a group
//!   of its own first, since a plain `zpool sync` writes none on an idle
//!   pool (N1 of #142's review; [`crate::zfs::Zfs::assist`]).
//! - **No progress** (the lead's decision for M2.6b2): a request that
//!   ended with the daemon's count where it was asked (same attachment
//!   and state, no cut counted since) is a stall ([`stalls`]).
//!   [`STALLS_REPORTED`] in a row or more are reported (at least once:
//!   the engine reports a publish once a process) and the publish goes on;
//!   where an end would make [`STALLS_ABANDONED`], that stall is recorded
//!   and nothing asked ([`Action::Stalled`]), and a publish with as many
//!   is given up ([`Why::NoProgress`], the hold released first, a request
//!   that pends withdrawn, and `snap/t` looked up). The stall is recorded
//!   first because the agent's own release writes a group, which the
//!   daemon counts as a cut: decided from the count, the release would
//!   undo the decision.
//! - **Too old** (L2 of #144's review): a publish older than its bound
//!   ([`AGE_MAX`], [`Seen::too_old`]) is given up ([`Why::TooOld`])
//!   once no request of it can pend, unless its snapshot is broken (its
//!   own reason first) or it has stalled [`STALLS_ABANDONED`] times
//!   ([`Why::NoProgress`]). At Intent nothing was taken: given up at
//!   once, the daemon here or not. At Taken nothing was asked: the hold
//!   released, then given up. Held or asked, as at the last stall, the
//!   bound never lets the hold go while a request may still pend (the
//!   lead's L5 on #144, after N1 of its next look). By the daemon's
//!   answer:
//!   - `done`: `snap/t` looked up; this publish's, at the commit `done`
//!     names, is [`Action::Done`]. `done` that `look` does not confirm
//!     stops the publish for a person ([`Stop::DoneNotSeen`]), with its
//!     hold and its record kept, as when the publish is not too old (L6).
//!     The stop is recorded ([`Person::Stopped`]; S5 of #144's third
//!     look), so that it outlasts a restart of the agent and of the
//!     daemon: only a person ends that entry, with `skyzfs-agent
//!     recover` (below).
//!   - A refusal that ends the request (the lead's L7 on #144,
//!     after N4 of its third look): the uploader ended it (`rewound`,
//!     `state`, `attachment`, `taken`, and `stopped`, N6 of its fourth
//!     look), or the daemon did not run it
//!     (`name`, `manifest`, `expiry`, `version`, `malformed`, `peer`,
//!     `store`). Nothing pends: `snap/t` looked up, a publish made is
//!     done, another's `snap/t` gives the name up ([`Why::NameTaken`]),
//!     and with none the hold is released and the publish given up
//!     ([`Why::Rewound`] where a rewind lost `pool@t`), the code
//!     reported ([`Report::Refused`]). Not too old, these answers end
//!     the publish in a round too (below), or stop it for a person;
//!     `stopped` gives it up as here ([`Why::Stopped`]). That holds
//!     where `stopped` is the answer to the publish's own `publish`
//!     too, which skyzfsd does not keep: the engine keeps the answer
//!     across the look and the release, so that the round after the
//!     release gives the publish up on it (N8 of #146's review).
//!   - `pending` or `refused asked`: the request withdrawn first. So is
//!     `absent`, which skyzfsd does not give to `progress` or `withdraw`
//!     (it answers `look`): a withdraw is safe whatever pends (S4 of the
//!     third look).
//!   - `withdrawn`, `unknown` or `expired`: withdrawn first, unless the
//!     daemon has already answered a withdraw so ([`Seen::withdrawn`]);
//!     then `snap/t` looked up, a publish made is done, and one not made
//!     has its hold released and is given up.
//!   - Any other answer, or none: as a daemon away (below), the hold
//!     kept until `held_until` for a publish asked, then released; kept
//!     for one held and not asked; nothing given up.
//!
//!   skyzfsd answers `no-answer` when its uploader has not answered
//!   within its limit, which a long step of the uploader gives while the
//!   request pends; a request may also have landed while the daemon was
//!   away, or been accepted and not recorded (step 8 of the engine
//!   records it after the answer), and only `look` tells. Where `cuts`
//!   is not answered no publish can be begun meanwhile; where only the
//!   uploader is silent publishes can be, up to
//!   [`crate::record::UNDER_WAY_MAX`], and the next is refused. The same
//!   holds for a publish that has stalled [`STALLS_ABANDONED`] times.
//!
//!   A give-up after a withdraw rests on the daemon's order: skyzfsd's
//!   control channel answers one connection at a time, in the order it
//!   accepts them, and hands an ask to the uploader's inbox (or drops it,
//!   past its limit) before it takes the next; `progress` and `withdraw`
//!   go to the same inbox. An ask of an agent that stopped while the
//!   store's desk was slow is therefore in the inbox, or gone, before its
//!   successor's withdraw (N5 of #144's third look). A daemon that
//!   answered connections side by side would break this.
//! - **What the daemon answers.** `done`, `expired`, `withdrawn`,
//!   `refused attachment`, `refused state` and `refused taken` are read
//!   with `look` first: `snap/t` that is this publish's is
//!   [`Action::Done`] (`done` must name the commit `look` sees); one
//!   that is not, or that cannot be read, gives the name up
//!   ([`Why::NameTaken`]); none is asked anew. `unknown` and `refused
//!   rewound` are asked anew without a look (nothing was published, or
//!   the uploader that knew has gone; a publish asked again is looked up
//!   by the uploader before it is made), but where the snapshot is
//!   broken, the publish will not be asked again, so it is looked up
//!   before it is given up (F1 and the lead's D1 on #142). `refused
//!   rewound` with `pool@t` gone and no `snap/t` is [`Why::Rewound`].
//!   `refused busy` waits; `refused asked` (another request of the name
//!   pends) withdraws it. A `look` refused (`store`) or not answered is
//!   no sight of `snap/t`: the engine leaves [`Seen::snap`] empty, and
//!   the planner asks for the look again.
//! - **A person's part** ([`Publish::person`]). A publish recorded
//!   [`Person::Stopped`] is stopped again at once ([`Stop::DoneNotSeen`]),
//!   whatever is seen, and nothing is asked of the pool or the daemon
//!   for it. One a person gave up ([`Person::GiveUp`], `recover
//!   --give-up`) is given up as [`Why::Person`] in the order of every
//!   give-up: a request that may pend is withdrawn, `snap/t` is looked
//!   up (a publish made is [`Action::Done`]: a person cannot unmake it),
//!   the hold is released, and the name given up. A publish taken and
//!   never asked has nothing to withdraw; one at Intent has nothing
//!   held. With the daemon away, a publish asked keeps its hold until
//!   `held_until`, as every publish asked does, and is given up after
//!   it; so does one whose daemon answers that it cannot say (`ended`,
//!   `no-answer`, `no-upload`) before a withdraw of the agent's own was
//!   answered (B1 of #149's review): until then a request of it may
//!   land, and the hold keeps `pool@t` for the cut that carries it (rule
//!   (R)). One held and not recorded asked is given up at once, the
//!   lead's decision on L1 of #149's review: the engine records a
//!   publish asked, and syncs the record, before it sends `publish`,
//!   and records it held again only on a refusal that says nothing of it
//!   pends (`engine`, step 8), so a publish recorded held has no request
//!   that could land. A publish already done is released and forgotten
//!   as usual.
//! - **Done with the snapshot broken.** `snap/t` that is this publish's,
//!   seen while `pool@t` or a member's `@t` is gone, is recorded done
//!   and reported ([`Report::SnapshotGone`]): it was made before a rewind
//!   (its cut holds `pool@t`) or after one through a gap in rule (R) (it
//!   does not), and only opening the cut tells (the lead's D1; S2). The
//!   engine makes the report before it records the publish done, so at
//!   least once: a stop between the two plans the same again (F1 of
//!   #144's review).
//! - **A daemon away** (no answer, or `ended`, `no-answer`, `no-upload`):
//!   wait; a publish asked keeps its hold until
//!   `held_until`, then releases it. When the daemon answers again, the
//!   answers above apply, and a hold released is placed again before the
//!   publish is asked anew.
//! - **Done**: release, then forget.
//!
//! # What is this module's reading
//!
//! - A `snap/t` is this publish's ([`SnapSeen::Ours`]) where its row
//!   records this manifest (its length and hash) and a cut whose group
//!   is the snapshot's or later. The plan also compared the cut's state
//!   and number with the request; they are not compared here, since a
//!   request asked before an [`Action::AskAnew`] (with another count)
//!   may be the one that landed, a withdrawal losing to it. Each request
//!   this agent made was taken by the daemon under its own rules, rule
//!   (R) among them, when it landed; the manifest's hash, over the
//!   members' random 64-bit snapshot GUIDs, names this snapshot. The
//!   lead agreed (#142); `an_earlier_request_that_landed_is_this_publishs`
//!   is its row.
//! - A publish held and not yet asked waits for a daemon away without
//!   a limit; the plan's `held_until` begins at `accepted`.
//! - A refusal that says the agent asked wrongly (`name`, `manifest`,
//!   `expiry`, `version`, `malformed`, `peer`) stops the publish and is
//!   reported ([`Action::Stop`]); so does `store`, which only `look`
//!   answers, where it comes as an answer about the publish. So does
//!   `done` that `look` does not confirm, at any age (L6). The
//!   refusals, not `done`, stop only a publish not too old: one too old,
//!   or stalled [`STALLS_ABANDONED`] times, is looked up and given up on
//!   them instead (L7, above; S7 of #144's fourth look; S8 of #146's
//!   review).

use std::time::Duration;

use skyzfs_control::{Code, CutsReply, Reply, ASK_LIMIT};

use crate::record::{Count, Member, Person, Phase, Publish, Taken, Why};
use crate::zfs::Held;

/// How long after `accepted` a publish with no qualifying cut is helped
/// by `zpool sync`: two of ZFS's default transaction group timeouts (the
/// lead's Q8). With a qualifying cut, also the least time between two
/// syncs (`assist_due`).
pub const ASSIST_AFTER: Duration = Duration::from_secs(10);

/// The checks of a take in a row that may fail (not one whole take of the
/// pool, or its members not as read before it) before the publish is
/// given up as [`Why::NotWhole`]: the first two are destroyed and taken
/// again, the third given up (the lead's ruling on D1 of #153's review).
/// A dataset that `zfs snapshot -r` skips (inconsistent, a full `zfs
/// receive` into it under way or interrupted) fails every check, and must
/// fail visibly: it is not exempted.
pub const CHECKS_FAILED_MAX: u32 = 3;

/// The least time between a take that failed its check and the next
/// ([`CHECKS_FAILED_MAX`]): the assist's ([`ASSIST_AFTER`], the lead's
/// ruling on D1 of #153's review), so that a take that is never whole is
/// not destroyed and taken again with no pause.
pub const RETAKE_PAUSE: Duration = ASSIST_AFTER;

/// The least time between two syncs of one publish. "One at a time" (the
/// plan, §6) is read as one done before the next, at most one a second.
/// It holds for the first [`ASSIST_QUICK`] syncs of a request; after
/// them, [`ASSIST_AFTER`] (`assist_due`).
pub const ASSIST_PAUSE: Duration = Duration::from_secs(1);

/// The syncs of a request with no qualifying cut that are run
/// [`ASSIST_PAUSE`] apart; each after them waits [`ASSIST_AFTER`] (the
/// lead's decision on #144). Through the `zfs` command each sync writes
/// two groups, the set's and the one in which the sync writes the set's
/// history record (the kernel probe of #145, ZFS 2.4.1), and the daemon
/// counts a cut for each. Unspaced, a pool whose cut never comes would
/// get two groups a second for as long as the publish stalls: up to
/// [`STALLS_ABANDONED`] requests that run to their expiry, about 80
/// minutes at the default expiry. Spaced, it costs about twelve groups
/// (and cuts) a minute: at the default expiry, three syncs from
/// [`ASSIST_AFTER`] after `accepted`, then one each [`ASSIST_AFTER`],
/// about 61 syncs and 122 groups a request; on a nearly empty pool, about
/// 440 uploaded blocks a minute (#145's review). The lead accepted that
/// cost for the command's route.
pub const ASSIST_QUICK: u32 = 3;

/// The stalls in a row ([`stalls`]) at which a publish is reported
/// ([`Report::NoProgress`]) and goes on (the lead's decision for M2.6b2).
pub const STALLS_REPORTED: u32 = 3;

/// The stalls in a row at which a publish is given up
/// ([`Why::NoProgress`]) instead of being asked anew.
pub const STALLS_ABANDONED: u32 = 8;

/// The age past which a publish is given up ([`Why::TooOld`]), whatever
/// the daemon says (L2 of #144's review): measured from when it was
/// begun ([`Publish::begun_ms`]). Two hours, the lead's figure, which
/// is longer than [`STALLS_ABANDONED`] requests that run to the default
/// expiry (about 81 minutes), so that a publish that stalls is given up
/// as [`Why::NoProgress`] first. This bound is for a publish that does
/// not stall and does not end: a daemon that answers `refused busy`
/// without end, or whose cuts are counted and none carries the request
/// (each abandoned, or never uploaded), so that each request expires
/// with the count moved. It keeps [`crate::record::UNDER_WAY_MAX`] from
/// filling with publishes nobody can finish. The engine takes another
/// for its tests and the rigs' (`Agent::with_age_max`).
pub const AGE_MAX: Duration = Duration::from_secs(2 * 60 * 60);

/// The margin past a publish's expiry for which the agent keeps its
/// hold while the daemon does not answer: the channel's own wait
/// ([`ASK_LIMIT`], 40 s; the lead's Q8).
pub const HOLD_MARGIN: Duration = ASK_LIMIT;

/// The most the agent lets pass, on the clock that does not step,
/// between the time it reads before it records a publish asked and its
/// check just before the send of the request (C1 of #149's next look;
/// Codex's P2 there). The record's `held_until` counts it, with the
/// channel's wait ([`ASK_LIMIT`]), the expiry and [`HOLD_MARGIN`].
///
/// What is left of the margin depends on when skyzfsd reads the request
/// (nits 3 and 4 of #149's look at 6ec5909; D1 of the review of #189):
///
/// - Where skyzfsd reads the request whole within
///   [`skyzfs_control::IO_LIMIT`] of the check, it is accepted, if at
///   all, within `ASK_LIMIT` of the check, and it expires at least
///   [`HOLD_MARGIN`] before the hold ends, plus what the save left of the
///   slack.
/// - Where the channel is busy, the read waits in skyzfsd's queue.
///   skyzfsd drops a request whose client has hung up by the time it is
///   read whole, and counts it in `control_hung_up` (F1(a), #166;
///   skyzfsd's control module, "A client that hung up"), so the read
///   falls within the client's wait. But the handler may then take up to
///   [`skyzfs_control::ANSWER_LIMIT`] (30 s), and the uploader accepts
///   when it takes the ask, after the client may have given up. The
///   expiry then falls at least `HOLD_MARGIN - ANSWER_LIMIT` (10 s)
///   before the hold ends, plus what the save left of the slack.
/// - Not bounded: a stop of the agent between the check and its client's
///   deadline (a few instructions: the client reads its deadline before
///   it connects, so the connect and the write are inside it), or while
///   its connection waits in skyzfsd's queue (a stopped client does not
///   hang up, so F1(a) does not drop its request).
///
/// Where the save of the record, or a stop of the process, took longer
/// than the slack, nothing is sent: the next round finds no request
/// (`unknown`) and asks anew, with a fresh time, and a person is told
/// ([`Report::NotSent`]).
pub const ASKING_SLACK: Duration = Duration::from_secs(10);

/// What the agent sees of the pool, for one publish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolSeen {
    /// The pool's `load_guid` now.
    pub load_guid: u64,
    /// Whether the pool's layout and state allow a publish (the plan,
    /// §6, "The premise").
    pub premise: bool,
    /// Each member's `@t`, by name, or `None` where `pool@t` does not
    /// exist.
    pub snapshot: Option<Vec<Member>>,
    /// Where the agent's hold is on the members' `@t`: it is held only
    /// where [`Held::All`], and released wherever not [`Held::No`].
    pub hold: Held,
}

/// What the agent sees of the daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DaemonSeen {
    /// Its channel did not answer.
    Away,
    /// It answered `cuts`, and of the publish: the refusal of the last
    /// request where it was refused, else `progress`.
    Here {
        /// Its count of cuts.
        cuts: CutsReply,
        /// What it said of the publish.
        answer: Reply,
    },
}

/// What `look` saw of `snap/<t>`, against the publish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapSeen {
    /// No `snap/<t>`.
    Absent,
    /// `snap/<t>` names this commit and records this publish.
    Ours([u8; 32]),
    /// `snap/<t>` records another publish.
    NotOurs,
    /// `snap/<t>` has no row that can be read.
    Unreadable,
}

/// Everything the planner reads besides the publish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    /// The pool.
    pub pool: PoolSeen,
    /// The daemon.
    pub daemon: DaemonSeen,
    /// `snap/<t>`, where it was looked at since the last action.
    pub snap: Option<SnapSeen>,
    /// The wall clock, in ms since 1970.
    pub now_ms: u64,
    /// When this publish was last helped by a sync.
    pub assisted_ms: Option<u64>,
    /// The syncs run for the request under way since it was accepted, in
    /// this process (none after a restart: the conservative reading, as a
    /// restart is rare and gives at most [`ASSIST_QUICK`] syncs more).
    pub assists: u32,
    /// Whether the publish is older than its bound ([`too_old`]).
    pub too_old: bool,
    /// Whether the daemon has answered a withdraw of this publish's
    /// request with an answer that says nothing pends (`withdrawn`,
    /// `unknown`, `expired`), in this process and since a request of it
    /// was last asked.
    pub withdrawn: bool,
    /// The pause that paces the syncs ([`ASSIST_AFTER`] but in the rigs'
    /// test hooks).
    pub assist_after: Duration,
}

/// The one thing to do next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Take `pool@t` (`zfs snapshot -r`), with the count read anew, and
    /// adopt it.
    Take,
    /// Read `pool@t`, which the agent's take left unrecorded, and record
    /// it taken where it is one whole take of the pool with its members
    /// as read before the take in this process; otherwise (and always
    /// after a restart, with no such reading) destroy it and take under
    /// another name, or give the publish up where the destroy fails.
    Adopt,
    /// Place the hold on `pool@t`.
    Hold,
    /// Record the publish held: the hold, the members and `load_guid` are
    /// verified.
    Held,
    /// Ask the daemon with the recorded count.
    Ask,
    /// Read a count anew after the hold is verified, and ask with it.
    AskAnew,
    /// Record the request's end as the publish's last stall
    /// ([`STALLS_ABANDONED`]), at [`Phase::Held`], and ask nothing.
    Stalled,
    /// Withdraw the request that pends.
    Withdraw,
    /// Look `snap/<t>` up.
    Look,
    /// A sync task of the agent's own, then `zpool sync`, so that a
    /// group is written and a cut counted, even on an idle pool.
    Assist,
    /// Nothing now: see again later.
    Wait,
    /// Release the hold.
    Release,
    /// Record the publish done: `snap/<t>` names this commit; with a
    /// report where the snapshot was not whole when it was seen.
    Done {
        /// The commit `snap/<t>` names.
        commit: [u8; 32],
        /// What a person is told.
        report: Option<Report>,
    },
    /// Remove the publish from the record, and its manifest.
    Forget,
    /// Give the publish up, keeping `pool@t` where it is.
    Abandon(Why),
    /// Stop the publish and report: something the agent cannot settle.
    Stop(Stop),
}

/// Why a publish was stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// The daemon refused the request in a way that says the agent asked
    /// wrongly, or object storage failed a look.
    Refused(Code),
    /// The daemon said `done`, and `look` did not see this publish's
    /// `snap/<t>` with the commit `done` named. The hold and the record
    /// are kept, past the age bound too (the lead's L6 on #144), and the
    /// stop is recorded ([`Person::Stopped`]): only a person ends the
    /// entry, with `recover` ([module docs](self), "A person's part").
    DoneNotSeen,
}

/// What the agent tells a person while it goes on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    /// `snap/<t>` is this publish's, and `pool@t` or a member's `@t` is
    /// gone: the publish was made before a rewind, or after one through a
    /// gap in rule (R), and only opening its cut tells which.
    SnapshotGone,
    /// The publish was asked anew this many times in a row with no cut
    /// counted ([`stalls`]).
    NoProgress(u32),
    /// A publish too old, or stalled [`STALLS_ABANDONED`] times, given up
    /// where the daemon refused it with this code ([`report`]).
    Refused(Code),
    /// A publish older than its bound ([`AGE_MAX`]) whose hold is kept
    /// while the daemon does not answer (L5 of #144's review): nothing
    /// gives it up until the daemon answers (S6 of #144's third look).
    HeldAway,
    /// The publish was given up after [`CHECKS_FAILED_MAX`] takes in a
    /// row that were not one whole take of the pool or not as read
    /// before them ([`crate::record::Why::NotWhole`]): the datasets that
    /// broke the last, those that lack its `@t` or have one of another
    /// group, or differ from the reading before it (D1 of #153's review).
    /// Empty in two ways (N11 of #153's review): where the give-up is
    /// made by a process that did not judge the last take, which cannot
    /// know them (D2 of #153's next look): the take destroyed before a
    /// stop, or, after a stop between the last failed check's record and
    /// its destroy, found whole by the next process with no reading from
    /// before it and destroyed there without a count (N3 of #157's
    /// review); and
    /// where the last take's members differ from the reading before it
    /// only in their count, every member the same as a dataset read and
    /// every dataset read a member's GUID, which needs two datasets of
    /// one GUID and which ZFS does not make.
    NotWhole(Vec<String>),
    /// The pool's datasets could not be read for the manifest, before a
    /// take or after it: the read's error, which names the command, and
    /// the dataset and property where a value could not be read (the
    /// lead's ruling on M2.6c-5). The publish is not given up for it: it
    /// is read again at a later round, until the publish is too old. One
    /// report for each error that differs, in a process.
    Unreadable(String),
    /// A name published, or given up, not retired at this round:
    /// `retire` refused or not answered, a `look` before the destroy of a
    /// name a person gave up not answered, or the members' `@t` not read
    /// or not destroyed. Tried again at each round with no limit; told
    /// once in a process, and again when the reason changes (the lead's
    /// ruling ?1 on M2.7b-2).
    NotRetired(String),
    /// A name given up with no member GUIDs recorded: its local snapshot,
    /// if any, is not destroyed, and the name is forgotten at the bound
    /// of `--abandoned-keep-s` (the ruling ?4). Told once in a process.
    NoGuids,
    /// A request not sent: this many ms passed, on the clock that does
    /// not step, between the time its `asking` record counts from and the
    /// moment it would have been sent, more than [`ASKING_SLACK`] (the
    /// record's save, or a stop of the process, was slow). The publish
    /// stays recorded asked and is asked anew at a later round, with a
    /// fresh time. This says that the agent's own saves, not the daemon,
    /// held the publish back (S10 of #149's look at 6ec5909). Where every
    /// save is that slow, a skip counts a stall only where no cut was
    /// counted since its count ([`stalls`]): on a pool where no cut is
    /// counted the publish ends [`Why::NoProgress`], and on one where cuts
    /// are counted it ends [`Why::TooOld`] after [`AGE_MAX`], with no
    /// `no-progress` report (N1 of the review of #189).
    ///
    /// Told at each skip, as the engine's `tell` tells a report: once in
    /// a process for each value, so that a skip whose time is the same to
    /// the ms as an earlier one's is not told again. At most one a round
    /// for each publish, until it ends (N2 there; n1 of the review of
    /// #191).
    NotSent(u64),
}

/// When a publish accepted at `asked_ms` with `expiry` stops being held
/// while the daemon does not answer.
pub fn held_until(asked_ms: u64, expiry: Duration) -> u64 {
    let ms = |d: Duration| u64::try_from(d.as_millis()).unwrap_or(u64::MAX);
    asked_ms
        .saturating_add(ms(expiry))
        .saturating_add(ms(HOLD_MARGIN))
}

/// What a `look` answer says of `snap/<t>` against what was taken, or
/// `None` where it is not an answer of `look` (a refusal).
pub fn snap_seen(reply: &Reply, taken: &Taken) -> Option<SnapSeen> {
    match reply {
        Reply::Absent => Some(SnapSeen::Absent),
        Reply::Snap(row) => Some(
            if row.manifest_len == taken.manifest_len
                && row.manifest_hash == taken.manifest_hash
                && row.group >= taken.group
            {
                SnapSeen::Ours(row.commit)
            } else {
                SnapSeen::NotOurs
            },
        ),
        Reply::Unreadable(_) => Some(SnapSeen::Unreadable),
        _ => None,
    }
}

/// The next action for `publish` ([module docs](self)).
pub fn plan(publish: &Publish, seen: &Seen) -> Action {
    let pool = &seen.pool;
    // A give-up recorded and not yet told is told, whatever else holds:
    // its hold was released before it was recorded (version 3).
    if let Phase::Abandoning { why, .. } = &publish.phase {
        return Action::Abandon(*why);
    }
    match (publish.person, &publish.phase) {
        (_, Phase::Done { .. }) | (None, _) => {}
        (Some(Person::Stopped), _) => return Action::Stop(Stop::DoneNotSeen),
        (Some(Person::GiveUp), _) => return given_up(publish, seen),
    }
    match &publish.phase {
        Phase::Intent => match (&pool.snapshot, &seen.daemon) {
            (None, _) if seen.too_old => Action::Abandon(Why::TooOld),
            (None, DaemonSeen::Away) => Action::Wait,
            (None, DaemonSeen::Here { .. }) if !pool.premise => Action::Abandon(Why::Premise),
            (None, DaemonSeen::Here { .. }) => Action::Take,
            (Some(_), _) if seen.too_old => give_up(pool, Why::TooOld),
            (Some(_), _) => Action::Adopt,
        },
        Phase::Taken(taken) => {
            if let Some(why) = broken(pool, taken) {
                return give_up(pool, why);
            }
            if seen.too_old {
                return give_up(pool, Why::TooOld);
            }
            if pool.hold != Held::All {
                return Action::Hold;
            }
            if pool.load_guid == publish.count.load_guid {
                return Action::Held;
            }
            match seen.daemon {
                DaemonSeen::Away => Action::Wait,
                DaemonSeen::Here { .. } => Action::AskAnew,
            }
        }
        Phase::Held(taken) => onward(publish, taken, None, seen),
        Phase::Asked {
            taken,
            asked_ms,
            held_until_ms,
        } => onward(publish, taken, Some((*asked_ms, *held_until_ms)), seen),
        Phase::Done { .. } if pool.hold != Held::No => Action::Release,
        Phase::Done { .. } => Action::Forget,
        Phase::Abandoning { why, .. } => Action::Abandon(*why),
    }
}

/// A publish a person gave up ([module docs](self), "A person's part"):
/// a request that may pend withdrawn, `snap/t` looked up, the hold
/// released, the name given up.
///
/// A daemon that answers that it cannot say (`ended`, `no-answer`,
/// `no-upload`) is read as one away, as the age bound reads it, until a
/// withdraw of this agent's own has been answered: skyzfsd answers
/// `progress` `refused no-answer` when its uploader is in a long step, and
/// a request of the publish may still land (B1 of #149's review). A code
/// this agent does not know is read so too: a later daemon of the same
/// greeting may mean by it that the request was taken (F3(a) and F7 of
/// #195's review), as [`ends`] reads it at the age bound.
fn given_up(publish: &Publish, seen: &Seen) -> Action {
    let pool = &seen.pool;
    let silent = match &seen.daemon {
        DaemonSeen::Away => true,
        DaemonSeen::Here { answer, .. } => {
            !seen.withdrawn
                && matches!(
                    answer,
                    Reply::Refused(
                        Code::Ended | Code::NoAnswer | Code::NoUpload | Code::Unrecognized,
                        _
                    )
                )
        }
    };
    let answer = match (&publish.phase, &seen.daemon) {
        (Phase::Asked { held_until_ms, .. }, _) if silent && seen.now_ms < *held_until_ms => {
            return Action::Wait
        }
        (Phase::Intent | Phase::Taken(_), _) | (_, DaemonSeen::Away) => {
            return give_up(pool, Why::Person)
        }
        (_, DaemonSeen::Here { answer, .. }) => answer,
    };
    let may_pend = matches!(
        answer,
        Reply::Pending | Reply::Accepted | Reply::Refused(Code::Asked, _)
    );
    if may_pend && !seen.withdrawn {
        return Action::Withdraw;
    }
    match seen.snap {
        None => Action::Look,
        Some(SnapSeen::Ours(commit)) => Action::Done {
            commit,
            report: None,
        },
        Some(SnapSeen::Absent | SnapSeen::NotOurs | SnapSeen::Unreadable) => {
            give_up(pool, Why::Person)
        }
    }
}

/// Why the snapshot can no longer be published, if it cannot.
fn broken(pool: &PoolSeen, taken: &Taken) -> Option<Why> {
    let Some(members) = &pool.snapshot else {
        return Some(Why::Destroyed);
    };
    if !same_snapshot(members, taken) {
        return Some(Why::Replaced);
    }
    if !pool.premise {
        return Some(Why::Premise);
    }
    None
}

/// Whether `members` are the snapshot that was taken: the same snapshot
/// GUIDs, in any order and under any names (a dataset renamed since
/// keeps its `@t`; S3 of #142's review). A GUID is random and 64 bits,
/// and names one `@t`.
pub fn same_snapshot(members: &[Member], taken: &Taken) -> bool {
    let guids = |members: &[Member]| {
        let mut guids: Vec<u64> = members.iter().map(|m| m.snapshot_guid).collect();
        guids.sort_unstable();
        guids
    };
    guids(members) == guids(&taken.members)
}

/// The stalls of `publish` once it is asked anew with `count`: one more
/// where it was asked (accepted) and the daemon's count is where it was
/// (the same attachment and state, no cut counted since), none where a
/// cut was counted or the count is of another attachment or state, and
/// as they were where it was not asked. A reboot (a new attachment and
/// state) or a rewind resets them (the conservative reading; the lead's
/// words were "with no cut taken"). A take-over does not: a new daemon
/// on the same attachment and state that answers `unknown` with the
/// count where it was asked is a stall, so a daemon that dies before
/// each cut gives a publish up after eight take-overs, in as little time
/// as they take, and not only after eight expiries (F2 of #144's
/// review).
pub fn stalls(publish: &Publish, count: &Count) -> u32 {
    match publish.phase {
        Phase::Asked { .. } if same_place(count, &publish.count) => {
            publish.stalls.saturating_add(1)
        }
        Phase::Asked { .. } => 0,
        _ => publish.stalls,
    }
}

/// Whether two counts are at one place: the same attachment, state and
/// number of cuts (`load_guid` aside).
fn same_place(a: &Count, b: &Count) -> bool {
    a.attachment == b.attachment && a.state == b.state && a.after == b.after
}

/// The report due for a publish with `stalls`: from the third on. A
/// report is not recorded, so the engine makes it once in a process, and
/// a restart makes it again (at least once, not exactly once).
pub fn stalls_report(stalls: u32) -> Option<Report> {
    (stalls >= STALLS_REPORTED).then_some(Report::NoProgress(stalls))
}

/// Whether a publish begun at `begun_ms` is older than `age_max` at
/// `now_ms`. A time begun later than now (the clock stepped back) is an
/// age of none: the bound comes later, not sooner.
pub fn too_old(begun_ms: u64, now_ms: u64, age_max: Duration) -> bool {
    let age_max = u64::try_from(age_max.as_millis()).unwrap_or(u64::MAX);
    now_ms.saturating_sub(begun_ms) >= age_max
}

/// Give the publish up for `why`, the hold released first: on every
/// member that has it, where only some have (TL-F1 of #147's review).
fn give_up(pool: &PoolSeen, why: Why) -> Action {
    if pool.hold != Held::No {
        Action::Release
    } else {
        Action::Abandon(why)
    }
}

/// Whether a publish pending since `asked_ms`, last helped at
/// `assisted_ms`, is due a `zpool sync` at `now_ms`. [`ASSIST_AFTER`]
/// below is `assist_after` ([`Seen::assist_after`]), and the pause no
/// longer than it.
///
/// With no qualifying cut: from [`ASSIST_AFTER`] after `asked_ms`, each
/// [`ASSIST_PAUSE`] after the last while fewer than [`ASSIST_QUICK`] were
/// run for the request (`assists`), each [`ASSIST_AFTER`] after the last
/// from then on. With one (`carried`): a cut that
/// carries the request is on its way, so a sync helps only where that cut
/// was abandoned (the daemon's `cuts` cannot say): once [`ASSIST_AFTER`]
/// has passed since the last sync, and since twice [`ASSIST_AFTER`]
/// after `asked_ms`. It cannot spin: a sync is due at most once per
/// [`ASSIST_AFTER`] here (and per [`ASSIST_PAUSE`] without such a cut),
/// since the engine records each in [`Seen::assisted_ms`] before it plans
/// again (a time recorded later than `now_ms` counts as none), and the
/// request ends, at the latest at its expiry, after which
/// the publish is looked up and asked anew (and a sync may be due again).
fn assist_due(
    carried: bool,
    asked_ms: u64,
    assisted_ms: Option<u64>,
    assists: u32,
    now_ms: u64,
    assist_after: Duration,
) -> bool {
    let ms = |d: Duration| u64::try_from(d.as_millis()).unwrap_or(u64::MAX);
    // A sync recorded later than now (the clock stepped back) counts as
    // none, so that it does not stop every sync until the clock passes
    // it (S11 of #142's review).
    let assisted_ms = assisted_ms.filter(|&last| last <= now_ms);
    let after = |at: u64, d: Duration| now_ms >= at.saturating_add(ms(d));
    if carried {
        let from = asked_ms.saturating_add(ms(assist_after));
        let from = assisted_ms.map_or(from, |last| last.max(from));
        after(from, assist_after)
    } else {
        let pause = if assists < ASSIST_QUICK {
            ASSIST_PAUSE.min(assist_after)
        } else {
            assist_after
        };
        after(asked_ms, assist_after) && assisted_ms.is_none_or(|last| after(last, pause))
    }
}

/// Whether the daemon's newest cut carries the request: of its state,
/// counted after its count, of the snapshot's group or later, and opened
/// as itself.
fn qualifies(cuts: &CutsReply, count: &Count, taken: &Taken) -> bool {
    cuts.attachment == count.attachment
        && cuts.state == Some(count.state)
        && cuts.count > count.after
        && cuts
            .newest
            .is_some_and(|(group, itself)| itself && group >= taken.group)
}

/// Whether a refusal of `progress` or `withdraw` says that no request of
/// the publish pends: the uploader ended it (`rewound`, `state`,
/// `attachment`, `taken`, `stopped`), or the daemon did not run what it
/// was asked (`name`, `manifest`, `expiry`, `version`, `malformed`,
/// `peer`, `store`): a daemon that cannot read this agent's requests
/// accepted none of them.
///
/// `stopped` is the uploader's answer for good: it ends every publish
/// pending when it stops (the lease lost, a transaction fenced, a cut
/// kept committed), takes no step after, and refuses every `publish`
/// after it until skyzfsd restarts, without keeping it (N6 of #144's
/// fourth look; the lead's decision for M2.6c). `progress`, `withdraw`
/// and `look` go on answering: `progress` of a name whose `publish` was
/// so refused answers what the uploader kept of the name, `unknown`
/// where it kept nothing, or the outcome of an earlier publish of the
/// name (S9 of #146's review; S12 of its next look). A publish is given
/// up on it whatever its age (the lead's ruling on #146): waiting would
/// only hold `pool@t` for up to [`AGE_MAX`], and the next publish covers
/// a restart.
///
/// Not `asked` (one pends), `busy`, or the daemon's silence (`ended`,
/// `no-answer`, `no-upload`). skyzfsd gives `busy` only to a `publish`
/// it did not accept; here it can only be an ask's answer kept for a
/// round, and the next round reads `progress` (S7 of the fourth look).
///
/// `range` and `disk` answer only `read`, and `pinned` only `retire`:
/// each says a daemon this agent does not understand, as `other` and
/// `malformed` do, and ends the
/// request. A code this agent does not know (`Unrecognized`, protocol
/// 4's tolerance rule) can come from a later daemon of the same
/// greeting, and the agent cannot tell what it means of the request: it
/// is read as the daemon's silence, so that a publish past its bound
/// keeps its hold until the request's own expiry (`held_until`) and is
/// released only then (F3 of #195's review, the lead's ruling (a)).
fn ends(code: Code) -> bool {
    match code {
        Code::Rewound
        | Code::Stopped
        | Code::State
        | Code::Attachment
        | Code::Taken
        | Code::Name
        | Code::Manifest
        | Code::Expiry
        | Code::Version
        | Code::Malformed
        | Code::Peer
        | Code::Store
        | Code::Other
        | Code::Pinned
        | Code::Range
        | Code::Disk
        | Code::Proof
        | Code::Challenge
        | Code::Moved => true,
        Code::Asked
        | Code::Busy
        | Code::Ended
        | Code::NoAnswer
        | Code::NoUpload
        | Code::Unrecognized => false,
    }
}

/// What a person is told where `action`, planned from `seen`, gives up a
/// publish too old, or stalled [`STALLS_ABANDONED`] times, on a refusal
/// that ends its request ([`Report::Refused`], the lead's L7 on #144),
/// or any publish on `refused stopped` (the lead's ruling on #146): the
/// release, and the give-up after it. And where a publish too old waits,
/// held, for a daemon that does not answer ([`Report::HeldAway`]). The
/// engine makes it before it acts, once a process (as every report: at
/// least once).
pub fn report(publish: &Publish, seen: &Seen, action: &Action) -> Option<Report> {
    let under_way = matches!(publish.phase, Phase::Held(_) | Phase::Asked { .. });
    let ended = publish.stalls >= STALLS_ABANDONED || seen.too_old;
    let gives_up = matches!(action, Action::Release | Action::Abandon(_));
    match &seen.daemon {
        DaemonSeen::Here {
            answer: Reply::Refused(code, _),
            ..
        } if under_way && (ended || *code == Code::Stopped) && gives_up && ends(*code) => {
            Some(Report::Refused(*code))
        }
        DaemonSeen::Away
            if under_way
                && seen.too_old
                && seen.pool.hold != Held::No
                && *action == Action::Wait =>
        {
            Some(Report::HeldAway)
        }
        _ => None,
    }
}

/// Held or asked: `asked` is when it was accepted and how long it is
/// held, once it was.
fn onward(publish: &Publish, taken: &Taken, asked: Option<(u64, u64)>, seen: &Seen) -> Action {
    let pool = &seen.pool;
    let away = || match asked {
        Some((_, until)) if seen.now_ms >= until && pool.hold != Held::No => Action::Release,
        _ => Action::Wait,
    };
    let (cuts, answer) = match &seen.daemon {
        DaemonSeen::Away => return away(),
        DaemonSeen::Here { cuts, answer } => (cuts, answer),
    };
    let broken = broken(pool, taken);
    let moved = pool.load_guid != publish.count.load_guid;
    let report = match broken {
        Some(Why::Destroyed | Why::Replaced) => Some(Report::SnapshotGone),
        _ => None,
    };
    let done = |commit: [u8; 32]| Action::Done {
        commit,
        report: report.clone(),
    };
    // `done` must name the commit `look` sees; otherwise a person looks.
    let said_done = |commit: &[u8; 32]| match seen.snap {
        None => Action::Look,
        Some(SnapSeen::Ours(at)) if at == *commit => done(at),
        Some(_) => Action::Stop(Stop::DoneNotSeen),
    };
    let look = |then: &dyn Fn() -> Action| match seen.snap {
        None => Action::Look,
        Some(SnapSeen::Ours(commit)) => done(commit),
        Some(SnapSeen::NotOurs | SnapSeen::Unreadable) => give_up(pool, Why::NameTaken),
        Some(SnapSeen::Absent) => then(),
    };
    // A request accepted ended with no cut counted since its count.
    let stalled = asked.is_some()
        && cuts.attachment == publish.count.attachment
        && cuts.state == Some(publish.count.state)
        && cuts.count == publish.count.after;
    // Ask again: the snapshot whole and held, with a count read anew.
    let anew = |rewound: bool| {
        if let Some(why) = broken {
            let why = match why {
                Why::Destroyed if rewound => Why::Rewound,
                why => why,
            };
            return give_up(pool, why);
        }
        if stalled && publish.stalls.saturating_add(1) >= STALLS_ABANDONED {
            return Action::Stalled;
        }
        if pool.hold != Held::All {
            return Action::Hold;
        }
        Action::AskAnew
    };
    let ended = if publish.stalls >= STALLS_ABANDONED {
        Some(Why::NoProgress)
    } else if seen.too_old {
        Some(Why::TooOld)
    } else {
        None
    };
    if let Some(why) = ended {
        // The bound never lets the hold go while a request may still
        // pend (the lead's L5 on #144, after N1 of its next look): the
        // publish is given up only once the daemon has answered a
        // withdraw and `look` has not found it published.
        let ended = || give_up(pool, broken.unwrap_or(why));
        return match answer {
            Reply::Done(commit) => said_done(commit),
            // The daemon ended the request itself, or never ran it (the
            // lead's L7 on #144, after N4 of its third look): nothing
            // pends, and the code is reported ([`report`]).
            Reply::Refused(Code::Rewound, _) => look(&|| match broken {
                Some(Why::Destroyed) => give_up(pool, Why::Rewound),
                _ => ended(),
            }),
            Reply::Refused(code, _) if ends(*code) => look(&ended),
            Reply::Pending | Reply::Absent | Reply::Refused(Code::Asked, _) => Action::Withdraw,
            Reply::Withdrawn | Reply::Unknown | Reply::Expired if seen.withdrawn => look(&ended),
            Reply::Withdrawn | Reply::Unknown | Reply::Expired => Action::Withdraw,
            _ => away(),
        };
    }
    match answer {
        Reply::Pending => {
            if pool.hold != Held::All || broken.is_some() || moved {
                return Action::Withdraw;
            }
            let Some((asked_ms, _)) = asked else {
                // Accepted before the agent stopped, and not recorded.
                return Action::Ask;
            };
            let carried = qualifies(cuts, &publish.count, taken);
            if assist_due(
                carried,
                asked_ms,
                seen.assisted_ms,
                seen.assists,
                seen.now_ms,
                seen.assist_after,
            ) {
                Action::Assist
            } else {
                Action::Wait
            }
        }
        Reply::Done(commit) => said_done(commit),
        Reply::Expired | Reply::Withdrawn => look(&|| anew(false)),
        Reply::Unknown => match asked {
            None if pool.hold == Held::All && broken.is_none() && !moved => Action::Ask,
            _ if broken.is_some() => look(&|| anew(false)),
            _ => anew(false),
        },
        Reply::Refused(code, _) => match code {
            Code::Attachment | Code::State | Code::Taken => look(&|| anew(false)),
            Code::Rewound if broken.is_some() => look(&|| anew(true)),
            Code::Rewound => anew(true),
            Code::Busy => Action::Wait,
            Code::Asked => Action::Withdraw,
            // The uploader has stopped for good and takes no step in this
            // run of skyzfsd: looked up, then given up and reported, the
            // hold released (the lead's ruling on #146). The next
            // publish covers a restart. Where the answer was to this
            // publish's own `publish`, the engine keeps it for the round
            // after the release (N8 of #146's review).
            Code::Stopped => look(&|| give_up(pool, broken.unwrap_or(Why::Stopped))),
            Code::Ended | Code::NoAnswer | Code::NoUpload => away(),
            Code::Name
            | Code::Manifest
            | Code::Expiry
            | Code::Version
            | Code::Malformed
            | Code::Peer
            | Code::Store
            // `retire`'s refusals, `read`'s two, and a code this agent
            // does not know: no answer about a publish, so the daemon is
            // not one this agent understands. The stop releases nothing;
            // past the bound an unknown code is silence (see `ends`).
            | Code::Other
            | Code::Pinned
            | Code::Range
            | Code::Disk
            | Code::Proof
            | Code::Challenge
            | Code::Moved
            | Code::Unrecognized => Action::Stop(Stop::Refused(*code)),
        },
        // Not an answer about a publish: the daemon is not one this agent
        // understands. Seen again later.
        Reply::Cuts(_)
        | Reply::Accepted
        | Reply::Absent
        | Reply::Snap(_)
        | Reply::Unreadable(_)
        | Reply::Retired
        | Reply::Gone
        | Reply::Data(_)
        | Reply::Volume(_)
        | Reply::Scrub(_)
        | Reply::Challenge(_) => Action::Wait,
    }
}

#[cfg(test)]
mod tests;
