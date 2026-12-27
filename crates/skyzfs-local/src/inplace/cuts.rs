//! The count of cuts (design §5.2; work package M2.1): the mark of an
//! applied uberblock write, and the cut at the barrier of the first
//! flush received after it.
//!
//! # The rule, as the store keeps it
//!
//! - **An uberblock write** is a write that carries, in an uberblock
//!   slot of one of the four labels of a vdev on the whole volume, the
//!   uberblock magic and a group above zero
//!   ([`skyzfs_uberblock::Labels::uberblocks_in`],
//!   [`skyzfs_uberblock::Uberblock::counts`]), in a slot whose label
//!   checksum holds ([`skyzfs_uberblock::Uberblock::verified`], work
//!   package M2.1c): what ZFS takes for an uberblock. Without the
//!   checksum, bytes in a ring that carry the magic and a high group but
//!   that ZFS would pass over would mark, the cut after them would take
//!   their group, which errs high, and in the view they would be the
//!   greatest and the cut's own state, so the cut would say it opens as
//!   itself: a publish could take that group. The store looks for one
//!   when it receives a write, and only in a write that reaches a ring;
//!   the cost is one SHA-256 of each slot size tried, 1 to 8 KiB, for
//!   each uberblock found. A valid uberblock that something other than
//!   ZFS writes, such as a label restored with `dd`, is beyond the
//!   check: it marks as ZFS's own does.
//! - **It marks once the store has applied it**: when its direct write
//!   has returned whole and the store has taken that result, which is
//!   before the store's completion is handed out and so before the
//!   daemon acknowledges it. A write that fails marks nothing (the
//!   volume fails with it). A write that holds several uberblocks (a
//!   ring written whole) is taken slot by slot, in their order on the
//!   volume.
//! - **A repeat marks nothing and changes no mark**: an uberblock whose
//!   group and root block pointer equal those of the mark, those of a
//!   cut a flush carries to its barrier, or those of the newest cut
//!   ([`skyzfs_uberblock::is_repeat`]). The newest cut is there for
//!   multihost: a multihost write that still carries the group before
//!   can be applied after the group's own uberblock writes, and compared
//!   with the write before it alone it would move the mark back (design
//!   §5.2, "What counts as a repeat", from this package's finding). The
//!   carried cut is there because a flush takes the mark when it is
//!   received and counts the cut at its barrier: ZFS issues a group's
//!   four label writes at once, and one of them can be applied between
//!   a stray flush's receipt and its barrier. Compared with the mark and
//!   the newest cut alone it would mark the same state again, and the
//!   next flush would cut it twice (the review of this package, and
//!   Codex's).
//! - **The mark is taken by the first flush received after it**, which
//!   then carries a cut, and the mark is gone. A flush received while
//!   the uberblock write was still being written carries none: it was
//!   received before the write was applied. Two uberblocks applied with
//!   no flush received between them leave one mark, the later one's.
//! - **The cut happens at that flush's barrier**: when the store
//!   executes the flush, which it does only once every write received
//!   before it has ended and before anything received after it begins
//!   (§5.1, the in-place store's order; the defects `FLUSH_PASSES_WRITES`
//!   and `OVERLAP_UNORDERED` show those clauses tested). There the
//!   count of cuts goes up by one and the cut takes its number, with
//!   the mark's group beside it. A flush that never reaches its barrier
//!   (the volume failed first) counts no cut.
//! - **Each cut says whether it opens as itself** (work package M2.1b;
//!   design §5.2, "Whether a cut opens as itself"): whether an import
//!   of the volume as it is at the cut's instant, with no rewind, would
//!   open the state of the uberblock that marks it. The rule keeps the
//!   four rings in view, each whole KiB a position
//!   ([`skyzfs_uberblock::View`]): the store's start reads them before
//!   the first request (`InPlace::read_rings`, 4 × 128 KiB), and every
//!   write and write-zeroes the store applies to them after changes the
//!   view as it changed the volume. A discard changes nothing, as the
//!   store keeps a discarded block's content. At the cut, the answer is
//!   yes when every position is known and every uberblock of the
//!   greatest rank in view carries the mark's state, the rank being the
//!   order an import chooses by (`vdev_uberblock_compare`: the group,
//!   then the time, then the multihost sequence;
//!   [`skyzfs_uberblock::Rank`]). States are compared, not uberblocks: a
//!   multihost write carries the cut's own group and root with a later
//!   time, and ranks above the uberblock that marks the cut, yet an
//!   import of it opens the cut's state (the lead's reading, M2.1b).
//!   Likewise the first group of a rewind import by `-F` has the
//!   abandoned best's group, another root and a later time, and is
//!   chosen at once. Otherwise the cut opens only with a
//!   rewind to its group, which a later abandoned history above it
//!   shows: after a rewind import, the abandoned groups stay in the
//!   rings until the new ones are written over them.
//! - **A cut may follow a rewind** (work package M2.6a; the plan's §0,
//!   rule (R)): the store keeps [`Cuts::rewound`], the number of the
//!   newest cut whose group is not above the highest group the store has
//!   seen since its start, in any other state: in the rings its start
//!   read, or in an uberblock applied since. Or it keeps the count the
//!   store started with, if that is higher. After `zpool import -F` the
//!   first group of the new history has the abandoned best's number,
//!   another root, and opens as itself at once (above). After `-T` the
//!   new history's groups are below the abandoned ones until they pass
//!   them. Either way a publish asked before the rewind could be carried
//!   by a cut of a history without its snapshot, and the uploader
//!   refuses a publish asked below the mark (`rewound`).
//!
//!   The comparison is with the highest group, not with the cut before
//!   (M2.6a's first form, the defect [`Mutants::REWIND_BY_PREVIOUS`]).
//!   A cut whose group errs low (a stale write, below) is marked, but
//!   then the first group of a later `-F` is above that low cut: compared
//!   with it alone, the new history would pass for new (found by the
//!   crash matrix of M2.6b; the lead's decision on #140). Its cost: after
//!   `-T`, each new cut up to the abandoned top's group moves the mark,
//!   so a publish asked in that window is refused and asked anew each
//!   time. The cuts below that group do not open as themselves while the
//!   abandoned top is in the rings, so they could carry no publish
//!   anyway; the cut at that group overwrites it and is as the first of
//!   a `-F`. An uberblock whose group
//!   errs high, above the pool's own groups (as only another writer
//!   could put in a ring), raises the top, which only delays publishes
//!   and never lets one through.
//!
//!   A stated limit (N3 of the review of #140; the lead's D-d): (R)
//!   over-marks a pool made anew on a volume the same daemon serves.
//!   `zpool create` writes the rings with uberblocks of group 0, so the
//!   new pool's groups start low, while the top in memory is still the
//!   old pool's. Every cut is marked, and every publish refused
//!   `rewound`, until the new pool's groups pass the old top or the
//!   daemon restarts (the top is read again from the rings). It only
//!   delays.
//!
//!   The readings are conservative, where the design is silent: a group
//!   that errs low counts as a rewind, and the count at the start counts
//!   as one, as the mark is in memory and a take-over cannot know what
//!   the instance before saw (the lead's answer to the plan's Q1, in
//!   place of a mark in the cut state). The top is in memory too, read
//!   again from the rings at each start.
//!
//!   A rewind by `-T` whose groups pass the abandoned top with no flush
//!   reaching its barrier between makes a cut above every group seen. The
//!   store notes a rewind when its first uberblock is written
//!   ([`CutRule::begins_a_rewind`]), so the next cut counted is marked,
//!   and fires the trigger that makes it whole (M4.2), whatever its
//!   group. A start that finds a rewind begun and not cut goes on so
//!   (`InPlace::check_rewind_at_start`).
//!
//! - **The pool can go back to the history a rewind abandoned.** The
//!   uberblocks of that history stay in the rings until the new one
//!   writes over them, and a plain import takes the highest: the
//!   abandoned top, group *T*, however many cuts the new history has
//!   made since. It then writes a group above *T* and every group seen, so
//!   the comparison with the top alone takes it for the pool going on.
//!   `zpool import -T` to a lower group of that history does the same
//!   below the top, inside the run of cuts that (R) marks already.
//!
//!   While the newest cut follows a rewind (*a fall*), a state whose
//!   group is above the newest cut's *and* above an uberblock of an
//!   abandoned group between the two may be such a return
//!   ([`CutRule::returns`]): a pool that opens at a group writes only
//!   groups above it. (It writes its first uberblock soon after: this
//!   takes an import that goes back to group *X* to write one by *X*+2,
//!   as the recorded pools do, 39 after `-T 37`. That is above the
//!   newest cut's group, and so not seen here, where that cut is of *X*+1.
//!   The wait of two groups before ZFS trims what a group freed does not
//!   make this safe: blocks that only an abandoned history has are free
//!   in the new one from its first group, and can be trimmed at once.
//!   What does is that the cut of *X*+1, where *X* is of an abandoned
//!   history, passed over *X* and so is whole: it holds every block as
//!   content, with no hole from before it. Where *X*+1 followed *X* in
//!   one history, what it freed is not trimmed before *X*+3. The case
//!   left is the rewind of one group, below.) The
//!   abandoned groups are those in the rings, and the top seen when the
//!   newest cut was counted, whose place in this volume's rings may be
//!   written over while the node's log device, which has labels too,
//!   still holds it. Such a cut moves the mark and fires the trigger that
//!   makes it whole (M4.2), and the store acts before it writes the
//!   uberblock, as for any rewind ([`CutRule::begins_a_rewind`]).
//!
//!   It cannot be told from the new history passing over that group's
//!   number with nothing written, as ZFS does while a pool is idle
//!   (2.4.1 commits such groups and writes no uberblock for them). The
//!   price is one whole cut and one mark more for each abandoned group
//!   passed over so, at most as many as the rings hold, and none once
//!   the pool is past the top.
//!
//!   The cut state, which holds the newest cut, can be lost in a fall (a
//!   reboot). A state begun anew cannot tell a return from the pool going
//!   on after its last commit, so the store clears no region of the
//!   intent map until it lets go a cut out of the fall
//!   ([`CutRule::falls`]): one counted with nothing abandoned above it,
//!   whose flush has ended, so that no power cut brings the abandoned
//!   top back as the highest. A start that takes the state up in a fall
//!   sees that in the rings, and makes the next cut whole and marks it
//!   (`InPlace::check_rewind_at_start`).
//!
//!   What the groups' numbers do not show. Each of these is seen by what
//!   the import reads (`imports.rs`, design §5.2, "An import that goes back
//!   is known by what it reads"), and does what a rewind does; with the
//!   check planted off (`no-import-check`) each is missed:
//!   - **A return whose group is the one after the newest cut's**: an
//!     import that finds the abandoned top at that group, cannot open
//!     it, and goes back past the newest cut of the new history to
//!     write that group again. It takes the newest groups of the new
//!     history to be damaged too. `-T` with a group and `-FX` can go
//!     any way back, and so can `-F` alone: OpenZFS 2.4.1
//!     (`spa_load_best`) holds the uberblock it has just tried against
//!     two groups below the first, and not the next one, so where the
//!     rings skip groups it can load one well below, from before a trim.
//!     The new history writes that group too, at each step of every
//!     fall, and nothing in the uberblock tells the two apart.
//!   - **A rewind of one group, and the import back.** `-T` to the group
//!     before the newest cut's, *N*, writes *N*+1, above every group
//!     seen. An import back to *N* before the pool has written another
//!     group then writes *N*+2. With a trim between of blocks that only
//!     *N* reaches, object storage would keep, or get, holes that the
//!     pool needs; and a publish of a snapshot taken in *N*, asked before
//!     the rewind with no hold and not yet carried, could be carried by
//!     the cut of *N*+1, which lacks it
//!     (`a_rewind_of_one_group_is_missed_with_no_check_of_the_imports`
//!     in `skyzfs-upload/tests/rewind.rs`). By the source of OpenZFS
//!     2.4.1 the trim can come there: a plain `zpool export` writes a
//!     group, `zpool export -F` does not make it write one
//!     (`spa_export_common`, `hardforce`), and autotrim goes on over the
//!     groups of an idle pool, which write no uberblock. That is analysis;
//!     the publish rig has the course.
//!   - **A return to a group that only the log device's labels hold**,
//!     after a restart: the start reads this volume's rings alone. It
//!     takes a new history that wrote over that group's slot here, so 32
//!     groups or a multiple below it, and has not reached it yet.
//!   - **A rewind to a checkpoint.** `zpool import
//!     --rewind-to-checkpoint` writes the checkpointed uberblock as the
//!     group after the last (OpenZFS 2.4.1, `spa_ld_checkpoint_rewind`:
//!     `checkpoint.ub_txg = spa->spa_uberblock.ub_txg + 1`), above every
//!     group before it. The uberblock says so itself, in its checkpoint
//!     field. The agent guards it besides: its premise refuses a pool with
//!     a checkpoint, and every check reads that again (M2.6b; the lead's
//!     decision D1 on #140).
//!
//! - **No cut is made while the pool goes back.** From the read that
//!   shows an import going back to the next state's first uberblock a flush
//!   leaves the mark (`imports.rs`): the import may have written over
//!   blocks that only the mark's group used. A publish that waits then is
//!   refused `rewound` at that uberblock's own cut, or ends at its own
//!   deadline where none comes.
//!
//! Each rule has a defect among [`Mutants`] and a test that fails with
//! it (`tests/cuts.rs`). The recorded pools of M2.T1 hold the parser,
//! the count and the answer against a reference
//! (`tests/recorded.rs`).
//!
//! A test build can watch the rule's moments ([`Seen`],
//! `InPlace::watch`, with the `test-hooks` feature): every write applied,
//! every flush's barrier, and every cut counted, each as it happens on
//! the thread that drives the store. The daemon's request log writes
//! them down (`skyzfsd serve --request-log`).
//!
//! # Limits of this package
//!
//! - **The count is in memory.** It starts at 0 with each store, so a
//!   take-over counts from 0 again, and an uberblock write the kernel
//!   hands the next instance again counts as new. The mapped state of
//!   M2.2 is to keep the count and the mark.
//! - **A cut's group can err low.** Two uberblocks applied with no flush
//!   between them that are not repeats leave the later one's mark. A
//!   stale write the repeat does not catch (a multihost copy two groups
//!   behind, or the first after a start, with no newest cut in memory)
//!   makes a cut whose group is lower than the one the volume holds: the
//!   volume is still a complete pool, and the group only delays a
//!   publish. Rule (R) marks such a cut, so the publishes asked before
//!   it are refused and asked anew.
//! - **It could err high in one case: a cut made during an import** (the
//!   review's read of the amended §5.2, in the implementation notes
//!   under M2, "The read of these rules"). Where the import goes back no
//!   such cut is made since `imports.rs`; where it goes on, nothing that
//!   the mark's group needs is written over. A mark left from before the
//!   import, an uberblock applied with no flush received after it, is
//!   taken by the first flush the import sends, before the import's own
//!   first uberblock. After a rewind import, writes of the import may by
//!   then have overwritten blocks that group needs, and the volume at
//!   the cut's instant is not a pool at it. The cut is counted before
//!   the import returns, and so before an agent can read the count that
//!   it publishes after; that a writable import syncs a group before it
//!   returns is the review's reading of OpenZFS, which the recorded
//!   pools of M2.T1 are to confirm. In this package the mark is in
//!   memory, so it outlives an import only where one daemon served the
//!   pool before the import and through it. Outside an import a cut's
//!   group is that of an uberblock the store applied before the cut's
//!   flush was received, so at the cut's instant that uberblock is in
//!   the volume with every block of its group (§5.2's first reason), and
//!   nothing it reaches has been overwritten (its second).
//! - **That argument has a premise: the volume holds the whole pool**,
//!   as the one data device the pool was created on (§5.2, the premise
//!   before "Three details"). A volume that joined a pool by `zpool
//!   attach` or `zpool replace`, or a pool with a second data device,
//!   makes cuts whose group is right and whose volume is not a complete
//!   pool at it, and the uberblocks cannot show that. The store counts
//!   such cuts all the same: the agent checks the pool's layout before
//!   it publishes one (M2.6).
//! - **Whether a cut opens as itself errs only toward "no"** (the
//!   conservative readings of M2.1b, where the design is silent). The
//!   view holds only slots whose label checksum holds (M2.1c), and it
//!   follows a slot by all its bytes: a change to part of a held slot,
//!   an uberblock found in a write that holds only part of a slot that
//!   could begin there, or a change to the rest of a slot whose fields
//!   are known not to verify, leaves that position unknown until the
//!   slot is written whole again (the review of #96 and its next look;
//!   ZFS writes a slot as one I/O, so only another writer does that). A
//!   position the start could not read is unknown, and so is one a
//!   write covered only in part; while any is, no cut opens as itself.
//!   Two different states that tie at the greatest rank are taken as a
//!   rewind, though an import opens one of them. And the view says
//!   which state an import chooses, not that the state opens: that
//!   rests on its blocks, which the rings do not show.
//! - **"Itself" is defined on the volume alone, on purpose.** The
//!   product's pool has one more top-level vdev, the node's log device
//!   (design §6.1), and ZFS writes uberblocks to its labels too; the
//!   store sees only the volume's. A restore on another node has only
//!   the volume and imports it without the log device, so the answer is
//!   about an import of the volume alone.
//! - **The view is in memory**, like the count. Each start reads it
//!   again from the rings, so it does not depend on what an instance
//!   before kept.

use std::collections::BTreeMap;

use skyzfs_blk::{Op, RequestId};
use skyzfs_proved::state::NOTE_WORDS;
use skyzfs_uberblock::{
    is_repeat, ByteOrder, Labels, Rank, State, Uberblock, View, RING_SIZE, SLOT_MIN,
};

use super::imports::{Imports, Why};
use super::Mutants;

/// An applied uberblock naming `state` with no place in a ring: a mark
/// taken up from the cut state, or one the conformance harness makes.
fn mark_of(state: State) -> Uberblock {
    Uberblock {
        at: 0,
        label: 0,
        order: ByteOrder::Little,
        state,
        rank: Rank {
            txg: state.txg,
            timestamp: 0,
            seq: 0,
        },
        checkpoint: 0,
        slot: None,
    }
}

/// The rings as an import is judged by them: the view where it knows them
/// all, and otherwise with what requests have read since the start.
fn rings_of<'a>(view: &'a View, read_since: &'a Option<View>) -> &'a View {
    match read_since {
        Some(rings) if !view.is_known() => rings,
        _ => view,
    }
}

/// A cut, as the store counts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cut {
    /// Its number in the count of cuts, from 1.
    pub number: u64,
    /// The transaction group of the uberblock whose mark it took.
    pub group: u64,
    /// Whether it opens as itself (design §5.2): whether an import of
    /// the volume as it is at the cut's instant, with no rewind, would
    /// open the pool state of the uberblock that marks it. One that does
    /// not opens only with a rewind to its group.
    pub itself: bool,
}

/// The store's count of cuts since it began, and the newest cut.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cuts {
    /// The cuts counted since the store began.
    pub count: u64,
    /// The newest cut; `None` before the first.
    pub newest: Option<Cut>,
    /// The number of the newest cut that may follow a rewind: whose
    /// group is not above the highest group the store has seen since its
    /// start in another state, or that may be a return to the history a
    /// rewind abandoned, or that follows an import that went back by what
    /// it read (`imports.rs`), or that is the first since the uberblock of
    /// any of these was written, or the count the store started with if
    /// that is higher; 0 where neither is, so that no request is below
    /// it (work package M2.6a). A publish asked after a lower count is
    /// refused `rewound`.
    pub rewound: u64,
}

/// A moment of the rule, as a watcher is told of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    /// Write `id` has been applied whole: its direct write returned
    /// whole and the store took the result. Every write, whether or not
    /// it carries an uberblock. A write that fails has none.
    Applied(RequestId),
    /// Flush `id` has reached its barrier: every write received before
    /// it has ended, and nothing received after it has begun.
    Barrier(RequestId),
    /// A cut was counted at flush `id`'s barrier, told after that
    /// flush's [`Seen::Barrier`].
    Cut(RequestId, Cut),
}

/// What is told of the rule's moments, on the thread that drives the
/// store. It must not block for long: the store waits for it.
pub type Watcher = Box<dyn FnMut(Seen) + Send>;

/// The watcher, if there is one.
#[derive(Default)]
struct Watching(Option<Watcher>);

impl Watching {
    fn tell(&mut self, seen: Seen) {
        if let Some(watcher) = &mut self.0 {
            watcher(seen);
        }
    }
}

impl std::fmt::Debug for Watching {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() {
            "Watching(Some)"
        } else {
            "Watching(None)"
        })
    }
}

/// What the rule did that the cut state records (`state.rs`), in order:
/// taken by the store before anything the rule saw is completed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Event {
    /// Write `id` marked: the state of its uberblock is the mark.
    Mark(RequestId, State),
    /// A cut at flush `id`'s barrier, marked by that state.
    Cut(RequestId, Cut, State),
    /// Cut number `.0`, just counted, is one the rewind trigger of M4.2
    /// fires at (the store abandons every held cut and marks the open
    /// epoch whole, before the cut's own event freezes it, so that cut
    /// is whole): it follows a
    /// rewind by rule (R) and is the first of its fall (`.1`, true), or
    /// only its group is not above the cut before it, or is that group in
    /// another state, or it may be a return to the history a rewind
    /// abandoned, or a rewind began before it whose groups have passed
    /// the top since (`.1`, false).
    Rewind(u64, bool),
    /// The first uberblock of a state of group `.0` was applied, and an
    /// import went back before it (`imports.rs`), for the reasons `.1`.
    WentBack(u64, Why),
}

/// The highest group the store has seen since its start (rule (R)).
#[derive(Debug, Clone, Copy)]
struct Top {
    txg: u64,
    /// Its state, where only one state of that group was seen; `None`
    /// where two were (the first group of a rewind by `-F` beside the
    /// abandoned best).
    state: Option<State>,
}

/// What a write or a write-zeroes that reaches a ring changes there,
/// from its receipt until it is applied or ends.
#[derive(Debug)]
struct Change {
    offset: u64,
    len: u64,
    /// The uberblocks it carries; none for a write-zeroes.
    found: Vec<Uberblock>,
}

/// The rule's state: see the [module documentation](self).
#[derive(Debug)]
pub(crate) struct CutRule {
    labels: Labels,
    mutants: Mutants,
    /// What the writes and write-zeroes received and not yet ended
    /// change in the rings, by request.
    changes: BTreeMap<RequestId, Change>,
    /// The uberblocks in the rings, as the start read them and the
    /// writes applied since changed them.
    view: View,
    /// The rings with what requests read of them since the start added to
    /// the view: what an import is judged by where the view does not know
    /// them all (`imports.rs`, "The rings that the start did not read").
    /// `None` until a request has read a part of one then.
    read_since: Option<View>,
    /// The reads of a ring received while the rings were not all known,
    /// by request, each with its offset: with no write to a ring under way,
    /// and none received since.
    ring_reads: BTreeMap<RequestId, u64>,
    /// The mark: the latest uberblock applied that was not a repeat,
    /// with no flush received since.
    mark: Option<Uberblock>,
    /// The newest cut's uberblock, which a repeat may equal.
    newest: Option<State>,
    /// The uberblock applied last, a repeat included: only for the
    /// defect [`Mutants::STALE_MOVES_MARK`], whose repeat compares with
    /// it alone.
    previous: Option<State>,
    /// Flushes received after a mark, by request: each carries a cut,
    /// counted at its barrier.
    carrying: BTreeMap<RequestId, Uberblock>,
    /// The highest group seen since the start, in the rings the start
    /// read or an uberblock applied: what rule (R) compares a cut with.
    top: Option<Top>,
    /// Whether the newest cut follows a rewind by rule (R): the rewind
    /// trigger fires at the first cut of a fall, not at each cut below
    /// the top (M4.2).
    falling: bool,
    /// The top's group when the newest cut was counted, where it is above
    /// that cut's: the pool can be imported back to it
    /// ([`CutRule::returns`]).
    abandoned: Option<u64>,
    /// The newest cut counted from which the pool could be imported back
    /// to a history a rewind abandoned ([`CutRule::falls`]); 0 where none
    /// was.
    fallen: u64,
    /// The store began a write that begins a rewind
    /// ([`CutRule::begins_a_rewind`]), or an instance before it did, and no
    /// cut has been counted since: the next one is marked as a rewind's
    /// and fires the trigger, whatever its own mark is by then.
    rewinding: bool,
    /// The imports, told by what they read (`imports.rs`).
    pub(crate) imports: Imports,
    cuts: Cuts,
    watching: Watching,
    /// What the cut state is to record, not yet taken.
    events: Vec<Event>,
}

impl CutRule {
    /// The rule for a volume of `size` bytes, whose vdev is the whole
    /// volume. What its rings hold is not known until the start has
    /// read them ([`CutRule::read_at_start`]).
    pub(crate) fn new(size: u64, mutants: Mutants) -> Self {
        let labels = Labels::for_size(size);
        let view = if mutants.has(Mutants::RINGS_UNREAD) {
            // The defect: the rings are taken to hold nothing.
            View::empty(labels)
        } else {
            View::unknown(labels)
        };
        Self {
            labels,
            mutants,
            changes: BTreeMap::new(),
            view,
            read_since: None,
            ring_reads: BTreeMap::new(),
            mark: None,
            newest: None,
            previous: None,
            carrying: BTreeMap::new(),
            top: None,
            falling: false,
            abandoned: None,
            fallen: 0,
            rewinding: false,
            imports: Imports::default(),
            cuts: Cuts::default(),
            watching: Watching::default(),
            events: Vec::new(),
        }
    }

    /// Take up what the cut state recorded of an instance before this
    /// one: the count, the newest cut's state and whether it opens as
    /// itself, and the mark. The count it starts with is taken as a
    /// rewind's ([`Cuts::rewound`]): what the instance before saw is not
    /// kept.
    pub(crate) fn restore(
        &mut self,
        count: u64,
        newest: Option<(State, bool)>,
        mark: Option<State>,
    ) {
        self.cuts.count = count;
        if !self.mutants.has(Mutants::REWIND_START_FORGOTTEN) {
            self.cuts.rewound = count;
        }
        self.cuts.newest = newest.map(|(state, itself)| Cut {
            number: count,
            group: state.txg,
            itself,
        });
        self.newest = newest.map(|(state, _)| state);
        self.mark = mark.map(mark_of);
    }

    /// The start took up what the cut state recorded
    /// ([`CutRule::restore`]), on a device that it took over or not. Go on
    /// with the imports' note, `kept` where one was taken up
    /// (`imports.rs`). `mark` is the mark the cut state had, which is of
    /// the last state written also where the device it was applied to is
    /// gone.
    pub(crate) fn begin_imports(
        &mut self,
        kept: Option<[u64; NOTE_WORDS]>,
        taken_over: bool,
        mark: Option<State>,
    ) {
        self.imports.begin(kept, taken_over, mark.or(self.newest));
    }

    /// As if an uberblock write naming `state` had been applied whole,
    /// with no place in a ring: the conformance harness's marks, which
    /// must not write into the blocks the suite reads (`harness.rs`).
    #[cfg(test)]
    pub(crate) fn applied_state(&mut self, id: RequestId, state: State) {
        self.saw(state);
        if self.marks(&state) {
            self.mark = Some(mark_of(state));
            self.events.push(Event::Mark(id, state));
            self.imports.written(state, false);
        }
        self.previous = Some(state);
    }

    /// What the cut state is to record, in order.
    pub(crate) fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    /// Tell `watcher` of the rule's moments from now on.
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn watch(&mut self, watcher: Watcher) {
        self.watching = Watching(Some(watcher));
    }

    /// The count, and the newest cut.
    pub(crate) fn cuts(&self) -> Cuts {
        self.cuts
    }

    /// Where the rings lie, and how long each is: what the start reads.
    pub(crate) fn rings(&self) -> Vec<(u64, u64)> {
        self.labels
            .rings()
            .map(|ring| (ring.start, RING_SIZE))
            .collect()
    }

    /// The start read `data` at `offset`: a ring as the volume holds it
    /// before the first request.
    pub(crate) fn read_at_start(&mut self, offset: u64, data: &[u8]) {
        if !self.mutants.has(Mutants::RINGS_UNREAD) {
            let found = self.found(offset, data);
            self.view.changed(offset, data.len() as u64, &found);
            for uberblock in found {
                if uberblock.verified() && uberblock.counts() {
                    self.saw(uberblock.state);
                }
            }
        }
    }

    /// The uberblocks in `data` at `offset`, verified or not: the view
    /// holds those ZFS would take for one ([`Uberblock::verified`]) and
    /// follows the others' places ([`View::changed`]), and only the
    /// verified mark.
    fn found(&self, offset: u64, data: &[u8]) -> Vec<Uberblock> {
        let mut found = self.labels.uberblocks_in(offset, data);
        if self.mutants.has(Mutants::CHECKSUM_UNCHECKED) {
            // The defect: each is taken for an uberblock, as if a slot of
            // the smallest size verified.
            for uberblock in &mut found {
                uberblock.slot.get_or_insert(SLOT_MIN);
            }
        }
        found
    }

    /// The store has received request `id`, in the order it receives
    /// them.
    pub(crate) fn received(&mut self, id: RequestId, op: &Op) {
        match op {
            Op::Read { offset, buf } => {
                let len = buf.len() as u64;
                let rings = rings_of(&self.view, &self.read_since);
                self.imports.read(&self.labels, rings, *offset, len);
                if !rings.is_known()
                    && self.imports.on()
                    && self.changes.is_empty()
                    && self.labels.reaches_a_ring(*offset, len)
                {
                    self.ring_reads.insert(id, *offset);
                }
            }
            Op::Write { offset, data } => {
                self.imports.write(&self.labels, *offset, data.len() as u64);
            }
            Op::WriteZeroes { offset, len } => self.imports.write(&self.labels, *offset, *len),
            Op::Flush | Op::Discard { .. } => {}
        }
        let (offset, len, found) = match op {
            Op::Write { offset, data } => {
                if !self.labels.reaches_a_ring(*offset, data.len() as u64) {
                    return;
                }
                let found = self.found(*offset, data);
                if self.mutants.has(Mutants::MARK_BEFORE_WHOLE) {
                    // The defect: the cut state records the mark as the
                    // write is received, before it is whole.
                    for uberblock in found.iter().filter(|u| u.verified() && u.counts()) {
                        self.events.push(Event::Mark(id, uberblock.state));
                    }
                }
                (*offset, data.len() as u64, found)
            }
            Op::WriteZeroes { offset, len } => {
                if !self.labels.reaches_a_ring(*offset, *len) {
                    return;
                }
                (*offset, *len, Vec::new())
            }
            Op::Flush => {
                let keeps = |mark: &mut Uberblock| !self.imports.keeps_the_mark(&mark.state);
                let Some(uberblock) = self.mark.take_if(keeps) else {
                    return;
                };
                if self.mutants.has(Mutants::CUT_AT_RECEIPT) {
                    // The defect: counted as the flush is received, not
                    // at its barrier.
                    return self.count(id, uberblock);
                }
                self.carrying.insert(id, uberblock);
                return;
            }
            _ => return,
        };
        if !self.imports.learns_over_writes() {
            // What they read may be from before this write.
            self.ring_reads.clear();
        }
        let change = Change { offset, len, found };
        if self.mutants.has(Mutants::MARK_AT_RECEIPT) {
            // The defect: marked as received, not as applied.
            return self.apply(id, change);
        }
        self.changes.insert(id, change);
    }

    /// Write `id` has been applied whole.
    pub(crate) fn applied(&mut self, id: RequestId) {
        self.watching.tell(Seen::Applied(id));
        if let Some(change) = self.changes.remove(&id) {
            self.apply(id, change);
        }
    }

    /// Write-zeroes `id` has been applied whole.
    pub(crate) fn zeroed(&mut self, id: RequestId) {
        if let Some(change) = self.changes.remove(&id) {
            self.apply(id, change);
        }
    }

    /// Flush `id` has reached its barrier.
    pub(crate) fn barrier(&mut self, id: RequestId) {
        self.watching.tell(Seen::Barrier(id));
        if let Some(uberblock) = self.carrying.remove(&id) {
            self.count(id, uberblock);
        }
    }

    /// Read `id` returned `data`: where it is of a ring that the start did
    /// not read, the imports are judged by it.
    pub(crate) fn has_read(&mut self, id: RequestId, data: &[u8]) {
        let Some(offset) = self.ring_reads.remove(&id) else {
            return;
        };
        if self.imports.learns_no_ring() {
            return;
        }
        let found = self.found(offset, data);
        self.read_since
            .get_or_insert_with(|| self.view.clone())
            .changed(offset, data.len() as u64, &found);
    }

    /// The rings as an import is judged by them now.
    #[cfg(test)]
    pub(crate) fn rings_by_reads(&self) -> &View {
        rings_of(&self.view, &self.read_since)
    }

    /// Request `id` has ended, however: what it carried and did not use
    /// is forgotten.
    pub(crate) fn ended(&mut self, id: RequestId) {
        self.ring_reads.remove(&id);
        self.changes.remove(&id);
        self.carrying.remove(&id);
    }

    fn apply(&mut self, id: RequestId, change: Change) {
        // By the rings as they are before the write.
        let went_back: Vec<Why> = change
            .found
            .iter()
            .map(|uberblock| {
                let rings = rings_of(&self.view, &self.read_since);
                self.imports.why(rings, uberblock)
            })
            .collect();
        self.view.changed(change.offset, change.len, &change.found);
        if let Some(rings) = &mut self.read_since {
            rings.changed(change.offset, change.len, &change.found);
        }
        for (uberblock, why) in change.found.into_iter().zip(went_back) {
            if !uberblock.verified() {
                continue;
            }
            if !uberblock.counts() && !self.mutants.has(Mutants::GROUP_ZERO_COUNTED) {
                continue;
            }
            let state = uberblock.state;
            self.saw(state);
            if self.marks(&state) {
                self.mark = Some(uberblock);
                if !self.mutants.has(Mutants::MARK_BEFORE_WHOLE) {
                    self.events.push(Event::Mark(id, state));
                }
                if why.any() && self.rewinding {
                    self.events.push(Event::WentBack(state.txg, why));
                }
                self.imports.written(state, why.any() && !self.rewinding);
            }
            self.previous = Some(state);
        }
    }

    /// An uberblock naming `state` is in the rings at the start, or has
    /// been applied: the top rises to it, or learns of a second state of
    /// its group.
    fn saw(&mut self, state: State) {
        match &mut self.top {
            Some(top) if state.txg < top.txg => {}
            Some(top) if state.txg == top.txg => {
                if top.state != Some(state) {
                    top.state = None;
                }
            }
            _ => {
                self.top = Some(Top {
                    txg: state.txg,
                    state: Some(state),
                });
            }
        }
    }

    /// Whether a cut marked by `state` may follow a rewind (rule (R)):
    /// whether its group is below the top, or the top's group in another
    /// state.
    fn follows_a_rewind(&self, state: &State) -> bool {
        self.top.is_some_and(|top| {
            state.txg < top.txg || (state.txg == top.txg && top.state != Some(*state))
        })
    }

    /// The start's rewind check (M4.2), once the rings are read: whether
    /// the newest cut the start took up follows a rewind (its group below
    /// the top, or the top's group in another state). No mark held makes
    /// it safe not to fire: after the first group of an import by `-F`
    /// is applied to every label and not cut, the top and the mark are
    /// that group's new state, as after any uberblock applied and not
    /// cut. The fall the newest cut is in is the one the next cut is
    /// compared with. Where the newest cut follows a rewind the store marks
    /// the next one whole at the start, so whether that may be a return
    /// ([`CutRule::returns`]) is not asked.
    pub(crate) fn start_follows_a_rewind(&mut self) -> bool {
        let Some(newest) = self.newest else {
            return false;
        };
        let follows = self.follows_a_rewind(&newest);
        self.falling = follows;
        follows
    }

    /// Whether cut `number`, durable on the image, leaves a way back to
    /// the history a rewind abandoned: whether it, or a cut after it, was
    /// counted in a fall with that history's highest above it, or with
    /// another state of its own group still chosen in the rings. What
    /// this instance commits meanwhile, a state begun anew could not tell
    /// from that history's.
    ///
    /// It is asked of the cut let go and not of the newest: a cut is
    /// counted at its flush's barrier, and until that flush has ended a
    /// power cut can lose the uberblock that writes over the abandoned
    /// top. A cut let go was uploaded, which begins only once its flush
    /// has ended.
    pub(crate) fn falls(&self, number: u64) -> bool {
        number <= self.fallen
    }

    /// Whether `state`, above the newest cut's group, may be of the
    /// history that a rewind abandoned: whether an abandoned group, one
    /// in the rings or the top the newest cut was counted under, lies
    /// between the two.
    fn returns(&self, state: &State) -> bool {
        let (Some(top), Some(newest)) = (self.abandoned, self.newest) else {
            return false;
        };
        if self.mutants.has(Mutants::RETURN_UNSEEN) {
            return false;
        }
        let between = |txg: u64| newest.txg < txg && txg < state.txg;
        let in_the_rings = || {
            // A place not known may hold any group.
            (!self.view.is_known() && between(newest.txg + 1))
                || self.view.uberblocks().any(|held| between(held.state.txg))
        };
        (between(top) && !self.mutants.has(Mutants::RETURN_BY_RINGS_ONLY))
            || (!self.mutants.has(Mutants::RETURN_BY_TOP_ONLY) && in_the_rings())
    }

    /// How a cut marked by `state` would fire the rewind trigger (M4.2),
    /// were it counted now: as the first cut of a fall below the top,
    /// and as one whose group is not above the newest cut's (or is that
    /// group in another state), which a second rewind inside a fall and a
    /// rewind on a pool made anew make, or that may be a return to the
    /// abandoned history ([`CutRule::returns`]).
    fn fires(&self, state: &State) -> (bool, bool) {
        let first_of_fall = self.follows_a_rewind(state) && !self.falling;
        let below_newest = self.newest.is_some_and(|newest| {
            state.txg < newest.txg || (state.txg == newest.txg && *state != newest)
        });
        (first_of_fall, below_newest || self.returns(state))
    }

    /// Whether write `id`, received and not yet applied, carries an
    /// uberblock that would mark a cut the rewind trigger fires at, or the
    /// first of a state that an import went back for (`imports.rs`): once
    /// it is on the disk, the pool there is the rewound one, whether a
    /// flush ever cuts it or not. A repeat (a multihost write that still
    /// carries the group before) does not.
    pub(crate) fn begins_a_rewind(&self, id: RequestId) -> bool {
        let rings = rings_of(&self.view, &self.read_since);
        self.changes.get(&id).is_some_and(|change| {
            change.found.iter().any(|uberblock| {
                let fires = self.fires(&uberblock.state);
                uberblock.verified()
                    && uberblock.counts()
                    && (fires.0 || fires.1 || self.imports.why(rings, uberblock).any())
                    && self.marks(&uberblock.state)
            })
        })
    }

    /// The store begins a write that begins a rewind: until the next cut
    /// is counted, which fires the trigger, [`CutRule::rewinding`] says
    /// so.
    pub(crate) fn rewind_begins(&mut self) {
        self.rewinding = true;
    }

    /// Whether a rewind has begun and its first cut is not counted yet.
    pub(crate) fn rewinding(&self) -> bool {
        self.rewinding
    }

    /// Whether `mark`, an uberblock an instance before this one applied
    /// and did not cut, may begin a rewind, once the rings are read: where
    /// the trigger would fire at a cut of it now; and where the state has
    /// made no cut to compare it with, always, since after `-F` the rings
    /// hold that group's new state alone, as after any other uberblock.
    pub(crate) fn mark_may_begin_a_rewind(&self, mark: &State) -> bool {
        let (first_of_fall, inside_or_after) = self.fires(mark);
        first_of_fall || inside_or_after || self.newest.is_none()
    }

    /// Whether an applied uberblock naming `state` marks: whether it is
    /// not a repeat.
    fn marks(&self, state: &State) -> bool {
        if self.mutants.has(Mutants::REPEAT_COUNTED) {
            return true;
        }
        if self.mutants.has(Mutants::STALE_MOVES_MARK) {
            return !is_repeat(self.previous.as_ref(), None, state);
        }
        let mark = self.mark.map(|uberblock| uberblock.state);
        if self.mutants.has(Mutants::REPEAT_BY_GROUP) {
            let same = |other: Option<State>| other.is_some_and(|o| o.txg == state.txg);
            let carried = self
                .carrying
                .values()
                .any(|carried| carried.state.txg == state.txg);
            return !(same(mark) || same(self.newest) || carried);
        }
        let carried = !self.mutants.has(Mutants::REPEAT_WHILE_CARRIED)
            && self
                .carrying
                .values()
                .any(|carried| is_repeat(Some(&carried.state), None, state));
        !carried && !is_repeat(mark.as_ref(), self.newest.as_ref(), state)
    }

    fn count(&mut self, id: RequestId, uberblock: Uberblock) {
        let state = uberblock.state;
        let rewinding = std::mem::take(&mut self.rewinding);
        // The rewind trigger (M4.2), against the cut before this one.
        let returns = self.returns(&state);
        let (first_of_fall, inside_or_after) = self.fires(&state);
        self.newest = Some(state);
        self.cuts.count += 1;
        let by_group = self.mutants.has(Mutants::ORDER_BY_GROUP);
        let mut chosen = self.view.chosen(&state, by_group);
        if self.mutants.has(Mutants::ITSELF_BY_RANK) {
            // The defect: uberblocks compared, not states.
            chosen = chosen
                && self
                    .view
                    .uberblocks()
                    .all(|other| other.rank <= uberblock.rank);
        }
        let cut = Cut {
            number: self.cuts.count,
            group: state.txg,
            itself: chosen,
        };
        let follows = self.follows_a_rewind(&state);
        let rewound = if self.mutants.has(Mutants::REWIND_BY_PREVIOUS) {
            // The defect: compared with the cut before it alone.
            self.cuts
                .newest
                .is_some_and(|before| cut.group <= before.group)
        } else {
            // Also where the pool's groups have passed the top since the
            // rewind began, with no flush between.
            follows || rewinding || (returns && !self.mutants.has(Mutants::RETURN_UNMARKED))
        };
        if rewound && !self.mutants.has(Mutants::REWIND_UNSEEN) {
            self.cuts.rewound = cut.number;
        }
        self.cuts.newest = Some(cut);
        // The trigger fires once at each rewind, and where one began since
        // the cut before (`rewinding`), also if the pool's groups have
        // passed the top with no flush between. Its event comes before
        // the cut's, so the store acts on it before the cut's freeze
        // stores the cut as the newest.
        if first_of_fall || inside_or_after || rewinding {
            self.events.push(Event::Rewind(cut.number, first_of_fall));
        }
        self.events.push(Event::Cut(id, cut, state));
        self.falling = follows;
        self.abandoned = self.top.map(|top| top.txg).filter(|&top| state.txg < top);
        if self.abandoned.is_some() || (follows && !chosen) {
            self.fallen = cut.number;
        }
        self.watching.tell(Seen::Cut(id, cut));
    }
}
