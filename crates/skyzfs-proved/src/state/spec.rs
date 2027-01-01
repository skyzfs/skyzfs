//! What the cut state does: the specification, apart from its proofs
//! (`proof.rs`) and from the code (`state.rs`).
//!
//! **It is of these things**: where everything lies in the region,
//! what a begin leaves there, which region a start takes up, which records
//! are freed, what a part of a change does, what happens to the held
//! cuts, which cuts a change gives up, what a start repairs, the
//! imports' note, what a held cut reads, what a discard notes, and what a
//! promotion does. One rule of the region that binds them follows
//! (`docs/fip-0001-stage2-model.md`, "the note"; `TRUSTED.md` has what is
//! assumed until then). The rules P1 to P70 are those of the note's §3.1.
//!
//! # How to read it
//!
//! - **The layout** (P1, P37, P48): `words_needed` and the `*_at` say where
//!   the parts lie, `Maps` (stage 1) where the maps do, and `phase_of`,
//!   `parts_of` and their like what a packed word says. That no part lies
//!   over another is `parts_lie_apart` in `proof.rs`.
//! - **A begin** (P3, P42, P44, P46, P47, P50, P51, P63, P65, P69):
//!   [`Given`] is what it is given. `beginning` is what a death may find
//!   between two of its stores, and `begun` every word that it leaves.
//! - **A start** (P4, P5, P47): `refusal` is the answer of the check for any
//!   words at all, and `renamed` what may lie there while the token of the
//!   start is stored.
//! - **The records that no cut needs** (P9, P10, P56): `indexed` is what the
//!   state has in memory of the records, and `freeing` what may lie in the
//!   region while they are freed.
//! - **A part of a change** (P6 to P12, P45, P48, P57): `changing` is what may
//!   lie in the region and in the two files between any two of its steps,
//!   and `went_on` what it leaves; `crowded` is when it does nothing,
//!   since a cut has to go first. The blocks that get a copy, and what a
//!   record says, are the model's own words (`planned`, `wanted`,
//!   `recording` in [`crate::cuts::model`]). `a_change_keeps_the_rule` in
//!   `proof.rs`: each step keeps the rule of the theorem.
//! - **What happens to the held cuts** (P16 to P23, P52 to P56, P59):
//!   `after_freeze`, `after_flushed`, `after_failed` and `after_release` are
//!   what the model's operations leave ([`crate::cuts::model`]), and
//!   `went_from` what they leave alone. `keeps` is what may lie in the region
//!   between two of their stores, and from the store that makes a cut on it
//!   is `frozen`. `rests` is what there is between two operations, and
//!   `nothing_left` (P54, P56, P63) is a part of it.
//! - **The pool's states beside the cuts** (P29): `doubling` is what may lie
//!   there while the mark or the newest cut's state is replaced.
//! - **A cut is given up** (P13, P24, P27, P40): `after_abandon` is what the
//!   model's step leaves, and `abandoning` what may lie in the region
//!   between two stores. A start counts the cut exactly if it is gone
//!   (`abandoned_in`). `started_over` is after every cut went (P25, P26, P49).
//! - **A change, cut by cut** (P11, P13, P14, P45): `Turn::goes_to` says each
//!   step that a change may take, which cut goes in it and why, and `leads`
//!   that there is no other.
//! - **A start's repair** (P5, P27, P28, P40, P52 to P54, P56, P63): `found`
//!   is what a start finds, `starting` what may lie in the region between two
//!   of its stores, and `taken_up` what it leaves.
//! - **The imports' note**: `noted`.
//! - **A read** (P30, P32, P64): [`CutState::read`] gives an answer that the
//!   theorem allows (`answers` in [`crate::cuts::spec`]), of the state as it
//!   `looks`: the region, the kind of volume, and the discards in memory.
//!   `a_read_is_right` in `proof.rs`: between two operations it is right.
//! - **The lists of a cut** (P31, P43, P60, P61, P65): `lists` and
//!   `lists_first` say what a list has, `slices` what a slice says of each
//!   block, and `is_slice` how far one goes. `proof.rs` has the rules in
//!   their own words: a slice says of a block what a read answers
//!   (`a_slice_says_what_a_read_answers`), and whether zeros, or "as
//!   before", is right for a block does not depend on the turn, while the
//!   cut's entry, its instant, the base and whether it is whole are as they
//!   were. That they are is assumed and not proved
//!   (`slices_of_two_turns_are_of_one_cut`).
//! - **What changed after a cut** (P33, P62): `changed_since`, by words
//!   (`lists_words`). A block that no word names holds what it held at the
//!   cut's instant (`a_word_not_named_did_not_change`).
//! - **The figures** (P40, P48, P65): `figures_of`.
//! - **A discard** (P34 to P36, P51, P64): `noted_more` is what it notes,
//!   `forgot` what a write takes back of it, and `forgot_all` is after
//!   [`CutState::clear_discards`]. What becomes of the discards when a map
//!   goes to another cut or is let go is in the model's operations, which
//!   the held cuts and the changes above are held to: `stands` says that the
//!   plane in memory is the discards of the theorem's state. The rules in
//!   their own words are in `proof.rs`: `a_discard_is_of_the_open_map` and
//!   `what_is_noted_was_free`.
//! - **A promotion** (P66 to P70): `waits_for` is which cut it waits for,
//!   `filled` what the filling of the open map leaves, with `filling` for
//!   between two stores, and `said` what the word that vouches is after it.
//!   `a_fill_keeps_the_rule` and `the_kind_may_change` in `proof.rs`: the
//!   theorem's rule holds after a fill, and of the state read as a
//!   `complete` volume's, where the caller did what A17 asks.
//! - **`region_of`** reads the words as the region of the theorem of the
//!   held cuts ([`crate::cuts::spec`]). A begin leaves one that the theorem
//!   may begin with: `begun_as_the_theorem_asks` in `proof.rs`.

use super::*;
#[cfg(verus_keep_ghost)]
use crate::{
    cuts::{
        model::{self, done, Fate, World},
        proof::how_many,
        spec::{self as theorem, Content, Files},
    },
    intent::spec::tally,
    maps::spec::{bit, words_of as map_words},
};

verus! {

// ---- the layout ----

/// More blocks than a volume has, and more records than a region has room
/// for (A12 of the note). A size in bytes has 64 bits, so one that is
/// divided by the size of a block is far below.
pub const MOST: u64 = 0x100_0000_0000_0000;

/// Where record `i` lies: after the maps, two words each. Record
/// `records` is where the hole set begins.
pub open spec fn record_at(blocks: int, i: int) -> int {
    at::HEADER + map_words(blocks) + i * 2
}

/// Where the words of held cut `entry` lie.
pub open(super) spec fn cut_at(entry: int) -> int {
    at::CUTS + entry * CUT_WORDS
}

/// The chunks of the hole set: 16 blocks each, the last one may be
/// shorter.
pub open spec fn chunks_of(blocks: int) -> int {
    (blocks + 15) / 16
}

/// The words that have a bit for each.
pub open spec fn set_words_of(blocks: int) -> int {
    (chunks_of(blocks) + 63) / 64
}

/// Where the imports' note begins: after the hole set, two words and its
/// bits.
pub open spec fn note_at(blocks: int, records: int) -> int {
    record_at(blocks, records) + 2 + set_words_of(blocks)
}

/// P37: the words that a state needs. One of version 2 ends with the
/// records, one of version 3 with the hole set, and one of version 4 has
/// the three words of the note too.
pub open spec fn words_needed(version: int, blocks: int, records: int) -> int {
    if version >= 4 { note_at(blocks, records) + 3 } else if version >= 3 { note_at(blocks, records) } else { record_at(blocks, records) }
}

/// P48: room for a record for each whole block of the bound, and for one
/// at least.
pub open spec fn room_for(bound: int) -> int {
    if bound < 4096 { 1 } else { bound / 4096 }
}

/// The maps of a state, as stage 1 has them.
pub open(crate) spec fn maps_of(blocks: int) -> crate::maps::Maps {
    let bits = (blocks + 63) / 64;
    crate::maps::Maps { base: at::HEADER, summary: ((bits + 63) / 64) as usize, bits: bits as usize, blocks: blocks as u64 }
}

// ---- what a packed word says ----

/// The eight bytes from `at` on, the first the lowest.
pub open spec fn le_word(bytes: Seq<u8>, at: int) -> u64 {
    bytes[at] as u64 | (bytes[at + 1] as u64) << 8 | (bytes[at + 2] as u64) << 16 | (bytes[at + 3] as u64) << 24
        | (bytes[at + 4] as u64) << 32 | (bytes[at + 5] as u64) << 40 | (bytes[at + 6] as u64) << 48
        | (bytes[at + 7] as u64) << 56
}

/// Word `i` of sixteen bytes.
pub open spec fn id_word(id: Seq<u8>, i: int) -> u64 {
    le_word(id, 8 * i)
}

/// The count of cuts, in the word that also names the open map.
pub open spec fn count_of(word: u64) -> u64 {
    word & 0xff_ffff_ffff_ffff
}

/// The open map's number, in the same word.
pub open spec fn open_of(word: u64) -> u64 {
    word >> 56
}

/// A held cut's `lo`, in its map word.
pub open spec fn lo_of(word: u64) -> u64 {
    word >> 16
}

/// The parts of a map, in its map word: one, and the one it is taking.
pub(crate) open(super) spec fn parts_of(word: u64) -> Parts {
    Parts {
        first: (word & 0xff) as usize,
        also: if (word >> 8) & 0xff != 0xff { Some(((word >> 8) & 0xff) as usize) } else { None },
    }
}

impl Parts {
    /// The second part as the word has it: 0xff where there is none.
    pub open(super) spec fn second(self) -> u64 {
        match self.also { Some(also) => also as u64, None => 0xff }
    }

    /// What a map word can say.
    pub open(super) spec fn are_maps(self) -> bool {
        self.first <= 0xff && (self.also matches Some(also) ==> also < 0xff)
    }
}

pub open spec fn phase_of(code: u64) -> Phase {
    if code == 1 { Phase::Waiting } else if code == 2 { Phase::Uploading } else { Phase::Flushing }
}

pub open spec fn holes_of(code: u64) -> Holes {
    if code == 1 { Holes::Held } else if code == 2 { Holes::Dropped } else { Holes::None }
}

// ---- the hole set ----

pub open spec fn has_bit(bits: Seq<u64>, c: int) -> bool {
    bit(bits[c / 64], c % 64)
}

/// P63: `hole` holds all of chunk `c` that lies in the volume.
pub open spec fn hole_chunk(blocks: int, hole: (u64, u64), c: int) -> bool {
    &&& 0 <= c < chunks_of(blocks)
    &&& hole.0 <= 16 * c
    &&& (if 16 * c + 16 < blocks { 16 * c + 16 } else { blocks }) <= hole.0 + hole.1
}

/// P63: one of the ranges does. Two that hold a chunk only together do
/// not name it.
pub open spec fn is_hole(blocks: int, holes: Seq<(u64, u64)>, c: int) -> bool {
    exists|j: int| 0 <= j < holes.len() && hole_chunk(blocks, #[trigger] holes[j], c)
}

/// The bits name those chunks and no other.
pub open spec fn names_holes(bits: Seq<u64>, blocks: int, holes: Seq<(u64, u64)>) -> bool {
    forall|c: int| 0 <= c < 64 * bits.len() ==> #[trigger] has_bit(bits, c) == is_hole(blocks, holes, c)
}

// ---- a begin ----

/// What a begin is given, with the version that the region has room for.
pub ghost struct Given {
    pub version: int,
    pub blocks: int,
    pub records: int,
    pub owner: Owner,
    /// The blocks that count as changed, as `(first, count)`: those that an
    /// intent map names, or those present. None: nothing is known.
    pub changed: Option<Seq<(u64, u64)>>,
    pub holes: Option<Seq<(u64, u64)>>,
    /// Whether the volume is a `cache` one with nothing known of its base:
    /// `changed` is what is present, and the whole volume counts as changed.
    pub present: bool,
}

/// A begin in a region of `len` words. P44: a region too short for the
/// note gets a state of version 3, and one too short for the hole set one
/// of version 2.
pub open spec fn given(len: nat, size: u64, bound: u64, owner: Owner, changed: Option<&[(u64, u64)]>,
    holes: Option<&[(u64, u64)]>, present: bool) -> Given {
    let (blocks, records) = (size as int / 4096, room_for(bound as int));
    Given {
        version: if len >= words_needed(4, blocks, records) { 4 } else if len >= words_needed(3, blocks, records) { 3 } else { 2 },
        blocks,
        records,
        owner,
        changed: match changed { Some(ranges) => Some(ranges@), None => None },
        holes: match holes { Some(ranges) => Some(ranges@), None => None },
        present,
    }
}

/// Whether one of the ranges has block `b` of the volume.
pub open spec fn in_ranges(blocks: int, ranges: Seq<(u64, u64)>, b: int) -> bool {
    b < blocks && exists|j: int| 0 <= j < ranges.len() && (#[trigger] ranges[j]).0 <= b < ranges[j].0 + ranges[j].1
}

impl Given {
    /// P49, P51: whether the first epoch is the one in which the whole
    /// volume changed.
    pub open spec fn whole(self) -> bool {
        self.changed is None || self.present
    }

    /// P63: a hole set, exactly if nothing is known, holes are given and
    /// there is room.
    pub open spec fn has_set(self) -> bool {
        self.changed is None && self.holes is Some && self.version >= 3
    }

    /// The ranges that the open map gets.
    pub open spec fn ranges(self) -> Seq<(u64, u64)> {
        match self.changed { Some(ranges) => ranges, None => Seq::empty() }
    }

    /// Word `k` of the header. P42: the start token is the state's name too.
    /// What is not named here is 0: no cut, no mark, nothing abandoned.
    pub open(super) spec fn header(self, k: int) -> u64 {
        if k == at::MAGIC { MAGIC }
        else if k == at::VERSION { self.version as u64 }
        else if k == at::BLOCKS { self.blocks as u64 }
        else if k == at::RECORDS { self.records as u64 }
        else if at::BOOT <= k < at::BOOT + 2 { id_word(self.owner.boot@, k - at::BOOT) }
        else if at::IDENTITY <= k < at::IDENTITY + 2 { id_word(self.owner.volume@, k - at::IDENTITY) }
        else if at::START <= k < at::START + 2 { id_word(self.owner.start@, k - at::START) }
        else if at::STATE_ID <= k < at::STATE_ID + 2 { id_word(self.owner.start@, k - at::STATE_ID) }
        else if k == at::OPEN_ALSO { NO_MAP }
        else if k == at::WHOLE && self.whole() { 1 }
        else { 0 }
    }
}

/// P50: map 0 has exactly the blocks of the ranges that lie in the volume,
/// and its summary names the words that are not zero.
pub open(crate) spec fn opens_with(v: Seq<u64>, blocks: int, ranges: Seq<(u64, u64)>) -> bool {
    let maps = maps_of(blocks);
    &&& forall|b: int| 0 <= b < 64 * maps.bits ==> #[trigger] maps.has(v, 0, b) == in_ranges(blocks, ranges, b)
    &&& forall|i: int| 0 <= i < 64 * maps.summary ==>
        #[trigger] maps.names(v, 0, i) == (i < maps.bits && maps.word_of(v, 0, i) != 0)
}

/// The hole set at word `base`: it holds, and has its bits and their
/// number (P65).
pub open spec fn sets_holes(v: Seq<u64>, base: int, blocks: int, holes: Seq<(u64, u64)>) -> bool {
    &&& holes_of(v[base]) == Holes::Held
    &&& v[base + 1] == tally(ISet::new(|c: int| is_hole(blocks, holes, c)), 0, chunks_of(blocks))
    &&& names_holes(v.subrange(base + 2, base + 2 + set_words_of(blocks)), blocks, holes)
}

/// **What a begin leaves**, every word of the region: the header, the open
/// map (map 0) and the hole set as given, and zeros everywhere else. So no
/// other map has a block and every slot is free (P50), where there is no
/// hole set its first word vouches for nothing (P69), and the words of the
/// imports' note are zeros, which is no note. Nothing of a state that lay
/// there before is left.
pub open(crate) spec fn begun(v: Seq<u64>, g: Given) -> bool {
    let set = record_at(g.blocks, g.records);
    &&& words_needed(g.version, g.blocks, g.records) <= v.len()
    &&& forall|k: int| 0 <= k < at::HEADER ==> #[trigger] v[k] == g.header(k)
    &&& opens_with(v, g.blocks, g.ranges())
    &&& forall|k: int| at::HEADER + maps_of(g.blocks).stride() <= k < v.len()
        && !(g.has_set() && set <= k < set + 2 + set_words_of(g.blocks)) ==> #[trigger] v[k] == 0
    &&& g.has_set() ==> sets_holes(v, set, g.blocks, g.holes->0)
}

/// Words that no start takes for a state: they have no magic.
pub open spec fn no_state(len: nat, v: Seq<u64>) -> bool {
    v.len() == len && v[at::MAGIC as int] == 0
}

/// **Between two stores of a begin** (P3, P46): no state, or the new one,
/// whole. The first store takes away the magic of a state that lay there,
/// and only the last puts one there.
pub open(crate) spec fn beginning(len: nat, v: Seq<u64>, g: Given) -> bool {
    no_state(len, v) || (v.len() == len && begun(v, g))
}

// ---- a start ----

/// Two words of the region are these sixteen bytes, all of them (P47).
pub open spec fn holds_id(v: Seq<u64>, at: int, id: Seq<u8>) -> bool {
    v[at] == id_word(id, 0) && v[at + 1] == id_word(id, 1)
}

/// **P4: why a start does not take these words up**, for any words at all;
/// none if it does. The first reason that holds is the one that is given.
pub(crate) open(super) spec fn refusal(v: Seq<u64>, size: u64, owner: Owner) -> Option<Refused> {
    let (version, blocks, records) = (v[at::VERSION as int], v[at::BLOCKS as int], v[at::RECORDS as int]);
    let made = count_of(v[at::COUNT as int]);
    if v.len() < at::HEADER || v[at::MAGIC as int] != MAGIC { Some(Refused::Empty) }
    else if !(2 <= version <= 4) { Some(Refused::Version(version)) }
    else if blocks != size as int / 4096 { Some(Refused::Blocks(blocks)) }
    else if v.len() < words_needed(version as int, blocks as int, records as int) { Some(Refused::Short(records)) }
    else if !holds_id(v, at::IDENTITY as int, owner.volume@) { Some(Refused::Identity) }
    else if !holds_id(v, at::BOOT as int, owner.boot@) { Some(Refused::Boot) }
    else if !holds_id(v, at::START as int, owner.start@) { Some(Refused::Start) }
    else if made > 0x8000_0000 { Some(Refused::Count(made)) }
    else { None }
}

/// P5: between two stores of the new start token, and after them. Each of
/// its words is the old one or the new one, and nothing else changes.
pub open spec fn renamed(v0: Seq<u64>, v: Seq<u64>, start: Seq<u8>) -> bool {
    &&& v.len() == v0.len()
    &&& forall|k: int| 0 <= k < v.len() ==> #[trigger] v[k] == v0[k]
        || (at::START <= k < at::START + 2 && v[k] == id_word(start, k - at::START))
}

// ---- the state in memory ----

impl<R: Region> CutState<R> {
    /// The words of its region.
    pub open(super) spec fn words(&self) -> Seq<u64> {
        self.region.view()
    }

    /// The region it is over.
    pub open(super) spec fn over_region(&self) -> R {
        self.region
    }

    /// Whether it is told that the volume is a `cache` one (P51).
    pub open(super) spec fn is_cache(&self) -> bool {
        self.present_only
    }

    /// Where the parts lie is as the layout has it, and they end inside the
    /// region.
    pub open(super) spec fn laid_out(&self) -> bool {
        &&& usize::BITS == 64 && self.blocks < MOST
        &&& self.maps.inner().made(at::HEADER as int, self.blocks as int)
        &&& self.dmaps.inner().made(0, self.blocks as int)
        &&& self.records_base == record_at(self.blocks as int, 0)
        &&& self.holes_base matches Some(base) ==> base == record_at(self.blocks as int, self.capacity as int)
        &&& self.note_base matches Some(base) ==> self.holes_base is Some && base == note_at(self.blocks as int, self.capacity as int)
        &&& words_needed(if self.note_base is Some { 4 } else if self.holes_base is Some { 3 } else { 2 }, self.blocks as int, self.capacity as int)
            <= vstd::math::min(self.words().len() as int, usize::MAX as int)
    }

    /// What a begin gives back, for a region that it was given: the words
    /// that `g` asks for in it, and in memory a state with nothing in it.
    pub open(super) spec fn begins(&self, region: R, g: Given, bound: u64) -> bool {
        &&& self.words().len() == region.view().len() && begun(self.words(), g)
        &&& self.over_region().rule() == region.rule() && self.over_region().rest() == region.rest()
        &&& self.as_new(g.version, g.blocks, g.records, bound)
    }

    /// In memory it is as new: every slot is free, the lowest first to be
    /// taken; no block has a record; no discard is noted.
    pub open(super) spec fn as_new(&self, version: int, blocks: int, records: int, bound: u64) -> bool {
        &&& self.laid_out()
        &&& self.blocks == blocks && self.capacity == records && self.bound == bound
        &&& self.holes_base is Some == (version >= 3) && self.note_base is Some == (version >= 4)
        &&& self.free_records@ == Seq::new(records as nat, |i: int| (records - 1 - i) as usize)
        &&& self.by_block.wf() && self.by_block@ == Seq::new(records as nat, |i: int| None::<u64>)
        &&& self.discards is None && self.replaced == 0
    }
}

// ---- the words, as the theorem of the held cuts has them ----

/// The cut in entry `i` of the header.
pub open(super) spec fn cut_of(v: Seq<u64>, i: int) -> theorem::Cut {
    let base = cut_at(i);
    theorem::Cut {
        number: v[base] as nat,
        lo: lo_of(v[base + 1]) as nat,
        first: parts_of(v[base + 1]).first as int,
        also: match parts_of(v[base + 1]).also { Some(also) => Some(also as int), None => None },
        phase: match phase_of(v[base + 2]) {
            Phase::Flushing => theorem::Phase::Flushing,
            Phase::Waiting => theorem::Phase::Waiting,
            Phase::Uploading => theorem::Phase::Uploading,
        },
    }
}

/// The record in slot `i`. Its two epochs have 32 bits each.
pub open spec fn record_of(v: Seq<u64>, blocks: int, i: int) -> theorem::Record {
    let base = record_at(blocks, i);
    theorem::Record {
        block: if v[base] == 0 { None } else { Some(v[base] - 1) },
        lo: (v[base + 1] & 0xffff_ffff) as nat,
        hi: (v[base + 1] >> 32) as nat,
    }
}

/// **The region that the theorem speaks of**, from the words of one with
/// this version, for this many blocks and records.
pub open(super) spec fn region_of(v: Seq<u64>, version: int, blocks: int, records: int) -> theorem::Region {
    let (maps, set) = (maps_of(blocks), record_at(blocks, records));
    theorem::Region {
        count: count_of(v[at::COUNT as int]) as nat,
        open: open_of(v[at::COUNT as int]) as int,
        also: if v[at::OPEN_ALSO as int] == NO_MAP { None } else { Some(v[at::OPEN_ALSO as int] as int) },
        open_lo: v[at::OPEN_LO as int] as nat,
        whole: v[at::WHOLE as int] as nat,
        cuts: Seq::new(3, |i: int| cut_of(v, i)),
        maps: Seq::new(4, |m: int| ISet::new(|b: int| 0 <= b < blocks && maps.has(v, m, b))),
        records: Seq::new(records as nat, |i: int| record_of(v, blocks, i)),
        holes: if version < 3 { theorem::Holes::None } else {
            match holes_of(v[set]) {
                Holes::None => theorem::Holes::None,
                Holes::Held => theorem::Holes::Held(ISet::new(|b: int| 0 <= b < blocks
                    && has_bit(v.subrange(set + 2, set + 2 + set_words_of(blocks)), b / 16))),
                Holes::Dropped => theorem::Holes::Dropped,
            }
        },
    }
}

// ---- the state in memory, once it was made from the region ----

impl<R: Region> CutState<R> {
    /// The theorem's region in words `v`, for the shape that this state has.
    pub open(super) spec fn region_in(&self, v: Seq<u64>) -> theorem::Region {
        let version: int = if self.note_base is Some { 4 } else if self.holes_base is Some { 3 } else { 2 };
        region_of(v, version, self.blocks as int, self.capacity as int)
    }

    /// The theorem's state with that region, for what looks at the region
    /// alone and at whether the volume is a `cache` one: `needed`, `wanted`,
    /// `planned`, `freeing`, `recording`. The rest of it is not looked at.
    pub open(super) spec fn seen(&self, v: Seq<u64>) -> theorem::State {
        theorem::State {
            cache: self.is_cache(),
            region: self.region_in(v),
            files: arbitrary(),
            discards: Seq::empty(),
            past: arbitrary(),
        }
    }

    /// **The index and the free slots are as the region has the records**
    /// (P10): the index has the block of each record and no other, and the
    /// free slots are those without one, each once.
    pub open(super) spec fn indexed(&self) -> bool {
        &&& self.by_block.wf() && self.by_block@.len() == self.capacity
        &&& forall|i: int| 0 <= i < self.capacity ==> (#[trigger] self.by_block@[i] is None
            <==> self.words()[record_at(self.blocks as int, i)] == 0)
        &&& forall|i: int| 0 <= i < self.capacity ==> (#[trigger] self.by_block@[i] matches Some(block)
            ==> self.words()[record_at(self.blocks as int, i)] == block + 1)
        &&& are_free(self.by_block@, self.free_records@)
    }

    /// The cut state can go by what it has: the layout, the index, and in
    /// the region the shape of the theorem's rule. The count leaves the
    /// next epoch in the 32 bits that a record has for it (P9).
    pub open(super) spec fn ready(&self) -> bool {
        &&& self.laid_out() && self.maps.inner().wf() && self.indexed()
        &&& self.region_in(self.words()).shape()
        &&& self.region_in(self.words()).count < 0xffff_ffff
    }

    /// Nothing changed in memory but the index and the free slots.
    pub open(super) spec fn as_it_was(&self, before: &Self) -> bool {
        &&& self.blocks == before.blocks && self.maps == before.maps && self.dmaps == before.dmaps
        &&& self.records_base == before.records_base && self.capacity == before.capacity
        &&& self.holes_base == before.holes_base && self.note_base == before.note_base && self.bound == before.bound
        &&& self.present_only == before.present_only && self.replaced == before.replaced
        &&& self.discards == before.discards && self.mutants == before.mutants && self.more == before.more
    }

    /// `before`, told that its volume is a `cache` one, or that it is not.
    pub open(super) spec fn is_held_as(&self, before: &Self, present_only: bool) -> bool {
        *self == (CutState { present_only, ..*before })
    }

    /// The region is held to what it was, and the files are as they were.
    pub open(super) spec fn beside_same(&self, before: &Self) -> bool {
        self.over_region().rule() == before.over_region().rule() && self.over_region().rest() == before.over_region().rest()
    }

    /// Between `v0` and `v` only words of the maps and of the records may
    /// differ, and no map's summary has lost a word that has blocks.
    pub open(super) spec fn framed(&self, v0: Seq<u64>, v: Seq<u64>) -> bool {
        &&& v.len() == v0.len()
        &&& forall|k: int| 0 <= k < v.len() && !(at::HEADER <= k < record_at(self.blocks as int, self.capacity as int))
            ==> #[trigger] v[k] == v0[k]
        &&& forall|m: int| 0 <= m < MAPS ==> #[trigger] self.maps.inner().keeps_noted(v0, v, m)
    }
}

/// `free` has every slot without a record, once.
pub open spec fn are_free(records: Seq<Option<u64>>, free: Seq<usize>) -> bool {
    &&& free.no_duplicates()
    &&& forall|j: int| 0 <= j < free.len() ==> #[trigger] free[j] < records.len() && records[free[j] as int] is None
    &&& forall|i: int| 0 <= i < records.len() && #[trigger] records[i] is None ==> free.contains(i as usize)
}

// ---- the held cuts, as a list ----

impl Held {
    /// It is the held cut in its entry of `r`.
    pub open(super) spec fn is_cut(self, r: theorem::Region) -> bool {
        let cut = r.cuts[self.entry as int];
        &&& r.held(self.entry as int) && self.number == cut.number && self.lo == cut.lo
        &&& self.parts.first == cut.first
        &&& cut.also == match self.parts.also { Some(also) => Some(also as int), None => None }
        &&& match self.phase {
            Phase::Flushing => cut.phase is Flushing,
            Phase::Waiting => cut.phase is Waiting,
            Phase::Uploading => cut.phase is Uploading,
        }
    }
}

/// `held` is every held cut of `r`, once, the oldest first.
pub(super) open(super) spec fn lists_cuts(held: Seq<Held>, r: theorem::Region) -> bool {
    &&& forall|j: int| 0 <= j < held.len() ==> (#[trigger] held[j]).is_cut(r)
    &&& forall|i: int, j: int| 0 <= i < j < held.len() ==>
        (#[trigger] held[i]).number <= (#[trigger] held[j]).number && held[i].entry != held[j].entry
    &&& forall|e: int| #[trigger] r.held(e) ==> exists|j: int| 0 <= j < held.len() && (#[trigger] held[j]).entry == e
}

// ---- the records that no cut needs ----

impl<R: Region> CutState<R> {
    /// **Between two stores of a pass that frees records** (P56), and after
    /// it: some of those that no held cut needs are gone, `reached` says
    /// which, and nothing else changed ([`theorem::State::needed`],
    /// `freeing`).
    pub open(super) spec fn freeing(&self, v0: Seq<u64>, v: Seq<u64>, reached: spec_fn(int) -> nat) -> bool {
        self.framed(v0, v) && self.region_in(v) == self.seen(v0).freeing(self.is_cache(), reached)
    }
}

// ---- a part of a change ----

/// The blocks of `from..to` that are not in the open map.
pub open spec fn unset(r: theorem::Region, from: int, to: int) -> ISet<int> {
    ISet::new(|b: int| from <= b < to && !r.in_open(b))
}

/// Block `b` was present, and `content` is what the image held of it (a
/// block that the image's map does not name was written since: nothing is
/// claimed of it).
pub open spec fn is_of_image(files: Files, b: int, content: Content) -> bool {
    files.present.contains(b) && (files.image.dom().contains(b) ==> content == files.image[b])
}

/// No slot but those from `first` on, `count` of them, may hold something
/// else than it did.
pub open spec fn elsewhere_same(copies: spec_fn(int) -> Content, now: spec_fn(int) -> Content, first: int, count: int) -> bool {
    forall|k: int| !(first <= k < first + count) ==> #[trigger] now(k) == copies(k)
}

/// A call that a change made of the two files: a read of the image from
/// block `first` on, or a write of the copies file from slot `first` on.
pub ghost struct Call {
    pub write: bool,
    pub first: int,
    pub count: int,
    pub ok: bool,
}

/// The calls of `now` that came after those of `before`.
pub open spec fn more(before: Seq<Call>, now: Seq<Call>) -> Seq<Call> {
    now.skip(before.len() as int)
}

/// `blocks` get their slots in the order of the blocks (P58).
pub open spec fn in_order(blocks: ISet<int>, slot: spec_fn(int) -> int) -> bool {
    forall|b: int, c: int| #[trigger] blocks.contains(b) && #[trigger] blocks.contains(c) && b < c ==> slot(b) < slot(c)
}

/// The `count` blocks from `first` on are **a run, and all of it** (P58):
/// they are of `blocks`, next to each other in block and in slot, and
/// neither the block before them nor the one after them could be added.
pub open spec fn is_whole_run(blocks: ISet<int>, slot: spec_fn(int) -> int, first: int, count: int) -> bool {
    &&& count >= 1
    &&& forall|b: int| first <= b < first + count ==> #[trigger] blocks.contains(b) && slot(b) == slot(first) + (b - first)
    &&& !(blocks.contains(first - 1) && slot(first - 1) + 1 == slot(first))
    &&& !(blocks.contains(first + count) && slot(first + count) == slot(first) + count)
}

/// The calls `2 * i` and `2 * i + 1` are **the copy of a run**: the read of
/// all of it and then the write of it, and both went well. It is a later run
/// than the one before, and lies below `upto`.
pub open spec fn is_copy(blocks: ISet<int>, slot: spec_fn(int) -> int, calls: Seq<Call>, i: int, upto: int) -> bool {
    let (first, count) = (calls[2 * i].first, calls[2 * i].count);
    &&& is_whole_run(blocks, slot, first, count) && first + count <= upto
    &&& calls[2 * i] == (Call { write: false, first, count, ok: true })
    &&& calls[2 * i + 1] == (Call { write: true, first: slot(first), count, ok: true })
    &&& i > 0 ==> calls[2 * i - 2].first < first
}

/// Block `b` is in the run that call `2 * i` read.
pub open spec fn is_in_copy(calls: Seq<Call>, i: int, b: int) -> bool {
    0 <= 2 * i < calls.len() && calls[2 * i].first <= b < calls[2 * i].first + calls[2 * i].count
}

/// Block `b` is in one of the runs that the calls copied.
pub open spec fn is_copied(calls: Seq<Call>, b: int) -> bool {
    exists|i: int| #[trigger] is_in_copy(calls, i, b)
}

/// **The calls copied the blocks below `upto`, and did nothing else** (P38,
/// P58): they are the copies of runs, each run lies below `upto`, and each
/// of those blocks is in one. It is in no other, since a run is all of it
/// and each is a later one.
pub open spec fn copied_up_to(blocks: ISet<int>, slot: spec_fn(int) -> int, calls: Seq<Call>, upto: int) -> bool {
    &&& calls.len() % 2 == 0
    &&& forall|i: int| 0 <= 2 * i < calls.len() ==> #[trigger] is_copy(blocks, slot, calls, i, upto)
    &&& forall|b: int| #[trigger] blocks.contains(b) && b < upto ==> is_copied(calls, b)
}

/// **The copy of `block` could not be made** (P13, P45). The calls copied
/// the blocks below it, and then one of three: its slot is past the reach
/// of the copies file, whose slots have 32 bits, and there was no other
/// call; or the read of the run that begins with it failed; or that read
/// went well, and the write failed. That is the last call.
pub open spec fn stopped_at(blocks: ISet<int>, slot: spec_fn(int) -> int, calls: Seq<Call>, block: int) -> bool {
    let (n, last) = (calls.len() as int, calls.last());
    ||| slot(block) > u32::MAX && copied_up_to(blocks, slot, calls, block)
    ||| {
        &&& n >= 1 && last == (Call { write: false, first: block, count: last.count, ok: false })
        &&& is_whole_run(blocks, slot, block, last.count) && copied_up_to(blocks, slot, calls.take(n - 1), block)
    }
    ||| {
        &&& n >= 2 && last == (Call { write: true, first: slot(block), count: last.count, ok: false })
        &&& calls[n - 2] == (Call { write: false, first: block, count: last.count, ok: true })
        &&& is_whole_run(blocks, slot, block, last.count) && copied_up_to(blocks, slot, calls.take(n - 2), block)
    }
}

impl<R: Region> CutState<R> {
    /// **Between two stores of the bits of `from..to`** (P57), and after
    /// them: some of those blocks that the open map does not have are in its
    /// first part, `reached` says which, and nothing else changed.
    pub open(super) spec fn setting(&self, v0: Seq<u64>, v: Seq<u64>, from: int, to: int, reached: spec_fn(int) -> nat) -> bool {
        let r = self.region_in(v0);
        self.framed(v0, v) && self.region_in(v) == r.setting(unset(r, from, to), reached)
    }

    /// The copies of the blocks below `fail` are made: each block was
    /// present, and its slot holds, whole, what the image held (P7).
    pub open(super) spec fn copies_made(&self, v0: Seq<u64>, from: int, to: int, fail: int, slot: spec_fn(int) -> int, f: Files) -> bool {
        forall|b: int| #[trigger] self.seen(v0).planned(from, to, b) && b < fail ==> is_of_image(f, b, (f.copies)(slot(b)))
    }

    /// **Between two steps of a part of a change, of blocks `from..to`**,
    /// where it began with words `v0` and files `f0`; and after the last of
    /// them. The model has the same steps (`World::part`), and the blocks
    /// that get a copy and what a record says are the model's:
    /// [`theorem::State::planned`], `wanted`, `recording`. Each such block
    /// has a slot of its own that no record names. In this order,
    ///
    /// 1. while the copies are made no word changes, and only those slots
    ///    may hold something else, whole or torn (P6, P10);
    /// 2. once the copies below `fail` are whole they are recorded, the
    ///    epochs of each before its block, and no other is (P7, P8, P9,
    ///    P12);
    /// 3. once all of those are recorded, the bits of the blocks below
    ///    `fail` are set (P7, P57).
    ///
    /// The files change only in those slots. `fail` is `to`, or the block
    /// whose copy could not be made.
    pub open(super) spec fn changing(&self, v0: Seq<u64>, f0: Files, from: int, to: int, v: Seq<u64>, f: Files,
        fail: int, slot: spec_fn(int) -> int, reached: spec_fn(int) -> nat) -> bool
    {
        let s = self.seen(v0);
        let recording = |reached: spec_fn(int) -> nat| s.recording(from, to, fail, slot, |b: int| 0nat, reached);
        &&& from <= fail <= to && s.slots_free(from, to, slot)
        &&& f == (Files { copies: f.copies, ..f0 })
        &&& forall|k: int| s.copied_to(from, to, slot, k) is None ==> #[trigger] (f.copies)(k) == (f0.copies)(k)
        &&& self.framed(v0, v)
        &&& v == v0 || (self.copies_made(v0, from, to, fail, slot, f) && (self.region_in(v) == recording(reached)
            || self.region_in(v) == recording(done()).setting(unset(s.region, from, fail), reached)))
    }

    /// What a part leaves that went on up to `fail`: every copy below it is
    /// made and recorded, and every bit is set.
    pub open(super) spec fn changed(&self, v0: Seq<u64>, f0: Files, from: int, to: int, v: Seq<u64>, f: Files,
        fail: int, slot: spec_fn(int) -> int) -> bool
    {
        let s = self.seen(v0);
        &&& self.changing(v0, f0, from, to, v, f, fail, slot, done())
        &&& self.copies_made(v0, from, to, fail, slot, f)
        &&& self.region_in(v) == s.recording(from, to, fail, slot, |b: int| 0nat, done()).setting(unset(s.region, from, fail), done())
    }

    /// The calls of a part that went on up to `fail`: the blocks that get
    /// a copy have their slots in order, and the calls copied each of them
    /// up to `to`, or up to one whose copy could not be made.
    pub open(super) spec fn called(&self, from: int, to: int, fail: int, slot: spec_fn(int) -> int, calls: Seq<Call>) -> bool {
        let blocks = ISet::new(|b: int| self.seen(self.words()).planned(from, to, b));
        &&& in_order(blocks, slot)
        &&& if fail < to { stopped_at(blocks, slot, calls, fail) } else { copied_up_to(blocks, slot, calls, to) }
    }

    /// The slots that the bound leaves for copies (P48). Less than none
    /// where a start gave a smaller bound than the copies take.
    pub open(super) spec fn room(&self) -> int {
        let slots = vstd::math::min(self.bound as int / 4096, self.capacity as int);
        slots - (self.capacity - self.free_records@.len())
    }

    /// **More blocks of `from..to` need a copy than there are slots left
    /// under the bound**: `blocks` are so many of them, and one at least
    /// (P11, P45). Where more slots are in use than the bound has, there is
    /// room for less than none.
    pub open(super) spec fn crowded(&self, from: int, to: int, blocks: Seq<int>) -> bool {
        &&& blocks.no_duplicates() && blocks.len() > 0 && blocks.len() > self.room()
        &&& forall|j: int| 0 <= j < blocks.len() ==> self.seen(self.words()).planned(from, to, #[trigger] blocks[j])
    }

    /// **The copies that the blocks of `from..to` need all fit** under the
    /// bound (P11, P45).
    pub open(super) spec fn fits(&self, from: int, to: int) -> bool {
        forall|blocks: Seq<int>| !#[trigger] self.crowded(from, to, blocks)
    }
}

impl<R: Region<Rest = Beside>> CutState<R> {
    /// What the files hold.
    pub open(super) spec fn files(&self) -> Files {
        self.over_region().rest().files
    }

    /// **What a part of a change leaves**, where it did not stop at the
    /// bound: it went on up to `fail` ([`Self::changed`]) with these calls
    /// ([`Self::called`]). It has not passed the bound, and where more was
    /// in use before than the bound has, it took no slot (P11).
    pub open(super) spec fn went_on(&self, before: &Self, from: int, to: int, fail: int, calls: Seq<Call>) -> bool {
        &&& self.as_it_was(before) && self.over_region().rest().allows == before.over_region().rest().allows
        &&& exists|slot: spec_fn(int) -> int|
            #[trigger] before.changed(before.words(), before.files(), from, to, self.words(), self.files(), fail, slot)
                && before.called(from, to, fail, slot, calls)
        &&& self.room() >= 0 || self.room() == before.room()
    }
}

// ---- cuts come and go ----

/// A process of the model that does not die, at a moment with everything as
/// `s` says ([`crate::cuts::model`]). `stays` is what `finish` finds of the
/// two parts of a map: that the heir's own is not the smaller (P59).
pub open(super) spec fn alive(s: theorem::State, stays: bool) -> World {
    World { state: s, dead: false, steps: 99, fate: Fate { first_is_larger: |n: nat| stays, reached: done(), ..arbitrary() } }
}

/// How many words the summary of map `m` names in its first `n` words.
pub open(super) spec fn weight_to(maps: crate::maps::Maps, v: Seq<u64>, m: int, n: int) -> nat
    decreases n,
{
    if n <= 0 { 0 } else { weight_to(maps, v, m, n - 1) + v[maps.at(m, n - 1)].count_ones() as nat }
}

/// The words that the summary of map `m` names: what a pass over it costs.
pub open(super) spec fn weight_of(maps: crate::maps::Maps, v: Seq<u64>, m: int) -> nat {
    weight_to(maps, v, m, maps.summary as int)
}

impl<R: Region> CutState<R> {
    /// P59: a part `first` that takes over the part `also` stays, and the
    /// other is moved into it: its summary names as many words or more.
    pub open(super) spec fn stays(&self, also: int, first: int) -> bool {
        let m = maps_of(self.blocks as int);
        weight_of(m, self.words(), also) <= weight_of(m, self.words(), first)
    }

    /// The same for a cut that gives its map to `heir`.
    pub open(super) spec fn heir_stays(&self, donor: int, heir: model::Heir) -> bool {
        let r = self.region_in(self.words());
        self.stays(r.cuts[donor].first, r.first_of(heir))
    }

    /// Every map's summary names each of its words that is not zero (P2).
    pub open(super) spec fn summed(&self, v: Seq<u64>) -> bool {
        forall|m: int, i: int| 0 <= m < MAPS && 0 <= i < maps_of(self.blocks as int).bits
            ==> #[trigger] maps_of(self.blocks as int).noted(v, m, i)
    }

    /// The plane of the discards, if there is one, has room for its maps.
    pub open(super) spec fn plane_fits(&self) -> bool {
        self.discards matches Some(plane) ==> self.dmaps.inner().fits(crate::region::Words::view(&plane).len())
    }

    /// Word `k` is one that [`Self::region_in`] reads of the cuts, the maps
    /// and the records: all that it reads but the epoch of the whole volume.
    pub open(super) spec fn tells(&self, k: int) -> bool {
        ||| k == at::COUNT || k == at::OPEN_LO || k == at::OPEN_ALSO || self.holes_base == Some(k as usize)
        ||| is_of_entry(k) && (k - at::CUTS) % (CUT_WORDS as int) < 3
        ||| at::HEADER <= k < record_at(self.blocks as int, self.capacity as int)
    }

    /// Every word that does not tell of cuts is as it was: the names and the
    /// version, the epoch of the whole volume, the count of abandoned cuts,
    /// the mark, the newest state, the held cuts' own states, the holes, and
    /// the note.
    pub open(super) spec fn beside(&self, v0: Seq<u64>, v: Seq<u64>) -> bool {
        v.len() == v0.len() && forall|k: int| 0 <= k < v.len() && !self.tells(k) ==> #[trigger] v[k] == v0[k]
    }

    /// **What may lie in the region between two stores while cuts come and
    /// go**, where `s` is everything but the region: words that keep the
    /// rule of the theorem ([`theorem::State::rule`]), so that a start finds
    /// every held cut whole. The words that do not tell of cuts are as they
    /// were, but for those of an entry that is no cut.
    pub open(super) spec fn keeps(&self, s: theorem::State, v: Seq<u64>) -> bool {
        &&& v.len() == self.words().len() && self.summed(v)
        &&& forall|k: int| 0 <= k < v.len() && !self.tells(k) && !(is_of_entry(k) && !self.region_in(v).held(entry_of(k)))
            ==> #[trigger] v[k] == self.words()[k]
        &&& (theorem::State { region: self.region_in(v), ..s }).rule()
    }

    /// The region's rule allows all of that.
    pub open(super) spec fn held_to(&self, s: theorem::State) -> bool {
        forall|v: Seq<u64>| #[trigger] self.keeps(s, v) ==> (self.over_region().rule())(v)
    }

    /// **`s` is everything at this moment**: its region is the one that lies
    /// in the words, and its discards are those noted in memory, whose
    /// summaries name each word. It keeps the rule of the theorem.
    pub open(super) spec fn stands(&self, s: theorem::State) -> bool {
        &&& self.ready() && self.summed(self.words()) && self.plane_fits() && self.plane_summed()
        &&& s.region == self.region_in(self.words()) && s.cache == self.is_cache() && s.discards == self.noted_discards()
        &&& s.rule()
    }

    /// And nothing is half done, as between two operations: no taking, no
    /// entry that is no cut yet, and nothing that a step has yet to let go
    /// ([`nothing_left`]). So this is what an operation needs, and what it
    /// leaves. In the middle of one, and before a start has repaired what a
    /// death left, there is only `stands`.
    pub open(super) spec fn rests(&self, s: theorem::State) -> bool {
        self.stands(s) && s.rest() && s.noted_right() && nothing_left(s) && self.newest_known() && self.tallied(self.words())
    }

    /// The version is that of the parts that there are (P44).
    pub open(super) spec fn versioned(&self, v: Seq<u64>) -> bool {
        v[at::VERSION as int] == (if self.note_base is Some { 4u64 } else if self.holes_base is Some { 3 } else { 2 })
    }

    /// So it is, and **no giving up is half done** (P40), and those that were
    /// done are of cuts that were made and are held no more (P27).
    pub open(super) spec fn tallied(&self, v: Seq<u64>) -> bool {
        &&& self.versioned(v)
        &&& open_of(v[at::ABANDONED as int]) == 0 && self.abandoned_in(v) + how_many(self.region_in(v)) <= self.region_in(v).count
    }

    /// **The cuts given up, as a start counts them** (P27): the word has
    /// their number, packed as the word of the count is, and in the top byte
    /// the entry plus one of a cut that is being given up (0: none). That one
    /// counts once it is gone.
    pub open(super) spec fn abandoned_in(&self, v: Seq<u64>) -> int {
        let (count, entry) = (count_of(v[at::ABANDONED as int]), open_of(v[at::ABANDONED as int]));
        count + if entry != 0 && !self.region_in(v).held(entry - 1) { 1int } else { 0 }
    }

    /// The newest cut's state is that of the last cut made, while that one is
    /// held (P53).
    pub open(super) spec fn newest_known(&self) -> bool {
        let (v, r) = (self.words(), self.region_in(self.words()));
        forall|e: int| #[trigger] is_numbered(r, r.count as u64, e)
            ==> (newest_of(v).0 matches Some(state) && entry_has(v, e, state, newest_of(v).1 != 0))
    }

    /// Nothing changed in memory but the index, the free slots, the discards
    /// and the count of replaced cuts, which has `replaced` more. The discards
    /// are those of the theorem's state ([`Self::stands`]), which each
    /// operation says.
    pub open(super) spec fn like(&self, before: &Self, replaced: int) -> bool {
        self.replaced == before.replaced + replaced
            && self.as_it_was(&CutState { replaced: self.replaced, discards: self.discards, ..*before })
    }
}

/// Word `k` is one of the entries of the held cuts, and of which.
pub open(super) spec fn is_of_entry(k: int) -> bool {
    at::CUTS <= k < at::CUTS + HELD * CUT_WORDS
}

pub open(super) spec fn entry_of(k: int) -> int {
    (k - at::CUTS) / (CUT_WORDS as int)
}

/// Entry `i` is the held cut with this number.
pub open(super) spec fn is_numbered(r: theorem::Region, number: u64, i: int) -> bool {
    r.held(i) && r.cuts[i].number == number
}

/// **Every slot that is in use holds what a held cut reads by it** (P56): one
/// that nothing needs would count toward the bound, and a cut would go for it.
pub open(super) spec fn in_use(s: theorem::State) -> bool {
    forall|k: int| 0 <= k < s.region.records.len() && s.region.records[k].block is Some ==> #[trigger] s.needed(k, s.cache)
}

/// A cut may read a block as a hole, or the next one may.
pub open(super) spec fn holes_needed(r: theorem::Region) -> bool {
    (exists|i: int| #[trigger] r.held(i) && r.cuts[i].lo == 0) || (r.none_held() && r.open_lo == 0)
}

/// **Nothing is left over**: no record that no cut needs (P56), no cut that
/// waits while none is being uploaded (P54), and the hole set, if the state
/// began with one, exactly while it is needed (P63).
pub open(super) spec fn nothing_left(s: theorem::State) -> bool {
    let r = s.region;
    &&& in_use(s)
    &&& r.in_phase(theorem::Phase::Waiting) is Some ==> r.in_phase(theorem::Phase::Uploading) is Some
    &&& r.holes is None || (r.holes is Held <==> holes_needed(r))
}

// ---- the pool's states beside the cuts ----

/// The words that a pool's state is kept in.
pub open spec fn state_words(state: State) -> Seq<u64> {
    seq![state.txg] + state.root@
}

/// The words that a state says, if there is one.
pub open spec fn words_in(state: Option<&State>) -> Option<Seq<u64>> {
    match state { Some(state) => Some(state_words(*state)), None => None }
}

pub open spec fn words_of_state(state: Option<State>) -> Option<Seq<u64>> {
    match state { Some(state) => Some(state_words(state)), None => None }
}

/// **A state in one of two slots** (P29), as the mark and the newest cut's
/// are: `sel` says in which, or that there is none.
pub open spec fn double(v: Seq<u64>, sel: int, slots: int) -> Option<Seq<u64>> {
    let slot = v[sel] & 0xff;
    if slot == 1 { Some(v.subrange(slots, slots + 17)) } else if slot == 2 { Some(v.subrange(slots + 17, slots + 34)) } else { None }
}

/// The mark: the state of an applied uberblock write that no cut has taken.
pub open spec fn mark_of(v: Seq<u64>) -> Option<Seq<u64>> {
    double(v, at::MARK_SEL as int, at::MARK as int)
}

/// The newest cut's state, and the bit that says whether it opens as itself.
pub open spec fn newest_of(v: Seq<u64>) -> (Option<Seq<u64>>, u64) {
    (double(v, at::NEWEST_SEL as int, at::NEWEST as int), v[at::NEWEST_SEL as int] & 0x100)
}

/// The same for a state that a cut was made with.
pub open spec fn newest_is(state: Seq<u64>, itself: bool) -> (Option<Seq<u64>>, u64) {
    (Some(state), if itself { 0x100 } else { 0 })
}

/// Only the two slots and what chooses between them may differ.
pub open spec fn beside_double(v0: Seq<u64>, v: Seq<u64>, sel: int, slots: int) -> bool {
    v.len() == v0.len() && forall|k: int| 0 <= k < v.len() && k != sel && !(slots <= k < slots + 34) ==> #[trigger] v[k] == v0[k]
}

/// `state` is chosen, with `flags` beside the slot's number and no other.
pub open spec fn chosen(v: Seq<u64>, sel: int, slots: int, state: Option<Seq<u64>>, flags: u64) -> bool {
    double(v, sel, slots) == state && v[sel] & 0xff <= 2 && v[sel] & 0x100 == flags && v[sel] < 0x200
}

/// **Between two stores of a new state** (P29): the old one is chosen or
/// the new one, whole, and nothing beside them differs.
pub open spec fn doubling(v0: Seq<u64>, v: Seq<u64>, sel: int, slots: int, state: Option<Seq<u64>>, flags: u64) -> bool {
    &&& beside_double(v0, v, sel, slots)
    &&& (double(v, sel, slots) == double(v0, sel, slots) && v[sel] == v0[sel]) || chosen(v, sel, slots, state, flags)
}

/// What entry `e` has besides: whether the cut opens as itself, and its
/// state.
pub open(super) spec fn entry_has(v: Seq<u64>, e: int, state: Seq<u64>, itself: bool) -> bool {
    v[cut_at(e) + 3] == (if itself { 1u64 } else { 0 }) && v.subrange(cut_at(e) + 4, cut_at(e) + 21) == state
}

impl HeldCut {
    /// It is `held`, with the state that its entry has.
    pub(super) open(super) spec fn tells(self, held: Held, v: Seq<u64>) -> bool {
        &&& self.number == held.number && self.lo == held.lo && self.phase == held.phase
        &&& self.itself == (v[cut_at(held.entry as int) + 3] == 1)
        &&& state_words(self.state) == v.subrange(cut_at(held.entry as int) + 4, cut_at(held.entry as int) + 21)
    }
}

// ---- what happens to cuts ----

/// The heir of a cut that goes: the next newer one that is held, or the open
/// map.
pub open(super) spec fn next_after(r: theorem::Region, e: int) -> model::Heir {
    if exists|i: int| #[trigger] r.held(i) && r.next_to(e, i) {
        model::Heir::Cut(choose|i: int| #[trigger] r.held(i) && r.next_to(e, i))
    } else {
        model::Heir::Open
    }
}

/// `s` once cut `e` is let go for having been uploaded.
pub open(super) spec fn uploaded(s: theorem::State, e: int) -> theorem::State {
    theorem::State { past: theorem::Past { released: s.region.cuts[e].number, ..s.past }, ..s }
}

impl<R: Region> CutState<R> {
    /// The model's process, at a moment with everything as `s` says, where
    /// `donor`, if there is one, is to give its map to `heir`.
    pub open(super) spec fn on(&self, s: theorem::State, donor: Option<int>, heir: model::Heir) -> World {
        alive(s, donor matches Some(d) && self.heir_stays(d, heir))
    }

    /// **What the operations leave of `s`** is what the model's leave
    /// ([`crate::cuts::model`]), which the theorem of the held cuts is about.
    /// A freeze (P17, P20, P52, P53): a cut whose flush is under way gives
    /// way, and the open map becomes a cut.
    pub open(super) spec fn after_freeze(&self, s: theorem::State) -> theorem::State {
        self.on(s, s.region.in_phase(theorem::Phase::Flushing), model::Heir::Open).freeze().state
    }

    /// The flush of cut `e` completed (P18, P19).
    pub open(super) spec fn after_flushed(&self, s: theorem::State, e: int) -> theorem::State {
        self.on(s, s.region.in_phase(theorem::Phase::Waiting), model::Heir::Cut(e)).flushed(e, s.cache).state
    }

    /// The flush of cut `e` failed (P22). It was in its flush
    /// ([`Self::may_fail`]), so it is the last, and the open map has its map.
    pub open(super) spec fn after_failed(&self, s: theorem::State, e: int) -> theorem::State {
        self.on(s, Some(e), model::Heir::Open).flush_failed(e).state
    }

    /// The cut that is being uploaded is (P21).
    pub open(super) spec fn after_release(&self, s: theorem::State) -> theorem::State {
        self.on(s, None, model::Heir::Open).release().state
    }

    /// Cut `e` is given up (P13, P24): its map goes to the next newer cut, or
    /// to the open map.
    pub open(super) spec fn after_abandon(&self, s: theorem::State, e: int) -> theorem::State {
        self.on(s, Some(e), next_after(s.region, e)).give_up(e, next_after(s.region, e)).state
    }

    /// `held` has every held cut, the oldest first.
    pub open(super) spec fn tells_all(&self, held: Seq<HeldCut>) -> bool {
        exists|holds: Seq<Held>| #[trigger] lists_cuts(holds, self.region_in(self.words())) && held.len() == holds.len()
            && forall|j: int| 0 <= j < held.len() ==> (#[trigger] held[j]).tells(holds[j], self.words())
    }

    /// The count of replaced cuts has room for one more. It is in memory
    /// alone and begins with 0.
    pub open(super) spec fn can_count(&self) -> bool {
        self.replaced < u64::MAX
    }

    /// `number` is a held cut in this phase.
    pub open(super) spec fn is_in(&self, number: u64, phase: theorem::Phase) -> bool {
        let r = self.region_in(self.words());
        exists|e: int| #[trigger] is_numbered(r, number, e) && r.cuts[e].phase == phase
    }

    /// **`before` went on to this**: every word that does not tell of cuts
    /// is as it was, and so is the memory, but that `replaced` more cuts were
    /// replaced; and the region is held to the same rule.
    pub open(super) spec fn went_from(&self, before: &Self, replaced: int) -> bool {
        self.ready() && self.beside(before.words(), self.words()) && self.like(before, replaced) && self.beside_same(before)
    }

    /// Everything is at rest, and the region is held to no more than the
    /// rule of the theorem: what each operation needs.
    pub open(super) spec fn may_go(&self) -> bool {
        exists|s: theorem::State| #[trigger] self.rests(s) && self.held_to(s)
    }

    /// The same for a flush that failed: the cut is gone, or its flush is
    /// still under way. **One whose flush completed is not to be reported as
    /// failed**: it would go all the same, and leave one waiting for it for
    /// good (P54).
    pub open(super) spec fn may_fail(&self, number: u64) -> bool {
        let r = self.region_in(self.words());
        self.may_go() && forall|e: int| #[trigger] is_numbered(r, number, e) ==> r.cuts[e].phase is Flushing
    }

    /// And for a release, which moves what the past still needs too.
    pub open(super) spec fn may_release(&self, number: u64) -> bool {
        exists|s: theorem::State| #[trigger] self.rests(s) && self.held_to(s)
            && forall|e: int| #[trigger] is_numbered(s.region, number, e) ==> self.held_to(uploaded(s, e))
    }

    /// And for a freeze: no write of the image is under way (A6), and from
    /// the store that makes the cut on, the region is held to no more than
    /// `frozen`.
    pub open(super) spec fn may_freeze(&self, state: Seq<u64>, itself: bool) -> bool {
        exists|s: theorem::State| #[trigger] self.rests(s) && self.held_to(s) && s.files.image.dom() == ISet::<int>::full()
            && forall|v: Seq<u64>| #[trigger] self.frozen(self.after_freeze(s), v, state, itself) ==> (self.over_region().rule())(v)
    }

    /// **After the store that makes a cut** (P20, P52, P53), to the end of
    /// the freeze: `t` is everything after that store (`World::count`), and
    /// the region is that of `t`. The cut has its state, whole; the newest
    /// state is the old one or this one; and the mark is as it was, or this
    /// state was the mark, and it is gone once the newest one is this.
    pub open(super) spec fn frozen(&self, t: theorem::State, v: Seq<u64>, state: Seq<u64>, itself: bool) -> bool {
        let v0 = self.words();
        &&& v.len() == v0.len() && self.summed(v) && self.region_in(v) == t.region
        &&& forall|k: int| 0 <= k < v.len() && !self.tells(k) && !is_of_entry(k) && !(at::MARK_SEL <= k < at::CUTS) ==> #[trigger] v[k] == v0[k]
        &&& forall|k: int| is_of_entry(k) && (k - at::CUTS) % (CUT_WORDS as int) >= 3 && t.region.held(entry_of(k))
            && t.region.cuts[entry_of(k)].number != t.region.count ==> #[trigger] v[k] == v0[k]
        &&& forall|e: int| is_numbered(t.region, t.region.count as u64, e) ==> #[trigger] entry_has(v, e, state, itself)
        &&& newest_of(v) == newest_is(state, itself) || (newest_of(v) == newest_of(v0) && mark_of(v) == mark_of(v0))
        &&& mark_of(v) == mark_of(v0) || (mark_of(v0) == Some(state) && mark_of(v) is None)
    }
}

// ---- a cut is given up ----

/// `v`, with the word at `at` as `v0` has it.
pub open(super) spec fn but(v0: Seq<u64>, v: Seq<u64>, at: usize) -> Seq<u64> {
    v.update(at as int, v0[at as int])
}

impl<R: Region> CutState<R> {
    /// **Between two stores while cut `e` is given up** (P27), from the first,
    /// which records its entry beside the count, to the last, which counts it
    /// in the same store that takes its entry away: then it is gone, and no
    /// other. So a start counts it exactly if it is gone (`abandoned_in`),
    /// wherever a death came. The rest is as while cuts come and go.
    pub open(super) spec fn abandoning(&self, s: theorem::State, v: Seq<u64>, e: int) -> bool {
        let (a0, a) = (self.words()[at::ABANDONED as int], v[at::ABANDONED as int]);
        &&& self.keeps(s, but(self.words(), v, at::ABANDONED))
        &&& (count_of(a) == a0 && open_of(a) == e + 1)
            || (a == a0 + 1 && forall|i: int| #[trigger] self.region_in(v).held(i) == (s.region.held(i) && i != e))
    }

    /// **Between two stores while one cut after the other is given up**: with
    /// no entry recorded, each that is gone was counted, and no other. With
    /// one, that cut was held.
    pub open(super) spec fn abandons(&self, s: theorem::State, v: Seq<u64>) -> bool {
        let (a0, a) = (self.words()[at::ABANDONED as int], v[at::ABANDONED as int]);
        &&& self.keeps(s, but(self.words(), v, at::ABANDONED))
        &&& if open_of(a) == 0 { a + how_many(self.region_in(v)) == a0 + how_many(s.region) }
            else { a0 <= count_of(a) < a0 + how_many(s.region) && s.region.held(open_of(a) - 1) }
    }

    /// Everything is at rest, and a cut may be given up.
    pub open(super) spec fn may_abandon(&self, e: int) -> bool {
        exists|s: theorem::State| #[trigger] self.rests(s) && forall|v: Seq<u64>| #[trigger] self.abandoning(s, v, e) ==> (self.over_region().rule())(v)
    }

    /// Block `b` is noted as discarded in the open map, in either part.
    pub open(super) spec fn noted_open(&self, b: int) -> bool {
        let (r, d) = (self.region_in(self.words()), self.noted_discards());
        d[r.open].contains(b) || (r.also matches Some(also) && d[also].contains(b))
    }

    /// `before` forgot the discards of blocks `from..to` in the open map, both
    /// its parts, and nothing else is another (P34, `World::clear_written`).
    pub open(super) spec fn forgot(&self, before: &Self, from: int, to: int) -> bool {
        &&& *self == (CutState { discards: self.discards, ..*before })
        &&& forall|s: theorem::State| #[trigger] before.rests(s) ==> self.rests(alive(s, true).clear_written(from, to).state)
    }

    /// `before` went on to this, and the cuts given up are `gone` more.
    pub open(super) spec fn went_without(&self, before: &Self, gone: int) -> bool {
        &&& self.ready() && self.like(before, 0) && self.beside_same(before)
        &&& self.beside(before.words(), but(before.words(), self.words(), at::ABANDONED))
        &&& self.words()[at::ABANDONED as int] == before.words()[at::ABANDONED as int] + gone
    }
}

// ---- a change, cut by cut ----

/// **A moment of a change** (P13, P14): the state, the block that the change
/// began with, the one that it has come to, one whose copy failed and whose
/// bit is not set yet, and the calls so far.
#[verifier::reject_recursive_types(R)]
pub ghost struct Turn<R: Region> {
    pub at: CutState<R>,
    pub first: int,
    pub next: int,
    pub failed: Option<int>,
    pub calls: Seq<Call>,
}

impl<R: Region<Rest = Beside>> CutState<R> {
    /// `s` with the words and the files as they are now.
    pub open(super) spec fn now(&self, s: theorem::State) -> theorem::State {
        theorem::State { region: self.region_in(self.words()), files: self.files(), ..s }
    }

    /// Cut `e` was given up since `before`, and nothing else happened.
    pub open(super) spec fn gave_up(&self, before: &Self, e: int) -> bool {
        &&& before.region_in(before.words()).held(e) && self.went_without(before, 1)
        &&& forall|s: theorem::State| #[trigger] before.rests(s) ==> self.rests(before.after_abandon(s, e))
    }

    /// Everything is at rest, and a death may leave what lies between two
    /// steps of a change: copies of any content where no record names them,
    /// and words that keep the rule with cuts given up.
    pub open(super) spec fn may_change(&self) -> bool {
        exists|s: theorem::State| #[trigger] self.rests(s) && s.files == self.files() && self.open_to(s)
    }

    pub open(super) spec fn open_to(&self, s: theorem::State) -> bool {
        forall|f: Files, v: Seq<u64>| #[trigger] self.abandons(theorem::State { files: f, ..s }, v) && f == (Files { copies: f.copies, ..s.files })
            ==> (self.over_region().rest().allows)(f, v)
    }
}

impl<R: Region<Rest = Beside>> CutState<R> {
    /// The rule of the region is that of the words and the files together,
    /// as [`super::Medium::rule_is`] promises.
    pub open(super) spec fn rule_beside(&self) -> bool {
        forall|v: Seq<u64>| #[trigger] (self.over_region().rule())(v) == (self.over_region().rest().allows)(self.files(), v)
    }

    /// **Once every cut is given up** (P25, P26): the open map gets blocks,
    /// and then the whole volume counts as changed in this epoch. What the
    /// rule asks of that is that a `cache` volume's present blocks are in
    /// the map by then.
    pub open(super) spec fn starting_over(&self, s: theorem::State, v: Seq<u64>) -> bool {
        let r = self.region_in(v);
        &&& v.len() == self.words().len() && self.summed(v) && r.none_held() && r.count == s.region.count
        &&& forall|k: int| 0 <= k < v.len() && !self.tells(k) && k != at::ABANDONED && k != at::WHOLE ==> #[trigger] v[k] == self.words()[k]
        &&& v[at::ABANDONED as int] == self.words()[at::ABANDONED as int] + how_many(s.region) && (r.whole == s.region.whole || r.whole == r.count + 1)
        &&& (theorem::State { region: r, ..s }).rule()
    }

    /// Everything is at rest and every cut may be given up, for `present` to
    /// be what counts as changed: nothing on a `complete` volume, and every
    /// present block on a `cache` one.
    pub open(super) spec fn may_start_over(&self, present: Seq<(u64, u64)>) -> bool {
        &&& self.rule_beside() && if self.is_cache() { forall|b: int| #[trigger] self.files().present.contains(b) == in_ranges(self.blocks as int, present, b) } else { present.len() == 0 }
        &&& exists|s: theorem::State| #[trigger] self.rests(s) && s.files == self.files() && self.open_to(s)
            && forall|v: Seq<u64>| #[trigger] self.starting_over(s, v) ==> (self.over_region().rule())(v)
    }

    /// With no cut held, `present` was added to the open map, and the whole
    /// volume counts as changed in this epoch. No block is noted as
    /// discarded.
    pub open(super) spec fn started_over(&self, before: &Self, present: Seq<(u64, u64)>) -> bool {
        let r = before.region_in(before.words());
        let r2 = theorem::Region { whole: r.count + 1, ..r.setting(ISet::new(|b: int| in_ranges(self.blocks as int, present, b)), done()) };
        &&& self.like(before, 0) && self.discards is None && self.beside_same(before)
        &&& self.region_in(self.words()) == r2 && forall|k: int| 0 <= k < self.words().len() && !self.tells(k) && k != at::WHOLE ==> #[trigger] self.words()[k] == before.words()[k]
        &&& forall|s: theorem::State| #[trigger] before.rests(s) && s.files == before.files()
            ==> self.rests(theorem::State { region: r2, discards: Seq::new(MAPS as nat, |m: int| ISet::empty()), ..s })
    }
}

/// `gone` has the numbers of the cuts that were given up from `states[0]` on,
/// in this order: the oldest that there was, each time, until none was left.
pub open(super) spec fn gives_up_all<R: Region<Rest = Beside>>(states: Seq<CutState<R>>, gone: Seq<u64>) -> bool {
    states.len() == gone.len() + 1 && states.last().region_in(states.last().words()).none_held() && forall|i: int| 0 <= i < gone.len() ==> #[trigger] gives_up_next(states, gone, i)
}

pub open(super) spec fn gives_up_next<R: Region<Rest = Beside>>(states: Seq<CutState<R>>, gone: Seq<u64>, i: int) -> bool {
    let r = states[i].region_in(states[i].words());
    exists|e: int| #[trigger] r.is_oldest(e) && r.cuts[e].number == gone[i] && states[i + 1].gave_up(&states[i], e)
}

/// What part of `next..end` is planned at once.
pub open spec fn part_to(next: int, end: int) -> int {
    if end - next < RUN_BLOCKS { end } else { next + RUN_BLOCKS }
}

impl<R: Region<Rest = Beside>> Turn<R> {
    /// **One step of a change of blocks up to `end`**, and there is no other:
    ///
    /// 1. the discards of some of the blocks that are written go from the open
    ///    map, and no other (P34);
    /// 2. a part does not fit under the bound, and **the oldest cut** is given
    ///    up for it (P11, P13);
    /// 3. a part whose copies all fit goes on, to its end or to a block whose
    ///    copy failed ([`CutState::went_on`]). So no copy is tried, and none
    ///    fails, where 2 is due;
    /// 4. some held cut still reads that block's content by the image, and
    ///    **the newest cut** is given up for it (P14, P45);
    /// 5. none does, and the block's bit is set: the change goes on behind it.
    pub open(super) spec fn goes_to(self, after: Self, end: int) -> bool {
        let (a, b, to) = (self.at, after.at, part_to(self.next, end));
        let r = a.region_in(a.words());
        let same = after == (Turn { at: b, ..self });
        ||| same && exists|from: int, to: int| self.first <= from <= to <= end && #[trigger] b.forgot(&a, from, to)
        ||| same && self.failed is None && self.next < end && (exists|blocks: Seq<int>| a.crowded(self.next, to, blocks))
            && (exists|e: int| #[trigger] r.is_oldest(e) && b.gave_up(&a, e))
        ||| {
            let fail = if after.failed is Some { after.next } else { to };
            &&& self.failed is None && self.next < end && a.fits(self.next, to) && b.went_on(&a, self.next, to, fail, more(self.calls, after.calls)) && self.calls.is_prefix_of(after.calls)
            &&& after.first == self.first && after.next == fail && (after.failed is Some ==> after.failed == Some(fail) && a.seen(a.words()).planned(self.next, to, fail))
            &&& forall|s: theorem::State| #[trigger] a.rests(s) && s.files == a.files() ==> b.rests(b.now(s))
        }
        ||| same && (self.failed matches Some(f) && a.is_read(f)) && (exists|e: int| #[trigger] r.is_last(e) && b.gave_up(&a, e))
        ||| {
            &&& self.failed matches Some(f) && !a.is_read(f) && after == (Turn { at: b, next: f + 1, failed: None, ..self }) && a.setting(a.words(), b.words(), f, f + 1, done())
            &&& b.as_it_was(&a) && b.beside_same(&a) && forall|s: theorem::State| #[trigger] a.rests(s) && s.files == a.files() ==> b.rests(b.now(s))
        }
    }
}

impl<R: Region> CutState<R> {
    /// Where a change of `count` blocks from `first` on ends.
    pub open(super) spec fn end_of(&self, first: int, count: int) -> int {
        if first + count <= self.blocks { first + count } else { self.blocks as int }
    }

    /// Block `b` has not changed in the open epoch, and a held cut reads its
    /// content: from the image, or by a copy.
    pub open(super) spec fn is_read(&self, b: int) -> bool {
        let r = self.region_in(self.words());
        !r.in_open(b) && exists|i: int| #[trigger] r.held(i) && self.seen(self.words()).reads(i, b)
    }
}

/// Each step follows from the one before.
pub open(super) spec fn follows<R: Region<Rest = Beside>>(turns: Seq<Turn<R>>, end: int, i: int) -> bool {
    turns[i].goes_to(turns[i + 1], end)
}

/// **The steps of a change**, from one moment to the other.
pub open(super) spec fn leads<R: Region<Rest = Beside>>(turns: Seq<Turn<R>>, end: int, first: Turn<R>, last: Turn<R>) -> bool {
    turns.len() > 0 && turns[0] == first && turns.last() == last && forall|i: int| 0 <= i < turns.len() - 1 ==> #[trigger] follows(turns, end, i)
}

// ---- a start's repair ----

impl<R: Region> CutState<R> {
    /// **What a start finds**, after a death at any store: `s` is everything,
    /// and it keeps the rule. The discards are gone (P49), no hole set was
    /// dropped that a cut needs, the version is that of the parts that there
    /// are, and the count of the cuts given up is right, with one of them half
    /// done or none.
    pub open(super) spec fn found(&self, s: theorem::State) -> bool {
        let (v, r) = (self.words(), self.region_in(self.words()));
        &&& self.stands(s) && s.discards == Seq::new(MAPS as nat, |m: int| ISet::<int>::empty()) && self.discards is None
        &&& !(r.holes is Dropped && holes_needed(r)) && self.versioned(v)
        &&& open_of(v[at::ABANDONED as int]) <= HELD && self.abandoned_in(v) + how_many(r) <= r.count
        &&& forall|e: int| #[trigger] is_numbered(r, r.count as u64, e) ==> v[cut_at(e) + 3] <= 1
    }

    /// A state of version 3 gets the note's words, where the region has room.
    pub open(super) spec fn has_room(&self) -> bool {
        self.words()[at::VERSION as int] == 3 && words_needed(4, self.blocks as int, self.capacity as int) <= self.words().len()
    }

    /// The words with the token of this start, and of version 4 with no note
    /// if there was room for one.
    pub open(super) spec fn renewed(&self, start: Seq<u8>) -> Seq<u64> {
        let (v0, note) = (self.words(), note_at(self.blocks as int, self.capacity as int));
        Seq::new(v0.len(), |k: int| if at::START <= k < at::START + 2 { id_word(start, k - at::START) }
            else if self.has_room() && k == at::VERSION { 4 } else if self.has_room() && note <= k < note + 3 { 0 } else { v0[k] })
    }

    /// Of two parts of a map, the open one's or a cut's own stays (P59).
    pub open(super) spec fn own_stays(&self) -> bool {
        let r = self.region_in(self.words());
        forall|h: model::Heir| (h matches model::Heir::Cut(i) ==> r.held(i)) ==> (#[trigger] r.also_of(h) matches Some(also) ==> self.stays(also, r.first_of(h)))
    }

    /// `s` once what was half done is finished, or undone.
    pub open(super) spec fn after_takings(&self, s: theorem::State) -> theorem::State {
        alive(s, self.own_stays()).settle_takings().state
    }

    /// And once the cut in its flush has the start's sync as its flush, the
    /// oldest is being uploaded, and nothing is left over. `stays` is for the
    /// cut that may replace another then.
    pub open(super) spec fn after_start(&self, s: theorem::State, stays: bool) -> theorem::State {
        alive(self.after_takings(s), stays).settle_rest().state
    }

    /// The cuts given up: one that was half given up counts if it is gone,
    /// and is held as before if not (P27, P40).
    pub open(super) spec fn given_up(&self, s: theorem::State) -> int {
        let a = self.words()[at::ABANDONED as int];
        count_of(a) + if open_of(a) != 0 && !self.after_takings(s).region.held(open_of(a) - 1) { 1int } else { 0 }
    }

    /// The newest state is that of the last cut made, while it is held (P53).
    pub open(super) spec fn newest_due(&self) -> (Option<Seq<u64>>, u64) {
        let (v, r) = (self.words(), self.region_in(self.words()));
        if exists|e: int| #[trigger] is_numbered(r, r.count as u64, e) {
            let e = choose|e: int| #[trigger] is_numbered(r, r.count as u64, e);
            newest_is(v.subrange(cut_at(e) + 4, cut_at(e) + 21), v[cut_at(e) + 3] == 1)
        } else {
            newest_of(v)
        }
    }

    /// The mark, which goes if the newest state is that (P52).
    pub open(super) spec fn mark_due(&self) -> Option<Seq<u64>> {
        if mark_of(self.words()) == self.newest_due().0 { None } else { mark_of(self.words()) }
    }

    /// **Between two stores of the repair**, once the token and the version
    /// are there: words that keep the rule with everything as `s` says. The
    /// count of the cuts given up, the newest state and the mark are what they
    /// were or what they are to be, the mark only after the newest state; and
    /// all else that does not tell of cuts is as it was.
    pub open(super) spec fn settling(&self, s: theorem::State, v1: Seq<u64>, v: Seq<u64>) -> bool {
        &&& v.len() == v1.len() && self.summed(v) && (theorem::State { region: self.region_in(v), ..s }).rule()
        &&& forall|k: int| 0 <= k < v.len() && !self.tells(k) && k != at::ABANDONED && !(at::MARK_SEL <= k < at::CUTS) && !(is_of_entry(k) && !self.region_in(v).held(entry_of(k)))
            ==> #[trigger] v[k] == v1[k]
        &&& v[at::ABANDONED as int] == v1[at::ABANDONED as int] || v[at::ABANDONED as int] == self.given_up(s)
        &&& newest_of(v) == self.newest_due() || (newest_of(v) == newest_of(v1) && mark_of(v) == mark_of(v1))
        &&& mark_of(v) == mark_of(v1) || mark_of(v) == self.mark_due()
    }

    /// **Between two stores of a start**: the token first (P5), then the
    /// note's zeros and the version that has them, then the repair.
    pub open(super) spec fn starting(&self, s: theorem::State, start: Seq<u8>, v: Seq<u64>) -> bool {
        let (v0, v1) = (self.words(), self.renewed(start));
        ||| renamed(v0, v, start)
        ||| self.has_room() && v.len() == v1.len() && v[at::VERSION as int] == 3 && forall|k: int| 0 <= k < v.len() && k != at::VERSION ==> #[trigger] v[k] == v1[k] || (v[k] == v0[k] && !(at::START <= k < at::START + 2))
        ||| self.settling(s, v1, v)
    }

    /// The region allows that.
    pub open(super) spec fn may_take_up(&self, start: Seq<u8>) -> bool {
        self.can_count() && exists|s: theorem::State| #[trigger] self.found(s) && forall|v: Seq<u64>| #[trigger] self.starting(s, start, v) ==> (self.over_region().rule())(v)
    }

    /// **What a start leaves** of `before`, whatever everything was that it
    /// found: nothing is half done, and what had to be done is, all of it.
    pub open(super) spec fn taken_up(&self, before: &Self, start: Seq<u8>, stays: bool) -> bool {
        forall|s: theorem::State| #[trigger] before.found(s) ==> self.starts_with(before, s, start, stays)
    }

    pub open(super) spec fn starts_with(&self, before: &Self, s: theorem::State, start: Seq<u8>, stays: bool) -> bool {
        let (v, r) = (self.words(), before.after_takings(s).region);
        &&& self.rests(before.after_start(s, stays)) && before.settling(s, before.renewed(start), v)
        &&& v[at::ABANDONED as int] == before.given_up(s) && newest_of(v) == before.newest_due() && mark_of(v) == before.mark_due()
        &&& self.like(&CutState { note_base: self.note_base, ..*before }, if r.in_phase(theorem::Phase::Flushing) is Some && r.in_phase(theorem::Phase::Waiting) is Some { 1 } else { 0 })
    }

    // ---- the imports' note ----

    /// There is a note: the state has room for one, and its first word has the
    /// bit that says so.
    pub open(super) spec fn has_note(&self) -> bool {
        self.note_base matches Some(base) && self.words()[base as int] & NOTE_KEPT != 0
    }

    /// The note is `note`, without that bit.
    pub open(super) spec fn notes(&self, note: Seq<u64>) -> bool {
        self.note_base matches Some(base) && note =~= seq![self.words()[base as int] & !NOTE_KEPT, self.words()[base + 1], self.words()[base + 2]]
    }

    /// A state with room for a note keeps this one, if its first word leaves
    /// that bit to the state.
    pub open(super) spec fn keeps_note(&self, note: Seq<u64>) -> bool {
        self.note_base is Some ==> self.has_note() && (note[0] & NOTE_KEPT == 0 ==> self.notes(note))
    }

    /// The words when the first `n` words of the note are stored, and no other
    /// word is another; of a state with no room for it, the words as they are.
    pub open(super) spec fn noted(&self, note: Seq<u64>, n: int) -> Seq<u64> {
        match self.note_base {
            Some(base) => Seq::new(self.words().len(), |k: int| if base <= k < base + n { if k == base { note[0] | NOTE_KEPT } else { note[k - base] } } else { self.words()[k] }),
            None => self.words(),
        }
    }
}

// ---- what a held cut reads, and the lists of it ----

/// **`blocks` lists `set` from `from` up to `upto`**: each of its blocks
/// there, once and in order, and no other.
pub open spec fn lists(set: ISet<int>, blocks: Seq<u64>, from: int, upto: int) -> bool {
    &&& forall|i: int, j: int| 0 <= i < j < blocks.len() ==> #[trigger] blocks[i] < #[trigger] blocks[j]
    &&& forall|i: int| 0 <= i < blocks.len() ==> from <= #[trigger] blocks[i] < upto && set.contains(blocks[i] as int)
    &&& forall|b: int| from <= b < upto && #[trigger] set.contains(b) ==> blocks.contains(b as u64)
}

/// P60: what a list may have: `limit` blocks, and one where that is 0.
pub open spec fn at_most(limit: usize) -> int {
    if limit == 0 { 1 } else { limit as int }
}

/// **The first blocks of `set` from `from` on, and the one after them**
/// (P60): as many as the limit allows and the next, or all of them, up to
/// the volume's end.
pub open spec fn lists_first(set: ISet<int>, from: int, blocks: int, limit: usize, got: (Seq<u64>, Option<u64>)) -> bool {
    match got.1 {
        Some(next) => from <= next < blocks && set.contains(next as int) && got.0.len() == at_most(limit) && lists(set, got.0, from, next as int),
        None => got.0.len() <= at_most(limit) && lists(set, got.0, from, blocks),
    }
}

/// Block `b` is in one of these runs of blocks, each a first one and how many
/// they are.
pub open spec fn in_runs(runs: Seq<(u64, u64)>, b: int) -> bool {
    exists|j: int| 0 <= j < runs.len() && (#[trigger] runs[j]).0 <= b < runs[j].0 + runs[j].1
}

/// P61: none is empty, they are in order, and no two could be one.
pub open spec fn are_runs(runs: Seq<(u64, u64)>) -> bool {
    &&& forall|i: int| 0 <= i < runs.len() ==> (#[trigger] runs[i]).1 > 0
    &&& forall|i: int, j: int| 0 <= i < j < runs.len() ==> (#[trigger] runs[i]).0 + runs[i].1 < (#[trigger] runs[j]).0
}

/// How many blocks of `from..upto` are in them.
pub open spec fn blocks_in(runs: Seq<(u64, u64)>, from: int, upto: int) -> nat {
    tally(ISet::new(|b: int| in_runs(runs, b)), from, upto)
}

/// The blocks of cut `e` whose content its upload reads.
pub open spec fn to_read(s: theorem::State, e: int) -> ISet<int> {
    ISet::new(|b: int| s.reads(e, b) && !s.discarded_in(e, b))
}

/// Those of `discards` that would be read if they were not discarded (P65).
pub open spec fn saved(s: theorem::State, e: int, discards: Seq<(u64, u64)>) -> ISet<int> {
    ISet::new(|b: int| in_runs(discards, b) && (s.region.in_cut(e, b) || s.counts_every_block(e)))
}

/// The blocks of maps `maps` that the summaries lead to.
pub open(crate) spec fn found_in(maps: crate::maps::Maps, v: Seq<u64>, of: Seq<usize>) -> ISet<int> {
    ISet::new(|b: int| 0 <= b < maps.blocks && maps.found(v, of, b))
}

/// One of `set` is in word `w` of 64 blocks.
pub open spec fn has_one_of(set: ISet<int>, w: int) -> bool {
    exists|b: int| #[trigger] set.contains(b) && b / 64 == w
}

/// `words` has each word of 64 blocks that has one of `set`, once and in
/// order.
pub open spec fn lists_words(set: ISet<int>, words: Seq<usize>) -> bool {
    &&& forall|i: int, j: int| 0 <= i < j < words.len() ==> #[trigger] words[i] < #[trigger] words[j]
    &&& forall|i: int| 0 <= i < words.len() ==> has_one_of(set, #[trigger] words[i] as int)
    &&& forall|b: int| #[trigger] set.contains(b) ==> words.contains((b / 64) as usize)
}

/// The epochs after cut `number` have map `m`: it is a part of the open map
/// or of a newer held cut's.
pub open spec fn newer_has(r: theorem::Region, number: u64, m: int) -> bool {
    ||| m == r.open || r.also == Some(m)
    ||| exists|j: int| #[trigger] r.held(j) && r.cuts[j].number > number && (m == r.cuts[j].first || r.cuts[j].also == Some(m))
}

/// The blocks that changed after cut `number`'s instant, as those maps say.
pub open spec fn changed_since(r: theorem::Region, number: u64) -> ISet<int> {
    ISet::new(|b: int| r.in_open(b) || exists|j: int| #[trigger] r.held(j) && r.cuts[j].number > number && r.in_cut(j, b))
}

/// The smaller of two numbers.
pub open spec fn least(a: int, b: int) -> int {
    if a < b { a } else { b }
}

impl Parts {
    /// Its maps, one or two.
    pub open(super) spec fn maps(self) -> Seq<usize> {
        match self.also { Some(also) => seq![self.first, also], None => seq![self.first] }
    }
}

impl Read {
    /// As the theorem has it.
    pub open spec fn it(self) -> theorem::Answer {
        match self {
            Read::Unchanged => theorem::Answer::Unchanged,
            Read::Image => theorem::Answer::Image,
            Read::Copy(slot) => theorem::Answer::Copy(slot as int),
            Read::Zero => theorem::Answer::Zero,
        }
    }
}

/// What a slice gives of cut `e` of `s`, block by block (P31, P61, P65): `b`
/// is to be read, or it reads as zeros and is in a run of zeros or in one of
/// discards, or it is in neither and is as in the cut before.
pub open(super) spec fn slices(s: theorem::State, e: int, from: int, upto: int, slice: Slice) -> bool {
    &&& lists(to_read(s, e), slice.blocks@, from, upto)
    &&& are_runs(slice.zeroes@) && are_runs(slice.discards@)
    &&& forall|b: int| #[trigger] in_runs(slice.zeroes@, b) ==> from <= b < upto && s.hole_of(e, b) && !s.region.in_cut(e, b)
    &&& forall|b: int| #[trigger] in_runs(slice.discards@, b) ==> from <= b < upto && s.discarded_in(e, b) && !in_runs(slice.zeroes@, b)
    &&& forall|b: int| from <= b < upto && #[trigger] s.answers(e, b, theorem::Answer::Zero) ==> in_runs(slice.zeroes@, b) || in_runs(slice.discards@, b)
    &&& slice.discard_saved == tally(saved(s, e, slice.discards@), from, upto)
}

impl<R: Region> CutState<R> {
    /// **What a reader of a region gets**, that finishes nothing (P4): the state
    /// that lies in it, of its version, and in memory the index and the free
    /// slots as the records have them, and nothing else.
    pub open(super) spec fn is_read_from(&self, region: R, size: u64, bound: u64) -> bool {
        &&& self.over_region() == region && self.laid_out() && self.indexed() && self.versioned(self.words())
        &&& self.blocks == size as int / 4096 && self.capacity == self.words()[at::RECORDS as int] && self.bound == bound
        &&& !self.is_cache() && self.discards is None && self.replaced == 0
    }

    /// The discards that are noted in memory, map by map: none without a
    /// plane.
    pub open(super) spec fn noted_discards(&self) -> Seq<ISet<int>> {
        discards_in(self.blocks as int, self.discards)
    }

    /// The theorem's state as a read of a cut sees it: the region, whether the
    /// volume is a `cache` one, and the discards.
    pub open(super) spec fn looks(&self) -> theorem::State {
        theorem::State { discards: self.noted_discards(), ..self.seen(self.words()) }
    }

    /// The summary of each map of discards names each of its words that is not
    /// zero, as those of the region's do: so a list misses none.
    pub open(super) spec fn plane_summed(&self) -> bool {
        self.discards matches Some(plane) ==> forall|m: int, i: int| 0 <= m < MAPS && 0 <= i < maps_of(self.blocks as int).bits
            ==> #[trigger] maps_of_plane(self.blocks as int).noted(crate::region::Words::view(&plane), m, i)
    }

    /// What the lists of a cut ask for.
    pub open(super) spec fn listable(&self) -> bool {
        self.ready() && self.summed(self.words()) && self.plane_fits() && self.plane_summed()
    }

    /// Every record is in a slot that the answer of a read has room for: 32
    /// bits, as the copies file's slots have. A change records no copy past it
    /// ([`stopped_at`]).
    pub open(super) spec fn in_reach(&self) -> bool {
        forall|k: int| u32::MAX < k < self.capacity ==> (#[trigger] self.region_in(self.words()).records[k]).block is None
    }

    /// The blocks of the volume, by their number.
    pub open(super) spec fn volume(&self) -> int {
        self.blocks as int
    }

    /// The blocks of the volume that cut `e` holds: every one if it counts
    /// them all, and else those that changed in its epochs.
    pub open(super) spec fn holds_blocks(&self, e: int) -> ISet<int> {
        ISet::new(|b: int| 0 <= b < self.blocks && (self.looks().counts_every_block(e) || self.looks().region.in_cut(e, b)))
    }

    /// Those that it holds as discarded.
    pub open(super) spec fn discarded_blocks(&self, e: int) -> ISet<int> {
        ISet::new(|b: int| self.looks().discarded_in(e, b))
    }

    /// What its upload carries (P31): both.
    pub open(super) spec fn carried(&self, e: int) -> ISet<int> {
        self.holds_blocks(e).union(self.discarded_blocks(e))
    }

    /// The blocks that a look through `maps` finds in the region or among the
    /// discards.
    pub open(super) spec fn either_found(&self, maps: Seq<usize>) -> ISet<int> {
        let changed = found_in(self.maps.inner(), self.words(), maps);
        match self.discards {
            Some(plane) => changed.union(found_in(self.dmaps.inner(), crate::region::Words::view(&plane), maps)),
            None => changed,
        }
    }

    /// **A slice of cut `e`** from `from` on (P31, P60, P61, P65): everything
    /// up to the next one, or up to the volume's end. If there is a next one,
    /// this one is full, and it begins later.
    pub open(super) spec fn is_slice(&self, e: int, from: int, limit: usize, slice: Slice) -> bool {
        let upto = match slice.next { Some(next) => next as int, None => self.blocks as int };
        let named = slice.blocks.len() + blocks_in(slice.discards@, from, upto);
        &&& slices(self.looks(), e, from, upto, slice)
        &&& named <= at_most(limit) && slice.zeroes.len() <= 256
        &&& forall|j: int| 0 <= j < slice.zeroes.len() ==> self.is_whole_run_of_zeros(e, #[trigger] slice.zeroes@[j])
        &&& slice.next is Some ==> from < upto < self.blocks && (named == at_most(limit) || slice.zeroes.len() == 256)
    }

    /// P61: it ends only at a block of the cut's map, at one that is in no
    /// hole, or at the volume's end.
    pub open(super) spec fn is_whole_run_of_zeros(&self, e: int, run: (u64, u64)) -> bool {
        let (r, end) = (self.region_in(self.words()), run.0 + run.1);
        end <= self.blocks && (end == self.blocks || r.in_cut(e, end) || !r.in_hole(end))
    }
}

/// The same of this plane.
pub(super) open(super) spec fn discards_in(blocks: int, plane: Option<discard::Plane>) -> Seq<ISet<int>> {
    Seq::new(4, |m: int| ISet::new(|b: int| 0 <= b < blocks
        && (plane matches Some(plane) && maps_of_plane(blocks).has(crate::region::Words::view(&plane), m, b))))
}

/// The maps of the discards: those of the region, from word 0 on.
pub open(crate) spec fn maps_of_plane(blocks: int) -> crate::maps::Maps {
    crate::maps::Maps { base: 0, ..maps_of(blocks) }
}

/// The status's figures (P40, P48, P65), of a state with these free slots.
pub open(super) spec fn figures_of<R: Region>(state: &CutState<R>, figures: Figures) -> bool {
    let v = state.words();
    &&& figures.held == how_many(state.region_in(v))
    &&& figures.copied == least((state.capacity - state.free_records.len()) * 4096, u64::MAX as int)
    &&& figures.bound == least(state.bound as int, state.capacity * 4096)
    &&& figures.abandoned == count_of(v[at::ABANDONED as int]) && figures.replaced == state.replaced
    &&& figures.holes == match state.holes_base { Some(base) => holes_of(v[base as int]), None => Holes::None }
    &&& figures.hole_chunks == match state.holes_base { Some(base) => v[base + 1], None => 0 }
}

// ---- a discard ----

impl<R: Region> CutState<R> {
    /// `before` with these defects to plant, and nothing else another.
    pub open(super) spec fn is_planted(&self, before: &Self, more: MoreMutants) -> bool {
        *self == (CutState { more, ..*before })
    }

    /// **A discard of `count` blocks from `first` on** (P34, P51, P64): `noted`
    /// is how many it noted, those of its range that lie in the volume, whether
    /// they were noted before or not, and none in a `cache` volume's state. The
    /// open map's first part has them as discarded then. No other map notes
    /// another block, no word of the region is another, and nothing else in
    /// memory is. It is the model's step (`World::discard`).
    pub open(super) spec fn noted_more(&self, before: &Self, first: int, count: int, noted: int) -> bool {
        let (end, open) = (before.end_of(first, count), before.region_in(before.words()).open);
        &&& self.plane_moved(before)
        &&& noted == if before.is_cache() || end <= first { 0 } else { end - first }
        &&& self.noted_discards() == if noted == 0 { before.noted_discards() } else {
            before.noted_discards().update(open, before.noted_discards()[open].union(ISet::new(|b: int| first <= b < end)))
        }
        &&& forall|s: theorem::State| #[trigger] before.rests(s) ==> self.rests(alive(s, true).discard(first, end).state)
    }
}

impl<R: Region> CutState<R> {
    /// **Every discard went** (P64), of every map, whatever cuts are held: the
    /// open map's and each cut's. Nothing else is another.
    pub open(super) spec fn forgot_all(&self, before: &Self) -> bool {
        let none = Seq::new(MAPS as nat, |m: int| ISet::<int>::empty());
        &&& *self == before.no_discards() && self.noted_discards() == none
        &&& forall|s: theorem::State| #[trigger] before.rests(s) ==> self.rests(theorem::State { discards: none, ..s })
    }
}

// ---- a promotion ----

/// Entry `e` is the cut that a promotion waits for, and has this number.
pub open(super) spec fn is_waited_for(r: theorem::Region, number: u64, e: int) -> bool {
    &&& is_numbered(r, number, e)
    &&& if r.is_whole(e) {
        forall|o: int| #[trigger] r.held(o) && r.is_whole(o) ==> number <= r.cuts[o].number
    } else {
        r.is_last(e) && lo_after(r) < r.whole && forall|o: int| #[trigger] r.held(o) ==> !r.is_whole(o)
    }
}

/// The `lo` of a cut frozen now.
pub open(super) spec fn lo_after(r: theorem::Region) -> nat {
    match r.newest(|i: int| true) { Some(i) => r.cuts[i].number, None => r.open_lo }
}

impl<R: Region> CutState<R> {
    /// **P66, the cut that a promotion waits for**: the oldest held one that
    /// counts the whole volume, or the newest held where only the open epoch
    /// does. So where there is none, no held cut counts it, and the open epoch
    /// does only if no cut is held.
    pub open(super) spec fn waits_for(&self, named: Option<u64>) -> bool {
        let r = self.region_in(self.words());
        if named is Some {
            exists|number: u64, e: int| #[trigger] is_waited_for(r, number, e) && named == Some(number)
        } else {
            (forall|o: int| #[trigger] r.held(o) ==> !r.is_whole(o)) && (lo_after(r) < r.whole ==> r.none_held())
        }
    }

    /// No cut is held, and the next one would count the whole volume: the open
    /// map is to get every block (P67).
    pub open(super) spec fn is_to_fill(&self) -> bool {
        let r = self.region_in(self.words());
        r.none_held() && r.open_lo < r.whole
    }

    /// **Between two stores of that**, and after them: some blocks of the
    /// volume are in the open map more, `reached` says which. The other maps
    /// have the blocks that they had, and every word of the region that is not
    /// one of the open map's, their summaries among them, is as it was (P67,
    /// P70).
    pub open(super) spec fn filling(&self, v: Seq<u64>, reached: spec_fn(int) -> nat) -> bool {
        &&& v.len() == self.words().len() && self.summed(v)
        &&& maps_of(self.blocks as int).only(self.words(), v, self.region_in(self.words()).open, self.region_in(self.words()).open)
        &&& self.region_in(v) == self.region_in(self.words()).setting(ISet::new(|b: int| 0 <= b < self.blocks), reached)
    }

    /// The region's rule allows all of that. `a_fill_keeps_the_rule` in
    /// `proof.rs`: it keeps the rule of the theorem.
    pub open(super) spec fn may_fill(&self) -> bool {
        self.is_to_fill() ==> forall|v: Seq<u64>, reached: spec_fn(int) -> nat| #[trigger] self.filling(v, reached) ==> (self.over_region().rule())(v)
    }

    /// **P67, P70, once it is done**: the open map has every block if it was to
    /// get them, and else no word is another. What the state is in memory is as
    /// it was, so what is discarded, the cuts replaced and the kind of volume
    /// too. A state at rest is at rest after it.
    pub open(super) spec fn filled(&self, before: &Self) -> bool {
        &&& *self == (CutState { region: self.region, ..*before }) && self.beside_same(before)
        &&& if before.is_to_fill() { before.filling(self.words(), done()) } else { self.words() == before.words() }
        &&& forall|s: theorem::State| #[trigger] before.rests(s) ==> self.rests(theorem::State { region: self.region_in(self.words()), ..s })
    }

    /// **P69: whether whole cuts are vouched for**: the state has a word for it,
    /// one of version 3 or 4, and that is not 0.
    pub open(super) spec fn is_vouched(&self) -> bool {
        self.holes_base matches Some(base) && self.words()[base as int] != 0
    }

    /// The words once the word says so, or does not. Only 0 and
    /// `NO_HOLES_VOUCHED` are ever changed into each other: a word that tells of
    /// a hole set, held or dropped, stays, and so does one that says already
    /// what it is to say.
    pub open(super) spec fn vouched_as(&self, vouched: bool) -> Seq<u64> {
        match self.holes_base {
            Some(base) if vouched && self.words()[base as int] == 0 => self.words().update(base as int, NO_HOLES_VOUCHED),
            Some(base) if !vouched && self.words()[base as int] == NO_HOLES_VOUCHED => self.words().update(base as int, 0),
            _ => self.words(),
        }
    }

    /// The region's rule allows that one store, if there is one.
    pub open(super) spec fn may_vouch(&self, vouched: bool) -> bool {
        self.vouched_as(vouched) == self.words() || (self.over_region().rule())(self.vouched_as(vouched))
    }

    /// **P69, P70: it is said.** That word alone may be another, and nothing in
    /// memory is. What the region means to the theorem is the same, the hole
    /// set too, so whatever was so before is so after it.
    pub open(super) spec fn said(&self, before: &Self, vouched: bool) -> bool {
        &&& *self == (CutState { region: self.region, ..*before }) && self.beside_same(before)
        &&& self.words() == before.vouched_as(vouched) && self.region_in(self.words()) == before.region_in(before.words())
        &&& forall|s: theorem::State| #[trigger] before.rests(s) ==> self.rests(s)
    }
}

} // verus!
