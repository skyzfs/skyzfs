//! What the maps of changed blocks do: the specification, apart from its
//! proofs (`proof.rs`) and from the code (`maps.rs`).
//!
//! It states design §5.2 (`docs/skyzfs-design.md`): "A map of changed
//! blocks" is frozen as a cut's and handed on when the cut is replaced
//! or abandoned, and "The cut state outlives the daemon, all of it", so
//! each store may be the last one before a death. How a map lies in the
//! region is said in `maps.rs`.
//!
//! # How to read it
//!
//! `v0` is the region before a call, `v` the region after it or between
//! two of its stores. Each function that stores has two statements:
//!
//! - what a death may find **between two stores** (`inserting`,
//!   `clearing`, `moving`, ...). The function is proved for every rule of
//!   the region that allows those states (`region.rs`), so it makes no
//!   store that leaves another one;
//! - what it leaves **at the end** (`inserted`, `cleared`, `moved`, ...),
//!   the whole region: the words of the map, each bit of its summary,
//!   and that every other word is as it was. An argument out of range
//!   names no map, no block or no word, and nothing changes.

use vstd::prelude::*;

use super::Maps;
#[cfg(verus_keep_ghost)]
use super::MAPS;

verus! {

/// Whether bit `i` of `x` is set.
pub open spec fn bit(x: u64, i: int) -> bool {
    x & (1u64 << (i as u64)) != 0
}

/// `x`, held to `0..=64`.
pub open spec fn within_word(x: int) -> int {
    if x < 0 { 0 } else if x > 64 { 64 } else { x }
}

/// The bits that blocks `first..end` have in word `i`. That they are the
/// right ones follows from [`Maps::inserted_range`], which says the
/// same by blocks.
pub open spec fn range_mask(i: int, first: int, end: int) -> u64 {
    let low = within_word(first - 64 * i);
    let high = within_word(end - 64 * i);
    if low < high { (u64::MAX >> ((64 - (high - low)) as u64)) << (low as u64) } else { 0 }
}

/// The words of a list, as a set.
pub open spec fn given(words: Seq<usize>) -> spec_fn(int) -> bool {
    |i: int| words.contains(i as usize)
}

/// What a map holds: each of its words, and whether its summary names
/// each.
pub ghost struct Contents {
    pub word: spec_fn(int) -> u64,
    pub named: spec_fn(int) -> bool,
}

/// The words the maps of a volume of `blocks` blocks take: for each map
/// a bit a block, and before them a bit a word. Design §5.2, "The cut
/// state outlives the daemon, all of it": its size is a figure of the
/// design.
pub open spec fn words_of(blocks: int) -> int {
    let bits = (blocks + 63) / 64;
    MAPS * ((bits + 63) / 64 + bits)
}

// The layout.
impl Maps {
    /// The words of one map: its summary, then its bits.
    pub open(crate) spec fn stride(&self) -> int {
        self.summary + self.bits
    }

    /// Where word `at` of map `m` lies, counted from its summary.
    pub open(crate) spec fn at(&self, m: int, at: int) -> int {
        self.base + m * self.stride() + at
    }

    /// Whether word `k` of the region is one of map `m`'s.
    pub open(crate) spec fn in_map(&self, m: int, k: int) -> bool {
        self.at(m, 0) <= k < self.at(m, self.stride())
    }

    /// Whether a region of `len` words holds the maps.
    pub open(crate) spec fn fits(&self, len: nat) -> bool {
        self.at(MAPS as int, 0) <= len
    }

    /// Word `i` of map `m`: blocks `64 i..64 i + 64`.
    pub open(crate) spec fn word_of(&self, v: Seq<u64>, m: int, i: int) -> u64 {
        v[self.at(m, self.summary + i)]
    }

    /// Whether map `m`'s summary names word `i`.
    pub open(crate) spec fn names(&self, v: Seq<u64>, m: int, i: int) -> bool {
        bit(v[self.at(m, i / 64)], i % 64)
    }

    /// Whether block `b` is in map `m`.
    pub open(crate) spec fn has(&self, v: Seq<u64>, m: int, b: int) -> bool {
        bit(self.word_of(v, m, b / 64), b % 64)
    }

    /// `block`, or the volume's end where that comes first.
    pub open(crate) spec fn up_to(&self, block: int) -> int {
        if block < self.blocks { block } else { self.blocks as int }
    }
}

// The rule of the summary: it names every word that is not zero, so that
// a pass, which visits only the words named, misses none. It may name
// more.
impl Maps {
    /// The rule, for word `i` of map `m`.
    pub open(crate) spec fn noted(&self, v: Seq<u64>, m: int, i: int) -> bool {
        self.word_of(v, m, i) != 0 ==> self.names(v, m, i)
    }

    /// The rule is kept: a word it held for in `v0` is one it holds for
    /// in `v`. So where it held for the whole map, it still does.
    pub open(crate) spec fn keeps_noted(&self, v0: Seq<u64>, v: Seq<u64>, m: int) -> bool {
        forall|i: int| 0 <= i < self.bits && self.noted(v0, m, i) && #[trigger] self.word_of(v, m, i) != 0
            ==> self.names(v, m, i)
    }
}

// What a change of a map may do.
impl Maps {
    /// Nothing changes outside maps `m` and `n`.
    pub open(crate) spec fn only(&self, v0: Seq<u64>, v: Seq<u64>, m: int, n: int) -> bool {
        &&& v.len() == v0.len()
        &&& forall|k: int| 0 <= k < v.len() && !self.in_map(m, k) && !self.in_map(n, k)
            ==> #[trigger] v[k] == v0[k]
    }

    /// Map `m` holds `to`: every word of its bits, every bit of its
    /// summary.
    pub open(crate) spec fn is(&self, v: Seq<u64>, m: int, to: Contents) -> bool {
        &&& forall|i: int| 0 <= i < self.bits ==> #[trigger] self.word_of(v, m, i) == (to.word)(i)
        &&& forall|i: int| 0 <= i < 64 * self.summary ==> #[trigger] self.names(v, m, i) == (to.named)(i)
    }

    /// Map `m` is on its way to `to`: every word is the old one or the
    /// final one, and so is every bit of its summary.
    pub open(crate) spec fn between(&self, v0: Seq<u64>, v: Seq<u64>, m: int, to: Contents) -> bool {
        &&& forall|i: int| 0 <= i < self.bits ==>
            #[trigger] self.word_of(v, m, i) == self.word_of(v0, m, i) || self.word_of(v, m, i) == (to.word)(i)
        &&& forall|i: int| 0 <= i < 64 * self.summary ==>
            #[trigger] self.names(v, m, i) == self.names(v0, m, i) || self.names(v, m, i) == (to.named)(i)
    }

    /// Between two stores of a change of map `m` to `to`.
    pub open(crate) spec fn changing(&self, v0: Seq<u64>, v: Seq<u64>, m: int, to: Contents) -> bool {
        self.only(v0, v, m, m) && self.between(v0, v, m, to) && self.keeps_noted(v0, v, m)
    }

    /// After a change of map `m` to `to`.
    pub open(crate) spec fn changed(&self, v0: Seq<u64>, v: Seq<u64>, m: int, to: Contents) -> bool {
        self.only(v0, v, m, m) && self.is(v, m, to) && self.keeps_noted(v0, v, m)
    }

    /// Map `m` with the blocks of `mask(i)` added to each word `i`: its
    /// summary names the words added to as well.
    pub open(crate) spec fn with(&self, v0: Seq<u64>, m: int, mask: spec_fn(int) -> u64) -> Contents {
        Contents {
            word: |i: int| self.word_of(v0, m, i) | mask(i),
            named: |i: int| self.names(v0, m, i) || mask(i) != 0,
        }
    }
}

// `Maps::new`, `contains`, `word`, `summary_word`: reading.
impl Maps {
    /// `new`: the maps of `blocks` blocks from word `base` on.
    pub open(crate) spec fn made(&self, base: int, blocks: int) -> bool {
        self.base == base && self.blocks == blocks
    }

    /// `contains`: whether the block was changed. Design §5.2, "A map
    /// of changed blocks".
    pub open(crate) spec fn contained(&self, v: Seq<u64>, m: int, block: int) -> bool {
        m < MAPS && block < self.blocks && self.has(v, m, block)
    }

    /// `word`: 64 blocks of a map.
    pub open(crate) spec fn word_or_none(&self, v: Seq<u64>, m: int, i: int) -> u64 {
        if m < MAPS && i < self.bits { self.word_of(v, m, i) } else { 0 }
    }

    /// `blocks`: the blocks the maps are for.
    pub open(crate) spec fn block_count(&self) -> int {
        self.blocks as int
    }

    /// `summary_words`: how many of them there are.
    pub open(crate) spec fn summary_len(&self) -> int {
        self.summary as int
    }

    /// `summary_word`: which of 64 words a map's summary names.
    pub open(crate) spec fn summary_or_none(&self, v: Seq<u64>, m: int, q: int) -> u64 {
        if m < MAPS && q < self.summary { v[self.at(m, q)] } else { 0 }
    }

    /// `noted_words`: the words the summary names, all of them and no
    /// other, each once and in order.
    pub open(crate) spec fn lists_names(&self, v: Seq<u64>, m: int, words: Seq<usize>) -> bool {
        &&& forall|j: int, k: int| 0 <= j < k < words.len() ==> #[trigger] words[j] < #[trigger] words[k]
        &&& forall|j: int| 0 <= j < words.len() ==> m < MAPS && #[trigger] words[j] < 64 * self.summary
        &&& m < MAPS ==> forall|i: int| 0 <= i < 64 * self.summary ==>
            #[trigger] self.names(v, m, i) == words.contains(i as usize)
    }
}

// `insert`, `insert_range`, `put_word`, `remove_range`: one map changes.
impl Maps {
    /// The bit of `block`, where map `m` does not have it yet.
    pub open(crate) spec fn block_mask(&self, v0: Seq<u64>, m: int, block: int) -> spec_fn(int) -> u64 {
        |i: int| if i == block / 64 && !self.has(v0, m, block) { 1u64 << ((block % 64) as u64) } else { 0 }
    }

    /// `insert`, between two stores. No block but `block` is in the map
    /// that was not: a block counted in it wrongly would be overwritten
    /// with no copy. Design §5.2, "A copy before overwriting".
    pub open(crate) spec fn inserting(&self, v0: Seq<u64>, v: Seq<u64>, m: int, block: int) -> bool {
        self.changing(v0, v, m, self.with(v0, m, self.block_mask(v0, m, block)))
    }

    /// `insert`, at the end: the block is in the map. Where it was not,
    /// the summary names its word, so every later pass over the map
    /// finds it. Where it was, nothing changes, the summary included:
    /// that a pass finds it then rests on the rule of the summary, which
    /// `insert` neither checks nor repairs (`TRUSTED.md`). Design §5.2,
    /// "A map of changed blocks".
    pub open(crate) spec fn inserted(&self, v0: Seq<u64>, v: Seq<u64>, m: int, block: int) -> bool {
        if m < MAPS && block < self.blocks {
            self.changed(v0, v, m, self.with(v0, m, self.block_mask(v0, m, block)))
        } else {
            v == v0
        }
    }

    /// `insert_range`, between two stores, for blocks `first..end`.
    pub open(crate) spec fn inserting_range(&self, v0: Seq<u64>, v: Seq<u64>, m: int, first: int, end: int) -> bool {
        self.changing(v0, v, m, self.with(v0, m, |i: int| range_mask(i, first, end)))
    }

    /// `insert_range`, at the end: the map has the blocks it had and
    /// `first..end`. Design §5.2, "A map of changed blocks".
    pub open(crate) spec fn inserted_range(&self, v0: Seq<u64>, v: Seq<u64>, m: int, first: int, end: int) -> bool {
        if m < MAPS {
            &&& self.changed(v0, v, m, self.with(v0, m, |i: int| range_mask(i, first, end)))
            &&& forall|b: int| 0 <= b < 64 * self.bits ==>
                #[trigger] self.has(v, m, b) == (self.has(v0, m, b) || first <= b < end)
        } else {
            v == v0
        }
    }

    /// Map `m` without blocks `first..end`. Its summary stays.
    pub open(crate) spec fn without(&self, v0: Seq<u64>, m: int, first: int, end: int) -> Contents {
        Contents {
            word: |i: int| self.word_of(v0, m, i) & !range_mask(i, first, end),
            named: |i: int| self.names(v0, m, i),
        }
    }

    /// `remove_range`, between two stores, for blocks `first..end`.
    pub open(crate) spec fn removing_range(&self, v0: Seq<u64>, v: Seq<u64>, m: int, first: int, end: int) -> bool {
        self.changing(v0, v, m, self.without(v0, m, first, end))
    }

    /// `remove_range`, at the end: the map has the blocks it had but
    /// for `first..end`. Design §5.3, discard tracking: a write after
    /// the discard wins.
    pub open(crate) spec fn removed_range(&self, v0: Seq<u64>, v: Seq<u64>, m: int, first: int, end: int) -> bool {
        if m < MAPS {
            &&& self.changed(v0, v, m, self.without(v0, m, first, end))
            &&& forall|b: int| 0 <= b < 64 * self.bits ==>
                #[trigger] self.has(v, m, b) == (self.has(v0, m, b) && !(first <= b < end))
        } else {
            v == v0
        }
    }

    /// Map `m` with `value` as word `word`.
    pub open(crate) spec fn putting(&self, v0: Seq<u64>, m: int, word: int, value: u64) -> Contents {
        Contents {
            word: |i: int| if i == word { value } else { self.word_of(v0, m, i) },
            named: |i: int| self.names(v0, m, i) || (i == word && value != 0),
        }
    }

    /// `put_word`, at the end. Between two stores: `changing` to
    /// `putting`. Design §5.3, discard tracking: the mask of a map
    /// handed on.
    pub open(crate) spec fn put(&self, v0: Seq<u64>, v: Seq<u64>, m: int, word: int, value: u64) -> bool {
        if m < MAPS && word < self.bits { self.changed(v0, v, m, self.putting(v0, m, word, value)) } else { v == v0 }
    }
}

// `clear`, `clear_words`, `move_into`, `move_words`: a map is emptied.
// `set` is the words the function visits: for `clear` and `move_into`
// those that the map's summary names, for the other two those given.
impl Maps {
    /// The words map `m`'s summary names, as a set.
    pub open(crate) spec fn named_by(&self, v0: Seq<u64>, m: int) -> spec_fn(int) -> bool {
        |i: int| self.names(v0, m, i)
    }

    /// `set` has every word of map `m` that is not zero. For the words
    /// that the summary names, this is the rule of the summary. For
    /// words given by a caller it is the caller's to see to (FIP-0001
    /// §4.3).
    pub open(crate) spec fn has_all(&self, v0: Seq<u64>, m: int, set: spec_fn(int) -> bool) -> bool {
        forall|i: int| 0 <= i < self.bits && #[trigger] self.word_of(v0, m, i) != 0 ==> set(i)
    }

    /// `set` has every such word that the summary names: always so for
    /// the words that the summary names.
    pub open(crate) spec fn has_all_named(&self, v0: Seq<u64>, m: int, set: spec_fn(int) -> bool) -> bool {
        forall|i: int| 0 <= i < self.bits && #[trigger] self.word_of(v0, m, i) != 0 && self.names(v0, m, i) ==> set(i)
    }

    /// Map `m` with the words of `set` cleared, then its whole summary.
    pub open(crate) spec fn emptied(&self, v0: Seq<u64>, m: int, set: spec_fn(int) -> bool) -> Contents {
        Contents {
            word: |i: int| if set(i) { 0 } else { self.word_of(v0, m, i) },
            named: |i: int| false,
        }
    }

    /// Map `m` has no block and its summary names no word.
    pub open(crate) spec fn empty(&self, v: Seq<u64>, m: int) -> bool {
        self.is(v, m, Contents { word: |i: int| 0, named: |i: int| false })
    }

    /// `clear` and `clear_words`, between two stores. For `clear` the
    /// rule of the summary is part of it, so that a map that a death
    /// left partly cleared is finished by clearing it again.
    pub open(crate) spec fn clearing(&self, v0: Seq<u64>, v: Seq<u64>, m: int, set: spec_fn(int) -> bool) -> bool {
        &&& self.only(v0, v, m, m)
        &&& self.between(v0, v, m, self.emptied(v0, m, set))
        &&& self.has_all_named(v0, m, set) ==> self.keeps_noted(v0, v, m)
    }

    /// `clear` and `clear_words`, at the end: the map is empty if `set`
    /// had every word that was not zero. Design §5.2, "At most two cuts are
    /// held": a map is let go with its cut and used again.
    pub open(crate) spec fn cleared(&self, v0: Seq<u64>, v: Seq<u64>, m: int, set: spec_fn(int) -> bool) -> bool {
        if m < MAPS {
            &&& self.only(v0, v, m, m)
            &&& self.is(v, m, self.emptied(v0, m, set))
            &&& self.has_all(v0, m, set) ==> self.empty(v, m)
        } else {
            v == v0
        }
    }

    /// The blocks of `from` that a move hands over: its words in `set`.
    pub open(crate) spec fn taken(&self, v0: Seq<u64>, from: int, set: spec_fn(int) -> bool) -> spec_fn(int) -> u64 {
        |i: int| if i < self.bits && set(i) { self.word_of(v0, from, i) } else { 0 }
    }

    /// `move_into` and `move_words`, between two stores. A word of `to`
    /// is the old one or the old one with `from`'s bits. A word of
    /// `from` is the old one, or zero once `to` has its bits: so a block
    /// in either map is in one of them after each store, and neither
    /// map has a block that it should not. Design §5.2, "An abandoned
    /// cut's map goes to the next cut", which a death may interrupt.
    pub open(crate) spec fn moving(&self, v0: Seq<u64>, v: Seq<u64>, from: int, to: int, set: spec_fn(int) -> bool) -> bool {
        &&& self.only(v0, v, from, to)
        &&& self.between(v0, v, to, self.with(v0, to, self.taken(v0, from, set)))
        &&& self.keeps_noted(v0, v, to)
        &&& self.between(v0, v, from, self.emptied(v0, from, set))
        &&& self.has_all_named(v0, from, set) ==> self.keeps_noted(v0, v, from)
        &&& forall|i: int| 0 <= i < self.bits ==>
            #[trigger] self.word_of(v, from, i) == self.word_of(v0, from, i)
                || self.word_of(v, to, i) == self.word_of(v0, to, i) | self.word_of(v0, from, i)
    }

    /// `move_into` and `move_words`, at the end: `to` has its own blocks
    /// and `from`'s, and `from` is empty if `set` had every word that
    /// was not zero. A move of a map into itself changes nothing.
    pub open(crate) spec fn moved(&self, v0: Seq<u64>, v: Seq<u64>, from: int, to: int, set: spec_fn(int) -> bool) -> bool {
        if from < MAPS && to < MAPS && from != to {
            &&& self.only(v0, v, from, to)
            &&& self.is(v, to, self.with(v0, to, self.taken(v0, from, set)))
            &&& self.keeps_noted(v0, v, to)
            &&& self.is(v, from, self.emptied(v0, from, set))
            &&& self.has_all(v0, from, set) ==> self.empty(v, from)
        } else {
            v == v0
        }
    }
}

// `first_in`: looking through several maps as one.
impl Maps {
    /// Bit `k` of word `at` (counted from the summary) of any of `maps`.
    /// One that is no map has none.
    pub open(crate) spec fn any(&self, v: Seq<u64>, maps: Seq<usize>, at: int, k: int) -> bool {
        exists|j: int| 0 <= j < maps.len() && #[trigger] maps[j] < MAPS && bit(v[self.at(maps[j] as int, at)], k)
    }

    /// Block `b` is found in `maps`: it is in one of them, and its word
    /// is named. Where the rule of the summary holds, the second follows
    /// from the first.
    pub open(crate) spec fn found(&self, v: Seq<u64>, maps: Seq<usize>, b: int) -> bool {
        self.any(v, maps, self.summary + b / 64, b % 64) && self.any(v, maps, (b / 64) / 64, (b / 64) % 64)
    }

    /// `first_in`: the smallest block of the maps in `from..end`, or
    /// none if there is none. Design §5.2, "A map of changed blocks": what
    /// ends a run of a cut's zeros.
    pub open(crate) spec fn is_first(&self, v: Seq<u64>, maps: Seq<usize>, from: int, end: int, first: Option<u64>) -> bool {
        match first {
            Some(b) => {
                &&& from <= b < end && self.found(v, maps, b as int)
                &&& forall|c: int| from <= c < b ==> !#[trigger] self.found(v, maps, c)
            },
            None => forall|c: int| from <= c < end ==> !#[trigger] self.found(v, maps, c),
        }
    }
}

} // verus!
