//! The proofs of what a held cut reads and of its lists (`spec.rs`, under
//! "what a held cut reads"). Nothing here needs a review as a statement.

use super::*;
#[cfg(verus_keep_ghost)]
use super::{records::Held, spec::*, steps::*};
#[cfg(verus_keep_ghost)]
use crate::{
    cuts::{proof::how_many, spec as theorem},
    intent::{proof::*, spec::tally},
    maps::{proof::no_bits, spec::bit},
};

verus! {

// ---- lists ----

/// `next` is the first of `set` from `at` on, or there is none.
pub(super) open(super) spec fn is_next(set: ISet<int>, at: int, next: Option<u64>) -> bool {
    match next {
        Some(next) => at <= next && set.contains(next as int) && forall|b: int| at <= b < next ==> !#[trigger] set.contains(b),
        None => forall|b: int| at <= b ==> !#[trigger] set.contains(b),
    }
}

/// `next` is a word, with none of `set` from `at` on before it, and a bit for
/// each block of it that `set` has from `at` on.
pub(super) open(super) spec fn has_next(set: ISet<int>, at: int, next: (u64, u64)) -> bool {
    &&& forall|b: int| at <= b < 64 * next.0 ==> !#[trigger] set.contains(b)
    &&& forall|k: int| 0 <= k < 64 ==> #[trigger] bit(next.1, k) == (at <= 64 * next.0 + k && set.contains(64 * next.0 + k))
}

/// There is no block before bit `k` of the word where no bit is lower: up to
/// the word's end, where it has none.
pub(super) proof fn none_below(set: ISet<int>, at: int, next: (u64, u64), k: int)
    requires has_next(set, at, next), 0 <= k <= 64, forall|i: int| 0 <= i < k ==> !#[trigger] bit(next.1, i),
    ensures forall|b: int| at <= b < 64 * next.0 + k ==> !#[trigger] set.contains(b),
{
    assert forall|b: int| at <= b < 64 * next.0 + k implies !#[trigger] set.contains(b) by {
        if b >= 64 * next.0 {
            let i = b - 64 * next.0;
            assert(!bit(next.1, i) && 64 * next.0 + i == b);
        }
    }
}

/// The lowest bit of a word is its next block, and the others are what comes
/// after that.
pub(super) proof fn lowest_next(set: ISet<int>, at: int, word: u64, bits: u64, lowest: int, others: u64)
    requires
        has_next(set, at, (word, bits)), 0 <= lowest < 64, 64 * word + lowest <= u64::MAX, bit(bits, lowest), forall|k: int| 0 <= k < lowest ==> !#[trigger] bit(bits, k),
        forall|k: int| 0 <= k < 64 ==> #[trigger] bit(others, k) == (bit(bits, k) && k != lowest),
    ensures is_next(set, at, Some((64 * word + lowest) as u64)), has_next(set, 64 * word + lowest + 1, (word, others)),
{
    none_below(set, at, (word, bits), lowest);
    assert(bit((word, bits).1, lowest));
}

/// A list goes on up to the next block, and with it.
pub(super) proof fn list_goes_on(set: ISet<int>, blocks: Seq<u64>, from: int, at: int, next: u64)
    requires from <= at, lists(set, blocks, from, at), is_next(set, at, Some(next)),
    ensures lists(set, blocks, from, next as int), lists(set, blocks.push(next), from, next + 1),
{
    let more = blocks.push(next);
    assert forall|b: int| from <= b < next + 1 && #[trigger] set.contains(b) implies more.contains(b as u64) by {
        if b < next {
            assert(more[blocks.index_of(b as u64)] == b as u64);
        } else {
            assert(more[blocks.len() as int] == next);
        }
    }
}

/// It goes on to `to` where there is none before that.
pub(super) proof fn list_ends(set: ISet<int>, blocks: Seq<u64>, from: int, at: int, to: int)
    requires lists(set, blocks, from, at), forall|b: int| at <= b < to ==> !#[trigger] set.contains(b), at <= to || at == from,
    ensures lists(set, blocks, from, to),
{
}

/// Blocks in rising order are no more than those that they lie among.
pub(super) proof fn list_is_short(blocks: Seq<u64>, from: int, upto: int)
    requires
        from <= upto, forall|i: int, j: int| 0 <= i < j < blocks.len() ==> #[trigger] blocks[i] < #[trigger] blocks[j],
        forall|i: int| 0 <= i < blocks.len() ==> from <= #[trigger] blocks[i] < upto,
    ensures blocks.len() <= upto - from,
    decreases blocks.len(),
{
    if blocks.len() > 0 {
        list_is_short(blocks.drop_last(), from, blocks.last() as int);
    }
}

/// `words` lists the words of the blocks of `set` below `from`, where a word
/// begins or no block can be.
pub(super) open(super) spec fn words_below(set: ISet<int>, words: Seq<usize>, from: int) -> bool {
    &&& lists_words(ISet::new(|b: int| set.contains(b) && b < from), words)
    &&& forall|i: int| 0 <= i < words.len() ==> 64 * #[trigger] words[i] + 64 <= from || from == u64::MAX
}

pub(super) proof fn word_listed(set: ISet<int>, words: Seq<usize>, from: int, next: u64)
    requires 0 <= from, usize::BITS == 64, words_below(set, words, from), is_next(set, from, Some(next)), next < u64::MAX,
    ensures words_below(set, words.push((next / 64) as usize), if next / 64 == u64::MAX / 64 { u64::MAX as int } else { 64 * (next / 64) + 64 }),
{
    let (word, more) = ((next / 64) as usize, words.push((next / 64) as usize));
    let upto = if next / 64 == u64::MAX / 64 { u64::MAX as int } else { 64 * (next / 64) + 64 };
    let (before, after) = (ISet::new(|b: int| set.contains(b) && b < from), ISet::new(|b: int| set.contains(b) && b < upto));
    assert forall|i: int| 0 <= i < more.len() implies has_one_of(after, #[trigger] more[i] as int) by {
        if i < words.len() {
            assert(has_one_of(before, words[i] as int));
            let b = choose|b: int| #[trigger] before.contains(b) && b / 64 == words[i];
            assert(after.contains(b));
        } else {
            assert(after.contains(next as int));
        }
    }
    assert forall|b: int| #[trigger] after.contains(b) implies more.contains((b / 64) as usize) by {
        if b < from {
            assert(before.contains(b));
            assert(more[words.index_of((b / 64) as usize)] == (b / 64) as usize);
        } else {
            assert(more[words.len() as int] == word);
        }
    }
}

// ---- the maps of a cut ----

impl<R: Region> CutState<R> {
    /// Chunk `c` is one of the hole set's.
    pub(super) open(super) spec fn chunk_set(&self, c: int) -> bool {
        let set = record_at(self.blocks as int, self.capacity as int);
        has_bit(self.words().subrange(set + 2, set + 2 + set_words_of(self.blocks as int)), c)
    }
}

/// The summaries lead to every block that one of the maps has.
proof fn found_is_there(maps: crate::maps::Maps, v: Seq<u64>, of: Seq<usize>, b: int)
    requires maps.wf(), 0 <= b < maps.blocks, forall|m: int, i: int| 0 <= m < MAPS && 0 <= i < maps.bits ==> #[trigger] maps.noted(v, m, i),
    ensures found_in(maps, v, of).contains(b) == exists|j: int| 0 <= j < of.len() && #[trigger] of[j] < MAPS && maps.has(v, of[j] as int, b),
{
    if exists|j: int| 0 <= j < of.len() && #[trigger] of[j] < MAPS && maps.has(v, of[j] as int, b) {
        let j = choose|j: int| 0 <= j < of.len() && #[trigger] of[j] < MAPS && maps.has(v, of[j] as int, b);
        no_bits();
        assert(maps.noted(v, of[j] as int, b / 64));
    }
}

/// The next word of the changed blocks or of the discarded ones, the one that
/// comes first or both as one, is the next of either.
pub(super) proof fn either_next<R: Region>(state: &CutState<R>, maps: Seq<usize>, at: int, changed: (u64, u64), discarded: (u64, u64))
    requires
        state.discards matches Some(plane) && has_next(found_in(state.dmaps.inner(), crate::region::Words::view(&plane), maps), at, discarded),
        has_next(found_in(state.maps.inner(), state.words(), maps), at, changed),
    ensures
        changed.0 < discarded.0 ==> has_next(state.either_found(maps), at, changed),
        discarded.0 < changed.0 ==> has_next(state.either_found(maps), at, discarded),
        changed.0 == discarded.0 ==> has_next(state.either_found(maps), at, (changed.0, changed.1 | discarded.1)),
{
    let (x, y) = (changed.1, discarded.1);
    assert forall|k: int| 0 <= k < 64 implies #[trigger] bit(x | y, k) == (bit(x, k) || bit(y, k)) by {
        let k = k as u64;
        assert((x | y) & (1u64 << k) != 0 <==> x & (1u64 << k) != 0 || y & (1u64 << k) != 0) by (bit_vector);
    }
}

/// The same of the one or two maps of a cut.
proof fn found_in_parts(maps: crate::maps::Maps, v: Seq<u64>, parts: Parts, b: int)
    requires
        maps.wf(), forall|m: int, i: int| 0 <= m < MAPS && 0 <= i < maps.bits ==> #[trigger] maps.noted(v, m, i),
        parts.first < MAPS, parts.also matches Some(also) ==> also < MAPS,
    ensures
        found_in(maps, v, parts.maps()).contains(b)
            == (0 <= b < maps.blocks && (maps.has(v, parts.first as int, b) || (parts.also matches Some(also) && maps.has(v, also as int, b)))),
{
    if 0 <= b < maps.blocks {
        found_is_there(maps, v, parts.maps(), b);
        assert(parts.maps()[0] == parts.first);
        if parts.also is Some { assert(parts.maps()[1] == parts.also->0); }
    }
}

/// The plane has the maps of the region, from word 0 on.
pub(super) proof fn is_maps_of_plane<R: Region>(state: &CutState<R>)
    requires state.laid_out(), state.maps.inner().wf(), state.dmaps.inner().wf(),
    ensures state.dmaps.inner() == maps_of_plane(state.blocks as int), maps_of_plane(state.blocks as int).wf(),
{
    maps_fit(state);
}

/// What the looks through the maps of a cut find: the blocks of its map, and
/// those that it holds as discarded.
pub(super) proof fn cut_found<R: Region>(state: &CutState<R>, cut: &Held)
    requires state.listable(), state.dmaps.inner().wf(), cut.is_cut(state.region_in(state.words())),
    ensures ({
        let e = cut.entry as int;
        let maps = cut.parts.maps();
        let changed = found_in(state.maps.inner(), state.words(), maps);
        &&& state.maps.inner().fits(state.words().len()) && state.region_in(state.words()).entry_right(e)
        &&& forall|b: int| #[trigger] changed.contains(b) == state.region_in(state.words()).in_cut(e, b)
        &&& if state.looks().counts_every_block(e) {
            (forall|b: int| #[trigger] state.carried(e).contains(b) == (0 <= b < state.blocks)) && forall|b: int| #[trigger] state.holds_blocks(e).contains(b) == (0 <= b < state.blocks)
        } else {
            changed == state.holds_blocks(e) && state.either_found(maps) == state.carried(e)
        }
        &&& match state.discards {
            Some(plane) => found_in(state.dmaps.inner(), crate::region::Words::view(&plane), maps) == state.discarded_blocks(e),
            None => forall|b: int| !#[trigger] state.discarded_blocks(e).contains(b),
        }
    }),
{
    let (s, e, v, maps) = (state.looks(), cut.entry as int, state.words(), cut.parts.maps());
    maps_fit(state);
    is_maps_of_plane(state);
    assert(s.region.entry_right(e));
    let changed = found_in(state.maps.inner(), v, maps);
    assert forall|b: int| #[trigger] changed.contains(b) == s.region.in_cut(e, b) by { found_in_parts(state.maps.inner(), v, cut.parts, b); }
    if let Some(plane) = state.discards {
        let v = crate::region::Words::view(&plane);
        assert forall|b: int| #[trigger] found_in(state.dmaps.inner(), v, maps).contains(b) == s.discarded_in(e, b) by {
            found_in_parts(state.dmaps.inner(), v, cut.parts, b);
        }
        assert(found_in(state.dmaps.inner(), v, maps) =~= state.discarded_blocks(e));
    }
    assert(forall|b: int| #[trigger] s.discarded_in(e, b) ==> 0 <= b < state.blocks);
    if !s.counts_every_block(e) {
        assert(changed =~= state.holds_blocks(e));
        assert(state.either_found(maps) =~= state.carried(e));
    }
}

// ---- the maps after a cut ----

/// Map `m` is of the open map, or of one of the first `j` cuts of the list
/// that is newer than `number`.
pub(super) open(super) spec fn newer_below(r: theorem::Region, holds: Seq<Held>, number: u64, j: int, m: int) -> bool {
    m == r.open || r.also == Some(m)
        || exists|i: int| 0 <= i < j && (#[trigger] holds[i]).number > number && (m == holds[i].parts.first || holds[i].parts.also == Some(m as usize))
}

/// The parts of the open map, or of a cut, as a list.
pub(super) proof fn parts_listed(parts: Parts)
    ensures forall|m: usize| #[trigger] parts.maps().contains(m) == (m == parts.first || parts.also == Some(m)),
{
    assert(parts.maps()[0] == parts.first);
    if parts.also is Some { assert(parts.maps()[1] == parts.also->0); }
}

pub(super) proof fn newer_goes_on(r: theorem::Region, holds: Seq<Held>, number: u64, j: int, before: Seq<usize>, maps: Seq<usize>)
    requires
        0 <= j < holds.len(), forall|m: usize| #[trigger] before.contains(m) == newer_below(r, holds, number, j, m as int),
        maps == if holds[j].number > number { before + holds[j].parts.maps() } else { before },
    ensures forall|m: usize| #[trigger] maps.contains(m) == newer_below(r, holds, number, j + 1, m as int),
{
    parts_listed(holds[j].parts);
    let more = holds[j].parts.maps();
    assert forall|m: usize| #[trigger] maps.contains(m) == newer_below(r, holds, number, j + 1, m as int) by {
        if holds[j].number > number {
            if before.contains(m) { assert(maps[before.index_of(m)] == m); }
            if more.contains(m) { assert(maps[before.len() + more.index_of(m)] == m); }
            if maps.contains(m) {
                let i = maps.index_of(m);
                assert(if i < before.len() { before[i] == m } else { more[i - before.len()] == m });
            }
        }
    }
}

pub(super) proof fn newer_listed(r: theorem::Region, holds: Seq<Held>, number: u64)
    requires lists_cuts(holds, r),
    ensures forall|m: usize| #[trigger] newer_below(r, holds, number, holds.len() as int, m as int) == newer_has(r, number, m as int),
{
    assert forall|m: usize| #[trigger] newer_below(r, holds, number, holds.len() as int, m as int) == newer_has(r, number, m as int) by {
        if newer_below(r, holds, number, holds.len() as int, m as int) && !(m == r.open || r.also == Some(m as int)) {
            let i = choose|i: int| 0 <= i < holds.len() && (#[trigger] holds[i]).number > number && (m == holds[i].parts.first || holds[i].parts.also == Some(m));
            assert(holds[i].is_cut(r) && r.held(holds[i].entry as int));
        }
        if exists|j: int| #[trigger] r.held(j) && r.cuts[j].number > number && (m == r.cuts[j].first || r.cuts[j].also == Some(m as int)) {
            let e = choose|j: int| #[trigger] r.held(j) && r.cuts[j].number > number && (m == r.cuts[j].first || r.cuts[j].also == Some(m as int));
            let i = choose|i: int| 0 <= i < holds.len() && (#[trigger] holds[i]).entry == e;
            assert(holds[i].is_cut(r));
        }
    }
}

/// The looks through those maps find what changed after the cut.
pub(super) proof fn newer_found<R: Region>(state: &CutState<R>, holds: Seq<Held>, number: u64, maps: Seq<usize>)
    requires
        state.laid_out(), state.maps.inner().wf(), state.summed(state.words()), lists_cuts(holds, state.region_in(state.words())),
        forall|m: usize| #[trigger] maps.contains(m) == newer_below(state.region_in(state.words()), holds, number, holds.len() as int, m as int),
        forall|i: int| 0 <= i < maps.len() ==> #[trigger] maps[i] < MAPS,
    ensures found_in(state.maps.inner(), state.words(), maps) == changed_since(state.region_in(state.words()), number),
{
    let (r, v) = (state.region_in(state.words()), state.words());
    maps_fit(state);
    newer_listed(r, holds, number);
    let (inner, changed) = (state.maps.inner(), changed_since(r, number));
    assert forall|m: int| #[trigger] newer_has(r, number, m) && 0 <= m <= usize::MAX implies m < MAPS && maps.contains(m as usize) by {
        let n = m as usize;
        assert(newer_below(r, holds, number, holds.len() as int, n as int) && maps.contains(n));
        assert(maps[maps.index_of(n)] == n);
    }
    assert(newer_has(r, number, r.open) && (r.also is Some ==> newer_has(r, number, r.also->0)));
    assert forall|b: int| #[trigger] changed.contains(b) implies exists|m: int| #[trigger] newer_has(r, number, m) && 0 <= m < MAPS && r.has(m, b) by {
        if r.in_open(b) {
            assert(r.has(r.open, b) || r.has(r.also->0, b));
        } else {
            let e = choose|e: int| #[trigger] r.held(e) && r.cuts[e].number > number && r.in_cut(e, b);
            let cut = r.cuts[e];
            assert(newer_has(r, number, cut.first) && (cut.also is Some ==> newer_has(r, number, cut.also->0)));
            assert(r.has(cut.first, b) || r.has(cut.also->0, b));
        }
    }
    assert forall|b: int| found_in(inner, v, maps).contains(b) == #[trigger] changed.contains(b) by {
        if changed.contains(b) {
            let m = choose|m: int| #[trigger] newer_has(r, number, m) && 0 <= m < MAPS && r.has(m, b);
            found_is_there(inner, v, maps, b);
            assert(maps[maps.index_of(m as usize)] == m);
        }
        if found_in(inner, v, maps).contains(b) {
            found_is_there(inner, v, maps, b);
            let j = choose|j: int| 0 <= j < maps.len() && #[trigger] maps[j] < MAPS && inner.has(v, maps[j] as int, b);
            assert(maps.contains(maps[j]));
            let m = maps[j] as int;
            assert(newer_has(r, number, m) && r.has(m, b));
            if !(m == r.open || r.also == Some(m)) {
                let e = choose|e: int| #[trigger] r.held(e) && r.cuts[e].number > number && (m == r.cuts[e].first || r.cuts[e].also == Some(m));
                assert(r.in_cut(e, b));
            }
        }
    }
    assert(found_in(inner, v, maps) =~= changed);
}

/// A block that did not change after cut `e` is in each newer one as in it.
pub(super) proof fn same_since(s: theorem::State, e: int, i: int, b: int)
    requires
        s.rule(), s.rest(), s.chained(), s.region.held(e), s.region.held(i), s.region.cuts[e].number <= s.region.cuts[i].number,
        !s.region.after(e, b),
    ensures (s.instant(i).content)(b) == (s.instant(e).content)(b),
    decreases s.region.cuts[i].number,
{
    let r = s.region;
    assert(r.entries_right(e, i) && r.entry_right(i) && s.cut_right(i, b));
    if i != e {
        assert(!r.in_cut(i, b));
        assert(!(forall|j: int| !#[trigger] s.is_before(j, i))) by {
            if forall|j: int| !#[trigger] s.is_before(j, i) { crate::cuts::stores::lemma_before(s, i); }
        }
        let j = choose|j: int| #[trigger] s.is_before(j, i);
        assert(s.past.at.dom().contains(r.cuts[j].number) && r.entry_right(j));
        same_since(s, e, j, b);
    }
}

/// The newest held cut's instant is a recent one.
proof fn newest_is_recent(s: theorem::State, i: int)
    requires
        s.past_right(), s.region.held(i), s.region.entry_right(i), s.region.cuts[i].number <= s.region.count,
        forall|k: int| #[trigger] s.region.held(k) ==> s.region.cuts[k].number <= s.region.cuts[i].number,
    ensures s.past.at.dom().contains(s.region.cuts[i].number), s.recent(s.region.cuts[i].number),
{
    assert(s.past.released <= s.region.cuts[i].lo < s.region.cuts[i].number);
}

/// And it holds the same now.
pub(super) proof fn same_now(s: theorem::State, e: int, b: int)
    requires s.rule(), s.rest(), s.chained(), s.region.held(e), !s.region.after(e, b),
    ensures s.files.now(b) == Some((s.instant(e).content)(b)),
{
    let r = s.region;
    let any = |i: int| true;
    crate::cuts::stores::lemma_newest(r, any);
    assert(any(e));
    let last = r.newest(any)->0;
    assert forall|k: int| #[trigger] r.held(k) implies r.cuts[k].number <= r.cuts[last].number by { assert(any(k)); }
    assert(0 <= last < 3 && r.cuts[last].number <= r.count);
    same_since(s, e, last, b);
    assert(r.entry_right(last));
    newest_is_recent(s, last);
    assert(s.open_right(b) && !r.in_open(b));
}

// ---- the hole set ----

pub(super) proof fn in_chunks<R: Region>(state: &CutState<R>)
    requires state.laid_out(), state.holes_base is Some, state.region_in(state.words()).holes is Held,
    ensures forall|b: int| 0 <= b < state.blocks ==> #[trigger] state.region_in(state.words()).in_hole(b) == state.chunk_set(b / 16),
{
}

/// In a word of the set, `none` has the chunks from `chunk` on that are no
/// holes, and bit `next` is the first of them, or there is none.
pub(super) proof fn holes_of_word<R: Region>(state: &CutState<R>, base: usize, chunk: int, word: u64, none: u64, next: int)
    requires
        state.laid_out(), state.holes_base == Some(base), 0 <= chunk < chunks_of(state.blocks as int), word == state.words()[base + 2 + chunk / 64],
        forall|k: int| 0 <= k < 64 ==> #[trigger] bit(none, k) == (bit(!word, k) && chunk <= 64 * (chunk / 64) + k),
        0 <= next <= 64, if none == 0 { next == 64 } else { next < 64 && bit(none, next) }, forall|k: int| 0 <= k < next ==> !#[trigger] bit(none, k),
    ensures
        chunk <= 64 * (chunk / 64) + next, forall|c: int| chunk <= c < 64 * (chunk / 64) + next ==> #[trigger] state.chunk_set(c),
        next < 64 ==> !state.chunk_set(64 * (chunk / 64) + next),
{
    let set = record_at(state.blocks as int, state.capacity as int);
    let bits = state.words().subrange(set + 2, set + 2 + set_words_of(state.blocks as int));
    assert(bits[chunk / 64] == word);
    unset_in_word(bits, chunk, none, next);
}

/// The same of the words of a set.
proof fn unset_in_word(bits: Seq<u64>, chunk: int, none: u64, next: int)
    requires
        0 <= chunk < 64 * bits.len(), 0 <= next <= 64, next < 64 ==> bit(none, next), forall|k: int| 0 <= k < next ==> !#[trigger] bit(none, k),
        forall|k: int| 0 <= k < 64 ==> #[trigger] bit(none, k) == (bit(!bits[chunk / 64], k) && chunk <= 64 * (chunk / 64) + k),
    ensures
        chunk <= 64 * (chunk / 64) + next, forall|c: int| chunk <= c < 64 * (chunk / 64) + next ==> #[trigger] has_bit(bits, c),
        next < 64 ==> !has_bit(bits, 64 * (chunk / 64) + next),
{
    let (first, word) = (64 * (chunk / 64), bits[chunk / 64]);
    assert forall|k: int| chunk % 64 <= k < 64 implies #[trigger] bit(none, k) == !has_bit(bits, first + k) by {
        let n = k as u64;
        assert((!word) & (1u64 << n) != 0 <==> word & (1u64 << n) == 0) by (bit_vector) requires n < 64;
        assert((first + k) / 64 == chunk / 64 && (first + k) % 64 == k);
    }
    assert forall|c: int| chunk <= c < first + next implies #[trigger] has_bit(bits, c) by { assert(!bit(none, c - first)); }
}

/// The list of the held cuts has as many as there are.
pub(super) proof fn all_counted(holds: Seq<Held>, r: theorem::Region)
    requires lists_cuts(holds, r), holds.len() <= HELD,
    ensures holds.len() == how_many(r),
{
    let at = |e: int| choose|j: int| 0 <= j < holds.len() && (#[trigger] holds[j]).entry == e;
    assert forall|e: int| #[trigger] r.held(e) implies 0 <= at(e) < holds.len() && holds[at(e)].entry == e by {}
    assert forall|j: int| 0 <= j < holds.len() implies (#[trigger] holds[j]).entry < 3 && r.held(holds[j].entry as int) by { assert(holds[j].is_cut(r)); }
    let has = |e: int| if r.held(e) { at(e) } else { -1 };
    assert(has(0) == has(0) && has(1) == has(1) && has(2) == has(2));
    assert(holds.len() > 0 ==> holds[0].entry < 3);
    assert(holds.len() > 1 ==> holds[1].entry < 3 && holds[0].entry != holds[1].entry);
    assert(holds.len() > 2 ==> holds[2].entry < 3 && holds[0].entry != holds[2].entry && holds[1].entry != holds[2].entry);
}

// ---- a slice ----

pub(super) proof fn nothing_sliced(s: theorem::State, e: int, from: int, slice: Slice)
    requires slice.blocks.len() == 0, slice.zeroes.len() == 0, slice.discards.len() == 0, slice.discard_saved == 0,
    ensures slices(s, e, from, from, slice), blocks_in(slice.discards@, from, from) == 0,
{
}

/// Up to `to` where there is nothing to name between.
pub(super) proof fn slice_skips(s: theorem::State, e: int, from: int, at: int, to: int, slice: Slice)
    requires
        slices(s, e, from, at, slice), from <= at <= to || at == from,
        forall|b: int| at <= b < to ==> !#[trigger] to_read(s, e).contains(b),
        forall|b: int| at <= b < to ==> !#[trigger] s.answers(e, b, theorem::Answer::Zero),
    ensures slices(s, e, from, to, slice), blocks_in(slice.discards@, from, to) == blocks_in(slice.discards@, from, at),
{
    list_ends(to_read(s, e), slice.blocks@, from, at, to);
    if at <= to {
        tally_past(ISet::new(|b: int| in_runs(slice.discards@, b)), from, at, to);
        tally_past(saved(s, e, slice.discards@), from, at, to);
    } else {
        assert(!in_runs(slice.discards@, to));
        assert forall|b: int| !#[trigger] in_runs(slice.zeroes@, b) && !in_runs(slice.discards@, b) by {}
    }
}

/// One more block to read.
pub(super) proof fn read_sliced(s: theorem::State, e: int, from: int, block: u64, before: Slice, slice: Slice)
    requires
        slices(s, e, from, block as int, before), from <= block, to_read(s, e).contains(block as int), slice.blocks@ == before.blocks@.push(block),
        slice == (Slice { blocks: slice.blocks, ..before }),
    ensures slices(s, e, from, block + 1, slice), blocks_in(slice.discards@, from, block + 1) == blocks_in(before.discards@, from, block as int),
{
    list_goes_on(to_read(s, e), before.blocks@, from, block as int, block);
    tally_past(ISet::new(|b: int| in_runs(slice.discards@, b)), from, block as int, block + 1);
    tally_past(saved(s, e, slice.discards@), from, block as int, block + 1);
}

pub(super) proof fn saved_fits(s: theorem::State, e: int, from: int, block: int, slice: Slice)
    requires slices(s, e, from, block, slice), 0 <= from <= block,
    ensures
        slice.discard_saved <= block, slice.discards.len() > 0 ==> slice.discards@.last().0 + slice.discards@.last().1 <= block,
{
    tally_most(saved(s, e, slice.discards@), from, block);
    if slice.discards.len() > 0 {
        let last = slice.discards@.last();
        assert(in_runs(slice.discards@, last.0 + last.1 - 1));
    }
}

/// The blocks of the runs, with one more: it goes on with the last run, or
/// begins one.
proof fn in_one_more(runs: Seq<(u64, u64)>, more: Seq<(u64, u64)>, block: u64)
    requires
        more == if runs.len() > 0 && runs.last().0 + runs.last().1 == block {
            runs.update(runs.len() - 1, (runs.last().0, (runs.last().1 + 1) as u64))
        } else {
            runs.push((block, 1))
        },
        block < u64::MAX,
    ensures forall|b: int| #[trigger] in_runs(more, b) == (in_runs(runs, b) || b == block),
{
    assert forall|b: int| #[trigger] in_runs(more, b) == (in_runs(runs, b) || b == block) by {
        if in_runs(runs, b) {
            let j = choose|j: int| 0 <= j < runs.len() && (#[trigger] runs[j]).0 <= b < runs[j].0 + runs[j].1;
            assert(more[j].0 == runs[j].0 && more[j].1 >= runs[j].1);
        }
        if in_runs(more, b) && b != block {
            let j = choose|j: int| 0 <= j < more.len() && (#[trigger] more[j]).0 <= b < more[j].0 + more[j].1;
            assert(runs[j].0 <= b < runs[j].0 + runs[j].1);
        }
        assert(more.last().0 <= block < more.last().0 + more.last().1);
    }
}

/// One more discarded block in a slice.
pub(super) proof fn discard_sliced(s: theorem::State, e: int, from: int, block: u64, before: Slice, slice: Slice)
    requires
        slices(s, e, from, block as int, before), 0 <= from <= block < u64::MAX, s.discarded_in(e, block as int),
        slice == (Slice { discards: slice.discards, discard_saved: slice.discard_saved, ..before }),
        slice.discard_saved == before.discard_saved + if s.region.in_cut(e, block as int) || s.counts_every_block(e) { 1int } else { 0 },
        ({
            let (runs, n) = (before.discards@, before.discards.len() - 1);
            slice.discards@ == if n >= 0 && runs[n].0 + runs[n].1 == block { runs.update(n, (runs[n].0, (runs[n].1 + 1) as u64)) } else { runs.push((block, 1)) }
        }),
    ensures slices(s, e, from, block + 1, slice), blocks_in(slice.discards@, from, block + 1) == blocks_in(before.discards@, from, block as int) + 1,
{
    let (runs, more) = (before.discards@, slice.discards@);
    saved_fits(s, e, from, block as int, before);
    in_one_more(runs, more, block);
    tally_same(ISet::new(|b: int| in_runs(runs, b)), ISet::new(|b: int| in_runs(more, b)), from, block as int);
    tally_same(saved(s, e, runs), saved(s, e, more), from, block as int);
    list_ends(to_read(s, e), slice.blocks@, from, block as int, block + 1);
    assert(!in_runs(before.zeroes@, block as int));
}

/// A run of zeros, all of it.
pub(super) proof fn zeros_sliced<R: Region>(state: &CutState<R>, e: int, from: int, block: u64, end: u64, before: Slice, slice: Slice)
    requires
        slices(state.looks(), e, from, block as int, before), from <= block < end <= state.blocks,
        slice.zeroes@ == before.zeroes@.push((block, (end - block) as u64)), slice == (Slice { zeroes: slice.zeroes, ..before }),
        state.looks().counts_every_block(e), state.region_in(state.words()).cuts[e].lo == 0,
        forall|b: int| block <= b < end ==> #[trigger] state.region_in(state.words()).in_hole(b),
        forall|b: int| block <= b < end ==> !#[trigger] state.region_in(state.words()).in_cut(e, b),
        forall|j: int| 0 <= j < before.zeroes.len() ==> state.is_whole_run_of_zeros(e, #[trigger] before.zeroes@[j]),
    ensures
        slices(state.looks(), e, from, end as int, slice), blocks_in(slice.discards@, from, end as int) == blocks_in(before.discards@, from, block as int),
{
    let (s, runs, more) = (state.looks(), before.zeroes@, slice.zeroes@);
    assert forall|b: int| #[trigger] in_runs(more, b) == (in_runs(runs, b) || block <= b < end) by {
        if in_runs(runs, b) {
            let j = choose|j: int| 0 <= j < runs.len() && (#[trigger] runs[j]).0 <= b < runs[j].0 + runs[j].1;
            assert(more[j] == runs[j]);
        }
        assert(more.last() == (block, (end - block) as u64));
    }
    assert forall|i: int| 0 <= i < runs.len() implies (#[trigger] runs[i]).0 + runs[i].1 < block by {
        let last = runs[i].0 + runs[i].1 - 1;
        assert(runs[i].1 > 0 && runs[i].0 <= last < runs[i].0 + runs[i].1);
        assert(in_runs(runs, last));
        assert(state.is_whole_run_of_zeros(e, runs[i]) && state.region_in(state.words()).in_hole(block as int));
    }
    assert forall|b: int| block <= b < end implies !#[trigger] to_read(s, e).contains(b) by { assert(state.region_in(state.words()).in_hole(b)); }
    list_ends(to_read(s, e), slice.blocks@, from, block as int, end as int);
    tally_past(ISet::new(|b: int| in_runs(slice.discards@, b)), from, block as int, end as int);
    tally_past(saved(s, e, slice.discards@), from, block as int, end as int);
}

/// Up to `to` where the upload carries nothing between.
proof fn uncarried<R: Region>(state: &CutState<R>, e: int, from: int, at: int, to: int, slice: Slice)
    requires
        slices(state.looks(), e, from, at, slice), 0 <= from <= at, at <= to <= state.blocks || at == from, to <= state.blocks,
        forall|b: int| at <= b < to ==> !#[trigger] state.carried(e).contains(b),
    ensures slices(state.looks(), e, from, to, slice), blocks_in(slice.discards@, from, to) == blocks_in(slice.discards@, from, at),
{
    let s = state.looks();
    assert forall|b: int| at <= b < to implies !#[trigger] to_read(s, e).contains(b) by { assert(!state.carried(e).contains(b)); }
    assert forall|b: int| at <= b < to implies !#[trigger] s.answers(e, b, theorem::Answer::Zero) by { assert(!state.carried(e).contains(b)); }
    slice_skips(s, e, from, at, to, slice);
}

/// Of a list of what the upload carries, block `j` is next, or the end is.
pub(super) proof fn slice_goes_on<R: Region>(state: &CutState<R>, e: int, from: int, at: int, slice: Slice, blocks: Seq<u64>, j: int, upto: int)
    requires
        0 <= from <= at, 0 <= j <= blocks.len(), lists(state.carried(e), blocks, from, upto), at == if j == 0 { from } else { blocks[j - 1] + 1 },
        upto <= state.blocks, slices(state.looks(), e, from, at, slice),
    ensures ({
        let next = if j < blocks.len() { blocks[j] as int } else { upto };
        slices(state.looks(), e, from, next, slice) && blocks_in(slice.discards@, from, next) == blocks_in(slice.discards@, from, at)
            && (j < blocks.len() ==> state.carried(e).contains(next))
    }),
{
    let next = if j < blocks.len() { blocks[j] as int } else { upto };
    assert forall|b: int| at <= b < next implies !#[trigger] state.carried(e).contains(b) by {
        none_between(state.carried(e), blocks, from, upto, j, b);
    }
    uncarried(state, e, from, at, next, slice);
}

/// Between two blocks of a list there is none.
proof fn none_between(set: ISet<int>, blocks: Seq<u64>, from: int, upto: int, j: int, b: int)
    requires
        0 <= from, upto <= u64::MAX, 0 <= j <= blocks.len(), lists(set, blocks, from, upto), if j == 0 { from } else { blocks[j - 1] + 1 } <= b < if j < blocks.len() { blocks[j] as int } else { upto },
    ensures !set.contains(b),
{
    if set.contains(b) {
        let i = blocks.index_of(b as u64);
        assert(blocks.contains(b as u64) && blocks[i] == b as u64);
        if j > 0 && i < j - 1 { assert(blocks[i] < blocks[j - 1]); }
        if j < blocks.len() && i > j { assert(blocks[j] < blocks[i]); }
    }
}

} // verus!
