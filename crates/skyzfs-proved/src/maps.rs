//! The maps of changed blocks (`docs/skyzfs-design.md` §5.2): their
//! layout, and every function that stores into one or that a pass over
//! one relies on. Proved. What they do is stated in [`spec`], function
//! by function; the store calls them through `state/maps.rs` of
//! `skyzfs-local`, which says what the protocol asks of the maps.
//!
//! # This layout: flat
//!
//! A map is a bit for each block of the volume, in 64-bit words, with a
//! summary before it: a bit for each of its words that may be non-zero.
//! The summary's bit is stored before the word's, so it is never short
//! of a word that is set. A move and a clearing visit only the words the
//! summary names, so a pass costs the words set, not the volume; the
//! summary itself is a sixty-fourth of the map, read whole by a pass. A
//! move sets each word in `to` (its summary first) before it clears the
//! word in `from`, and clears `from`'s summary last. For a TiB at 4 KiB
//! blocks a map is 32 MiB and its summary 512 KiB.
//!
//! # What a caller must see to
//!
//! One precondition: **the region holds the maps** ([`Maps::end`] words
//! at least). Everything else is checked, and a map, a block or a word
//! out of range changes nothing. [`Maps::new`] and [`Maps::words`] ask
//! for a `usize` of 64 bits, which the crate asserts when it is
//! compiled.
//!
//! Each function that stores also requires that the region's rule
//! ([`crate::region`]) allows every state that `spec` gives it between
//! two stores. That asks nothing of a caller that is not verified: it has
//! no rule of its own, and the function is proved for them all. And each
//! promises that what the region keeps beside its words
//! ([`Region::Rest`]) is as it was.
//!
//! Three obligations are not preconditions: a map that is cleared is one
//! that nothing names; the words given to [`Maps::move_words`] and
//! [`Maps::clear_words`] include every word of the map that is not zero; and
//! the summary of the map given to [`Maps::insert`] names every such word
//! already. The cut state's proofs show the three for it, and in the product
//! nothing else calls these. For a caller from outside, no proof covers them.

use vstd::prelude::*;

use crate::region::{Region, Words};

pub(crate) mod proof;
pub mod spec;

#[cfg(verus_keep_ghost)]
use {proof::*, spec::*};

verus! {

/// The maps in a region: one for each of three held cuts, and the open
/// map.
pub const MAPS: usize = 4;

/// The maps' layout in a region: see the [module documentation](self).
#[derive(Debug, Clone, Copy)]
pub struct Maps {
    /// Where the first map's summary lies.
    pub(crate) base: usize,
    /// A map's summary, in words.
    pub(crate) summary: usize,
    /// A map's bits, in words.
    pub(crate) bits: usize,
    pub(crate) blocks: u64,
}

impl Maps {
    #[verifier::type_invariant]
    pub(crate) open(crate) spec fn wf(&self) -> bool {
        &&& self.bits == (self.blocks + 63) / 64
        &&& self.summary == (self.bits + 63) / 64
        &&& self.base + MAPS * self.stride() + 64 <= usize::MAX
    }

    /// The words of one map for a volume of `blocks` blocks: its
    /// summary, then its bits.
    fn shape(blocks: u64) -> (shape: (usize, usize))
        requires usize::BITS == 64,
        ensures shape.1 == (blocks + 63) / 64, shape.0 == (shape.1 + 63) / 64,
    {
        let bits = blocks / 64 + if blocks.is_multiple_of(64) { 0 } else { 1 };
        let summary = bits / 64 + if bits.is_multiple_of(64) { 0 } else { 1 };
        (summary as usize, bits as usize)
    }

    /// The words every map takes in the region, for a volume of `blocks`
    /// blocks.
    pub fn words(blocks: u64) -> (words: usize)
        requires usize::BITS == 64,
        ensures words == words_of(blocks as int),
    {
        let (summary, bits) = Self::shape(blocks);
        MAPS * (summary + bits)
    }

    /// The maps of a volume of `blocks` blocks, from word `base` of the
    /// region on.
    pub fn new(base: u32, blocks: u64) -> (maps: Self)
        requires usize::BITS == 64,
        ensures maps.made(base as int, blocks as int),
    {
        let (summary, bits) = Self::shape(blocks);
        Self { base: base as usize, summary, bits, blocks }
    }

    /// The word after the last map: what a region must hold.
    pub fn end(&self) -> (end: usize)
        ensures end == self.at(MAPS as int, 0),
    {
        proof { use_type_invariant(self); }
        self.base + MAPS * (self.summary + self.bits)
    }

    /// The blocks of the volume.
    pub fn blocks(&self) -> (blocks: u64)
        ensures blocks == self.block_count(),
    {
        self.blocks
    }

    /// The words of a map's summary.
    pub fn summary_words(&self) -> (words: usize)
        ensures words == self.summary_len(),
    {
        self.summary
    }

    fn summary_base(&self, map: usize) -> (at: usize)
        requires map < MAPS,
        ensures at == self.at(map as int, 0), at + self.stride() + 64 <= usize::MAX,
    {
        proof { use_type_invariant(self); self.layout(map as int); }
        self.base + map * (self.summary + self.bits)
    }

    fn bits_base(&self, map: usize) -> (at: usize)
        requires map < MAPS,
        ensures at == self.at(map as int, self.summary as int), at + self.bits + 64 <= usize::MAX,
    {
        self.summary_base(map) + self.summary
    }

    /// Whether block `block` is in map `map`.
    pub fn contains<R: Words>(&self, region: &R, map: usize, block: u64) -> (is_in: bool)
        requires self.fits(region.view().len()),
        ensures is_in == self.contained(region.view(), map as int, block as int),
    {
        proof { use_type_invariant(self); self.layout(map as int); }
        map < MAPS && block < self.blocks
            && region.load(self.bits_base(map) + (block / 64) as usize) & (1u64 << (block % 64)) != 0
    }

    /// Word `word` of map `map`: blocks `64 word .. 64 word + 64`.
    pub fn word<R: Words>(&self, region: &R, map: usize, word: usize) -> (bits: u64)
        requires self.fits(region.view().len()),
        ensures bits == self.word_or_none(region.view(), map as int, word as int),
    {
        proof { self.layout(map as int); }
        if map < MAPS && word < self.bits { region.load(self.bits_base(map) + word) } else { 0 }
    }

    /// Word `word` of map `map`'s summary: which of words `64 word ..
    /// 64 word + 64` may be set.
    pub fn summary_word<R: Words>(&self, region: &R, map: usize, word: usize) -> (names: u64)
        requires self.fits(region.view().len()),
        ensures names == self.summary_or_none(region.view(), map as int, word as int),
    {
        proof { self.layout(map as int); }
        if map < MAPS && word < self.summary { region.load(self.summary_base(map) + word) } else { 0 }
    }

    /// Note word `word` of map `map` in its summary.
    fn note_word<R: Region>(&self, region: &mut R, map: usize, word: usize)
        requires
            self.fits(old(region).view().len()), map < MAPS, word < self.bits,
            forall|v: Seq<u64>| #[trigger] self.noting(old(region).view(), v, map as int, word as int) ==> (old(region).rule())(v),
        ensures
            final(region).rule() == old(region).rule(),
            final(region).rest() == old(region).rest(),
            self.noting(old(region).view(), final(region).view(), map as int, word as int),
    {
        proof { use_type_invariant(self); self.set_name(region.view(), map as int, word as int); }
        let at = self.summary_base(map) + word / 64;
        let summary = region.load(at);
        let one = 1u64 << (word % 64);
        if summary & one == 0 {
            region.store(at, summary | one);
        }
    }

    /// Add the blocks of `mask` to word `word` of map `map`: its
    /// summary first, so that a pass never misses a word.
    fn add<R: Region>(&self, region: &mut R, map: usize, word: usize, mask: u64)
        requires
            self.fits(old(region).view().len()), map < MAPS, word < self.bits, mask != 0,
            forall|v: Seq<u64>| #[trigger] self.changing(old(region).view(), v, map as int,
                self.with(old(region).view(), map as int, only_word(word as int, mask))) ==> (old(region).rule())(v),
        ensures
            final(region).rule() == old(region).rule(),
            final(region).rest() == old(region).rest(),
            self.changed(old(region).view(), final(region).view(), map as int,
                self.with(old(region).view(), map as int, only_word(word as int, mask))),
    {
        let ghost (v0, m) = (region.view(), map as int);
        let ghost to = self.with(v0, m, only_word(word as int, mask));
        proof {
            use_type_invariant(self);
            self.layout(m);
            or_zero();
            assert forall|v: Seq<u64>| #[trigger] self.noting(v0, v, m, word as int) implies self.changing(v0, v, m, to) by {}
        }
        self.note_word(region, map, word);
        let at = self.bits_base(map) + word;
        let bits = region.load(at);
        proof {
            assert(bits == self.word_of(region.view(), m, word as int));
            self.set_word(region.view(), m, word as int, bits | mask);
            assert(self.changing(v0, region.view().update(at as int, bits | mask), m, to));
        }
        if bits | mask != bits {
            region.store(at, bits | mask);
        }
    }

    /// Put block `block` in map `map`: its summary first, so that a pass
    /// never misses a word.
    pub fn insert<R: Region>(&self, region: &mut R, map: usize, block: u64)
        requires
            self.fits(old(region).view().len()),
            forall|v: Seq<u64>| #[trigger] self.inserting(old(region).view(), v, map as int, block as int) ==> (old(region).rule())(v),
        ensures
            final(region).rule() == old(region).rule(),
            final(region).rest() == old(region).rest(),
            self.inserted(old(region).view(), final(region).view(), map as int, block as int),
    {
        proof { use_type_invariant(self); or_zero(); }
        if map >= MAPS || block >= self.blocks || self.contains(region, map, block) {
            return;
        }
        let bit = 1u64 << (block % 64);
        proof {
            let v0 = region.view();
            assert(1u64 << (block % 64) != 0) by (bit_vector);
            assert forall|v: Seq<u64>| #[trigger] self.changing(v0, v, map as int, self.with(v0, map as int, only_word(block as int / 64, bit)))
                implies self.inserting(v0, v, map as int, block as int) by {}
        }
        self.add(region, map, (block / 64) as usize, bit);
    }

    /// The end of `count` blocks from `first` on, inside the volume.
    fn end_of(&self, first: u64, count: u64) -> (end: u64)
        ensures end == self.up_to(first + count),
    {
        let end = first.saturating_add(count);
        if end < self.blocks { end } else { self.blocks }
    }

    /// Put blocks `first..first + count` in map `map`, a word at a time:
    /// each word's summary bit before the word, as [`Maps::insert`]
    /// does.
    pub fn insert_range<R: Region>(&self, region: &mut R, map: usize, first: u64, count: u64)
        requires
            self.fits(old(region).view().len()),
            forall|v: Seq<u64>| #[trigger] self.inserting_range(old(region).view(), v, map as int, first as int,
                self.up_to(first + count)) ==> (old(region).rule())(v),
        ensures
            final(region).rule() == old(region).rule(),
            final(region).rest() == old(region).rest(),
            self.inserted_range(old(region).view(), final(region).view(), map as int, first as int,
                self.up_to(first + count)),
    {
        if map >= MAPS {
            return;
        }
        let ghost (v0, m, f) = (region.view(), map as int, first as int);
        let end = self.end_of(first, count);
        let mut block = first;
        proof { use_type_invariant(self); or_zero(); }
        while block < end
            invariant
                self.wf(), map < MAPS, m == map, f == first, self.fits(region.view().len()), end == self.up_to(first + count),
                region.rule() == old(region).rule(),
                region.rest() == old(region).rest(),
                forall|v: Seq<u64>| #[trigger] self.inserting_range(v0, v, m, f, end as int) ==> (region.rule())(v),
                first <= block, block <= end || block == first, block == first || block % 64 == 0 || block == end,
                self.changed(v0, region.view(), m, self.with(v0, m, |i: int| range_mask(i, f, block as int))),
            decreases end - block,
        {
            let (word, mask, next) = range_step(block, end);
            let ghost v = region.view();
            proof { self.range_added(v0, v, m, f, block as int, next as int, end as int, word as int, mask); }
            self.add(region, map, word as usize, mask);
            block = next;
        }
        proof { self.range_blocks(v0, region.view(), m, f, block as int, end as int); }
    }

    /// Take blocks `first..first + count` out of map `map`, a word at a
    /// time; the summary stays, a superset.
    #[verifier::spinoff_prover]
    pub fn remove_range<R: Region>(&self, region: &mut R, map: usize, first: u64, count: u64)
        requires
            self.fits(old(region).view().len()),
            forall|v: Seq<u64>| #[trigger] self.removing_range(old(region).view(), v, map as int, first as int,
                self.up_to(first + count)) ==> (old(region).rule())(v),
        ensures
            final(region).rule() == old(region).rule(),
            final(region).rest() == old(region).rest(),
            self.removed_range(old(region).view(), final(region).view(), map as int, first as int,
                self.up_to(first + count)),
    {
        if map >= MAPS {
            return;
        }
        let ghost (v0, m, f) = (region.view(), map as int, first as int);
        let end = self.end_of(first, count);
        let mut block = first;
        proof { use_type_invariant(self); self.layout(m); or_zero(); }
        while block < end
            invariant
                self.wf(), map < MAPS, m == map, f == first, self.fits(region.view().len()), end == self.up_to(first + count),
                region.rule() == old(region).rule(),
                region.rest() == old(region).rest(),
                forall|v: Seq<u64>| #[trigger] self.removing_range(v0, v, m, f, end as int) ==> (region.rule())(v),
                first <= block, block <= end || block == first, block == first || block % 64 == 0 || block == end,
                self.changed(v0, region.view(), m, self.without(v0, m, f, block as int)),
            decreases end - block,
        {
            let (word, mask, next) = range_step(block, end);
            proof { self.layout(m); }
            let at = self.bits_base(map) + word as usize;
            let bits = region.load(at);
            proof { self.range_removed(v0, region.view(), m, f, block as int, next as int, end as int, word as int, mask); }
            if bits & mask != 0 {
                region.store(at, bits & !mask);
            }
            block = next;
        }
        proof { self.range_blocks(v0, region.view(), m, f, block as int, end as int); }
    }

    /// Store `value` as word `word` of map `map`, its summary's bit
    /// first where the word is set.
    pub fn put_word<R: Region>(&self, region: &mut R, map: usize, word: usize, value: u64)
        requires
            self.fits(old(region).view().len()),
            forall|v: Seq<u64>| #[trigger] self.changing(old(region).view(), v, map as int,
                self.putting(old(region).view(), map as int, word as int, value)) ==> (old(region).rule())(v),
        ensures
            final(region).rule() == old(region).rule(),
            final(region).rest() == old(region).rest(),
            self.put(old(region).view(), final(region).view(), map as int, word as int, value),
    {
        if map >= MAPS || word >= self.bits {
            return;
        }
        let ghost (v0, m) = (region.view(), map as int);
        let ghost to = self.putting(v0, m, word as int, value);
        proof {
            use_type_invariant(self);
            self.layout(m);
            assert forall|v: Seq<u64>| #[trigger] self.noting(v0, v, m, word as int) && value != 0 implies self.changing(v0, v, m, to) by {}
        }
        if value != 0 {
            self.note_word(region, map, word);
        }
        let at = self.bits_base(map) + word;
        proof {
            self.set_word(region.view(), m, word as int, value);
            assert(self.changing(v0, region.view().update(at as int, value), m, to));
        }
        region.store(at, value);
    }

    /// The words of map `map` that its summary says may be set, in
    /// order.
    pub fn noted_words<R: Words>(&self, region: &R, map: usize) -> (words: Vec<usize>)
        requires self.fits(region.view().len()),
        ensures self.lists_names(region.view(), map as int, words@),
    {
        let mut words: Vec<usize> = Vec::new();
        if map >= MAPS {
            return words;
        }
        let ghost (v, m) = (region.view(), map as int);
        proof { use_type_invariant(self); self.layout(m); }
        let base = self.summary_base(map);
        let mut i: usize = 0;
        while i < self.summary
            invariant
                self.wf(), v == region.view(), m == map, map < MAPS, self.fits(v.len()), base == self.at(m, 0),
                base + self.stride() + 64 <= usize::MAX, base + self.stride() <= v.len(),
                i <= self.summary, self.lists_until(v, m, words@, 64 * i),
            decreases self.summary - i,
        {
            let whole = region.load(base + i);
            let mut rest = whole;
            let ghost mut next: int = 0;
            proof { no_bits(); }
            while rest != 0
                invariant
                    self.wf(), i < self.summary, m == map, map < MAPS, 0 <= next <= 64,
                    forall|k: int| 64 * i <= k < 64 * i + 64 ==> #[trigger] self.names(v, m, k) == bit(whole, k - 64 * i),
                    forall|k: int| 0 <= k < 64 ==> #[trigger] bit(rest, k) == (next <= k && bit(whole, k)),
                    self.lists_until(v, m, words@, 64 * i + next),
                decreases rest,
            {
                let (lowest, others) = take_lowest(rest);
                proof { self.list_next(v, m, words@, 64 * i, next, rest, lowest as int); }
                words.push(i * 64 + lowest as usize);
                proof { next = lowest + 1; }
                rest = others;
            }
            proof { self.list_none(v, m, words@, 64 * i, next, rest); }
            i += 1;
        }
        words
    }

    /// Clear map `map`: every word its summary names, then the summary.
    pub fn clear<R: Region>(&self, region: &mut R, map: usize)
        requires
            self.fits(old(region).view().len()),
            forall|v: Seq<u64>| #[trigger] self.clearing(old(region).view(), v, map as int, self.named_by(old(region).view(), map as int))
                ==> (old(region).rule())(v),
        ensures
            final(region).rule() == old(region).rule(),
            final(region).rest() == old(region).rest(),
            self.cleared(old(region).view(), final(region).view(), map as int, self.named_by(old(region).view(), map as int)),
    {
        if map >= MAPS {
            return;
        }
        let words = self.noted_words(region, map);
        proof {
            use_type_invariant(self);
            self.layout(map as int);
            let v0 = region.view();
            assert forall|v: Seq<u64>| #[trigger] self.clearing(v0, v, map as int, given(words@))
                implies self.clearing(v0, v, map as int, self.named_by(v0, map as int)) by {}
        }
        self.clear_words(region, map, &words);
    }

    /// Clear the words `words` of map `map`, then its summary:
    /// [`Maps::clear`] walking the words given.
    pub fn clear_words<R: Region>(&self, region: &mut R, map: usize, words: &[usize])
        requires
            self.fits(old(region).view().len()),
            forall|v: Seq<u64>| #[trigger] self.clearing(old(region).view(), v, map as int, given(words@)) ==> (old(region).rule())(v),
        ensures
            final(region).rule() == old(region).rule(),
            final(region).rest() == old(region).rest(),
            self.cleared(old(region).view(), final(region).view(), map as int, given(words@)),
    {
        if map >= MAPS {
            return;
        }
        let ghost (v0, m) = (region.view(), map as int);
        proof { use_type_invariant(self); self.layout(m); }
        let base = self.bits_base(map);
        let mut j: usize = 0;
        while j < words.len()
            invariant
                self.wf(), m == map, map < MAPS, self.fits(region.view().len()), base == self.at(m, self.summary as int),
                base + self.bits + 64 <= usize::MAX, base + self.bits <= region.view().len(),
                region.rule() == old(region).rule(),
                region.rest() == old(region).rest(),
                forall|v: Seq<u64>| #[trigger] self.clearing(v0, v, m, given(words@)) ==> (region.rule())(v),
                j <= words.len(), self.partly_cleared(v0, region.view(), m, given(words@.take(j as int))),
            decreases words.len() - j,
        {
            let word = words[j];
            proof { given_next(words@, j as int); }
            if word < self.bits && region.load(base + word) != 0 {
                proof {
                    self.set_word(region.view(), m, word as int, 0);
                    assert(self.clearing(v0, region.view().update(base + word, 0), m, given(words@)));
                }
                region.store(base + word, 0);
            }
            j += 1;
        }
        proof {
            assert(words@.take(j as int) =~= words@);
            let a = region.view();
            assert forall|n: Seq<u64>| #[trigger] self.unnaming(a, n, m, 0) implies self.clearing(v0, n, m, given(words@)) by {}
        }
        self.clear_summary(region, map);
    }

    fn clear_summary<R: Region>(&self, region: &mut R, map: usize)
        requires
            self.fits(old(region).view().len()), map < MAPS,
            forall|v: Seq<u64>| #[trigger] self.unnaming(old(region).view(), v, map as int, 0) ==> (old(region).rule())(v),
        ensures
            final(region).rule() == old(region).rule(),
            final(region).rest() == old(region).rest(),
            self.unnaming(old(region).view(), final(region).view(), map as int, self.summary as int),
    {
        let ghost (v0, m) = (region.view(), map as int);
        proof { use_type_invariant(self); self.layout(m); }
        let base = self.summary_base(map);
        let mut i: usize = 0;
        while i < self.summary
            invariant
                self.wf(), m == map, map < MAPS, self.fits(region.view().len()), base == self.at(m, 0),
                base + self.stride() + 64 <= usize::MAX, base + self.stride() <= region.view().len(),
                region.rule() == old(region).rule(),
                region.rest() == old(region).rest(),
                forall|v: Seq<u64>| #[trigger] self.unnaming(v0, v, m, 0) ==> (region.rule())(v),
                i <= self.summary, self.unnaming(v0, region.view(), m, i as int),
            decreases self.summary - i,
        {
            proof {
                self.unname(v0, region.view(), m, i as int);
                assert(self.unnaming(v0, region.view().update(base + i, 0), m, 0));
            }
            if region.load(base + i) != 0 {
                region.store(base + i, 0);
            }
            i += 1;
        }
    }

    /// Move every block of map `from` into map `to`: each word set in
    /// `to` before it is cleared in `from`, so that a death leaves the
    /// union whole. `from` is empty after. A move of a map into itself
    /// does nothing.
    pub fn move_into<R: Region>(&self, region: &mut R, from: usize, to: usize)
        requires
            self.fits(old(region).view().len()),
            forall|v: Seq<u64>| #[trigger] self.moving(old(region).view(), v, from as int, to as int,
                self.named_by(old(region).view(), from as int)) ==> (old(region).rule())(v),
        ensures
            final(region).rule() == old(region).rule(),
            final(region).rest() == old(region).rest(),
            self.moved(old(region).view(), final(region).view(), from as int, to as int,
                self.named_by(old(region).view(), from as int)),
    {
        if from >= MAPS || to >= MAPS || from == to {
            return;
        }
        let words = self.noted_words(region, from);
        proof {
            use_type_invariant(self);
            self.layout(from as int);
            let v0 = region.view();
            assert forall|v: Seq<u64>| #[trigger] self.moving(v0, v, from as int, to as int, given(words@))
                implies self.moving(v0, v, from as int, to as int, self.named_by(v0, from as int)) by {}
        }
        self.move_words(region, from, to, &words);
    }

    /// Move the words `words` of map `from` into map `to`, then clear
    /// `from`'s summary: [`Maps::move_into`] walking the words given
    /// rather than `from`'s own summary.
    pub fn move_words<R: Region>(&self, region: &mut R, from: usize, to: usize, words: &[usize])
        requires
            self.fits(old(region).view().len()),
            forall|v: Seq<u64>| #[trigger] self.moving(old(region).view(), v, from as int, to as int, given(words@)) ==> (old(region).rule())(v),
        ensures
            final(region).rule() == old(region).rule(),
            final(region).rest() == old(region).rest(),
            self.moved(old(region).view(), final(region).view(), from as int, to as int, given(words@)),
    {
        if from >= MAPS || to >= MAPS || from == to {
            return;
        }
        let ghost (v0, f, t) = (region.view(), from as int, to as int);
        proof { use_type_invariant(self); self.layout(f); or_zero(); }
        let base = self.bits_base(from);
        let mut j: usize = 0;
        while j < words.len()
            invariant
                self.wf(), f == from, t == to, from < MAPS, to < MAPS, from != to,
                self.fits(region.view().len()), base == self.at(f, self.summary as int),
                base + self.bits + 64 <= usize::MAX, base + self.bits <= region.view().len(),
                region.rule() == old(region).rule(),
                region.rest() == old(region).rest(),
                forall|v: Seq<u64>| #[trigger] self.moving(v0, v, f, t, given(words@)) ==> (region.rule())(v),
                j <= words.len(), self.partly_moved(v0, region.view(), f, t, given(words@.take(j as int))),
            decreases words.len() - j,
        {
            let word = words[j];
            let ghost (a, before, after) = (region.view(), given(words@.take(j as int)), given(words@.take(j + 1)));
            proof {
                given_next(words@, j as int);
                assert(self.word_of(a, f, word as int) == 0 || word >= self.bits ==> self.partly_moved(v0, a, f, t, after));
            }
            j += 1;
            if word >= self.bits {
                continue;
            }
            let bits = region.load(base + word);
            if bits == 0 {
                continue;
            }
            proof { self.word_added(v0, a, f, t, before, after, given(words@), word as int, bits); }
            self.add(region, to, word, bits);
            proof { self.word_taken(v0, a, region.view(), f, t, before, after, given(words@), word as int, bits); }
            region.store(base + word, 0);
        }
        let ghost a = region.view();
        proof {
            assert(words@.take(j as int) =~= words@);
            assert forall|n: Seq<u64>| #[trigger] self.unnaming(a, n, f, 0) implies self.moving(v0, n, f, t, given(words@)) by {
                self.other(a, n, f, t);
            }
        }
        self.clear_summary(region, from);
        proof { self.other(a, region.view(), f, t); }
    }

    /// Word `at` of each of `maps`, counted from its summary, as one.
    fn union<R: Words>(&self, region: &R, maps: &[usize], at: usize) -> (all: u64)
        requires self.fits(region.view().len()), at < self.stride(),
        ensures forall|k: int| 0 <= k < 64 ==> #[trigger] bit(all, k) == self.any(region.view(), maps@, at as int, k),
    {
        let mut all = 0;
        let mut j: usize = 0;
        proof { no_bits(); }
        while j < maps.len()
            invariant
                self.fits(region.view().len()), at < self.stride(), j <= maps.len(),
                forall|k: int| 0 <= k < 64 ==> #[trigger] bit(all, k) == self.any(region.view(), maps@.take(j as int), at as int, k),
            decreases maps.len() - j,
        {
            let ghost before = all;
            if maps[j] < MAPS {
                proof { self.layout(maps@[j as int] as int); }
                all |= region.load(self.summary_base(maps[j]) + at);
            }
            proof { self.any_next(region.view(), maps@, j as int, at as int, before, all); }
            j += 1;
        }
        proof { assert(maps@.take(j as int) =~= maps@); }
        all
    }

    /// The first block from `from` on that word `word` of any of `maps`
    /// has.
    #[verifier::spinoff_prover]
    fn first_in_word<R: Words>(&self, region: &R, maps: &[usize], word: u64, from: u64) -> (first: Option<u64>)
        requires self.fits(region.view().len()), word < self.bits, from / 64 <= word,
        ensures match first {
            Some(b) => b / 64 == word && from <= b && self.any(region.view(), maps@, self.summary + word, b as int % 64)
                && forall|c: int| from <= c < b && c / 64 == word ==> !#[trigger] self.any(region.view(), maps@, self.summary + word, c % 64),
            None => forall|c: int| from <= c && c / 64 == word ==> !#[trigger] self.any(region.view(), maps@, self.summary + word, c % 64),
        },
    {
        hide(Maps::any);
        proof { use_type_invariant(self); }
        let bits = from_on(self.union(region, maps, self.summary + word as usize), word, from);
        if bits == 0 {
            proof { no_bits(); self.none_in_word(region.view(), maps@, from as int, word as int, bits, 64); }
            return None;
        }
        let (at, _) = take_lowest(bits);
        proof { self.none_in_word(region.view(), maps@, from as int, word as int, bits, at as int); }
        Some(64 * word + at as u64)
    }

    /// The same for the words that `summary` has of word `i` of the
    /// summaries: those named, from the word of `from` to that of the
    /// block before `end`.
    fn first_in_words<R: Words>(&self, region: &R, maps: &[usize], i: u64, summary: u64, from: u64, end: u64) -> (first: Option<u64>)
        requires
            self.fits(region.view().len()), from < end <= self.blocks, i <= (end - 1) / 64 / 64,
            forall|k: int| 0 <= k < 64 ==> #[trigger] bit(summary, k)
                == (from / 64 <= 64 * i + k <= (end - 1) / 64 && self.any(region.view(), maps@, i as int, k)),
        ensures match first {
            Some(b) => 4096 * i <= b && from <= b < end && self.found(region.view(), maps@, b as int)
                && self.none_from(region.view(), maps@, 4096 * i, from as int, end as int, b as int),
            None => self.none_from(region.view(), maps@, 4096 * i, from as int, end as int, 4096 * i + 4096),
        },
    {
        let ghost v = region.view();
        let mut summary = summary;
        let ghost mut next: int = 0;
        proof { use_type_invariant(self); }
        while summary != 0
            invariant
                self.wf(), v == region.view(), self.fits(v.len()), from < end <= self.blocks, i <= (end - 1) / 64 / 64, 0 <= next <= 64,
                forall|k: int| 0 <= k < 64 ==> #[trigger] bit(summary, k)
                    == (next <= k && from / 64 <= 64 * i + k <= (end - 1) / 64 && self.any(v, maps@, i as int, k)),
                self.none_from(v, maps@, 4096 * i, from as int, end as int, 64 * (64 * i + next)),
            decreases summary,
        {
            let (lowest, others) = take_lowest(summary);
            let word = 64 * i + lowest as u64;
            proof { self.none_before(v, maps@, from as int, end as int, i as int, next, summary, word as int); }
            if let Some(block) = self.first_in_word(region, maps, word, from) {
                proof { self.found_in_word(v, maps@, from as int, end as int, i as int, lowest as int, block as int); }
                return if block < end { Some(block) } else { None };
            }
            summary = others;
            proof { next = lowest + 1; }
        }
        proof {
            no_bits();
            self.none_before(v, maps@, from as int, end as int, i as int, next, summary, 64 * i + 64);
        }
        None
    }

    /// The first block in any of `maps` in `from..until`, or `None`
    /// where there is none. A look visits the summary over the range
    /// only, and of the words it names those up to the first block: a
    /// slice bounds each look for a run's end so, and the slices of a
    /// cut read the summary once over (F4 of the review of #125).
    pub fn first_in<R: Words>(&self, region: &R, maps: &[usize], from: u64, until: u64) -> (first: Option<u64>)
        requires self.fits(region.view().len()),
        ensures self.is_first(region.view(), maps@, from as int, self.up_to(until as int), first),
    {
        let end = if until < self.blocks { until } else { self.blocks };
        if from >= end {
            return None;
        }
        let ghost v = region.view();
        let first_word = from / 64;
        let last_word = (end - 1) / 64;
        proof { use_type_invariant(self); }
        let mut i = first_word / 64;
        while i <= last_word / 64
            invariant
                self.wf(), v == region.view(), self.fits(v.len()), from < end == self.up_to(until as int),
                first_word == from / 64, last_word == (end - 1) / 64, first_word / 64 <= i <= last_word / 64 + 1,
                self.none_from(v, maps@, 0, from as int, end as int, 4096 * i),
            decreases last_word / 64 + 1 - i,
        {
            let summary = up_to(from_on(self.union(region, maps, i as usize), i, first_word), i, last_word);
            if let Some(block) = self.first_in_words(region, maps, i, summary, from, end) {
                return Some(block);
            }
            i += 1;
        }
        None
    }

    /// The blocks that any of `maps` has in the word of `first`, from it on:
    /// a bit for each, and none for what is past the volume's end.
    pub(crate) fn rest_of_word<R: Words>(&self, region: &R, maps: &[usize], first: u64) -> (bits: u64)
        requires self.fits(region.view().len()), first < self.blocks,
        ensures forall|k: int| 0 <= k < 64 ==> #[trigger] bit(bits, k)
            == (first <= 64 * (first / 64) + k < self.blocks && self.any(region.view(), maps@, self.summary + first / 64, k)),
    {
        proof { use_type_invariant(self); }
        let word = first / 64;
        up_to(from_on(self.union(region, maps, self.summary + word as usize), word, first), word, self.blocks - 1)
    }
}

/// `x`, the word `word` of a map or of a summary, without the bits of
/// what comes before `first`.
pub(crate) fn from_on(x: u64, word: u64, first: u64) -> (kept: u64)
    requires first / 64 <= word,
    ensures forall|k: int| 0 <= k < 64 ==> #[trigger] bit(kept, k) == (bit(x, k) && first <= 64 * word + k),
{
    proof { bits_kept(x, (first % 64) as int); }
    if word == first / 64 { x & (u64::MAX << (first % 64)) } else { x }
}

/// The same without the bits of what comes after `last`.
fn up_to(x: u64, word: u64, last: u64) -> (kept: u64)
    requires word <= last / 64,
    ensures forall|k: int| 0 <= k < 64 ==> #[trigger] bit(kept, k) == (bit(x, k) && 64 * word + k <= last),
{
    proof { bits_kept(x, (last % 64) as int); }
    if word == last / 64 { x & (u64::MAX >> (63 - last % 64)) } else { x }
}

/// The word of `block`, the bits in it of `block..end`, and the block
/// after them.
fn range_step(block: u64, end: u64) -> (step: (u64, u64, u64))
    requires block < end,
    ensures
        step.0 == block / 64, step.1 != 0, step.1 == range_mask(block as int / 64, block as int, end as int),
        step.2 == next_step(block as int, end as int),
{
    let word = block / 64;
    let within = block % 64;
    let left = end - block;
    let take = if left < 64 - within { left } else { 64 - within };
    let mask = (u64::MAX >> (64 - take)) << within;
    assert((u64::MAX >> sub(64, take)) << within != 0) by (bit_vector) requires 1 <= take, take + within <= 64, within < 64;
    (word, mask, block + take)
}

/// The lowest bit set in `x`, and `x` without it.
pub(crate) fn take_lowest(x: u64) -> (split: (u32, u64))
    requires x != 0,
    ensures
        split.0 < 64, bit(x, split.0 as int), split.1 < x,
        forall|k: int| 0 <= k < split.0 ==> !#[trigger] bit(x, k),
        forall|k: int| 0 <= k < 64 ==> #[trigger] bit(split.1, k) == (bit(x, k) && k != split.0),
{
    proof { lowest_bit(x); }
    (x.trailing_zeros(), x & (x - 1))
}

} // verus!
