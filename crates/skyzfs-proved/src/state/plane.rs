//! The proofs of `discard.rs`: what a change of the plane does to the
//! discards that it notes. Nothing here needs a review as a statement.

use super::*;
#[cfg(verus_keep_ghost)]
use super::{discard::Plane, spec::*, steps::*};
#[cfg(verus_keep_ghost)]
use crate::{
    cuts::model::World,
    maps::{
        proof::*,
        spec::{bit, words_of},
        Maps,
    },
    region::Words,
};

verus! {

/// The summaries name every word that is not zero.
pub(super) open(super) spec fn sums(blocks: int, v: Seq<u64>) -> bool {
    forall|m: int, i: int| 0 <= m < MAPS && 0 <= i < maps_of(blocks).bits ==> #[trigger] maps_of_plane(blocks).noted(v, m, i)
}

/// The donor's discards that the heir's own changes leave.
pub(super) open(super) spec fn left_of(w: World, first: int, also: int) -> ISet<int> {
    ISet::new(|b: int| w.state.discards[also].contains(b) && !w.region().has(first, b))
}

/// `d` with map `from`'s discards moved into map `to`'s.
pub(super) open(super) spec fn joined_in(d: Seq<ISet<int>>, from: int, to: int) -> Seq<ISet<int>> {
    d.update(to, d[to].union(d[from])).update(from, ISet::empty())
}

/// The words `words` of map `also` have lost the bits of `changed`, and nothing
/// else is another.
pub(super) open(super) spec fn is_masked(m: Maps, v0: Seq<u64>, v: Seq<u64>, also: int, changed: spec_fn(int) -> u64, words: Seq<usize>) -> bool {
    &&& m.only(v0, v, also, also) && m.keeps_noted(v0, v, also)
    &&& forall|i: int| 0 <= i < m.bits ==> #[trigger] m.word_of(v, also, i) == if words.contains(i as usize) { m.word_of(v0, also, i) & !changed(i) } else { m.word_of(v0, also, i) }
}

/// One word more.
pub(super) proof fn masked_on(m: Maps, v0: Seq<u64>, a: Seq<u64>, b: Seq<u64>, also: int, changed: spec_fn(int) -> u64, words: Seq<usize>, j: int, bits: u64, c: u64)
    requires
        usize::BITS == 64, m.wf(), 0 <= also < MAPS, 0 <= j < words.len(), forall|j: int, k: int| 0 <= j < k < words.len() ==> #[trigger] words[j] < #[trigger] words[k],
        is_masked(m, v0, a, also, changed, words.take(j)), bits == m.word_or_none(a, also, words[j] as int), words[j] < m.bits ==> c == changed(words[j] as int),
        if bits & c != 0 { m.put(a, b, also, words[j] as int, bits & !c) } else { b == a },
    ensures is_masked(m, v0, b, also, changed, words.take(j + 1)),
{
    let (some, more, w) = (words.take(j), words.take(j + 1), words[j] as int);
    assert(more =~= some.push(words[j]));
    assert(!some.contains(words[j]));
    assert forall|x: usize| #[trigger] more.contains(x) == (some.contains(x) || x == w) by {
        if some.contains(x) { assert(more[some.index_of(x)] == x); }
        assert(more[j] == w);
    }
    assert(bits & c == 0 ==> bits & !c == bits) by (bit_vector);
    assert(0u64 & !c == 0) by (bit_vector);
    assert(0u64 & c == 0) by (bit_vector);
    assert forall|i: int| 0 <= i < m.bits implies #[trigger] m.word_of(b, also, i) == if more.contains(i as usize) { m.word_of(v0, also, i) & !changed(i) } else { m.word_of(v0, also, i) } by {
        assert(m.word_of(a, also, i) == if some.contains(i as usize) { m.word_of(v0, also, i) & !changed(i) } else { m.word_of(v0, also, i) });
    }
    assert forall|i: int| 0 <= i < m.bits && m.noted(v0, also, i) && #[trigger] m.word_of(b, also, i) != 0 implies m.names(b, also, i) by {
        assert(m.word_of(a, also, i) != 0 ==> m.names(a, also, i));
    }
}

/// The maps but `f` and `t` have the discards that they had, and their
/// summaries still name their words.
proof fn others_kept(state_blocks: int, v0: Seq<u64>, v: Seq<u64>, f: int, t: int)
    requires
        usize::BITS == 64, 0 <= state_blocks < MOST, maps_of_plane(state_blocks).wf(), maps_of_plane(state_blocks).fits(v0.len()), 0 <= f < MAPS, 0 <= t < MAPS, sums(state_blocks, v0),
        maps_of_plane(state_blocks).only(v0, v, f, t),
    ensures
        forall|n: int, b: int| 0 <= n < MAPS && n != f && n != t && 0 <= b < state_blocks ==> #[trigger] maps_of_plane(state_blocks).has(v, n, b) == maps_of_plane(state_blocks).has(v0, n, b),
        forall|n: int, i: int| 0 <= n < MAPS && n != f && n != t && 0 <= i < maps_of(state_blocks).bits ==> #[trigger] maps_of_plane(state_blocks).noted(v, n, i),
{
    let m = maps_of_plane(state_blocks);
    assert forall|n: int, at: int| 0 <= n < MAPS && n != f && n != t && 0 <= at < m.stride() implies #[trigger] v[m.at(n, at)] == v0[m.at(n, at)] by {
        m.layout(n);
        super::stores::apart(m, n, f, at);
        super::stores::apart(m, n, t, at);
    }
    assert forall|n: int, b: int| 0 <= n < MAPS && n != f && n != t && 0 <= b < state_blocks implies #[trigger] m.has(v, n, b) == m.has(v0, n, b) by {
        assert(v[m.at(n, m.summary + b / 64)] == v0[m.at(n, m.summary + b / 64)]);
    }
    assert forall|n: int, i: int| 0 <= n < MAPS && n != f && n != t && 0 <= i < m.bits implies #[trigger] m.noted(v, n, i) by {
        m.layout(n);
        assert(m.noted(v0, n, i));
        assert(v[m.at(n, m.summary + i)] == v0[m.at(n, m.summary + i)] && v[m.at(n, i / 64)] == v0[m.at(n, i / 64)]);
    }
}

/// The plane was as `state` has it.
pub(super) open(super) spec fn was<R: Region>(state: &CutState<R>, v0: Seq<u64>) -> bool {
    &&& state.laid_out() && state.maps.inner().wf() && state.dmaps.inner() == maps_of_plane(state.blocks as int) && maps_of_plane(state.blocks as int).wf()
    &&& state.plane_fits() && state.plane_summed()
    &&& state.discards matches Some(plane) && plane.view() == v0
}

/// Every word of `also` that the summary names was masked, and so every one.
pub(super) proof fn plane_masked<R: Region>(state: &CutState<R>, v0: Seq<u64>, plane: Plane, first: int, also: int, words: Seq<usize>)
    requires
        was(state, v0), 0 <= first < MAPS, 0 <= also < MAPS, state.dmaps.inner().lists_names(v0, also, words),
        is_masked(state.dmaps.inner(), v0, plane.view(), also, |i: int| state.maps.inner().word_of(state.words(), first, i), words),
    ensures
        sums(state.blocks as int, plane.view()), plane.view().len() == v0.len(),
        discards_in(state.blocks as int, Some(plane)) == state.noted_discards().update(also, ISet::new(|b: int| state.noted_discards()[also].contains(b) && !state.region_in(state.words()).has(first, b))),
{
    let (blocks, v) = (state.blocks as int, plane.view());
    let m = maps_of_plane(blocks);
    maps_fit(state);
    m.layout(also);
    others_kept(blocks, v0, v, also, also);
    assert forall|i: int| 0 <= i < m.bits implies #[trigger] m.word_of(v, also, i) == m.word_of(v0, also, i) & !maps_of(blocks).word_of(state.words(), first, i) && m.noted(v, also, i) by {
        assert(m.noted(v0, also, i));
        let c = maps_of(blocks).word_of(state.words(), first, i);
        assert(0u64 & !c == 0) by (bit_vector);
        assert(m.names(v0, also, i) == words.contains(i as usize));
    }
    let left = ISet::new(|b: int| state.noted_discards()[also].contains(b) && !state.region_in(state.words()).has(first, b));
    assert forall|b: int| 0 <= b < blocks implies #[trigger] m.has(v, also, b) == (m.has(v0, also, b) && !maps_of(blocks).has(state.words(), first, b)) by {
        let (x, c, k) = (m.word_of(v0, also, b / 64), maps_of(blocks).word_of(state.words(), first, b / 64), (b % 64) as u64);
        assert(m.word_of(v, also, b / 64) == x & !c);
        assert((x & !c) & (1u64 << k) != 0 <==> x & (1u64 << k) != 0 && !(c & (1u64 << k) != 0)) by (bit_vector) requires k < 64;
    }
    assert(discards_in(blocks, Some(plane))[also] =~= left);
    assert forall|n: int| 0 <= n < 4 && n != also implies #[trigger] discards_in(blocks, Some(plane))[n] == state.noted_discards()[n] by {
        assert(discards_in(blocks, Some(plane))[n] =~= state.noted_discards()[n]);
    }
    assert(discards_in(blocks, Some(plane)) =~= state.noted_discards().update(also, left));
}

/// Map `from` was moved into map `to`.
pub(super) proof fn plane_joined<R: Region>(state: &CutState<R>, v0: Seq<u64>, plane: Plane, from: int, to: int)
    requires
        was(state, v0), 0 <= from < MAPS, 0 <= to < MAPS, from != to,
        state.dmaps.inner().moved(v0, plane.view(), from, to, state.dmaps.inner().named_by(v0, from)),
    ensures
        sums(state.blocks as int, plane.view()), plane.view().len() == v0.len(),
        discards_in(state.blocks as int, Some(plane)) == joined_in(state.noted_discards(), from, to),
{
    let (blocks, v) = (state.blocks as int, plane.view());
    let m = maps_of_plane(blocks);
    others_kept(blocks, v0, v, from, to);
    no_bits();
    assert(m.has_all(v0, from, m.named_by(v0, from))) by { assert forall|i: int| 0 <= i < m.bits && #[trigger] m.word_of(v0, from, i) != 0 implies m.names(v0, from, i) by { assert(m.noted(v0, from, i)); } }
    assert forall|i: int| 0 <= i < m.bits implies #[trigger] m.noted(v, to, i) && m.noted(v, from, i) by { assert(m.noted(v0, to, i) && m.word_of(v, from, i) == 0); }
    assert forall|b: int| 0 <= b < blocks implies m.has(v, to, b) == (m.has(v0, to, b) || m.has(v0, from, b)) && !m.has(v, from, b) by {
        let (i, k) = (b / 64, (b % 64) as u64);
        let (x, y) = (m.word_of(v0, to, i), m.word_of(v0, from, i));
        assert(m.noted(v0, from, i) && m.word_of(v, from, i) == 0);
        assert(m.word_of(v, to, i) == x | m.taken(v0, from, m.named_by(v0, from))(i));
        assert((x | y) & (1u64 << k) != 0 <==> x & (1u64 << k) != 0 || y & (1u64 << k) != 0) by (bit_vector);
    }
    let d = discards_in(blocks, Some(plane));
    assert forall|n: int| 0 <= n < 4 implies #[trigger] d[n] =~= joined_in(state.noted_discards(), from, to)[n] by {}
    assert(d =~= joined_in(state.noted_discards(), from, to));
}

/// Map `map` was cleared.
pub(super) proof fn plane_emptied<R: Region>(state: &CutState<R>, v0: Seq<u64>, plane: Plane, map: int)
    requires was(state, v0), 0 <= map < MAPS, state.dmaps.inner().cleared(v0, plane.view(), map, state.dmaps.inner().named_by(v0, map)),
    ensures
        sums(state.blocks as int, plane.view()), plane.view().len() == v0.len(),
        discards_in(state.blocks as int, Some(plane)) == state.noted_discards().update(map, ISet::empty()),
{
    let (blocks, v) = (state.blocks as int, plane.view());
    let m = maps_of_plane(blocks);
    others_kept(blocks, v0, v, map, map);
    no_bits();
    assert(m.has_all(v0, map, m.named_by(v0, map))) by { assert forall|i: int| 0 <= i < m.bits && #[trigger] m.word_of(v0, map, i) != 0 implies m.names(v0, map, i) by { assert(m.noted(v0, map, i)); } }
    assert forall|i: int| 0 <= i < m.bits implies #[trigger] m.noted(v, map, i) by { assert(m.word_of(v, map, i) == 0); }
    assert forall|b: int| 0 <= b < blocks implies !m.has(v, map, b) by { assert(m.word_of(v, map, b / 64) == 0); }
    let d = discards_in(blocks, Some(plane));
    assert forall|n: int| 0 <= n < 4 implies #[trigger] d[n] =~= state.noted_discards().update(map, ISet::empty())[n] by {}
    assert(d =~= state.noted_discards().update(map, ISet::empty()));
}

/// Map `map` lost blocks `first..end`, or got them. The plane had discards `d`.
pub(super) proof fn plane_ranged<R: Region>(state: &CutState<R>, d: Seq<ISet<int>>, p0: Plane, plane: Plane, map: int, first: int, end: int, lost: bool)
    requires
        state.laid_out(), state.dmaps.inner() == maps_of_plane(state.blocks as int), maps_of_plane(state.blocks as int).wf(), sums(state.blocks as int, p0.view()),
        state.dmaps.inner().fits(p0.view().len()), 0 <= map < MAPS, 0 <= first, end <= state.blocks, d == discards_in(state.blocks as int, Some(p0)),
        if lost { state.dmaps.inner().removed_range(p0.view(), plane.view(), map, first, end) } else { state.dmaps.inner().inserted_range(p0.view(), plane.view(), map, first, end) },
    ensures
        sums(state.blocks as int, plane.view()), plane.view().len() == p0.view().len(),
        discards_in(state.blocks as int, Some(plane)) == d.update(map, if lost { d[map].difference(ISet::new(|b: int| first <= b < end)) } else { d[map].union(ISet::new(|b: int| first <= b < end)) }),
{
    let (blocks, v0, v) = (state.blocks as int, p0.view(), plane.view());
    let m = maps_of_plane(blocks);
    m.layout(map);
    others_kept(blocks, v0, v, map, map);
    assert forall|i: int| 0 <= i < m.bits implies #[trigger] m.noted(v, map, i) by { assert(m.noted(v0, map, i)); assert(m.word_of(v, map, i) != 0 ==> m.names(v, map, i)); }
    let (n0, set) = (discards_in(blocks, Some(plane)), ISet::new(|b: int| first <= b < end));
    let to = d.update(map, if lost { d[map].difference(set) } else { d[map].union(set) });
    assert forall|n: int| 0 <= n < 4 implies #[trigger] n0[n] =~= to[n] by {
        assert forall|b: int| 0 <= b < blocks && n == map implies m.has(v, map, b) == (if lost { m.has(v0, map, b) && !(first <= b < end) } else { m.has(v0, map, b) || first <= b < end }) by {}
    }
    assert(n0 =~= to);
}

/// The two steps of a taking are the model's one.
pub(super) proof fn taken_whole(w: World, first: int, also: int, small: int, large: int)
    requires !w.dead, w.state.discards.len() == 4, 0 <= first < 4, 0 <= also < 4, first != also, (small, large) == (also, first) || (small, large) == (first, also),
    ensures joined_in(w.state.discards.update(also, left_of(w, first, also)), small, large) == w.take_discards(first, also, small, large).state.discards,
{
    let d = w.state.discards;
    let d2 = joined_in(d.update(also, left_of(w, first, also)), small, large);
    let to = w.take_discards(first, also, small, large).state.discards;
    assert forall|n: int| 0 <= n < 4 implies #[trigger] d2[n] =~= to[n] by {}
    assert(d2 =~= to);
}

/// A plane of zeros notes no block, as none does.
pub(super) proof fn a_new_plane(blocks: int, plane: Plane)
    requires usize::BITS == 64, 0 <= blocks < MOST, plane.view().len() == words_of(blocks), forall|k: int| 0 <= k < plane.view().len() ==> #[trigger] plane.view()[k] == 0, maps_of_plane(blocks).wf(),
    ensures sums(blocks, plane.view()), maps_of_plane(blocks).fits(plane.view().len()), discards_in(blocks, Some(plane)) == discards_in(blocks, None),
{
    let (v, m) = (plane.view(), maps_of_plane(blocks));
    no_bits();
    assert forall|n: int, i: int| 0 <= n < MAPS && 0 <= i < m.bits implies #[trigger] m.noted(v, n, i) && m.word_of(v, n, i) == 0 by { m.layout(n); }
    let (a, b) = (discards_in(blocks, Some(plane)), discards_in(blocks, None));
    assert forall|n: int, b: int| 0 <= n < 4 && 0 <= b < blocks implies !#[trigger] m.has(v, n, b) by { assert(m.noted(v, n, b / 64)); }
    assert forall|n: int| 0 <= n < 4 implies #[trigger] a[n] =~= b[n] by {}
    assert(a =~= b);
}

/// With no plane no block is noted.
pub(super) proof fn none_noted(blocks: int)
    ensures discards_in(blocks, None) == Seq::new(MAPS as nat, |m: int| ISet::<int>::empty()),
{
    let (a, b) = (discards_in(blocks, None), Seq::new(MAPS as nat, |m: int| ISet::<int>::empty()));
    assert forall|m: int| 0 <= m < 4 implies #[trigger] a[m] =~= b[m] by {}
    assert(a =~= b);
}

} // verus!
