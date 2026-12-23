//! The proofs of what [`spec`](super::spec) states: steps that the
//! functions in `maps.rs` call, and what holds in the middle of their
//! loops. Nothing here needs a review as a statement; the verifier
//! checks all of it.

use vstd::prelude::*;
#[cfg(verus_keep_ghost)]
use vstd::std_specs::bits::*;

use super::Maps;
#[cfg(verus_keep_ghost)]
use super::{spec::*, MAPS};

verus! {

/// `x` in word `w`, nothing in the others.
pub open spec fn only_word(w: int, x: u64) -> spec_fn(int) -> u64 {
    |i: int| if i == w { x } else { 0 }
}

/// Where the step of a range from `block` on ends.
pub open spec fn next_step(block: int, end: int) -> int {
    if end < 64 * (block / 64) + 64 { end } else { 64 * (block / 64) + 64 }
}

// One store.
impl Maps {
    pub(crate) proof fn layout(&self, m: int)
        ensures
            0 <= m < MAPS ==> 0 <= m * self.stride() <= self.at(m, 0) && self.at(m, self.stride()) <= self.at(MAPS as int, 0),
            self.wf() ==> self.bits <= 64 * self.summary,
    {
        assert(0 <= m < MAPS ==> 0 <= m * self.stride() && m * self.stride() + self.stride() <= MAPS * self.stride()) by (nonlinear_arith)
            requires self.stride() >= 0;
    }

    /// Word `word` is named, and nothing else changes.
    pub open(crate) spec fn noting(&self, v0: Seq<u64>, v: Seq<u64>, m: int, word: int) -> bool {
        &&& self.only(v0, v, m, m)
        &&& forall|i: int| 0 <= i < self.bits ==> #[trigger] self.word_of(v, m, i) == self.word_of(v0, m, i)
        &&& forall|i: int| 0 <= i < 64 * self.summary ==> #[trigger] self.names(v, m, i) == (self.names(v0, m, i) || i == word)
    }

    pub(crate) proof fn set_name(&self, v: Seq<u64>, m: int, word: int)
        requires self.wf(), 0 <= m < MAPS, self.fits(v.len()), 0 <= word < self.bits,
        ensures ({
            let old = v[self.at(m, word / 64)];
            let b = 1u64 << ((word % 64) as u64);
            &&& 0 <= self.at(m, word / 64) < v.len()
            &&& self.noting(v, v.update(self.at(m, word / 64), old | b), m, word)
            &&& old & b != 0 ==> self.noting(v, v, m, word)
        }),
    {
        self.layout(m);
        let old = v[self.at(m, word / 64)];
        let r = (word % 64) as u64;
        let n = v.update(self.at(m, word / 64), old | (1u64 << r));
        assert forall|i: int| 0 <= i < 64 * self.summary implies #[trigger] self.names(n, m, i) == (self.names(v, m, i) || i == word) by {
            let k = (i % 64) as u64;
            assert((old | (1u64 << r)) & (1u64 << k) != 0 <==> old & (1u64 << k) != 0 || k == r) by (bit_vector) requires k < 64, r < 64;
        }
    }

    pub(crate) proof fn set_word(&self, v: Seq<u64>, m: int, word: int, x: u64)
        requires self.wf(), 0 <= m < MAPS, self.fits(v.len()), 0 <= word < self.bits,
        ensures ({
            let n = v.update(self.at(m, self.summary + word), x);
            &&& self.only(v, n, m, m)
            &&& forall|i: int| 0 <= i < self.bits ==> #[trigger] self.word_of(n, m, i) == if i == word { x } else { self.word_of(v, m, i) }
            &&& forall|i: int| 0 <= i < 64 * self.summary ==> #[trigger] self.names(n, m, i) == self.names(v, m, i)
        }),
    {
        self.layout(m);
    }

    /// Map `n` is as it was where another map changed.
    pub(crate) proof fn other(&self, v0: Seq<u64>, v: Seq<u64>, m: int, n: int)
        requires self.wf(), 0 <= m < MAPS, 0 <= n < MAPS, m != n, self.fits(v0.len()), self.only(v0, v, m, m),
        ensures
            forall|i: int| 0 <= i < self.bits ==> #[trigger] self.word_of(v, n, i) == self.word_of(v0, n, i),
            forall|i: int| 0 <= i < 64 * self.summary ==> #[trigger] self.names(v, n, i) == self.names(v0, n, i),
    {
        self.layout(m);
        self.layout(n);
        assert(m < n ==> self.at(m, self.stride()) <= self.at(n, 0)) by (nonlinear_arith) requires self.stride() >= 0;
        assert(n < m ==> self.at(n, self.stride()) <= self.at(m, 0)) by (nonlinear_arith) requires self.stride() >= 0;
    }

    /// While `x` is added to word `w` of a map that has `done` of `all`.
    pub(crate) proof fn added_to(&self, v0: Seq<u64>, a: Seq<u64>, v: Seq<u64>, m: int,
        done: spec_fn(int) -> u64, w: int, x: u64, all: spec_fn(int) -> u64)
        requires
            self.wf(), self.is(a, m, self.with(v0, m, done)), self.keeps_noted(v0, a, m),
            self.changing(a, v, m, self.with(a, m, only_word(w, x))),
            forall|i: int| 0 <= i < 64 * self.summary ==> #[trigger] done(i) == 0 || done(i) == all(i),
            done(w) == 0, all(w) == x, x != 0,
        ensures self.between(v0, v, m, self.with(v0, m, all)), self.keeps_noted(v0, v, m),
    {
        or_zero();
    }

    /// Once it is added.
    pub(crate) proof fn added_whole(&self, v0: Seq<u64>, a: Seq<u64>, v: Seq<u64>, m: int,
        done: spec_fn(int) -> u64, w: int, x: u64, next: spec_fn(int) -> u64)
        requires
            self.wf(), self.is(a, m, self.with(v0, m, done)), self.keeps_noted(v0, a, m),
            self.changed(a, v, m, self.with(a, m, only_word(w, x))),
            forall|i: int| 0 <= i < 64 * self.summary ==> #[trigger] next(i) == if i == w { x } else { done(i) },
            done(w) == 0,
        ensures self.is(v, m, self.with(v0, m, next)), self.keeps_noted(v0, v, m),
    {
        or_zero();
    }
}

// A range of blocks.
impl Maps {
    /// A step of `insert_range`.
    pub(crate) proof fn range_added(&self, v0: Seq<u64>, a: Seq<u64>, m: int,
        first: int, block: int, next: int, end: int, word: int, mask: u64)
        requires
            self.wf(), 0 <= first <= block < end, block == first || block % 64 == 0, next == next_step(block, end),
            word == block / 64, mask == range_mask(word, block, end), mask != 0,
            self.changed(v0, a, m, self.with(v0, m, |i: int| range_mask(i, first, block))),
        ensures
            forall|v: Seq<u64>| #[trigger] self.changing(a, v, m, self.with(a, m, only_word(word, mask)))
                ==> self.inserting_range(v0, v, m, first, end),
            forall|v: Seq<u64>| #[trigger] self.changed(a, v, m, self.with(a, m, only_word(word, mask)))
                ==> self.changed(v0, v, m, self.with(v0, m, |i: int| range_mask(i, first, next))),
    {
        range_steps(first, block, end);
        let done = |i: int| range_mask(i, first, block);
        assert forall|v: Seq<u64>| #[trigger] self.changing(a, v, m, self.with(a, m, only_word(word, mask)))
            implies self.inserting_range(v0, v, m, first, end) by {
            self.added_to(v0, a, v, m, done, word, mask, |i: int| range_mask(i, first, end));
        }
        assert forall|v: Seq<u64>| #[trigger] self.changed(a, v, m, self.with(a, m, only_word(word, mask)))
            implies self.changed(v0, v, m, self.with(v0, m, |i: int| range_mask(i, first, next))) by {
            self.added_whole(v0, a, v, m, done, word, mask, |i: int| range_mask(i, first, next));
        }
    }

    /// A step of `remove_range`.
    pub(crate) proof fn range_removed(&self, v0: Seq<u64>, a: Seq<u64>, m: int,
        first: int, block: int, next: int, end: int, word: int, mask: u64)
        requires
            self.wf(), 0 <= m < MAPS, self.fits(a.len()), 0 <= word < self.bits,
            0 <= first <= block < end, block == first || block % 64 == 0, next == next_step(block, end),
            word == block / 64, mask == range_mask(word, block, end),
            self.changed(v0, a, m, self.without(v0, m, first, block)),
        ensures ({
            let bits = self.word_of(a, m, word);
            let n = a.update(self.at(m, self.summary + word), bits & !mask);
            &&& self.removing_range(v0, n, m, first, end)
            &&& self.changed(v0, n, m, self.without(v0, m, first, next))
            &&& bits & mask == 0 ==> self.changed(v0, a, m, self.without(v0, m, first, next))
        }),
    {
        let bits = self.word_of(a, m, word);
        range_steps(first, block, end);
        or_zero();
        self.set_word(a, m, word, bits & !mask);
        assert(bits & mask == 0 ==> bits & !mask == bits) by (bit_vector);
        assert(bits & !mask != 0 ==> bits != 0) by (bit_vector);
    }

    /// What a range added or removed is, block by block.
    pub(crate) proof fn range_blocks(&self, v0: Seq<u64>, v: Seq<u64>, m: int, first: int, block: int, end: int)
        requires 0 <= first, block == end || (block == first && end <= first),
        ensures
            self.changed(v0, v, m, self.with(v0, m, |i: int| range_mask(i, first, block)))
                ==> self.inserted_range(v0, v, m, first, end) || m >= MAPS,
            self.changed(v0, v, m, self.without(v0, m, first, block))
                ==> self.removed_range(v0, v, m, first, end) || m >= MAPS,
    {
        assert forall|i: int| 0 <= i implies #[trigger] range_mask(i, first, block) == range_mask(i, first, end) by {}
        let (added, gone) = (|i: int| range_mask(i, first, block), self.without(v0, m, first, block));
        if self.changed(v0, v, m, self.with(v0, m, added)) {
            assert forall|b: int| 0 <= b < 64 * self.bits implies
                #[trigger] self.has(v, m, b) == (self.has(v0, m, b) || first <= b < end) by {
                range_bit(self.word_of(v0, m, b / 64), first, end, b);
                assert(self.word_of(v, m, b / 64) == self.word_of(v0, m, b / 64) | range_mask(b / 64, first, end));
            }
        }
        if self.changed(v0, v, m, gone) {
            assert forall|b: int| 0 <= b < 64 * self.bits implies
                #[trigger] self.has(v, m, b) == (self.has(v0, m, b) && !(first <= b < end)) by {
                range_bit(self.word_of(v0, m, b / 64), first, end, b);
                assert(self.word_of(v, m, b / 64) == self.word_of(v0, m, b / 64) & !range_mask(b / 64, first, end));
            }
        }
    }
}

// The words a summary names, one after the other.
impl Maps {
    /// `words` lists what the summary names below word `until`.
    pub open(crate) spec fn lists_until(&self, v: Seq<u64>, m: int, words: Seq<usize>, until: int) -> bool {
        &&& forall|j: int, k: int| 0 <= j < k < words.len() ==> #[trigger] words[j] < #[trigger] words[k]
        &&& forall|j: int| 0 <= j < words.len() ==> #[trigger] words[j] < until
        &&& forall|i: int| 0 <= i < until ==> #[trigger] self.names(v, m, i) == words.contains(i as usize)
    }

    pub(crate) proof fn list_next(&self, v: Seq<u64>, m: int, words: Seq<usize>, from: int, next: int, rest: u64, lowest: int)
        requires
            0 <= from, from + 64 <= 64 * self.summary <= usize::MAX, 0 <= next <= 64, 0 <= lowest < 64,
            self.lists_until(v, m, words, from + next), bit(rest, lowest),
            forall|k: int| from + next <= k < from + 64 ==> #[trigger] self.names(v, m, k) == bit(rest, k - from),
            forall|k: int| 0 <= k < next ==> !#[trigger] bit(rest, k),
            forall|k: int| 0 <= k < lowest ==> !#[trigger] bit(rest, k),
        ensures self.lists_until(v, m, words.push((from + lowest) as usize), from + lowest + 1),
    {
        let i = from + lowest;
        let all = words.push(i as usize);
        assert forall|k: int| 0 <= k < i + 1 implies #[trigger] self.names(v, m, k) == all.contains(k as usize) by {
            if words.contains(k as usize) {
                assert(all[words.index_of(k as usize)] == k as usize);
            }
            assert(all[words.len() as int] == i as usize);
            if from + next <= k {
                assert(self.names(v, m, k) == bit(rest, k - from));
            }
        }
    }

    pub(crate) proof fn list_none(&self, v: Seq<u64>, m: int, words: Seq<usize>, from: int, next: int, rest: u64)
        requires
            0 <= from, from + 64 <= usize::MAX, 0 <= next <= 64, self.lists_until(v, m, words, from + next), rest == 0,
            forall|k: int| from + next <= k < from + 64 ==> #[trigger] self.names(v, m, k) == bit(rest, k - from),
        ensures self.lists_until(v, m, words, from + 64),
    {
        no_bits();
    }
}

// A map is emptied, or moved.
impl Maps {
    /// The words of `set` are cleared, and the summary is as it was.
    pub open(crate) spec fn partly_cleared(&self, v0: Seq<u64>, v: Seq<u64>, m: int, set: spec_fn(int) -> bool) -> bool {
        &&& self.only(v0, v, m, m)
        &&& forall|i: int| 0 <= i < self.bits ==> #[trigger] self.word_of(v, m, i) == if set(i) { 0 } else { self.word_of(v0, m, i) }
        &&& forall|i: int| 0 <= i < 64 * self.summary ==> #[trigger] self.names(v, m, i) == self.names(v0, m, i)
    }

    /// The words of `set` are moved, and `from`'s summary is as it was.
    pub open(crate) spec fn partly_moved(&self, v0: Seq<u64>, v: Seq<u64>, from: int, to: int, set: spec_fn(int) -> bool) -> bool {
        &&& self.only(v0, v, from, to)
        &&& self.is(v, to, self.with(v0, to, self.taken(v0, from, set)))
        &&& self.keeps_noted(v0, v, to)
        &&& forall|i: int| 0 <= i < self.bits ==> #[trigger] self.word_of(v, from, i) == if set(i) { 0 } else { self.word_of(v0, from, i) }
        &&& forall|i: int| 0 <= i < 64 * self.summary ==> #[trigger] self.names(v, from, i) == self.names(v0, from, i)
    }

    /// `move_words`, while a word is added to `to`.
    pub(crate) proof fn word_added(&self, v0: Seq<u64>, a: Seq<u64>, from: int, to: int,
        before: spec_fn(int) -> bool, after: spec_fn(int) -> bool, set: spec_fn(int) -> bool, word: int, bits: u64)
        requires
            self.wf(), 0 <= from < MAPS, 0 <= to < MAPS, from != to, self.fits(a.len()), 0 <= word < self.bits,
            self.partly_moved(v0, a, from, to, before), bits == self.word_of(a, from, word), bits != 0, set(word),
            forall|i: int| #[trigger] before(i) ==> set(i),
        ensures
            forall|n: Seq<u64>| #[trigger] self.changing(a, n, to, self.with(a, to, only_word(word, bits)))
                ==> self.moving(v0, n, from, to, set),
    {
        assert forall|n: Seq<u64>| #[trigger] self.changing(a, n, to, self.with(a, to, only_word(word, bits)))
            implies self.moving(v0, n, from, to, set) by {
            self.added_to(v0, a, n, to, self.taken(v0, from, before), word, bits, self.taken(v0, from, set));
            self.other(a, n, to, from);
            or_zero();
            assert forall|i: int| 0 <= i < self.bits && before(i) implies
                #[trigger] self.word_of(n, to, i) == self.word_of(v0, to, i) | self.word_of(v0, from, i) by {
                assert(self.word_of(a, to, i) == self.word_of(v0, to, i) | self.word_of(v0, from, i));
            }
        }
    }

    /// `move_words`, once it is added and when it is cleared in `from`.
    pub(crate) proof fn word_taken(&self, v0: Seq<u64>, a: Seq<u64>, b: Seq<u64>, from: int, to: int,
        before: spec_fn(int) -> bool, after: spec_fn(int) -> bool, set: spec_fn(int) -> bool, word: int, bits: u64)
        requires
            self.wf(), 0 <= from < MAPS, 0 <= to < MAPS, from != to, self.fits(a.len()), 0 <= word < self.bits,
            self.partly_moved(v0, a, from, to, before), bits == self.word_of(a, from, word), bits != 0,
            self.changed(a, b, to, self.with(a, to, only_word(word, bits))),
            forall|i: int| 0 <= i <= usize::MAX ==> #[trigger] after(i) == (before(i) || i == word),
            forall|i: int| #[trigger] after(i) ==> set(i),
        ensures ({
            let n = b.update(self.at(from, self.summary + word), 0);
            self.partly_moved(v0, n, from, to, after) && self.moving(v0, n, from, to, set)
        }),
    {
        let n = b.update(self.at(from, self.summary + word), 0);
        self.added_whole(v0, a, b, to, self.taken(v0, from, before), word, bits, self.taken(v0, from, after));
        self.other(a, b, to, from);
        self.set_word(b, from, word, 0);
        self.other(b, n, from, to);
        or_zero();
    }

    /// The first `done` words of map `m`'s summary are cleared, and any
    /// of the others may be.
    pub open(crate) spec fn unnaming(&self, v0: Seq<u64>, v: Seq<u64>, m: int, done: int) -> bool {
        &&& self.only(v0, v, m, m)
        &&& forall|i: int| 0 <= i < self.bits ==> #[trigger] self.word_of(v, m, i) == self.word_of(v0, m, i)
        &&& forall|i: int| 0 <= i < 64 * self.summary ==>
            (#[trigger] self.names(v, m, i) ==> i >= 64 * done && self.names(v0, m, i))
    }

    pub(crate) proof fn unname(&self, v0: Seq<u64>, v: Seq<u64>, m: int, q: int)
        requires self.wf(), 0 <= m < MAPS, self.fits(v.len()), 0 <= q < self.summary, self.unnaming(v0, v, m, q),
        ensures
            self.unnaming(v0, v.update(self.at(m, q), 0), m, q + 1),
            v[self.at(m, q)] == 0 ==> self.unnaming(v0, v, m, q + 1),
    {
        self.layout(m);
        no_bits();
        let n = v.update(self.at(m, q), 0);
        assert forall|i: int| 0 <= i < self.bits implies #[trigger] self.word_of(n, m, i) == self.word_of(v, m, i) by {}
        assert forall|i: int| 0 <= i < 64 * self.summary implies
            #[trigger] self.names(n, m, i) == (i / 64 != q && self.names(v, m, i)) by {}
    }
}

// Several maps as one.
impl Maps {
    pub(crate) proof fn any_next(&self, v: Seq<u64>, maps: Seq<usize>, j: int, at: int, before: u64, all: u64)
        requires
            0 <= j < maps.len(),
            all == if maps[j] < MAPS { before | v[self.at(maps[j] as int, at)] } else { before },
            forall|k: int| 0 <= k < 64 ==> #[trigger] bit(before, k) == self.any(v, maps.take(j), at, k),
        ensures forall|k: int| 0 <= k < 64 ==> #[trigger] bit(all, k) == self.any(v, maps.take(j + 1), at, k),
    {
        let (some, more) = (maps.take(j), maps.take(j + 1));
        assert forall|k: int| 0 <= k < 64 implies #[trigger] bit(all, k) == self.any(v, more, at, k) by {
            let (x, b) = (v[self.at(maps[j] as int, at)], k as u64);
            assert((before | x) & (1u64 << b) != 0 <==> before & (1u64 << b) != 0 || x & (1u64 << b) != 0) by (bit_vector);
            assert(bit(before, k) == self.any(v, some, at, k));
            assert(more[j] == maps[j]);
            assert(forall|i: int| 0 <= i < j ==> some[i] == #[trigger] more[i]);
            if self.any(v, some, at, k) {
                let i = choose|i: int| 0 <= i < some.len() && #[trigger] some[i] < MAPS && bit(v[self.at(some[i] as int, at)], k);
                assert(more[i] == some[i]);
            }
        }
    }

    /// No block of `from..end` is found in `start..until`.
    pub open(crate) spec fn none_from(&self, v: Seq<u64>, maps: Seq<usize>, start: int, from: int, end: int, until: int) -> bool {
        forall|c: int| start <= c < until && from <= c < end ==> !#[trigger] self.found(v, maps, c)
    }

    /// `first_in`: no block is found before word `word`, the next one
    /// that the summary names.
    pub(crate) proof fn none_before(&self, v: Seq<u64>, maps: Seq<usize>, from: int, end: int, i: int, next: int, summary: u64, word: int)
        requires
            0 <= from, 0 <= i, 0 <= next <= 64, 64 * i <= word <= 64 * i + 64,
            self.none_from(v, maps, 4096 * i, from, end, 64 * (64 * i + next)),
            forall|k: int| 0 <= k < 64 ==> #[trigger] bit(summary, k)
                == (next <= k && from / 64 <= 64 * i + k <= (end - 1) / 64 && self.any(v, maps, i, k)),
            forall|k: int| 0 <= k < word - 64 * i ==> !#[trigger] bit(summary, k),
        ensures self.none_from(v, maps, 4096 * i, from, end, 64 * word),
    {
        assert forall|c: int| 4096 * i <= c < 64 * word && from <= c < end implies !#[trigger] self.found(v, maps, c) by {
            if c >= 64 * (64 * i + next) {
                assert(!bit(summary, c / 64 - 64 * i));
            }
        }
    }

    /// `first_in`: `block` is the first of word `64 i + k`, which the
    /// summary names, and there is none before that word.
    pub(crate) proof fn found_in_word(&self, v: Seq<u64>, maps: Seq<usize>, from: int, end: int, i: int, k: int, block: int)
        requires
            0 <= i, 0 <= k < 64, self.any(v, maps, i, k), from <= block, block / 64 == 64 * i + k,
            self.any(v, maps, self.summary + 64 * i + k, block % 64),
            self.none_from(v, maps, 4096 * i, from, end, 64 * (64 * i + k)),
            forall|c: int| from <= c < block && c / 64 == 64 * i + k
                ==> !#[trigger] self.any(v, maps, self.summary + 64 * i + k, c % 64),
        ensures
            self.found(v, maps, block), 4096 * i <= block,
            self.none_from(v, maps, 4096 * i, from, end, block),
            end <= block ==> self.none_from(v, maps, 4096 * i, from, end, 4096 * i + 4096),
    {
        assert forall|c: int| 4096 * i <= c < block && from <= c < end implies !#[trigger] self.found(v, maps, c) by {
            if c >= 64 * (64 * i + k) {
                assert(c / 64 == 64 * i + k);
            }
        }
    }

    /// Nor before bit `at` of that word, of which `bits` are those from
    /// block `from` on: at the word's end, where it has none.
    pub(crate) proof fn none_in_word(&self, v: Seq<u64>, maps: Seq<usize>, from: int, word: int, bits: u64, at: int)
        requires
            0 <= from, 0 <= at <= 64,
            forall|k: int| 0 <= k < 64 ==> #[trigger] bit(bits, k)
                == (self.any(v, maps, self.summary + word, k) && from <= 64 * word + k),
            forall|k: int| 0 <= k < at ==> !#[trigger] bit(bits, k),
        ensures
            forall|c: int| from <= c && c / 64 == word && c % 64 < at ==> !#[trigger] self.any(v, maps, self.summary + word, c % 64),
    {
        assert forall|c: int| from <= c && c / 64 == word && c % 64 < at implies !#[trigger] self.any(v, maps, self.summary + word, c % 64) by {
            assert(!bit(bits, c % 64));
        }
    }
}

// Bits.

pub(crate) proof fn no_bits()
    ensures forall|k: int| !#[trigger] bit(0, k),
{
    assert forall|k: int| !#[trigger] bit(0, k) by {
        let k = k as u64;
        assert(0u64 & (1u64 << k) == 0) by (bit_vector);
    }
}

/// Adding nothing changes nothing, nor does taking nothing away.
pub(crate) proof fn or_zero()
    ensures
        forall|x: u64, y: u64| y == 0 ==> #[trigger] (x | y) == x,
        forall|x: u64, y: u64| y == 0 ==> #[trigger] (x & !y) == x,
{
    assert(forall|x: u64, y: u64| y == 0 ==> #[trigger] (x | y) == x) by (bit_vector);
    assert(forall|x: u64, y: u64| y == 0 ==> #[trigger] (x & !y) == x) by (bit_vector);
}

/// The shifted masks keep the bits from `n` on, and those up to `n`.
pub(crate) proof fn bits_kept(x: u64, n: int)
    requires 0 <= n < 64,
    ensures
        forall|k: int| 0 <= k < 64 ==> #[trigger] bit(x & (u64::MAX << (n as u64)), k) == (bit(x, k) && k >= n),
        forall|k: int| 0 <= k < 64 ==> #[trigger] bit(x & (u64::MAX >> ((63 - n) as u64)), k) == (bit(x, k) && k <= n),
{
    let n = n as u64;
    assert forall|k: int| 0 <= k < 64 implies #[trigger] bit(x & (u64::MAX << n), k) == (bit(x, k) && k >= n) by {
        let k = k as u64;
        assert((x & (u64::MAX << n)) & (1u64 << k) != 0 <==> x & (1u64 << k) != 0 && k >= n) by (bit_vector) requires k < 64, n < 64;
    }
    assert forall|k: int| 0 <= k < 64 implies #[trigger] bit(x & (u64::MAX >> ((63 - n) as u64)), k) == (bit(x, k) && k <= n) by {
        let k = k as u64;
        assert((x & (u64::MAX >> sub(63, n))) & (1u64 << k) != 0 <==> x & (1u64 << k) != 0 && k <= n) by (bit_vector) requires k < 64, n < 64;
    }
}

/// A step of a range: the masks of what is done up to `block`, up to the
/// next step and up to the end.
pub(crate) proof fn range_steps(first: int, block: int, end: int)
    requires 0 <= first <= block < end, block == first || block % 64 == 0,
    ensures
        range_mask(block / 64, first, block) == 0,
        range_mask(block / 64, first, end) == range_mask(block / 64, block, end),
        forall|i: int| 0 <= i ==> #[trigger] range_mask(i, first, next_step(block, end))
            == if i == block / 64 { range_mask(i, block, end) } else { range_mask(i, first, block) },
        forall|i: int| 0 <= i ==> #[trigger] range_mask(i, first, block) == 0 || range_mask(i, first, block) == range_mask(i, first, end),
{
}

/// What a range's mask adds to a word `x` and takes from it: block `b`
/// of its word, exactly when the block is in the range.
pub(crate) proof fn range_bit(x: u64, first: int, end: int, b: int)
    requires 0 <= b,
    ensures
        bit(x | range_mask(b / 64, first, end), b % 64) == (bit(x, b % 64) || first <= b < end),
        bit(x & !range_mask(b / 64, first, end), b % 64) == (bit(x, b % 64) && !(first <= b < end)),
{
    let (low, high) = (within_word(first - 64 * (b / 64)), within_word(end - 64 * (b / 64)));
    let (l, n, k, mask) = (low as u64, (high - low) as u64, (b % 64) as u64, range_mask(b / 64, first, end));
    if low < high {
        assert(((u64::MAX >> sub(64, n)) << l) & (1u64 << k) != 0 <==> l <= k && k < l + n) by (bit_vector)
            requires k < 64, l < 64, 1 <= n, l + n <= 64;
        assert(sub(64, n) == (64 - (high - low)) as u64);
        assert(mask == (u64::MAX >> sub(64, n)) << l);
        assert(low <= b % 64 < high <==> first <= b < end);
    }
    no_bits();
    assert(bit(mask, b % 64) == (first <= b < end));
    assert((x | mask) & (1u64 << k) != 0 <==> x & (1u64 << k) != 0 || mask & (1u64 << k) != 0) by (bit_vector);
    assert((x & !mask) & (1u64 << k) != 0 <==> x & (1u64 << k) != 0 && mask & (1u64 << k) == 0) by (bit_vector) requires k < 64;
}

/// The words given up to the `j`th, and the next.
pub(crate) proof fn given_next(words: Seq<usize>, j: int)
    requires 0 <= j < words.len(),
    ensures
        forall|i: int| 0 <= i <= usize::MAX ==>
            #[trigger] given(words.take(j + 1))(i) == (given(words.take(j))(i) || i == words[j]),
        forall|i: int| #[trigger] given(words.take(j))(i) ==> given(words)(i),
        forall|i: int| #[trigger] given(words.take(j + 1))(i) ==> given(words)(i),
        given(words)(words[j] as int),
{
    let (before, after) = (words.take(j), words.take(j + 1));
    assert(after =~= before.push(words[j]));
    assert(words.contains(words[j]));
    assert forall|x: usize| #[trigger] after.contains(x) == (before.contains(x) || x == words[j]) by {
        if before.contains(x) {
            assert(after[before.index_of(x)] == x);
        }
        assert(after[j] == words[j]);
    }
    assert forall|x: usize| #[trigger] before.contains(x) implies words.contains(x) by {
        assert(words[before.index_of(x)] == x);
    }
}

pub(crate) proof fn lowest_bit(x: u64)
    requires x != 0,
    ensures
        x.trailing_zeros() < 64, bit(x, x.trailing_zeros() as int), (x & (x - 1) as u64) < x,
        forall|k: int| 0 <= k < x.trailing_zeros() ==> !#[trigger] bit(x, k),
        forall|k: int| 0 <= k < 64 ==> #[trigger] bit(x & (x - 1) as u64, k) == (bit(x, k) && k != x.trailing_zeros()),
{
    axiom_u64_trailing_zeros(x);
    let l = x.trailing_zeros() as u64;
    assert(x & sub(x, 1) < x) by (bit_vector) requires x != 0;
    assert(x & (1u64 << l) != 0) by (bit_vector) requires (x >> l) & 1 == 1, l < 64;
    assert forall|k: int| 0 <= k < l implies !#[trigger] bit(x, k) by {
        let k = k as u64;
        assert(x & (1u64 << k) == 0) by (bit_vector) requires x << sub(64, l) == 0, k < l, l < 64;
    }
    assert forall|k: int| 0 <= k < 64 implies #[trigger] bit(x & (x - 1) as u64, k) == (bit(x, k) && k != l) by {
        let k = k as u64;
        assert((x & sub(x, 1)) & (1u64 << k) != 0 <==> x & (1u64 << k) != 0 && k != l) by (bit_vector)
            requires k < 64, l < 64, (x >> l) & 1 == 1, x << sub(64, l) == 0 || l == 0;
    }
}

} // verus!
