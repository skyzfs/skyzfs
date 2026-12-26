//! What the uploader asks of the in-place store: the cut being uploaded,
//! its blocks in slices, the copies synced before its commit, its
//! release (or its naming, where it went after its commit), the step
//! of a mismatch, and the count of cuts that the daemon's channel
//! answers with (M2.5-2).
//!
//! The store lives on the queue's thread and the uploader off it. The
//! daemon (M2.4c) answers these calls on the queue's thread between its
//! turns ([`crate::queued`]), so each is one round trip there and back;
//! the tests and a store with no queue answer them at once ([`Store`],
//! which gives [`Local`]).

use std::io;

use skynbd_types::CommitHash;
use skyzfs_blk::Buf;
use skyzfs_local::inplace::{
    Approved, BaseChange, CommittedCut, Cut, CutPhase, CutSlice, InPlace, PendingCut,
};
use skyzfs_local::io::Dir;

/// The cut being uploaded, as the store holds it, with what the check
/// needs to know of the store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Uploadable {
    /// The cut state's name (`CutState::id`).
    pub state: [u8; 16],
    /// The cut's number in that state.
    pub number: u64,
    /// The cut's transaction group.
    pub group: u64,
    /// Whether the cut holds the whole volume, so that it needs no base.
    pub whole: bool,
    /// Whether it opens as itself (design §5.2): only such a cut is
    /// published (M2.5).
    pub itself: bool,
    /// The cut the intent map names as committed: what the held cuts
    /// were made against, the uploader's assumed base. `None` where the
    /// map names none.
    pub base: Option<CommittedCut>,
    /// A `cache` volume's base and pending cut, as its present map
    /// records them (M3.1c); `None` for a `complete` volume. A cut of a
    /// `cache` volume holds only present blocks, and goes onto head only
    /// where head descends from this base exactly (`check::descent`).
    pub cache: Option<CacheBase>,
    /// The store's rewind mark when the cut was offered
    /// (`skyzfs_local::inplace::Cuts::rewound`, work package M2.6a): what
    /// ends the publishes asked after a lower count, before this cut can
    /// be given to one (`crate::publish`).
    pub rewound: u64,
    /// [`Local::rewind_drops`] when the cut was offered. Read with the
    /// offer, and not by a call after it: a rewind between the two would
    /// be in the count already, and the cut it dropped would seem to have
    /// gone for another reason.
    pub rewind_drops: u64,
}

/// A `cache` volume's base, as its present map records it (M3.1c).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheBase {
    /// The commit the volume's absent blocks are read from.
    pub base: CommitHash,
    /// The cut recorded, synced, as about to be committed onto `base`
    /// (its identity and token, not a commit: the row binds the two),
    /// before its head swap; `None` where none is (none was recorded
    /// since the base last advanced).
    pub pending: Option<PendingCut>,
    /// What an operator's `skyzfsd rebase` approved, while the present
    /// map's header is marked "rebased" (M3.8 Q8): the head the base was
    /// set to and head's row as it was read with it. The narrow whole
    /// rule ([`crate::check::judge`]) holds only under it; the first
    /// advance of the base clears it.
    pub rebased: Option<Approved>,
}

impl Uploadable {
    /// The cut as its row names it.
    pub fn row(&self) -> CommittedCut {
        CommittedCut {
            state: self.state,
            number: self.number,
            group: self.group,
        }
    }
}

/// The store's count of cuts, as the daemon's channel answers `cuts`
/// with it (M2.5-2): what an agent reads before it takes a snapshot, as
/// *C* of a publish ([`crate::publish::Request::after`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CutsNow {
    /// The cut state's name (`CutState::id`); `None` where the store
    /// holds no cuts.
    pub state: Option<[u8; 16]>,
    /// The cuts counted, in the state's numbering: the newest cut's
    /// number, 0 before the first. A cut counted later has a higher
    /// number.
    pub count: u64,
    /// The newest cut; `None` before the first.
    pub newest: Option<Cut>,
    /// The store's rewind mark (`skyzfs_local::inplace::Cuts::rewound`)
    /// now. The channel gives it to the uploader with each `publish`
    /// (`crate::uploader::Control::Ask`), so that a request asked after
    /// a lower count is refused at once, whatever cut the uploader is at
    /// (work package M2.6a, B3 of the review of #140).
    pub rewound: u64,
}

/// What [`Local::release`] did with a cut committed in object storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Released {
    /// The cut is let go, and the intent map names it as committed.
    LetGo,
    /// The cut was the one being uploaded, but the intent map's pages
    /// could not be written: the volume has failed, the map may name the
    /// cut from now on, and the cut stays held, the one being uploaded
    /// still (F2 of the review of M2.4b-1). The store will offer it
    /// again, and only the cut being uploaded can be let go, so no later
    /// cut can leave from this instance.
    Kept,
    /// It was not the cut being uploaded, and nothing changed: the bound,
    /// or a failed read or sync of the copies, took it after its commit
    /// had landed.
    Gone,
}

/// The store, as the uploader reaches it. Each call is answered where the
/// store lives; none waits on object storage.
// The uploader runs on one thread's runtime (M2.4c), so its futures need
// not be `Send`, and the trait is the crate's own: no bound is wanted.
#[allow(async_fn_in_trait)]
pub trait Local {
    /// The cut being uploaded: the oldest held, once its flush has
    /// completed. `None` while there is none.
    async fn uploadable(&mut self) -> Option<Uploadable>;

    /// Read held cut `number`'s blocks from block `from` on into `buf`,
    /// as many as it holds (`InPlace::read_cut_from`), and hand `buf`
    /// back. A read that fails abandons the cut if it is the one being
    /// uploaded; a cut that has gone is refused.
    async fn read(&mut self, number: u64, from: u64, buf: Buf) -> (Buf, io::Result<CutSlice>);

    /// Sync the copies file before cut `number` is committed, where the
    /// upload read a copy for it: an error where the cut is not the one
    /// being uploaded, and where the sync failed, which abandons it.
    async fn sync_copies(&mut self, number: u64) -> io::Result<()>;

    /// Cut `number` is committed in object storage: let it go
    /// (`InPlace::release_cut`), and say whether it went ([`Released`]).
    async fn release(&mut self, number: u64) -> Released;

    /// Cut `number`, of transaction group `group`, is committed in object
    /// storage, but [`Local::release`] found it gone: the bound took it
    /// after its commit had landed. Name it in the intent map as the
    /// committed cut (`InPlace::name_committed_cut`), so that the next
    /// check finds head's row to be the base and the next cut goes up as
    /// a delta onto it, not whole, unless that cut holds the whole volume
    /// itself (it took the map of a cut that did). Whether the map names
    /// it now.
    async fn name_committed(&mut self, number: u64, group: u64) -> bool;

    /// A mismatch: abandon every held cut, so that the next holds the
    /// whole volume (`InPlace::abandon_all_cuts`). The cuts abandoned.
    async fn abandon_all(&mut self) -> Vec<u64>;

    /// How often since the store's start a rewind of the pool, or a
    /// return to the history one abandoned, made the held cuts go
    /// (`InPlace::rewind_drops`). A cut offered with a lower count
    /// ([`Uploadable::rewind_drops`]) that is gone went that way, or its
    /// heir did. 0 where the store is no longer served.
    async fn rewind_drops(&mut self) -> u64;

    /// A `cache` volume's present map records `change` and syncs its
    /// header (M3.1c): the pending cut before its head swap, or the base
    /// advanced to the commit after it. `Ok` once the header is durable;
    /// an error where the volume is not `cache`, a change is under way,
    /// or the write or the sync failed, which fails the volume. The
    /// driver asks only for a cut that carries a [`CacheBase`]; by
    /// default it is refused.
    async fn change_base(&mut self, change: BaseChange) -> io::Result<()> {
        let _ = change;
        Err(not_cache())
    }

    /// A `cache` volume's base and pending cut, as its present map
    /// records them now, whether a cut is held or not (M3.8, the start
    /// check): what the driver judges head against at its first step
    /// where no cut is held. By default `None`: a volume that is not
    /// `cache` has none.
    async fn base_recorded(&mut self) -> Option<CacheBase> {
        None
    }

    /// Whether a `cache` volume's eviction may go on (M3.1c): true once
    /// a check found head descending from the base, false when one did
    /// not. M3.8's eviction reads it; nothing else does yet. By default
    /// nothing: a volume that is not `cache` evicts nothing.
    async fn allow_eviction(&mut self, allowed: bool) {
        let _ = allowed;
    }

    /// Whether the driver's check of a held cut is to come (M3.8, step
    /// 5, the lead's ruling on #257's review): true while the driver can
    /// run one, false once it rests for good (head not descending from
    /// the base, [`crate::Step::NoDescent`]; a stop,
    /// [`crate::Step::Kept`] or [`crate::Step::BaseNotSynced`]; the
    /// lease lost). The store holds a write over a `cache` volume's
    /// bound for that check only while one is to come
    /// (`InPlace::uploader_check_pending`), and takes none to come until
    /// it is told. By default nothing: a volume that is not `cache` has
    /// no bound to hold at.
    async fn check_pending(&mut self, pending: bool) {
        let _ = pending;
    }
}

/// [`Local`] answered where the store lives: the store's side of each
/// call. The daemon answers the uploader's calls with it on the queue's
/// thread (`queued`); the tests and a store with no queue use it as
/// [`Local`] directly. Every call is answered at once but the sync of the
/// copies, which comes in two halves, so that the queue's thread begins
/// it at one turn and takes its end at a later one, and does not wait
/// for the disk meanwhile (F1 of #117's review).
pub trait Store {
    /// [`Local::uploadable`].
    fn uploadable(&mut self) -> Option<Uploadable>;
    /// [`Local::read`], into `buf`.
    fn read(&mut self, number: u64, from: u64, buf: &mut Buf) -> io::Result<CutSlice>;
    /// [`Local::sync_copies`], its first half: begin the sync for cut
    /// `number`. An error is the sync's outcome, and nothing was begun.
    fn begin_sync_copies(&mut self, number: u64) -> io::Result<()>;
    /// Its second half: the outcome of the sync begun, once it has ended.
    /// `None` while it is under way, which only `wait` false answers, and
    /// where none was begun. With `wait` the caller waits for its end.
    fn copies_synced(&mut self, wait: bool) -> Option<io::Result<()>>;
    /// [`Local::release`].
    fn release(&mut self, number: u64) -> Released;
    /// [`Local::name_committed`].
    fn name_committed(&mut self, number: u64, group: u64) -> bool;
    /// [`Local::abandon_all`].
    fn abandon_all(&mut self) -> Vec<u64>;
    /// [`Local::rewind_drops`]. By default 0: a store that sees no
    /// rewind.
    fn rewind_drops(&mut self) -> u64 {
        0
    }
    /// The store's count of cuts now ([`CutsNow`]), for the daemon's
    /// channel: not one of the uploader's calls, but asked at the desk
    /// beside them (`Desk::cuts_now`). It reads the store's state in
    /// memory, and waits on nothing.
    fn cuts(&mut self) -> CutsNow;
    /// The volume from block `first` on, as many blocks as `buf` holds,
    /// as the store holds it now, for the daemon's channel (`read`,
    /// M3.3): not one of the uploader's calls, but asked at the desk
    /// beside them (`Desk::read_now`). `Ok(false)`: nothing was read,
    /// since a write not yet completed overlaps the range and the read
    /// would see it in part; the desk asks again after the next turn
    /// (`InPlace::read_volume`). A range past the volume's end, or a
    /// buffer of no block, is refused with `InvalidInput`.
    fn read_volume(&mut self, first: u64, buf: &mut Buf) -> io::Result<bool>;
    /// The read of `count` blocks from block `first` that
    /// [`Store::read_volume`] was asked is no longer wanted: its asker
    /// stopped waiting, and the desk dropped it (M3.1c). A store that
    /// keeps something for a read asked again (a `cache` volume's
    /// awaited ranges, `InPlace::forget_volume_read`) lets it go; by
    /// default nothing is kept, and nothing is forgotten.
    fn forget_read(&mut self, first: u64, count: u64) {
        let _ = (first, count);
    }
    /// [`Local::change_base`], its first half: record `change` and begin
    /// the header's sync. An error is the change's outcome, and nothing
    /// waits. A store of a volume that is not `cache` is never asked,
    /// since its cuts carry no [`CacheBase`]; by default it refuses.
    fn begin_change_base(&mut self, change: BaseChange) -> io::Result<()> {
        let _ = change;
        Err(not_cache())
    }
    /// Its second half, as [`Store::copies_synced`]: `None` while the
    /// sync is under way (only `wait` false answers so) and where none
    /// was begun.
    fn base_changed(&mut self, wait: bool) -> Option<io::Result<()>> {
        let _ = wait;
        None
    }
    /// [`Local::base_recorded`]. By default `None`.
    fn base_recorded(&mut self) -> Option<CacheBase> {
        None
    }
    /// [`Local::allow_eviction`]. By default nothing: a volume that is
    /// not `cache` evicts nothing.
    fn allow_eviction(&mut self, allowed: bool) {
        let _ = allowed;
    }
    /// [`Local::check_pending`]. By default nothing.
    fn check_pending(&mut self, pending: bool) {
        let _ = pending;
    }

    /// Whether a scrub of the pool runs, as the agent says on the
    /// daemon's channel (`scrub running=yes|no`, M3.8 step 6b): not one
    /// of the uploader's calls, but asked at the desk beside them
    /// (`Desk::scrub_now`). While one runs a `cache` volume passes its
    /// misses through: fetched, returned, not stored
    /// (`InPlace::pass_scrub_through`). In memory only, and waits on
    /// nothing. By default nothing: a volume that is not `cache` has no
    /// miss.
    fn pass_scrub_through(&mut self, running: bool) {
        let _ = running;
    }
}

/// The refusal of a base change on a volume that is not `cache`.
pub(crate) fn not_cache() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "the volume is not a cache volume",
    )
}

/// A sync waited for that found none under way.
pub(crate) fn not_ended() -> io::Error {
    io::Error::other("the sync of the copies did not end")
}

impl<S: Store> Local for S {
    async fn uploadable(&mut self) -> Option<Uploadable> {
        Store::uploadable(self)
    }

    async fn read(&mut self, number: u64, from: u64, mut buf: Buf) -> (Buf, io::Result<CutSlice>) {
        let read = Store::read(self, number, from, &mut buf);
        (buf, read)
    }

    async fn sync_copies(&mut self, number: u64) -> io::Result<()> {
        Store::begin_sync_copies(self, number)?;
        Store::copies_synced(self, true).unwrap_or_else(|| Err(not_ended()))
    }

    async fn release(&mut self, number: u64) -> Released {
        Store::release(self, number)
    }

    async fn name_committed(&mut self, number: u64, group: u64) -> bool {
        Store::name_committed(self, number, group)
    }

    async fn abandon_all(&mut self) -> Vec<u64> {
        Store::abandon_all(self)
    }

    async fn rewind_drops(&mut self) -> u64 {
        Store::rewind_drops(self)
    }

    async fn change_base(&mut self, change: BaseChange) -> io::Result<()> {
        Store::begin_change_base(self, change)?;
        Store::base_changed(self, true).unwrap_or_else(|| Err(not_ended()))
    }

    async fn base_recorded(&mut self) -> Option<CacheBase> {
        Store::base_recorded(self)
    }

    async fn allow_eviction(&mut self, allowed: bool) {
        Store::allow_eviction(self, allowed);
    }

    async fn check_pending(&mut self, pending: bool) {
        Store::check_pending(self, pending);
    }
}

impl<D: Dir> Store for InPlace<D> {
    fn uploadable(&mut self) -> Option<Uploadable> {
        let first = *self.held_cuts().first()?;
        if first.phase != CutPhase::Uploading {
            return None;
        }
        Some(Uploadable {
            state: self.cut_state_id()?,
            number: first.number,
            group: first.state.txg,
            whole: self.cut_is_whole(first.number),
            itself: first.itself,
            base: self.committed_cut(),
            cache: Store::base_recorded(self),
            rewound: InPlace::cuts(self).rewound,
            rewind_drops: InPlace::rewind_drops(self),
        })
    }

    fn read(&mut self, number: u64, from: u64, buf: &mut Buf) -> io::Result<CutSlice> {
        self.read_cut_from(number, from, buf)
    }

    fn read_volume(&mut self, first: u64, buf: &mut Buf) -> io::Result<bool> {
        InPlace::read_volume(self, first, buf)
    }

    fn forget_read(&mut self, first: u64, count: u64) {
        InPlace::forget_volume_read(self, first, count);
    }

    fn begin_sync_copies(&mut self, number: u64) -> io::Result<()> {
        self.sync_cut_copies(number)
    }

    fn copies_synced(&mut self, wait: bool) -> Option<io::Result<()>> {
        self.cut_copies_synced(wait)
    }

    fn release(&mut self, number: u64) -> Released {
        if !self.release_cut(number) {
            return Released::Gone;
        }
        // True from `release_cut` says that it was the cut being
        // uploaded, not that it went: a failed write of the map keeps it.
        if self.held_cuts().iter().any(|cut| cut.number == number) {
            Released::Kept
        } else {
            Released::LetGo
        }
    }

    fn name_committed(&mut self, number: u64, group: u64) -> bool {
        self.name_committed_cut(number, group)
    }

    fn abandon_all(&mut self) -> Vec<u64> {
        self.abandon_all_cuts()
    }

    fn rewind_drops(&mut self) -> u64 {
        InPlace::rewind_drops(self)
    }

    fn begin_change_base(&mut self, change: BaseChange) -> io::Result<()> {
        self.change_cache_base(change)
    }

    fn base_changed(&mut self, wait: bool) -> Option<io::Result<()>> {
        self.cache_base_changed(wait)
    }

    fn base_recorded(&mut self) -> Option<CacheBase> {
        self.cache_base().map(|base| CacheBase {
            base,
            pending: self.cache_pending(),
            rebased: self.cache_rebased(),
        })
    }

    fn allow_eviction(&mut self, allowed: bool) {
        self.allow_cache_eviction(allowed);
    }

    fn check_pending(&mut self, pending: bool) {
        self.uploader_check_pending(pending);
    }

    fn pass_scrub_through(&mut self, running: bool) {
        InPlace::pass_scrub_through(self, running);
    }

    fn cuts(&mut self) -> CutsNow {
        let cuts = InPlace::cuts(self);
        CutsNow {
            state: self.cut_state_id(),
            count: cuts.count,
            newest: cuts.newest,
            rewound: cuts.rewound,
        }
    }
}
