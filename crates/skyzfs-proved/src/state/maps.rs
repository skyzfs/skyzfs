//! The maps of changed blocks (design §5.2), behind what the cut state
//! asks of them.
//!
//! The protocol in `state.rs` names a map by its number, below
//! [`MAPS`], and asks of it six things, never how it is laid out:
//! whether a block is in it (`Maps::contains`), to put a block in it
//! ([`Maps::insert`]), to move all of one map into another
//! ([`proved::Maps::move_into`]), to clear one ([`proved::Maps::clear`]), what a pass
//! over one costs ([`Maps::weight`]), and the blocks in some maps, in
//! order ([`Maps::blocks`]), some of them from a block on
//! ([`Maps::blocks_from`]), or the first of them in a range of blocks
//! ([`Maps::first_in`]). A freeze and a taking only rename maps (the
//! word of the count names the open map, a cut's map word its parts),
//! so they do not reach in here. What the protocol relies on, at every
//! store a death can follow, is all a layout has to keep:
//!
//! - after `insert` returns, the block is in the map, and every later
//!   pass over the map (a move, a clearing, a listing) finds it;
//! - during `move_into(from, to)`, a block in either map before is in
//!   one of them after each store; at the end it is in `to`, and `from`
//!   is empty, so that a move a death interrupted is finished by doing
//!   it again;
//! - `clear` is for a map that nothing names; one a death left partly
//!   cleared is finished by clearing it again.
//!
//! # Where the code is
//!
//! The layout (a bit for each block, with a summary before it) and every
//! function that stores into a map are in [`crate::maps`], whose
//! `spec.rs` states the guarantees above and more, function by function,
//! and Verus proves them (FIP-0001). [`Maps`] here gives that code the
//! cut state's [`Region`], counts what a pass over a map costs
//! ([`Maps::weight`]), and has the listings, which read through the
//! proved functions: [`Maps::set_words`], [`Maps::blocks`] and
//! [`Maps::blocks_from`]. All of it is proved: `state/spec.rs` says what a
//! listing has (`lists`, `lists_first`, `lists_words`).
//!
//! The proofs ask one thing of the callers, that the region holds the
//! maps. What they assume besides is in `TRUSTED.md`. The module is public
//! for its tests, which are in `skyzfs-local`.
//!
//! # A layout in proportion to a cache (M3; design goal 9)
//!
//! The flat layout is in proportion to the volume. Behind a cache much
//! smaller than the volume (M3's `cache` policy), the blocks that can be
//! in any map are at most the blocks written since the oldest held
//! cut's instant, which are local; so a layout in proportion to the
//! cache is a pool of chunks (a word of bits for 64 blocks, say, or a
//! few) shared by the maps, sized by the cache, and for each map a
//! directory from a chunk's place in the volume to a chunk of the pool,
//! itself a table sized by the pool (a flat directory for a hundred TiB
//! would be as large as the maps it saves). It keeps the guarantees
//! above as follows: `insert` takes a clean chunk from the pool and
//! names it in the directory in one store, before it sets the bit; a
//! move hands a chunk over by renaming its directory entry in one store
//! when `to` has none at that place, and otherwise sets the bits in
//! `to`'s chunk before it frees `from`'s; `clear` frees the chunks after
//! it has cleared their entries. None of that changes the protocol.
//!
//! What changes is the pool running out. A chunk counted as changed
//! whole (a directory entry with no bits) costs no chunk and keeps a
//! held cut's map a superset of its changes, which is safe for what is
//! uploaded. Two rules of `state.rs` then need care, and are where the
//! death-safety argument changes: the open map must stay exact, since a
//! block in it is one that needs no copy (a block counted in it wrongly
//! would be overwritten uncopied); and a record's `lo` is taken from the
//! newest held map that holds the block, as the epoch its content
//! dates from, which a map that only may hold it does not say (it would
//! have to fall through to the next exact map below, or to 0). So with
//! a pool that can run out, the open map gets chunks first, a held map
//! gives up chunks by counting them whole, and the copy rule reads
//! exactness from the directory. Until M3 the store holds the whole
//! volume, and this layout is enough; the region's format version is
//! what lets M3 change it.

use vstd::prelude::*;

use super::{Region, MAPS};
use crate::maps::{self as proved, take_lowest};
#[cfg(verus_keep_ghost)]
use {
    super::{lists::*, spec::*},
    crate::maps::{proof::no_bits, spec::words_of},
};

const _: () = assert!(MAPS == proved::MAPS);

verus! {

/// The maps in a region: see the [module documentation](self).
#[derive(Debug, Clone, Copy)]
pub struct Maps(pub(super) proved::Maps);

impl Maps {
    /// The maps of [`crate::maps`] that these are.
    pub open(super) spec fn inner(&self) -> proved::Maps {
        self.0
    }

    /// The words every map takes in the region, for a volume of `blocks`
    /// blocks.
    pub fn words(blocks: u64) -> (words: usize)
        requires usize::BITS == 64,
        ensures words == words_of(blocks as int),
    {
        proved::Maps::words(blocks)
    }

    /// The maps of a volume of `blocks` blocks, from word `base` of the
    /// region on.
    pub fn new(base: u32, blocks: u64) -> (maps: Self)
        requires usize::BITS == 64,
        ensures maps.inner().made(base as int, blocks as int),
    {
        Self(proved::Maps::new(base, blocks))
    }

    /// Its bits can be counted in 64 bits (A12).
    pub open(crate) spec fn small(&self) -> bool {
        self.inner().wf() && self.inner().summary < 0x100_0000_0000_0000
    }

    /// What a pass over map `map` costs, in words visited.
    pub fn weight<R: Region>(&self, region: &R, map: usize) -> (weight: u64)
        requires map < MAPS, self.inner().fits(region.view().len()), self.small(),
        ensures weight == weight_of(self.inner(), region.view(), map as int),
    {
        let mut weight: u64 = 0;
        let mut i: usize = 0;
        while i < self.0.summary_words()
            invariant
                map < MAPS, self.inner().fits(region.view().len()), self.small(), i <= self.inner().summary,
                weight == weight_to(self.inner(), region.view(), map as int, i as int), weight <= 64 * i,
            decreases self.inner().summary - i,
        {
            weight += self.0.summary_word(region, map, i).count_ones() as u64;
            i += 1;
        }
        weight
    }
}

// What passes a call on to [`crate::maps`], and the listings. A list goes by
// looks ([`proved::Maps::first_in`]): each begins after the last block found.
impl Maps {
    /// Put block `block` in map `map`.
    pub fn insert<R: Region>(&self, region: &mut R, map: usize, block: u64)
        requires
            self.inner().fits(old(region).view().len()),
            forall|v: Seq<u64>| #[trigger] self.inner().inserting(old(region).view(), v, map as int, block as int) ==> (old(region).rule())(v),
        ensures
            final(region).rule() == old(region).rule() && final(region).rest() == old(region).rest(),
            self.inner().inserted(old(region).view(), final(region).view(), map as int, block as int),
    {
        self.0.insert(region, map, block);
    }

    /// Put blocks `first..first + count` in map `map`. For a map nothing
    /// names yet (a state being begun, M2.3).
    pub fn insert_range<R: Region>(&self, region: &mut R, map: usize, first: u64, count: u64)
        requires
            self.inner().fits(old(region).view().len()),
            forall|v: Seq<u64>| #[trigger] self.inner().inserting_range(old(region).view(), v, map as int, first as int,
                self.inner().up_to(first + count)) ==> (old(region).rule())(v),
        ensures
            final(region).rule() == old(region).rule() && final(region).rest() == old(region).rest(),
            self.inner().inserted_range(old(region).view(), final(region).view(), map as int, first as int, self.inner().up_to(first + count)),
    {
        self.0.insert_range(region, map, first, count);
    }

    /// The words of map `map` that its summary says may be set.
    pub fn noted_words<R: Region>(&self, region: &R, map: usize) -> (words: Vec<usize>)
        requires self.inner().fits(region.view().len()),
        ensures self.inner().lists_names(region.view(), map as int, words@),
    {
        self.0.noted_words(region, map)
    }

    /// Store `value` as word `word` of map `map`.
    pub fn put_word<R: Region>(&self, region: &mut R, map: usize, word: usize, value: u64)
        requires
            self.inner().fits(old(region).view().len()),
            forall|v: Seq<u64>| #[trigger] self.inner().changing(old(region).view(), v, map as int,
                self.inner().putting(old(region).view(), map as int, word as int, value)) ==> (old(region).rule())(v),
        ensures
            final(region).rule() == old(region).rule() && final(region).rest() == old(region).rest(),
            self.inner().put(old(region).view(), final(region).view(), map as int, word as int, value),
    {
        self.0.put_word(region, map, word, value);
    }

    /// Take blocks `first..first + count` out of map `map`.
    pub fn remove_range<R: Region>(&self, region: &mut R, map: usize, first: u64, count: u64)
        requires
            self.inner().fits(old(region).view().len()),
            forall|v: Seq<u64>| #[trigger] self.inner().removing_range(old(region).view(), v, map as int, first as int,
                self.inner().up_to(first + count)) ==> (old(region).rule())(v),
        ensures
            final(region).rule() == old(region).rule() && final(region).rest() == old(region).rest(),
            self.inner().removed_range(old(region).view(), final(region).view(), map as int, first as int, self.inner().up_to(first + count)),
    {
        self.0.remove_range(region, map, first, count);
    }

    /// The first block in any of `maps` in `from..until`, or `None`
    /// where there is none ([`proved::Maps::first_in`]).
    pub fn first_in<R: Region>(&self, region: &R, maps: &[usize], from: u64, until: u64) -> (first: Option<u64>)
        requires self.inner().fits(region.view().len()),
        ensures self.inner().is_first(region.view(), maps@, from as int, self.inner().up_to(until as int), first),
    {
        self.0.first_in(region, maps, from, until)
    }

    /// The first block in any of `maps` from `from` on, or `None` where
    /// there is none up to the volume's end.
    pub(super) fn next_in<R: Region>(&self, region: &R, maps: &[usize], from: u64) -> (first: Option<u64>)
        requires self.inner().fits(region.view().len()),
        ensures is_next(found_in(self.inner(), region.view(), maps@), from as int, first),
    {
        self.0.first_in(region, maps, from, self.0.blocks())
    }

    /// The word of the first block in any of `maps` in `from..until`, and a
    /// bit for each block of it that they have from `from` on; no bit of the
    /// last word before `until`, the end of a word or of the volume, where
    /// there is none.
    pub(super) fn next_word<R: Region>(&self, region: &R, maps: &[usize], from: u64, until: u64) -> (next: (u64, u64))
        requires
            self.inner().fits(region.view().len()), from < until <= self.inner().block_count(),
            until % 64 == 0 || until == self.inner().block_count(),
        ensures has_next(found_in(self.inner(), region.view(), maps@), from as int, next), from / 64 <= next.0 <= (until - 1) / 64,
    {
        proof { no_bits(); }
        match self.0.first_in(region, maps, from, until) {
            Some(first) => (first / 64, self.0.rest_of_word(region, maps, first)),
            None => ((until - 1) / 64, 0),
        }
    }

    /// The words set in any of `maps`, in order: a word `w` holds blocks
    /// `64 w .. 64 w + 64`.
    pub fn set_words<R: Region>(&self, region: &R, maps: &[usize]) -> (words: Vec<usize>)
        requires usize::BITS == 64, self.inner().fits(region.view().len()),
        ensures lists_words(found_in(self.inner(), region.view(), maps@), words@),
    {
        let ghost set = found_in(self.inner(), region.view(), maps@);
        let mut words: Vec<usize> = Vec::new();
        let mut from: u64 = 0;
        proof { use_type_invariant(&self.0); }
        loop
            invariant
                usize::BITS == 64, self.inner().fits(region.view().len()), set == found_in(self.inner(), region.view(), maps@),
                words_below(set, words@, from as int),
            decreases u64::MAX - from,
        {
            let Some(block) = self.next_in(region, maps, from) else {
                proof { assert(ISet::new(|b: int| set.contains(b) && b < from) =~= set); }
                return words;
            };
            let word = block / 64;
            proof { word_listed(set, words@, from as int, block); }
            words.push(word as usize);
            from = (64 * word).saturating_add(64);
        }
    }

    /// The blocks in any of `maps` from block `from` on, in order, at
    /// most `limit` of them (at least one); and the block after them in
    /// the maps, or `None` where there is none. A pass visits only the
    /// summary from `from` on and the words it names, until the limit.
    pub fn blocks_from<R: Region>(&self, region: &R, maps: &[usize], from: u64, limit: usize) -> (list: (Vec<u64>, Option<u64>))
        requires self.inner().fits(region.view().len()),
        ensures lists_first(found_in(self.inner(), region.view(), maps@), from as int, self.inner().block_count(), limit, (list.0@, list.1)),
    {
        let ghost set = found_in(self.inner(), region.view(), maps@);
        let end = self.0.blocks();
        let mut blocks: Vec<u64> = Vec::new();
        let mut at = from;
        while at < end
            invariant
                self.inner().fits(region.view().len()), set == found_in(self.inner(), region.view(), maps@), end == self.inner().block_count(),
                from <= at, at <= end || at == from, blocks.len() <= at_most(limit), lists(set, blocks@, from as int, at as int),
            decreases end - at,
        {
            let next = self.next_word(region, maps, at, end);
            match list_word(&mut blocks, next, limit, end, Ghost(set), Ghost(from as int), Ghost(at as int)) {
                Ok(after) => at = after,
                Err(block) => return (blocks, Some(block)),
            }
        }
        (blocks, None)
    }

    /// The blocks in any of `maps`, in order.
    pub fn blocks<R: Region>(&self, region: &R, maps: &[usize]) -> (blocks: Vec<u64>)
        requires usize::BITS == 64, self.inner().fits(region.view().len()),
        ensures lists(found_in(self.inner(), region.view(), maps@), blocks@, 0, self.inner().block_count()),
    {
        let list = self.blocks_from(region, maps, 0, usize::MAX);
        proof { if let Some(next) = list.1 { list_is_short(list.0@, 0, next as int); } }
        list.0
    }
}

/// The blocks of `next`, a word and its bits, go into `blocks`, which has
/// those before them. The block after the word, or `end`, that of the
/// volume; or the first block that `limit` leaves no room for.
pub(super) fn list_word(blocks: &mut Vec<u64>, next: (u64, u64), limit: usize, end: u64, Ghost(set): Ghost<ISet<int>>, Ghost(from): Ghost<int>, Ghost(at): Ghost<int>) -> (after: Result<u64, u64>)
    requires
        0 <= from <= at < end, old(blocks).len() <= at_most(limit), lists(set, old(blocks)@, from, at), has_next(set, at, next), at / 64 <= next.0 <= (end - 1) / 64,
        forall|b: int| #[trigger] set.contains(b) ==> b < end,
    ensures match after {
        Ok(after) => at < after <= end && final(blocks).len() <= at_most(limit) && lists(set, final(blocks)@, from, after as int),
        Err(next) => lists_first(set, from, end as int, limit, (final(blocks)@, Some(next))),
    },
{
    let (word, mut bits) = next;
    let ghost mut at = at;
    while bits != 0
        invariant
            0 <= from <= at <= end, at <= 64 * word + 64, word <= (end - 1) / 64, blocks.len() <= at_most(limit), lists(set, blocks@, from, at),
            has_next(set, at, (word, bits)), forall|b: int| #[trigger] set.contains(b) ==> b < end,
        decreases bits,
    {
        let (lowest, others) = take_lowest(bits);
        let block = 64 * word + lowest as u64;
        proof { lowest_next(set, at, word, bits, lowest as int, others); list_goes_on(set, blocks@, from, at, block); }
        if blocks.len() >= limit && !blocks.is_empty() {
            return Err(block);
        }
        blocks.push(block);
        bits = others;
        proof { at = block + 1; }
    }
    proof { no_bits(); none_below(set, at, (word, bits), 64); }
    if word < (end - 1) / 64 { Ok(64 * word + 64) } else { Ok(end) }
}

} // verus!
