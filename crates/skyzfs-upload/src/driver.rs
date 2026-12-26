//! The upload driver: a state machine over the cut being uploaded, the
//! store ([`Local`]) and object storage ([`Remote`]), stepped by its
//! caller.
//!
//! A cut goes through these stages, a step each, with as many steps of
//! reading as it has slices:
//!
//! 1. **Check**: head's row and head, against the cut ([`judge`]). The
//!    row names the cut: let it go. A mismatch: abandon every held cut.
//!    Else the upload begins.
//! 2. **Read**: a slice of the cut's blocks at its instant, written into
//!    the engine (an all-zero block as a zero extent), and the segments
//!    sealed so far PUT.
//! 3. **Sync**, where a block was read from a copy: the copies file is
//!    synced before the commit, and a sync that fails abandons the cut.
//! 4. **Commit**: head and the row swapped together, the row's swap
//!    expecting the row as the check read it; then the cut let go.
//!
//! A step that fails on object storage leaves the stage as it was, so
//! that the step made again goes on: a read's writes stay in the engine,
//! and a commit is made again only once the row and head have been read
//! again. A row that then names the cut says that the commit had landed;
//! a row or head that moved gives the cut up for a new check. A cut that
//! goes before its commit (abandoned at the bound, or its read or its
//! sync failed) drops its writes, and the cut that took its map is
//! checked and uploaded next. A cut that goes after its commit has
//! landed and before it is let go is named in the intent map as the
//! committed cut instead, so that the cut that took its map goes up as a
//! delta onto it (or whole, where the cut named was whole: its heir took
//! a whole cut's map).
//!
//! A cut committed that the store cannot let go stops the driver, for
//! good: the intent map's pages could not be written, the volume has
//! failed, and the cut stays held as the one being uploaded. The store
//! would offer it again and the check find it committed again, and only
//! the cut being uploaded can be let go, so no later cut can leave from
//! this instance (F2 of the review of M2.4b-1). A failure of the volume
//! that leaves the release alone stops nothing: design §5.2 has the
//! instance that saw it still upload a cut whose flush had completed.
//! Whether that instance stays up for it is M2.5's.
//!
//! A death at any point leaves the cut held, with head and the row as
//! they were or as the commit made them: the next instance's check finds
//! which.
//!
//! **Publishes** ([`crate::publish`], M2.5) are steps of their own: a
//! publish asked is first looked up in object storage, then made, in a
//! transaction of its own, on the first cut committed that carries it,
//! and looked up again after a transaction that failed. [`Driver::step`]
//! takes a publish's step before the cut's; [`Driver::step_publish`] and
//! [`Driver::step_cut`] take one or the other, so that the uploader can
//! wait after a publish that fails without holding the cuts up (F3 of
//! #122's review). A publish that fails on object storage stays pending,
//! and the step's error is the caller's, as a cut's is.
//!
//! Each cut committed is handed to the publishes
//! ([`Publishing::committed`]) before it is let go, with its commit: the
//! hash the commit returned, or, for a cut found committed (at its check,
//! or by reading the row and head again after a commit that failed),
//! head as read, **where the row names head as the cut's commit**. The
//! row moves with head only when this uploader moves them: another writer
//! can move head and leave the row (an operator's write, `Engine::rollback`
//! to a snapshot), and head is then not the cut's commit. Such a cut is
//! let go as committed, as before, and no publish goes on it
//! ([`Figures::not_offered`]); the next cut's check finds the mismatch.
//! The row names the commit it landed with (version 2), so a commit of
//! another writer is told apart whatever its group: one made by
//! `Engine::set_group`, or a rollback to a snapshot of another cut with
//! the same group (groups begin again after `zpool import -T`). This is
//! F1 of #122's review, and its scenarios n1 and n2 are the tests. A row
//! of version 1, written before, names no commit: a cut found committed
//! under it hands on no commit, and no publish goes on it.
//!
//! **A `cache` volume** (M3.1c) holds a cut of its present blocks only,
//! committed onto head: that is the volume only where head's absent
//! blocks are the base's, the commit its present map names. Each check
//! first finds whether head descends from that base exactly
//! ([`crate::check::descent`]): head is the base, or head is the
//! commit of the cut the map records as pending, with the base as its
//! parent, and then the base is advanced to head before anything else.
//! Anything else stops uploads and eviction for this instance, with the
//! reason ([`Step::NoDescent`], [`Doing::NoDescent`]); the operator's way
//! out is `skyzfsd rebase` (M3.8 Q8), with the volume stopped and its
//! pool exported, after which the first whole cut goes up onto the head
//! approved under the narrow rule of [`crate::check::judge`]. Around
//! each head swap the map records the change and
//! syncs it, in this order: the cut as pending, the swap, the base
//! advanced to the commit, and only then the cut let go. A death
//! anywhere in it leaves the next check able to tell: before the swap
//! head is the base; after it, head is the pending cut's commit. A
//! change the map cannot record has failed the volume, and stops the
//! driver ([`Step::BaseNotSynced`]). Whether eviction may go on is told
//! to the store at each check ([`Local::allow_eviction`]). Whether a
//! check is to come is told too ([`Local::check_pending`]): true at the
//! first step that can run one, false once the driver rests for good
//! ([`Doing::Stopped`], [`Doing::NoDescent`], or the uploader's lease
//! lost, [`Driver::no_check_to_come`]), so that the store holds no write
//! over the bound for a check that will not come (M3.8, step 5, the
//! lead's ruling on #257's review).
//!
//! **The start check** (M3.8, the lead's ruling). Eviction is not
//! allowed at a start until a check allows it, and a cut's check comes
//! only with a cut: a `cache` volume restarted with no cut held (its
//! pool exported, or read only) would never allow it, while its fills,
//! which are not checked, grow its image. So where the driver's step
//! finds no cut held and has judged nothing since it began, it judges
//! head once against the base the present map records
//! ([`Local::base_recorded`]), with the rules of a cut's check: head
//! the base allows eviction; head the pending cut's commit onto the base
//! advances the base to it, then allows eviction (or stops,
//! [`Step::BaseNotSynced`], where the advance cannot be recorded);
//! anything else stops uploads and eviction ([`Step::NoDescent`]), with
//! no cut named. A check that cannot reach object storage fails as a
//! step does, and is made again at the next step. Once judged, by this
//! check or a cut's, it is not made again: a later head is judged at
//! the next cut's check, as before (M3.1c's Q3, "a restart judges
//! again at its next cut"). A build with the feature `test-hooks` can
//! skip it (`Driver::skip_start_check`, `skyzfsd serve --plant
//! no-start-check`), for testing's rigs that count on the state before
//! it.
//!
//! **Whose swap it was** (S1 and S2 of #207's review, the lead's
//! ruling). A copy of the volume's directory started elsewhere holds the
//! same cuts, so it records the same cut as pending and can swap its own
//! commit in. Two things tell this instance's swap from that one:
//!
//! - **A token.** Each upload of a `cache` volume draws 16 random bytes
//!   once, records them with the pending cut, and writes them into the
//!   row of its swap (row version 3). A row names this instance's swap
//!   only where its token is the pending cut's: at the check
//!   ([`crate::check::descent`]) and on the retry after a failed commit.
//! - **The parent.** A commit's reply says the parent it went onto
//!   ([`crate::remote::Landed`]). The base advances to the commit only
//!   where that parent is the base; otherwise the cut is let go with the
//!   base kept and eviction stopped, as for a cut found named on a head
//!   that does not descend.
//!
//! What is left: a copy that draws the same 16 bytes, which a working
//! random source does not do, but a virtual machine cloned with its
//! memory, before its random source is reseeded, can. A `complete`
//! volume keeps M2's match on the cut's identity, with no token, and
//! this weakness stays open for it.
//!
//! **The bytes of each attempt** (M4.1, `docs/skyzfs-m4-metrics-plan.md`
//! §1). A driver given a meter ([`Driver::with_meter`]) charges the
//! ledger of the cut's attempt once, by the step that ends it, so that
//! the byte buckets agree with the counts of [`Figures`]: committed for
//! [`Step::Uploaded`], [`Step::UploadedNotHeld`], [`Step::Kept`] and
//! [`Step::FoundCommitted`], and for [`Step::BaseNotSynced`] where this
//! attempt's commit had landed; `lost_cut` for [`Step::Lost`],
//! [`Step::GaveUp`], [`Step::BaseNotSynced`] before the swap, and the
//! error of a slice the engine refused (not reached for a cut of the
//! volume), which drops the attempt's writes; abandoned for
//! [`Step::Mismatch`]. A ledger is per attempt: a cut given up is
//! checked anew and charges another. No ledger stays open once the
//! driver stands at its check or rests: every step after which no cut
//! is under way closes it, so its bytes in flight are 0 then. Only
//! [`Step::BaseNotSynced`] counts nothing in [`Figures`] (the stop is in
//! the uploader's state); its bytes go to the bucket of where it
//! stopped.

use std::sync::Arc;

use skynbd_store::{Meter, Outcome};
use skynbd_types::CommitHash;
use skyzfs_blk::{Buf, BLOCK_SIZE, BLOCK_USIZE};
use skyzfs_local::inplace::{BaseChange, PendingCut};

use crate::check::{descent, judge, Descent, Mismatch, Rule, Verdict};
use crate::local::{CacheBase, Local, Released, Uploadable};
use crate::publish::{Known, Publishing, Refusal, Snapshot, Stage as PublishStage};
use crate::remote::{AuthFailure, Observed, Remote, RemoteError};
use crate::row::{Named, Row, Token};

/// The blocks a slice reads, one turn of the queue's thread each: 256 KiB.
/// Provisional, for M2.4c and M2.T4 to measure: the larger, the fewer
/// round trips to the queue's thread and the longer each turn it spends
/// reading.
pub const SLICE_BLOCKS: usize = 64;

/// What a step did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// No cut is being uploaded: none is held whose flush has completed.
    /// The start check that found head descending from the base (and
    /// advanced the base, where head was the pending cut's commit) is
    /// told so too ([module docs](self)).
    Idle,
    /// The row names the cut being uploaded: its commit had landed. It is
    /// let go, and nothing is uploaded.
    FoundCommitted {
        /// The cut.
        number: u64,
    },
    /// The check found what the cut is made against: its upload begins.
    Began {
        /// The cut.
        number: u64,
        /// How it is uploaded.
        rule: Rule,
    },
    /// A slice of the cut was read and written into the engine.
    Read {
        /// The cut.
        number: u64,
        /// The blocks read.
        blocks: u64,
        /// The blocks written as zeros with nothing read: holes of the
        /// image when the cut state began that nothing wrote up to the
        /// cut's instant (M2.4e).
        zeroes: u64,
        /// The blocks written as zeros with nothing read because the cut
        /// holds them as discarded (M4.2).
        discards: u64,
    },
    /// The copies the cut was read from are durable.
    CopiesSynced {
        /// The cut.
        number: u64,
    },
    /// The cut is committed in object storage and let go.
    Uploaded {
        /// The cut.
        number: u64,
        /// How it was uploaded.
        rule: Rule,
        /// Its blocks.
        blocks: u64,
    },
    /// The cut was committed, but it had gone from the store (abandoned
    /// at the bound) before it could be let go. The driver names it in
    /// the intent map as the committed cut ([`Local::name_committed`]).
    UploadedNotHeld {
        /// The cut.
        number: u64,
        /// Whether the map names it now, so that the next check finds the
        /// row to be the base and the next cut goes up as a delta onto it
        /// (whole where that cut holds the whole volume). Where the store
        /// refused, or where a death or a lost header undoes the naming,
        /// the next check finds a row the map does not name: a mismatch,
        /// and one whole upload. Where the map's pages could not be
        /// written, the volume has failed, but the map in memory names
        /// the cut all the same: this instance uploads the next cut onto
        /// it, and stops at that cut's release ([`Step::Kept`]) if the
        /// map still cannot be written.
        named: bool,
    },
    /// The cut is committed, by this driver or found so, but the store
    /// kept it ([`Released::Kept`]): the intent map's pages could not be
    /// written, and the volume has failed. The driver stops, for good
    /// ([`Doing::Stopped`]): every step after this one is
    /// [`Step::Idle`].
    Kept {
        /// The cut.
        number: u64,
    },
    /// A `cache` volume's head does not descend from its base (M3.1c,
    /// [`Descent::None`]): nothing is uploaded and eviction stops, for
    /// the rest of this instance ([`Doing::NoDescent`]).
    NoDescent {
        /// The cut that waits; `None` at the start check, with no cut
        /// held ([module docs](self)).
        number: Option<u64>,
        /// Head, as the check read it.
        head: CommitHash,
        /// The base, as the present map records it.
        base: CommitHash,
        /// The cut the map records as pending onto `base`, if any, with
        /// its token (D1 of #207's review: the reason names what
        /// disagrees).
        pending: Option<PendingCut>,
        /// Head's row, where it names the pending cut with head as its
        /// commit (S-2 of #212's review): its token beside the pending
        /// record's says whether head is another instance's swap of that
        /// cut. `None` where there is no pending cut or the row names
        /// another cut or commit.
        on_head: Option<Named>,
    },
    /// A `cache` volume's present map could not record a change of its
    /// base (M3.1c), and the driver stops for good ([`Doing::Stopped`]).
    /// Either the volume has failed (the header's write or sync failed),
    /// or the store's desk closed while the change was under way: an
    /// orderly stop, where the volume has not failed and `why` says
    /// that it is no longer served (D2 of #207's review). Before the head
    /// swap nothing is committed; after it the cut stays held, and the
    /// next instance's check finds head to be the pending cut's commit.
    BaseNotSynced {
        /// The cut; `None` at the start check, with no cut held.
        number: Option<u64>,
        /// Why.
        why: String,
    },
    /// The row or head did not hold what the held cuts were made
    /// against: every held cut is abandoned, and the next cut holds the
    /// whole volume.
    Mismatch {
        /// Why.
        why: Mismatch,
        /// The cuts abandoned, oldest first.
        abandoned: Vec<u64>,
    },
    /// The cut went before its commit: its writes are dropped, and the
    /// cut that took its map is uploaded next. What it PUT stays in
    /// object storage, in no commit (M4's collection). After a whole
    /// cut, the uploader waits before the next ([`crate::backoff`],
    /// M2.4f), unless a rewind took it.
    Lost {
        /// The cut.
        number: u64,
        /// How it was being uploaded.
        rule: Rule,
        /// Whether the held cuts went at a rewind of the pool, or at a
        /// return to the history one abandoned, during its upload
        /// ([`Local::rewind_drops`]).
        rewound: bool,
        /// Why.
        why: String,
    },
    /// A commit that failed found the row or head moved when they were
    /// read again: its writes are dropped, and the cut is checked anew.
    GaveUp {
        /// The cut.
        number: u64,
    },
    /// A publish was looked up: `snap/<name>` is absent. It is made next
    /// where a cut known carries it, or waits for one.
    PublishLooked {
        /// The snapshot.
        name: String,
    },
    /// `snap/<name>` names a cut that carries the publish: published by
    /// this step, or found so in object storage (`found`).
    Published {
        /// The snapshot.
        name: String,
        /// The cut published.
        number: u64,
        /// Its commit.
        commit: CommitHash,
        /// Whether it was found published, not published by this step.
        found: bool,
    },
    /// `snap/<name>` exists and does not record the publish: refused.
    PublishRefused {
        /// The snapshot.
        name: String,
        /// Why.
        why: Refusal,
    },
}

/// What the driver's next step does, for the status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Doing {
    /// Checks the cut being uploaded, when there is one.
    Checking,
    /// Reads a slice of the cut under way.
    Reading,
    /// Syncs the copies the cut was read from.
    Syncing,
    /// Commits the cut, or reads the row and head again before it makes
    /// a commit that failed again.
    Committing,
    /// Nothing, for good: the store kept a cut committed ([`Step::Kept`]),
    /// or could not record a change of a `cache` volume's base
    /// ([`Step::BaseNotSynced`]).
    Stopped,
    /// Nothing, for the rest of this instance: a `cache` volume's head
    /// does not descend from its base ([`Step::NoDescent`]).
    NoDescent,
}

/// What the last check found, for the status.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Checked {
    /// No check yet.
    #[default]
    Unchecked,
    /// The row and head held what the cut was made against, or named the
    /// cut itself.
    Matched,
    /// They did not.
    Mismatched(Mismatch),
    /// A `cache` volume's head does not descend from its base (M3.1c).
    NoDescent,
}

/// The driver's figures since it began, for the status (M2.4c).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Figures {
    /// The cuts committed by this driver.
    pub uploaded: u64,
    /// Among them, those that held the whole volume.
    pub uploaded_whole: u64,
    /// Their blocks, read and written.
    pub blocks: u64,
    /// Their blocks written as zeros with nothing read: holes of the image
    /// when the cut state began that nothing wrote up to the cut's instant
    /// (M2.4e). Not in `blocks`.
    pub zero_blocks: u64,
    /// Their blocks discarded after a write in the cut's epochs (M4.2):
    /// written as zeros, a hole, where their content would have been
    /// read and sent. Not in `blocks` nor `zero_blocks`.
    pub discard_saved_blocks: u64,
    /// Their blocks discarded and not written in the cut's epochs
    /// (M4.2): a hole over content committed before, which no read or
    /// PUT was due for. Not in `blocks` nor `zero_blocks`.
    pub discard_holes: u64,
    /// The cuts the check found committed already, let go with nothing
    /// uploaded.
    pub found_committed: u64,
    /// The cuts found committed while head was not the commit their row
    /// names (or their row, of version 1, named none): head moved after
    /// their commit, or may have, and no publish goes on them (F1 of
    /// #122's review).
    pub not_offered: u64,
    /// The cuts committed (by this driver or found so) that had gone from
    /// the store before they could be let go.
    pub not_held: u64,
    /// Among them, those the intent map names now as the committed cut.
    pub named: u64,
    /// The cuts committed that the store kept ([`Step::Kept`]): one at
    /// most, since the driver stops at it.
    pub kept: u64,
    /// The mismatches.
    pub mismatches: u64,
    /// The cuts they abandoned.
    pub abandoned_at_mismatch: u64,
    /// The cuts that went before their commit.
    pub lost: u64,
    /// Among them, those that held the whole volume (M2.4f).
    pub lost_whole: u64,
    /// The commits given up because the row or head moved.
    pub gave_up: u64,
    /// The steps that failed on object storage.
    pub errors: u64,
    /// The last such failure.
    pub last_error: Option<RemoteError>,
    /// Among the failures, what failed its authentication, by kind
    /// (M4.5f, [`RemoteError::Auth`]).
    pub auth_failures: AuthFailures,
    /// The segment ids found reused (M4.5f, [`RemoteError::SegmentIdReused`]):
    /// each a cut redone under new ids, or the uploads stopped at the
    /// second in a row on one cut.
    pub segment_id_reused: u64,
    /// What the last check found.
    pub checked: Checked,
    /// How the last cut uploaded was.
    pub last_rule: Option<Rule>,
    /// The times a `cache` volume's base was advanced to a commit
    /// (M3.1c): after each of this driver's commits, and at a check that
    /// found head to be the pending cut's commit.
    pub bases_advanced: u64,
    /// What the store was last told of a `cache` volume's eviction
    /// ([`Local::allow_eviction`]); `None` before a check of one.
    pub eviction: Option<bool>,
}

/// What failed its authentication, by kind (M4.5f, the status's
/// `auth_failures_*`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AuthFailures {
    /// A segment's frame.
    pub frame: u64,
    /// A sealed object.
    pub object: u64,
    /// A superblock.
    pub superblock: u64,
    /// A commit or node's hash.
    pub hash: u64,
}

impl AuthFailures {
    /// Count one failure of `kind`.
    pub fn count(&mut self, kind: AuthFailure) {
        let counter = match kind {
            AuthFailure::Frame => &mut self.frame,
            AuthFailure::Object => &mut self.object,
            AuthFailure::Superblock => &mut self.superblock,
            AuthFailure::Hash => &mut self.hash,
        };
        *counter += 1;
    }
}

impl Figures {
    /// Count a step that failed on object storage with `e`: in the
    /// errors, the last error, and by its kind where it is one of
    /// authentication or a segment id reused.
    pub fn count_error(&mut self, e: &RemoteError) {
        self.errors += 1;
        self.last_error = Some(e.clone());
        match e {
            RemoteError::Auth { kind, .. } => self.auth_failures.count(*kind),
            RemoteError::SegmentIdReused(_) => self.segment_id_reused += 1,
            _ => {}
        }
    }
}

/// A cut under way, from its check to its commit.
#[derive(Debug, Clone)]
struct Upload {
    cut: Uploadable,
    rule: Rule,
    /// The row as the check read it: what the commit's swap of the row
    /// expects.
    expected: Option<Vec<u8>>,
    /// The next block of the cut's map to read.
    from: u64,
    /// Whether a block was read from a copy.
    copied: bool,
    /// The blocks read so far.
    blocks: u64,
    /// The blocks written as zeros so far, with nothing read.
    zeroes: u64,
    /// The discarded blocks written as holes so far whose read was saved
    /// (M4.2).
    discard_saved: u64,
    /// The discarded blocks written as holes so far over content
    /// committed before (M4.2).
    discard_holes: u64,
    /// A `cache` volume's token for its pending record and row, drawn
    /// at the first commit and kept for every retry of it; `None` until
    /// then, and always for a `complete` volume.
    token: Option<Token>,
}

/// Where the driver stands.
#[derive(Debug, Clone)]
enum Stage {
    Check,
    Read(Upload),
    Sync(Upload),
    /// `failed`: the commit was tried and failed, with a conflict or not.
    Commit {
        upload: Upload,
        failed: Option<bool>,
    },
    /// The store kept a cut committed, or could not record a change of
    /// the base: nothing more is done.
    Stopped,
    /// A `cache` volume's head does not descend from its base: nothing
    /// more is done by this instance.
    NoDescent,
}

impl Stage {
    /// Whether the driver rests here for good: no check will come.
    fn rests(&self) -> bool {
        matches!(self, Stage::Stopped | Stage::NoDescent)
    }
}

/// The upload driver ([module docs](self)).
pub struct Driver<L, R> {
    local: L,
    remote: R,
    stage: Stage,
    buf: Buf,
    figures: Figures,
    publishing: Publishing,
    /// The publish the last [`Driver::step_publish`] stepped, if any.
    stepped: Option<String>,
    /// What the store was last told of a check to come
    /// ([`Local::check_pending`]); `None` before the first step.
    pending: Option<bool>,
    /// Whether the start check is still to be made: nothing judged
    /// since the driver began ([module docs](self)).
    start_check: bool,
    /// The meter whose ledger each attempt's end charges, where one is
    /// given ([module docs](self)).
    meter: Option<Arc<Meter>>,
    /// Whether the attempt under way has had its own commit land: what
    /// tells a [`Step::BaseNotSynced`] after the swap from one before.
    landed: bool,
    /// The base this driver last wrote the base pin row for in a
    /// transaction of its own (M4.4: [`Remote::pin_base`]).
    base_pinned: Option<CommitHash>,
    /// Whether a volume with no base recorded has let its base pin row
    /// go, once a serve (M4.4: [`Remote::unpin_base`]).
    base_unpinned: bool,
    /// The cut whose last attempt found a segment id reused (M4.5f,
    /// [`RemoteError::SegmentIdReused`]), until a cut is committed: a
    /// second in a row on it stops the driver.
    reused_on: Option<u64>,
}

/// What a `cache` volume's check found of head and the base.
enum Judged {
    /// Head descends from the base: eviction is allowed. The base as it
    /// stands now (advanced to head where head was the pending cut's
    /// commit).
    Descends(CacheBase),
    /// The step that ends the check: [`Step::NoDescent`], or
    /// [`Step::BaseNotSynced`] where the advance could not be recorded.
    Ends(Step),
}

impl<L: Local, R: Remote> Driver<L, R> {
    /// A driver that reads slices of [`SLICE_BLOCKS`].
    pub fn new(local: L, remote: R) -> Self {
        Self::with_slices(local, remote, SLICE_BLOCKS)
    }

    /// A driver that reads slices of `blocks` blocks, at least one.
    pub fn with_slices(local: L, remote: R, blocks: usize) -> Self {
        Self {
            local,
            remote,
            stage: Stage::Check,
            buf: Buf::zeroed(blocks.max(1)),
            figures: Figures::default(),
            publishing: Publishing::default(),
            stepped: None,
            pending: None,
            start_check: true,
            meter: None,
            landed: false,
            base_pinned: None,
            base_unpinned: false,
            reused_on: None,
        }
    }

    /// The cut whose last attempt found a segment id reused, until a cut
    /// is committed (M4.5f): the words of the uploads' stop at a second.
    pub fn reused_on(&self) -> Option<u64> {
        self.reused_on
    }

    /// The driver, charging each attempt's bytes on `meter`'s ledger by
    /// the step that ends it ([module docs](self)).
    pub fn with_meter(mut self, meter: Arc<Meter>) -> Self {
        self.meter = Some(meter);
        self
    }

    /// The driver, with `publishing` as its publishes: those asked before
    /// it was made ([`crate::Uploader`]).
    pub fn with_publishing(mut self, publishing: Publishing) -> Self {
        self.publishing = publishing;
        self
    }

    /// The test build's `skyzfsd serve --plant no-start-check`: the start
    /// check ([module docs](self)) is not made, as before M3.8 brought
    /// it. A `cache` volume restarted with no cut held stays with
    /// eviction not allowed, and the driver judges nothing until a cut's
    /// check. Testing's rigs that restart a volume at its bound with no
    /// cut, and count on that state, ask for it. Only in a build with
    /// the feature `test-hooks`.
    #[cfg(feature = "test-hooks")]
    pub fn skip_start_check(&mut self) {
        self.start_check = false;
    }

    /// The publishes: to ask for one, and to see how one stands.
    pub fn publishing(&mut self) -> &mut Publishing {
        &mut self.publishing
    }

    /// The publishes, to read.
    pub fn publishes(&self) -> &Publishing {
        &self.publishing
    }

    /// The store.
    pub fn local(&mut self) -> &mut L {
        &mut self.local
    }

    /// Object storage.
    pub fn remote(&mut self) -> &mut R {
        &mut self.remote
    }

    /// The figures since the driver began.
    pub fn figures(&self) -> &Figures {
        &self.figures
    }

    /// The cut under way, from its check to its commit.
    pub fn under_way(&self) -> Option<u64> {
        match &self.stage {
            Stage::Check | Stage::Stopped | Stage::NoDescent => None,
            Stage::Read(upload) | Stage::Sync(upload) | Stage::Commit { upload, .. } => {
                Some(upload.cut.number)
            }
        }
    }

    /// What the next step does.
    pub fn doing(&self) -> Doing {
        match self.stage {
            Stage::Check => Doing::Checking,
            Stage::Read(_) => Doing::Reading,
            Stage::Sync(_) => Doing::Syncing,
            Stage::Commit { .. } => Doing::Committing,
            Stage::Stopped => Doing::Stopped,
            Stage::NoDescent => Doing::NoDescent,
        }
    }

    /// Take the next step: a publish's where one has work
    /// ([`Driver::publish_due`]), else the cut's. An error from object
    /// storage leaves the stage as it was, for the step to be taken again.
    pub async fn step(&mut self) -> Result<Step, RemoteError> {
        if self.publish_due() {
            self.step_publish().await
        } else {
            self.step_cut().await
        }
    }

    /// Whether a publish has a step to take now: a lookup, or its
    /// transaction, and its own wait after a step that failed has passed
    /// ([`Publishing::wait_after`]). One that waits for a cut has none.
    pub fn publish_due(&self) -> bool {
        self.publishing.next().is_some()
    }

    /// When a publish may next take a step ([`Publishing::due_at`]).
    pub fn publish_due_at(&self) -> Option<tokio::time::Instant> {
        self.publishing.due_at()
    }

    /// The step of the publish with work asked first whose wait has
    /// passed; [`Step::Idle`] where none has. An error leaves the publish
    /// pending, to be looked up before its transaction is made again; the
    /// caller gives it its wait ([`Driver::publish_failed`]).
    pub async fn step_publish(&mut self) -> Result<Step, RemoteError> {
        // A publish whose time is up makes no transaction.
        self.publishing.expire(tokio::time::Instant::now());
        let next = self.publishing.next();
        self.stepped = next.as_ref().map(|(name, _)| name.clone());
        let result = match next {
            Some((name, stage)) => self.publish(name, stage).await,
            None => Ok(Step::Idle),
        };
        self.counted(result)
    }

    /// Retire `snap/<name>` where it names `commit` ([`Remote::retire`]):
    /// a step of its own, asked by the agent's retention (M2.7b). Its
    /// error is counted as a step's is.
    pub async fn retire(
        &mut self,
        name: &str,
        commit: CommitHash,
    ) -> Result<crate::remote::Retired, RemoteError> {
        let result = self.remote.retire(name, commit).await;
        match &result {
            Ok(retired) => {
                self.publishing.count_retire(retired);
                if matches!(
                    retired,
                    crate::remote::Retired::Retired | crate::remote::Retired::Gone
                ) {
                    self.publishing.retired(name);
                }
            }
            Err(e) => {
                self.figures.count_error(e);
            }
        }
        result
    }

    /// Whether the driver is at rest between two cuts, where a sweep may
    /// run (M4.4, design note §4): at its check, with no cut under way,
    /// and, for a `cache` volume, no cut recorded as pending onto its
    /// base (the base is head, or will be found so at the next check).
    pub async fn at_rest(&mut self) -> bool {
        if !matches!(self.stage, Stage::Check) {
            return false;
        }
        !self
            .local
            .base_recorded()
            .await
            .is_some_and(|base| base.pending.is_some())
    }

    /// Sweep the volume's objects (M4.4), at rest only: `None` where the
    /// driver is not ([`Driver::at_rest`]). The roots it hands in are the
    /// publishes' ([`Publishing::in_process_roots`]) and the base a
    /// `cache` volume's fetcher reads. Its error is counted as a step's,
    /// and a sweep given up on an authentication failure by its kind.
    pub async fn sweep(
        &mut self,
        params: &skynbd_engine::sweep::SweepParams,
        gate: &dyn skynbd_engine::sweep::Gate,
        margin_ms: u64,
        plants: crate::gc::GcPlants,
    ) -> Result<Option<skynbd_engine::sweep::SweepReport>, RemoteError> {
        if !self.at_rest().await {
            return Ok(None);
        }
        let mut in_process = self.publishing.in_process_roots(plants);
        if let Some(base) = self.local.base_recorded().await {
            // The upgrade window (design note §5): a volume made before
            // the base pin has its row written once, before its first
            // sweep, so that another holder's sweep keeps the base too.
            if self.base_pinned != Some(base.base) {
                if let Err(e) = self.remote.pin_base(base.base).await {
                    self.figures.count_error(&e);
                    return Err(e);
                }
                self.base_pinned = Some(base.base);
            }
            if !plants.has(crate::gc::GcPlants::BASEPIN_NOT_ROOTED) {
                in_process.commits.push(base.base);
            }
        } else if !self.base_unpinned {
            // A volume that reads no base (`complete`) lets a row left
            // from its days as `cache` go, once a serve (design note §5).
            if let Err(e) = self.remote.unpin_base().await {
                self.figures.count_error(&e);
                return Err(e);
            }
            self.base_unpinned = true;
        }
        let roots = crate::gc::Roots {
            in_process,
            margin_ms,
            instance: None,
            plants,
        };
        let result = self.remote.sweep(&roots, params, gate).await;
        match &result {
            Err(e) => self.figures.count_error(e),
            // A sweep given up on something that failed its
            // authentication is counted by its kind (M4.5g, the
            // encryption note's §6).
            Ok(report) => {
                if let Some(kind) = report.auth {
                    self.figures.auth_failures.count(kind.into());
                }
            }
        }
        result.map(Some)
    }

    /// The last [`Driver::step_publish`] failed, at `ended`: the publish it
    /// stepped waits ([`Publishing::wait_after`]). Its wait, where it still
    /// pends.
    pub fn publish_failed(&mut self, ended: tokio::time::Instant) -> Option<std::time::Duration> {
        let name = self.stepped.take()?;
        self.publishing.wait_after(&name, ended)
    }

    /// The cut's step, whatever the publishes have to do. An error from
    /// object storage leaves the stage as it was, for the step to be taken
    /// again.
    pub async fn step_cut(&mut self) -> Result<Step, RemoteError> {
        let stage = std::mem::replace(&mut self.stage, Stage::Check);
        if !stage.rests() {
            self.check_pending(true).await;
        }
        let (stage, result) = match stage {
            Stage::Check => self.check().await,
            Stage::Read(upload) => self.read(upload).await,
            Stage::Sync(upload) => self.sync(upload).await,
            Stage::Commit { upload, failed } => self.commit(upload, failed).await,
            Stage::Stopped => (Stage::Stopped, Ok(Step::Idle)),
            Stage::NoDescent => (Stage::NoDescent, Ok(Step::Idle)),
        };
        let stage = self.after_reuse(stage, &result);
        if stage.rests() {
            self.check_pending(false).await;
        }
        self.settle(&stage, &result);
        self.stage = stage;
        self.counted(result)
    }

    /// After a step that found a segment id reused (M4.5f, the daemon
    /// plan's §1.13, decision Q10 (b)): the engine and its pending writes
    /// are dropped, and the cut, still held, is checked and read again
    /// into new segments under new ids. A second in a row on the same cut
    /// stops the driver: the uploads stop, as for no random bytes, and
    /// the pool is still served. Any other result leaves `stage` as it is.
    fn after_reuse(&mut self, stage: Stage, result: &Result<Step, RemoteError>) -> Stage {
        if !matches!(result, Err(RemoteError::SegmentIdReused(_)))
            || crate::plant::planted(crate::plant::Plant::ReusedIdRetried)
        {
            return stage;
        }
        let number = match &stage {
            Stage::Read(upload) | Stage::Sync(upload) | Stage::Commit { upload, .. } => {
                upload.cut.number
            }
            Stage::Check | Stage::Stopped | Stage::NoDescent => return stage,
        };
        self.remote.reset();
        if self.reused_on.replace(number) == Some(number) {
            Stage::Stopped
        } else {
            Stage::Check
        }
    }

    /// Where no cut is under way after a step (`stage`), charge the
    /// ledger of the attempt it ended, by `result` ([module docs](self)).
    fn settle(&mut self, stage: &Stage, result: &Result<Step, RemoteError>) {
        if matches!(
            stage,
            Stage::Read(_) | Stage::Sync(_) | Stage::Commit { .. }
        ) {
            return;
        }
        let landed = std::mem::take(&mut self.landed);
        let Some(meter) = &self.meter else {
            return;
        };
        let committed = |number: u64| Outcome::Committed {
            cut: landed.then_some(number),
        };
        let outcome = match result {
            Ok(Step::Uploaded { number, .. })
            | Ok(Step::UploadedNotHeld { number, .. })
            | Ok(Step::Kept { number })
            | Ok(Step::FoundCommitted { number }) => committed(*number),
            Ok(Step::BaseNotSynced {
                number: Some(number),
                ..
            }) if landed => committed(*number),
            Ok(Step::BaseNotSynced { .. }) | Ok(Step::Lost { .. }) | Ok(Step::GaveUp { .. }) => {
                Outcome::LostCut
            }
            // The slice the engine refused: the attempt's writes dropped.
            Err(_) => Outcome::LostCut,
            // A mismatch, and every step at a check with no attempt open:
            // nothing of an attempt is PUT before its check, so this
            // charges 0 (the tripwire).
            Ok(_) => Outcome::Abandoned,
        };
        meter.close(outcome);
    }

    /// A step's result, its error counted.
    fn counted(&mut self, result: Result<Step, RemoteError>) -> Result<Step, RemoteError> {
        if let Err(e) = &result {
            self.figures.count_error(e);
        }
        result
    }

    /// Step until there is no cut to upload: the tests', and a caller's
    /// that has nothing else to do. Stops at the first error.
    pub async fn run(&mut self) -> Result<Vec<Step>, RemoteError> {
        let mut steps = Vec::new();
        loop {
            let step = self.step().await?;
            if step == Step::Idle {
                return Ok(steps);
            }
            steps.push(step);
        }
    }

    /// One step of the publish of `name`, which stands at `stage`.
    async fn publish(&mut self, name: String, stage: PublishStage) -> Result<Step, RemoteError> {
        let known = match stage {
            PublishStage::Look | PublishStage::Recheck(_) => {
                return match self.remote.snapshot(&name).await? {
                    None => {
                        self.publishing.absent(&name);
                        Ok(Step::PublishLooked { name })
                    }
                    Some(found) => Ok(match self.publishing.found(&name, &found) {
                        Ok(row) => Step::Published {
                            name,
                            number: row.cut.number,
                            commit: found.commit,
                            found: true,
                        },
                        Err(why) => Step::PublishRefused { name, why },
                    }),
                };
            }
            PublishStage::Ready(known) => known,
            // Not a stage with work: `Publishing::next` does not give it.
            PublishStage::Wait => return Ok(Step::Idle),
        };
        let Some((snap, row, manifest)) = self.publishing.snapshot(&name, &known) else {
            return Ok(Step::Idle);
        };
        let snapshot = Snapshot {
            name: &name,
            snap,
            row: &row,
            manifest,
        };
        match self.remote.publish(known.commit, &snapshot).await {
            Ok(()) => {
                self.publishing.published(&name, row, known.commit);
                Ok(Step::Published {
                    name,
                    number: known.cut.number,
                    commit: known.commit,
                    found: false,
                })
            }
            Err(e) => {
                self.publishing.failed(&name);
                Err(e)
            }
        }
    }

    async fn check(&mut self) -> (Stage, Result<Step, RemoteError>) {
        let Some(mut cut) = self.local.uploadable().await else {
            return self.start_check().await;
        };
        self.publishing.set_state(cut.state);
        // Before the cut can be committed and given to a publish: a
        // rewind counted up to now ends what waits from before it.
        self.publishing.set_rewound(cut.rewound);
        let seen = match self.remote.observe().await {
            Ok(seen) => seen,
            Err(e) => return (Stage::Check, Err(e)),
        };
        // A cut's check judges what the start check would have.
        self.start_check = false;
        let row = Row::of(seen.row.as_deref());
        if let Some(cache) = cut.cache {
            match self.descends(Some(cut.number), cache, &row, &seen).await {
                Judged::Descends(cache) => cut.cache = Some(cache),
                Judged::Ends(step) => return (Self::after(&step), Ok(step)),
            }
        }
        match judge(&cut, &row, seen.head, seen.head_group) {
            Verdict::Committed => {
                self.figures.checked = Checked::Matched;
                // The row names the cut, so its commit landed; head is
                // that commit where the row names head.
                let commit = row
                    .naming(&cut.row())
                    .and_then(|named| head_of(&named, &seen));
                self.committed(&cut, commit);
                // A `cache` volume's head is the base here, or was made
                // so above: nothing to advance.
                let step = self.found_committed(&cut).await;
                (Self::after(&step), Ok(step))
            }
            Verdict::Mismatch(why) => {
                let abandoned = self.local.abandon_all().await;
                self.figures.checked = Checked::Mismatched(why);
                self.figures.mismatches += 1;
                self.figures.abandoned_at_mismatch += abandoned.len() as u64;
                (Stage::Check, Ok(Step::Mismatch { why, abandoned }))
            }
            Verdict::Upload(rule) => {
                self.figures.checked = Checked::Matched;
                let upload = Upload {
                    cut,
                    rule,
                    expected: seen.row,
                    from: 0,
                    copied: false,
                    blocks: 0,
                    zeroes: 0,
                    discard_saved: 0,
                    discard_holes: 0,
                    token: None,
                };
                let began = Step::Began {
                    number: cut.number,
                    rule,
                };
                (Stage::Read(upload), Ok(began))
            }
        }
    }

    /// The start check ([module docs](self)): with no cut held, judge a
    /// `cache` volume's head against its recorded base, once. Nothing to
    /// judge, or judged already: [`Step::Idle`]. An error from object
    /// storage leaves the check to be made at the next step.
    async fn start_check(&mut self) -> (Stage, Result<Step, RemoteError>) {
        if !self.start_check {
            return (Stage::Check, Ok(Step::Idle));
        }
        let Some(cache) = self.local.base_recorded().await else {
            // Not a `cache` volume: nothing to judge.
            self.start_check = false;
            return (Stage::Check, Ok(Step::Idle));
        };
        let seen = match self.remote.observe().await {
            Ok(seen) => seen,
            Err(e) => return (Stage::Check, Err(e)),
        };
        self.start_check = false;
        let row = Row::of(seen.row.as_deref());
        match self.descends(None, cache, &row, &seen).await {
            Judged::Descends(_) => (Stage::Check, Ok(Step::Idle)),
            Judged::Ends(step) => (Self::after(&step), Ok(step)),
        }
    }

    /// Judge a `cache` volume's head, as `seen` with `row`, against its
    /// base `cache` ([`crate::check::descent`]), for cut `number` (`None`
    /// at the start check), and tell the store whether eviction may go
    /// on. Where head is the pending cut's commit onto the base, the
    /// base is advanced to it first.
    async fn descends(
        &mut self,
        number: Option<u64>,
        cache: CacheBase,
        row: &Row,
        seen: &Observed,
    ) -> Judged {
        match descent(&cache, row, seen.head, seen.head_parent) {
            Descent::Base => {
                self.allow_eviction(true).await;
                Judged::Descends(cache)
            }
            Descent::Pending(head) => {
                // The pending cut's commit landed, and the base was not
                // advanced to it: it is now, before anything.
                if let Err(e) = self.local.change_base(BaseChange::Advance(head)).await {
                    self.allow_eviction(false).await;
                    return Judged::Ends(self.base_not_synced(number, e));
                }
                self.figures.bases_advanced += 1;
                self.allow_eviction(true).await;
                // The advance cleared a rebase's mark (M3.8 Q8).
                Judged::Descends(CacheBase {
                    base: head,
                    pending: None,
                    rebased: None,
                })
            }
            Descent::None => {
                self.allow_eviction(false).await;
                self.figures.checked = Checked::NoDescent;
                Judged::Ends(Step::NoDescent {
                    number,
                    head: seen.head,
                    base: cache.base,
                    pending: cache.pending,
                    on_head: cache.pending.and_then(|pending| {
                        row.naming(&pending.cut)
                            .filter(|named| named.commit == Some(seen.head))
                    }),
                })
            }
        }
    }

    /// The row names `cut`: let it go.
    async fn found_committed(&mut self, cut: &Uploadable) -> Step {
        let number = cut.number;
        match self.local.release(number).await {
            Released::LetGo => {
                self.figures.found_committed += 1;
                Step::FoundCommitted { number }
            }
            Released::Kept => self.kept(number),
            Released::Gone => self.not_held(cut).await,
        }
    }

    /// `cut` is committed in object storage: hand it to the publishes on
    /// `commit`, its commit where that is known, or count it not offered
    /// ([module docs](self)).
    fn committed(&mut self, cut: &Uploadable, commit: Option<CommitHash>) {
        match commit {
            Some(commit) => self.publishing.committed(Known {
                cut: cut.row(),
                itself: cut.itself,
                commit,
            }),
            None => self.figures.not_offered += 1,
        }
    }

    /// The store kept cut `number`, committed: stop.
    fn kept(&mut self, number: u64) -> Step {
        self.figures.kept += 1;
        Step::Kept { number }
    }

    /// The stage after a step that ends a cut: the check of the next, or
    /// nothing more after [`Step::Kept`], [`Step::BaseNotSynced`] and
    /// [`Step::NoDescent`].
    fn after(step: &Step) -> Stage {
        match step {
            Step::Kept { .. } | Step::BaseNotSynced { .. } => Stage::Stopped,
            Step::NoDescent { .. } => Stage::NoDescent,
            _ => Stage::Check,
        }
    }

    /// Tell the store that no check will come, where it was told one
    /// would: the uploader steps this driver no more (its lease is lost
    /// for good). The driver's own rests tell it at their step.
    pub async fn no_check_to_come(&mut self) {
        self.check_pending(false).await;
    }

    /// The refs refused by the mark (M4.5f step f4): the store told that
    /// a check is to come (`pending`; the plant P-D7 says not) and that no
    /// eviction may go on, until a check after `accept-refs` allows it.
    pub async fn refs_refused(&mut self, pending: bool) {
        self.check_pending(pending).await;
        self.allow_eviction(false).await;
    }

    /// Tell the store whether a check is to come, where that changes.
    async fn check_pending(&mut self, pending: bool) {
        if self.pending != Some(pending) {
            self.local.check_pending(pending).await;
            self.pending = Some(pending);
        }
    }

    /// Tell the store whether a `cache` volume's eviction may go on, where
    /// that changes.
    async fn allow_eviction(&mut self, allowed: bool) {
        if self.figures.eviction != Some(allowed) {
            self.local.allow_eviction(allowed).await;
            self.figures.eviction = Some(allowed);
        }
    }

    /// A change of a `cache` volume's base that the store could not
    /// record, for cut `number` (`None` at the start check): stop.
    fn base_not_synced(&mut self, number: Option<u64>, e: std::io::Error) -> Step {
        Step::BaseNotSynced {
            number,
            why: e.to_string(),
        }
    }

    /// `cut` is committed, but it had gone from the store before it could
    /// be let go: name it as the committed cut.
    async fn not_held(&mut self, cut: &Uploadable) -> Step {
        let named = self.local.name_committed(cut.number, cut.group).await;
        self.figures.not_held += 1;
        if named {
            self.figures.named += 1;
        }
        Step::UploadedNotHeld {
            number: cut.number,
            named,
        }
    }

    async fn read(&mut self, mut upload: Upload) -> (Stage, Result<Step, RemoteError>) {
        // What an earlier step left sealed goes first, so that a store
        // that cannot be reached does not let the cut pile up in memory.
        if let Err(e) = self.remote.put_sealed().await {
            return (Stage::Read(upload), Err(e));
        }
        let number = upload.cut.number;
        let buf = std::mem::replace(&mut self.buf, Buf::zeroed(0));
        let (buf, read) = self.local.read(number, upload.from, buf).await;
        self.buf = buf;
        let slice = match read {
            Ok(slice) => slice,
            Err(e) => return (Stage::Check, Ok(self.lost(&upload, e.to_string()).await)),
        };
        let holes = [&slice.zeroes[..], &slice.discards[..]];
        if let Err(e) = write_slice(&mut self.remote, &slice.blocks, &holes, &self.buf) {
            // Not reached for a cut of this volume: the engine refuses only
            // a write past its end. Its writes are dropped with the cut.
            self.remote.discard();
            return (Stage::Check, Err(e));
        }
        let blocks = slice.blocks.len() as u64;
        let zeroes = slice.zeroes.iter().map(|&(_, count)| count).sum::<u64>();
        let discards = slice.discards.iter().map(|&(_, count)| count).sum::<u64>();
        upload.blocks += blocks;
        upload.zeroes += zeroes;
        upload.discard_saved += slice.discard_saved;
        upload.discard_holes += discards.saturating_sub(slice.discard_saved);
        upload.copied |= slice.copied;
        let next = match slice.next {
            Some(from) => {
                upload.from = from;
                Stage::Read(upload)
            }
            None if upload.copied => Stage::Sync(upload),
            None => Stage::Commit {
                upload,
                failed: None,
            },
        };
        // The slice is in the engine whatever its PUTs do: a failure here
        // goes on from the next slice, after the PUTs made again.
        let put = self.remote.put_sealed().await;
        (
            next,
            put.map(|()| Step::Read {
                number,
                blocks,
                zeroes,
                discards,
            }),
        )
    }

    async fn sync(&mut self, upload: Upload) -> (Stage, Result<Step, RemoteError>) {
        let number = upload.cut.number;
        match self.local.sync_copies(number).await {
            Ok(()) => (
                Stage::Commit {
                    upload,
                    failed: None,
                },
                Ok(Step::CopiesSynced { number }),
            ),
            Err(e) => (Stage::Check, Ok(self.lost(&upload, e.to_string()).await)),
        }
    }

    async fn commit(
        &mut self,
        upload: Upload,
        failed: Option<bool>,
    ) -> (Stage, Result<Step, RemoteError>) {
        let number = upload.cut.number;
        if let Some(conflict) = failed {
            // The commit failed, and no error says whether it landed:
            // read the row and head again before it is made again.
            let seen = match self.remote.observe().await {
                Ok(seen) => seen,
                Err(e) => return (Stage::Commit { upload, failed }, Err(e)),
            };
            // A `cache` volume's row is this upload's only with its
            // token: another instance's swap of the same cut is not.
            let named = Row::of(seen.row.as_deref())
                .naming(&upload.cut.row())
                .filter(|named| named.token == upload.token);
            if let Some(named) = named {
                self.remote.reset();
                let commit = head_of(&named, &seen);
                // Head is the cut's commit, made onto the base: a
                // `cache` volume's base advances to it.
                let descends = commit.is_some()
                    && seen.head_parent == upload.cut.cache.map(|cache| cache.base);
                let step = self.uploaded(&upload, commit, descends).await;
                return (Self::after(&step), Ok(step));
            }
            if conflict || seen.row != upload.expected || !seen.current {
                self.remote.reset();
                self.figures.gave_up += 1;
                return (Stage::Check, Ok(Step::GaveUp { number }));
            }
        }
        // A cut that went since its check is not committed: the cut that
        // took its map is uploaded against the same base instead.
        let held = self.local.uploadable().await;
        if held.map(|cut| cut.row()) != Some(upload.cut.row()) {
            return (
                Stage::Check,
                Ok(self
                    .lost(&upload, "the store no longer held it at its commit".into())
                    .await),
            );
        }
        let mut upload = upload;
        if upload.cut.cache.is_some() {
            let token = match upload.token {
                Some(token) => token,
                None => match draw_token() {
                    Ok(token) => token,
                    // Nothing recorded and nothing swapped: stopped as
                    // a change of the base that could not be made.
                    Err(e) => {
                        self.remote.discard();
                        let step = self.base_not_synced(Some(number), e);
                        return (Self::after(&step), Ok(step));
                    }
                },
            };
            upload.token = Some(token);
            // Recorded, and durable, before the swap: a death after it
            // finds head to be this cut's commit, by its token.
            let pending = BaseChange::Pending(PendingCut {
                cut: upload.cut.row(),
                token: Some(token),
            });
            if let Err(e) = self.local.change_base(pending).await {
                self.remote.discard();
                let step = self.base_not_synced(Some(number), e);
                return (Self::after(&step), Ok(step));
            }
        }
        match self
            .remote
            .commit(upload.cut.row(), upload.expected.clone(), upload.token)
            .await
        {
            Ok(landed) => {
                // Made onto the parent the reply names: a `cache`
                // volume's base advances only where that is the base
                // (S2 of #207's review). Another instance's swap in
                // between leaves head elsewhere, and its commit then
                // goes onto that.
                let descends = landed.parent.is_some()
                    && landed.parent == upload.cut.cache.map(|cache| cache.base);
                let step = self.uploaded(&upload, Some(landed.commit), descends).await;
                (Self::after(&step), Ok(step))
            }
            Err(e) => {
                let conflict = e == RemoteError::Conflict;
                (
                    Stage::Commit {
                        upload,
                        failed: Some(conflict),
                    },
                    Err(e),
                )
            }
        }
    }

    /// `upload`'s cut is committed, on `commit` where it is known: hand it
    /// to the publishes, and let it go. On a `cache` volume, where head is
    /// the commit and `descends` from the base, the base is first advanced
    /// to it; where it is not, the base stays, and the next check finds
    /// head descending from it or stops.
    async fn uploaded(
        &mut self,
        upload: &Upload,
        commit: Option<CommitHash>,
        descends: bool,
    ) -> Step {
        // This attempt's own commit landed: what it PUT is committed,
        // whatever stops the driver after this.
        self.landed = true;
        self.reused_on = None;
        self.committed(&upload.cut, commit);
        let number = upload.cut.number;
        self.figures.uploaded += 1;
        self.figures.blocks += upload.blocks;
        self.figures.zero_blocks += upload.zeroes;
        self.figures.discard_saved_blocks += upload.discard_saved;
        self.figures.discard_holes += upload.discard_holes;
        self.figures.last_rule = Some(upload.rule);
        if upload.rule == Rule::Whole {
            self.figures.uploaded_whole += 1;
        }
        if let (Some(_), Some(commit), true) = (upload.cut.cache, commit, descends) {
            if let Err(e) = self.local.change_base(BaseChange::Advance(commit)).await {
                return self.base_not_synced(Some(number), e);
            }
            self.figures.bases_advanced += 1;
        } else if upload.cut.cache.is_some() {
            // The cut is let go, but the base stays: its blocks are in
            // object storage on a commit that is not the base and does
            // not descend from it exactly, and an evicted block would be
            // read back from the base. Eviction stops before the cut is
            // let go, until a check finds head descending from the base.
            // The design does not say this case; this is the
            // conservative reading (the review of #207, S1's test).
            self.allow_eviction(false).await;
        }
        match self.local.release(number).await {
            Released::LetGo => Step::Uploaded {
                number,
                rule: upload.rule,
                blocks: upload.blocks,
            },
            Released::Kept => self.kept(number),
            Released::Gone => self.not_held(&upload.cut).await,
        }
    }

    /// `upload`'s cut went before its commit: drop its writes.
    async fn lost(&mut self, upload: &Upload, why: String) -> Step {
        self.remote.discard();
        self.figures.lost += 1;
        if upload.rule == Rule::Whole {
            self.figures.lost_whole += 1;
        }
        Step::Lost {
            number: upload.cut.number,
            rule: upload.rule,
            rewound: self.local.rewind_drops().await > upload.cut.rewind_drops,
            why,
        }
    }
}

/// Sixteen random bytes for a pending record and its row.
fn draw_token() -> std::io::Result<Token> {
    let mut token = [0; 16];
    getrandom::fill(&mut token)
        .map_err(|e| std::io::Error::other(format!("no randomness for the cut's token: {e}")))?;
    Ok(token)
}

/// Head as `seen`, where it is the commit of the cut `named` names: the
/// row names the cut, so the cut's commit landed, and names head as that
/// commit, so nothing moved head since ([module docs](self); F1). A row of
/// version 1 names no commit, and hands none on.
fn head_of(named: &Named, seen: &Observed) -> Option<CommitHash> {
    (named.commit == Some(seen.head)).then_some(seen.head)
}

/// Write a slice into the engine: its blocks, a block of `buf` each in
/// order, each run of adjacent blocks in one write and each run of all-zero
/// blocks as one zero extent; then its runs of zeros (`(first, count)`:
/// the image's holes, and the blocks the cut holds as discarded, M4.2),
/// each as one zero extent. They never share a block with `blocks` (the
/// store reads no block it names as zeros), so their order does not
/// matter.
fn write_slice<R: Remote>(
    remote: &mut R,
    blocks: &[u64],
    holes: &[&[(u64, u64)]],
    buf: &[u8],
) -> Result<(), RemoteError> {
    let data = |i: usize| &buf[i * BLOCK_USIZE..(i + 1) * BLOCK_USIZE];
    let zero = |i: usize| data(i).iter().all(|&byte| byte == 0);
    let mut i = 0;
    while i < blocks.len() {
        let mut end = i + 1;
        while end < blocks.len() && blocks[end] == blocks[end - 1] + 1 && zero(end) == zero(i) {
            end += 1;
        }
        let offset = blocks[i] * BLOCK_SIZE;
        if zero(i) {
            remote.write_zeroes(offset, (end - i) as u64 * BLOCK_SIZE)?;
        } else {
            remote.write(offset, &buf[i * BLOCK_USIZE..end * BLOCK_USIZE])?;
        }
        i = end;
    }
    for &(first, count) in holes.iter().copied().flatten() {
        remote.write_zeroes(first * BLOCK_SIZE, count * BLOCK_SIZE)?;
    }
    Ok(())
}
