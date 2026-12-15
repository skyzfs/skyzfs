//! The present map (M3 notes N1 and their amendments; work package
//! M3.1a).
//!
//! A volume of the `cache` policy holds on local flash only some of its
//! blocks; the others are its base's, in object storage, and are
//! fetched when read. The present map says which blocks are local. It
//! is kept for `cache` volumes only: a `complete` volume has none, and
//! every block of it is local (N2).
//!
//! # Marks
//!
//! The unit is the volume's block, 4 KiB. Each block has two bits:
//!
//! - **tentative**: its data write has returned, and no sync of the
//!   image has covered it yet;
//! - **firm**: a completed sync of the image covered it.
//!
//! A block is **present** when either bit is set. In the boot that
//! wrote them, tentative marks count as present: the data write
//! returned, and a death of the daemon alone loses nothing the device
//! was given. After a restart of the machine they count as absent: the
//! device's cache may have lost the data ([`PresentMap::take_up`]).
//! The header names the boot the marks were written in; the boot alone
//! decides (amendment B1).
//!
//! A write into a present block changes no mark: the block holds its
//! durable content or a later one whatever a power cut does, which is
//! what rule R10 allows. Only a write into an absent block marks it,
//! and the order is the store's:
//!
//! 1. the direct write of the image returns;
//! 2. the tentative bits are set ([`PresentMap::mark`]) and the pages
//!    written by direct I/O ([`PresentMap::write_begin`]), not synced;
//! 3. only then does the completion leave.
//!
//! A flush that covers new marks takes the tentative bits as they are
//! when the image's sync begins ([`PresentMap::firm_begin`]), makes
//! those firm once it has ended ([`PresentMap::firm`]), writes the
//! pages, syncs the map, and only then completes. Writes go on during
//! the image's sync; a bit they set is not made firm by it (amendment
//! B2).
//!
//! # The file
//!
//! [`PRESENT_NAME`] in the volume's directory, written by direct I/O as
//! `intent.map` is. It is a table of **slots**, one for each 1 MiB
//! chunk that has a mark: the chunk's number, its 256 firm bits, its
//! 256 tentative bits and a word of flags (none is used yet), 80 bytes.
//! A free slot's chunk number is [`FREE`]. Logical page 0 is the
//! header; logical page *p* ≥ 1 holds slots `(p - 1) * SLOTS_PER_PAGE
//! ..`.
//!
//! Every logical page is kept in [`COPIES`] places, one after another
//! in the file: page *p*'s copy *c* is at `(p * COPIES + c) * PAGE`.
//! Each copy begins with its logical page's number and a sequence
//! number that each write of the page raises, and ends with a CRC-32C
//! of the rest. A reader takes, for each page, the whole copy with the
//! highest sequence number.
//!
//! There is no safe reading of a lost mark (a firm block read as absent
//! is fetched from the base, which is older than what a flush
//! promised), so a page cannot be allowed to tear. A write of a page
//! never goes over the copy that holds its newest synced version, nor
//! over the copy that the sync under way covers ([`PresentMap::target`]):
//! a power cut that tears it leaves the newest synced version whole,
//! and the newest version the sync in flight covers, which is the one a
//! completed flush relies on once that sync ends. With two copies a
//! write during a sync could only go over the covered one; the lead's
//! ruling of 2026-12-02 amends N1's "twice" to three copies so that it
//! never has to.
//!
//! The caller keeps the two rules `intent.map` keeps: a sync covers
//! only the writes that have ended when it begins (the store writes the
//! pages synchronously on its own thread), and two writes of one page
//! are never in flight together.
//!
//! # Capacity
//!
//! The table's size is fixed when the volume is made. **Until work
//! package M3.8 it is one slot for each chunk of the volume**
//! ([`Shape::for_volume`]): the map is then in proportion to the
//! volume, not to the cache, as N1's "sized from the cache bound" asks.
//! This is temporary, by the lead's ruling, and [`Full`] is the error a
//! bounded table will give.
//!
//! # The header
//!
//! Logical page 0, little endian, after the page's number and sequence
//! number (bytes 0..16):
//!
//! | bytes | what |
//! |---|---|
//! | 16..24 | the magic, `SKZPRSNT` |
//! | 24..28 | the version, 3, or 4 while a rebase's mark is set |
//! | 32..48 | the volume's identity |
//! | 48..56 | the volume's blocks |
//! | 56..64 | the table's slots |
//! | 64..80 | the boot the marks were written in |
//! | 80 | 1 where a base is named, else 0 |
//! | 81 | 1 where a pending cut is named, else 0 (version 2) |
//! | 82 | 1 where the pending cut's token is named, else 0 (version 3) |
//! | 83 | the rebase's mark: 1 begun, 2 rebased (version 4 only) |
//! | 84 | 1 where the approved row is named, else 0 (version 4) |
//! | 85 | 1 where the approved row names a commit, else 0 (version 4) |
//! | 86 | 1 where the approved row names a token, else 0 (version 4) |
//! | 88..120 | the base commit, where named |
//! | 120..136 | the pending cut's state, where named (version 2) |
//! | 136..144 | its number |
//! | 144..152 | its transaction group |
//! | 152..168 | its token, where named (version 3) |
//! | 168..200 | the approved head (version 4) |
//! | 200..216 | the approved row's cut state, where named (version 4) |
//! | 216..224 | its number |
//! | 224..232 | its transaction group |
//! | 232..264 | its commit, where named |
//! | 264..280 | its token, where named |
//!
//! Every other byte up to the checksum is zero, and a header with one
//! that is not is refused: a later version may give it a meaning (nit
//! 4 of #198's review). Version 2 is version 3 with no token, and
//! version 1 is version 2 with no pending cut; both are read so. A token
//! is named only with a pending cut.
//!
//! **The rebase's mark** (M3.8 Q8, `skyzfsd rebase --discard-local`;
//! [`super::rebase`]). Version 4 is version 3 with a mark, and is
//! written only while the mark is set; a header with no mark is written
//! as version 3, and a version 4 header with no mark is refused. The
//! mark is "begun" (the rebase's step R2: a start refuses the volume)
//! or "rebased" (step R4: the map was emptied onto the approved head),
//! with the head and the row the operator approved: head's row as read
//! with head at `--yes`, absent or the cut, commit and token it named.
//! The rebased mark is what lets the first whole cut after the rebase
//! go up onto that head under that row (`skyzfs_upload::check::judge`).
//! Every advance of the base clears it ([`PresentMap::advance`]), and
//! the header goes back to version 3; a pending cut keeps it
//! ([`PresentMap::set_pending`]).
//!
//! A reader of versions 1 to 3 (a daemon from before M3.8 Q8) refuses a
//! version 4 header at the open, on *any* copy of page 0 that carries
//! the magic, not only the newest: so the two older copies of the
//! header keep such a daemon out for about two header writes after the
//! mark is cleared. This errs safe and is kept on purpose (a unit test
//! pins it).
//!
//! **The pending cut** (M3.1c, the lead's ruling after the review's vet
//! of comment 213052078 on b557b740). A `cache` volume's cut holds its
//! present blocks only and goes onto head, which is the volume only
//! where head's absent blocks are the base's: head must descend from
//! the base exactly. Before each head swap the uploader records the cut
//! it commits as pending here, written and synced
//! ([`PresentMap::set_pending`]); after the swap the base becomes the
//! commit and the pending cut goes ([`PresentMap::advance`]), written
//! and synced. A head that is the base, or the row's commit of the
//! pending cut whose parent is the base, descends; nothing else does,
//! and no history is read.
//!
//! **The token** (S1 of #207's review, the lead's ruling). The cut's
//! identity alone does not tell this volume's swap from another live
//! instance's swap of a cut with the same identity (a copy of the
//! volume's directory started elsewhere). So the uploader draws 16
//! random bytes for each pending record, records them here with the
//! cut, and writes them into the row of its swap; a row is this
//! volume's only where its token is the pending cut's. A pending cut
//! written by version 2 has no token, and matches only a row with none.
//!
//! # Trust
//!
//! A map that cannot be read is not passed over: the start is refused
//! ([`Unreadable`]), since the marks it held cannot be rebuilt and a
//! block read as absent would be the base's, not the one written.

use std::collections::{BTreeMap, BTreeSet};

use skyzfs_blk::{Buf, BLOCK_SIZE};

use super::bound::CHUNK_COUNTED;
use super::intent::Base as CommittedCut;
use super::Mutants;

/// The present map's name in the volume's directory.
pub const PRESENT_NAME: &str = "present.map";

/// A page of the file.
pub(crate) const PAGE: usize = 4096;

/// The places each logical page is kept in (amendment of 2026-12-02 to
/// N1: three, not two).
pub(crate) const COPIES: u64 = 3;

/// The blocks of a chunk: 1 MiB of 4 KiB blocks.
pub(crate) const CHUNK_BLOCKS: u64 = 256;

/// A free slot's chunk number.
pub(crate) const FREE: u64 = u64::MAX;

/// The header's magic, after the page's number and sequence number.
const MAGIC: [u8; 8] = *b"SKZPRSNT";

/// This format's version, which every write carries: the header names
/// the pending cut (M3.1c) and its token (S1 of #207's review). Files
/// of [`VERSION_NO_TOKEN`] and [`VERSION_NO_PENDING`] are read too, as
/// ones that name no token and no pending cut; a file of any other
/// version is refused.
pub(crate) const VERSION: u32 = 3;

/// The version of M3.1c, whose header names a pending cut but no token.
pub(crate) const VERSION_NO_TOKEN: u32 = 2;

/// The version before M3.1c, whose header has no pending cut.
pub(crate) const VERSION_NO_PENDING: u32 = 1;

/// The version of a header that carries a rebase's mark (M3.8 Q8): only
/// while the mark is set, version 3 otherwise.
pub(crate) const VERSION_REBASE: u32 = 4;

/// The versions this daemon reads.
pub(crate) const VERSIONS_READ: [u32; 4] = [
    VERSION_NO_PENDING,
    VERSION_NO_TOKEN,
    VERSION,
    VERSION_REBASE,
];

/// The row as an operator approved it at `skyzfsd rebase --yes` (M3.8
/// Q8): what head's row named when it was read with head, a cut, the
/// commit it named (none in a row of version 1) and its token (none in
/// a row of version 1 or 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApprovedRow {
    /// The cut, by its identity.
    pub cut: CommittedCut,
    /// The commit the row named.
    pub commit: Option<[u8; 32]>,
    /// The token the row named.
    pub token: Option<[u8; 16]>,
}

/// What an operator's rebase approved (M3.8 Q8): head as it was read
/// and printed, and head's row read with it (`None`: no row).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Approved {
    /// The approved head: the base the rebase gives the volume.
    pub head: [u8; 32],
    /// The approved row.
    pub row: Option<ApprovedRow>,
}

/// A rebase's mark in the present map's header (version 4; M3.8 Q8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RebaseMark {
    /// Step R2: the rebase has begun. A start refuses the volume.
    Begun(Approved),
    /// Step R4: the map is emptied onto the approved head, which is the
    /// base. Cleared by the next advance of the base.
    Rebased(Approved),
}

impl RebaseMark {
    /// What the rebase approved.
    pub fn approved(&self) -> Approved {
        match *self {
            RebaseMark::Begun(approved) | RebaseMark::Rebased(approved) => approved,
        }
    }

    fn code(&self) -> u8 {
        match self {
            RebaseMark::Begun(_) => 1,
            RebaseMark::Rebased(_) => 2,
        }
    }
}

/// Defects of the rebase (M3.8 Q8), for the tests that show each rule
/// is tested (kept apart from [`Mutants`], whose bits are nearly all
/// taken, as `ScrubMutants` and `EvictMutants` are).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct RebaseMutants(pub(crate) u16);

impl RebaseMutants {
    /// An advance of the base keeps the rebase's mark.
    pub(crate) const ADVANCE_KEEPS_MARK: u16 = 1 << 0;
    /// A pending cut clears the rebase's mark.
    pub(crate) const PENDING_CLEARS_MARK: u16 = 1 << 1;
    /// Step R4 writes and syncs the header before the slots' pages.
    pub(crate) const HEADER_BEFORE_SLOTS: u16 = 1 << 2;
    /// A re-run's step R4 leaves the slots alone where the header is
    /// marked rebased already.
    pub(crate) const RERUN_SKIPS_SLOTS: u16 = 1 << 3;
    /// The image is punched before step R4 (N1's order broken).
    pub(crate) const PUNCH_BEFORE_MAP: u16 = 1 << 4;
    /// Step R3 writes no new start token.
    pub(crate) const NO_NEW_TOKEN: u16 = 1 << 5;
    /// A start takes no notice of the rebase's record.
    pub(crate) const OPEN_IGNORES_RECORD: u16 = 1 << 6;
    /// A start takes no notice of a header marked begun.
    pub(crate) const OPEN_IGNORES_BEGUN: u16 = 1 << 7;
    /// Steps R2 to R6 start without syncing the directory: a record a
    /// run before renamed in, and did not make durable, stays so under
    /// the header marked begun.
    pub(crate) const RERUN_SKIPS_DIR_SYNC: u16 = 1 << 8;

    pub(crate) fn has(self, flag: u16) -> bool {
        self.0 & flag != 0
    }
}

/// A cut recorded as pending onto a `cache` volume's base (M3.1c), with
/// the token drawn for it (S1 of #207's review; the module docs of
/// `inplace::present`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingCut {
    /// The cut, by its identity.
    pub cut: CommittedCut,
    /// The random bytes its row carries; `None` for a pending cut that
    /// a daemon before the token recorded.
    pub token: Option<[u8; 16]>,
}

/// The boot no boot is: a header that names it trusts no tentative mark
/// in any boot. An open that acknowledges a failure writes it, durably,
/// before the failure marker goes ([`PresentMap::distrust`]); a boot id
/// of all zeros is refused, so that no real boot can be taken for it (a
/// boot id is a random UUID).
pub(crate) const NO_BOOT: [u8; 16] = [0; 16];

/// The words of one chunk's bits of one kind.
const WORDS: usize = (CHUNK_BLOCKS / 64) as usize;

/// A slot's bytes: chunk, firm bits, tentative bits, flags.
const SLOT_BYTES: usize = 8 + 2 * WORDS * 8 + 8;

/// Where a page's content begins: after its number and sequence number.
const BODY_AT: usize = 16;

/// Where every page's checksum lies: its last four bytes.
const SUM_AT: usize = PAGE - 4;

/// The slots one page holds.
pub(crate) const SLOTS_PER_PAGE: u64 = ((SUM_AT - BODY_AT) / SLOT_BYTES) as u64;

/// What a map is for: the volume, and its table's size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Shape {
    /// The volume's identity ([`crate::volume::Volume::identity`]).
    pub identity: [u8; 16],
    /// The volume's blocks.
    pub blocks: u64,
    /// The table's slots.
    pub slots: u64,
}

impl Shape {
    /// The shape of a volume's map until M3.8: a slot for each chunk
    /// (see "Capacity" in the [module documentation](self)).
    pub(crate) fn for_volume(identity: [u8; 16], blocks: u64) -> Self {
        Self {
            identity,
            blocks,
            slots: blocks.div_ceil(CHUNK_BLOCKS),
        }
    }

    /// The volume's chunks, the last one perhaps short.
    pub(crate) fn chunks(&self) -> u64 {
        self.blocks.div_ceil(CHUNK_BLOCKS)
    }

    /// The pages of slots.
    pub(crate) fn slot_pages(&self) -> u64 {
        self.slots.div_ceil(SLOTS_PER_PAGE)
    }

    /// The logical pages: the header and the pages of slots.
    pub(crate) fn pages(&self) -> u64 {
        1 + self.slot_pages()
    }

    /// The file's length in bytes.
    pub(crate) fn file_len(&self) -> u64 {
        self.pages() * COPIES * PAGE as u64
    }
}

/// Why a start cannot take up the map it found: the start is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Unreadable {
    /// There is no map, or it is shorter than its shape.
    #[error("the present map is missing or short")]
    Missing,
    /// It could not be read.
    #[error("the present map could not be read: {0}")]
    Io(String),
    /// No copy of a page is whole.
    #[error("no copy of page {0} of the present map is whole")]
    Torn(u64),
    /// Another format, or content no write of this format makes.
    #[error("the present map is not of this format: {0}")]
    Format(String),
    /// Another version of the format, read before the checksum.
    #[error("the present map is of version {0}, and this daemon reads versions 1 to 4")]
    Version(u32),
    /// Another volume's.
    #[error("the present map is another volume's")]
    Identity,
    /// Another length of volume, or another table size.
    #[error("the present map has another volume length or table size")]
    Shape,
}

/// No slot is free for a chunk that a mark needs one for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the present map has no free slot for chunk {chunk}")]
pub struct Full {
    /// The first chunk without a slot.
    pub chunk: u64,
}

/// One chunk's marks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Slot {
    chunk: u64,
    firm: [u64; WORDS],
    tentative: [u64; WORDS],
    flags: u64,
}

impl Slot {
    const EMPTY: Slot = Slot {
        chunk: FREE,
        firm: [0; WORDS],
        tentative: [0; WORDS],
        flags: 0,
    };

    fn is_empty(&self) -> bool {
        self.firm == [0; WORDS] && self.tentative == [0; WORDS] && self.flags == 0
    }

    fn present(&self, bit: u64) -> bool {
        let (word, mask) = place(bit);
        (self.firm[word] | self.tentative[word]) & mask != 0
    }
}

/// Where bit `bit` of a chunk lies.
fn place(bit: u64) -> (usize, u64) {
    ((bit / 64) as usize, 1 << (bit % 64))
}

/// Where a logical page's copies stand.
#[derive(Debug, Clone, Copy, Default)]
struct Copies {
    /// The sequence number of the newest version written or read.
    seq: u64,
    /// The copy last written, or the one read.
    last: Option<u64>,
    /// The copy that holds the newest synced version.
    synced: Option<u64>,
}

/// What a start does with the marks it found ([`PresentMap::take_up`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TakeUp {
    /// The same boot: every tentative mark stands. The start's sync of
    /// the image makes their blocks durable; the start then makes them
    /// firm ([`PresentMap::firm_begin`], [`PresentMap::firm`]).
    SameBoot,
    /// Another boot: the tentative marks are dropped, and these runs of
    /// blocks, `(first, count)`, held only tentative marks. Their
    /// content is not known; the caller may deallocate them.
    OtherBoot(Vec<(u64, u64)>),
}

/// The tentative bits as they were when an image's sync began
/// ([`PresentMap::firm_begin`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Firming {
    bits: BTreeMap<u64, [u64; WORDS]>,
}

impl Firming {
    /// Whether no bit is to be made firm: the flush is one sync.
    pub(crate) fn is_empty(&self) -> bool {
        self.bits.is_empty()
    }
}

/// The present map in memory: see the [module documentation](self).
#[derive(Debug, Clone)]
pub(crate) struct PresentMap {
    shape: Shape,
    /// The boot the header names.
    boot: [u8; 16],
    /// The base commit the header names (amendment B3).
    base: Option<[u8; 32]>,
    /// The base the newest synced copy of the header names: eviction
    /// relies on no other (B3; M3 notes, "M3.8: design note", item 1,
    /// point 2). The copy read at the open is taken as synced.
    synced_base: Option<[u8; 32]>,
    /// The base of the header's copy written since the last sync began,
    /// and of the one the sync under way covers.
    header_written: Option<Option<[u8; 32]>>,
    header_syncing: Option<Option<[u8; 32]>>,
    /// The cut recorded as about to be committed onto `base` (M3.1c),
    /// by its identity and not by a commit (see `BaseChange::Pending`).
    pending: Option<PendingCut>,
    /// A rebase's mark (M3.8 Q8; [module docs](self)).
    rebase: Option<RebaseMark>,
    slots: Vec<Slot>,
    /// The slot of each chunk that has one.
    by_chunk: BTreeMap<u64, usize>,
    /// The slots with a tentative bit.
    tentative: BTreeSet<usize>,
    /// Logical pages to write.
    dirty: BTreeSet<u64>,
    copies: Vec<Copies>,
    /// The copy each page was last written to since the last sync
    /// began.
    unsynced: BTreeMap<u64, u64>,
    /// The copies the sync under way covers.
    syncing: Option<BTreeMap<u64, u64>>,
    /// The blocks present, kept as the marks change.
    present: u64,
    /// N3's count of the image, kept as the marks change: each slot in
    /// use its present bytes and at least [`CHUNK_COUNTED`] bytes
    /// ([`PresentMap::used`]).
    used: u64,
    mutants: Mutants,
    rebase_mutants: RebaseMutants,
}

impl PresentMap {
    /// A new map: nothing present, written in `boot`. Every page is to
    /// be written ([`PresentMap::write_begin`]), and the caller syncs
    /// the file before it serves.
    pub(crate) fn new(shape: Shape, boot: [u8; 16], mutants: Mutants) -> Self {
        let mut map = Self::empty(shape, boot, mutants);
        map.dirty = (0..shape.pages()).collect();
        map
    }

    fn empty(shape: Shape, boot: [u8; 16], mutants: Mutants) -> Self {
        Self {
            shape,
            boot,
            base: None,
            synced_base: None,
            header_written: None,
            header_syncing: None,
            pending: None,
            rebase: None,
            slots: vec![Slot::EMPTY; shape.slots as usize],
            by_chunk: BTreeMap::new(),
            tentative: BTreeSet::new(),
            dirty: BTreeSet::new(),
            copies: vec![Copies::default(); shape.pages() as usize],
            unsynced: BTreeMap::new(),
            syncing: None,
            present: 0,
            used: 0,
            mutants,
            rebase_mutants: RebaseMutants::default(),
        }
    }

    /// Slot `index`'s blocks present and its share of N3's count: its
    /// present bytes and at least [`CHUNK_COUNTED`] where it is in use,
    /// nothing where it is free.
    fn slot_count(&self, index: usize) -> (u64, u64) {
        let slot = &self.slots[index];
        if slot.chunk == FREE {
            return (0, 0);
        }
        let blocks: u64 = (0..WORDS)
            .map(|w| u64::from((slot.firm[w] | slot.tentative[w]).count_ones()))
            .sum();
        (blocks, (blocks * BLOCK_SIZE).max(CHUNK_COUNTED))
    }

    /// Take slot `index`'s count, `before` a change of it, out of the
    /// map's, and put its count now in.
    fn recount(&mut self, index: usize, before: (u64, u64)) {
        let (blocks, used) = self.slot_count(index);
        self.present = self.present - before.0 + blocks;
        self.used = self.used - before.1 + used;
    }

    /// N3's count of the image (M3 notes, "M3.8: design note", item 1,
    /// point 1): each chunk with a slot counts its present bytes and at
    /// least [`CHUNK_COUNTED`], whatever the image's file holds on disk
    /// (a chunk filled in part may hold a whole file-system block or
    /// none).
    pub(crate) fn used(&self) -> u64 {
        self.used
    }

    /// The map in `bytes`, the whole file as read, checked against
    /// `shape`. The copy read of each page is taken as synced: the
    /// caller syncs the file before it relies on that (a page a dead
    /// instance wrote by direct I/O can still be in the device's
    /// cache).
    pub(crate) fn read(bytes: &[u8], shape: Shape, mutants: Mutants) -> Result<Self, Unreadable> {
        Self::read_versions(bytes, shape, mutants, &VERSIONS_READ)
    }

    /// [`PresentMap::read`], by a reader of the versions `known` only:
    /// the tests read so as a daemon from before M3.8 Q8 does (versions 1
    /// to 3), which the rigs cannot hold.
    pub(crate) fn read_versions(
        bytes: &[u8],
        shape: Shape,
        mutants: Mutants,
        known: &[u32],
    ) -> Result<Self, Unreadable> {
        if (bytes.len() as u64) < shape.file_len() {
            return Err(Unreadable::Missing);
        }
        if bytes.len() as u64 != shape.file_len() {
            return Err(Unreadable::Shape);
        }
        let copy_of = |p: u64, c: u64| {
            let at = ((p * COPIES + c) as usize) * PAGE;
            &bytes[at..at + PAGE]
        };
        // The version before the checksum, as for `intent.map`: a copy
        // that carries the header's magic and another version names a
        // format this daemon does not read.
        for c in 0..COPIES {
            let page = copy_of(0, c);
            if page[BODY_AT..BODY_AT + 8] == MAGIC {
                let version = u32_at(page, BODY_AT + 8);
                if !known.contains(&version) {
                    return Err(Unreadable::Version(version));
                }
            }
        }
        let mut map = Self::empty(shape, [0; 16], mutants);
        let mut chosen = Vec::with_capacity(shape.pages() as usize);
        for p in 0..shape.pages() {
            let mut best: Option<(u64, u64)> = None;
            for c in 0..COPIES {
                let page = copy_of(p, c);
                let whole = whole(page) || mutants.has(Mutants::PRESENT_TORN_TRUSTED);
                if !whole || u64_at(page, 0) != p {
                    continue;
                }
                let seq = u64_at(page, 8);
                if best.is_none_or(|(s, _)| seq > s) {
                    best = Some((seq, c));
                }
            }
            let Some((seq, c)) = best else {
                return Err(Unreadable::Torn(p));
            };
            map.copies[p as usize] = Copies {
                seq,
                last: Some(c),
                synced: Some(c),
            };
            chosen.push(copy_of(p, c));
        }
        let header = chosen[0];
        if header[BODY_AT..BODY_AT + 8] != MAGIC {
            return Err(Unreadable::Format("the header has no magic".into()));
        }
        if header[32..48] != shape.identity {
            return Err(Unreadable::Identity);
        }
        if u64_at(header, 48) != shape.blocks || u64_at(header, 56) != shape.slots {
            return Err(Unreadable::Shape);
        }
        map.boot.copy_from_slice(&header[64..80]);
        map.base = match header[80] {
            0 => None,
            1 => {
                let mut base = [0; 32];
                base.copy_from_slice(&header[88..120]);
                Some(base)
            }
            other => return Err(Unreadable::Format(format!("base flag {other}"))),
        };
        // Version 1 has no pending cut and version 2 no token, and each
        // leaves its flag zero; version 4 is version 3 with a mark.
        let version = u32_at(header, BODY_AT + 8);
        let with_pending = version != VERSION_NO_PENDING;
        let with_token = version == VERSION || version == VERSION_REBASE;
        let cut = match header[81] {
            0 => None,
            1 if with_pending => Some(CommittedCut {
                state: header[120..136].try_into().unwrap_or([0; 16]),
                number: u64_at(header, 136),
                group: u64_at(header, 144),
            }),
            other => return Err(Unreadable::Format(format!("pending flag {other}"))),
        };
        let token = match header[82] {
            0 => None,
            1 if with_token && cut.is_some() => {
                Some(header[152..168].try_into().unwrap_or([0; 16]))
            }
            other => return Err(Unreadable::Format(format!("token flag {other}"))),
        };
        map.pending = cut.map(|cut| PendingCut { cut, token });
        map.synced_base = map.base;
        map.rebase = if version == VERSION_REBASE {
            Some(rebase_mark(header)?)
        } else {
            None
        };
        // Nothing else is written: bytes this version leaves zero and
        // are not are refused, which keeps them for a later version (nit
        // 4 of #198's review).
        let mut zero = vec![(28, 32)];
        if map.base.is_none() {
            zero.push((88, 120));
        }
        if map.pending.is_none() {
            zero.push((120, 152));
        }
        if token.is_none() {
            zero.push((152, 168));
        }
        match map.rebase.map(|mark| mark.approved().row) {
            None => zero.extend([(83, 88), (168, SUM_AT)]),
            Some(row) => {
                zero.extend([(87, 88), (280, SUM_AT)]);
                match row {
                    None => zero.push((200, 280)),
                    Some(row) => {
                        if row.commit.is_none() {
                            zero.push((232, 264));
                        }
                        if row.token.is_none() {
                            zero.push((264, 280));
                        }
                    }
                }
            }
        }
        for (from, to) in zero {
            if header[from..to].iter().any(|&b| b != 0) {
                return Err(Unreadable::Format(format!(
                    "the header has bytes in {from}..{to}, which this version leaves zero"
                )));
            }
        }
        for p in 1..shape.pages() {
            let first = (p - 1) * SLOTS_PER_PAGE;
            let used = shape.slots.saturating_sub(first).min(SLOTS_PER_PAGE) as usize;
            let from = BODY_AT + used * SLOT_BYTES;
            if chosen[p as usize][from..SUM_AT].iter().any(|&b| b != 0) {
                return Err(Unreadable::Format(format!(
                    "page {p} has bytes after its last slot"
                )));
            }
        }
        let chunks = shape.chunks();
        for (index, slot) in map.slots.iter_mut().enumerate() {
            let p = index as u64 / SLOTS_PER_PAGE + 1;
            let at = BODY_AT + (index as u64 % SLOTS_PER_PAGE) as usize * SLOT_BYTES;
            *slot = slot_from(&chosen[p as usize][at..at + SLOT_BYTES]);
        }
        for (index, slot) in map.slots.iter().enumerate() {
            if slot.flags != 0 {
                return Err(Unreadable::Format(format!(
                    "slot {index} has flags {:#x}, and this version sets none",
                    slot.flags
                )));
            }
            if slot.chunk == FREE {
                if !slot.is_empty() {
                    return Err(Unreadable::Format(format!("free slot {index} has marks")));
                }
                continue;
            }
            if slot.chunk >= chunks {
                return Err(Unreadable::Format(format!(
                    "slot {index} names chunk {}, past the volume",
                    slot.chunk
                )));
            }
            let end = shape.blocks - slot.chunk * CHUNK_BLOCKS;
            if end < CHUNK_BLOCKS && (end..CHUNK_BLOCKS).any(|bit| slot.present(bit)) {
                return Err(Unreadable::Format(format!(
                    "slot {index} marks blocks past the volume"
                )));
            }
            if map.by_chunk.insert(slot.chunk, index).is_some() {
                return Err(Unreadable::Format(format!(
                    "chunk {} has two slots",
                    slot.chunk
                )));
            }
            if slot.tentative != [0; WORDS] {
                map.tentative.insert(index);
            }
        }
        for index in 0..map.slots.len() {
            map.recount(index, (0, 0));
        }
        Ok(map)
    }

    pub(crate) fn shape(&self) -> Shape {
        self.shape
    }

    /// The boot the header names.
    #[cfg(test)]
    pub(crate) fn boot(&self) -> [u8; 16] {
        self.boot
    }

    /// Plant `mutants` in a map read before they were known (the
    /// store's tests plant them at the start; the open reads the map).
    pub(crate) fn plant(&mut self, mutants: Mutants) {
        self.mutants = mutants;
    }

    /// The base commit the header names.
    pub(crate) fn base(&self) -> Option<[u8; 32]> {
        self.base
    }

    /// The base commit the newest synced copy of the header names (B3):
    /// eviction evicts a chunk only where it is [`PresentMap::base`].
    pub(crate) fn synced_base(&self) -> Option<[u8; 32]> {
        self.synced_base
    }

    /// Name `base` as the commit the volume's absent blocks are read
    /// from (amendment B3). The header is to be written.
    pub(crate) fn set_base(&mut self, base: [u8; 32]) {
        self.base = Some(base);
        self.dirty.insert(0);
    }

    /// The cut the header names as pending onto the base (M3.1c).
    pub(crate) fn pending(&self) -> Option<PendingCut> {
        self.pending
    }

    /// Name `cut` as the one about to be committed onto the base, before
    /// its head swap (M3.1c; [module docs](self)). The header is to be
    /// written. A rebase's mark stays (M3.8 Q8): a death between this and
    /// the swap finds head and the row as approved still.
    pub(crate) fn set_pending(&mut self, cut: PendingCut) {
        self.pending = Some(cut);
        if self.rebase_mutants.has(RebaseMutants::PENDING_CLEARS_MARK) {
            // The defect: the mark goes with the record of the cut.
            self.rebase = None;
        }
        self.dirty.insert(0);
    }

    /// The pending cut's commit, `commit`, has landed: it is the base
    /// now, and no cut is pending (M3.1c). A rebase's mark is cleared
    /// with it, in the same header (M3.8 Q8), which is written as version
    /// 3 again. The header is to be written.
    pub(crate) fn advance(&mut self, commit: [u8; 32]) {
        self.base = Some(commit);
        self.pending = None;
        if !self.rebase_mutants.has(RebaseMutants::ADVANCE_KEEPS_MARK) {
            self.rebase = None;
        }
        self.dirty.insert(0);
    }

    /// A rebase's mark (M3.8 Q8).
    pub(crate) fn rebase_mark(&self) -> Option<RebaseMark> {
        self.rebase
    }

    /// Set or clear a rebase's mark (M3.8 Q8): the header is to be
    /// written, as version 4 while a mark is set.
    pub(crate) fn set_rebase_mark(&mut self, mark: Option<RebaseMark>) {
        self.rebase = mark;
        self.dirty.insert(0);
    }

    /// Drop the pending cut, for a rebase's step R4: the header is to be
    /// written.
    pub(crate) fn clear_pending(&mut self) {
        self.pending = None;
        self.dirty.insert(0);
    }

    /// Empty every slot, for a rebase's step R4 (M3.8 Q8): every page of
    /// slots is to be written, also one that held no mark, so that a
    /// re-run of the step writes every slot again whatever the header
    /// says.
    pub(crate) fn empty_all(&mut self) {
        self.slots.fill(Slot::EMPTY);
        self.by_chunk.clear();
        self.tentative.clear();
        self.present = 0;
        self.used = 0;
        self.dirty.extend(1..self.shape.pages());
    }

    /// Plant the rebase's `mutants`, for the tests.
    pub(crate) fn plant_rebase(&mut self, mutants: RebaseMutants) {
        self.rebase_mutants = mutants;
    }

    /// Trust no tentative mark from here on, in any boot: the header is
    /// to name [`NO_BOOT`]. An open that acknowledges a failure calls
    /// this, and writes and syncs the header, before the failure marker
    /// goes: the failure may have been a failed sync, which can drop the
    /// data of a tentative mark from the kernel's cache with no power
    /// cut, and every later start, this one too, then takes the marks
    /// up as in another boot (F1 of #198's review, form (a), the lead's
    /// choice). Nothing else changes: the bits stay until the take-up.
    pub(crate) fn distrust(&mut self) {
        self.boot = NO_BOOT;
        self.dirty.insert(0);
    }

    /// Take the marks found up in boot `now`, before the start serves:
    /// see [`TakeUp`]. From here on the header names `now`. It is to be
    /// written and synced before the start serves, so that a death of
    /// the daemon in this boot finds the tentative marks it wrote
    /// trusted, and **after** the pages that clear the dropped marks are
    /// durable ([`PresentMap::write_begin_slots`]): until then a start
    /// in this boot must still find another boot named, and drop them
    /// again (F2 of #198's review).
    pub(crate) fn take_up(&mut self, now: [u8; 16]) -> TakeUp {
        let same = self.boot == now;
        self.boot = now;
        if !self.mutants.has(Mutants::PRESENT_BOOT_UNRECORDED) {
            self.dirty.insert(0);
        }
        if same || self.mutants.has(Mutants::PRESENT_TENTATIVE_TRUSTED) {
            return TakeUp::SameBoot;
        }
        let mut runs: Vec<(u64, u64)> = Vec::new();
        for index in std::mem::take(&mut self.tentative) {
            let before = self.slot_count(index);
            let slot = &mut self.slots[index];
            let chunk = slot.chunk;
            for bit in 0..CHUNK_BLOCKS {
                let (word, mask) = place(bit);
                if slot.tentative[word] & mask != 0 && slot.firm[word] & mask == 0 {
                    let block = chunk * CHUNK_BLOCKS + bit;
                    match runs.last_mut() {
                        Some((first, count)) if *first + *count == block => *count += 1,
                        _ => runs.push((block, 1)),
                    }
                }
            }
            slot.tentative = [0; WORDS];
            self.dirty.insert(index as u64 / SLOTS_PER_PAGE + 1);
            self.free_if_empty(index);
            self.recount(index, before);
        }
        TakeUp::OtherBoot(runs)
    }

    /// Clear the marks of blocks `first..first + count` in memory, as
    /// M3.8's eviction will (step 4), for the tests of what a fall of
    /// the count does before eviction exists. Nothing is written.
    #[cfg(test)]
    pub(crate) fn clear(&mut self, first: u64, count: u64) {
        let end = first.saturating_add(count).min(self.shape.blocks);
        for block in first..end {
            let chunk = block / CHUNK_BLOCKS;
            let Some(&index) = self.by_chunk.get(&chunk) else {
                continue;
            };
            let before = self.slot_count(index);
            let (word, mask) = place(block % CHUNK_BLOCKS);
            let slot = &mut self.slots[index];
            slot.firm[word] &= !mask;
            slot.tentative[word] &= !mask;
            self.free_if_empty(index);
            if self.slots[index].chunk == FREE {
                self.tentative.remove(&index);
            }
            self.recount(index, before);
        }
    }

    /// The table's slots, in use or free: the hand of eviction walks
    /// them in order (M3 notes, "M3.8: design note", item 1, point 2).
    pub(crate) fn slots_len(&self) -> usize {
        self.slots.len()
    }

    /// The slot of chunk `chunk`, where it has one.
    pub(crate) fn slot_of(&self, chunk: u64) -> Option<usize> {
        self.by_chunk.get(&chunk).copied()
    }

    /// Slot `index`'s chunk, its share of N3's count, and whether a mark
    /// of it is tentative; `None` where it is free.
    pub(crate) fn slot_at(&self, index: usize) -> Option<(u64, u64, bool)> {
        let slot = self.slots.get(index)?;
        if slot.chunk == FREE {
            return None;
        }
        let (_, used) = self.slot_count(index);
        Some((slot.chunk, used, slot.tentative != [0; WORDS]))
    }

    /// Clear every mark of slot `index`'s chunk in memory, and give the
    /// slot back, for eviction (N1's order: then the page is written,
    /// the map synced, and only then the chunk punched). Its page is to
    /// be written. The chunk, where the slot was in use.
    pub(crate) fn evict(&mut self, index: usize) -> Option<u64> {
        let chunk = self.slots.get(index)?.chunk;
        if chunk == FREE {
            return None;
        }
        let before = self.slot_count(index);
        let slot = &mut self.slots[index];
        slot.firm = [0; WORDS];
        slot.tentative = [0; WORDS];
        self.tentative.remove(&index);
        self.free_if_empty(index);
        self.recount(index, before);
        self.dirty.insert(index as u64 / SLOTS_PER_PAGE + 1);
        Some(chunk)
    }

    /// Give slot `index` back if it holds no mark.
    fn free_if_empty(&mut self, index: usize) {
        let slot = &mut self.slots[index];
        if slot.chunk != FREE && slot.is_empty() {
            self.by_chunk.remove(&slot.chunk);
            slot.chunk = FREE;
        }
    }

    /// How much N3's count of the image ([`PresentMap::used`]) would
    /// grow if blocks `first..first + count` were marked: for each chunk
    /// they touch, its blocks not present yet, and a chunk with no slot
    /// at least [`CHUNK_COUNTED`]. The check before a write that
    /// allocates reads it (M3 notes, "M3.8: design note", item 1,
    /// point 4: used plus the write's new chunks).
    pub(crate) fn used_by_marking(&self, first: u64, count: u64) -> u64 {
        let end = first.saturating_add(count).min(self.shape.blocks);
        if first >= end {
            return 0;
        }
        let mut more = 0;
        for chunk in first / CHUNK_BLOCKS..(end - 1) / CHUNK_BLOCKS + 1 {
            let from = first.max(chunk * CHUNK_BLOCKS) - chunk * CHUNK_BLOCKS;
            let to = end.min((chunk + 1) * CHUNK_BLOCKS) - chunk * CHUNK_BLOCKS;
            let index = self.by_chunk.get(&chunk).copied();
            let (blocks, used) = index.map_or((0, 0), |index| self.slot_count(index));
            let slot = index.map(|index| &self.slots[index]);
            let added = (from..to)
                .filter(|&bit| !slot.is_some_and(|slot| slot.present(bit)))
                .count() as u64;
            more += ((blocks + added) * BLOCK_SIZE).max(CHUNK_COUNTED) - used;
        }
        more
    }

    /// Whether block `block` is present.
    #[cfg(test)]
    pub(crate) fn is_present(&self, block: u64) -> bool {
        let chunk = block / CHUNK_BLOCKS;
        self.by_chunk
            .get(&chunk)
            .is_some_and(|&index| self.slots[index].present(block % CHUNK_BLOCKS))
    }

    /// Blocks `first..first + count`, clipped to the volume, split into
    /// runs `(first, count, present)`, in order.
    pub(crate) fn runs(&self, first: u64, count: u64) -> Vec<(u64, u64, bool)> {
        let end = first.saturating_add(count).min(self.shape.blocks);
        let mut runs: Vec<(u64, u64, bool)> = Vec::new();
        let mut block = first;
        while block < end {
            let chunk = block / CHUNK_BLOCKS;
            let chunk_end = ((chunk + 1) * CHUNK_BLOCKS).min(end);
            let slot = self.by_chunk.get(&chunk).map(|&index| &self.slots[index]);
            while block < chunk_end {
                let present = slot.is_some_and(|s| s.present(block % CHUNK_BLOCKS));
                match runs.last_mut() {
                    Some((f, n, p)) if *p == present && *f + *n == block => *n += 1,
                    _ => runs.push((block, 1, present)),
                }
                block += 1;
            }
        }
        runs
    }

    /// Whether every block of `first..first + count` is present.
    pub(crate) fn all_present(&self, first: u64, count: u64) -> bool {
        self.runs(first, count)
            .iter()
            .all(|&(_, _, present)| present)
    }

    /// How many blocks are present, and how many slots are in use.
    pub(crate) fn figures(&self) -> (u64, u64) {
        (self.present, self.by_chunk.len() as u64)
    }

    /// Mark blocks `first..first + count` present, tentative: their data
    /// write has returned. A block already present keeps its marks. The
    /// pages that change are to be written before the write's
    /// completion leaves. Where a chunk has no slot and none is free,
    /// nothing is marked ([`Full`]). Whether a mark changed.
    pub(crate) fn mark(&mut self, first: u64, count: u64) -> Result<bool, Full> {
        let end = first.saturating_add(count).min(self.shape.blocks);
        if first >= end {
            return Ok(false);
        }
        let chunks = first / CHUNK_BLOCKS..(end - 1) / CHUNK_BLOCKS + 1;
        let needed: Vec<u64> = chunks
            .clone()
            .filter(|chunk| !self.by_chunk.contains_key(chunk))
            .collect();
        // `by_chunk` names exactly the slots in use, so this costs
        // nothing in proportion to the table, which a mark runs for every
        // write (F4 of #198's review: counting the free slots took 3 ms
        // a mark at 1 TiB).
        let free = self.slots.len().saturating_sub(self.by_chunk.len());
        if needed.len() > free {
            let chunk = needed.get(free).copied().unwrap_or(first / CHUNK_BLOCKS);
            return Err(Full { chunk });
        }
        let mut changed = false;
        for chunk in chunks {
            let (index, before) = match self.by_chunk.get(&chunk) {
                Some(&index) => (index, self.slot_count(index)),
                None => {
                    let Some(index) = self.free_slot(chunk) else {
                        return Err(Full { chunk });
                    };
                    self.slots[index].chunk = chunk;
                    self.by_chunk.insert(chunk, index);
                    (index, (0, 0))
                }
            };
            let from = first.max(chunk * CHUNK_BLOCKS) - chunk * CHUNK_BLOCKS;
            let to = end.min((chunk + 1) * CHUNK_BLOCKS) - chunk * CHUNK_BLOCKS;
            let slot = &mut self.slots[index];
            let mut touched = false;
            for bit in from..to {
                if !slot.present(bit) {
                    let (word, mask) = place(bit);
                    slot.tentative[word] |= mask;
                    touched = true;
                }
            }
            self.recount(index, before);
            if touched {
                changed = true;
                self.tentative.insert(index);
                if !self.mutants.has(Mutants::PRESENT_MARK_UNWRITTEN) {
                    self.dirty.insert(index as u64 / SLOTS_PER_PAGE + 1);
                }
            }
        }
        Ok(changed)
    }

    /// A free slot for `chunk`: the chunk's own place where it is free
    /// (neighbouring chunks then share a page), the first free one
    /// otherwise.
    fn free_slot(&self, chunk: u64) -> Option<usize> {
        let own = usize::try_from(chunk)
            .ok()
            .filter(|&i| i < self.slots.len());
        own.filter(|&i| self.slots[i].chunk == FREE)
            .or_else(|| self.slots.iter().position(|s| s.chunk == FREE))
    }

    /// Whether every block of the volume is present and no mark is
    /// tentative: what `rebase --keep-local` checks before its step K3
    /// (M3.10).
    pub(crate) fn all_present_firm(&self) -> bool {
        self.present == self.shape.blocks && self.tentative.is_empty()
    }

    /// Whether a tentative mark waits to be made firm.
    pub(crate) fn has_tentative(&self) -> bool {
        !self.tentative.is_empty()
    }

    /// The tentative bits now: call when a sync of the image begins.
    pub(crate) fn firm_begin(&self) -> Firming {
        let bits = self
            .tentative
            .iter()
            .map(|&index| (self.slots[index].chunk, self.slots[index].tentative))
            .collect();
        Firming { bits }
    }

    /// The sync of the image that began at `firming` has ended well:
    /// make firm the bits that were tentative when it began, and only
    /// those (amendment B2). The pages are to be written and synced
    /// before the flush completes.
    pub(crate) fn firm(&mut self, firming: Firming) {
        if self.mutants.has(Mutants::PRESENT_FIRM_UNSNAPPED) {
            let all = self.firm_begin();
            return self.firm_bits(all);
        }
        self.firm_bits(firming);
    }

    fn firm_bits(&mut self, firming: Firming) {
        for (chunk, bits) in firming.bits {
            let Some(&index) = self.by_chunk.get(&chunk) else {
                continue;
            };
            let slot = &mut self.slots[index];
            for w in 0..WORDS {
                let now = bits[w] & slot.tentative[w];
                slot.firm[w] |= now;
                slot.tentative[w] &= !now;
            }
            if slot.tentative == [0; WORDS] {
                self.tentative.remove(&index);
            }
            self.dirty.insert(index as u64 / SLOTS_PER_PAGE + 1);
        }
    }

    /// Whether a page is to be written.
    #[cfg(test)]
    pub(crate) fn has_dirty(&self) -> bool {
        !self.dirty.is_empty()
    }

    /// The copy a write of page `page` goes to: never the one that
    /// holds its newest synced version, nor the one the sync under way
    /// covers, and the one last written only where nothing else is
    /// left.
    fn target(&self, page: u64) -> u64 {
        let at = &self.copies[page as usize];
        if self.mutants.has(Mutants::PRESENT_TWO_COPIES) {
            // N1 as first written: two copies, never over the newest
            // synced one.
            return match at.synced {
                Some(0) => 1,
                _ => 0,
            };
        }
        let covered = self
            .syncing
            .as_ref()
            .and_then(|syncing| syncing.get(&page).copied());
        let allowed = |c: &u64| Some(*c) != at.synced && Some(*c) != covered;
        (0..COPIES)
            .filter(allowed)
            .find(|c| Some(*c) != at.last)
            .or_else(|| (0..COPIES).find(allowed))
            .unwrap_or(0)
    }

    /// The pages to write now, as `(offset, image)`, the header first.
    pub(crate) fn write_begin(&mut self) -> Vec<(u64, Buf)> {
        let pages = std::mem::take(&mut self.dirty);
        self.write_pages(pages)
    }

    /// The pages of slots to write now, as [`PresentMap::write_begin`],
    /// and not the header: it stays to be written. A start writes these
    /// and syncs them before the header that names its boot (F2 of
    /// #198's review).
    pub(crate) fn write_begin_slots(&mut self) -> Vec<(u64, Buf)> {
        let header = self.dirty.remove(&0);
        let pages = std::mem::take(&mut self.dirty);
        if header {
            self.dirty.insert(0);
        }
        self.write_pages(pages)
    }

    /// Whether the header is to be written.
    pub(crate) fn header_dirty(&self) -> bool {
        self.dirty.contains(&0)
    }

    /// The header's page to write now, as [`PresentMap::write_begin`],
    /// where it is to be written, and no other page: a change of the
    /// base (M3.1c) writes and syncs the header alone.
    pub(crate) fn write_begin_header(&mut self) -> Vec<(u64, Buf)> {
        if !self.dirty.remove(&0) {
            return Vec::new();
        }
        self.write_pages(BTreeSet::from([0]))
    }

    fn write_pages(&mut self, pages: BTreeSet<u64>) -> Vec<(u64, Buf)> {
        let mut out = Vec::new();
        for page in pages {
            let copy = self.target(page);
            let seq = self.copies[page as usize].seq + 1;
            let mut image = Buf::zeroed(1);
            image[..8].copy_from_slice(&page.to_le_bytes());
            image[8..16].copy_from_slice(&seq.to_le_bytes());
            if page == 0 {
                self.header_into(&mut image);
                self.header_written = Some(self.base);
            } else {
                let from = ((page - 1) * SLOTS_PER_PAGE) as usize;
                let to = (from + SLOTS_PER_PAGE as usize).min(self.slots.len());
                for (i, slot) in self.slots[from..to].iter().enumerate() {
                    let at = BODY_AT + i * SLOT_BYTES;
                    slot_into(slot, &mut image[at..at + SLOT_BYTES]);
                }
            }
            seal(&mut image);
            let copies = &mut self.copies[page as usize];
            copies.seq = seq;
            copies.last = Some(copy);
            self.unsynced.insert(page, copy);
            out.push(((page * COPIES + copy) * PAGE as u64, image));
        }
        out
    }

    fn header_into(&self, image: &mut [u8]) {
        image[BODY_AT..BODY_AT + 8].copy_from_slice(&MAGIC);
        let version = if self.rebase.is_some() {
            VERSION_REBASE
        } else {
            VERSION
        };
        image[24..28].copy_from_slice(&version.to_le_bytes());
        image[32..48].copy_from_slice(&self.shape.identity);
        image[48..56].copy_from_slice(&self.shape.blocks.to_le_bytes());
        image[56..64].copy_from_slice(&self.shape.slots.to_le_bytes());
        image[64..80].copy_from_slice(&self.boot);
        if let Some(base) = self.base {
            image[80] = 1;
            image[88..120].copy_from_slice(&base);
        }
        if let Some(PendingCut { cut, token }) = self.pending {
            image[81] = 1;
            image[120..136].copy_from_slice(&cut.state);
            image[136..144].copy_from_slice(&cut.number.to_le_bytes());
            image[144..152].copy_from_slice(&cut.group.to_le_bytes());
            if let Some(token) = token {
                image[82] = 1;
                image[152..168].copy_from_slice(&token);
            }
        }
        if let Some(mark) = self.rebase {
            image[83] = mark.code();
            let approved = mark.approved();
            image[168..200].copy_from_slice(&approved.head);
            if let Some(row) = approved.row {
                image[84] = 1;
                image[200..216].copy_from_slice(&row.cut.state);
                image[216..224].copy_from_slice(&row.cut.number.to_le_bytes());
                image[224..232].copy_from_slice(&row.cut.group.to_le_bytes());
                if let Some(commit) = row.commit {
                    image[85] = 1;
                    image[232..264].copy_from_slice(&commit);
                }
                if let Some(token) = row.token {
                    image[86] = 1;
                    image[264..280].copy_from_slice(&token);
                }
            }
        }
    }

    /// A sync of the file begins: it covers every write issued so far,
    /// each of which the caller has seen end, and no later one.
    pub(crate) fn sync_begin(&mut self) {
        let covered = std::mem::take(&mut self.unsynced);
        if let Some(base) = self.header_written.take() {
            self.header_syncing = Some(base);
        }
        match &mut self.syncing {
            // Not reached: one sync at a time. Kept whole all the same.
            Some(syncing) => syncing.extend(covered),
            None => self.syncing = Some(covered),
        }
    }

    /// The sync under way has ended, well or not. Where it succeeded,
    /// the copies it covered hold their pages' newest synced versions.
    /// A failed sync fails the volume; the copies keep their record.
    pub(crate) fn synced(&mut self, ok: bool) {
        let Some(covered) = self.syncing.take() else {
            return;
        };
        let header = self.header_syncing.take();
        if !ok {
            return;
        }
        if let Some(base) = header {
            self.synced_base = base;
        }
        for (page, copy) in covered {
            self.copies[page as usize].synced = Some(copy);
        }
    }
}

/// A version 4 header's mark ([module docs](self)).
fn rebase_mark(header: &[u8]) -> Result<RebaseMark, Unreadable> {
    let flag = |at: usize, what: &str| match header[at] {
        0 => Ok(false),
        1 => Ok(true),
        other => Err(Unreadable::Format(format!("{what} flag {other}"))),
    };
    let row = if flag(84, "approved row")? {
        Some(ApprovedRow {
            cut: CommittedCut {
                state: header[200..216].try_into().unwrap_or([0; 16]),
                number: u64_at(header, 216),
                group: u64_at(header, 224),
            },
            commit: flag(85, "approved commit")?
                .then(|| header[232..264].try_into().unwrap_or([0; 32])),
            token: flag(86, "approved token")?
                .then(|| header[264..280].try_into().unwrap_or([0; 16])),
        })
    } else {
        if header[85] != 0 || header[86] != 0 {
            return Err(Unreadable::Format(
                "an approved commit or token with no approved row".into(),
            ));
        }
        None
    };
    let approved = Approved {
        head: header[168..200].try_into().unwrap_or([0; 32]),
        row,
    };
    match header[83] {
        1 => Ok(RebaseMark::Begun(approved)),
        2 => Ok(RebaseMark::Rebased(approved)),
        other => Err(Unreadable::Format(format!(
            "a header of version 4 with rebase mark {other}"
        ))),
    }
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap_or([0; 8]))
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap_or([0; 4]))
}

fn slot_into(slot: &Slot, bytes: &mut [u8]) {
    bytes[..8].copy_from_slice(&slot.chunk.to_le_bytes());
    for w in 0..WORDS {
        let firm = 8 + w * 8;
        let tentative = 8 + WORDS * 8 + w * 8;
        bytes[firm..firm + 8].copy_from_slice(&slot.firm[w].to_le_bytes());
        bytes[tentative..tentative + 8].copy_from_slice(&slot.tentative[w].to_le_bytes());
    }
    let flags = 8 + 2 * WORDS * 8;
    bytes[flags..flags + 8].copy_from_slice(&slot.flags.to_le_bytes());
}

fn slot_from(bytes: &[u8]) -> Slot {
    let mut slot = Slot {
        chunk: u64_at(bytes, 0),
        ..Slot::EMPTY
    };
    for w in 0..WORDS {
        slot.firm[w] = u64_at(bytes, 8 + w * 8);
        slot.tentative[w] = u64_at(bytes, 8 + WORDS * 8 + w * 8);
    }
    slot.flags = u64_at(bytes, 8 + 2 * WORDS * 8);
    slot
}

/// Whether a page's checksum holds.
fn whole(page: &[u8]) -> bool {
    let sum = u32::from_le_bytes(page[SUM_AT..].try_into().unwrap_or([0; 4]));
    crc32c::crc32c(&page[..SUM_AT]) == sum
}

/// Put a page's checksum in place.
fn seal(page: &mut [u8]) {
    let sum = crc32c::crc32c(&page[..SUM_AT]);
    page[SUM_AT..].copy_from_slice(&sum.to_le_bytes());
}

#[cfg(test)]
mod model;
#[cfg(test)]
mod tests;
