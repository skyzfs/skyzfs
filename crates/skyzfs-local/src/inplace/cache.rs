//! The store's side of a `cache` volume (M3 notes N1 and N2; work
//! package M3.1a): the present map ([`super::present`]) kept beside the
//! image, and the fetch ([`crate::fetch`]) the absent blocks are read
//! through.
//!
//! # Reads
//!
//! A read of blocks that are all present is read from the image, as on
//! a `complete` volume. A read with a block absent waits in a lane of
//! its own (`Cache::reads`), not among the requests that wait behind one
//! on the threads (`deferred`), so that nothing received after it waits
//! for object storage. The store begins a fetch of each absent run no
//! fetch under way covers. When a fetch ends its blocks are **filled**:
//! written into the image where they are still absent, then marked
//! present as a write's are. A read whose blocks are all present then
//! runs as if received now, from the image. A write that comes while a
//! read waits does not wait for it: the read then sees the write, which
//! rule R3 allows of two requests in flight together.
//!
//! A fill tests the marks when it runs, not when the fetch was asked
//! (N1: a fill never overwrites a present block), and leaves out the
//! blocks a write on the threads is writing: that write marks them when
//! it ends. A fill is not a write of the client's: it goes through
//! neither the intent map nor the cut state, since it writes what the
//! base, the newest committed cut, holds (the amendments' "Fills"). It
//! is made on the store's own thread, by direct I/O, a fetch's blocks at
//! a time. (Coding's reading: N1 lets a fill be a job of the threads;
//! M3.1a makes it here, which is simpler and no less ordered, and leaves
//! the threads to M3.1b, when a fetch's size is known.)
//!
//! A fetch that ends with an error fails the reads that wait for its
//! blocks, with that error; the volume goes on.
//!
//! A fill whose write of the image meets a full file system (ENOSPC)
//! stops, and its fetch is passed through as a scrub's is (below): the
//! blocks it did not write stay absent and unmarked, the content is kept
//! in memory while a kernel's read waits for it, and those reads are
//! answered from it. A read fails only if its fetch does, and the volume
//! goes on (M3.8, the lead's ruling on the cache rig's ENOSPC run). A
//! later read of the blocks fetches again, and fills them once there is
//! room. The channel's reads (the agent's `read`) that wait for such a
//! fill are answered from the content too, when they are asked again
//! (M3.9's preparation): the content is kept while a channel's read
//! waits for it as while a kernel's does, and let go once that read is
//! answered, dropped by the channel's desk
//! ([`InPlace::forget_volume_read`]), or pushed out by
//! [`AWAITED_KEPT`] newer ones; its memory is so bounded by the fetches
//! that overlap at most [`AWAITED_KEPT`] ranges of at most the
//! channel's largest read (1 MiB). Such a read fails only if its fetch
//! does. Nothing is marked present. The blocks passed through at
//! ENOSPC and the reads answered from them are counted
//! ([`CacheFigures::enospc_passed`], [`CacheFigures::enospc_reads`],
//! [`CacheFigures::enospc_channel_reads`]), apart from a scrub's.
//!
//! # A scrub passed through
//!
//! While the agent says a scrub of the pool runs
//! ([`InPlace::pass_scrub_through`], M3.8 step 6b; the M3 notes' N3,
//! "Scrub"), a miss is passed through: fetched, returned, not stored. A
//! read with a block absent waits in the read lane as before, and asks
//! for its own absent blocks only (no read-ahead). A fetch that ends
//! while a scrub is passed through is not filled: its blocks stay
//! absent, take no slot and add nothing to N3's count, and its content
//! is kept in memory (`Cache::passed`) only while a waiting read
//! overlaps it. A waiting read whose absent blocks such content all
//! covers is answered on the store's thread once no write on the
//! threads overlaps it (as any waiting read): its present blocks are
//! read from the image then, and its absent ones copied from the
//! fetched content, so that a write acknowledged before it is seen
//! (R9) and nothing it returns was stored. A fetch whose blocks a
//! channel's read waits for is filled as before: the agent's `read` is
//! not a scrub's. Nothing of this waits: the content is taken at the
//! fetch's end, as a fill is, and a held write neither waits for it nor
//! is waited for (item 5 of the note's reasons for the read-ahead's cap
//! hold here too). Eviction takes no chunk that kept content covers, as
//! it takes none a fetch under way covers. The flag is in memory only,
//! false at each start.
//!
//! **What ends it** is the agent's `scrub running=no`, or
//! [`SCRUB_EXPIRES`] (90 s) with no `scrub running=yes` (the lead's
//! ruling on step 6b): the agent says `yes` again every 30 s while its
//! scrub runs (`skyzfs-agent`'s `SCRUB_TOLD_EVERY`), so that an agent
//! that dies mid-scrub leaves the pass-through on for 90 s at most, not
//! until the next agent's round or the daemon's restart. Each `yes`
//! sets the end 90 s from it; the store's thread looks at it with
//! [`InPlace::scrub_timer`], arithmetic on the time it is given and
//! nothing that waits, and counts each expiry (`scrub_expired`, the
//! status's `cache_scrub_expired`); the daemon says each on standard
//! error. An expiry ends it as `no` does.
//!
//! # Writes and flushes
//!
//! A write or a write-zeroes marks its absent blocks once its data
//! write has returned and before its completion leaves
//! ([`InPlace::mark_present`]); the pages of the map are written then,
//! by direct I/O, and not synced. A failed write of a page, or a table
//! with no free slot ([`super::present::Full`]; not reachable before
//! M3.8, since the table has a slot for each chunk), fails the volume.
//!
//! A flush's sync of the image takes the tentative bits as they are when
//! it begins. When it has ended, those bits are made firm, the pages
//! written, and the map's file synced on its helper; only when that sync
//! ends do the flushes complete. A flush with no tentative bit at its
//! sync's begin is one sync, as before.
//!
//! # The start
//!
//! The map is read at the open: one that cannot be read refuses the
//! start (the lead's ruling on M3.1a). Before the start's sync of the
//! image the marks are taken up in this boot
//! ([`super::present::PresentMap::take_up`]): in another boot than the
//! one that wrote them, the tentative ones are dropped and their blocks
//! deallocated where the file system can, in whole write units only
//! (a block that shares its unit with one kept stays allocated), which
//! that sync then covers.
//! Once it has succeeded, in the boot that wrote them, the tentative
//! marks' blocks are durable and the marks are made firm. The map is
//! then written and synced before the store serves, in two steps: the
//! pages of slots, synced, and only then the header that names this
//! boot, synced (F2 of #198's review). A start cut short between them
//! leaves the header naming the boot before, so the next start takes
//! up again the marks the cleared pages may not hold yet. The open
//! syncs the map's file before it reads it (F3): a page a dead instance
//! wrote by direct I/O may still be in the device's cache, and the copy
//! read is taken for a synced one.
//!
//! A start that acknowledges a failure (`skyzfsd serve
//! --acknowledge-failure`) trusts no tentative mark, even in the boot
//! that wrote them: a failed sync may have dropped their data (the
//! conservative reading). Its open, before the marker goes, writes the
//! header with no boot named ([`super::present::NO_BOOT`]) and syncs it
//! ([`super::present::PresentMap::distrust`]; F1 of #198's review, form
//! (a), which the lead accepted), so that it, and any start after it
//! that this one does not reach, takes the marks up as in another boot.

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::time::{Duration, Instant};

use skyzfs_blk::{BlkError, Buf, Op, Request, RequestId, BLOCK_SIZE};

use super::present::{Approved, Firming, PendingCut, PresentMap, RebaseMark, TakeUp, NO_BOOT};
use super::{InPlace, MoreMutants, Mutants, NotBegun};
use crate::fetch::Fetch;
use crate::io::{Dir, File};

/// What a start hands the store of a `cache` volume: the map the open
/// read, its file, the fetch, and this boot's id.
pub(crate) struct CacheStart<F> {
    pub(crate) map: PresentMap,
    pub(crate) file: F,
    pub(crate) fetch: Box<dyn Fetch>,
    pub(crate) boot: [u8; 16],
    /// The read-ahead window, in blocks ([`super::OpenOptions::read_ahead`]).
    pub(crate) read_ahead: u64,
    /// The cap on the read-ahead under way, in bytes
    /// ([`super::OpenOptions::read_ahead_cap`]).
    pub(crate) read_ahead_cap: u64,
    /// The bound the volume file records (M3.8); `None`: unbounded.
    pub(crate) bound: Option<crate::volume::Bound>,
    /// The volume's write unit, in bytes ([`crate::volume::Volume::write_unit`]).
    pub(crate) write_unit: u64,
}

/// The channel's reads kept waiting for absent blocks, at most.
const AWAITED_KEPT: usize = 64;

/// A read of the channel waiting for absent blocks: asked again until it
/// is answered, it is not among the reads a fetch fills or fails, so the
/// store keeps its range and how a fetch that met it ended.
struct Awaited {
    first: u64,
    count: u64,
    /// The error of a fetch of its blocks that ended while it waited.
    failed: Option<io::ErrorKind>,
}

/// A `cache` volume's map and fetch, kept by the store.
pub(crate) struct Cache<F> {
    pub(crate) map: PresentMap,
    pub(crate) file: F,
    pub(crate) fetch: Box<dyn Fetch>,
    /// The volume's write unit, in bytes, at least a block: the start
    /// in another boot deallocates the dropped blocks in whole units
    /// only ([`InPlace::take_up_marks`]).
    write_unit: u64,
    /// The read-ahead window, in blocks: at least one.
    read_ahead: u64,
    /// The cap on the read-ahead under way, in bytes (M3 notes, "M3.8:
    /// design note", item 5).
    ahead_cap: u64,
    /// The read-ahead under way, in blocks (`ahead_bytes` of item 5):
    /// the sum of the second figure of [`Cache::fetching`]. It rises
    /// only in [`InPlace::begin_fetches`] and falls only in
    /// [`InPlace::take_fetches`].
    ahead: u64,
    /// The fetches begun and not ended: first block → (count, the
    /// blocks of it that are read-ahead: outside the waiting reads' own
    /// blocks when it was begun).
    fetching: BTreeMap<u64, (u64, u64)>,
    /// The blocks of the fetches under way (the first figures of
    /// [`Cache::fetching`]), and the most at once since the start
    /// (M3.9's preparation: G2's figures).
    fetching_blocks: u64,
    fetching_blocks_max: u64,
    /// The ranges the channel's reads wait for, oldest first, at most
    /// [`AWAITED_KEPT`]. A failed fetch answers only the channel's reads
    /// that were waiting for its blocks when it ended, as it fails only
    /// the kernel's reads that wait for them; a read that comes later
    /// begins its own fetch (nit 1 of #198's review, and its next look's
    /// answer (4)). The channel's desk tells the store of a read whose
    /// asker stopped waiting ([`InPlace::forget_volume_read`], M3.1c),
    /// and its range goes; one that is never asked again nor dropped
    /// stays until [`AWAITED_KEPT`] newer ones push it out.
    awaited: VecDeque<Awaited>,
    /// The reads that wait for blocks to be present, in the order they
    /// came.
    pub(super) reads: VecDeque<Request>,
    /// The tentative bits the image's sync under way began with.
    firming: Option<Firming>,
    /// Whether the map's sync for a flush is under way, or waits for
    /// the header's sync ([`Cache::flush_waits`]).
    pub(crate) syncing: bool,
    /// A change of the base the uploader asked for (M3.1c): its header
    /// written, its sync to come, under way or ended.
    header: HeaderJob,
    /// Whether a flush's map sync waits for the header's sync to end:
    /// its pages are written, and the file takes one sync at a time.
    flush_waits: bool,
    /// Whether eviction may go on (M3.1c): set by the uploader's check,
    /// false until a check found head descending from the base. M3.8's
    /// eviction reads it.
    pub(super) eviction_allowed: bool,
    /// Whether the uploader's check of a held cut is to come (M3.8,
    /// step 5, the lead's ruling on #257's review): told by the upload
    /// driver, false until it says so, and false again once it rests
    /// for good (head not descending from the base, a base it could not
    /// record, the lease lost). Check 4.3 reads it (`evict.rs`).
    pub(super) check_pending: bool,
    /// The bound the volume file records (M3.8); `None`: unbounded.
    pub(super) bound: Option<crate::volume::Bound>,
    pub(crate) figures: CacheFigures,
    /// Eviction's hand, bits and passes (M3.8, step 4; `evict.rs`).
    pub(crate) clock: super::evict::Clock,
    /// Whether a scrub is passed through (M3.8, step 6b): set by the
    /// agent's `scrub running=yes|no`, in memory only, false at the
    /// start.
    scrub: bool,
    /// When the scrub's pass-through ends with no further `yes`: the
    /// last `yes` plus [`SCRUB_EXPIRES`]; `None` while none is passed
    /// through.
    scrub_until: Option<Instant>,
    /// The content of fetches that ended while a scrub was passed
    /// through, or whose fill met ENOSPC, kept, not stored, while a
    /// waiting read overlaps it.
    passed: Vec<Passed>,
    /// The pass-through's planted defects, for the tests.
    scrub_mutants: ScrubMutants,
}

/// Defects of the pass-through, a scrub's and a fill's at ENOSPC, for
/// the tests that show each rule is tested (kept apart from
/// [`super::Mutants`], whose bits are nearly all taken, as
/// [`super::evict::EvictMutants`] is). Planted by
/// [`InPlace::plant_scrub`]. Its bits are all taken.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ScrubMutants(pub(crate) u8);

impl ScrubMutants {
    /// While a scrub is passed through, a miss's fetch is filled into
    /// the image all the same (M3.8, step 6b; N3's "not stored").
    pub(crate) const STORES: u8 = 1 << 0;
    /// While a scrub is passed through, a miss waits on the queue's
    /// thread for its fetch to end, as [`Mutants::CACHE_WAITS_FOR_FETCH`]
    /// does (M3.8, step 6b).
    pub(crate) const WAITS: u8 = 1 << 1;
    /// While a scrub is passed through, a miss is widened to its
    /// read-ahead window all the same (M3.8, step 6b).
    pub(crate) const WIDENS: u8 = 1 << 2;
    /// A scrub's pass-through never expires: only `scrub running=no`
    /// ends it (M3.8, step 6b, the lead's ruling).
    pub(crate) const NEVER_EXPIRES: u8 = 1 << 3;
    /// A `scrub running=yes` while a scrub is passed through does not
    /// move its end: it expires 90 s after the first `yes` (M3.8, step
    /// 6b).
    pub(crate) const YES_NOT_RENEWED: u8 = 1 << 4;
    /// [`Cache::fetches`] leaves out the content kept of a fetch passed
    /// through, so eviction may take a chunk only that content covers
    /// (M3.8, step 6b; #264's review, B1).
    pub(crate) const EVICTS_KEPT: u8 = 1 << 5;
    /// A fill that meets ENOSPC fails its fetch's waiting reads with
    /// ENOSPC's error (the kernel's EIO) instead of answering them from
    /// the fetched content (M3.8; the cache rig's ENOSPC run).
    pub(crate) const ENOSPC_FAILS_READS: u8 = 1 << 6;
    /// A fill that meets ENOSPC marks its fetch's blocks present though
    /// it stored none of them (M3.8).
    pub(crate) const ENOSPC_MARKS: u8 = 1 << 7;

    pub(crate) fn has(self, flag: u8) -> bool {
        self.0 & flag != 0
    }
}

/// How long a scrub stays passed through after the agent's last
/// `scrub running=yes` (the cache's module docs, "A scrub passed
/// through"; [`InPlace::scrub_timer`]):
/// 90 s, three of the agent's periods of 30 s between its `yes`
/// (`skyzfs-agent`'s `SCRUB_TOLD_EVERY`), so that two told late or
/// lost end nothing.
pub const SCRUB_EXPIRES: Duration = Duration::from_secs(90);

/// A fill's write of the image met a full file system (ENOSPC;
/// [`InPlace::fill`]).
pub(super) struct NoRoom;

/// What the channel's read of a range does now
/// ([`InPlace::volume_read_waits`]).
pub(super) enum ChannelRead {
    /// Read the image: every block is present (or the volume is
    /// `complete`).
    Image,
    /// Wait: a fetch of an absent block is under way or begun.
    Wait,
    /// Read the image, and copy every absent block from the content
    /// kept of a fetch passed through
    /// ([`InPlace::answer_channel_passed`]).
    Passed,
}

/// A fetch's content kept for the reads that wait for it while a scrub
/// is passed through, or after its fill met ENOSPC ([module
/// docs](self)).
struct Passed {
    first: u64,
    count: u64,
    data: Buf,
    /// Whether it is a fill's that met ENOSPC, not a scrub's.
    enospc: bool,
}

impl Passed {
    /// Whether it holds block `block`.
    fn holds(&self, block: u64) -> bool {
        self.first <= block && block < self.first + self.count
    }

    /// Whether it overlaps blocks `first..first + count`.
    fn overlaps(&self, first: u64, count: u64) -> bool {
        self.first < first + count && first < self.first + self.count
    }
}

/// A change of a `cache` volume's base, which the uploader asks for
/// around each head swap (M3.1c; the module docs of `inplace::present`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaseChange {
    /// The cut about to be committed onto the base, recorded before the
    /// head swap. It names the cut by its identity (state, number and
    /// group) and the token drawn for it, not the commit the swap will
    /// make: the row binds the two to a commit. The token tells this
    /// volume's swap from another live instance's of a cut with the
    /// same identity (S1 of #207's review).
    Pending(PendingCut),
    /// The commit that the swap made: the base from now on, and no cut
    /// pending.
    Advance([u8; 32]),
}

/// The header's sync for a [`BaseChange`]. The present map's file takes
/// one sync at a time, and a flush's map sync may be under way.
#[derive(Debug, Default)]
enum HeaderJob {
    /// None asked, or its end taken.
    #[default]
    Idle,
    /// Written; its sync begins when the flush's map sync ends.
    Wanted,
    /// Its sync is under way on the file's helper.
    UnderWay,
    /// Its sync has ended with this outcome, not yet taken.
    Ended(io::Result<()>),
}

/// A `cache` volume's figures, for the status and the tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheFigures {
    /// Blocks present now.
    pub present_blocks: u64,
    /// Slots of the present map in use.
    pub slots_used: u64,
    /// Fetches begun since the start.
    pub fetches: u64,
    /// Blocks filled since the start.
    pub filled: u64,
    /// Reads that waited for a fetch since the start.
    pub reads_waited: u64,
    /// Reads waiting now.
    pub reads_waiting: u64,
    /// What the start did with the marks: tentative marks made firm in
    /// the same boot, or blocks dropped in another.
    pub taken_up: TakenUp,
    /// N3's count of the image (M3 notes, "M3.8: design note", item 1,
    /// point 1): each chunk with a slot of the present map its present
    /// bytes and at least [`super::bound::CHUNK_COUNTED`]; not the
    /// image's size on disk.
    pub used_image: u64,
    /// N3's count of the copies of held cuts: `copies.img` as it is, its
    /// length, which a release does not shorten (its slots are taken
    /// again by later copies). A start that holds no cuts counts the
    /// file it finds, which it does not use.
    pub used_copies: u64,
    /// N3's count of the state: `present.map` and `intent.map` at their
    /// lengths (a start that holds no cuts counts the `intent.map` it
    /// finds), and the small files at the least bound's allowance for
    /// them ([`super::bound::SMALL_FILES`], a fixed 64 KiB, not their
    /// sizes).
    pub used_state: u64,
    /// The bound the volume file records; 0 unbounded.
    pub bound: u64,
    /// `zfs_dirty_data_max` as `serve` last told it
    /// ([`InPlace::set_dirty_data_max`]); 0 not readable, or not told.
    pub dirty_data_max: u64,
    /// The floor *F* ([`super::bound::floor`]) from that value, or from
    /// the one the volume file recorded where none is readable; 0 on an
    /// unbounded volume while none is.
    pub floor: u64,
    /// Whether the bound is under the least bound
    /// ([`super::bound::least`]) with the floor now: the volume serves
    /// all the same (item 4). Never on an unbounded volume.
    pub under_floor: bool,
    /// Used (the three counts above together) less the bound, where
    /// above 0; 0 on an unbounded volume.
    pub overshoot: u64,
    /// The most overshoot since this store started: kept at each change
    /// that can raise it (a mark, a write of copies, the start), so that
    /// a fall of the overshoot leaves it.
    pub overshoot_max: u64,
    /// The reserve: the floor (item 1, point 5).
    pub reserve: u64,
    /// The candidates' bytes at eviction's last whole turn of the hand
    /// (item 2, M3.8 step 4).
    pub evictable: u64,
    /// Times the fallback was entered since the start (item 1, point
    /// 4.2).
    pub past_bound: u64,
    /// Chunks evicted since the start: a running total, each batch's
    /// chunks added at its eviction (the status's `cache_evicted`, M3.8
    /// step 4c).
    pub evicted: u64,
    /// Passes of eviction run since the start, each counted once at its
    /// start however many steps it takes (the status's `cache_passes`,
    /// step 4c).
    pub passes: u64,
    /// The read-ahead under way, in bytes (M3 notes, "M3.8: design
    /// note", item 5): the blocks fetches under way were begun for
    /// outside the waiting reads' own, because a miss was widened to
    /// its window.
    pub ahead_bytes: u64,
    /// The cap on it ([`super::OpenOptions::read_ahead_cap`]).
    pub ahead_cap: u64,
    /// Misses whose read-ahead was dropped since the start: their
    /// window's blocks outside their own would have taken the
    /// read-ahead under way past the cap, so they fetched their own
    /// blocks only.
    pub ahead_dropped: u64,
    /// Whether a scrub is passed through now (M3.8, step 6b; N3's
    /// "whether a scrub is passed through").
    pub scrub: bool,
    /// Blocks fetched while a scrub was passed through, and not stored,
    /// since the start: a running total (M3.8, step 6b).
    pub passed: u64,
    /// Times the pass-through ended because no `scrub running=yes`
    /// came for [`SCRUB_EXPIRES`], since the start: a running total
    /// (M3.8, step 6b, the lead's ruling).
    pub scrub_expired: u64,
    /// Blocks passed through at ENOSPC since the start, a running
    /// total: blocks of a fetch whose fill met a full file system and
    /// that it left absent (M3.8, item 9; counted from M3.9's
    /// preparation). Not in [`CacheFigures::passed`], a scrub's.
    pub enospc_passed: u64,
    /// The kernel's reads answered from content passed through at
    /// ENOSPC (a block of it at least), since the start.
    pub enospc_reads: u64,
    /// The channel's reads (the agent's `read`) answered from content
    /// passed through at ENOSPC (a block of it at least), since the
    /// start.
    pub enospc_channel_reads: u64,
    /// The bytes of the fetches under way now: a read's miss, its
    /// read-ahead, a channel's read, hydration's walk. Each becomes a
    /// fill of at most as many bytes when it ends (M3.9's preparation:
    /// G2's figures).
    pub fetching_bytes: u64,
    /// The most bytes of fetches under way at once since the start.
    pub fetching_bytes_max: u64,
}

/// What the start did with the marks it found.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TakenUp {
    /// Not taken up yet.
    #[default]
    None,
    /// The boot that wrote them: their tentative marks are firm now.
    SameBoot,
    /// Another boot, or a header that names none (an acknowledging
    /// open's distrust): this many
    /// blocks held only tentative marks and are absent now.
    OtherBoot(u64),
}

impl<F> Cache<F> {
    pub(crate) fn new(
        map: PresentMap,
        file: F,
        fetch: Box<dyn Fetch>,
        read_ahead: u64,
        ahead_cap: u64,
        bound: Option<crate::volume::Bound>,
        write_unit: u64,
    ) -> Self {
        Self {
            write_unit: write_unit.max(BLOCK_SIZE),
            map,
            file,
            fetch,
            read_ahead: read_ahead.max(1),
            ahead_cap,
            ahead: 0,
            fetching: BTreeMap::new(),
            fetching_blocks: 0,
            fetching_blocks_max: 0,
            awaited: VecDeque::new(),
            reads: VecDeque::new(),
            firming: None,
            syncing: false,
            header: HeaderJob::Idle,
            flush_waits: false,
            eviction_allowed: false,
            check_pending: false,
            bound,
            figures: CacheFigures::default(),
            clock: super::evict::Clock::new(),
            scrub: false,
            scrub_until: None,
            scrub_mutants: ScrubMutants::default(),
            passed: Vec::new(),
        }
    }

    /// Whether the map's file has no sync under way or waiting: a
    /// flush's, or a change of the base's (eviction syncs it on the
    /// store's thread, and the file takes one sync at a time).
    pub(crate) fn file_idle(&self) -> bool {
        !self.syncing
            && !self.flush_waits
            && matches!(self.header, HeaderJob::Idle | HeaderJob::Ended(_))
    }

    /// The fetches begun and not ended, as `(first, count)` in blocks:
    /// eviction takes no chunk one covers, for its fill would write the
    /// base it was begun on into the blocks the eviction made absent
    /// (M3.8, step 4). The content of a fetch that ended while a scrub
    /// was passed through, or whose fill met ENOSPC, kept for the reads
    /// that wait for it, counts
    /// as a fetch under way: it holds the base it was begun on, and a
    /// read answered from it after its chunk's eviction would see that
    /// base where a write since may have been committed (step 6b).
    pub(super) fn fetches(&self) -> impl Iterator<Item = (u64, u64)> + '_ {
        self.fetching
            .iter()
            .map(|(&first, &(count, _))| (first, count))
            .chain(
                self.passed
                    .iter()
                    .filter(|_| !self.scrub_mutants.has(ScrubMutants::EVICTS_KEPT))
                    .map(|kept| (kept.first, kept.count)),
            )
    }

    /// Whether a sync of the image is under way that took the tentative
    /// bits as they were when it began ([`Firming`]): eviction takes no
    /// chunk with a tentative mark while it is (M3.8, step 4).
    pub(super) fn firming(&self) -> bool {
        self.firming.is_some()
    }

    /// Whether blocks `first..first + count` all lie in a fetch under
    /// way, or in the kept content of one that ended while a scrub was
    /// passed through.
    pub(super) fn fetched(&self, first: u64, count: u64) -> bool {
        let end = first + count;
        let mut at = first;
        while at < end {
            if let Some(kept) = self.passed.iter().find(|kept| kept.holds(at)) {
                at = kept.first + kept.count;
                continue;
            }
            let covering = self
                .fetching
                .range(..=at)
                .next_back()
                .filter(|(&from, &(n, _))| from <= at && at < from + n);
            match covering {
                Some((&from, &(n, _))) => at = from + n,
                None => return false,
            }
        }
        true
    }

    /// Begin a fetch of `count` blocks from `first` that no read asked
    /// for (hydration's, `hydrate.rs`): under way among the others, so
    /// that no read asks for its blocks again and eviction takes no
    /// chunk under it, and none of it read-ahead. Counted among the
    /// fetches' bytes under way unless `counted` is false (a defect's).
    pub(super) fn begin_own_fetch(&mut self, first: u64, count: u64, counted: bool) {
        self.fetching.insert(first, (count, 0));
        if counted {
            self.fetching_began(count);
        }
        self.figures.fetches += 1;
        self.fetch.begin(first, count);
    }

    /// A fetch of `count` blocks began: the blocks under way, and the
    /// most at once.
    fn fetching_began(&mut self, count: u64) {
        self.fetching_blocks += count;
        self.fetching_blocks_max = self.fetching_blocks_max.max(self.fetching_blocks);
    }
}

/// The blocks a request's bytes touch.
fn blocks(offset: u64, len: u64) -> (u64, u64) {
    super::blocks_of(offset, len)
}

impl<D: Dir> InPlace<D> {
    /// `zfs_dirty_data_max` as `serve` has just read it (M3 notes,
    /// "M3.8: design note", items 2 and 4): `None` where it cannot be
    /// read (the module not loaded). The floor, the reserve and whether
    /// the bound is under the least bound come from it, or, where it is
    /// `None`, from the value the volume file recorded at the creation
    /// (Q6). `serve` reads it at the start and as the status is posted
    /// (M3.8, step 2; the free-space timer is a later step's).
    pub fn set_dirty_data_max(&mut self, now: Option<u64>) {
        self.dirty_data_max = now;
    }

    /// N3's count of a `cache` volume by kind, the image's, the
    /// copies' and the state's (M3 notes, "M3.8: design note", item 1,
    /// point 1); `None` for a `complete` one.
    pub(super) fn used_by_kind(&self) -> Option<(u64, u64, u64)> {
        let cache = self.cache.as_ref()?;
        let intent = self
            .intent
            .as_ref()
            .map_or(self.intent_len_found, |intent| {
                intent.map.shape().file_len()
            });
        let state = cache.map.shape().file_len() + intent + super::bound::SMALL_FILES;
        Some((cache.map.used(), self.copies_len, state))
    }

    /// Used less the bound, where above 0; 0 on an unbounded volume.
    fn overshoot(&self) -> u64 {
        let Some(cache) = &self.cache else {
            return 0;
        };
        match (cache.bound, self.used_by_kind()) {
            (Some(bound), Some((image, copies, state))) => {
                (image + copies + state).saturating_sub(bound.bytes)
            }
            _ => 0,
        }
    }

    /// Raise the most overshoot since the start
    /// ([`CacheFigures::overshoot_max`]) to the overshoot now. Called
    /// wherever the count may have grown: at the start, after a mark,
    /// and after the copies of a change.
    pub(super) fn note_overshoot(&mut self) {
        let now = self.overshoot();
        if let Some(cache) = &mut self.cache {
            cache.figures.overshoot_max = cache.figures.overshoot_max.max(now);
        }
    }

    /// A `cache` volume's start that holds no cuts counts the copies
    /// file and the intent map it finds (`serve
    /// --serve-without-upload`): a start that holds cuts left them, and
    /// they take room on the disk though this one does not use them. A
    /// file that is not there, or whose length cannot be read, counts 0.
    pub(super) fn count_files_found(&mut self) {
        if self.cache.is_none() {
            return;
        }
        let len = |name: &str| self.dir.open(name).and_then(|file| file.len()).unwrap_or(0);
        self.copies_len = len(super::COPIES_NAME);
        self.intent_len_found = len(super::intent::INTENT_NAME);
    }

    /// Whether `len` bytes at `offset` have a block that is absent: a
    /// read of them waits for a fetch.
    pub(super) fn absent(&self, offset: u64, len: u64) -> bool {
        let Some(cache) = &self.cache else {
            return false;
        };
        if self.mutants.has(Mutants::CACHE_READ_ABSENT_FROM_IMAGE) {
            return false;
        }
        let (first, count) = blocks(offset, len);
        !cache.map.all_present(first, count)
    }

    /// A read with a block absent waits in the read lane; the fetches
    /// its absent blocks need begin.
    pub(super) fn wait_for_fetch(&mut self, request: Request) {
        let Some(cache) = &mut self.cache else {
            return;
        };
        cache.reads.push_back(request);
        cache.figures.reads_waited += 1;
        self.ask_fetches(true);
        let scrub_waits = self
            .cache
            .as_ref()
            .is_some_and(|cache| cache.scrub && cache.scrub_mutants.has(ScrubMutants::WAITS));
        if self.mutants.has(Mutants::CACHE_WAITS_FOR_FETCH) || scrub_waits {
            let began = std::time::Instant::now();
            while self.cache.as_ref().is_some_and(|c| !c.fetching.is_empty())
                && began.elapsed() < std::time::Duration::from_secs(10)
            {
                std::thread::sleep(std::time::Duration::from_millis(1));
                self.take_fetches();
            }
        }
    }

    /// Begin a fetch of every absent run that a waiting read needs and
    /// no fetch under way covers. With `widen_last`, the read that has
    /// just come, the last, is widened to the read-ahead: the windows
    /// of [`Cache::read_ahead`] blocks, aligned to that size and cut at
    /// the volume's end, that hold the read. Aligned, not centred, so
    /// that two misses in one window ask for it once, and the windows of
    /// misses near each other do not overlap.
    ///
    /// A read is widened once, when it comes; asked again, after a
    /// fetch has ended, it asks only for its own blocks. The read-ahead
    /// is best effort: a window that failed is not asked again for the
    /// blocks no read waits for, and a read whose own blocks a failed
    /// window held asks for those alone (B1 and B2 of #203's review).
    /// The channel's read ([`InPlace::volume_read_waits`]) asks for its
    /// own blocks only, and so does every read while a scrub is passed
    /// through: what it fetches is not stored, so a window would only
    /// cost GETs (M3.8, step 6b), and it takes no read-ahead under way.
    ///
    /// The read-ahead's cap (M3 notes, "M3.8: design note", item 5) is
    /// checked here alone, where a read is widened: where the blocks its
    /// window would begin fetches for outside the waiting reads' own
    /// would take the read-ahead under way past the cap, the read is not
    /// widened and asks for its own absent blocks only, and the
    /// read-ahead is dropped, not deferred (a read is widened once, when
    /// it comes), and counted (`ahead_dropped`). The check is arithmetic
    /// on the store's thread: it does not sleep, park a request or wait
    /// for a fetch, and a read's own blocks are begun whatever the
    /// read-ahead under way. A write's path never comes here.
    fn ask_fetches(&mut self, widen_last: bool) {
        let volume_blocks = self.geometry.size_bytes() / BLOCK_SIZE;
        let writing = self.writing_blocks();
        let uncapped = self.mutants.has(Mutants::CACHE_AHEAD_UNCAPPED);
        let Some(cache) = &mut self.cache else {
            return;
        };
        let scrub = cache.scrub && !cache.scrub_mutants.has(ScrubMutants::WIDENS);
        let widen_last = widen_last && !scrub;
        let window = cache.read_ahead;
        let widen_every = self.mutants.has(Mutants::CACHE_WIDEN_EVERY_ASK);
        let widen_all_at_arrival = self.mutants.has(Mutants::CACHE_WIDEN_ON_ARRIVAL);
        let last = cache.reads.len().saturating_sub(1);
        // The waiting reads' own blocks, as `(first, end)`: no block of
        // them is read-ahead.
        let own: Vec<(u64, u64)> = cache
            .reads
            .iter()
            .filter_map(|request| match &request.op {
                Op::Read { offset, buf } => {
                    let (first, count) = blocks(*offset, buf.len() as u64);
                    Some((first, first + count))
                }
                _ => None,
            })
            .collect();
        let busy = |b: u64| writing.iter().any(|&(lo, hi)| lo <= b && b < hi);
        let mut wanted = Vec::new();
        // The read-ahead the widenings of this ask will begin, in blocks.
        let mut widened = 0;
        let mut dropped = 0;
        let mut waits = false;
        for (at, request) in cache.reads.iter().enumerate() {
            if let Op::Read { offset, buf } = &request.op {
                let (first, count) = blocks(*offset, buf.len() as u64);
                let absent = |from: u64, to: u64| {
                    cache
                        .map
                        .runs(from, to - from)
                        .into_iter()
                        .filter(|&(_, _, present)| !present)
                        .map(|(first, count, _)| (first, count))
                        .collect::<Vec<_>>()
                };
                let widen = widen_every || (widen_last && (at == last || widen_all_at_arrival));
                if widen && window > 1 {
                    let from = first - first % window;
                    let to = (first + count)
                        .div_ceil(window)
                        .saturating_mul(window)
                        .min(volume_blocks)
                        .max(first + count);
                    let runs = absent(from, to);
                    // The blocks of the window a fetch would begin for
                    // that are no read's own: the read-ahead it adds.
                    let ahead = runs
                        .iter()
                        .flat_map(|&(first, count)| first..first + count)
                        .filter(|&b| {
                            !own.iter().any(|&(lo, hi)| lo <= b && b < hi)
                                && !cache.fetched(b, 1)
                                && !busy(b)
                        })
                        .count() as u64;
                    let past = (cache.ahead + widened + ahead).saturating_mul(BLOCK_SIZE)
                        > cache.ahead_cap;
                    if ahead > 0 && past && !uncapped {
                        dropped += 1;
                        waits = self.mutants.has(Mutants::CACHE_AHEAD_WAITS);
                        wanted.extend(absent(first, first + count));
                    } else {
                        widened += ahead;
                        wanted.extend(runs);
                    }
                } else {
                    wanted.extend(absent(first, first + count));
                }
            }
        }
        cache.figures.ahead_dropped += dropped;
        if waits {
            self.wait_for_ahead();
        }
        self.begin_fetches(wanted, &own);
    }

    /// The planted defect [`Mutants::CACHE_AHEAD_WAITS`]: the store's
    /// thread waits, for up to 10 s, for the read-ahead under way to
    /// fall, as [`Mutants::CACHE_WAITS_FOR_FETCH`] waits for a fetch.
    fn wait_for_ahead(&mut self) {
        let began = std::time::Instant::now();
        let full = |store: &Self| {
            store.cache.as_ref().is_some_and(|c| {
                c.ahead.saturating_mul(BLOCK_SIZE) >= c.ahead_cap && !c.fetching.is_empty()
            })
        };
        while full(self) && began.elapsed() < std::time::Duration::from_secs(10) {
            std::thread::sleep(std::time::Duration::from_millis(1));
            self.take_fetches();
        }
    }

    /// Begin a fetch of each part of the runs `wanted` that no fetch
    /// under way covers, a block at a time where one covers some of it.
    /// A block a write on the threads is writing is left out: that write
    /// marks it present when it ends, and a read of it waits for the
    /// write anyway (nit 3 of #198's review). A fetch's blocks outside
    /// `own`, the waiting reads' own blocks as `(first, end)`, are
    /// read-ahead: kept with the fetch and added to the read-ahead under
    /// way until its end is taken ([`InPlace::take_fetches`]).
    fn begin_fetches(&mut self, wanted: Vec<(u64, u64)>, own: &[(u64, u64)]) {
        let writing = self.writing_blocks();
        let Some(cache) = &mut self.cache else {
            return;
        };
        let busy = |b: u64| writing.iter().any(|&(lo, hi)| lo <= b && b < hi);
        let owned = |b: u64| own.iter().any(|&(lo, hi)| lo <= b && b < hi);
        for (first, count) in wanted {
            let mut at = first;
            while at < first + count {
                if cache.fetched(at, 1) || busy(at) {
                    at += 1;
                    continue;
                }
                let mut end = at + 1;
                while end < first + count && !cache.fetched(end, 1) && !busy(end) {
                    end += 1;
                }
                let ahead = (at..end).filter(|&b| !owned(b)).count() as u64;
                cache.fetching.insert(at, (end - at, ahead));
                cache.fetching_began(end - at);
                cache.ahead += ahead;
                cache.figures.fetches += 1;
                cache.fetch.begin(at, end - at);
                at = end;
            }
        }
    }

    /// The blocks the writes on the threads are writing, as
    /// `(first, end)`.
    pub(super) fn writing_blocks(&self) -> Vec<(u64, u64)> {
        self.busy
            .values()
            .filter(|&&(_, _, write)| write)
            .map(|&(from, to, _)| (from / BLOCK_SIZE, to.div_ceil(BLOCK_SIZE)))
            .collect()
    }

    /// Take the fetches that have ended: fill their blocks (or pass them
    /// through: a scrub's, or a fill's that met ENOSPC), fail the reads
    /// a failed one leaves without content, and run the reads whose
    /// blocks are all present now, or answered by content passed
    /// through.
    pub(super) fn take_fetches(&mut self) {
        let Some(cache) = &mut self.cache else {
            return;
        };
        let ended = cache.fetch.ended();
        if ended.is_empty() && cache.reads.is_empty() {
            return;
        }
        for fetched in ended {
            let first = fetched.first;
            // A fetch is answered for the span it was begun with: an
            // answer for no fetch under way is dropped, and one for
            // another count, or with another length than it was asked
            // for, fills nothing and fails the whole span as an error
            // would (nit 2 of #198's review; Gemini on #198 at 3ec215c).
            let kept = self.mutants.has(Mutants::CACHE_AHEAD_KEPT);
            let Some(count) = self.cache.as_mut().and_then(|cache| {
                let (count, ahead) = cache.fetching.remove(&first)?;
                cache.fetching_blocks = cache.fetching_blocks.saturating_sub(count);
                // The read-ahead under way falls here alone.
                if !kept {
                    cache.ahead -= ahead;
                }
                Some(count)
            }) else {
                continue;
            };
            let data = fetched.data.and_then(|data| {
                if fetched.count == count && data.len() as u64 == count.saturating_mul(BLOCK_SIZE) {
                    Ok(data)
                } else {
                    Err(io::ErrorKind::InvalidData)
                }
            });
            // A fill that meets a full file system passes its fetch
            // through as a scrub's is, and fails neither its reads nor
            // the volume (M3.8). A fetch passed through writes nothing,
            // so it never meets one.
            // A fetch of hydration's walk (`hydrate.rs`) is filled
            // whether or not a scrub is passed through: the volume is
            // being made whole.
            let hydration = self.hydration_fetch_ended(first);
            match data {
                Ok(data) if hydration && !self.hydration_passes() => {
                    self.hydration_filled(first, count, data)
                }
                Ok(data) if hydration || self.passes_through(first, count) => {
                    self.pass(first, count, data)
                }
                Ok(data) => {
                    if let Err(NoRoom) = self.fill(first, count, &data) {
                        self.pass_at_enospc(first, count, data);
                    }
                }
                Err(kind) => {
                    if hydration {
                        self.hydration_failed();
                    }
                    self.fail_reads(first, count, kind)
                }
            }
        }
        self.run_reads();
    }

    /// Whether the fetch of `first..first + count`, ended now, is passed
    /// through rather than filled: a scrub is passed through, and no
    /// channel's read waits for its blocks ([module docs](self)).
    fn passes_through(&self, first: u64, count: u64) -> bool {
        let Some(cache) = &self.cache else {
            return false;
        };
        cache.scrub
            && !cache.scrub_mutants.has(ScrubMutants::STORES)
            && !cache
                .awaited
                .iter()
                .any(|read| read.first < first + count && first < read.first + read.count)
    }

    /// The fetch of `first..first + count` has ended with `data` while a
    /// scrub is passed through: nothing is written nor marked, and the
    /// content is kept only if a waiting read overlaps it.
    fn pass(&mut self, first: u64, count: u64, data: Buf) {
        if let Some(cache) = &mut self.cache {
            cache.figures.passed += count;
        }
        self.keep_passed(first, count, data, false);
    }

    /// The fill of the fetch of `first..first + count` met a full file
    /// system (ENOSPC from its write of the image; [`InPlace::fill`]):
    /// the fetch is passed through as a scrub's is ([`InPlace::pass`]),
    /// the content kept, not stored, for the kernel's reads that wait
    /// for it, which are answered from it as a scrub's are
    /// ([`InPlace::answer_passed`]); the blocks the fill did not write
    /// stay absent, and a later read of them fetches again. Neither the
    /// reads nor the volume fail (M3.8, the lead's ruling on the cache
    /// rig's ENOSPC run): a read fails only if its fetch does. The
    /// channel's reads that wait for the blocks are answered from the
    /// content too, when they are asked again (M3.9's preparation;
    /// [`InPlace::volume_read_waits`]). The blocks the fill left absent
    /// are counted in `enospc_passed`, not in `passed`, a scrub's
    /// figure.
    pub(super) fn pass_at_enospc(&mut self, first: u64, count: u64, data: Buf) {
        let mutants = self.cache.as_ref().map(|cache| cache.scrub_mutants);
        if mutants.is_some_and(|m| m.has(ScrubMutants::ENOSPC_FAILS_READS)) {
            // The defect: the fetch fails as one that ended in an error.
            self.fail_reads(first, count, io::ErrorKind::StorageFull);
            return;
        }
        if mutants.is_some_and(|m| m.has(ScrubMutants::ENOSPC_MARKS)) {
            // The defect: the blocks are marked present though the fill
            // wrote none of them.
            let _ = self.mark_present(first * BLOCK_SIZE, count * BLOCK_SIZE);
            return;
        }
        let more = self.more;
        if more.has(MoreMutants::CHANNEL_ENOSPC_FAILS) {
            // The defect: the channel's reads fail, as before M3.9's
            // preparation.
            self.fail_awaited(first, count, io::ErrorKind::StorageFull);
        }
        if let Some(cache) = &mut self.cache {
            let left = cache
                .map
                .runs(first, count)
                .into_iter()
                .filter(|&(_, _, present)| !present)
                .map(|(_, n, _)| n)
                .sum::<u64>();
            if more.has(MoreMutants::ENOSPC_COUNTED_AS_SCRUB) {
                cache.figures.passed += left;
            } else {
                cache.figures.enospc_passed += left;
            }
        }
        self.keep_passed(first, count, data, true);
    }

    /// Keep `data`, the content of the fetch of `first..first + count`
    /// passed through (`enospc`: a fill's that met ENOSPC, else a
    /// scrub's), if a waiting read overlaps it: the kernel's, or the
    /// channel's (M3.9's preparation).
    fn keep_passed(&mut self, first: u64, count: u64, data: Buf, enospc: bool) {
        let channel = !self.more.has(MoreMutants::CHANNEL_CONTENT_DROPPED);
        let Some(cache) = &mut self.cache else {
            return;
        };
        let wanted = cache.reads.iter().any(|request| match &request.op {
            Op::Read { offset, buf } => {
                let (from, n) = blocks(*offset, buf.len() as u64);
                from < first + count && first < from + n
            }
            _ => false,
        }) || (channel
            && cache
                .awaited
                .iter()
                .any(|read| read.first < first + count && first < read.first + read.count));
        if wanted {
            cache.passed.push(Passed {
                first,
                count,
                data,
                enospc,
            });
        }
    }

    /// Let go the content passed through that no waiting read overlaps,
    /// the kernel's nor the channel's.
    fn let_go_passed(&mut self) {
        let channel = !self.more.has(MoreMutants::CHANNEL_CONTENT_DROPPED);
        let Some(cache) = &mut self.cache else {
            return;
        };
        let Cache {
            reads,
            awaited,
            passed,
            ..
        } = cache;
        passed.retain(|kept| {
            reads.iter().any(|request| match &request.op {
                Op::Read { offset, buf } => {
                    let (from, n) = blocks(*offset, buf.len() as u64);
                    kept.overlaps(from, n)
                }
                _ => false,
            }) || (channel
                && awaited
                    .iter()
                    .any(|read| kept.overlaps(read.first, read.count)))
        });
    }

    /// The content passed through kept now, for the tests.
    #[cfg(test)]
    pub(crate) fn passed_kept(&self) -> usize {
        self.cache.as_ref().map_or(0, |cache| cache.passed.len())
    }

    /// Plant `mutants` of [`MoreMutants`], for the tests.
    #[cfg(test)]
    pub(crate) fn plant_more(&mut self, mutants: u32) {
        self.more = MoreMutants(mutants);
        if let Some(state) = &mut self.state {
            state.plant_more(self.more);
        }
    }

    /// Copy into `buf`, the channel's read of blocks from `first` as the
    /// image holds them, the absent blocks from the content kept of
    /// fetches passed through, which covers every one of them
    /// ([`InPlace::volume_read_waits`]); then the read is answered: its
    /// range goes, and the content no waiting read overlaps is let go.
    pub(super) fn answer_channel_passed(&mut self, first: u64, buf: &mut Buf) {
        let count = buf.blocks() as u64;
        let counted = !self.more.has(MoreMutants::ENOSPC_READS_UNCOUNTED);
        let Some(cache) = &mut self.cache else {
            return;
        };
        let mut enospc = false;
        for (from, n, present) in cache.map.runs(first, count) {
            if present {
                continue;
            }
            for block in from..from + n {
                let Some(kept) = cache.passed.iter().find(|kept| kept.holds(block)) else {
                    continue;
                };
                enospc |= kept.enospc;
                let at = ((block - first) * BLOCK_SIZE) as usize;
                let from = ((block - kept.first) * BLOCK_SIZE) as usize;
                buf[at..at + BLOCK_SIZE as usize]
                    .copy_from_slice(&kept.data[from..from + BLOCK_SIZE as usize]);
            }
        }
        if enospc && counted {
            cache.figures.enospc_channel_reads += 1;
        }
        if self.more.has(MoreMutants::CHANNEL_CONTENT_KEPT) {
            // The defect: the read's range stays, and the content with it.
            return;
        }
        cache
            .awaited
            .retain(|read| !(read.first == first && read.count == count));
        self.let_go_passed();
    }

    /// Whether every absent block of `len` bytes at `offset` is in the
    /// content kept of a fetch passed through.
    fn passed_covers(&self, offset: u64, len: u64) -> bool {
        let Some(cache) = &self.cache else {
            return false;
        };
        if cache.passed.is_empty() {
            return false;
        }
        let (first, count) = blocks(offset, len);
        cache
            .map
            .runs(first, count)
            .into_iter()
            .filter(|&(_, _, present)| !present)
            .all(|(from, n, _)| (from..from + n).all(|b| cache.passed.iter().any(|k| k.holds(b))))
    }

    /// Answer the read `id` of `buf` at `offset` from what a scrub's
    /// fetches passed through, on the store's thread: its present blocks
    /// read from the image now, its absent ones copied from the kept
    /// content ([module docs](self)). Nothing is stored. A failed read
    /// of the image fails only this request, as on the threads.
    fn answer_passed(&mut self, id: RequestId, offset: u64, mut buf: Buf) {
        let len = buf.len() as u64;
        self.touch(offset, len, super::evict::Touch::Read);
        let Some(cache) = &self.cache else {
            return;
        };
        let (first, count) = blocks(offset, len);
        let mut result = Ok(());
        let mut enospc = false;
        for (from, n, present) in cache.map.runs(first, count) {
            let lo = ((from - first) * BLOCK_SIZE) as usize;
            let hi = lo + (n * BLOCK_SIZE) as usize;
            if present {
                let read = if self.io.direct {
                    self.home
                        .read_direct_at(from * BLOCK_SIZE, &mut buf[lo..hi])
                } else {
                    self.home.read_at(from * BLOCK_SIZE, &mut buf[lo..hi])
                };
                if let Err(e) = read {
                    result = Err(BlkError::Io(e.kind()));
                    break;
                }
                continue;
            }
            for block in from..from + n {
                let at = ((block - first) * BLOCK_SIZE) as usize;
                let Some(kept) = cache.passed.iter().find(|kept| kept.holds(block)) else {
                    // Not reached: the read runs only once every absent
                    // block is covered ([`InPlace::passed_covers`]).
                    result = Err(BlkError::Io(io::ErrorKind::Other));
                    break;
                };
                enospc |= kept.enospc;
                let from = ((block - kept.first) * BLOCK_SIZE) as usize;
                buf[at..at + BLOCK_SIZE as usize]
                    .copy_from_slice(&kept.data[from..from + BLOCK_SIZE as usize]);
            }
        }
        if enospc && result.is_ok() && !self.more.has(MoreMutants::ENOSPC_READS_UNCOUNTED) {
            if let Some(cache) = &mut self.cache {
                cache.figures.enospc_reads += 1;
            }
        }
        self.complete(id, result, Some(buf));
    }

    /// Let a scrub's misses pass through, or stop (M3.8, step 6b; the
    /// M3 notes' N3, "Scrub"): the agent says whether a scrub of the
    /// pool runs (`scrub running=yes|no` on the daemon's channel).
    /// While one does, a miss is fetched, returned and not stored: it
    /// asks for its own absent blocks only, and the fetch's content is
    /// kept in memory, never written to the image, only while a waiting
    /// read overlaps it. Kept in memory only, false at each start;
    /// nothing on a `complete` volume. Turning it off changes no read
    /// waiting: content kept for one still answers it, and a fetch
    /// that ends from then on is filled. Each `yes` ends it
    /// [`SCRUB_EXPIRES`] from now unless another comes
    /// ([`InPlace::scrub_timer`]); told now, on the monotonic clock
    /// ([`InPlace::pass_scrub_through_at`]).
    pub fn pass_scrub_through(&mut self, running: bool) {
        self.pass_scrub_through_at(running, Instant::now());
    }

    /// [`InPlace::pass_scrub_through`], told at `now`: a `yes` sets the
    /// end at `now` plus [`SCRUB_EXPIRES`], a `no` clears it.
    pub fn pass_scrub_through_at(&mut self, running: bool, now: Instant) {
        if let Some(cache) = &mut self.cache {
            let renews = !cache.scrub_mutants.has(ScrubMutants::YES_NOT_RENEWED);
            let until = match (running, cache.scrub_until) {
                (false, _) => None,
                (true, Some(until)) if cache.scrub && !renews => Some(until),
                (true, _) => now.checked_add(SCRUB_EXPIRES),
            };
            cache.scrub = running;
            cache.scrub_until = until;
        }
    }

    /// The scrub's expiry (the cache's module docs, "A scrub passed
    /// through"), looked at `now` by the store's thread: where a scrub
    /// is passed through and no `scrub running=yes` came in the last
    /// [`SCRUB_EXPIRES`], the pass-through ends, as at `no`, and the
    /// expiry is counted (`scrub_expired`). Whether it ended now, for
    /// the daemon's line. Arithmetic only: nothing waits or sleeps.
    /// Nothing on a `complete` volume.
    pub fn scrub_timer(&mut self, now: Instant) -> bool {
        let Some(cache) = &mut self.cache else {
            return false;
        };
        if cache.scrub_mutants.has(ScrubMutants::NEVER_EXPIRES) {
            return false;
        }
        match cache.scrub_until {
            Some(until) if cache.scrub && now >= until => {
                cache.scrub = false;
                cache.scrub_until = None;
                cache.figures.scrub_expired += 1;
                true
            }
            _ => false,
        }
    }

    /// Plant `mutants` of the scrub's pass-through, for the tests.
    #[cfg(test)]
    pub(crate) fn plant_scrub(&mut self, mutants: u8) {
        if let Some(cache) = &mut self.cache {
            cache.scrub_mutants = ScrubMutants(mutants);
        }
    }

    /// Whether a `cache` volume passes a scrub's misses through; `None`
    /// for a `complete` one.
    pub fn scrub_passed_through(&self) -> Option<bool> {
        self.cache.as_ref().map(|cache| cache.scrub)
    }

    /// The reads that a failed fetch of `first..first + count` fails
    /// with `kind`: the kernel's at once, and the channel's when asked
    /// again. A read fails only where the fetch lay within its own
    /// blocks, and a block of it is still absent. A read whose blocks in
    /// the span are all present, as after a write, did not need the
    /// fetch (finding 1 of #202's review; Gemini on #202). A fetch that
    /// reached past the read's blocks was read-ahead, or another read's:
    /// the read is not failed, and asks for its own blocks alone (B1 of
    /// #203's review), so a block that fails fails only the reads of
    /// it.
    fn fail_reads(&mut self, first: u64, count: u64, kind: io::ErrorKind) {
        self.fail_awaited(first, count, kind);
        let fails = self.fails(first, count);
        let Some(cache) = &mut self.cache else {
            return;
        };
        let mut failed = Vec::new();
        let mut kept = VecDeque::new();
        for request in std::mem::take(&mut cache.reads) {
            let hit = match &request.op {
                Op::Read { offset, buf } => {
                    let (from, n) = blocks(*offset, buf.len() as u64);
                    fails(&cache.map, from, n)
                }
                _ => false,
            };
            if hit {
                failed.push(request);
            } else {
                kept.push_back(request);
            }
        }
        cache.reads = kept;
        for Request { id, op } in failed {
            let buf = super::buffer_of(op);
            self.complete(id, Err(BlkError::Io(kind)), buf);
        }
    }

    /// The channel's reads that a failed fetch of `first..first + count`
    /// fails with `kind`, when they are asked again
    /// ([`InPlace::fail_reads`]).
    fn fail_awaited(&mut self, first: u64, count: u64, kind: io::ErrorKind) {
        let fails = self.fails(first, count);
        let Some(cache) = &mut self.cache else {
            return;
        };
        for read in &mut cache.awaited {
            if read.failed.is_none() && fails(&cache.map, read.first, read.count) {
                read.failed = Some(kind);
            }
        }
    }

    /// Whether a failed fetch of `first..first + count` fails a read of
    /// blocks `from..from + n`, given the map
    /// ([`InPlace::fail_reads`]).
    fn fails(&self, first: u64, count: u64) -> impl Fn(&PresentMap, u64, u64) -> bool {
        let overlap_only = self.mutants.has(Mutants::CACHE_FAIL_ON_WINDOW);
        let end = first + count;
        move |map: &PresentMap, from: u64, n: u64| {
            let lo = from.max(first);
            let hi = (from + n).min(end);
            let within = overlap_only || (from <= first && end <= from + n);
            within && lo < hi && !map.all_present(lo, hi - lo)
        }
    }

    /// Write the base's blocks `first..first + count`, `data`, into the
    /// image where they are still absent and no write on the threads is
    /// writing them, and mark them present.
    ///
    /// A write of the image that returns ENOSPC stops the fill with
    /// `Err(NoRoom)`: the blocks it did not fill stay absent, nothing of
    /// them is marked, and the fetch is passed through
    /// ([`InPlace::pass_at_enospc`]): its waiting reads are answered from
    /// its content, and a later read of the blocks fetches again. A
    /// full file system fails neither a read whose fetch succeeded nor
    /// the volume (M3.8, the lead's rulings): a fill is no write of the
    /// volume's, and there is nothing to hold and try again. Any other
    /// error of the write, or of the map's pages, fails the volume as
    /// before (`Ok`: the waiting reads then fail with it).
    fn fill(&mut self, first: u64, count: u64, data: &Buf) -> Result<(), NoRoom> {
        self.fill_from(first, count, data, false)
    }

    /// [`InPlace::fill`]; with `over_present`, a defect's, every block
    /// of the fetch is written, present ones too.
    pub(super) fn fill_from(
        &mut self,
        first: u64,
        count: u64,
        data: &Buf,
        over_present: bool,
    ) -> Result<(), NoRoom> {
        if self.failed {
            return Ok(());
        }
        let Some(cache) = &self.cache else {
            return Ok(());
        };
        let runs: Vec<(u64, u64)> =
            if over_present || self.mutants.has(Mutants::CACHE_FILL_OVER_PRESENT) {
                vec![(first, count)]
            } else {
                cache
                    .map
                    .runs(first, count)
                    .into_iter()
                    .filter(|&(_, _, present)| !present)
                    .map(|(first, count, _)| (first, count))
                    .collect()
            };
        let writing = self.writing_blocks();
        for (run_first, run_count) in runs {
            let mut at = run_first;
            let end = run_first + run_count;
            while at < end {
                let busy = |b: u64| writing.iter().any(|&(lo, hi)| lo <= b && b < hi);
                if busy(at) {
                    at += 1;
                    continue;
                }
                let mut to = at + 1;
                while to < end && !busy(to) {
                    to += 1;
                }
                let from = ((at - first) * BLOCK_SIZE) as usize;
                let len = ((to - at) * BLOCK_SIZE) as usize;
                let bytes = &data[from..from + len];
                let written = if self.io.direct {
                    self.home.write_direct_at(at * BLOCK_SIZE, bytes)
                } else {
                    self.home.write_at(at * BLOCK_SIZE, bytes)
                };
                if let Err(e) = &written {
                    if super::space::is_enospc(e) && !self.mutants.has(Mutants::FILL_ENOSPC_FAILS) {
                        // What the write left of itself, in blocks still
                        // absent, is a change all the same.
                        self.unsynced = true;
                        return Err(NoRoom);
                    }
                }
                if self.mutated(written).is_err() {
                    return Ok(());
                }
                if self
                    .mark_present(at * BLOCK_SIZE, (to - at) * BLOCK_SIZE)
                    .is_err()
                {
                    return Ok(());
                }
                self.touch(
                    at * BLOCK_SIZE,
                    (to - at) * BLOCK_SIZE,
                    super::evict::Touch::Fill,
                );
                if let Some(cache) = &mut self.cache {
                    cache.figures.filled += to - at;
                }
                at = to;
            }
        }
        Ok(())
    }

    /// Run, in order, the waiting reads whose blocks are all present and
    /// that need not wait for a request on the threads; begin the
    /// fetches the others need. On a failed volume every waiting read
    /// fails.
    pub(super) fn run_reads(&mut self) {
        let Some(cache) = &mut self.cache else {
            return;
        };
        if cache.reads.is_empty() {
            // Content kept for reads that wait (a scrub passed through,
            // a fill at ENOSPC) is let go with the last of them, but
            // what a channel's read waits for (M3.9's preparation).
            self.let_go_passed();
            return;
        }
        let waiting = std::mem::take(&mut cache.reads);
        if self.failed {
            cache.passed.clear();
            for Request { id, op } in waiting {
                let buf = super::buffer_of(op);
                self.complete(id, Err(BlkError::Failed), buf);
            }
            return;
        }
        let mut kept = VecDeque::new();
        for request in waiting {
            // Ready: every block present, or every absent one in what a
            // scrub's fetches passed through (step 6b).
            let (ready, passed) = match &request.op {
                Op::Read { offset, buf } => {
                    let len = buf.len() as u64;
                    if !self.absent(*offset, len) {
                        (true, false)
                    } else {
                        (self.passed_covers(*offset, len), true)
                    }
                }
                _ => (true, false),
            };
            if ready && !self.must_wait(&request.op) {
                match request.op {
                    Op::Read { offset, buf } if passed => {
                        self.answer_passed(request.id, offset, buf);
                    }
                    op => self.execute(request.id, op),
                }
            } else {
                kept.push_back(request);
            }
        }
        if let Some(cache) = &mut self.cache {
            kept.append(&mut cache.reads);
            cache.reads = kept;
        }
        // Content no waiting read overlaps is let go.
        self.let_go_passed();
        self.ask_fetches(false);
    }

    /// Mark the blocks of `len` bytes at `offset` present, once their
    /// data write has returned, and write the map's pages that change,
    /// before the request's completion leaves. A failure of either
    /// fails the volume.
    pub(super) fn mark_present(&mut self, offset: u64, len: u64) -> Result<(), BlkError> {
        let direct = self.io.direct;
        let Some(cache) = &mut self.cache else {
            return Ok(());
        };
        let (first, count) = blocks(offset, len);
        let written = match cache.map.mark(first, count) {
            // Not reachable before M3.8: the table has a slot for each
            // chunk of the volume. N3's hold-and-retry is M3.8's.
            Err(full) => Err(io::Error::other(full.to_string())),
            Ok(_) => write_pages(cache, direct),
        };
        self.note_overshoot();
        if written.is_err() {
            self.fail();
            self.settle_failed();
            return Err(BlkError::Failed);
        }
        Ok(())
    }

    /// A sync of the image begins: take the tentative bits it covers.
    pub(super) fn cache_sync_begins(&mut self) {
        let firm_now = self.mutants.has(Mutants::CACHE_FIRM_BEFORE_SYNC);
        let Some(cache) = &mut self.cache else {
            return;
        };
        let firming = cache.map.firm_begin();
        if firm_now {
            // The defect: firm before the image's sync has ended.
            cache.map.firm(firming);
            let _ = write_pages(cache, self.io.direct);
            return;
        }
        cache.firming = Some(firming);
    }

    /// The image's sync has ended well. Where it covered tentative bits,
    /// they are made firm, the pages written and the map's sync begun:
    /// the flushes complete when it ends (`true`). Otherwise `false`:
    /// they complete now.
    pub(super) fn cache_image_synced(&mut self) -> bool {
        let direct = self.io.direct;
        let wake = self.wake.clone();
        let Some(cache) = &mut self.cache else {
            return false;
        };
        let Some(firming) = cache.firming.take() else {
            return false;
        };
        if firming.is_empty() {
            return false;
        }
        cache.map.firm(firming);
        if matches!(cache.header, HeaderJob::UnderWay) {
            // The header's sync holds the file: the pages are written
            // now, and their sync begins when it ends
            // (`InPlace::header_synced`).
            cache.syncing = true;
            if write_pages(cache, direct).is_err() {
                cache.syncing = false;
                self.fail();
                self.settle_failed();
                return true;
            }
            cache.flush_waits = true;
            return true;
        }
        let begun = write_pages(cache, direct).and_then(|()| {
            cache.map.sync_begin();
            cache.file.sync_begin(Box::new(move || {
                if let Some(wake) = wake {
                    wake();
                }
            }))
        });
        cache.syncing = true;
        match begun {
            Ok(()) => {}
            Err(e) if NotBegun::is(&e) => {
                let synced = cache.file.sync();
                self.cache_map_synced(synced);
            }
            Err(e) => self.cache_map_synced(Err(e)),
        }
        true
    }

    /// See whether the map's sync for a flush has ended; with `wait`,
    /// wait for it. Whether one was under way.
    pub(super) fn settle_cache(&mut self, wait: bool) -> bool {
        let Some(cache) = &mut self.cache else {
            return false;
        };
        if !cache.syncing {
            return false;
        }
        if cache.flush_waits {
            // The header's sync first: its end begins the flush's.
            if let Some(result) = cache.file.sync_end(wait) {
                self.header_synced(result);
            }
            if !wait {
                return true;
            }
        }
        let Some(cache) = &mut self.cache else {
            return true;
        };
        if cache.syncing {
            if let Some(result) = cache.file.sync_end(wait) {
                self.cache_map_synced(result);
            }
        }
        true
    }

    /// Begin the flush's map sync, whose pages are written, now that
    /// the file is free.
    fn begin_flush_map_sync(&mut self) {
        let wake = self.wake.clone();
        let Some(cache) = &mut self.cache else {
            return;
        };
        cache.flush_waits = false;
        cache.map.sync_begin();
        let begun = cache.file.sync_begin(Box::new(move || {
            if let Some(wake) = wake {
                wake();
            }
        }));
        match begun {
            Ok(()) => {}
            Err(e) if NotBegun::is(&e) => {
                let synced = cache.file.sync();
                self.cache_map_synced(synced);
            }
            Err(e) => self.cache_map_synced(Err(e)),
        }
    }

    /// Record `change` in a `cache` volume's present map and begin the
    /// sync of its header (M3.1c): the header's page is written now, and
    /// its sync begins now or, where a flush's map sync is under way,
    /// when that ends. [`InPlace::cache_base_changed`] is its end.
    /// Refused on a volume that is not `cache`, that has failed, or
    /// where the end of an earlier change has not been taken. A failed
    /// write fails the volume.
    pub fn change_cache_base(&mut self, change: BaseChange) -> io::Result<()> {
        let direct = self.io.direct;
        let keeps_pending = self.mutants.has(Mutants::CACHE_ADVANCE_KEEPS_PENDING);
        let failed = self.failed;
        let Some(cache) = &mut self.cache else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the volume is not a cache volume",
            ));
        };
        if !matches!(cache.header, HeaderJob::Idle) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a change of the base is under way",
            ));
        }
        if failed {
            return Err(io::Error::other("the volume has failed"));
        }
        match change {
            BaseChange::Pending(cut) => cache.map.set_pending(cut),
            // The defect: the base moves and the pending cut stays.
            BaseChange::Advance(commit) if keeps_pending => cache.map.set_base(commit),
            BaseChange::Advance(commit) => {
                cache.map.advance(commit);
                // The fetch reads the new base from here on: an evicted
                // block holds what it holds (M3.8, step 4). Blocks never
                // written hold the same in either.
                cache.fetch.set_base(commit);
            }
        }
        let pages = cache.map.write_begin_header();
        if let Err(e) = write_these(cache, direct, pages) {
            self.fail();
            self.settle_failed();
            return Err(e);
        }
        if cache.syncing {
            cache.header = HeaderJob::Wanted;
        } else {
            self.begin_header_sync();
        }
        Ok(())
    }

    /// Begin the header's sync, the file being free.
    fn begin_header_sync(&mut self) {
        let unsynced = self.mutants.has(Mutants::CACHE_BASE_UNSYNCED);
        let wake = self.wake.clone();
        let Some(cache) = &mut self.cache else {
            return;
        };
        if unsynced {
            // The defect: the change is answered with no sync.
            cache.header = HeaderJob::Ended(Ok(()));
            return;
        }
        cache.map.sync_begin();
        cache.header = HeaderJob::UnderWay;
        let begun = cache.file.sync_begin(Box::new(move || {
            if let Some(wake) = wake {
                wake();
            }
        }));
        match begun {
            Ok(()) => {}
            Err(e) if NotBegun::is(&e) => {
                let synced = cache.file.sync();
                self.header_synced(synced);
            }
            Err(e) => self.header_synced(Err(e)),
        }
    }

    /// The header's sync has ended with `result`: a failure fails the
    /// volume. A flush's map sync that waited for it begins.
    fn header_synced(&mut self, result: io::Result<()>) {
        let Some(cache) = &mut self.cache else {
            return;
        };
        cache.map.synced(result.is_ok());
        let failed = result.is_err();
        cache.header = HeaderJob::Ended(result);
        let flush_waits = cache.flush_waits;
        if failed {
            if flush_waits {
                cache.flush_waits = false;
                cache.syncing = false;
            }
            self.fail();
            self.settle_failed();
            return;
        }
        if flush_waits {
            self.begin_flush_map_sync();
        }
    }

    /// The end of the change [`InPlace::change_cache_base`] began:
    /// `None` while its sync has not ended (only `wait` false answers
    /// so), and where none was begun; else its outcome, `Ok` once the
    /// header is durable. With `wait`, a flush's map sync it waits
    /// behind is waited for first.
    pub fn cache_base_changed(&mut self, wait: bool) -> Option<io::Result<()>> {
        loop {
            let cache = self.cache.as_mut()?;
            match std::mem::take(&mut cache.header) {
                HeaderJob::Idle => return None,
                HeaderJob::Ended(result) => return Some(result),
                HeaderJob::Wanted => {
                    cache.header = HeaderJob::Wanted;
                    if !wait {
                        return None;
                    }
                    // The flush's map sync first; its end begins this.
                    if !self.settle_cache(true) {
                        // Not reached: a wanted sync waits for a flush's.
                        self.begin_header_sync();
                    }
                }
                HeaderJob::UnderWay => {
                    cache.header = HeaderJob::UnderWay;
                    let ended = cache.file.sync_end(wait)?;
                    self.header_synced(ended);
                }
            }
        }
    }

    /// The pending cut a `cache` volume's map records (M3.1c).
    pub fn cache_pending(&self) -> Option<PendingCut> {
        self.cache.as_ref().and_then(|cache| cache.map.pending())
    }

    /// What a rebase approved, where a `cache` volume's map is marked
    /// rebased (M3.8 Q8): kept from the rebase until the next advance of
    /// the base. A store is never started under a mark of a rebase begun
    /// (the open refuses it).
    pub fn cache_rebased(&self) -> Option<Approved> {
        match self.cache.as_ref()?.map.rebase_mark()? {
            RebaseMark::Rebased(approved) => Some(approved),
            RebaseMark::Begun(_) => None,
        }
    }

    /// Plant the rebase's `mutants` in a `cache` volume's map, for the
    /// tests.
    #[cfg(test)]
    pub(crate) fn plant_rebase(&mut self, mutants: u16) {
        if let Some(cache) = &mut self.cache {
            cache
                .map
                .plant_rebase(super::present::RebaseMutants(mutants));
        }
    }

    /// Let a `cache` volume's eviction go on, or stop it (M3.1c): the
    /// uploader's check says whether head descends from the base. Kept
    /// in memory only, and false at each start until a check.
    pub fn allow_cache_eviction(&mut self, allowed: bool) {
        if let Some(cache) = &mut self.cache {
            cache.eviction_allowed = allowed;
        }
        // Allowed, it wakes the pass, and the writes held by the bound
        // are tried again (M3.8, item 1, points 3 and 6).
        if allowed {
            self.wake_pass();
            self.run_pass();
            if !self.mutants.has(super::Mutants::HELD_WOKEN_BY_TIMER_ONLY) {
                self.run_held();
            }
            #[cfg(any(test, feature = "test-hooks"))]
            self.no_wake_allowed(Instant::now());
        }
    }

    /// Whether the uploader's check of a held cut is to come (M3.8,
    /// step 5): the upload driver says so while it can run a check, and
    /// says not once it rests for good. Kept in memory only, and false
    /// at each start until the driver says so. Told it is not, the
    /// writes held by the bound are tried again: with eviction not
    /// allowed they go past the bound (`evict.rs`, `BoundCheck::NoCheck`).
    pub fn uploader_check_pending(&mut self, pending: bool) {
        if let Some(cache) = &mut self.cache {
            cache.check_pending = pending;
        }
        if !pending
            && self.unpending_reruns_held()
            && !self.mutants.has(super::Mutants::HELD_WOKEN_BY_TIMER_ONLY)
        {
            self.run_held();
        }
    }

    /// Whether the uploader's check is to come, as the driver last said;
    /// `None` for a `complete` volume.
    pub fn cache_check_pending(&self) -> Option<bool> {
        self.cache.as_ref().map(|cache| cache.check_pending)
    }

    /// Whether a `cache` volume's eviction may go on; `None` for a
    /// `complete` one.
    pub fn cache_eviction_allowed(&self) -> Option<bool> {
        self.cache.as_ref().map(|cache| cache.eviction_allowed)
    }

    /// The map's sync for a flush has ended with `result`: the flushes
    /// complete, or the volume fails.
    fn cache_map_synced(&mut self, result: io::Result<()>) {
        let mut wanted = false;
        if let Some(cache) = &mut self.cache {
            cache.syncing = false;
            cache.map.synced(result.is_ok());
            if matches!(cache.header, HeaderJob::Wanted) {
                if result.is_ok() {
                    wanted = true;
                } else {
                    cache.header =
                        HeaderJob::Ended(Err(io::Error::other("the present map's sync failed")));
                }
            }
        }
        if wanted {
            // The header's sync, which waited for the file.
            self.begin_header_sync();
        }
        match result {
            Ok(()) => self.flushes_synced(),
            Err(_) => {
                self.fail();
                self.settle_failed();
            }
        }
    }

    /// Take the marks up in this boot, before the start's sync of the
    /// image: in another boot the blocks that held only tentative marks
    /// are deallocated where the file system can, in whole write units
    /// ([`Cache::write_unit`]: a unit punched in part would be rewritten
    /// whole below, its firm blocks with it, unsynced until that sync),
    /// and that sync covers it. Only space is at stake: an absent block is never read from
    /// the image, and a fill or a write replaces it. A file system that
    /// cannot deallocate keeps them; another failure refuses the start
    /// (the conservative reading), with nothing of the map written,
    /// and the next start in this boot drops them again, since the
    /// header still names another boot (or none).
    ///
    /// A start that acknowledges a failure finds the header naming no
    /// boot: its open wrote that, durably, before the marker went
    /// ([`PresentMap::distrust`]), so it and every later start take the
    /// marks up as in another boot, whatever boot wrote them. A boot id
    /// of all zeros is refused: it would be taken for that one.
    pub(super) fn take_up_marks(&mut self, boot: [u8; 16]) -> Result<(), String> {
        let wake = self.wake.clone();
        let firm_now = self.mutants.has(Mutants::CACHE_FIRM_BEFORE_START_SYNC);
        let keep_blocks = self.mutants.has(Mutants::CACHE_TAKE_UP_KEEPS_BLOCKS);
        let direct = self.io.direct;
        let Some(cache) = &mut self.cache else {
            return Ok(());
        };
        if boot == NO_BOOT {
            return Err("this boot's id is all zeros, which the present map reserves".into());
        }
        // A map with no base cannot say what its absent blocks hold. A
        // created `cache` volume always names one (`create_present`); a
        // map without it is refused rather than read from some other
        // commit (design D8).
        let Some(base) = cache.map.base() else {
            return Err("the present map names no base commit".into());
        };
        cache.fetch.set_base(base);
        cache
            .fetch
            .set_wake(wake.unwrap_or_else(|| std::sync::Arc::new(|| {})));
        match cache.map.take_up(boot) {
            // Firm once the start's sync has succeeded
            // ([`InPlace::write_present`]).
            TakeUp::SameBoot => {
                cache.figures.taken_up = TakenUp::SameBoot;
                if firm_now {
                    // The defect: firm, and the pages on the device,
                    // before the sync that makes their blocks durable.
                    let firming = cache.map.firm_begin();
                    cache.map.firm(firming);
                    write_pages(cache, direct)
                        .map_err(|e| format!("writing the present map: {e}"))?;
                }
            }
            TakeUp::OtherBoot(runs) => {
                let mut dropped = 0;
                for (first, count) in runs {
                    dropped += count;
                    if keep_blocks {
                        // The defect: the blocks stay allocated.
                        continue;
                    }
                    // Whole write units only (M3.9's preparation, the
                    // page-size audit): a unit punched in part is
                    // rewritten whole below, a firm neighbour's bytes
                    // with it, and not synced until the start's sync. A
                    // dropped block left allocated costs only space.
                    let unit = cache.write_unit;
                    let at = (first * BLOCK_SIZE).div_ceil(unit) * unit;
                    let end = (first + count) * BLOCK_SIZE / unit * unit;
                    if at >= end {
                        continue;
                    }
                    match self.home.deallocate(at, end - at) {
                        Ok(()) => {}
                        Err(e) if e.kind() == io::ErrorKind::Unsupported => {}
                        Err(e) => return Err(format!("deallocating dropped blocks: {e}")),
                    }
                }
                cache.figures.taken_up = TakenUp::OtherBoot(dropped);
            }
        }
        Ok(())
    }

    /// Once the start's sync of the image has succeeded: in the boot
    /// that wrote the marks, their blocks are durable now and the
    /// tentative ones are made firm. The map is then written and synced
    /// before the store serves, in two steps: the pages of slots, then
    /// the header that names this boot, each synced (F2 of #198's
    /// review). In another boot the slots' pages clear the dropped
    /// marks, and the header may be durable only after them: a start cut
    /// short in between finds the old boot still named and drops the
    /// marks again. The open synced the file before anything is written
    /// over a copy it read (F3).
    pub(super) fn write_present(&mut self) -> Result<(), String> {
        let direct = self.io.direct;
        let together = self.mutants.has(Mutants::PRESENT_HEADER_WITH_SLOTS);
        let one_sync = self.mutants.has(Mutants::PRESENT_SLOTS_HEADER_ONE_SYNC);
        let Some(cache) = &mut self.cache else {
            return Ok(());
        };
        if cache.figures.taken_up == TakenUp::SameBoot {
            let firming = cache.map.firm_begin();
            cache.map.firm(firming);
        }
        let header_last = !together && cache.map.header_dirty();
        // The header's page is taken from the map only once the slots'
        // sync has ended: taken before it, the slots' sync would record
        // the header's new copy as synced before it was written (Gemini
        // on #198 at 3ec215c).
        let slots = if header_last {
            cache.map.write_begin_slots()
        } else {
            cache.map.write_begin()
        };
        if header_last && one_sync {
            write_these(cache, direct, slots)
                .map_err(|e| format!("writing the present map: {e}"))?;
            let header = cache.map.write_begin();
            return write_and_sync(cache, direct, header);
        }
        write_and_sync(cache, direct, slots)?;
        if header_last {
            let header = cache.map.write_begin();
            write_and_sync(cache, direct, header)?;
        }
        Ok(())
    }

    /// The present blocks of `first..first + count`, as runs.
    pub(super) fn present_runs(&self, first: u64, count: u64) -> Vec<(u64, u64)> {
        self.cache.as_ref().map_or_else(Vec::new, |cache| {
            cache
                .map
                .runs(first, count)
                .into_iter()
                .filter(|&(_, _, present)| present)
                .map(|(first, count, _)| (first, count))
                .collect()
        })
    }

    /// A read of the volume for the channel (M3.3), on a `cache` volume:
    /// where a block is absent, the fetches it needs begin and the read
    /// is to be asked again (`Ok(true)`; N2's twelfth place). Where a
    /// fetch of its blocks ended in an error while it waited, the read
    /// answers with it, once, and the next read of the range begins a
    /// fetch again; a fetch that failed while no channel read waited for
    /// its blocks answers none (nit 1 of #198's review; its next look's
    /// answer (4)). The read is the same one when it is asked again for
    /// the same range: the channel asks again with what it asked first.
    /// Where every absent block is in content kept of a fetch passed
    /// through (a fill's that met ENOSPC, or a scrub's), the read is
    /// answered from it ([`ChannelRead::Passed`]; M3.9's preparation),
    /// as a kernel's read is ([`InPlace::answer_passed`]).
    pub(super) fn volume_read_waits(&mut self, first: u64, count: u64) -> io::Result<ChannelRead> {
        let covered = self.passed_covers(first * BLOCK_SIZE, count * BLOCK_SIZE);
        let Some(cache) = &mut self.cache else {
            return Ok(ChannelRead::Image);
        };
        let absent: Vec<(u64, u64)> = cache
            .map
            .runs(first, count)
            .into_iter()
            .filter(|&(_, _, present)| !present)
            .map(|(first, count, _)| (first, count))
            .collect();
        let at = cache
            .awaited
            .iter()
            .position(|read| read.first == first && read.count == count);
        if absent.is_empty() {
            if let Some(at) = at {
                cache.awaited.remove(at);
                self.let_go_passed();
            }
            return Ok(ChannelRead::Image);
        }
        match at.map(|at| (at, cache.awaited.get(at).and_then(|read| read.failed))) {
            Some((at, Some(kind))) => {
                cache.awaited.remove(at);
                self.let_go_passed();
                return Err(io::Error::new(kind, "a fetch of the base's blocks failed"));
            }
            _ if covered => return Ok(ChannelRead::Passed),
            Some((_, None)) => {}
            None => {
                if cache.awaited.len() == AWAITED_KEPT {
                    // The oldest goes, and the content kept for it with
                    // it, at the next let-go (`run_reads`).
                    cache.awaited.pop_front();
                }
                cache.awaited.push_back(Awaited {
                    first,
                    count,
                    failed: None,
                });
            }
        }
        // The channel's read asks for its own blocks only: no read-ahead.
        let own = if self.mutants.has(Mutants::CACHE_CHANNEL_AHEAD) {
            // The defect: none of its blocks is its own.
            Vec::new()
        } else {
            vec![(first, first + count)]
        };
        self.begin_fetches(absent, &own);
        Ok(ChannelRead::Wait)
    }

    /// The channel's read of `count` blocks from block `first` is no
    /// longer wanted: its asker stopped waiting, and the desk dropped it
    /// (M3.1c). Its range is let go, so that a fetch that fails later
    /// does not answer a new read of the same range with its error. A
    /// range not kept is nothing to forget.
    pub fn forget_volume_read(&mut self, first: u64, count: u64) {
        if self.mutants.has(Mutants::CACHE_READ_NOT_FORGOTTEN) {
            // The defect: the range stays until it is asked again.
            return;
        }
        if let Some(cache) = &mut self.cache {
            cache
                .awaited
                .retain(|read| !(read.first == first && read.count == count));
        }
        self.let_go_passed();
    }

    /// The base commit a `cache` volume's map names: the committed cut
    /// its absent blocks are read from. `None` for a `complete` volume.
    pub fn cache_base(&self) -> Option<[u8; 32]> {
        self.cache.as_ref().and_then(|cache| cache.map.base())
    }

    /// The figures of a `cache` volume; `None` for a `complete` one.
    /// Each is kept as it changes or read off what is kept, so that
    /// this costs nothing in proportion to the volume: the status takes
    /// it at every turn of the queue.
    pub fn cache_figures(&self) -> Option<CacheFigures> {
        let (used_image, used_copies, used_state) = self.used_by_kind()?;
        let overshoot = self.overshoot();
        let evicted = self.evict_figures();
        self.cache.as_ref().map(|cache| {
            let (present_blocks, slots_used) = cache.map.figures();
            // The value now, else the one recorded (Q6); an unbounded
            // volume recorded none.
            let parameter = self
                .dirty_data_max
                .or(cache.bound.map(|bound| bound.dirty_data_max));
            let floor = parameter.map_or(0, super::bound::floor);
            let size = self.geometry.size_bytes();
            let (bound, under_floor) = match cache.bound {
                Some(bound) => (
                    bound.bytes,
                    parameter.is_some_and(|parameter| {
                        bound.bytes < super::bound::least(size, parameter).total()
                    }),
                ),
                None => (0, false),
            };
            CacheFigures {
                present_blocks,
                slots_used,
                reads_waiting: cache.reads.len() as u64,
                used_image,
                used_copies,
                used_state,
                bound,
                dirty_data_max: self.dirty_data_max.unwrap_or(0),
                floor,
                under_floor,
                overshoot,
                // The reserve is the floor, for both policies (item 1,
                // point 5, and Q2).
                reserve: floor,
                evictable: evicted.evictable,
                past_bound: evicted.past_bound,
                evicted: evicted.evicted,
                passes: evicted.passes,
                scrub: cache.scrub,
                ahead_bytes: cache.ahead.saturating_mul(BLOCK_SIZE),
                fetching_bytes: cache.fetching_blocks.saturating_mul(BLOCK_SIZE),
                fetching_bytes_max: cache.fetching_blocks_max.saturating_mul(BLOCK_SIZE),
                ahead_cap: cache.ahead_cap,
                ..cache.figures
            }
        })
    }
}

/// Write the map's pages that are to be written.
pub(super) fn write_pages<F: File>(cache: &mut Cache<F>, direct: bool) -> io::Result<()> {
    let pages = cache.map.write_begin();
    write_these(cache, direct, pages)
}

/// Write `pages` of the present map and sync the file, the map told
/// what the sync covers; nothing where there are no pages.
fn write_and_sync<F: File>(
    cache: &mut Cache<F>,
    direct: bool,
    pages: Vec<(u64, Buf)>,
) -> Result<(), String> {
    if pages.is_empty() {
        return Ok(());
    }
    write_these(cache, direct, pages)
        .and_then(|()| {
            cache.map.sync_begin();
            let synced = cache.file.sync();
            cache.map.synced(synced.is_ok());
            synced
        })
        .map_err(|e| format!("writing the present map: {e}"))
}

/// Write `pages`, as [`PresentMap::write_begin`] gives them, by direct
/// I/O where the store's is.
fn write_these<F: File>(
    cache: &mut Cache<F>,
    direct: bool,
    pages: Vec<(u64, Buf)>,
) -> io::Result<()> {
    for (at, page) in pages {
        if direct {
            cache.file.write_direct_at(at, &page)?;
        } else {
            cache.file.write_at(at, &page)?;
        }
    }
    Ok(())
}
