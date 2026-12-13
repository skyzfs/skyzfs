//! Eviction of a bounded `cache` volume (M3 notes, "M3.8: design note",
//! item 1, points 2, 3, 4, 8 and 9; N1's eviction; build step 4): CLOCK
//! over the present map's chunks, the candidate test, N1's order, the
//! passes, and the check before a write that allocates.
//!
//! # CLOCK
//!
//! One reference bit a slot of the present map, in memory only (the
//! slot's flags word in the file stays unused): set by a read served
//! from the image, a write and a fill ([`InPlace::touch`]). The hand
//! walks the slots of the map in slot order, and keeps its place from
//! one pass to the next. A chunk is a **candidate** only if N1 says it
//! is evictable ([`InPlace::candidate`]):
//!
//! - it is not a label's chunk (the first and last 512 KiB);
//! - no region of the intent map it touches is named: it holds what
//!   the newest committed cut holds, and no held cut nor the open map
//!   holds a block of it (the regions of cuts taken and not committed,
//!   held for upload, are named);
//! - no request on it is in flight or waiting: on the threads, deferred,
//!   waiting for the intent map, held for space, waiting for a fetch;
//! - no fetch under way covers a block of it, whatever asked for it (a
//!   read of the kernel's, the channel's, the read-ahead): the fetch
//!   reads the base it was begun on, and its fill, at its end, writes
//!   that into the blocks that are absent then. Were the chunk evicted
//!   meanwhile, a block written since, and committed in a newer base,
//!   would be filled with the old base's content (R9; #248's review,
//!   blocker 1). Coding's choice over dropping the fill of evicted
//!   blocks: the smaller rule, and the fill stays as it is;
//! - eviction is allowed ([`InPlace::allow_cache_eviction`], from the
//!   uploader's check);
//! - the present map's synced base is the base its absent blocks are
//!   fetched from (B3: [`super::present::PresentMap::synced_base`]).
//!   Kept as a guard, but no test can make it refuse: a pass walks only
//!   while the map's file is idle ([`InPlace::map_file_idle`]), and a
//!   change of the base keeps the file busy from the write of its
//!   header to the end of that header's sync, which makes the synced
//!   base the base (a failed sync fails the volume). So the planted
//!   defect "B3's check removed" fails no test, and none is built;
//! - while a sync of the image is under way, no mark of it is
//!   tentative. Coding's reading, not the note's: that sync took the
//!   tentative bits as they were when it began
//!   ([`super::present::Firming`]), and would make firm, when it ends,
//!   a bit set again after an eviction that it did not cover. With no
//!   such sync under way a tentative chunk is a candidate: the eviction
//!   clears its marks before its punch as for any other, and ZFS sends
//!   no flush while a write of its is held by the bound, so a rule that
//!   waited for the next flush would hold that write for good when
//!   every evictable chunk had been filled since the last flush (#248's
//!   review, blocker 2).
//!
//! A candidate whose bit is set has it cleared and is passed; one whose
//! bit is clear is evicted.
//!
//! # N1's order
//!
//! For each chunk evicted: its marks are cleared in memory (a read of it
//! fetches from then on), the map's pages are written, the map's file is
//! synced, and only then is the chunk punched ([`File::deallocate`]).
//! The chunks a step evicts are cleared together, written together, and
//! covered by one sync before any is punched. The sync is made on the
//! queue's thread, and only while the map's file has no other sync
//! under way (a flush's, or a change of the base): coding's choice, so
//! that the eviction is whole within one call and no request can come
//! between its clear and its punch; requests that overlap the chunk
//! cannot come in between, which N1 asks of the overlap rule. A death
//! anywhere in it leaves the chunk present with its blocks (a power cut
//! keeps the mark or loses the page, and the image is whole until the
//! punch) or absent (the mark's clear is durable before the punch), and
//! an absent block is fetched from the base, which holds what the chunk
//! held. A failed write or sync of the map fails the volume, as for a
//! flush; so does a failed punch, other than one the file system does
//! not offer (the blocks then stay allocated: only space is lost).
//!
//! # The passes
//!
//! Against the image's share of the bound (the bound less the copies'
//! bound and the state): a pass starts when the image's used bytes reach
//! 95 % of the share, or when it is woken; it stops at 90 %, or after a
//! whole turn of the hand in which no candidate was found. A turn that
//! only cleared reference bits found candidates, so the pass goes on.
//! Nor does it stop at 90 % before it has freed as much as used is over
//! the bound, counting what the writes held by the bound would add
//! (coding's reading of "held only briefly, until a pass evicts": the
//! copies or the state past their terms can keep the volume over its
//! bound with the image under 90 % of its share, and a held write goes
//! on at the punch that makes room for it). Stopped, it waits to be woken: by a release of a
//! cut, by an `allow_cache_eviction(true)`, by a write held by the bound,
//! and, while writes are held by the bound, by the free-space timer; or
//! by the image's used bytes reaching 95 % again, once they have been
//! under it. The free-space and ENOSPC holds wake no pass.
//!
//! A step of a pass evicts at most [`EVICT_BATCH`] chunks, and visits
//! at most [`EVICT_VISITS`] slots, so that the queue's thread is not
//! held long, by the evictions nor by a turn that finds no candidate in
//! a large table; the pass stays on, and `serve` turns the queue's
//! thread again at once while it does ([`InPlace::evicting`]). The
//! hand, the slots walked in the turn and whether it found a candidate
//! are kept from one step to the next, so the pass still stops only
//! after a whole turn with no candidate. A chunk batched in a step is
//! not batched nor counted again when the hand comes back to it in the
//! same step (#248's review, blocker 3). Each punch runs the held
//! writes again.
//!
//! What the benchmark is to measure of a step (not built here): the
//! queue's thread is held, for each step that evicts, by the write of
//! the map's pages, one sync of `present.map` and up to [`EVICT_BATCH`]
//! punches. The figures: a step's length with a full batch of 64
//! chunks on the target's file system, and the requests' p99 latency
//! with passes running against the same load without; they say whether
//! 64 is the batch.
//!
//! # The kill points (test build)
//!
//! `skyzfsd serve --kill-at-evict POINT:N` (M3.8, step 4b) kills the
//! daemon inside an eviction, where a rig cannot by timing, so that it
//! can start the volume again and read every block. The points are
//! N1's operations, in their order:
//!
//! - `mark`: an eviction has cleared its chunks' marks in memory, and
//!   its write of the map's pages has not begun;
//! - `page`: the write of the map's pages has come back, and the map's
//!   sync has not begun;
//! - `sync`: the map's sync has come back, and no chunk is punched;
//! - `punch`: a chunk's punch has come back (one the file system does
//!   not offer counts as come back), and the next has not begun.
//!
//! `mark`, `page` and `sync` count evictions (the steps of a pass that
//! evict a batch), `punch` counts chunks over every eviction; each from
//! 1 at the start, and only an operation that came back is counted: a
//! write or a sync that fails fails the volume and is no point reached.
//! The Nth time the point named is reached, the store calls the hook
//! with what it reached (`page:2: eviction 2 wrote the map's pages`),
//! once: the daemon's says so on standard error and sends itself
//! SIGKILL (`InPlace::kill_at_evict` arms it). In a default build the
//! hook cannot be armed, and reaching a point does nothing.
//!
//! # The check before a write that allocates
//!
//! Point 4, before the free-space check of `space.rs`
//! ([`InPlace::bound_check`]): on a bounded `cache` volume, a write that
//! allocates and that would take used past the bound (used plus what
//! its marks add) is **of the fallback** where the regions written
//! since the last committed cut, its own counted where not named yet,
//! exceed the share: it goes past the bound, and nothing since-cut is
//! evicted. Otherwise it is held by **the bound's hold** and wakes a
//! pass; it goes on at the punch that makes room, or, while eviction is
//! not allowed, once it is allowed or a release makes room. While
//! eviction is not allowed and no check of the uploader will come to
//! allow it (no cut is held, or the upload driver has said that it has
//! no check to come, [`InPlace::uploader_check_pending`]: from a start
//! until it says one is, and once it rests for good), nothing can free
//! space, so such a write goes past the bound as the fallback's
//! (`cache_past_bound`, `cache_overshoot`, the line) and into the
//! reserve as it, so that its group can finish; ENOSPC's hold still
//! stops it (the lead's rulings on #257's reviews). A release that
//! leaves no cut held, and the driver's word that no check is to come,
//! try a held write again, and it goes on so. A
//! volume that holds no cuts (no intent map) has no since-cut regions
//! to tell and nothing it may evict (no upload allows it): its writes
//! go past the bound as the fallback's. Fills are not checked (point
//! 9). After a mismatch every region is named until the delta commits
//! ([`InPlace::name_every_region_at_mismatch`], point 9), so writes past
//! the bound go by the fallback meanwhile.

use std::io;

use skyzfs_blk::{Op, BLOCK_SIZE};

use super::present::CHUNK_BLOCKS;
use super::space::Hold;
use super::{blocks_of, mutation_span, InPlace};
use crate::io::{Dir, File};

/// The most chunks one step of a pass evicts: one sync of the map
/// covers them.
pub(crate) const EVICT_BATCH: usize = 64;

/// The most slots one step of a pass visits: a turn that finds no
/// candidate in a large table is walked over several steps, so that the
/// queue's thread is not held for the whole table. The turn's count of
/// slots walked and whether it found a candidate are kept from one
/// step to the next, so a pass still stops only after a whole turn with
/// no candidate.
pub(crate) const EVICT_VISITS: usize = 4096;

/// The first and the last bytes of the volume that are a label's, and
/// are never evicted (N3: the four labels are pinned).
const LABEL_BYTES: u64 = 512 << 10;

/// Defects of eviction, for the tests that show each rule is tested
/// (kept apart from [`super::Mutants`], whose bits are nearly all
/// taken). Planted by [`InPlace::plant_eviction`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct EvictMutants(pub(crate) u64);

impl EvictMutants {
    /// The punch before the map's sync (N1's order broken).
    pub(crate) const PUNCH_BEFORE_SYNC: u64 = 1 << 0;
    /// A chunk whose intent region is named is a candidate.
    pub(crate) const NAMED_EVICTED: u64 = 1 << 1;
    /// A chunk is a candidate while eviction is not allowed.
    pub(crate) const NOT_ALLOWED_EVICTED: u64 = 1 << 2;
    /// A label's chunk is a candidate.
    pub(crate) const LABEL_EVICTED: u64 = 1 << 3;
    /// A chunk with a request on it in flight or waiting is a candidate.
    pub(crate) const IN_FLIGHT_EVICTED: u64 = 1 << 4;
    /// A pass stops after a turn in which nothing was evicted, though it
    /// found candidates (their bits only cleared).
    pub(crate) const STOPS_WITHOUT_EVICTION: u64 = 1 << 5;
    /// Each pass starts the hand at slot 0: the hand does not advance
    /// from one pass to the next.
    pub(crate) const HAND_FROM_START: u64 = 1 << 6;
    /// A read served from the image sets no reference bit.
    pub(crate) const NO_REF_ON_READ: u64 = 1 << 7;
    /// A write sets no reference bit.
    pub(crate) const NO_REF_ON_WRITE: u64 = 1 << 8;
    /// A fill sets no reference bit.
    pub(crate) const NO_REF_ON_FILL: u64 = 1 << 9;
    /// A pass goes on evicting below 90 % of the share.
    pub(crate) const PAST_TARGET: u64 = 1 << 10;
    /// A write held by the bound wakes no pass.
    pub(crate) const HELD_WRITE_NO_WAKE: u64 = 1 << 11;
    /// The candidate test asks the open map of the cut state (what
    /// changed since the newest held cut) instead of the intent map: the
    /// regions of cuts held for upload are evicted.
    pub(crate) const HELD_CUTS_EVICTED: u64 = 1 << 12;
    /// A write held for free space wakes a pass.
    pub(crate) const FREE_SPACE_WAKES: u64 = 1 << 13;
    /// A chunk that a fetch under way covers is a candidate.
    pub(crate) const FETCH_EVICTED: u64 = 1 << 14;
    /// A chunk with a tentative mark is no candidate, whether or not a
    /// sync of the image is under way.
    pub(crate) const TENTATIVE_REFUSED: u64 = 1 << 15;
    /// A chunk with a tentative mark is a candidate while a sync of the
    /// image is under way.
    pub(crate) const TENTATIVE_EVICTED: u64 = 1 << 16;
    /// A chunk batched in a step is batched and counted again when the
    /// hand comes back to it in the same step.
    pub(crate) const COUNTED_TWICE: u64 = 1 << 17;
    /// A step walks the hand with no bound on the slots it visits.
    pub(crate) const VISITS_UNBOUNDED: u64 = 1 << 18;
    /// The requests busy on the threads are left out of those in flight:
    /// a chunk under one is a candidate.
    pub(crate) const BUSY_LEFT_OUT: u64 = 1 << 19;
    /// Whether the turn under way found a candidate is forgotten at each
    /// step: a turn walked over several steps ends as if it found none.
    pub(crate) const FOUND_RESET_EACH_STEP: u64 = 1 << 20;
    /// No write is of the fallback: one that would go past the bound is
    /// held by the bound instead (`serve --plant no-fallback`, step 4c).
    pub(crate) const NO_FALLBACK: u64 = 1 << 21;
    /// No pass ever starts (`serve --plant no-evict`, step 4c).
    pub(crate) const NO_PASS: u64 = 1 << 22;
    /// The punches before the map's pages are written and synced: N1's
    /// order broken so that a kill alone, at `--kill-at-evict punch:N`,
    /// leaves a chunk present in the map and punched in the image
    /// (`serve --plant punch-first`, step 4c).
    pub(crate) const PUNCH_BEFORE_PAGES: u64 = 1 << 23;
    /// An eviction's batch is not added to the chunks evicted since the
    /// start (the status's `cache_evicted`, step 4c).
    pub(crate) const EVICTED_NOT_COUNTED: u64 = 1 << 24;
    /// The passes since the start (the status's `cache_passes`, step 4c)
    /// count each step of a pass, not each pass.
    pub(crate) const PASSES_PER_STEP: u64 = 1 << 25;
    /// A release of a cut wakes no pass (step 5).
    pub(crate) const RELEASE_NO_WAKE: u64 = 1 << 26;
    /// A write of the fallback is held by the bound instead (step 5).
    pub(crate) const FALLBACK_HOLDS: u64 = 1 << 27;
    /// While writes go by the fallback, a chunk whose intent region is
    /// named is a candidate: the fallback evicts since-cut regions
    /// (step 5).
    pub(crate) const FALLBACK_EVICTS: u64 = 1 << 28;
    /// A mismatch names no region in the intent map (step 5, point 9).
    pub(crate) const MISMATCH_UNNAMED: u64 = 1 << 29;
    /// With eviction not allowed and no cut held, a write that the
    /// bound would hold is held all the same, though no check of the
    /// uploader will come to let it go (step 5, the lead's ruling on
    /// #257's review).
    pub(crate) const UNCUT_HELD: u64 = 1 << 30;
    /// With eviction not allowed, a write that the bound would hold
    /// goes past the bound even where a cut is held and the uploader's
    /// check of it is to come (step 5).
    pub(crate) const CUT_HELD_PAST_BOUND: u64 = 1 << 31;
    /// A write past the bound with no check to come is held for free
    /// space under the reserve, not let into it as a write of the
    /// fallback is (step 5).
    pub(crate) const NO_CHECK_OUT_OF_RESERVE: u64 = 1 << 32;
    /// A release while eviction is not allowed runs the held writes not
    /// again (step 5).
    pub(crate) const RELEASE_UNALLOWED_NO_RERUN: u64 = 1 << 33;
    /// With eviction not allowed and a cut held, a write that the bound
    /// would hold is held all the same though the driver said no check
    /// is to come (step 5, the lead's ruling on #257's re-review).
    pub(crate) const UNPENDING_HELD: u64 = 1 << 34;
    /// The driver's word that no check is to come runs the held writes
    /// not again (step 5).
    pub(crate) const UNPENDING_NO_RERUN: u64 = 1 << 35;

    pub(crate) fn has(self, flag: u64) -> bool {
        self.0 & flag != 0
    }
}

/// A point of an eviction at which the test build's hook kills: see
/// "The kill points" in the documentation of `inplace/evict.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvictPoint {
    /// The marks of an eviction's chunks cleared in memory, before the
    /// map's pages are written.
    Mark,
    /// The map's pages written, before its sync.
    Page,
    /// The map synced, before the first punch.
    Sync,
    /// A chunk punched.
    Punch,
}

impl EvictPoint {
    /// The point's name, as `serve --kill-at-evict` takes it.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn name(self) -> &'static str {
        match self {
            EvictPoint::Mark => "mark",
            EvictPoint::Page => "page",
            EvictPoint::Sync => "sync",
            EvictPoint::Punch => "punch",
        }
    }
}

/// What the kill point does once reached, given what was reached
/// (`page:2: eviction 2 wrote the map's pages, ...`).
#[cfg(any(test, feature = "test-hooks"))]
pub type EvictDie = Box<dyn FnOnce(&str) + Send>;

/// The test build's kill point of eviction, armed or not, and how many
/// times each point has been reached since the start. Empty in a
/// default build, where reaching a point does nothing.
#[derive(Default)]
pub(super) struct KillPoint {
    /// The point, its N, and the hook until it is called.
    #[cfg(any(test, feature = "test-hooks"))]
    armed: Option<(EvictPoint, u64, Option<EvictDie>)>,
    /// The times each point has been reached, by [`EvictPoint`].
    #[cfg(any(test, feature = "test-hooks"))]
    reached: [u64; 4],
}

impl KillPoint {
    /// `point` is reached; `what` says what was reached, given the
    /// eviction's number. The Nth time the armed point is reached, its
    /// hook is called.
    #[cfg_attr(not(any(test, feature = "test-hooks")), allow(unused_variables))]
    fn reached(&mut self, point: EvictPoint, what: impl FnOnce(u64) -> String) {
        #[cfg(any(test, feature = "test-hooks"))]
        {
            let index = point as usize;
            self.reached[index] += 1;
            let count = self.reached[index];
            let eviction = self.reached[EvictPoint::Mark as usize];
            if let Some((armed, n, die)) = &mut self.armed {
                if *armed == point && *n == count {
                    if let Some(die) = die.take() {
                        die(&format!("{}:{count}: {}", point.name(), what(eviction)));
                    }
                }
            }
        }
    }
}

/// Why a reference bit is set: for the defects that leave one out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Touch {
    /// A read served from the image.
    Read,
    /// A write or a write-zeroes.
    Write,
    /// A fill of fetched blocks.
    Fill,
}

/// What the check before a write that allocates says of it (point 4,
/// checks 4.1 to 4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BoundCheck {
    /// Within the bound, or no bound to check: on to the free-space
    /// check.
    Within,
    /// Over the bound, the since-cut regions above the share: the
    /// fallback, past the bound.
    Fallback,
    /// Over the bound, the since-cut regions within the share: the
    /// bound's hold.
    Held,
    /// Over the bound, the since-cut regions within the share, but
    /// eviction is not allowed and no check of the uploader will come
    /// to allow it (no cut is held, or the driver said no check is to
    /// come): nothing can free space, so the write goes past the bound
    /// as the fallback's, counted and said as it, and into the reserve
    /// as it, so that its group can finish (the lead's rulings on
    /// #257's review).
    NoCheck,
}

/// CLOCK's hand, its bits and its passes, kept by a `cache` volume's
/// store.
#[derive(Debug, Default)]
pub(crate) struct Clock {
    /// The reference bits, a bit a slot of the present map.
    referenced: Vec<u64>,
    /// The slot the hand is at.
    hand: usize,
    /// A pass is on.
    on: bool,
    /// The image's used bytes have been under 95 % of the share since
    /// the last pass: reaching it starts one.
    armed: bool,
    /// A pass is to start whatever the used bytes.
    woken: bool,
    /// Slots walked in the turn under way.
    walked: usize,
    /// A candidate was found in the turn under way.
    found: bool,
    /// Chunks evicted in the turn under way.
    turn_evicted: u64,
    /// The candidates' bytes counted in the turn under way.
    turn_bytes: u64,
    /// The candidates' bytes at the hand's last whole turn (the
    /// status's `cache_evictable`).
    evictable: u64,
    /// The last allocating write went by the fallback.
    in_fallback: bool,
    /// Times the fallback was entered since the start.
    past_bound: u64,
    /// Chunks evicted since the start.
    evicted: u64,
    /// Passes begun since the start.
    passes: u64,
    /// The most slots a step visits, where the tests set one other than
    /// [`EVICT_VISITS`].
    visit_limit: Option<usize>,
    pub(crate) mutants: EvictMutants,
}

impl Clock {
    /// A clock with no pass on, which the image's used bytes reaching
    /// 95 % of the share start.
    pub(crate) fn new() -> Self {
        Self {
            armed: true,
            ..Self::default()
        }
    }

    fn is_set(&self, index: usize) -> bool {
        self.referenced
            .get(index / 64)
            .is_some_and(|word| word & (1 << (index % 64)) != 0)
    }

    fn set(&mut self, index: usize) {
        let word = index / 64;
        if self.referenced.len() <= word {
            self.referenced.resize(word + 1, 0);
        }
        self.referenced[word] |= 1 << (index % 64);
    }

    fn clear(&mut self, index: usize) {
        if let Some(word) = self.referenced.get_mut(index / 64) {
            *word &= !(1 << (index % 64));
        }
    }

    /// A turn of the hand begins.
    fn begin_turn(&mut self) {
        self.walked = 0;
        self.found = false;
        self.turn_evicted = 0;
        self.turn_bytes = 0;
    }
}

/// Eviction's figures, for the status and the tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EvictFigures {
    /// The candidates' bytes at the hand's last whole turn.
    pub evictable: u64,
    /// Times the fallback was entered since the start.
    pub past_bound: u64,
    /// Chunks evicted since the start.
    pub evicted: u64,
    /// Passes begun since the start.
    pub passes: u64,
    /// Whether a pass is on.
    pub on: bool,
}

impl<D: Dir> InPlace<D> {
    /// Plant `mutants` of eviction, for the tests.
    #[cfg(test)]
    pub(crate) fn plant_eviction(&mut self, mutants: u64) {
        if let Some(cache) = &mut self.cache {
            cache.clock.mutants = EvictMutants(mutants);
        }
    }

    /// The test build's kill point (`serve --kill-at-evict POINT:N`):
    /// `die` is called the `n`th time `point` is reached, from 1, and
    /// then never again. See "The kill points" in the documentation of
    /// `inplace/evict.rs`.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn kill_at_evict(&mut self, point: EvictPoint, n: u64, die: EvictDie) {
        self.evict_kill.armed = Some((point, n, Some(die)));
    }

    /// The kill point armed, and its N.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn kill_at_evict_armed(&self) -> Option<(EvictPoint, u64)> {
        self.evict_kill
            .armed
            .as_ref()
            .map(|&(point, n, _)| (point, n))
    }

    fn evict_mutants(&self) -> EvictMutants {
        self.cache
            .as_ref()
            .map_or(EvictMutants::default(), |cache| cache.clock.mutants)
    }

    /// Set the reference bit of each chunk with a slot that `len` bytes
    /// at `offset` touch, for `why` (point 2).
    pub(super) fn touch(&mut self, offset: u64, len: u64, why: Touch) {
        let Some(cache) = &mut self.cache else {
            return;
        };
        let left_out = match why {
            Touch::Read => EvictMutants::NO_REF_ON_READ,
            Touch::Write => EvictMutants::NO_REF_ON_WRITE,
            Touch::Fill => EvictMutants::NO_REF_ON_FILL,
        };
        if cache.clock.mutants.has(left_out) || len == 0 {
            return;
        }
        let (first, count) = blocks_of(offset, len);
        for chunk in first / CHUNK_BLOCKS..=(first + count - 1) / CHUNK_BLOCKS {
            if let Some(index) = cache.map.slot_of(chunk) {
                cache.clock.set(index);
            }
        }
    }

    /// The image's used bytes and its share of the bound: the bound
    /// less the copies' bound and the state. `None` on an unbounded or
    /// a `complete` volume.
    fn image_and_share(&self) -> Option<(u64, u64)> {
        let bound = self.cache.as_ref()?.bound?;
        let (image, _, state) = self.used_by_kind()?;
        let share = bound
            .bytes
            .saturating_sub(super::state::default_bound(self.geometry.size_bytes()))
            .saturating_sub(state);
        Some((image, share))
    }

    /// The bytes of the regions written since the last committed cut,
    /// with those `first..first + count` would add where not named yet;
    /// `None` where the store keeps no intent map.
    fn since_cut(&self, first: u64, count: u64) -> Option<u64> {
        let intent = self.intent.as_ref()?;
        let region = intent.map.shape().region_blocks * BLOCK_SIZE;
        Some(
            (intent.map.named_count() + intent.map.unnamed_of(first, count)).saturating_mul(region),
        )
    }

    /// The check before a write that allocates, checks 4.1 to 4.3
    /// (point 4): see the [module documentation](self). A write that
    /// allocates nothing, or one on a volume with no bound, is within.
    pub(super) fn bound_check(&self, op: &Op) -> BoundCheck {
        let (Some(cache), Some((offset, len))) = (&self.cache, mutation_span(op)) else {
            return BoundCheck::Within;
        };
        let Some(bound) = cache.bound else {
            return BoundCheck::Within;
        };
        if !self.allocates(op) {
            return BoundCheck::Within;
        }
        let Some((image, copies, state)) = self.used_by_kind() else {
            return BoundCheck::Within;
        };
        let (first, count) = blocks_of(offset, len);
        let used = image + copies + state + cache.map.used_by_marking(first, count);
        if used <= bound.bytes {
            return BoundCheck::Within;
        }
        if cache.clock.mutants.has(EvictMutants::NO_FALLBACK) {
            return BoundCheck::Held;
        }
        let Some(since_cut) = self.since_cut(first, count) else {
            return BoundCheck::Fallback;
        };
        let share = self.image_and_share().map_or(0, |(_, share)| share);
        if since_cut > share && !cache.clock.mutants.has(EvictMutants::FALLBACK_HOLDS) {
            BoundCheck::Fallback
        } else if self.no_check_to_come() {
            BoundCheck::NoCheck
        } else {
            BoundCheck::Held
        }
    }

    /// Whether nothing will let a write held by the bound go: eviction
    /// is not allowed, and no check of the uploader will come to allow
    /// it. None comes where no cut is held (a cut whose flush is under
    /// way counts as held: a flush does not wait for a held write, and
    /// the cut is then uploaded), and none where the driver has not
    /// said one is to come ([`InPlace::uploader_check_pending`]): from
    /// a start until its first step, and once it rests for good, as
    /// after a check that found head not descending from the base,
    /// with the checked cut still held. The uploader also turns
    /// eviction off and then lets go a `cache` cut whose commit does
    /// not descend from the base.
    fn no_check_to_come(&self) -> bool {
        let Some(cache) = &self.cache else {
            return false;
        };
        if cache.eviction_allowed {
            return false;
        }
        let m = cache.clock.mutants;
        if self.held_cuts().is_empty() {
            return !m.has(EvictMutants::UNCUT_HELD);
        }
        m.has(EvictMutants::CUT_HELD_PAST_BOUND)
            || (!cache.check_pending && !m.has(EvictMutants::UNPENDING_HELD))
    }

    /// Whether a write that `check` found goes into the reserve, not held
    /// for free space (point 4.4, Q2): a write of the fallback does, and
    /// so does one with no check to come, so that its group can finish
    /// (the lead's ruling on #257's re-review, B2); ENOSPC's hold still
    /// stops it.
    pub(super) fn goes_into_reserve(&self, check: BoundCheck) -> bool {
        match check {
            BoundCheck::Fallback => true,
            BoundCheck::NoCheck => !self
                .evict_mutants()
                .has(EvictMutants::NO_CHECK_OUT_OF_RESERVE),
            BoundCheck::Within | BoundCheck::Held => false,
        }
    }

    /// Whether the driver's word that no check is to come runs the held
    /// writes again: always, but under the defect.
    pub(super) fn unpending_reruns_held(&self) -> bool {
        !self.evict_mutants().has(EvictMutants::UNPENDING_NO_RERUN)
    }

    /// Whether a release runs the held writes again (point 6): always,
    /// but under the defect, which skips it while eviction is not
    /// allowed.
    pub(super) fn release_reruns_held(&self) -> bool {
        !(self
            .evict_mutants()
            .has(EvictMutants::RELEASE_UNALLOWED_NO_RERUN)
            && self.cache_eviction_allowed() == Some(false))
    }

    /// A write that allocates was checked (point 4): the fallback's
    /// accounting, entered once until a write is within the bound again
    /// (`cache_past_bound`, and its line); a write held by the bound
    /// wakes a pass.
    pub(super) fn bound_checked(&mut self, check: BoundCheck) {
        let said = match check {
            BoundCheck::Fallback | BoundCheck::NoCheck
                if self
                    .cache
                    .as_ref()
                    .is_some_and(|cache| !cache.clock.in_fallback) =>
            {
                Some(self.fallback_said(check))
            }
            _ => None,
        };
        let Some(cache) = &mut self.cache else {
            return;
        };
        match check {
            BoundCheck::Within => cache.clock.in_fallback = false,
            BoundCheck::Fallback | BoundCheck::NoCheck => {
                if !cache.clock.in_fallback {
                    cache.clock.in_fallback = true;
                    cache.clock.past_bound += 1;
                }
            }
            BoundCheck::Held => {
                cache.clock.in_fallback = false;
                if !cache.clock.mutants.has(EvictMutants::HELD_WRITE_NO_WAKE) {
                    cache.clock.woken = true;
                }
            }
        }
        if let Some(said) = said {
            self.space.say(said);
        }
    }

    /// The line said at entering the fallback (item 2), by `check`.
    fn fallback_said(&self, check: BoundCheck) -> String {
        let bound = self
            .cache
            .as_ref()
            .and_then(|cache| cache.bound)
            .map_or(0, |bound| bound.bytes);
        let share = self.image_and_share().map_or(0, |(_, share)| share);
        let since_cut = self.since_cut(0, 0);
        if check == BoundCheck::NoCheck {
            return format!(
                "writes go past the bound of {bound} bytes on this cache volume: eviction is \
                 not allowed, and no cut is held or the uploader has no check of one to come, \
                 so no check will allow it (the fallback; cache_past_bound, cache_overshoot). \
                 They go into the reserve, as the fallback's do"
            );
        }
        match since_cut {
            Some(since_cut) => format!(
                "writes go past the bound of {bound} bytes on this cache volume: the regions \
                 written since the last committed cut, {since_cut} bytes, are above the image's \
                 share of {share} bytes, and nothing written since that cut is evicted (the \
                 fallback; cache_past_bound, cache_overshoot)"
            ),
            None => format!(
                "writes go past the bound of {bound} bytes on this cache volume: it holds no \
                 cuts, so nothing of it can be evicted (the fallback; cache_past_bound, \
                 cache_overshoot)"
            ),
        }
    }

    /// A write was held for free space: it wakes no pass (point 3),
    /// but under the defect.
    pub(super) fn held_for_space_wakes(&mut self) {
        if let Some(cache) = &mut self.cache {
            if cache.clock.mutants.has(EvictMutants::FREE_SPACE_WAKES) {
                cache.clock.woken = true;
            }
        }
    }

    /// Wake the pass (point 3): a release, an `allow_cache_eviction(true)`,
    /// or the free-space timer while writes are held by the bound.
    pub(super) fn wake_pass(&mut self) {
        if let Some(cache) = &mut self.cache {
            cache.clock.woken = true;
        }
    }

    /// A release of a cut wakes the pass (point 3): the regions it
    /// clears may hold candidates now.
    pub(super) fn wake_pass_at_release(&mut self) {
        if !self.evict_mutants().has(EvictMutants::RELEASE_NO_WAKE) {
            self.wake_pass();
        }
    }

    /// A mismatch (point 9; M3.1c's delta rule), from
    /// [`InPlace::abandon_all_cuts`]: on a `cache` volume every region
    /// of the intent map is named, in memory, the pages to be written
    /// and synced before a write relies on them, as for any bit set
    /// ([`super::intent::IntentMap::set`], [`InPlace::name_in_intent`]).
    /// The row is not what the held cuts were made against, so no region
    /// is taken to hold what a committed cut holds: no chunk is a
    /// candidate, and a write past the bound goes on by the fallback
    /// (check 4.2) and is not held, until the delta, the next cut, of
    /// every present block, commits and its release clears the names.
    /// Without this, the bound's hold could hold a write of the group
    /// that the delta's cut waits for.
    pub(super) fn name_every_region_at_mismatch(&mut self) {
        if self.cache.is_none() || self.evict_mutants().has(EvictMutants::MISMATCH_UNNAMED) {
            return;
        }
        let blocks = self.geometry.size_bytes() / BLOCK_SIZE;
        if let Some(intent) = &mut self.intent {
            intent.map.set(0, blocks);
        }
    }

    /// The free-space timer's turn wakes the pass while a write is held
    /// by the bound (point 3).
    pub(super) fn wake_pass_if_bound_held(&mut self) {
        if self.space.holds(Hold::Bound) {
            self.wake_pass();
        }
    }

    /// Whether a label's bytes lie in chunk `chunk`.
    fn holds_a_label(&self, chunk: u64) -> bool {
        let size = self.geometry.size_bytes();
        let from = chunk * CHUNK_BLOCKS * BLOCK_SIZE;
        let to = from + CHUNK_BLOCKS * BLOCK_SIZE;
        from < LABEL_BYTES || to > size.saturating_sub(LABEL_BYTES)
    }

    /// The byte ranges of every request in flight or waiting, as
    /// `(from, to)`.
    fn requests_on(&self) -> Vec<(u64, u64)> {
        let span = |op: &Op| match op {
            Op::Read { offset, buf } => Some((*offset, *offset + buf.len() as u64)),
            op => mutation_span(op).map(|(offset, len)| (offset, offset + len)),
        };
        let mut ranges: Vec<(u64, u64)> = if self.evict_mutants().has(EvictMutants::BUSY_LEFT_OUT) {
            Vec::new()
        } else {
            self.busy
                .values()
                .map(|&(from, to, _)| (from, to))
                .collect()
        };
        ranges.extend(self.deferred.iter().filter_map(|r| span(&r.op)));
        if let Some(intent) = &self.intent {
            ranges.extend(intent.waiting_ranges().map(|(from, to, _)| (from, to)));
        }
        ranges.extend(self.space.ranges().map(|(from, to, _)| (from, to)));
        if let Some(cache) = &self.cache {
            ranges.extend(cache.reads.iter().filter_map(|r| span(&r.op)));
        }
        #[cfg(any(test, feature = "test-hooks"))]
        if let super::hold::HoldRead::Holding { op, .. } = &self.hold {
            ranges.extend(span(op));
        }
        ranges
    }

    /// Whether the chunk of slot `index` is a candidate (point 2), with
    /// its chunk and its share of N3's count; `requests` are the byte
    /// ranges of the requests in flight or waiting
    /// ([`InPlace::requests_on`]), `fetches` the blocks of the fetches
    /// under way, `(first, end)`.
    fn candidate(
        &self,
        index: usize,
        requests: &[(u64, u64)],
        fetches: &[(u64, u64)],
    ) -> Option<(u64, u64)> {
        let cache = self.cache.as_ref()?;
        let m = cache.clock.mutants;
        let (chunk, bytes, tentative) = cache.map.slot_at(index)?;
        let refused = if m.has(EvictMutants::TENTATIVE_REFUSED) {
            tentative
        } else {
            tentative && cache.firming() && !m.has(EvictMutants::TENTATIVE_EVICTED)
        };
        if refused {
            return None;
        }
        if !m.has(EvictMutants::LABEL_EVICTED) && self.holds_a_label(chunk) {
            return None;
        }
        if !m.has(EvictMutants::NOT_ALLOWED_EVICTED) && !cache.eviction_allowed {
            return None;
        }
        let base = cache.map.base();
        if base.is_none() || base != cache.map.synced_base() {
            return None;
        }
        let first = chunk * CHUNK_BLOCKS;
        let count = CHUNK_BLOCKS.min(cache.map.shape().blocks - first);
        if m.has(EvictMutants::HELD_CUTS_EVICTED) {
            if self.changed_since_newest_cut(first, count) {
                return None;
            }
        } else if !m.has(EvictMutants::NAMED_EVICTED)
            && !(m.has(EvictMutants::FALLBACK_EVICTS) && cache.clock.in_fallback)
        {
            let intent = self.intent.as_ref()?;
            let regions = intent.map.shape().regions_of(first, count).count() as u64;
            if intent.map.unnamed_of(first, count) != regions {
                return None;
            }
        }
        let (from, to) = (first * BLOCK_SIZE, (first + count) * BLOCK_SIZE);
        if !m.has(EvictMutants::IN_FLIGHT_EVICTED)
            && requests.iter().any(|&(lo, hi)| lo < to && from < hi)
        {
            return None;
        }
        if !m.has(EvictMutants::FETCH_EVICTED)
            && fetches
                .iter()
                .any(|&(lo, hi)| lo < first + count && first < hi)
        {
            return None;
        }
        Some((chunk, bytes))
    }

    /// Under the defect [`EvictMutants::HELD_CUTS_EVICTED`]: whether a
    /// block of `first..first + count` changed since the newest held cut
    /// (the open map), or the store keeps no cut state.
    fn changed_since_newest_cut(&self, first: u64, count: u64) -> bool {
        let Some(state) = &self.state else {
            return true;
        };
        let newest = state.held().iter().map(|cut| cut.number).max();
        let Some(newest) = newest else {
            // No cut held: the intent map is all there is.
            let Some(intent) = &self.intent else {
                return true;
            };
            return intent.map.unnamed_of(first, count)
                != intent.map.shape().regions_of(first, count).count() as u64;
        };
        match state.changed_after(newest) {
            None => true,
            Some(words) => words.iter().any(|&word| {
                let from = word as u64 * 64;
                from < first + count && first < from + 64
            }),
        }
    }

    /// Whether the present map's file has no sync under way and none
    /// waiting: eviction syncs it on this thread, and the file takes one
    /// sync at a time.
    fn map_file_idle(&self) -> bool {
        self.cache.as_ref().is_some_and(|cache| cache.file_idle())
    }

    /// Whether a pass is on and can go on now: `serve` turns the queue's
    /// thread again at once. A pass that waits for the map's file waits
    /// for the end of its sync, whose wake turns the thread.
    pub fn evicting(&self) -> bool {
        !self.failed
            && self.map_file_idle()
            && self
                .cache
                .as_ref()
                .is_some_and(|cache| cache.clock.on || cache.clock.woken)
    }

    /// A step of eviction (point 3): start a pass where the image's used
    /// bytes reach 95 % of the share or the pass is woken, then walk the
    /// hand, clearing the bits of candidates that have one set and
    /// evicting the others, until the pass stops (at 90 %, or after a
    /// turn with no candidate), [`EVICT_BATCH`] chunks are evicted, or
    /// [`EVICT_VISITS`] slots are visited.
    /// Called at each submit, poll and wait, and where the pass is
    /// woken.
    pub(super) fn run_pass(&mut self) {
        if self.failed {
            return;
        }
        if self.hydrate.holds_eviction() {
            // Hydration (M3.7): a volume being promoted loses no block,
            // and a promoted one has none to lose. The pass and its wake
            // end, or `serve` would turn the queue's thread for good.
            if let Some(cache) = &mut self.cache {
                cache.clock.on = false;
                cache.clock.woken = false;
            }
            return;
        }
        let Some((image, share)) = self.image_and_share() else {
            // No bound: no pass, but the wake is consumed, or `serve`
            // would turn the queue's thread again for good.
            if let Some(cache) = &mut self.cache {
                cache.clock.woken = false;
            }
            return;
        };
        let start = share / 100 * 95 + share % 100 * 95 / 100;
        let stop = share / 100 * 90 + share % 100 * 90 / 100;
        let over = self.over_bound();
        let idle = self.map_file_idle();
        let Some(cache) = &mut self.cache else {
            return;
        };
        let clock = &mut cache.clock;
        if clock.mutants.has(EvictMutants::NO_PASS) {
            // The plant: no pass, but the wake is consumed, or `serve`
            // would turn the queue's thread again for good.
            clock.woken = false;
            return;
        }
        if image < start {
            clock.armed = true;
        }
        if !clock.on {
            if !(clock.woken || (clock.armed && image >= start)) {
                return;
            }
            clock.on = true;
            clock.armed = false;
            clock.passes += 1;
            if clock.mutants.has(EvictMutants::HAND_FROM_START) {
                clock.hand = 0;
            }
            clock.begin_turn();
        } else if clock.mutants.has(EvictMutants::PASSES_PER_STEP) {
            // The plant: a pass counted again at each of its later steps.
            clock.passes += 1;
        }
        clock.woken = false;
        if clock.mutants.has(EvictMutants::FOUND_RESET_EACH_STEP) {
            clock.found = false;
        }
        if !idle {
            // The map's file has a sync under way: its end wakes the
            // queue's thread, and the pass goes on then.
            return;
        }
        let requests = self.requests_on();
        let fetches: Vec<(u64, u64)> = self.cache.as_ref().map_or(Vec::new(), |cache| {
            cache
                .fetches()
                .map(|(first, count)| (first, first + count))
                .collect()
        });
        let limit = self.cache.as_ref().map_or(EVICT_VISITS, |cache| {
            if cache.clock.mutants.has(EvictMutants::VISITS_UNBOUNDED) {
                usize::MAX
            } else {
                cache.clock.visit_limit.unwrap_or(EVICT_VISITS)
            }
        });
        let mut batch: Vec<(usize, u64)> = Vec::new();
        let mut freed = 0;
        let mut visits = 0;
        loop {
            let Some(cache) = &self.cache else {
                return;
            };
            let slots = cache.map.slots_len();
            let m = cache.clock.mutants;
            let past = m.has(EvictMutants::PAST_TARGET);
            if !past && image.saturating_sub(freed) <= stop && freed >= over {
                if let Some(cache) = &mut self.cache {
                    cache.clock.on = false;
                }
                break;
            }
            if batch.len() >= EVICT_BATCH || visits >= limit || slots == 0 {
                break;
            }
            if cache.clock.walked >= slots {
                let clock = &cache.clock;
                let ends = if m.has(EvictMutants::STOPS_WITHOUT_EVICTION) {
                    clock.turn_evicted == 0
                } else {
                    !clock.found
                };
                let bytes = clock.turn_bytes;
                let Some(cache) = &mut self.cache else {
                    return;
                };
                cache.clock.evictable = bytes;
                if ends {
                    cache.clock.on = false;
                    break;
                }
                cache.clock.begin_turn();
            }
            let index = self.cache.as_ref().map_or(0, |cache| cache.clock.hand);
            // A chunk batched in this step and not punched yet is no
            // candidate when the hand comes back to it: it is neither
            // batched nor counted again.
            let batched =
                !m.has(EvictMutants::COUNTED_TWICE) && batch.iter().any(|&(i, _)| i == index);
            let found = if batched {
                None
            } else {
                self.candidate(index, &requests, &fetches)
            };
            visits += 1;
            let Some(cache) = &mut self.cache else {
                return;
            };
            let clock = &mut cache.clock;
            clock.hand = (index + 1) % slots;
            clock.walked += 1;
            let Some((chunk, bytes)) = found else {
                continue;
            };
            clock.found = true;
            clock.turn_bytes += bytes;
            if clock.is_set(index) {
                clock.clear(index);
                continue;
            }
            clock.turn_evicted += 1;
            batch.push((index, chunk));
            freed += bytes;
        }
        if !batch.is_empty() {
            self.evict(batch);
        }
    }

    /// How far used is over the bound, with what the writes held by the
    /// bound would add to it: a pass goes on until it has freed that
    /// much, as well as down to 90 % of the share, so that a held write
    /// goes on at the punch that makes room for it, and an overshoot is
    /// evicted down to the bound where candidates allow.
    fn over_bound(&self) -> u64 {
        let Some(cache) = &self.cache else {
            return 0;
        };
        let (Some(bound), Some((image, copies, state))) = (cache.bound, self.used_by_kind()) else {
            return 0;
        };
        let held: u64 = self
            .space
            .held_in(Hold::Bound)
            .filter_map(mutation_span)
            .map(|(offset, len)| {
                let (first, count) = blocks_of(offset, len);
                cache.map.used_by_marking(first, count)
            })
            .sum();
        (image + copies + state + held).saturating_sub(bound.bytes)
    }

    /// Evict `batch`, `(slot, chunk)`, in N1's order: see the [module
    /// documentation](self). A failure fails the volume. The held
    /// writes are run again after the punches (point 6).
    fn evict(&mut self, batch: Vec<(usize, u64)>) {
        let direct = self.io.direct;
        let size = self.geometry.size_bytes();
        let punch_first = self.evict_mutants().has(EvictMutants::PUNCH_BEFORE_SYNC);
        let punch_before_pages = self.evict_mutants().has(EvictMutants::PUNCH_BEFORE_PAGES);
        let timer_only = self.mutants.has(super::Mutants::HELD_WOKEN_BY_TIMER_ONLY);
        let Some(cache) = &mut self.cache else {
            return;
        };
        let mut chunks = Vec::with_capacity(batch.len());
        for (index, _) in batch {
            if let Some(chunk) = cache.map.evict(index) {
                cache.clock.clear(index);
                chunks.push(chunk);
            }
        }
        if !cache.clock.mutants.has(EvictMutants::EVICTED_NOT_COUNTED) {
            cache.clock.evicted += chunks.len() as u64;
        }
        let kill = &mut self.evict_kill;
        kill.reached(EvictPoint::Mark, |e| {
            format!(
                "eviction {e} cleared the marks of chunks {chunks:?} in memory, before the \
                 map's pages are written"
            )
        });
        let written = if punch_before_pages {
            // The plant: the punches before the map's pages.
            punch(&mut self.home, &chunks, size, kill)
                .and_then(|()| super::cache::write_pages(cache, direct))
        } else {
            super::cache::write_pages(cache, direct)
        };
        if written.is_ok() {
            kill.reached(EvictPoint::Page, |e| {
                format!("eviction {e} wrote the map's pages, before the map's sync")
            });
        }
        let mut done = written.and_then(|()| {
            if punch_first {
                // The defect: the punch before the map's sync.
                punch(&mut self.home, &chunks, size, kill)?;
            }
            let Some(cache) = &mut self.cache else {
                return Ok(());
            };
            cache.map.sync_begin();
            let synced = cache.file.sync();
            cache.map.synced(synced.is_ok());
            if synced.is_ok() {
                kill.reached(EvictPoint::Sync, |e| {
                    format!("eviction {e} synced the map, before its punches")
                });
            }
            synced
        });
        if done.is_ok() && !punch_first && !punch_before_pages {
            done = punch(&mut self.home, &chunks, size, &mut self.evict_kill);
        }
        if done.is_err() {
            self.fail();
            self.settle_failed();
            return;
        }
        if !timer_only {
            self.run_held();
        }
    }

    /// Eviction's figures (item 2).
    pub fn evict_figures(&self) -> EvictFigures {
        self.cache
            .as_ref()
            .map_or(EvictFigures::default(), |cache| EvictFigures {
                evictable: cache.clock.evictable,
                past_bound: cache.clock.past_bound,
                evicted: cache.clock.evicted,
                passes: cache.clock.passes,
                on: cache.clock.on,
            })
    }

    /// Whether slot `index`'s reference bit is set, for the tests.
    #[cfg(test)]
    pub(crate) fn referenced(&self, chunk: u64) -> bool {
        self.cache.as_ref().is_some_and(|cache| {
            cache
                .map
                .slot_of(chunk)
                .is_some_and(|index| cache.clock.is_set(index))
        })
    }

    /// The clock, for the tests that put a pass in a given state.
    #[cfg(test)]
    pub(crate) fn clock_mut(&mut self) -> Option<&mut Clock> {
        self.cache.as_mut().map(|cache| &mut cache.clock)
    }
}

impl Clock {
    /// Stop the pass, and let only a wake start the next, for the tests
    /// of what wakes it.
    #[cfg(test)]
    pub(crate) fn stop_unarmed(&mut self) {
        self.on = false;
        self.armed = false;
        self.woken = false;
    }

    /// Visit at most `limit` slots a step, for the test of the bound.
    #[cfg(test)]
    pub(crate) fn set_visit_limit(&mut self, limit: usize) {
        self.visit_limit = Some(limit);
    }

    /// The slot the hand is at, for the test of a turn walked over
    /// several steps.
    #[cfg(test)]
    pub(crate) fn hand(&self) -> usize {
        self.hand
    }

    /// Clear every reference bit, for the tests of what sets one.
    #[cfg(test)]
    pub(crate) fn clear_referenced(&mut self) {
        self.referenced.clear();
    }
}

/// Punch each of `chunks` out of the image, clipped to the volume's
/// `size`, `kill`'s point reached after each. A file system that cannot
/// punch keeps the blocks: they are absent all the same, and only space
/// is lost.
fn punch<F: File>(home: &mut F, chunks: &[u64], size: u64, kill: &mut KillPoint) -> io::Result<()> {
    let chunk_bytes = CHUNK_BLOCKS * BLOCK_SIZE;
    for &chunk in chunks {
        let from = chunk * chunk_bytes;
        let len = chunk_bytes.min(size.saturating_sub(from));
        match home.deallocate(from, len) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::Unsupported => {}
            Err(e) => return Err(e),
        }
        kill.reached(EvictPoint::Punch, |e| {
            format!("eviction {e} punched chunk {chunk}")
        });
    }
    Ok(())
}
