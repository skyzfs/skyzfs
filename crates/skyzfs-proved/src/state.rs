//! The cut state: what the store records about cuts so that a held cut
//! reads as the volume was at its instant (design §5.2, "What a cut
//! needs from the store", and D7; work package M2.2).
//!
//! **A part of it is proved** (FIP-0001 stage 2,
//! `docs/fip-0001-stage2-model.md`; [`spec`] has what): where everything
//! lies in the region, what a begin leaves there whole or not at all, and
//! which region a start takes up. The rest is marked
//! `verifier::external`, and its tests alone speak for it until it is
//! proved too: `TRUSTED.md` has the rows. The tests are `skyzfs-local`'s
//! (`inplace/state/tests.rs`), and so are the regions that a state lives in
//! and the file of the daemon's own. What the tests plant in the part that
//! is not proved is in [`planted`], and a shipped daemon has none of it.
//!
//! # What it records
//!
//! - **The count of cuts and the epochs.** The changes after cut *n*−1's
//!   instant and up to cut *n*'s are epoch *n*, and the open epoch is
//!   the count plus one.
//! - **Maps of changed blocks**, one bit a block (`BLOCK_SIZE`): one
//!   for each held cut and one open map, [`MAPS`] in all. A write or a
//!   write-zeroes sets the block's bit in the open map. A **freeze** at
//!   a cut's instant is one store: the word that holds the count also
//!   names the open map, so the count moves on and a clean map becomes
//!   the open one in the same store, and the map that was open is the
//!   new cut's. A death cannot split it. The cut's own record (its
//!   number, its `lo`, its map, its group and root block pointer and
//!   whether it opens as itself) is written into a free slot before that
//!   store, and is a cut only once the count reaches its number.
//! - **A discard is noted in a plane of its own** (M4.2,
//!   `state/discard.rs`): a discard bit `D` a block in each map, in
//!   memory only, beside the changed bit `C` of the region. It changes
//!   no content in the store (design §5.1) and sets no `C`, so it makes
//!   no copy; a write or a write-zeroes clears it. A cut reads a block
//!   whose `D` its map holds as zeros ([`Read::Zero`]), and its upload
//!   carries it as a hole. Copies stay decided by `C` alone, so a
//!   restart, which forgets every `D`, leaves each held cut reading the
//!   content it held: a crash may forget a discard (design §4.1).
//! - **Each held cut's `lo`**: its map is the changes in the epochs
//!   `(lo, number]`. The `lo` says from which epoch a block's content
//!   in the cut can date, and so which copies the cut reads.
//! - **The copies, and their records.** Before a block that a held cut
//!   reads changes for the first time after the newest cut's instant,
//!   its content is copied, whole, into the copies file, and a record
//!   says for which epochs `[lo, hi)` the copy is the block's content.
//!   The copy's place in the file is the record's index. The copy is
//!   written whole before the record is, and the record before the
//!   block's bit in the open map and before the write that changes the
//!   block is begun: a death at any point leaves a block whose change
//!   has not begun, or one whose record holds what a cut reads. A
//!   record is kept only while a held cut needs it (below).
//!
//!   A change's copies are planned first, each with a slot taken for
//!   it, as M2.2c decided them block by block; then they are made in
//!   runs, one read of the image and one write of the copies file for
//!   each run of blocks that are consecutive and go to consecutive
//!   slots; then they are recorded, and then the bits are set (M2.2d,
//!   [`CutState::change`]). The order of the rules is the same for every
//!   block. A death before a copy's record leaves its slot free at the
//!   next start, which makes the free slots again from the records.
//! - **The held cuts** (D7), [`HELD`] at most: the one being uploaded,
//!   the one that waits, and the one whose flush is under way. A cut is
//!   held from its instant. When its flush completes it replaces the
//!   one that waits and takes its map, or becomes the one being
//!   uploaded if none is. A cut frozen while another's flush is under
//!   way takes that cut's map through the open map, and the other is no
//!   longer held (coding's reading, M2.2, put to the lead): the cut
//!   that waits is untouched, so whichever flush fails it is still the
//!   newest good one, and with ZFS the cut let go is a stray flush's,
//!   of the same group. Until an uploader exists (M2.4), the oldest held
//!   cut whose flush has completed is the one being uploaded from the
//!   moment it is held (the design names no uploader before M2.4).
//! - **The bound** on the copies' bytes, counted over every held cut:
//!   when a copy would take the copies past it, the oldest held cut is
//!   abandoned, and the next oldest while still at it. An abandoned
//!   cut being uploaded gives its map to the cut that waits; with none
//!   waiting, to the cut whose flush is under way; with neither, to the
//!   open map. Writes are never held.
//! - **A copy that cannot be made**: the copies file is not allocated
//!   up to the bound; it grows a slot at a time, and reuses the slots
//!   of records it frees, so a full file system can refuse a copy, as
//!   can a failing write of the file or read of the image. The cut that
//!   reads the block's content then goes, with every newer one, which
//!   would read it once it took that cut's map; older cuts stay, and
//!   the client's write goes on. A recovery point is worth less than
//!   the volume (the owner's ruling, through the lead, M2.2b).
//! - **The mark** of an applied uberblock write that no cut has taken
//!   yet, and the newest cut's group and root block pointer: the repeat
//!   rule compares with them (`cuts.rs`). Beside the newest cut's state,
//!   in the word that chooses its slot, is whether that cut opens as
//!   itself, which the status shows after the cut is let go.
//!
//! # Taking a map
//!
//! A cut that takes another's map names it as a second part of its
//! own, with the lower `lo` of the two, in one store of its map word,
//! before the other is let go; a block is in its map if it is in either
//! part. (The open map's `lo` is a word of its own, which counts only
//! when no cut is held, and is stored first.) Then the donor goes; then
//! the blocks of the smaller part are moved into the larger, each set
//! in the larger before it is cleared in the smaller; then a store
//! names the larger part alone. A death anywhere in that leaves every
//! held cut's map the union, as a reader beside the daemon reads it at
//! any store, and the next instance finishes the move. The maps are
//! behind `state/maps.rs`, which says what the protocol asks of them
//! and lays them out: a move and a clearing visit only the words that
//! are set, so a pass costs the words set in the smaller map, not the
//! volume. (How the maps would take memory in proportion to a cache
//! rather than to the volume, for M3, and what that changes, is there
//! too.) A cut
//! let go gives its map to a newer one or to the open map, unless it is
//! the oldest: the maps of the newer cuts and the open map are what
//! tells an older cut that a block changed after its instant.
//!
//! A map let go is cleared before it is used again, and a start clears
//! every map that nothing names. That rests on one rule: a map holds
//! bits that count only while the open map or a held cut names it, as
//! its first part or the part it is taking. A cut is held from the store
//! of the count that reaches its number; before it, the record a
//! freeze writes names the open map, which the open map still names. A
//! donor's map is named by its heir before the donor is let go. The map
//! that becomes the open one at a freeze is one nothing named, cleared
//! when it was let go, and named in the store of the count. So the maps
//! nothing names are those of the oldest cut once uploaded, and the
//! smaller part of a finished move, which the move left clean.
//!
//! # Which records a held cut needs
//!
//! A held cut reads block *b* when *b* is in its map, or when the whole
//! volume counts as changed in its epochs (below). It reads the home
//! image if *b* did not change after its instant (in the open map or a
//! newer held cut's map), and otherwise the record whose epochs hold its
//! number. A record no held cut reads is freed with its copy. A copy
//! that the cut which waits needs is never freed with an abandoned cut:
//! a block in the abandoned cut's map that did not change between the
//! two instants reads the same in both (design §5.2).
//!
//! # The whole volume
//!
//! A state that begins on a volume, or that is not trusted, counts every
//! block as changed in the open epoch ([`CutState::begin_with`]): no
//! image is uploaded yet, or the state cannot say what changed. Its next
//! cut's map is then the whole volume. Where the store's intent map is
//! taken up (M2.3, `intent.rs`), the new state counts instead only the
//! blocks of the regions the map names, in the open map: the rest of
//! the volume is as the newest committed cut holds it.
//!
//! # The image's holes
//!
//! A state begun with the whole volume records which chunks of
//! [`HOLE_BLOCKS`] blocks were holes of the home image as the start
//! found it (M2.4e, the lead's approval of M2.4b's question on seeding
//! under load): the hole set. A cut that holds the whole volume from
//! the state's beginning (its `lo` is 0) reads a block of a hole chunk
//! that is not in its map as zeros ([`Read::Zero`]): such a map holds
//! every block written or zeroed since the state began, up to the cut's
//! instant, so the block was not changed since the hole was seen. The
//! bit that says a block of a hole was written is that block's bit in
//! the open map, which a change sets before the write is begun: no
//! other bit is kept, and none is cleared. So a write into a hole needs
//! no copy for such a cut, and its upload sends no block of a hole that
//! nothing wrote: a seed of a sparse image under load copies only what
//! changes in its data. A cut whose `lo` is not 0 reads the blocks
//! outside its map from the image it is uploaded onto and never so.
//!
//! The set lives in the region after the records: a word that says what
//! it is ([`Holes`]: none, held or dropped), the count of chunks it named,
//! and a bit a chunk. It is stored before the state's magic, so a death
//! in a begin leaves no state or the whole set; a start that takes the
//! state up keeps it, and one that begins a state anew records the holes
//! anew. Once no held cut has `lo` 0 and the next cut's `lo` is not 0
//! (the first cut that held the whole volume is uploaded), no cut reads
//! by it again, and it is dropped, in one store. A state begun from an
//! intent map has none, nor does one on a file system that cannot say
//! where its holes are: the whole image is data. A volume that is not
//! sparse, an image written through as `create --zero-fill` makes it,
//! has no holes, and behaves as before M2.4e.
//!
//! The word also vouches for the state's whole cuts: any value but 0
//! says that a cut that counts the whole volume holds every block, as a
//! `complete` volume's does ([`CutState::vouch_whole_cuts`]). A `cache`
//! volume's state has 0 there, and so has a state without a set that an
//! older daemon kept. A start that takes such a state up on a `complete`
//! volume with a whole cut held lets every held cut go (`InPlace`'s
//! `take_up_cut_state` in `skyzfs-local`): the volume was, or may have been, promoted by a
//! daemon that did not look at the cut (`hydrate.rs`, "The cuts across
//! it").
//!
//! # What the pool's imports read
//!
//! [`NOTE_WORDS`] words at the region's end hold the store's note of what
//! was read of the uberblock rings, and after them, since the newest
//! uberblock (version 4; design §5.2, "An import that goes back is known
//! by what it reads"; `inplace/imports.rs` in `skyzfs-local` says what they
//! mean). To the state they are words that it keeps
//! ([`CutState::set_note`]). A state that a daemon from before them kept
//! has none, and neither has one just begun: a start tells the two from a
//! note that says nothing ([`CutState::note`]).
//!
//! # The region, and its size
//!
//! The state lives in a [`Region`] of 64-bit words, which a death of the
//! daemon leaves as the last store left it: a file mapped into the
//! daemon is such a region, since the kernel keeps its pages when the
//! process dies (`skyzfs-mapped`, `StoreRegion` in `skyzfs-local`). Its header names
//! its owner ([`Owner`]): the volume's identity, the machine's boot,
//! and the start token of the open under which it was kept
//! (`volume::START_NAME` in `skyzfs-local`), without which a start does not take
//! it up; nor does it take up a state that has made more than
//! [`MOST_CUTS_AT_START`] cuts. Every change is ordered
//! so that a death after any store leaves a state that the next
//! instance can take up ([`CutState::view`], [`CutState::take_up`]), finishing what a death
//! interrupted: a cut whose flush was under way takes the start's sync
//! as its flush, a map being taken is moved whole, and a map no cut
//! owns is cleared. What is
//! kept only in memory (where each block's records are, which records
//! are free) is made again from the region at each start.
//!
//! The region is locked in memory (design §5.2), so its size is a
//! figure of the design ([`words_for`]): [`MAPS`] bits a block and,
//! in the flat layout of the maps, a summary bit for every 64 of them,
//! 130 MiB for a TiB at 4 KiB blocks; 16 bytes for each block of the
//! bound on the copies; and a bit for each 64 KiB of the hole set, 2 MiB
//! for a TiB (version 3, M2.4e). The note of version 4 is three words.

use std::collections::BTreeMap;
use std::io;

use skyzfs_uberblock::{State, ROOT_WORDS};
use vstd::prelude::*;

use maps::Maps;
use planted::{MoreMutants, Mutants};

#[cfg_attr(verus_keep_ghost, verifier::external)]
mod error;
#[cfg_attr(verus_keep_ghost, verifier::external)]
mod held;
mod proof;
pub mod spec;

pub use error::RegionError;
use held::Held;
pub use held::HeldCut;

#[cfg(verus_keep_ghost)]
use {
    crate::{
        intent::{proof::tally_past, spec::tally},
        maps::proof::no_bits,
    },
    proof::*,
    spec::*,
};

// The verifier sees no constant of another crate, so three stand here
// again, and the compiler holds them to the ones they stand for.
#[cfg_attr(verus_keep_ghost, verifier::external)]
const _: () = {
    assert!(BLOCK_SIZE == skyzfs_blk::BLOCK_SIZE);
    assert!(STATE_WORDS == 1 + ROOT_WORDS);
    assert!(MAGIC == u64::from_le_bytes(*b"SKYZCUT1"));
};

verus! {

/// Where the state lives: words that a death leaves as the last store
/// left them ([`crate::region`]), and how many there are.
pub trait Region: crate::region::Region + Send {
    /// Its length, in words.
    fn words(&self) -> (words: usize)
        ensures words == self.view().len();
}

/// The bytes of a block (`skyzfs_blk::BLOCK_SIZE`).
const BLOCK_SIZE: u64 = 4096;

/// The region's magic: `SKYZCUT1`.
pub const MAGIC: u64 = 0x3154_5543_5a59_4b53;
/// The version of the region's format this code writes. Version 2
/// (M2.4) added the state's name, [`CutState::id`]; version 3 (M2.4e)
/// the image's holes at the state's beginning, in words after the
/// records (see the module documentation); version 4 the note of what the
/// pool's imports read, in words after the holes. A state of version 2 is
/// still read and kept as it is, with no holes, and a state begun in a
/// region of an older version's length is of that version
/// ([`CutState::begin_with`]). A state of version 3 is read, and becomes
/// one of version 4 where a start takes it up in a region with room for the
/// note ([`CutState::take_up`]), which a start sees to (`Taken::open` in
/// `skyzfs-local`). A state of version 1 is not read: its
/// volume counts as changed once, as for any state that is not taken
/// up.
pub const VERSION: u64 = 4;
/// The oldest version of the region's format this code reads.
pub const OLDEST_READ: u64 = 2;
/// The version from which a state has the hole set.
const HOLES_SINCE: u64 = 3;
/// The version from which a state has the imports' note.
const NOTE_SINCE: u64 = 4;
/// The words of the imports' note: the store's flags, then its bits.
pub const NOTE_WORDS: usize = 3;
/// The bit of the note's first word that says a daemon keeps the note: the
/// region is zeros until one does.
const NOTE_KEPT: u64 = 1 << 63;
/// The blocks of a chunk of the hole set: 64 KiB. A chunk is a hole
/// only where all of it was one (M2.4e).
pub const HOLE_BLOCKS: u64 = 16;
/// The hole set's words before its bits: what it is ([`Holes`]), and
/// the chunks it named when the state began.
const HOLE_HEADER: usize = 2;
/// The hole set's first word where there is no set and the store said
/// that a cut of the state that counts the whole volume holds every
/// block ([`CutState::vouch_whole_cuts`]). Every other value but 0 says
/// so too, since only a `complete` volume's state has a set. A daemon
/// from before this value reads it as it reads 0, "no set", and stores
/// 0 in a state it begins: so 0 vouches for nothing.
const NO_HOLES_VOUCHED: u64 = 3;

/// The words of a pool state: its group, then its root block pointer.
pub const STATE_WORDS: usize = 17;
/// Held cuts at most: the one being uploaded, the one that waits, and
/// the one whose flush is under way (D7).
pub const HELD: usize = 3;
/// Maps: one for each held cut, and the open map.
pub const MAPS: usize = HELD + 1;
/// The most cuts a state may have made for a start to take it up. A
/// record keeps the numbers of cuts in 32 bits (`RECORD_WORDS`), so a
/// start refuses a state past half of them and begins a new one, and the
/// cuts of the serve have the other half (FIP-0001 stage 2, question 1).
/// The last cut that reads right is 2^32 - 2: a copy made after cut
/// 2^32 - 1 is recorded in an epoch that does not fit.
pub const MOST_CUTS_AT_START: u64 = 0x8000_0000;
/// No map, in a word that names maps.
pub const NO_MAP: u64 = 0xff;
/// Where the open map's number lies in the word of the count.
pub const OPEN_SHIFT: u32 = 56;
/// The count of cuts, in the same word.
const COUNT_MASK: u64 = 0xff_ffff_ffff_ffff;
/// A held cut's words: its number; its map word (the first part in the
/// low byte, a second part being taken in the next, and its `lo` above
/// them, so that a taking is one store); its phase; whether it opens as
/// itself; then its state.
pub const CUT_WORDS: usize = 4 + STATE_WORDS;
/// Where a cut's `lo` lies in its map word.
const LO_SHIFT: u32 = 16;
/// The bit of the newest state's selector that says the newest cut
/// opens as itself. The status reads it after that cut is let go, when
/// no held cut has the flag any more.
const NEWEST_ITSELF: u64 = 1 << 8;
/// The bits of a selector that choose a slot.
const SEL_SLOT: u64 = 0xff;
/// Where the entry of a cut being abandoned lies in the word of the
/// abandoned cuts.
const ABANDONING_SHIFT: u32 = 56;
/// A record's words: the block plus one (0: free), then its epochs
/// (`lo` in the low half, `hi` in the high). Its copy lies in the slot
/// of the copies file with the record's index.
const RECORD_WORDS: usize = 2;

/// Where each field lies, in words.
pub mod at {
    use super::{CUT_WORDS, HELD, STATE_WORDS};

    pub const MAGIC: usize = 0;
    pub const VERSION: usize = 1;
    pub const BLOCKS: usize = 2;
    pub const RECORDS: usize = 3;
    /// The boot the state was begun in: two words, the boot id's bytes
    /// in order.
    pub const BOOT: usize = 4;
    /// The volume's identity, two words likewise.
    pub const IDENTITY: usize = 6;
    /// The start token under which the state is kept, two words
    /// likewise.
    pub const START: usize = 8;
    /// The count of cuts, and in the top byte the open map: one store
    /// moves both.
    pub const COUNT: usize = 10;
    /// The `lo` of the next cut when no cut is held.
    pub const OPEN_LO: usize = 11;
    /// The epoch in which the whole volume counts as changed; 0: none.
    pub const WHOLE: usize = 12;
    /// The cuts abandoned at the bound or let go at a copy that could
    /// not be made, and in the top byte the entry plus one of a cut
    /// being abandoned (0: none): one store counts
    /// that cut and ends its abandoning.
    pub const ABANDONED: usize = 13;
    /// The second part of the open map while it takes a cut's map.
    pub const OPEN_ALSO: usize = 14;
    /// Which of the two mark slots holds the mark: 0 none, 1 or 2.
    pub const MARK_SEL: usize = 15;
    pub const MARK: usize = 16;
    /// Which of the two slots holds the newest cut's state: 0 none;
    /// and, at `NEWEST_ITSELF`, whether that cut opens as itself, so
    /// that one store chooses both.
    pub const NEWEST_SEL: usize = MARK + 2 * STATE_WORDS;
    pub const NEWEST: usize = NEWEST_SEL + 1;
    pub const CUTS: usize = NEWEST + 2 * STATE_WORDS;
    /// The state's name ([`super::CutState::id`]): the start token of
    /// the open that began it, two words likewise. Unlike `START` it is
    /// never stored again.
    pub const STATE_ID: usize = CUTS + HELD * CUT_WORDS;
    pub const HEADER: usize = STATE_ID + 2;
}

/// The words a state needs for a volume of `blocks` blocks with room
/// for `records` records: what is locked.
pub fn words_for(blocks: u64, records: usize) -> (words: usize)
    requires usize::BITS == 64, blocks <= MOST, records <= MOST,
    ensures words == words_needed(VERSION as int, blocks as int, records as int),
{
    words_of(VERSION, blocks, records)
}

/// The words a state of `version` needs: a state of version 3 has the
/// hole set after its records, and one of version 4 the imports' note
/// after that.
pub fn words_of(version: u64, blocks: u64, records: usize) -> (words: usize)
    requires usize::BITS == 64, blocks <= MOST, records <= MOST,
    ensures words == words_needed(version as int, blocks as int, records as int),
{
    let mut words = holes_base(blocks, records);
    if version >= HOLES_SINCE {
        words += HOLE_HEADER + hole_words(blocks);
    }
    if version >= NOTE_SINCE {
        words += NOTE_WORDS;
    }
    words
}

/// The chunks of the hole set of a volume of `blocks` blocks.
pub fn hole_chunks(blocks: u64) -> (chunks: u64)
    ensures chunks == chunks_of(blocks as int),
{
    blocks / HOLE_BLOCKS + if blocks.is_multiple_of(HOLE_BLOCKS) { 0 } else { 1 }
}

/// The words of the hole set's bits, a bit a chunk.
pub fn hole_words(blocks: u64) -> (words: usize)
    requires usize::BITS == 64,
    ensures words == set_words_of(blocks as int),
{
    let chunks = hole_chunks(blocks);
    (chunks / 64 + if chunks.is_multiple_of(64) { 0 } else { 1 }) as usize
}

/// Where the hole set begins in a state that has one: after the records.
fn holes_base(blocks: u64, capacity: usize) -> (base: usize)
    requires usize::BITS == 64, blocks <= MOST, record_at(blocks as int, capacity as int) <= usize::MAX,
    ensures base == record_at(blocks as int, capacity as int),
{
    at::HEADER + Maps::words(blocks) + capacity * RECORD_WORDS
}

/// Where the imports' note begins in a state that has one: after the hole
/// set.
fn note_base(blocks: u64, capacity: usize) -> (base: usize)
    requires usize::BITS == 64, blocks <= MOST, note_at(blocks as int, capacity as int) <= usize::MAX,
    ensures base == note_at(blocks as int, capacity as int),
{
    holes_base(blocks, capacity) + HOLE_HEADER + hole_words(blocks)
}

/// The hole set's bits for `holes`, ranges of blocks as `(first,
/// count)`: a chunk's bit is set where one range holds all of the
/// chunk's blocks inside the volume.
pub fn hole_bits(blocks: u64, holes: &[(u64, u64)]) -> (bits: Vec<u64>)
    requires usize::BITS == 64, blocks <= MOST,
    ensures bits@.len() == set_words_of(blocks as int), names_holes(bits@, blocks as int, holes@),
{
    let mut bits: Vec<u64> = vec![0u64; hole_words(blocks)];
    let chunks = hole_chunks(blocks);
    let mut j: usize = 0;
    proof { no_bits(); }
    while j < holes.len()
        invariant
            usize::BITS == 64, blocks <= MOST, chunks == chunks_of(blocks as int), bits@.len() == set_words_of(blocks as int), j <= holes.len(),
            names_holes(bits@, blocks as int, holes@.take(j as int)),
        decreases holes.len() - j,
    {
        let (first, count) = holes[j];
        let end = first.saturating_add(count);
        let end = if end < blocks { end } else { blocks };
        let mut chunk = first / HOLE_BLOCKS + if first.is_multiple_of(HOLE_BLOCKS) { 0 } else { 1 };
        let ghost (before, from) = (bits@, chunk as int);
        while chunk < chunks && (if chunk * HOLE_BLOCKS + HOLE_BLOCKS < blocks { chunk * HOLE_BLOCKS + HOLE_BLOCKS } else { blocks }) <= end
            invariant
                usize::BITS == 64, blocks <= MOST, chunks == chunks_of(blocks as int), bits@.len() == set_words_of(blocks as int), from <= chunk,
                end == if first + count < blocks { first + count } else { blocks as int },
                from == (first + 15) / 16,
                forall|c: int| from <= c < chunk ==> #[trigger] hole_chunk(blocks as int, (first, count), c),
                forall|c: int| 0 <= c < 64 * bits@.len() ==> #[trigger] has_bit(bits@, c) == (has_bit(before, c) || from <= c < chunk),
            decreases chunks - chunk,
        {
            let at = (chunk / 64) as usize;
            let word = bits[at];
            proof { set_bit(bits@, chunk as int); }
            bits.set(at, word | (1u64 << (chunk % 64)));
            chunk += 1;
        }
        proof { hole_added(before, bits@, blocks as int, holes@, j as int, from, chunk as int); }
        j += 1;
    }
    proof { assert(holes@.take(j as int) =~= holes@); }
    bits
}

/// How many records a state keeps room for, with a bound of `bound`
/// bytes: one for each block of copies the bound allows.
pub fn records_for(bound: u64) -> (records: usize)
    requires usize::BITS == 64,
    ensures records == room_for(bound as int),
{
    let records = (bound / BLOCK_SIZE) as usize;
    if records == 0 { 1 } else { records }
}

/// Where a held cut stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Its flush has not completed yet.
    Flushing,
    /// Its flush completed; it waits for the one being uploaded.
    Waiting,
    /// It is the one being uploaded.
    Uploading,
}

impl Phase {
    fn code(self) -> (code: u64)
        ensures phase_of(code) == self,
    {
        match self {
            Phase::Flushing => 0,
            Phase::Waiting => 1,
            Phase::Uploading => 2,
        }
    }

    fn of(code: u64) -> (phase: Phase)
        ensures phase == phase_of(code),
    {
        match code {
            1 => Phase::Waiting,
            2 => Phase::Uploading,
            _ => Phase::Flushing,
        }
    }
}

} // verus!

/// What a held cut reads for a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Read {
    /// The block is not in the cut's map: the image that the cut is
    /// uploaded onto holds it.
    Unchanged,
    /// The block's content is the home image's, now.
    Image,
    /// The block's content is the copy in this slot of the copies file.
    Copy(u32),
    /// The block lay in a hole of the image when the state began, and
    /// nothing wrote it up to the cut's instant: it reads as zeros
    /// (M2.4e). Only a cut that holds the whole volume, with `lo` 0,
    /// reads so.
    Zero,
}

/// The I/O the state asks for when it keeps blocks' content: read a run
/// of blocks from the home image, and write their copies into a run of
/// slots, each in one call (M2.2d). A buffer holds whole blocks, at most
/// [`RUN_BLOCKS`], and is aligned for direct I/O.
#[cfg_attr(verus_keep_ghost, verifier::external)]
pub trait Copier {
    /// Read the blocks of the home image from block `first`, as many as
    /// `buf` holds, into `buf`.
    fn read_image(&mut self, first: u64, buf: &mut [u8]) -> io::Result<()>;
    /// Write `buf` into the slots of the copies file from slot `first`,
    /// a block a slot. Whole before it returns: a later instance reads
    /// it. The store writes it by direct I/O, so that a failure of the
    /// write is its error and not a later writeback's (M2.2c).
    fn write_copies(&mut self, first: u32, buf: &[u8]) -> io::Result<()>;
}

/// The most blocks a change plans at once, and so the most one read of
/// the image or one write of the copies moves: 1 MiB, eight records of
/// ZFS's default 128 KiB (the lead's decision, M2.2d). A change of more is
/// planned and copied a part at a time, which keeps the plan and the
/// buffer small for a write-zeroes over much of the volume.
pub const RUN_BLOCKS: u64 = 256;

/// A copy a change makes: block `block`'s content now, into slot `slot`,
/// recorded for the epochs `[lo, epoch)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Planned {
    block: u64,
    slot: usize,
    lo: u64,
}

/// What a part of a change does, decided before any of its I/O (M2.2d):
/// the copies to make, each with a slot taken for it, in the order of
/// their blocks; and the blocks from `from` to `to` whose bits it sets
/// once the copies are recorded. Made on the queue's thread
/// ([`CutState::plan`]); the copies are made from it
/// ([`Plan::copy`]), and the state records them ([`CutState::record_plan`]).
/// So the copies could be made on another thread between the two
/// (M2.2e), while the state stays on the queue's.
#[derive(Debug)]
struct Plan {
    epoch: u64,
    from: u64,
    to: u64,
    copies: Vec<Planned>,
}

#[cfg_attr(verus_keep_ghost, verifier::external)]
impl Plan {
    /// The copies in runs, each consecutive in block and in slot, as the
    /// index of its first copy and its length.
    fn runs(&self) -> Vec<(usize, usize)> {
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for (i, copy) in self.copies.iter().enumerate() {
            if let Some((at, n)) = runs.last_mut() {
                let last = self.copies[*at + *n - 1];
                if last.block + 1 == copy.block && last.slot + 1 == copy.slot {
                    *n += 1;
                    continue;
                }
            }
            runs.push((i, 1));
        }
        runs
    }

    /// Make the copies, a run at a time: one read of the image and one
    /// write of the copies file a run. At the first that fails, stop,
    /// with the index of its run's first copy: nothing after it is read
    /// or written.
    fn copy(&self, io: &mut dyn Copier) -> Result<(), (usize, io::Error)> {
        for (at, n) in self.runs() {
            let first = self.copies[at];
            // Aligned, for a read by direct I/O.
            let mut buf = skyzfs_blk::Buf::zeroed(n);
            let slot = u32::try_from(first.slot)
                .map_err(|_| (at, io::Error::other("a slot past the copies file's reach")))?;
            io.read_image(first.block, &mut buf)
                .and_then(|()| io.write_copies(slot, &buf))
                .map_err(|e| (at, e))?;
        }
        Ok(())
    }
}

/// The figures for the status (M2.2b).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Figures {
    /// The cuts held now.
    pub held: u64,
    /// The bytes the copies take now.
    pub copied: u64,
    /// The bound on them.
    pub bound: u64,
    /// The cuts abandoned at the bound or let go at a copy that could
    /// not be made.
    pub abandoned: u64,
    /// The cuts replaced by a newer cut before they were uploaded: the
    /// cut that waits when a newer cut's flush completes
    /// (`CutState::flushed`), and a cut whose flush is still under way
    /// at the next cut's instant (`CutState::freeze`); the newer cut
    /// takes the map either way. A flush completed by a start's sync
    /// counts in the instance that the start opened. Counted since this
    /// instance of the state was opened, in memory only: not kept across
    /// a start, unlike `abandoned`.
    pub replaced: u64,
    /// The hole set (M2.4e).
    pub holes: Holes,
    /// The chunks of [`HOLE_BLOCKS`] blocks it named when the state
    /// began: 0 where there is none.
    pub hole_chunks: u64,
}

/// The image's holes at the state's beginning, as the state holds them
/// (M2.4e).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Holes {
    /// None: the state did not begin with the whole volume (an intent
    /// map named what changed), the image's file system could not say
    /// where its holes are, or the state is of version 2.
    #[default]
    None,
    /// The set holds: the first cut holds the whole volume, and a block
    /// of a hole chunk that nothing wrote reads as zeros in it.
    Held,
    /// The set was dropped: no cut reads by it any more, since the
    /// first cut that held the whole volume was uploaded.
    Dropped,
}

verus! {

impl Holes {
    /// The word the region holds for it, and the status's code.
    pub fn code(self) -> (code: u64)
        ensures holes_of(code) == self, code <= 2,
    {
        match self {
            Holes::None => 0,
            Holes::Held => 1,
            Holes::Dropped => 2,
        }
    }

    fn of(code: u64) -> (holes: Holes)
        ensures holes == holes_of(code),
    {
        match code {
            1 => Holes::Held,
            2 => Holes::Dropped,
            _ => Holes::None,
        }
    }
}

} // verus!

/// What a slice of a held cut reads ([`CutState::slice_from`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Slice {
    /// The blocks to read, in order.
    pub blocks: Vec<u64>,
    /// Runs of blocks, as `(first, count)`, that read as zeros, in
    /// order; none of them is in `blocks`.
    pub zeroes: Vec<(u64, u64)>,
    /// The block to go on from; `None` once the cut is read to its end.
    pub next: Option<u64>,
    /// Runs of blocks, as `(first, count)`, that the cut holds as
    /// discarded (M4.2): they read as zeros, and the upload carries them
    /// as holes, apart from `zeroes`; none of them is in `blocks` or in
    /// `zeroes`.
    pub discards: Vec<(u64, u64)>,
    /// Of the blocks of `discards`, those the cut's map holds as changed
    /// too (`C` and `D`: written, then discarded, in its epochs), or all
    /// of them in a cut that counts every block: a read saved. The rest
    /// (`D` and not `C`) are holes over content committed before.
    pub discard_saved: u64,
}

/// The most runs of zeros a slice names: a slice is small whatever the
/// holes.
pub const SLICE_ZERO_RUNS: usize = 256;

/// The blocks a look for the end of a run of zeros takes at a time: a
/// word of a map's summary, and four words of the hole set.
pub const RUN_LOOK: u64 = 64 * 64;

/// A record, as read from the region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Record {
    block: u64,
    lo: u64,
    hi: u64,
}

/// A map: its part, and a second part it is taking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Parts {
    first: usize,
    also: Option<usize>,
}

verus! {

impl Parts {
    fn of(word: u64) -> (parts: Parts)
        ensures parts == parts_of(word),
    {
        let also = (word >> 8) & 0xff;
        Parts {
            first: (word & 0xff) as usize,
            also: if also != NO_MAP { Some(also as usize) } else { None },
        }
    }

    fn word(self) -> (word: u64)
        requires self.are_maps(),
        ensures word < 0x1_0000, word == self.first as u64 | (self.second() << 8), parts_of(word) == self,
    {
        let also = match self.also {
            Some(also) => also as u64,
            None => NO_MAP,
        };
        proof { pack_parts(self.first as u64, also, 0); }
        self.first as u64 | (also << 8)
    }

    /// A held cut's map word: these parts and `lo`.
    fn with_lo(self, lo: u64) -> (word: u64)
        requires self.are_maps(), lo < 0x1_0000_0000_0000,
        ensures parts_of(word) == self, parts_of((word & 0xffff) as u64) == self, lo_of(word) == lo,
    {
        proof { pack_parts(self.first as u64, self.second(), lo); }
        self.word() | (lo << LO_SHIFT)
    }
}

} // verus!

/// Who takes a map that a cut lets go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Heir {
    /// The held cut with this number.
    Cut(u64),
    /// The open map: the next cut.
    Open,
}

/// The cut state: see the [module documentation](self).
pub struct CutState<R: Region> {
    region: R,
    blocks: u64,
    /// The maps of changed blocks (`state/maps.rs`).
    maps: Maps,
    /// Where the records begin.
    records_base: usize,
    capacity: usize,
    /// Where the hole set begins: none in a state of version 2.
    holes_base: Option<usize>,
    /// Where the imports' note begins: none in a state from before it.
    note_base: Option<usize>,
    bound: u64,
    mutants: Mutants,
    /// Where each block's records are, by block.
    by_block: BTreeMap<u64, Vec<usize>>,
    free_records: Vec<usize>,
    /// The cuts replaced since this instance was opened
    /// ([`Figures::replaced`]).
    replaced: u64,
    /// A `cache` volume's state (M3.1c): a cut that counts the whole
    /// volume as changed holds the blocks of its map and no others. The
    /// blocks outside it are absent, so they hold the base's content and
    /// are left out of the cut ([`Read::Unchanged`]); its map holds every
    /// block that was present when the whole was marked
    /// ([`CutState::begin_present`], [`CutState::abandon_all_present`]).
    /// Its upload is a delta of those blocks onto the present map's base,
    /// the counterpart of a whole cut. Not in the region: the store sets
    /// it on every state of a `cache` volume, begun or taken up. The one
    /// state that is taken up under the other policy is a promoted
    /// volume's (M3.7), and the promotion leaves none in which that
    /// changes what a cut reads ([`CutState::whole_held`],
    /// [`CutState::hold_every_block_if_whole`]); a demotion writes a new
    /// start token, so its volume's state is begun anew.
    present_only: bool,
    /// The discard plane (M4.2, `state/discard.rs`): a discard bit a
    /// block in each map, laid out as the maps are, in memory only.
    /// `None` until the first discard, and after a rewind: no bit.
    discards: Option<discard::Plane>,
    /// The plane's layout: the maps', from word 0.
    dmaps: Maps,
    /// The defects of discard tracking (`MoreMutants`), planted after
    /// the state is had ([`CutState::plant_more`]).
    more: MoreMutants,
}

#[cfg_attr(verus_keep_ghost, verifier::external)]
impl<R: Region> std::fmt::Debug for CutState<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CutState")
            .field("blocks", &self.blocks)
            .field("count", &self.count())
            .field("held", &self.held())
            .finish_non_exhaustive()
    }
}

/// Whose a state is: the volume's identity, the machine's boot, and
/// the start token of the open under which it is kept. A state is taken
/// up only by its owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Owner {
    /// The volume's identity (`Volume::identity` in `skyzfs-local`).
    pub volume: [u8; 16],
    /// The boot id of the machine.
    pub boot: [u8; 16],
    /// The start token (`volume::START_NAME` in `skyzfs-local`): the one this
    /// open found, when a state is checked; the one it wrote, when a
    /// state is begun or taken up.
    pub start: [u8; 16],
}

/// What a check of a region finds that keeps a start from taking it up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refused {
    /// No magic, or no room for a header.
    Empty,
    Version(u64),
    /// The state is of a volume of so many blocks, another size.
    Blocks(u64),
    /// The region has fewer words than a state with room for so many
    /// records takes.
    Short(u64),
    Identity,
    Boot,
    Start,
    /// It has made so many cuts.
    Count(u64),
}

verus! {

/// Sixteen bytes as the two words of the region's header.
fn id_words(id: [u8; 16]) -> (words: [u64; 2])
    ensures words[0] == id_word(id@, 0), words[1] == id_word(id@, 1),
{
    [word_of_bytes(&id, 0), word_of_bytes(&id, 8)]
}

/// The eight bytes from `at` on, the first the lowest.
fn word_of_bytes(id: &[u8; 16], at: usize) -> (word: u64)
    requires at <= 8,
    ensures word == le_word(id@, at as int),
{
    id[at] as u64 | (id[at + 1] as u64) << 8 | (id[at + 2] as u64) << 16 | (id[at + 3] as u64) << 24
        | (id[at + 4] as u64) << 32 | (id[at + 5] as u64) << 40 | (id[at + 6] as u64) << 48 | (id[at + 7] as u64) << 56
}

/// The count of cuts of the state in `region`, without the open map's
/// number above it.
fn count_in(region: &impl Region) -> (count: u64)
    requires at::HEADER <= region.view().len(),
    ensures count == count_of(region.view()[at::COUNT as int]),
{
    region.load(at::COUNT) & COUNT_MASK
}

/// Where held cut `entry`'s words begin.
fn cut_base(entry: usize) -> (base: usize)
    requires entry < HELD,
    ensures base == cut_at(entry as int),
{
    at::CUTS + entry * CUT_WORDS
}

} // verus!

verus! {

/// Store zero in every word that is not. The first is the magic's.
fn clear<R: Region>(region: &mut R)
    requires
        old(region).view().len() > at::MAGIC,
        forall|v: Seq<u64>| #[trigger] no_state(old(region).view().len(), v) ==> (old(region).rule())(v),
    ensures
        final(region).view() == Seq::new(old(region).view().len(), |k: int| 0u64),
        no_state(old(region).view().len(), final(region).view()),
        final(region).rule() == old(region).rule(),
        final(region).rest() == old(region).rest(),
{
    let words = region.words();
    let mut i: usize = 0;
    while i < words
        invariant
            words == old(region).view().len(), region.view().len() == words, i <= words,
            region.rule() == old(region).rule(), region.rest() == old(region).rest(),
            forall|v: Seq<u64>| #[trigger] no_state(words as nat, v) ==> (region.rule())(v),
            forall|k: int| 0 <= k < i ==> #[trigger] region.view()[k] == 0,
        decreases words - i,
    {
        if region.load(i) != 0 {
            proof { assert(no_state(words as nat, region.view().update(i as int, 0))); }
            region.store(i, 0);
        }
        i += 1;
    }
    proof { assert(region.view() =~= Seq::new(old(region).view().len(), |k: int| 0u64)); }
}

/// Store sixteen bytes in the two words from `at` on, in a region that
/// holds no state.
fn put_id<R: Region>(region: &mut R, at: usize, id: [u8; 16])
    requires
        at::MAGIC < at < at::HEADER - 1, at::HEADER <= old(region).view().len(),
        no_state(old(region).view().len(), old(region).view()),
        forall|v: Seq<u64>| #[trigger] no_state(old(region).view().len(), v) ==> (old(region).rule())(v),
    ensures
        final(region).view() == old(region).view().update(at as int, id_word(id@, 0)).update(at + 1, id_word(id@, 1)),
        final(region).rule() == old(region).rule(),
        final(region).rest() == old(region).rest(),
{
    let words = id_words(id);
    let ghost (len, v) = (region.view().len(), region.view().update(at as int, words[0]));
    proof { assert(no_state(len, v) && no_state(len, v.update(at + 1, words[1]))); }
    region.store(at, words[0]);
    region.store(at + 1, words[1]);
}

/// Put the blocks of `ranges` in map 0, the open one of a state being
/// begun.
fn put_changed<R: Region>(region: &mut R, maps: &Maps, Ghost(blocks): Ghost<int>, ranges: &[(u64, u64)])
    requires
        usize::BITS == 64, 0 <= blocks < MOST, maps.inner().made(at::HEADER as int, blocks), record_at(blocks, 0) <= old(region).view().len(),
        no_state(old(region).view().len(), old(region).view()),
        forall|v: Seq<u64>| #[trigger] no_state(old(region).view().len(), v) ==> (old(region).rule())(v),
        opens_with(old(region).view(), blocks, Seq::empty()),
    ensures
        no_state(old(region).view().len(), final(region).view()),
        forall|k: int| 0 <= k < final(region).view().len()
            && !(at::HEADER <= k < at::HEADER + maps_of(blocks).stride()) ==> #[trigger] final(region).view()[k] == old(region).view()[k],
        opens_with(final(region).view(), blocks, ranges@),
        final(region).rule() == old(region).rule(),
        final(region).rest() == old(region).rest(),
{
    let ghost (len, v0, m) = (region.view().len(), region.view(), maps_of(blocks));
    let mut j: usize = 0;
    proof { use_type_invariant(&maps.0); is_maps_of(maps.inner(), blocks); assert(ranges@.take(0) =~= Seq::empty()); }
    while j < ranges.len()
        invariant
            usize::BITS == 64, 0 <= blocks < MOST, maps.inner() == m, m == maps_of(blocks), m.wf(), m.fits(len), j <= ranges.len(),
            region.view().len() == len, region.view()[0] == 0, m.only(v0, region.view(), 0, 0),
            region.rule() == old(region).rule(), region.rest() == old(region).rest(),
            forall|v: Seq<u64>| #[trigger] no_state(len, v) ==> (region.rule())(v),
            opens_with(region.view(), blocks, ranges@.take(j as int)),
        decreases ranges.len() - j,
    {
        let (first, count) = ranges[j];
        let ghost v = region.view();
        proof {
            assert forall|n: Seq<u64>| #[trigger] m.inserting_range(v, n, 0, first as int, m.up_to(first + count))
                implies (region.rule())(n) by { assert(no_state(len, n)); }
        }
        maps.0.insert_range(region, 0, first, count);
        proof { range_opened(v, region.view(), blocks, ranges@, j as int); }
        j += 1;
    }
    proof { assert(ranges@.take(j as int) =~= ranges@); }
}

/// Store the hole set `bits` from word `base` on, its first word last.
fn put_holes<R: Region>(region: &mut R, base: usize, bits: &[u64], Ghost(blocks): Ghost<int>,
    Ghost(holes): Ghost<Seq<(u64, u64)>>)
    requires
        0 <= blocks <= MOST, at::HEADER <= base, base + 2 + bits@.len() <= old(region).view().len(), base + 2 + bits@.len() <= usize::MAX,
        bits@.len() == set_words_of(blocks), names_holes(bits@, blocks, holes),
        no_state(old(region).view().len(), old(region).view()),
        forall|v: Seq<u64>| #[trigger] no_state(old(region).view().len(), v) ==> (old(region).rule())(v),
        forall|k: int| base <= k < base + 2 + bits@.len() ==> #[trigger] old(region).view()[k] == 0,
    ensures
        final(region).view().len() == old(region).view().len(),
        forall|k: int| 0 <= k < final(region).view().len() && !(base <= k < base + 2 + bits@.len())
            ==> #[trigger] final(region).view()[k] == old(region).view()[k],
        sets_holes(final(region).view(), base as int, blocks, holes),
        final(region).rule() == old(region).rule(),
        final(region).rest() == old(region).rest(),
{
    let ghost (v0, len) = (region.view(), region.view().len());
    let ghost named = ISet::new(|c: int| is_hole(blocks, holes, c));
    let mut chunks: u64 = 0;
    let mut i: usize = 0;
    while i < bits.len()
        invariant
            0 <= blocks <= MOST, at::HEADER <= base, base + 2 + bits@.len() <= len, base + 2 + bits@.len() <= usize::MAX, i <= bits@.len(),
            bits@.len() == set_words_of(blocks), names_holes(bits@, blocks, holes),
            named == ISet::new(|c: int| is_hole(blocks, holes, c)),
            v0 == old(region).view(), no_state(len, region.view()), region.rule() == old(region).rule(), region.rest() == old(region).rest(),
            forall|v: Seq<u64>| #[trigger] no_state(len, v) ==> (region.rule())(v),
            forall|k: int| base <= k < base + 2 + bits@.len() ==> #[trigger] v0[k] == 0,
            forall|k: int| 0 <= k < len ==> #[trigger] region.view()[k]
                == if base + 2 <= k < base + 2 + i { bits@[k - base - 2] } else { v0[k] },
            chunks == tally(named, 0, 64 * i), chunks <= 64 * i,
        decreases bits.len() - i,
    {
        let word = bits[i];
        proof { count_word(bits@, blocks, holes, i as int); }
        if word != 0 {
            proof { assert(no_state(len, region.view().update(base + 2 + i, word))); }
            region.store(base + HOLE_HEADER + i, word);
            chunks += word.count_ones() as u64;
        }
        i += 1;
    }
    proof {
        let v = region.view().update(base + 1, chunks);
        assert(no_state(len, v) && no_state(len, v.update(base as int, 1)));
        tally_past(named, 0, chunks_of(blocks), 64 * i);
    }
    region.store(base + 1, chunks);
    region.store(base, Holes::Held.code());
    proof { assert(region.view().subrange(base + 2, base + 2 + bits@.len()) =~= bits@); }
}

impl<R: Region> CutState<R> {
    /// Begin a state in `region` for a volume of `size` bytes, with a
    /// bound of `bound` bytes on the copies, owned by `owner`: no cut,
    /// and the whole volume counted as changed in the first epoch, or
    /// only the blocks of `changed`, each a `(first, count)`, where it is
    /// given:
    /// the regions an intent map names after a restart of the machine,
    /// the rest of the volume being as the newest committed cut holds it
    /// (M2.3). They are put in the open map before the state is marked
    /// as one, so a death in between leaves no state to take up.
    ///
    /// Where the whole volume counts as changed (`changed` is `None`),
    /// `holes` are the ranges of blocks, each a `(first, count)`, that
    /// were holes of the image as the start found it, if its file
    /// system could say (M2.4e): the hole set is recorded with them,
    /// before the state is marked as one. With `holes` `None`, or
    /// `changed` given, the state has no hole set.
    ///
    /// The state is of the newest version the region has room for: a region
    /// of a version 2 state's length, which a start keeps as it was, holds
    /// a state of version 2, with no hole set and no note (coding's reading, M2.4e:
    /// it needs no new way for a start to fail, and the region lies on
    /// tmpfs, so that the next boot makes it anew).
    pub fn begin_with(
        region: R,
        size: u64,
        bound: u64,
        owner: Owner,
        mutants: Mutants,
        changed: Option<&[(u64, u64)]>,
        holes: Option<&[(u64, u64)]>,
    ) -> (state: Self)
        requires
            usize::BITS == 64, words_needed(2, size as int / 4096, room_for(bound as int)) <= region.view().len(),
            forall|v: Seq<u64>| #[trigger] beginning(region.view().len(), v,
                given(region.view().len(), size, bound, owner, changed, holes, false)) ==> (region.rule())(v),
        ensures
            state.begins(region, given(region.view().len(), size, bound, owner, changed, holes, false), bound),
            !state.is_cache(),
    {
        Self::begin_marked(region, size, bound, owner, mutants, changed, holes, false)
    }

    /// Begin a `cache` volume's state with nothing known of the base
    /// (M3.1c, the delta rule): the whole volume counts as changed in
    /// the first epoch, as [`CutState::begin_with`] counts it with no
    /// `changed`, but the state holds only the blocks of `present`, each
    /// a `(first, count)`, the blocks present in the image. The others
    /// are absent and hold the base's content, so the first cut is a
    /// delta of every present block onto the present map's base. The
    /// blocks are put in the open map before the state is marked as one.
    pub fn begin_present(
        region: R,
        size: u64,
        bound: u64,
        owner: Owner,
        mutants: Mutants,
        present: &[(u64, u64)],
    ) -> (state: Self)
        requires
            usize::BITS == 64, words_needed(2, size as int / 4096, room_for(bound as int)) <= region.view().len(),
            forall|v: Seq<u64>| #[trigger] beginning(region.view().len(), v,
                given(region.view().len(), size, bound, owner, Some(present), None, true)) ==> (region.rule())(v),
        ensures
            state.begins(region, given(region.view().len(), size, bound, owner, Some(present), None, true), bound),
            state.is_cache(),
    {
        let mut state = Self::begin_marked(region, size, bound, owner, mutants, Some(present), None, true);
        state.hold_present_only(true);
        state
    }

    #[allow(clippy::too_many_arguments)]
    fn begin_marked(
        mut region: R,
        size: u64,
        bound: u64,
        owner: Owner,
        mutants: Mutants,
        changed: Option<&[(u64, u64)]>,
        holes: Option<&[(u64, u64)]>,
        whole: bool,
    ) -> (state: Self)
        requires
            usize::BITS == 64, words_needed(2, size as int / 4096, room_for(bound as int)) <= region.view().len(),
            forall|v: Seq<u64>| #[trigger] beginning(region.view().len(), v,
                given(region.view().len(), size, bound, owner, changed, holes, whole)) ==> (region.rule())(v),
        ensures
            state.begins(region, given(region.view().len(), size, bound, owner, changed, holes, whole), bound),
            !state.is_cache(),
    {
        let ghost len = region.view().len();
        let ghost g = given(len, size, bound, owner, changed, holes, whole);
        let blocks = size / BLOCK_SIZE;
        let capacity = records_for(bound);
        let version = if region.words() >= words_of(VERSION, blocks, capacity) {
            VERSION
        } else if region.words() >= words_of(HOLES_SINCE, blocks, capacity) {
            HOLES_SINCE
        } else {
            OLDEST_READ
        };
        proof {
            assert forall|v: Seq<u64>| #[trigger] no_state(len, v) implies (region.rule())(v) by { assert(beginning(len, v, g)); }
        }
        clear(&mut region);
        proof { no_state_updated(len); }
        region.store(at::VERSION, version);
        region.store(at::BLOCKS, blocks);
        region.store(at::RECORDS, capacity as u64);
        put_id(&mut region, at::BOOT, owner.boot);
        put_id(&mut region, at::IDENTITY, owner.volume);
        put_id(&mut region, at::START, owner.start);
        put_id(&mut region, at::STATE_ID, owner.start);
        region.store(at::OPEN_ALSO, NO_MAP);
        proof { nothing_open(region.view(), blocks as int); }
        if let Some(changed) = changed {
            // The open map is map 0: the count's word is 0.
            let maps = Maps::new(at::HEADER as u32, blocks);
            put_changed(&mut region, &maps, Ghost(blocks as int), changed);
        }
        let ghost v = region.view();
        if changed.is_none() || whole {
            region.store(at::WHOLE, 1);
        }
        if let (None, Some(holes), true) = (changed, holes, version >= HOLES_SINCE) {
            let bits = hole_bits(blocks, holes);
            put_holes(&mut region, holes_base(blocks, capacity), &bits, Ghost(blocks as int), Ghost(holes@));
        }
        proof {
            let (last, n) = (region.view(), region.view().update(at::MAGIC as int, MAGIC));
            let set = record_at(blocks as int, capacity as int) + 2;
            open_kept(v, n, blocks as int, g.ranges());
            assert(g.has_set() ==>
                n.subrange(set, set + set_words_of(blocks as int)) =~= last.subrange(set, set + set_words_of(blocks as int)));
            assert(forall|k: int| 0 <= k < at::HEADER ==> #[trigger] n[k] == g.header(k));
            assert(g.has_set() ==> sets_holes(n, set - 2, blocks as int, g.holes->0));
            assert(beginning(len, n, g));
        }
        region.store(at::MAGIC, MAGIC);
        Self::over(region, blocks, capacity, bound, mutants, version)
    }

    /// Whether `region` holds a state this daemon reads, for a volume of
    /// `size` bytes, owned by `owner`: its blocks, its records and its
    /// version. It takes any words at all.
    fn check(region: &R, size: u64, owner: Owner) -> (found: Result<(u64, usize, u64), Refused>)
        requires usize::BITS == 64,
        ensures match found {
            Ok((blocks, capacity, version)) => {
                let v = region.view();
                &&& refusal(v, size, owner) is None
                &&& blocks == v[at::BLOCKS as int] && capacity == v[at::RECORDS as int] && version == v[at::VERSION as int]
            },
            Err(refused) => refusal(region.view(), size, owner) == Some(refused),
        },
    {
        if region.words() < at::HEADER || region.load(at::MAGIC) != MAGIC {
            return Err(Refused::Empty);
        }
        let version = region.load(at::VERSION);
        #[allow(clippy::manual_range_contains, reason = "the verifier reads no `contains`")]
        if !(OLDEST_READ <= version && version <= VERSION) {
            return Err(Refused::Version(version));
        }
        let blocks = region.load(at::BLOCKS);
        if blocks != size / BLOCK_SIZE {
            return Err(Refused::Blocks(blocks));
        }
        // Any number may stand there: the words of so many records may be
        // more than a `usize` counts.
        let records = region.load(at::RECORDS);
        let least = words_of(version, blocks, 0);
        if region.words() < least || records > ((region.words() - least) / RECORD_WORDS) as u64 {
            return Err(Refused::Short(records));
        }
        if !holds(region, at::IDENTITY, owner.volume) {
            return Err(Refused::Identity);
        }
        if !holds(region, at::BOOT, owner.boot) {
            return Err(Refused::Boot);
        }
        if !holds(region, at::START, owner.start) {
            return Err(Refused::Start);
        }
        let made = count_in(region);
        if made > MOST_CUTS_AT_START {
            return Err(Refused::Count(made));
        }
        Ok((blocks, records as usize, version))
    }

    /// The region, given back.
    pub fn into_region(self) -> (region: R)
        ensures region == self.over_region(),
    {
        self.region
    }

    /// Store `start` as the token under which the state is kept: the first
    /// stores of [`CutState::take_up`].
    fn keep_under(&mut self, start: [u8; 16])
        requires
            old(self).laid_out(),
            forall|v: Seq<u64>| #[trigger] renamed(old(self).words(), v, start@) ==> (old(self).region.rule())(v),
        ensures
            final(self).laid_out(),
            renamed(old(self).words(), final(self).words(), start@),
            holds_id(final(self).words(), at::START as int, start@),
            final(self).over_region().rule() == old(self).over_region().rule(),
            final(self).over_region().rest() == old(self).over_region().rest(),
    {
        let words = id_words(start);
        let ghost v = self.words().update(at::START as int, words[0]);
        proof { assert(renamed(self.words(), v, start@) && renamed(self.words(), v.update(at::START + 1, words[1]), start@)); }
        self.region.store(at::START, words[0]);
        self.region.store(at::START + 1, words[1]);
    }

    /// The state in `region`, which was just begun or checked, with the
    /// index in memory still empty.
    fn over(region: R, blocks: u64, capacity: usize, bound: u64, mutants: Mutants, version: u64) -> (state: Self)
        requires
            usize::BITS == 64, blocks < MOST, words_needed(version as int, blocks as int, capacity as int) <= region.view().len(),
            words_needed(version as int, blocks as int, capacity as int) <= usize::MAX,
        ensures
            state.over_region() == region, !state.is_cache(),
            state.as_new(version as int, blocks as int, capacity as int, bound),
    {
        let mut free_records: Vec<usize> = Vec::with_capacity(capacity);
        let mut i = capacity;
        while i > 0
            invariant i <= capacity, free_records@ == Seq::new((capacity - i) as nat, |k: int| (capacity - 1 - k) as usize),
            decreases i,
        {
            i -= 1;
            free_records.push(i);
            proof { assert(free_records@ =~= Seq::new((capacity - i) as nat, |k: int| (capacity - 1 - k) as usize)); }
        }
        Self {
            region,
            blocks,
            maps: Maps::new(at::HEADER as u32, blocks),
            records_base: holes_base(blocks, 0),
            capacity,
            holes_base: if version >= HOLES_SINCE { Some(holes_base(blocks, capacity)) } else { None },
            note_base: if version >= NOTE_SINCE { Some(note_base(blocks, capacity)) } else { None },
            bound,
            mutants,
            by_block: BTreeMap::new(),
            free_records,
            replaced: 0,
            present_only: false,
            discards: None,
            dmaps: Maps::new(0, blocks),
            more: MoreMutants(0),
        }
    }

    /// Mark this state as a `cache` volume's, or not
    /// (`CutState::present_only` field): the store calls it on a state
    /// it takes up.
    pub fn hold_present_only(&mut self, present_only: bool)
        ensures
            final(self).is_cache() == present_only, final(self).over_region() == old(self).over_region(),
            old(self).laid_out() ==> final(self).laid_out(),
            forall|version: int, blocks: int, records: int, bound: u64| old(self).as_new(version, blocks, records, bound)
                ==> #[trigger] final(self).as_new(version, blocks, records, bound),
    {
        self.present_only = present_only;
    }

    // ---- words ----

    fn load(&self, at: usize) -> (word: u64)
        requires at < self.words().len(),
        ensures word == self.words()[at as int],
    {
        self.region.load(at)
    }

    // ---- the count, the open map and the epochs ----

    /// The state's name: the start token of the open that began it. A
    /// later start that takes the state up keeps it. The numbers of
    /// cuts begin again with each state, so a cut is named across
    /// states by this and its number: what an upload records, and
    /// what the intent map's base holds (M2.4).
    pub fn id(&self) -> (id: [u8; 16])
        requires self.laid_out(),
        ensures holds_id(self.words(), at::STATE_ID as int, id@),
    {
        let (low, high) = (self.load(at::STATE_ID), self.load(at::STATE_ID + 1));
        let mut id = [0u8; 16];
        let mut i: usize = 0;
        while i < 8
            invariant
                i <= 8,
                forall|k: int| 0 <= k < i ==> #[trigger] id@[k] == byte_of(low, k),
                forall|k: int| 8 <= k < 8 + i ==> #[trigger] id@[k] == byte_of(high, k - 8),
            decreases 8 - i,
        {
            id[i] = (low >> (8 * i as u64)) as u8;
            id[i + 8] = (high >> (8 * i as u64)) as u8;
            i += 1;
        }
        proof { bytes_joined(low, id@, 0); bytes_joined(high, id@, 8); }
        id
    }

    /// The count of cuts.
    pub fn count(&self) -> (count: u64)
        requires self.laid_out(),
        ensures count == count_of(self.words()[at::COUNT as int]),
    {
        count_in(&self.region)
    }

    /// The open epoch.
    fn epoch(&self) -> (epoch: u64)
        requires self.laid_out(),
        ensures epoch == count_of(self.words()[at::COUNT as int]) + 1,
    {
        proof { count_fits(self.words()[at::COUNT as int]); }
        self.count() + 1
    }

    fn whole(&self) -> (epoch: u64)
        requires self.laid_out(),
        ensures epoch == self.words()[at::WHOLE as int],
    {
        self.load(at::WHOLE)
    }

    fn open(&self) -> (parts: Parts)
        requires self.laid_out(),
        ensures
            parts.first == open_of(self.words()[at::COUNT as int]),
            parts.also == if self.words()[at::OPEN_ALSO as int] == NO_MAP { None } else {
                Some(self.words()[at::OPEN_ALSO as int] as usize)
            },
    {
        let also = self.load(at::OPEN_ALSO);
        Parts {
            first: (self.load(at::COUNT) >> OPEN_SHIFT) as usize,
            also: if also != NO_MAP { Some(also as usize) } else { None },
        }
    }

    fn record_base(&self, index: usize) -> (base: usize)
        requires self.laid_out(), index < self.capacity,
        ensures base == record_at(self.blocks as int, index as int), base + 2 <= self.words().len(),
    {
        self.records_base + index * RECORD_WORDS
    }
}

/// Whether the two words from `at` on are these sixteen bytes.
fn holds<R: Region>(region: &R, at: usize, id: [u8; 16]) -> (same: bool)
    requires at + 2 <= region.view().len(), at + 2 <= usize::MAX,
    ensures same == holds_id(region.view(), at as int, id@),
{
    let words = id_words(id);
    region.load(at) == words[0] && region.load(at + 1) == words[1]
}

} // verus!

// What follows is not proved yet, and the verifier does not look at it:
// `TRUSTED.md` has the row.
#[cfg_attr(verus_keep_ghost, verifier::external)]
impl<R: Region> CutState<R> {
    /// The state that `region` holds, read as it is, with nothing
    /// finished: what a reader beside the daemon sees at any store. The
    /// tests read it so at the instant of a death. A state that is not
    /// `owner`'s is not read. Where none is read, the region comes back
    /// with the reason.
    pub fn view(
        region: R,
        size: u64,
        bound: u64,
        owner: Owner,
        mutants: Mutants,
    ) -> Result<Self, (RegionError, R)> {
        match Self::check(&region, size, owner) {
            Ok((blocks, capacity, version)) => {
                let mut state = Self::over(region, blocks, capacity, bound, mutants, version);
                state.index();
                Ok(state)
            }
            Err(refused) => {
                let error = RegionError::of(refused, region.words(), size / BLOCK_SIZE);
                Err((error, region))
            }
        }
    }

    /// Take up this state, read with [`CutState::view`] and trusted, as
    /// a start does once it has written `start` as the volume's start
    /// token: the state is kept under that token from its first store,
    /// and then what a death interrupted is finished. A start lost
    /// while it finishes leaves a state the next start takes up and
    /// finishes; one lost before leaves the token it found, which the
    /// next start no longer finds.
    ///
    /// A state of version 3 becomes one of version 4 where the region has
    /// room for the note: the note's words are zeros, which is no note,
    /// before the store of the version, and nothing else of the state is
    /// changed.
    pub fn take_up(mut self, start: [u8; 16]) -> Self {
        self.keep_under(start);
        if self.load(at::VERSION) == NOTE_SINCE - 1
            && self.region.words() >= words_of(NOTE_SINCE, self.blocks, self.capacity)
        {
            let base = note_base(self.blocks, self.capacity);
            for i in 0..NOTE_WORDS {
                self.store(base + i, 0);
            }
            self.store(at::VERSION, NOTE_SINCE);
            self.note_base = Some(base);
        }
        self.settle();
        self
    }

    /// The words of the maps that hold changes after held cut
    /// `number`'s instant (the open map's, and every newer held cut's):
    /// a word `w` holds blocks `64 w .. 64 w + 64`. `None` where the
    /// whole volume counts as changed after it. A superset is safe for
    /// what asks (the intent map keeps a bit it might have cleared).
    pub fn changed_after(&self, number: u64) -> Option<Vec<usize>> {
        if self.whole() > number {
            return None;
        }
        let mut maps = Vec::new();
        let parts = std::iter::once(self.open()).chain(
            self.holds()
                .into_iter()
                .filter(|h| h.cut.number > number)
                .map(|h| h.parts),
        );
        for parts in parts {
            maps.push(parts.first);
            maps.extend(parts.also);
        }
        // A map out of range is a damaged state: the safe answer is
        // that anything may have changed (the review of #105).
        if maps.iter().any(|&map| map >= MAPS) {
            return None;
        }
        maps.sort_unstable();
        maps.dedup();
        Some(self.maps.set_words(&self.region, &maps))
    }

    fn store(&mut self, at: usize, value: u64) {
        self.region.store(at, value);
    }

    /// Whether the whole volume counts as changed in `cut`'s epochs.
    fn is_whole(&self, cut: &HeldCut) -> bool {
        let whole = self.whole();
        whole > cut.lo && whole <= cut.number
    }

    /// Whether `cut` holds every block of the volume, and not only those
    /// of its map: it counts the whole volume, and the state is not a
    /// `cache` volume's, whose such cut holds the present blocks its map
    /// was given (M3.1c).
    fn counts_every_block(&self, cut: &HeldCut) -> bool {
        !self.present_only && self.is_whole(cut)
    }

    // ---- the imports' note ----

    /// The note of what the pool's imports read, as [`CutState::set_note`]
    /// left it. `None` where no daemon has kept one: in a state just begun,
    /// and in one from before the note.
    pub fn note(&self) -> Option<[u64; NOTE_WORDS]> {
        let base = self.note_base?;
        let mut note = [0; NOTE_WORDS];
        for (i, word) in note.iter_mut().enumerate() {
            *word = self.load(base + i);
        }
        let kept = note[0] & NOTE_KEPT != 0;
        note[0] &= !NOTE_KEPT;
        kept.then_some(note)
    }

    /// Record the note, before the request that changed it is answered: the
    /// first word first, so a death in between leaves its flags as they are
    /// to be, and bits of before. Its top bit is the state's. A state with
    /// no room for a note keeps none.
    pub fn set_note(&mut self, note: [u64; NOTE_WORDS]) {
        let Some(base) = self.note_base else {
            return;
        };
        let [first, rest @ ..] = note;
        for (i, word) in [first | NOTE_KEPT].into_iter().chain(rest).enumerate() {
            if self.load(base + i) != word {
                self.store(base + i, word);
            }
        }
    }

    // ---- states: the mark and the newest cut ----

    fn state_at(&self, base: usize) -> State {
        let mut root = [0u64; ROOT_WORDS];
        for (i, word) in root.iter_mut().enumerate() {
            *word = self.load(base + 1 + i);
        }
        State {
            txg: self.load(base),
            root,
        }
    }

    fn put_state(&mut self, base: usize, state: &State) {
        self.store(base, state.txg);
        for (i, word) in state.root.iter().enumerate() {
            self.store(base + 1 + i, *word);
        }
    }

    /// A state held in one of two slots, chosen by `sel`: written into
    /// the other slot, then chosen by one store.
    /// `flags` go into the selector beside the slot's number.
    fn put_double(&mut self, sel: usize, slots: usize, state: Option<&State>, flags: u64) {
        let Some(state) = state else {
            self.store(sel, 0);
            return;
        };
        let next = if self.load(sel) & SEL_SLOT == 1 { 2 } else { 1 };
        let base = slots + (next as usize - 1) * STATE_WORDS;
        self.put_state(base, state);
        self.store(sel, next | flags);
    }

    fn double(&self, sel: usize, slots: usize) -> Option<State> {
        match self.load(sel) & SEL_SLOT {
            n @ (1 | 2) => Some(self.state_at(slots + (n as usize - 1) * STATE_WORDS)),
            _ => None,
        }
    }

    /// The mark: the state of an applied uberblock write that no cut has
    /// taken yet.
    pub fn mark(&self) -> Option<State> {
        self.double(at::MARK_SEL, at::MARK)
    }

    /// Record the mark, before the write's completion goes to the
    /// transport; `None` clears it.
    pub fn set_mark(&mut self, state: Option<&State>) {
        self.put_double(at::MARK_SEL, at::MARK, state, 0);
    }

    /// The newest cut's state, which a repeat may equal.
    pub fn newest(&self) -> Option<State> {
        self.double(at::NEWEST_SEL, at::NEWEST)
    }

    /// The newest cut's state and whether that cut opens as itself,
    /// which stays known after the cut is let go or abandoned.
    pub fn newest_cut(&self) -> Option<(State, bool)> {
        let itself = self.load(at::NEWEST_SEL) & NEWEST_ITSELF != 0;
        self.newest().map(|state| (state, itself))
    }

    fn put_newest(&mut self, state: &State, itself: bool) {
        let flags = if itself { NEWEST_ITSELF } else { 0 };
        self.put_double(at::NEWEST_SEL, at::NEWEST, Some(state), flags);
    }

    // ---- held cuts ----

    fn held_at(&self, entry: usize) -> Option<Held> {
        let base = cut_base(entry);
        let number = self.load(base);
        if number == 0 || number > self.count() {
            return None;
        }
        let map = self.load(base + 1);
        Some(Held {
            cut: HeldCut {
                number,
                lo: map >> LO_SHIFT,
                phase: Phase::of(self.load(base + 2)),
                itself: self.load(base + 3) == 1,
                state: self.state_at(base + 4),
            },
            entry,
            parts: Parts::of(map & ((1 << LO_SHIFT) - 1)),
        })
    }

    /// The held cuts with where they lie, oldest first.
    fn holds(&self) -> Vec<Held> {
        let mut held: Vec<Held> = (0..HELD).filter_map(|e| self.held_at(e)).collect();
        held.sort_by_key(|h| h.cut.number);
        held
    }

    fn hold(&self, number: u64) -> Option<Held> {
        self.holds().into_iter().find(|h| h.cut.number == number)
    }

    /// The held cuts, oldest first.
    pub fn held(&self) -> Vec<HeldCut> {
        self.holds().into_iter().map(|h| h.cut).collect()
    }

    fn set_phase(&mut self, number: u64, phase: Phase) {
        if let Some(held) = self.hold(number) {
            self.store(cut_base(held.entry) + 2, phase.code());
        }
    }

    fn drop_cut(&mut self, number: u64) {
        if let Some(held) = self.hold(number) {
            self.store(cut_base(held.entry), 0);
        }
    }

    /// The `lo` of a cut frozen now: the newest held cut's number, or
    /// the open map's own `lo` when none is held.
    fn next_lo(&self) -> u64 {
        match self.held().last() {
            Some(cut) => cut.number,
            None => self.load(at::OPEN_LO),
        }
    }

    // ---- maps ----

    fn in_parts(&self, parts: Parts, block: u64) -> bool {
        self.maps.contains(&self.region, parts.first, block)
            || parts
                .also
                .is_some_and(|also| self.maps.contains(&self.region, also, block))
    }

    // ---- the hole set (M2.4e) ----

    /// What the hole set is.
    fn holes(&self) -> Holes {
        self.holes_base
            .map_or(Holes::None, |base| Holes::of(self.load(base)))
    }

    /// Whether `block` lay in a hole chunk of the image when the state
    /// began, while the set holds.
    fn in_hole(&self, block: u64) -> bool {
        let Some(base) = self.holes_base else {
            return false;
        };
        if block >= self.blocks || self.holes() != Holes::Held {
            return false;
        }
        let chunk = block / HOLE_BLOCKS;
        let word = self.load(base + HOLE_HEADER + (chunk / 64) as usize);
        (word >> (chunk % 64)) & 1 == 1
    }

    /// The end of the run of hole chunks that holds `block`, in blocks,
    /// looked for no further than `stop` (at most the volume's end):
    /// `block` itself where its chunk is no hole, and `stop` where the
    /// run goes on to it. [`CutState::zero_run_end`] gives it a stop no
    /// further than the next block of the cut's map, so a slice reads
    /// the hole set up to there and no further (Codex on #125).
    fn hole_run_end(&self, block: u64, stop: u64) -> u64 {
        let Some(base) = self.holes_base else {
            return block;
        };
        if !self.in_hole(block) {
            return block;
        }
        let stop = stop.min(self.blocks);
        let chunks = hole_chunks(self.blocks);
        // The chunks up to the one that holds the block before `stop`.
        let last = stop.div_ceil(HOLE_BLOCKS).min(chunks);
        let mut chunk = block / HOLE_BLOCKS;
        while chunk < last {
            let word = self.load(base + HOLE_HEADER + (chunk / 64) as usize);
            let left = 64 - chunk % 64;
            let ones = u64::from((word >> (chunk % 64)).trailing_ones());
            if ones < left {
                chunk += ones;
                break;
            }
            chunk += left;
        }
        (chunk.min(chunks) * HOLE_BLOCKS).min(stop)
    }

    /// The end of the run of zeros that begins at `block`, a block of a
    /// hole chunk outside the map `maps` make up: the end of the run of
    /// hole chunks that holds it, or the next block of the map, which
    /// comes first. It looks [`RUN_LOOK`] blocks at a time, in the map
    /// and the hole set together, so a run reads each over its own
    /// length and one stretch more, wherever the map's next block lies,
    /// and the slices of a cut read them once over. A look for the next
    /// block of the map to the volume's end, once a slice (the code at
    /// `af7b524`), made the slices of a sparse volume quadratic: about
    /// two minutes at a TiB on the queue thread (F4 of the review of
    /// #125).
    fn zero_run_end(&self, maps: &[usize], block: u64) -> u64 {
        let mut from = block;
        loop {
            let stretch = (from / RUN_LOOK + 1)
                .saturating_mul(RUN_LOOK)
                .min(self.blocks);
            let stop = self
                .maps
                .first_in(&self.region, maps, from, stretch)
                .unwrap_or(stretch);
            let end = self.hole_run_end(from, stop);
            if end < stretch || stretch >= self.blocks {
                return end;
            }
            from = stretch;
        }
    }

    /// Whether `cut` reads `block` as zeros where its map does not hold
    /// it: the cut holds the whole volume from the state's beginning
    /// (`lo` 0), and the block lay in a hole chunk then. A map whose
    /// `lo` is 0 holds every block written or zeroed since the state
    /// began up to the cut's instant, and a block's bit is set before
    /// the write that changes it is begun; so a block of a hole chunk
    /// that is not in the map was not changed up to the instant, and
    /// held zeros at it. A cut whose `lo` is not 0 reads the blocks
    /// outside its map from the image it is uploaded onto, or from the
    /// image, and never so.
    fn hole_of(&self, cut: &HeldCut, block: u64) -> bool {
        cut.lo == 0 && self.counts_every_block(cut) && self.in_hole(block)
    }

    /// Whether `held` reads `block`'s content: its map holds the block,
    /// or the whole volume counts as changed in its epochs and the
    /// block is no hole it reads as zeros.
    fn reads_content(&self, held: &Held, block: u64) -> bool {
        self.in_parts(held.parts, block)
            || (self.counts_every_block(&held.cut) && !self.hole_of(&held.cut, block))
    }

    /// Drop the hole set once no cut can read by it: no held cut has
    /// `lo` 0, and the next cut's `lo` is not 0. Only a cut with `lo` 0
    /// gives another cut, or the open map with no cut held, a `lo` of
    /// 0, so no later cut reads by the set. One store; the bits stay,
    /// unread.
    fn drop_unneeded_holes(&mut self) {
        let Some(base) = self.holes_base else {
            return;
        };
        if self.holes() != Holes::Held {
            return;
        }
        let holds = self.holds();
        let needed = holds.iter().any(|h| h.cut.lo == 0)
            || (holds.is_empty() && self.load(at::OPEN_LO) == 0);
        if !needed {
            self.store(base, Holes::Dropped.code());
        }
    }

    /// Which maps the open map and the held cuts name.
    fn owned(&self) -> [bool; MAPS] {
        let mut owned = [false; MAPS];
        let parts = std::iter::once(self.open()).chain(self.holds().into_iter().map(|h| h.parts));
        for parts in parts {
            for map in std::iter::once(parts.first).chain(parts.also) {
                if let Some(slot) = owned.get_mut(map) {
                    *slot = true;
                }
            }
        }
        owned
    }

    /// A map that nothing names: clean, since a map is cleared when it
    /// is let go.
    fn free_map(&self) -> Option<usize> {
        let owned = self.owned();
        (0..MAPS).find(|&map| !owned[map])
    }

    /// Clear map `map` if nothing names it any more: its discard bits
    /// too, so that a map the next freeze takes as the clean open map
    /// carries none (M4.2, hazard H). They are cleared first, while the
    /// changed blocks' summary still names its words (which only the
    /// defect `D_BY_C_SUMMARY` walks).
    fn let_go(&mut self, map: usize) {
        if map < MAPS && !self.owned()[map] {
            self.let_go_discards(map);
            if !self.mutants.has(Mutants::MAP_NOT_CLEARED) {
                self.maps.clear(&mut self.region, map);
            }
        }
    }

    fn parts_of(&self, heir: Heir) -> Option<Parts> {
        match heir {
            Heir::Open => Some(self.open()),
            Heir::Cut(number) => self.hold(number).map(|h| h.parts),
        }
    }

    /// Name the maps of `heir`: one store for a cut. The open map's
    /// first part lies in the word of the count, so changing both of its
    /// parts is two stores, which the callers order so that each leaves
    /// the union whole.
    fn set_parts(&mut self, heir: Heir, parts: Parts) {
        match heir {
            Heir::Cut(number) => {
                if let Some(held) = self.hold(number) {
                    self.store(cut_base(held.entry) + 1, parts.with_lo(held.cut.lo));
                }
            }
            Heir::Open => {
                let open = self.open();
                if open.first != parts.first {
                    let count = self.count();
                    self.store(at::COUNT, count | ((parts.first as u64) << OPEN_SHIFT));
                }
                if open.also != parts.also {
                    let also = parts.also.map_or(NO_MAP, |also| also as u64);
                    self.store(at::OPEN_ALSO, also);
                }
            }
        }
    }

    /// Finish a taking: move the smaller part of `heir`'s map into the
    /// larger, then name the larger alone.
    fn finish(&mut self, heir: Heir) {
        let Some(parts) = self.parts_of(heir) else {
            return;
        };
        let Some(also) = parts.also else {
            return;
        };
        let large = if also == parts.first {
            also
        } else {
            let (small, large) = if self.maps.weight(&self.region, also)
                <= self.maps.weight(&self.region, parts.first)
            {
                (also, parts.first)
            } else {
                (parts.first, also)
            };
            // The discard bits first, by role, while `first`'s changed
            // blocks are as they were before the move (M4.2).
            self.take_discards(parts.first, also, small, large);
            self.maps.move_into(&mut self.region, small, large);
            large
        };
        if heir == Heir::Open && large != parts.first {
            // Both parts are the larger map first, then the second goes.
            self.set_parts(
                heir,
                Parts {
                    first: large,
                    also: Some(large),
                },
            );
        }
        self.set_parts(
            heir,
            Parts {
                first: large,
                also: None,
            },
        );
    }

    /// `donor`, a held cut, gives its map to `heir` and is let go. The
    /// taking is one store: a cut names the donor's map as a second part
    /// of its own, with the lower `lo`, in its map word (the open map
    /// takes its `lo` first, which counts only once no cut is held).
    /// Then the donor goes, then the move.
    fn give(&mut self, donor: Held, heir: Heir) {
        self.finish(Heir::Cut(donor.cut.number));
        let Some(donor) = self.hold(donor.cut.number) else {
            return;
        };
        let taken = self
            .parts_of(heir)
            .is_some_and(|parts| parts.also == Some(donor.parts.first));
        if !taken {
            self.finish(heir);
            match heir {
                Heir::Cut(number) => {
                    if let Some(held) = self.hold(number) {
                        let parts = Parts {
                            also: Some(donor.parts.first),
                            ..held.parts
                        };
                        self.store(
                            cut_base(held.entry) + 1,
                            parts.with_lo(held.cut.lo.min(donor.cut.lo)),
                        );
                    }
                }
                Heir::Open => {
                    if self.held().len() == 1 {
                        self.store(at::OPEN_LO, donor.cut.lo);
                    }
                    self.store(at::OPEN_ALSO, donor.parts.first as u64);
                }
            }
        }
        self.drop_cut(donor.cut.number);
        self.finish(heir);
    }

    /// `donor`, a held cut, is let go and its map with it (a defect).
    fn drop_map(&mut self, donor: Held) {
        self.drop_cut(donor.cut.number);
        self.let_go(donor.parts.first);
    }

    // ---- what happens to cuts ----

    /// Freeze the open map as a new cut at its instant, marked by
    /// `state`: its number. The cut is held, its flush under way.
    pub fn freeze(&mut self, state: &State, itself: bool) -> u64 {
        // A cut whose flush is under way gives its map to the open map
        // first, and is no longer held (see the module documentation).
        if let Some(flushing) = self
            .holds()
            .into_iter()
            .find(|h| h.cut.phase == Phase::Flushing)
        {
            self.give(flushing, Heir::Open);
            self.free_unneeded(None);
            self.replaced += 1;
        }
        let number = self.count() + 1;
        let lo = self.next_lo();
        let open = self.open().first;
        let (Some(entry), Some(clean)) = (
            (0..HELD).find(|&e| self.held_at(e).is_none()),
            self.free_map(),
        ) else {
            // Not reached: at most two cuts are held here, which leaves
            // a slot and a map.
            return self.count();
        };
        let base = cut_base(entry);
        let next = number | ((clean as u64) << OPEN_SHIFT);
        if self.mutants.has(Mutants::FREEZE_SPLIT) {
            // The defect: the count moves on before the cut is recorded.
            self.store(at::COUNT, next);
        }
        self.store(base, number);
        self.store(
            base + 1,
            Parts {
                first: open,
                also: None,
            }
            .with_lo(lo),
        );
        self.store(base + 2, Phase::Flushing.code());
        self.store(base + 3, u64::from(itself));
        self.put_state(base + 4, state);
        if !self.mutants.has(Mutants::FREEZE_SPLIT) {
            self.store(at::COUNT, next);
        }
        if self.more.has(MoreMutants::DISCARD_NOT_FROZEN) {
            // The defect: the open map's discards go to the next cut.
            self.move_discards(open, clean);
        }
        self.put_newest(state, itself);
        if self.mark().as_ref() == Some(state) {
            self.set_mark(None);
        }
        if self.mutants.has(Mutants::REPLACED_AT_INSTANT) {
            // The defect: the cut that waits is replaced at the newer
            // cut's instant, not when its flush completes.
            if let Some(waiting) = self
                .holds()
                .into_iter()
                .find(|h| h.cut.phase == Phase::Waiting)
            {
                self.give(waiting, Heir::Cut(number));
                self.free_unneeded(Some(waiting.cut.number));
                self.replaced += 1;
            }
        }
        number
    }

    /// The flush of cut `number` has completed without error: it
    /// replaces the cut that waits and takes its map, or is the one
    /// being uploaded if none is.
    pub fn flushed(&mut self, number: u64) {
        let Some(cut) = self.hold(number) else {
            return;
        };
        if cut.cut.phase != Phase::Flushing {
            return;
        }
        let holds = self.holds();
        let waiting = holds
            .iter()
            .find(|h| h.cut.phase == Phase::Waiting && h.cut.number < number)
            .copied();
        let uploading = holds.iter().any(|h| h.cut.phase == Phase::Uploading);
        match waiting {
            Some(waiting) => {
                if self.mutants.has(Mutants::REPLACED_MAP_DROPPED) {
                    self.drop_map(waiting);
                } else {
                    self.give(waiting, Heir::Cut(number));
                }
                self.set_phase(number, Phase::Waiting);
                self.free_unneeded(
                    self.mutants
                        .has(Mutants::REPLACED_COPIES_FREED)
                        .then_some(waiting.cut.number),
                );
                self.replaced += 1;
            }
            None if !uploading => self.set_phase(number, Phase::Uploading),
            None => self.set_phase(number, Phase::Waiting),
        }
    }

    /// The flush of cut `number` failed: the volume has failed, and the
    /// cut is never uploaded. Its map goes to the next cut held after
    /// it, or to the open map: an older cut reads by it which blocks
    /// changed after its instant.
    pub fn flush_failed(&mut self, number: u64) {
        let Some(cut) = self.hold(number) else {
            return;
        };
        let heir = self
            .held()
            .into_iter()
            .find(|c| c.number > number)
            .map_or(Heir::Open, |c| Heir::Cut(c.number));
        self.give(cut, heir);
        self.free_unneeded(None);
    }

    /// Cut `number`, the one being uploaded, is uploaded: it is let go,
    /// and the cut that waits is the next to be uploaded.
    pub fn release(&mut self, number: u64) -> bool {
        let holds = self.holds();
        let Some(cut) = holds
            .iter()
            .find(|h| h.cut.number == number && h.cut.phase == Phase::Uploading)
            .copied()
        else {
            return false;
        };
        if holds.len() == 1 {
            self.store(at::OPEN_LO, number);
        }
        self.drop_cut(number);
        self.let_go(cut.parts.first);
        if let Some(waiting) = holds.iter().find(|h| h.cut.phase == Phase::Waiting) {
            self.set_phase(waiting.cut.number, Phase::Uploading);
        }
        self.free_unneeded(None);
        self.drop_unneeded_holes();
        true
    }

    /// Cut `number`, the one being uploaded, cannot be uploaded: a read
    /// for it, or the sync of the copies it was read from, failed (M2.4).
    /// It is abandoned as at the bound, its map going to the cut that
    /// waits, and counted. Whether it was that cut.
    pub fn abandon_uploading(&mut self, number: u64) -> bool {
        let uploading = self
            .held()
            .first()
            .is_some_and(|cut| cut.number == number && cut.phase == Phase::Uploading);
        uploading && self.abandon() == Some(number)
    }

    /// The row in object storage is not what the held cuts were made
    /// against (M2.4, the uploader's check: no row, another cut, another
    /// state, or a head another writer moved): every held cut is
    /// abandoned, oldest first, each counted as at the bound, and the
    /// whole volume counts as changed in the open epoch, so that the
    /// next cut holds all of it. The numbers of the cuts abandoned.
    ///
    /// Each cut goes as `CutState::abandon` lets one go, so a death at
    /// any store counts each once. The open epoch is marked only once
    /// no cut is held: a held cut that counted the whole volume does so
    /// until it is gone, since the mark moves the epoch that counts it.
    /// After a death the uploader checks again before any upload and
    /// does this again; with no cut held it only marks the open epoch.
    pub fn abandon_all(&mut self) -> Vec<u64> {
        self.abandon_all_with(&[])
    }

    /// [`CutState::abandon_all`] for a `cache` volume's state (M3.1c):
    /// before the open epoch is marked, the blocks of `present`, each a
    /// `(first, count)`, the blocks present in the image, are put in the
    /// open map, so that the next cut, which counts the whole volume,
    /// holds every present block and no absent one: a delta of them onto
    /// the present map's base. A death between the two stores leaves
    /// blocks in the open map and no mark, a superset of the changes;
    /// the uploader checks again and does this again.
    pub fn abandon_all_present(&mut self, present: &[(u64, u64)]) -> Vec<u64> {
        self.abandon_all_with(present)
    }

    fn abandon_all_with(&mut self, present: &[(u64, u64)]) -> Vec<u64> {
        let mut abandoned = Vec::new();
        for _ in 0..HELD {
            match self.abandon() {
                Some(number) => abandoned.push(number),
                None => break,
            }
        }
        // Every discard bit goes (M4.2): the next cut counts the whole
        // volume (or every present block) and carries content, also for
        // a block trimmed before a rewind that the rewound pool needs.
        // The plane is in memory, so where this falls among the stores
        // changes nothing a death leaves.
        if !self.more.has(MoreMutants::REWIND_KEEPS_D) {
            self.clear_discards();
        }
        if self.held().is_empty() {
            let open = self.open().first;
            for &(first, count) in present {
                self.maps.insert_range(&mut self.region, open, first, count);
            }
            self.store(at::WHOLE, self.epoch());
        }
        abandoned
    }

    /// Whether held cut `number` holds the whole volume: the first cut
    /// of a state begun with nothing known, the first after a mismatch,
    /// or a cut that took such a cut's map. Its upload needs no base.
    pub fn is_whole_cut(&self, number: u64) -> bool {
        self.hold(number).is_some_and(|h| self.is_whole(&h.cut))
    }

    /// Whether the next cut, made now, would hold the whole volume. Not
    /// the same as that anything may have changed since some cut before
    /// ([`CutState::changed_after`]), which a whole cut still held makes
    /// true too, with the next one a delta onto it.
    pub fn next_is_whole(&self) -> bool {
        self.whole() > self.next_lo()
    }

    /// The held cut that counts the whole volume, if one is held (the
    /// first, where more do), or the newest held where only the open
    /// epoch does; `None` where neither does, or no cut is held. While
    /// one is, a `cache` volume's state must not be taken up as a
    /// `complete` one's: that cut leaves the blocks outside its map to
    /// its base, no copy of them was made, and it would read them from
    /// the image (`CutState::counts_every_block`; the promotion waits
    /// for it, `hydrate.rs`).
    pub fn whole_held(&self) -> Option<u64> {
        let held = self.held();
        let open = self.next_is_whole();
        held.iter()
            .find(|cut| self.is_whole(cut))
            .or(held.last().filter(|_| open))
            .map(|cut| cut.number)
    }

    /// With no cut held and the whole volume counted as changed in the
    /// open epoch, put every block in the open map: the next cut then
    /// holds every block by its map, whether the state is a `cache`
    /// volume's or is taken up as a `complete` one's, and every write
    /// after its instant copies what it reads. Every block must be
    /// present. Nothing else is changed: with a cut held, a bit set here
    /// would keep a later write from making that cut's copy. A death in
    /// between leaves a superset of the changes.
    pub fn hold_every_block_if_whole(&mut self) {
        if self.held().is_empty() && self.next_is_whole() {
            let open = self.open().first;
            self.maps
                .insert_range(&mut self.region, open, 0, self.blocks);
        }
    }

    /// Whether a cut of this state that counts the whole volume is known
    /// to hold every block, and not only those of its map: what the
    /// region says of it, whoever kept it (the module's "The image's
    /// holes"). False for every state of version 2, which has no word
    /// for it.
    pub fn whole_cuts_vouched(&self) -> bool {
        self.holes_base.is_some_and(|base| self.load(base) != 0)
    }

    /// Say in the region that a cut that counts the whole volume holds
    /// every block (`vouched`: the state of a `complete` volume, and of a
    /// `cache` one about to be promoted), or that it holds those of its
    /// map (a `cache` volume's). At most one store, and none in a state
    /// of version 2.
    pub fn vouch_whole_cuts(&mut self, vouched: bool) {
        let Some(base) = self.holes_base else {
            return;
        };
        match (vouched, self.load(base)) {
            (true, 0) => self.store(base, NO_HOLES_VOUCHED),
            (false, NO_HOLES_VOUCHED) => self.store(base, 0),
            _ => {}
        }
    }

    /// The oldest held cut is abandoned at the bound. The one being
    /// uploaded gives its map to the cut that waits; with none waiting,
    /// to the one whose flush is under way; with neither, to the open
    /// map. A cut whose flush is under way, the last held, gives it to
    /// the open map.
    ///
    /// The cut's entry is recorded first, and the count moves with the
    /// store that clears it, after the cut is gone: a start that finds
    /// the entry counts the cut if it is gone, which is exact whatever
    /// store a death came at (the review of #98).
    fn abandon(&mut self) -> Option<u64> {
        let holds = self.holds();
        let oldest = holds.first().copied()?;
        let abandoned = self.begin_abandoning(&oldest);
        let waiting = holds
            .iter()
            .find(|h| h.cut.phase == Phase::Waiting)
            .copied();
        let flushing = holds
            .iter()
            .find(|h| h.cut.phase == Phase::Flushing)
            .copied();
        let heir = if oldest.cut.phase == Phase::Uploading {
            match (waiting, flushing) {
                (Some(_), Some(flushing)) if self.mutants.has(Mutants::ABANDONED_TO_FLUSHING) => {
                    Heir::Cut(flushing.cut.number)
                }
                (Some(waiting), _) => Heir::Cut(waiting.cut.number),
                (None, Some(_)) if self.mutants.has(Mutants::ABANDONED_TO_OPEN) => Heir::Open,
                (None, Some(flushing)) => Heir::Cut(flushing.cut.number),
                (None, None) => Heir::Open,
            }
        } else {
            holds
                .get(1)
                .map_or(Heir::Open, |next| Heir::Cut(next.cut.number))
        };
        if self.mutants.has(Mutants::ABANDONED_MAP_DROPPED) {
            if heir == Heir::Open && holds.len() == 1 {
                self.store(at::OPEN_LO, oldest.cut.number);
            }
            self.drop_map(oldest);
        } else {
            self.give(oldest, heir);
        }
        if oldest.cut.phase == Phase::Uploading {
            if let Some(waiting) = waiting {
                self.set_phase(waiting.cut.number, Phase::Uploading);
            }
        }
        self.store(at::ABANDONED, abandoned + 1);
        self.free_unneeded(self.all_of(oldest.cut.number));
        Some(oldest.cut.number)
    }

    /// Under [`Mutants::ABANDONED_COPIES_FREED`], the cut abandoned,
    /// whose copies are all freed.
    fn all_of(&self, abandoned: u64) -> Option<u64> {
        self.mutants
            .has(Mutants::ABANDONED_COPIES_FREED)
            .then_some(abandoned)
    }

    /// Finish what a death interrupted, at a start whose sync has
    /// succeeded: a cut recorded but not counted is none; a taking is
    /// finished; a cut whose abandoning a death interrupted is counted
    /// if it is gone; every cut whose flush was under way takes that sync as
    /// its flush; the oldest whose flush completed is the one being
    /// uploaded if none is; every map nothing names is cleared; and the
    /// records no held cut needs are freed.
    fn settle(&mut self) {
        let count = self.count();
        for entry in 0..HELD {
            let base = cut_base(entry);
            if self.load(base) > count {
                self.store(base, 0);
            }
        }
        // The newest cut's state and flag, if a death came between the
        // count and their record.
        if let Some(newest) = self.held().last().copied() {
            if newest.number == count && self.newest_cut() != Some((newest.state, newest.itself)) {
                self.put_newest(&newest.state, newest.itself);
            }
        }
        // A taking under way: the heir names the donor's map, and the
        // donor is still held. The donor goes, and the move is finished.
        loop {
            let holds = self.holds();
            let open = self.open();
            let taken = holds.iter().enumerate().find_map(|(i, donor)| {
                if open.also == Some(donor.parts.first) {
                    return Some((*donor, Heir::Open));
                }
                holds[i + 1..]
                    .iter()
                    .find(|heir| heir.parts.also == Some(donor.parts.first))
                    .map(|heir| (*donor, Heir::Cut(heir.cut.number)))
            });
            let Some((donor, heir)) = taken else { break };
            self.give(donor, heir);
        }
        // An abandoning under way, now that every taking is finished:
        // its cut is counted if it is gone; if it is still held, the
        // death came before its heir named its map, and it is not
        // abandoned.
        let entry = (self.load(at::ABANDONED) >> ABANDONING_SHIFT) as usize;
        if entry != 0 {
            let gone = self.held_at(entry - 1).is_none();
            self.store(at::ABANDONED, self.abandoned() + u64::from(gone));
        }
        for held in self.holds() {
            self.finish(Heir::Cut(held.cut.number));
        }
        self.finish(Heir::Open);
        for cut in self.held() {
            if cut.phase == Phase::Flushing {
                self.flushed(cut.number);
            }
        }
        let waiting: Vec<Held> = self
            .holds()
            .into_iter()
            .filter(|h| h.cut.phase == Phase::Waiting)
            .collect();
        if let Some((newest, older)) = waiting.split_last() {
            // A newer cut whose flush completed takes the older's map.
            for older in older {
                self.give(*older, Heir::Cut(newest.cut.number));
            }
        }
        let held = self.held();
        if !held.iter().any(|c| c.phase == Phase::Uploading) {
            if let Some(oldest) = held.iter().find(|c| c.phase == Phase::Waiting) {
                self.set_phase(oldest.number, Phase::Uploading);
            }
        }
        if self.mark() == self.newest() {
            self.set_mark(None);
        }
        for map in 0..MAPS {
            self.let_go(map);
        }
        self.free_unneeded(None);
        self.drop_unneeded_holes();
    }

    // ---- records ----

    fn record(&self, index: usize) -> Option<Record> {
        let base = self.record_base(index);
        let block = self.load(base);
        if block == 0 {
            return None;
        }
        let epochs = self.load(base + 1);
        Some(Record {
            block: block - 1,
            lo: epochs & 0xffff_ffff,
            hi: epochs >> 32,
        })
    }

    /// Make the in-memory index from the region: where the records are.
    fn index(&mut self) {
        self.by_block.clear();
        self.free_records.clear();
        for index in (0..self.capacity).rev() {
            match self.record(index) {
                Some(record) => self.by_block.entry(record.block).or_default().push(index),
                None => self.free_records.push(index),
            }
        }
    }

    /// Whether a held cut reads `record`: one whose number lies in its
    /// epochs and whose map holds its block.
    fn needed(&self, record: &Record, holds: &[Held]) -> bool {
        holds.iter().any(|h| {
            record.lo <= h.cut.number
                && h.cut.number < record.hi
                && self.reads_content(h, record.block)
        })
    }

    /// Free the records no held cut needs. Under a defect, `all_of`
    /// names a cut just let go whose records are all freed, whatever
    /// other cut needs them.
    fn free_unneeded(&mut self, all_of: Option<u64>) {
        let holds = self.holds();
        let indices: Vec<usize> = self.by_block.values().flatten().copied().collect();
        for index in indices {
            let Some(record) = self.record(index) else {
                continue;
            };
            if self.unneeded(&record, &holds, all_of) {
                self.free_record(index, &record);
            }
        }
    }

    /// Whether `record` is to be freed: no held cut reads it, or (under
    /// the defect) it is of the cut `all_of` names.
    fn unneeded(&self, record: &Record, holds: &[Held], all_of: Option<u64>) -> bool {
        let of_gone = all_of.is_some_and(|number| record.lo <= number && number < record.hi);
        of_gone || !self.needed(record, holds)
    }

    fn free_record(&mut self, index: usize, record: &Record) {
        let base = self.record_base(index);
        self.store(base, 0);
        if let Some(list) = self.by_block.get_mut(&record.block) {
            list.retain(|&i| i != index);
            if list.is_empty() {
                self.by_block.remove(&record.block);
            }
        }
        self.free_records.push(index);
    }

    fn records_of(&self, block: u64) -> Vec<(usize, Record)> {
        self.by_block
            .get(&block)
            .into_iter()
            .flatten()
            .filter_map(|&index| self.record(index).map(|record| (index, record)))
            .collect()
    }

    /// The bytes the copies take.
    fn copied(&self) -> u64 {
        (self.capacity - self.free_records.len()) as u64 * BLOCK_SIZE
    }

    /// The bound in force: the one given, within the room for records.
    fn bound(&self) -> u64 {
        self.bound.min(self.capacity as u64 * BLOCK_SIZE)
    }

    /// Record that `held` is being abandoned, before anything of it
    /// changes: the count of abandoned cuts, which the caller stores
    /// plus one once the cut is gone, and which `settle` finishes after
    /// a death.
    fn begin_abandoning(&mut self, held: &Held) -> u64 {
        let abandoned = self.abandoned();
        self.store(
            at::ABANDONED,
            abandoned | ((held.entry as u64 + 1) << ABANDONING_SHIFT),
        );
        abandoned
    }

    /// The cuts abandoned, at the bound or for a copy that could not be
    /// made.
    fn abandoned(&self) -> u64 {
        self.load(at::ABANDONED) & ((1 << ABANDONING_SHIFT) - 1)
    }

    /// The figures for the status.
    pub fn figures(&self) -> Figures {
        Figures {
            held: self.held().len() as u64,
            copied: self.copied(),
            bound: self.bound(),
            abandoned: self.abandoned(),
            replaced: self.replaced,
            holes: self.holes(),
            hole_chunks: self.holes_base.map_or(0, |base| self.load(base + 1)),
        }
    }

    // ---- the changes ----

    /// The `lo` of a record of the block's content now, if a held cut
    /// reads that content: the newest held cut whose map holds the block
    /// wrote it after its own `lo`; with none, it dates from before
    /// every held cut, and a held cut reads it only if the whole volume
    /// counts as changed in its epochs, and the block is not a hole
    /// that the cut reads as zeros (M2.4e).
    fn wanted(&self, holds: &[Held], block: u64) -> Option<u64> {
        if let Some(newest) = holds.iter().rev().find(|h| self.in_parts(h.parts, block)) {
            return Some(newest.cut.lo + 1);
        }
        holds
            .iter()
            .any(|h| self.reads_content(h, block))
            .then_some(0)
    }

    /// Blocks `first` to `first + count` are about to be written or
    /// zeroed in the open epoch. The content a held cut reads of each is
    /// copied first, whole, through `io`, and recorded; then the block's
    /// bit is set in the open map. The caller begins the change only
    /// after this returns.
    ///
    /// The change is planned, copied and recorded a part of at most
    /// [`RUN_BLOCKS`] at a time (`CutState::plan`, `Plan::copy`,
    /// `CutState::record_plan`): its copies are made in runs, one read of
    /// the image and one write of the copies file a run (M2.2d), and not
    /// one of each a block (M2.2c). The order of the rules is the same
    /// for every block: copy whole, then record, then bit.
    ///
    /// A copy that cannot be made (the copies file's file system is
    /// full, its write fails, or the read of the image fails) lets go
    /// the cuts that need it (`CutState::abandon_needing`), and the
    /// change goes on: a recovery point is worth less than the volume
    /// (the owner's ruling, through the lead, M2.2b). This returns an
    /// error only with the defect that fails the change instead.
    pub fn change(&mut self, first: u64, count: u64, io: &mut dyn Copier) -> io::Result<()> {
        let end = first.saturating_add(count).min(self.blocks);
        // A write wins over a discard before it in the open epoch: its
        // blocks' discard bits go before the write begins (M4.2), and
        // again once each run is recorded, since a cut abandoned at the
        // bound in the run's plan gives its own to the open map before
        // the run's changed blocks are noted there (the heir's mask then
        // does not yet hold them).
        self.clear_written(first, end);
        let mut from = first;
        while from < end {
            let plan = self.plan(from, end.min(from.saturating_add(RUN_BLOCKS)));
            let made = plan.copy(io);
            let run = from;
            from = self.record_plan(plan, made)?;
            self.clear_written(run, from.min(end));
        }
        Ok(())
    }

    /// Plan the blocks from `from` to `to` of a change: which need a
    /// copy, each with a slot taken for it, as the change of M2.2c
    /// decided block by block. A block in the open map changed already
    /// since the newest cut's instant, and no cut reads what it holds
    /// now. A block with a record made for this change, by an instance
    /// that died before the block's bit, needs none either.
    ///
    /// At the bound the oldest cuts go, and with them perhaps the need:
    /// a copy planned for an earlier block that no held cut now needs
    /// is taken out of the plan, as its record would have been freed
    /// with the cut ([`CutState::unplan`]). Nothing else is stored.
    ///
    /// The slots are then given to the copies in the order of their
    /// blocks, so that consecutive blocks go to consecutive slots where
    /// the slots free allow: one run.
    fn plan(&mut self, from: u64, to: u64) -> Plan {
        let mut plan = Plan {
            epoch: self.epoch(),
            from,
            to,
            copies: Vec::new(),
        };
        // Read once for the plan, and again only after the bound let
        // cuts go.
        let mut holds = self.holds();
        let mut open = self.open();
        for block in from..to {
            if self.in_parts(open, block) {
                continue;
            }
            let done = !holds.is_empty()
                && self
                    .records_of(block)
                    .iter()
                    .any(|(_, record)| record.hi == plan.epoch);
            if done || self.wanted(&holds, block).is_none() {
                continue;
            }
            if self.more.has(MoreMutants::DISCARD_COPY_SKIPPED)
                && holds.iter().any(|h| self.discarded_in(h.parts, block))
            {
                // The defect: no copy for a block a held cut discarded.
                continue;
            }
            if self.copied() + BLOCK_SIZE > self.bound() {
                while self.copied() + BLOCK_SIZE > self.bound() {
                    let Some(gone) = self.abandon() else {
                        break;
                    };
                    self.unplan(&mut plan, gone);
                }
                holds = self.holds();
                open = self.open();
            }
            if let Some(lo) = self.wanted(&holds, block) {
                // With no slot free the bound in force is past the
                // room, which `bound` does not allow: not reached.
                if let Some(slot) = self.free_records.pop() {
                    plan.copies.push(Planned { block, slot, lo });
                }
            }
        }
        let mut slots: Vec<usize> = plan.copies.iter().map(|copy| copy.slot).collect();
        slots.sort_unstable();
        for (copy, slot) in plan.copies.iter_mut().zip(slots) {
            copy.slot = slot;
        }
        plan
    }

    /// Cut `gone` was abandoned at the bound while a part of a change
    /// was planned: the copies planned so far that no held cut needs
    /// now, as [`CutState::free_unneeded`] would free their records, go
    /// from the plan, and their slots are free again.
    fn unplan(&mut self, plan: &mut Plan, gone: u64) {
        let holds = self.holds();
        let all_of = self.all_of(gone);
        let planned = std::mem::take(&mut plan.copies);
        for copy in planned {
            let record = Record {
                block: copy.block,
                lo: copy.lo,
                hi: plan.epoch,
            };
            if self.unneeded(&record, &holds, all_of) {
                self.free_records.push(copy.slot);
            } else {
                plan.copies.push(copy);
            }
        }
    }

    /// Record the copies a part of a change made, then set the bits of
    /// its blocks: of each block from `from` to `to` that is not in the
    /// open map. Returns where the change goes on.
    ///
    /// Where a run failed (`made`), the copies before it are recorded,
    /// and the blocks before its first block get their bits. That
    /// block's copy could not be made: the cuts that need it go
    /// ([`CutState::abandon_needing`]), and then its bit is set, as
    /// M2.2c did block by block. The copies after it are not recorded,
    /// and their slots are free again. The change goes on from the next
    /// block, planned again under the cuts still held, so that nothing
    /// is copied for a cut that is gone (the review of #100, its plant
    /// A9).
    ///
    /// A run's failure is its first block's (the lead's decision, M2.2d:
    /// it lets more cuts go on an error, the safe side, and errors are
    /// rare):
    /// which block a failed read or write of several was at is not
    /// known. Where the error was a later block's own, the cuts that
    /// need the first block go too, which M2.2c, a block at a time,
    /// kept; the later block fails again when the rest is copied. Trying
    /// a failed run again block by block would keep them, but would
    /// also keep the cuts after a refusal that does not come again,
    /// which M2.2c let go (`a_refused_copy_that_lets_every_cut_go_copies_nothing_more`).
    fn record_plan(&mut self, plan: Plan, made: Result<(), (usize, io::Error)>) -> io::Result<u64> {
        let (made, failed) = match made {
            Ok(()) => (plan.copies.len(), None),
            Err((at, e)) => (at, Some(e)),
        };
        for copy in &plan.copies[..made] {
            let base = self.record_base(copy.slot);
            self.store(base + 1, copy.lo | (plan.epoch << 32));
            self.store(base, copy.block + 1);
            self.by_block.entry(copy.block).or_default().push(copy.slot);
        }
        for copy in plan.copies[made..].iter().rev() {
            self.free_records.push(copy.slot);
        }
        let Some(e) = failed else {
            self.set_bits(plan.from, plan.to);
            return Ok(plan.to);
        };
        let block = plan.copies[made].block;
        self.set_bits(plan.from, block);
        if self.mutants.has(Mutants::COPY_FAILURE_FAILS) {
            return Err(e);
        }
        let holds = self.holds();
        self.abandon_needing(&holds, block);
        let open = self.open();
        self.maps.insert(&mut self.region, open.first, block);
        Ok(block + 1)
    }

    /// Set the bit of each block from `from` to `to` that is not in the
    /// open map, in its first part.
    fn set_bits(&mut self, from: u64, to: u64) {
        let open = self.open();
        for block in from..to {
            if !self.in_parts(open, block) {
                self.maps.insert(&mut self.region, open.first, block);
            }
        }
    }

    /// A copy of block `block`'s content now could not be made: let go
    /// the held cut that reads that content, and every newer one, which
    /// would read it as soon as it took that cut's map. Each goes newest
    /// first and gives its map to the open map, as a cut whose flush is
    /// under way does at a freeze, and each counts as abandoned. The
    /// cuts older than the one that reads the content read their own
    /// content of the block (their copy, or the image they are uploaded
    /// onto), so they stay. Where no held cut's map holds the block, the
    /// cut that reads it is the newest that counts the whole volume as
    /// changed and does not read the block as a hole's zeros.
    fn abandon_needing(&mut self, holds: &[Held], block: u64) {
        let needing = holds
            .iter()
            .rposition(|h| self.in_parts(h.parts, block))
            .or_else(|| holds.iter().rposition(|h| self.reads_content(h, block)));
        let Some(from) = needing else {
            return;
        };
        for held in holds[from..].iter().rev() {
            let abandoned = self.begin_abandoning(held);
            self.give(*held, Heir::Open);
            self.store(at::ABANDONED, abandoned + 1);
        }
        self.free_unneeded(None);
    }

    // ---- reading a held cut ----

    /// What held cut `number` reads for `block`, or `None` if no such
    /// cut is held.
    pub fn read(&self, number: u64, block: u64) -> Option<Read> {
        let holds = self.holds();
        let at = holds.iter().position(|h| h.cut.number == number)?;
        let cut = holds[at];
        // Discarded in the cut's epochs and not written after (M4.2).
        if self.discarded_in(cut.parts, block) {
            return Some(Read::Zero);
        }
        if !self.in_parts(cut.parts, block) {
            if !self.counts_every_block(&cut.cut) {
                return Some(Read::Unchanged);
            }
            if self.hole_of(&cut.cut, block) {
                return Some(Read::Zero);
            }
        }
        let changed = self.in_parts(self.open(), block)
            || holds[at + 1..]
                .iter()
                .any(|h| self.in_parts(h.parts, block));
        if !changed {
            return Some(Read::Image);
        }
        // The copy whose epochs hold the cut's number. With none, the
        // cut reads what the block holds now. That is right while a
        // later cut takes this cut's map, between the heir naming it and
        // this cut going: the heir's part that makes the block look
        // changed is this cut's own map, and the block did not change
        // after this cut's instant. A reader beside the daemon (M2.4)
        // must not take that for an error. Otherwise a defect lost the
        // copy, which the tests see.
        Some(
            self.records_of(block)
                .into_iter()
                .find(|(_, record)| record.lo <= number && number < record.hi)
                .map_or(Read::Image, |(index, _)| Read::Copy(index as u32)),
        )
    }

    /// The blocks in held cut `number`'s map from block `from` on, in
    /// order, at most `limit` of them (at least one), and the block of
    /// the map after them (`None`: the map ends with them); `None` if no
    /// such cut is held. The map of the cut being uploaded does not
    /// change while it is held, since it is the oldest: no cut gives it
    /// a map (M2.4 reads it so, a slice at a time). The map here is what
    /// the upload carries: the blocks changed in the cut's epochs and
    /// those it holds as discarded (`C` union `D`, M4.2).
    pub fn map_from(
        &self,
        number: u64,
        from: u64,
        limit: usize,
    ) -> Option<(Vec<u64>, Option<u64>)> {
        let cut = self.hold(number)?;
        if self.counts_every_block(&cut.cut) {
            let from = from.min(self.blocks);
            let end = from.saturating_add(limit.max(1) as u64).min(self.blocks);
            return Some(((from..end).collect(), (end < self.blocks).then_some(end)));
        }
        let maps: Vec<usize> = std::iter::once(cut.parts.first)
            .chain(cut.parts.also)
            .collect();
        let changed = self.maps.blocks_from(&self.region, &maps, from, limit);
        Some(self.with_discarded(&maps, changed, from, limit))
    }

    /// A slice of held cut `number` from block `from` on: the blocks to
    /// read, at most `limit` of them (at least one), and the runs of
    /// blocks that read as zeros ([`Read::Zero`]), at most
    /// [`SLICE_ZERO_RUNS`]; `None` if no such cut is held. A cut that
    /// reads no hole as zeros has no runs, and its blocks are those of
    /// [`CutState::map_from`]. A run ends at the next block of the
    /// cut's map, which is read. The cut being uploaded reads the same
    /// whatever the queue does between two slices: its map does not
    /// change while it is held, and the hole set does not change while
    /// a cut reads by it. A slice reads the cut's map and the hole set
    /// over its own blocks and a stretch more, so the slices of a cut
    /// read them once over (F4 of the review of #125).
    ///
    /// The blocks the cut holds as discarded (M4.2) are taken out of
    /// those to read and named as runs of their own
    /// ([`Slice::discards`]); each counts in `limit` as a block read
    /// would.
    pub fn slice_from(&self, number: u64, from: u64, limit: usize) -> Option<Slice> {
        let cut = self.hold(number)?;
        if !self.hole_reader(&cut) {
            let (blocks, next) = self.map_from(number, from, limit)?;
            let mut slice = Slice {
                next,
                ..Slice::default()
            };
            for block in blocks {
                if !self.take_discarded(&cut, block, &mut slice) {
                    slice.blocks.push(block);
                }
            }
            return Some(slice);
        }
        let maps: Vec<usize> = std::iter::once(cut.parts.first)
            .chain(cut.parts.also)
            .collect();
        let limit = limit.max(1);
        let mut block = from.min(self.blocks);
        let mut slice = Slice::default();
        // The blocks of `slice.discards`: a slice is one turn of the
        // queue's thread, whatever the range discarded.
        let mut discarded = 0;
        while block < self.blocks
            && slice.blocks.len() + discarded < limit
            && slice.zeroes.len() < SLICE_ZERO_RUNS
        {
            if self.take_discarded(&cut, block, &mut slice) {
                // Not under the defect, which leaves them uncounted.
                if !self.more.has(MoreMutants::SLICE_DISCARDS_UNCOUNTED) {
                    discarded += 1;
                }
                block += 1;
                continue;
            }
            if !self.hole_of(&cut.cut, block) || self.in_parts(cut.parts, block) {
                slice.blocks.push(block);
                block += 1;
                continue;
            }
            let end = self.zero_run_end(&maps, block);
            slice.zeroes.push((block, end - block));
            block = end;
        }
        slice.next = (block < self.blocks).then_some(block);
        Some(slice)
    }

    /// Whether `held` reads holes as zeros: a block of a hole chunk may
    /// be one it reads so.
    fn hole_reader(&self, held: &Held) -> bool {
        held.cut.lo == 0 && self.counts_every_block(&held.cut) && self.holes() == Holes::Held
    }

    /// The blocks in held cut `number`'s map, in order.
    pub fn map(&self, number: u64) -> Vec<u64> {
        let Some(cut) = self.hold(number) else {
            return Vec::new();
        };
        if self.counts_every_block(&cut.cut) {
            return (0..self.blocks).collect();
        }
        let maps: Vec<usize> = std::iter::once(cut.parts.first)
            .chain(cut.parts.also)
            .collect();
        self.maps.blocks(&self.region, &maps)
    }
}

mod discard;
pub mod maps;
pub mod planted;
