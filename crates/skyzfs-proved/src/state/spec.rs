//! What the cut state does: the specification, apart from its proofs
//! (`proof.rs`) and from the code (`state.rs`).
//!
//! **So far it is of five things**: where everything lies in the region,
//! what a begin leaves there, which region a start takes up, which records
//! are freed, and what a part of a change does. The rest
//! follows (`docs/fip-0001-stage2-model.md`, "the note"; `TRUSTED.md` has
//! what the verifier does not look at yet). The rules P1 to P70 are those
//! of the note's §3.1.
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
//! - **`region_of`** reads the words as the region of the theorem of the
//!   held cuts ([`crate::cuts::spec`]). A begin leaves one that the theorem
//!   may begin with: `begun_as_the_theorem_asks` in `proof.rs`.

use super::*;
#[cfg(verus_keep_ghost)]
use crate::{
    cuts::{
        model::done,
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

} // verus!
