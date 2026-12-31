//! The proofs of `cuts.rs`: what one store, or a pass over a map, does to
//! the region as the theorem has it. Nothing here needs a review as a
//! statement; the verifier checks all of it.

#[cfg(verus_keep_ghost)]
use super::steps::*;
use super::*;
#[cfg(verus_keep_ghost)]
use crate::{
    cuts::{
        model::{self, done, World},
        proof::*,
        spec as theorem,
        stores::*,
        takings::*,
    },
    maps::{proof::*, spec::bit},
};

verus! {

// ---- the words ----

/// Where the parts of an entry lie.
pub(super) proof fn entry_words(e: int)
    requires 0 <= e < HELD,
    ensures forall|k: int| #![auto] cut_at(e) <= k < cut_at(e) + CUT_WORDS ==> is_of_entry(k) && entry_of(k) == e
        && (k - at::CUTS) % (CUT_WORDS as int) == k - cut_at(e),
{
    assert(e == 0 || e == 1 || e == 2);
}

pub(super) proof fn entry_of_word(k: int)
    requires is_of_entry(k),
    ensures 0 <= entry_of(k) < HELD, k == cut_at(entry_of(k)) + (k - at::CUTS) % (CUT_WORDS as int),
{
}

impl<R: Region> CutState<R> {
    /// Only words of the header changed, or whether the hole set holds.
    pub(super) proof fn header_changed(&self, v0: Seq<u64>, v: Seq<u64>)
        requires
            self.laid_out(), self.maps.inner().wf(), v0.len() == self.words().len(), v.len() == v0.len(),
            forall|k: int| at::HEADER <= k < v.len() && self.holes_base != Some(k as usize) && !self.is_aside(k) ==> #[trigger] v[k] == v0[k],
        ensures
            self.region_in(v) == (theorem::Region {
                count: count_of(v[at::COUNT as int]) as nat, open: open_of(v[at::COUNT as int]) as int,
                also: if v[at::OPEN_ALSO as int] == NO_MAP { None } else { Some(v[at::OPEN_ALSO as int] as int) },
                open_lo: v[at::OPEN_LO as int] as nat, whole: v[at::WHOLE as int] as nat, cuts: Seq::new(3, |i: int| cut_of(v, i)), holes: self.region_in(v).holes, ..self.region_in(v0)
            }),
            (self.holes_base matches Some(base) ==> v[base as int] == v0[base as int]) ==> self.region_in(v).holes == self.region_in(v0).holes,
            self.holes_base matches Some(base) && holes_of(v[base as int]) is Dropped ==> self.region_in(v).holes is Dropped,
            self.summed(v0) ==> self.summed(v),
            forall|i: int| 0 <= i < self.capacity ==> v[#[trigger] record_at(self.blocks as int, i)] == v0[record_at(self.blocks as int, i)],
    {
        maps_fit(self);
        let (m, r0, r) = (maps_of(self.blocks as int), self.region_in(v0), self.region_in(v));
        let set = record_at(self.blocks as int, self.capacity as int);
        assert forall|n: int, at: int| 0 <= n < MAPS && 0 <= at < m.stride() implies #[trigger] v[m.at(n, at)] == v0[m.at(n, at)] by { in_maps(m, n, at); }
        assert forall|n: int| 0 <= n < 4 implies #[trigger] r.maps[n] == r0.maps[n] by {
            assert forall|b: int| 0 <= b < self.blocks implies m.has(v, n, b) == m.has(v0, n, b) by {
                assert(v[m.at(n, m.summary + b / 64)] == v0[m.at(n, m.summary + b / 64)]);
            }
            assert(r.maps[n] =~= r0.maps[n]);
        }
        assert(r.maps =~= r0.maps && r.records =~= r0.records);
        if self.summed(v0) {
            assert forall|n: int, i: int| 0 <= n < MAPS && 0 <= i < m.bits implies #[trigger] m.noted(v, n, i) by {
                m.layout(n);
                assert(m.noted(v0, n, i));
                assert(v[m.at(n, m.summary + i)] == v0[m.at(n, m.summary + i)] && v[m.at(n, i / 64)] == v0[m.at(n, i / 64)]);
            }
        }
        if self.holes_base is Some {
            assert(v.subrange(set + 2, set + 2 + set_words_of(self.blocks as int)) =~= v0.subrange(set + 2, set + 2 + set_words_of(self.blocks as int)));
        }
    }

    /// One word of the header that tells of cuts is stored.
    pub(super) proof fn one_word(&self, at: int, value: u64)
        requires self.laid_out(), self.maps.inner().wf(), self.tells(at), 0 <= at < self.words().len(), at < at::HEADER || (self.holes_base matches Some(base) && base == at && holes_of(value) is Dropped),
        ensures ({
            let (r0, r, v) = (self.region_in(self.words()), self.region_in(self.words().update(at, value)), self.words().update(at, value));
            &&& self.summed(self.words()) ==> self.summed(v)
            &&& self.beside(self.words(), v)
            &&& forall|i: int| 0 <= i < self.capacity ==> v[#[trigger] record_at(self.blocks as int, i)] == self.words()[record_at(self.blocks as int, i)]
            &&& at == at::COUNT ==> r == (theorem::Region { count: count_of(value) as nat, open: open_of(value) as int, ..r0 })
            &&& at == at::OPEN_LO ==> r == (theorem::Region { open_lo: value as nat, ..r0 })
            &&& at == at::OPEN_ALSO ==> r == (theorem::Region { also: if value == NO_MAP { None } else { Some(value as int) }, ..r0 })
            &&& is_of_entry(at) ==> r == r0.with_cut(entry_of(at), cut_of(v, entry_of(at)))
            &&& at >= at::HEADER ==> r == (theorem::Region { holes: theorem::Holes::Dropped, ..r0 })
        }),
    {
        maps_fit(self);
        let (v0, v) = (self.words(), self.words().update(at, value));
        let (r0, r) = (self.region_in(v0), self.region_in(v));
        self.header_changed(v0, v);
        assert(v[at::WHOLE as int] == v0[at::WHOLE as int]);
        assert(self.beside(v0, v));
        assert(at < at::HEADER ==> r.holes == r0.holes);
        if is_of_entry(at) {
            entry_of_word(at);
            assert(r.cuts =~= r0.cuts.update(entry_of(at), cut_of(v, entry_of(at))));
        } else {
            assert(r.cuts =~= r0.cuts);
        }
    }

    /// Word `k` is one that [`Self::region_in`] does not read: the version,
    /// the token, the abandoned cuts, the mark and the newest state, and the
    /// note, which is the last.
    pub(super) open(super) spec fn is_aside(&self, k: int) -> bool {
        k == at::VERSION || at::START <= k < at::START + 2 || k == at::ABANDONED || at::MARK_SEL <= k < at::CUTS || k >= note_at(self.blocks as int, self.capacity as int)
    }

    /// Only those changed.
    pub(super) proof fn beside_cuts(&self, v: Seq<u64>)
        requires
            self.ready(), v.len() == self.words().len(),
            forall|k: int| 0 <= k < v.len() && !self.is_aside(k) ==> #[trigger] v[k] == self.words()[k],
        ensures self.region_in(v) == self.region_in(self.words()), self.summed(self.words()) ==> self.summed(v),
            forall|i: int| 0 <= i < self.capacity ==> v[#[trigger] record_at(self.blocks as int, i)] == self.words()[record_at(self.blocks as int, i)],
    {
        self.cuts_beside(self.words(), v);
    }

    pub(super) proof fn cuts_beside(&self, v0: Seq<u64>, v: Seq<u64>)
        requires
            self.laid_out(), self.maps.inner().wf(), v0.len() == self.words().len(), v.len() == v0.len(),
            forall|k: int| 0 <= k < v.len() && !self.is_aside(k) ==> #[trigger] v[k] == v0[k],
        ensures
            self.region_in(v) == self.region_in(v0), self.summed(v0) ==> self.summed(v),
            forall|i: int| 0 <= i < self.capacity ==> v[#[trigger] record_at(self.blocks as int, i)] == v0[record_at(self.blocks as int, i)],
    {
        maps_fit(self);
        self.header_changed(v0, v);
        assert(self.region_in(v).cuts =~= self.region_in(v0).cuts);
    }

    /// Only maps and records changed, and each map's summary names what it
    /// did.
    pub(super) proof fn framed_is_beside(&self, v: Seq<u64>)
        requires self.laid_out(), self.maps.inner().wf(), self.summed(self.words()), self.framed(self.words(), v),
        ensures self.summed(v), self.beside(self.words(), v),
    {
        maps_fit(self);
        let (m, v0) = (maps_of(self.blocks as int), self.words());
        assert forall|n: int, i: int| 0 <= n < MAPS && 0 <= i < m.bits implies #[trigger] m.noted(v, n, i) by {
            assert(m.keeps_noted(v0, v, n) && m.noted(v0, n, i));
            assert(m.word_of(v, n, i) != 0 ==> m.names(v, n, i));
        }
    }

    /// Only words of entry `e` changed that a cut's state lies in, or whether
    /// it opens as itself.
    pub(super) proof fn spare_words(&self, v: Seq<u64>, e: int)
        requires
            self.ready(), v.len() == self.words().len(), 0 <= e < HELD,
            forall|k: int| 0 <= k < v.len() && !(cut_at(e) + 3 <= k < cut_at(e) + CUT_WORDS) ==> #[trigger] v[k] == self.words()[k],
        ensures
            self.region_in(v) == self.region_in(self.words()), self.summed(self.words()) ==> self.summed(v),
            forall|k: int| 0 <= k < v.len() && !(is_of_entry(k) && entry_of(k) == e) ==> #[trigger] v[k] == self.words()[k],
    {
        let v0 = self.words();
        entry_words(e);
        self.header_changed(v0, v);
        assert(self.region_in(v).cuts =~= self.region_in(v0).cuts);
    }

    /// `now` has the records and the maps that this had.
    pub(super) proof fn ready_still(&self, now: &Self)
        requires
            self.ready(), self.summed(self.words()), self.plane_fits(), now.words().len() == self.words().len(),
            *now == (CutState { region: now.region, ..*self }),
            forall|k: int| at::HEADER <= k < self.words().len() || k == at::WHOLE ==> #[trigger] now.words()[k] == self.words()[k],
            now.region_in(now.words()).shape(), now.region_in(now.words()).count < 0xffff_ffff,
        ensures now.ready(), now.summed(now.words()), now.plane_fits(),
    {
        self.header_changed(self.words(), now.words());
    }

    /// The words right after the store that makes the cut. `v0` had
    /// everything else.
    pub(super) proof fn frozen_first(&self, v0: Seq<u64>, v: Seq<u64>, t: theorem::State, state: Seq<u64>, itself: bool, e: int)
        requires
            self.ready(), self.beside(self.words(), v0), self.region_in(v) == t.region, self.summed(v), v.len() == self.words().len(),
            0 <= e < HELD, is_numbered(t.region, t.region.count as u64, e), entry_has(v, e, state, itself), t.region.shape(), t.region.count < 0xffff_ffff,
            forall|k: int| 0 <= k < v.len() && k != at::COUNT && !(is_of_entry(k) && entry_of(k) == e) ==> #[trigger] v[k] == v0[k],
        ensures self.frozen(t, v, state, itself), newest_of(v) == newest_of(self.words()), mark_of(v) == mark_of(self.words()),
    {
        numbers_differ(t.region);
        assert forall|k: int| at::MARK_SEL <= k < at::CUTS implies #[trigger] v[k] == self.words()[k] by {}
        double_same(self.words(), v, at::MARK_SEL as int, at::MARK as int);
        double_same(self.words(), v, at::NEWEST_SEL as int, at::NEWEST as int);
    }

    /// The store of the count makes the cut: `self` is the state before it,
    /// with the entry written, and `v0` had everything else. `first` is the
    /// state before the freeze.
    pub(super) proof fn cut_made(&self, first: &Self, v0: Seq<u64>, w: World, word: u64, state: Seq<u64>, itself: bool)
        requires
            self.stands(new_entry(w, 3).state), good(w), !w.dead, tidy(w.state), w.steps >= 9, w.region().count + 1 < 0xffff_ffff,
            w.state.files.image.dom() == ISet::<int>::full(), forall|i: int| #[trigger] w.region().held(i) ==> !(w.region().cuts[i].phase is Flushing),
            first.ready(), first.beside(first.words(), v0), self.like(first, self.replaced - first.replaced), v0.len() == self.words().len(),
            entry_has(self.words(), w.region().free_entry(), state, itself),
            forall|k: int| 0 <= k < v0.len() && !(is_of_entry(k) && entry_of(k) == w.region().free_entry()) ==> #[trigger] self.words()[k] == v0[k],
            count_of(word) == w.region().count + 1, open_of(word) == w.region().free_map(),
        ensures ({
            let (t, v) = (w.new_cut().state, self.words().update(at::COUNT as int, word));
            &&& self.region_in(v) == t.region && t.region.shape() && t.rule() && t.cache == w.state.cache && !w.new_cut().dead
            &&& t.region.count == w.region().count + 1
            &&& first.frozen(t, v, state, itself) && newest_of(v) == newest_of(first.words()) && mark_of(v) == mark_of(first.words())
        }),
    {
        let (e, v) = (w.region().free_entry(), self.words().update(at::COUNT as int, word));
        entry_written(w);
        new_cut_keeps(w);
        self.one_word(at::COUNT as int, word);
        entry_words(e);
        assert(v.subrange(cut_at(e) + 4, cut_at(e) + 21) =~= self.words().subrange(cut_at(e) + 4, cut_at(e) + 21));
        first.frozen_first(v0, v, w.new_cut().state, state, itself, e);
    }

    /// The words after more stores of the newest state and the mark.
    proof fn frozen_on(&self, t: theorem::State, v1: Seq<u64>, v: Seq<u64>, state: Seq<u64>, itself: bool)
        requires
            self.ready(), self.frozen(t, v1, state, itself), v.len() == v1.len(),
            forall|k: int| 0 <= k < v.len() && !(at::MARK_SEL <= k < at::CUTS) ==> #[trigger] v[k] == v1[k],
            newest_of(v) == newest_is(state, itself) || (newest_of(v) == newest_of(self.words()) && mark_of(v) == mark_of(self.words())),
            mark_of(v) == mark_of(self.words()) || (mark_of(self.words()) == Some(state) && mark_of(v) is None),
        ensures self.frozen(t, v, state, itself),
    {
        hide(CutState::region_in);
        hide(CutState::summed);
        hide(newest_of);
        hide(mark_of);
        self.cuts_beside(v1, v);
        assert forall|e: int| is_numbered(t.region, t.region.count as u64, e) implies #[trigger] entry_has(v, e, state, itself) by {
            assert(entry_has(v1, e, state, itself));
            assert(v.subrange(cut_at(e) + 4, cut_at(e) + 21) =~= v1.subrange(cut_at(e) + 4, cut_at(e) + 21));
        }
    }

    /// The newest state is stored after the cut was made, and then the mark
    /// goes if it was that state.
    pub(super) proof fn newest_moves(&self, t: theorem::State, v1: Seq<u64>, v: Seq<u64>, state: Seq<u64>, itself: bool)
        requires
            self.ready(), self.frozen(t, v1, state, itself), newest_of(v1) == newest_of(self.words()), mark_of(v1) == mark_of(self.words()),
            doubling(v1, v, at::NEWEST_SEL as int, at::NEWEST as int, Some(state), newest_is(state, itself).1),
        ensures self.frozen(t, v, state, itself), mark_of(v) == mark_of(self.words()),
    {
        double_same(v1, v, at::MARK_SEL as int, at::MARK as int);
        self.frozen_on(t, v1, v, state, itself);
    }

    pub(super) proof fn mark_moves(&self, t: theorem::State, v1: Seq<u64>, v: Seq<u64>, state: Seq<u64>, itself: bool)
        requires
            self.ready(), self.frozen(t, v1, state, itself), newest_of(v1) == newest_is(state, itself), mark_of(v1) == mark_of(self.words()), mark_of(self.words()) == Some(state),
            doubling(v1, v, at::MARK_SEL as int, at::MARK as int, None, 0),
        ensures self.frozen(t, v, state, itself), newest_of(v) == newest_of(v1),
    {
        double_same(v1, v, at::NEWEST_SEL as int, at::NEWEST as int);
        self.frozen_on(t, v1, v, state, itself);
    }

    /// The region is held to no more than what keeps the rule with the files
    /// and the past of `s2`: so it says itself, or `s` has the same.
    pub(super) open(super) spec fn held_on(&self, s: theorem::State, s2: theorem::State) -> bool {
        self.held_to(s2) || (self.held_to(s) && s2 == (theorem::State { region: s2.region, ..s }))
    }

    pub(super) proof fn held_over(&self, s: theorem::State, s2: theorem::State)
        requires self.held_on(s, s2),
        ensures self.held_to(s2),
    {
        assert forall|v: Seq<u64>| self.held_to(s) && #[trigger] self.keeps(s2, v) && s2 == (theorem::State { region: s2.region, ..s }) implies self.keeps(s, v) by {}
    }

    /// The state goes on from `before`: what the region is held to is the same.
    pub(super) proof fn goes_on(&self, before: &Self, s: theorem::State, s2: theorem::State)
        requires
            before.held_to(s), before.beside(before.words(), self.words()), self.like(before, self.replaced - before.replaced),
            self.over_region().rule() == before.over_region().rule(), s2.cache == s.cache, s2.files == s.files, s2.past == s.past,
        ensures self.held_to(s2),
    {
        assert forall|v: Seq<u64>| #[trigger] self.keeps(s2, v) implies (self.over_region().rule())(v) by {
            let (t, t2) = (theorem::State { region: self.region_in(v), ..s }, theorem::State { region: self.region_in(v), ..s2 });
            discards_keep(t2, s.discards);
            assert(t == (theorem::State { discards: s.discards, ..t2 }));
            assert(before.keeps(s, v));
        }
    }

    /// Only the maps `f` and `t` changed.
    pub(super) proof fn maps_changed(&self, v0: Seq<u64>, v: Seq<u64>, f: int, t: int)
        requires
            self.laid_out(), self.maps.inner().wf(), v0.len() == self.words().len(), 0 <= f < MAPS, 0 <= t < MAPS,
            maps_of(self.blocks as int).only(v0, v, f, t), self.summed(v0),
            forall|i: int| 0 <= i < maps_of(self.blocks as int).bits ==> #[trigger] maps_of(self.blocks as int).noted(v, f, i),
            forall|i: int| 0 <= i < maps_of(self.blocks as int).bits ==> #[trigger] maps_of(self.blocks as int).noted(v, t, i),
        ensures
            self.summed(v), self.beside(v0, v),
            self.region_in(v) == (theorem::Region { maps: self.region_in(v).maps, ..self.region_in(v0) }),
            forall|n: int| 0 <= n < 4 && n != f && n != t ==> #[trigger] self.region_in(v).maps[n] == self.region_in(v0).maps[n],
            forall|i: int| 0 <= i < self.capacity ==> v[#[trigger] record_at(self.blocks as int, i)] == v0[record_at(self.blocks as int, i)],
    {
        maps_fit(self);
        let (m, r0, r) = (maps_of(self.blocks as int), self.region_in(v0), self.region_in(v));
        let set = record_at(self.blocks as int, self.capacity as int);
        assert forall|k: int| 0 <= k < v.len() && !(at::HEADER <= k < record_at(self.blocks as int, 0)) implies #[trigger] v[k] == v0[k] by {
            m.layout(f);
            m.layout(t);
        }
        assert forall|n: int, at: int| 0 <= n < MAPS && n != f && n != t && 0 <= at < m.stride() implies #[trigger] v[m.at(n, at)] == v0[m.at(n, at)] by {
            in_maps(m, n, at);
            assert(!m.in_map(f, m.at(n, at)) && !m.in_map(t, m.at(n, at))) by { apart(m, n, f, at); apart(m, n, t, at); }
        }
        assert forall|n: int| 0 <= n < 4 && n != f && n != t implies #[trigger] r.maps[n] == r0.maps[n] by {
            assert forall|b: int| 0 <= b < self.blocks implies m.has(v, n, b) == m.has(v0, n, b) by {
                assert(v[m.at(n, m.summary + b / 64)] == v0[m.at(n, m.summary + b / 64)]);
            }
            assert(r.maps[n] =~= r0.maps[n]);
        }
        assert forall|n: int, i: int| 0 <= n < MAPS && 0 <= i < m.bits implies #[trigger] m.noted(v, n, i) by {
            if n != f && n != t {
                m.layout(n);
                assert(m.noted(v0, n, i));
                assert(v[m.at(n, m.summary + i)] == v0[m.at(n, m.summary + i)] && v[m.at(n, i / 64)] == v0[m.at(n, i / 64)]);
            }
        }
        assert(r.cuts =~= r0.cuts);
        assert(r.records =~= r0.records);
        if self.holes_base is Some {
            assert(v.subrange(set + 2, set + 2 + set_words_of(self.blocks as int)) =~= v0.subrange(set + 2, set + 2 + set_words_of(self.blocks as int)));
        }
    }

    /// `move_into` of one map into another, between two stores: as the model
    /// has it (`Region::moving`).
    pub(super) proof fn while_moving(&self, v: Seq<u64>, f: int, t: int) -> (reached: spec_fn(int) -> nat)
        requires
            self.laid_out(), self.maps.inner().wf(), self.summed(self.words()), 0 <= f < MAPS, 0 <= t < MAPS, f != t,
            ({ let (m, v0) = (maps_of(self.blocks as int), self.words()); m.moving(v0, v, f, t, m.named_by(v0, f)) }),
        ensures
            self.summed(v), self.beside(self.words(), v), self.region_in(v) == self.region_in(self.words()).moving(f, t, reached),
            forall|i: int| 0 <= i < self.capacity ==> v[#[trigger] record_at(self.blocks as int, i)] == self.words()[record_at(self.blocks as int, i)],
            ({ let (m, v0) = (maps_of(self.blocks as int), self.words()); m.moved(v0, v, f, t, m.named_by(v0, f)) }) ==>
                self.region_in(v) == self.region_in(self.words()).moving(f, t, done()),
    {
        maps_fit(self);
        let (m, v0) = (maps_of(self.blocks as int), self.words());
        assert forall|i: int| 0 <= i < m.bits implies #[trigger] m.noted(v, f, i) && m.noted(v, t, i) by { assert(m.noted(v0, f, i) && m.noted(v0, t, i)); }
        self.maps_changed(v0, v, f, t);
        let (r0, r) = (self.region_in(v0), self.region_in(v));
        let reached = |b: int| if r.has(f, b) { if r.has(t, b) { 1nat } else { 0 } } else { 2 };
        no_bits();
        assert forall|b: int| 0 <= b < self.blocks implies r.has(t, b) == (r0.has(t, b) || (r0.has(f, b) && reached(b) >= 1))
            && r.has(f, b) == (r0.has(f, b) && reached(b) < 2) by {
            let (i, k) = (b / 64, (b % 64) as u64);
            assert(m.has(v, f, b) == bit(m.word_of(v, f, i), k as int) && m.has(v, t, b) == bit(m.word_of(v, t, i), k as int));
            assert(m.has(v0, f, b) == bit(m.word_of(v0, f, i), k as int) && m.has(v0, t, b) == bit(m.word_of(v0, t, i), k as int));
            assert(m.noted(v0, f, i));
            let (x, y) = (m.word_of(v0, t, i), m.word_of(v0, f, i));
            assert((x | y) & (1u64 << k) != 0 <==> x & (1u64 << k) != 0 || y & (1u64 << k) != 0) by (bit_vector);
            or_zero();
        }
        assert(r.maps[f] =~= r0.moving(f, t, reached).maps[f] && r.maps[t] =~= r0.moving(f, t, reached).maps[t]);
        assert(r.maps =~= r0.moving(f, t, reached).maps);
        if m.moved(v0, v, f, t, m.named_by(v0, f)) {
            assert(m.has_all(v0, f, m.named_by(v0, f))) by { assert forall|i: int| 0 <= i < m.bits && #[trigger] m.word_of(v0, f, i) != 0 implies m.names(v0, f, i) by { assert(m.noted(v0, f, i)); } }
            assert forall|b: int| 0 <= b < self.blocks implies !r.has(f, b) by { assert(m.word_of(v, f, b / 64) == 0); }
            assert(r.maps[f] =~= r0.moving(f, t, done()).maps[f] && r.maps[t] =~= r0.moving(f, t, done()).maps[t]);
            assert(r.maps =~= r0.moving(f, t, done()).maps);
        }
        reached
    }

    /// `clear`, likewise (`Region::clearing`).
    pub(super) proof fn while_clearing(&self, v: Seq<u64>, n: int) -> (reached: spec_fn(int) -> nat)
        requires
            self.laid_out(), self.maps.inner().wf(), self.summed(self.words()), 0 <= n < MAPS,
            ({ let (m, v0) = (maps_of(self.blocks as int), self.words()); m.clearing(v0, v, n, m.named_by(v0, n)) }),
        ensures
            self.summed(v), self.beside(self.words(), v), self.region_in(v) == self.region_in(self.words()).clearing(n, reached),
            forall|i: int| 0 <= i < self.capacity ==> v[#[trigger] record_at(self.blocks as int, i)] == self.words()[record_at(self.blocks as int, i)],
            ({ let (m, v0) = (maps_of(self.blocks as int), self.words()); m.cleared(v0, v, n, m.named_by(v0, n)) }) ==>
                self.region_in(v) == self.region_in(self.words()).clearing(n, done()),
    {
        maps_fit(self);
        let (m, v0) = (maps_of(self.blocks as int), self.words());
        assert forall|i: int| 0 <= i < m.bits implies #[trigger] m.noted(v, n, i) by { assert(m.noted(v0, n, i)); }
        self.maps_changed(v0, v, n, n);
        let (r0, r) = (self.region_in(v0), self.region_in(v));
        let reached = |b: int| if r.has(n, b) { 0nat } else { 2 };
        no_bits();
        assert forall|b: int| 0 <= b < self.blocks && r.has(n, b) implies r0.has(n, b) by {
            assert(m.word_of(v, n, b / 64) == m.word_of(v0, n, b / 64) || m.word_of(v, n, b / 64) == 0);
        }
        assert(r.maps[n] =~= r0.clearing(n, reached).maps[n]);
        assert(r.maps =~= r0.clearing(n, reached).maps);
        if m.cleared(v0, v, n, m.named_by(v0, n)) {
            assert(m.has_all(v0, n, m.named_by(v0, n))) by { assert forall|i: int| 0 <= i < m.bits && #[trigger] m.word_of(v0, n, i) != 0 implies m.names(v0, n, i) by { assert(m.noted(v0, n, i)); } }
            assert forall|b: int| 0 <= b < self.blocks implies !r.has(n, b) by { assert(m.word_of(v, n, b / 64) == 0); }
            assert(r.maps[n] =~= r0.clearing(n, done()).maps[n]);
            assert(r.maps =~= r0.clearing(n, done()).maps);
        }
        reached
    }
}

/// Only the words of the state from `base` on may differ.
pub(super) open(super) spec fn beside_state(v0: Seq<u64>, v: Seq<u64>, base: int) -> bool {
    v.len() == v0.len() && forall|k: int| 0 <= k < v.len() && !(base <= k < base + STATE_WORDS) ==> #[trigger] v[k] == v0[k]
}

/// What a map costs is said by its own words.
pub(super) proof fn weight_same(maps: crate::maps::Maps, v0: Seq<u64>, v: Seq<u64>, m: int, n: int)
    requires maps.wf(), 0 <= m < MAPS, n <= maps.summary, forall|i: int| 0 <= i < n ==> v[#[trigger] maps.at(m, i)] == v0[maps.at(m, i)],
    ensures weight_to(maps, v, m, n) == weight_to(maps, v0, m, n),
    decreases n,
{
    if n > 0 {
        weight_same(maps, v0, v, m, n - 1);
        assert(v[maps.at(m, n - 1)] == v0[maps.at(m, n - 1)]);
    }
}

/// The list of the held cuts has one if only `d` is held.
pub(super) proof fn only_one(holds: Seq<Held>, r: theorem::Region, d: int)
    requires lists_cuts(holds, r), r.held(d),
    ensures (holds.len() == 1) == r.only(d),
{
    let j = choose|j: int| 0 <= j < holds.len() && (#[trigger] holds[j]).entry == d;
    if r.only(d) && holds.len() > 1 {
        assert(holds[0].is_cut(r) && holds[1].is_cut(r) && holds[0].entry != holds[1].entry);
    }
    if holds.len() == 1 {
        assert forall|i: int| #[trigger] r.held(i) implies i == d by {
            let k = choose|k: int| 0 <= k < holds.len() && (#[trigger] holds[k]).entry == i;
            assert(k == j);
        }
    }
}

/// The list has every held cut, and the newest is the last.
pub(super) proof fn lists_all(holds: Seq<Held>, r: theorem::Region)
    requires lists_cuts(holds, r),
    ensures
        (holds.len() == 0) == r.none_held(),
        (exists|j: int| 0 <= j < holds.len() && (#[trigger] holds[j]).lo == 0) == (exists|i: int| #[trigger] r.held(i) && r.cuts[i].lo == 0),
        match r.newest(|i: int| true) { Some(i) => holds.len() > 0 && holds.last().number == r.cuts[i].number, None => holds.len() == 0 },
{
    let place = |e: int| choose|j: int| 0 <= j < holds.len() && (#[trigger] holds[j]).entry == e;
    assert forall|e: int| #[trigger] r.held(e) implies 0 <= place(e) < holds.len() && holds[place(e)].entry == e && holds[place(e)].is_cut(r) by {}
    if holds.len() > 0 {
        let last = holds.last();
        assert(last.is_cut(r));
        assert forall|e: int| #[trigger] r.held(e) implies r.cuts[e].number <= last.number by { assert(holds[place(e)].number <= last.number); }
        assert(r.is_newest(|i: int| true, last.entry as int));
    }
    if exists|j: int| 0 <= j < holds.len() && (#[trigger] holds[j]).lo == 0 {
        let j = choose|j: int| 0 <= j < holds.len() && (#[trigger] holds[j]).lo == 0;
        assert(holds[j].is_cut(r) && r.held(holds[j].entry as int));
    }
}

/// Cut `j` of the list is the next after cut `e`, if none before it is newer
/// than `e`.
pub(super) proof fn next_in_list(holds: Seq<Held>, r: theorem::Region, j: int, e: int)
    requires
        lists_cuts(holds, r), r.shape(), r.held(e), 0 <= j < holds.len(), holds[j].number > r.cuts[e].number,
        forall|k: int| 0 <= k < j ==> (#[trigger] holds[k]).number <= r.cuts[e].number,
    ensures next_after(r, e) == model::Heir::Cut(holds[j].entry as int),
{
    next_after_older(holds, r, j, e);
    numbers_differ(r);
    next_is_one(r, e, holds[j].entry as int);
}

proof fn next_after_older(holds: Seq<Held>, r: theorem::Region, j: int, e: int)
    requires
        lists_cuts(holds, r), 0 <= j < holds.len(), holds[j].number > r.cuts[e].number,
        forall|k: int| 0 <= k < j ==> (#[trigger] holds[k]).number <= r.cuts[e].number,
    ensures r.held(holds[j].entry as int), r.next_to(e, holds[j].entry as int),
{
    let i = holds[j].entry as int;
    assert(holds[j].is_cut(r));
    assert forall|k: int| #[trigger] r.held(k) implies r.cuts[k].number <= r.cuts[e].number || r.cuts[i].number <= r.cuts[k].number by {
        let at = choose|at: int| 0 <= at < holds.len() && (#[trigger] holds[at]).entry == k;
        assert(holds[at].is_cut(r));
    }
}

/// There is one next cut at most.
proof fn next_is_one(r: theorem::Region, e: int, i: int)
    requires
        r.held(i), r.next_to(e, i),
        forall|i: int, j: int| #[trigger] r.held(i) && #[trigger] r.held(j) && r.cuts[i].number == r.cuts[j].number ==> i == j,
    ensures next_after(r, e) == model::Heir::Cut(i),
{
    let n = choose|n: int| #[trigger] r.held(n) && r.next_to(e, n);
    assert(r.held(n) && r.next_to(e, n));
}

/// No cut of the list is newer than `e`.
pub(super) proof fn last_in_list(holds: Seq<Held>, r: theorem::Region, e: int)
    requires lists_cuts(holds, r), forall|k: int| 0 <= k < holds.len() ==> (#[trigger] holds[k]).number <= r.cuts[e].number,
    ensures next_after(r, e) == model::Heir::Open,
{
    assert forall|i: int| #[trigger] r.held(i) implies !r.next_to(e, i) by {
        let at = choose|at: int| 0 <= at < holds.len() && (#[trigger] holds[at]).entry == i;
        assert(holds[at].is_cut(r));
    }
}

/// No two held cuts have one number.
pub(super) proof fn numbers_differ(r: theorem::Region)
    requires r.shape(),
    ensures forall|i: int, j: int| #[trigger] r.held(i) && #[trigger] r.held(j) && r.cuts[i].number == r.cuts[j].number ==> i == j,
{
    assert forall|i: int, j: int| #[trigger] r.held(i) && #[trigger] r.held(j) && r.cuts[i].number == r.cuts[j].number implies i == j by { assert(r.entries_right(i, j)); }
}

/// No two are in one phase.
pub(super) proof fn only_in_phase(r: theorem::Region, e: int)
    requires r.shape(), r.held(e),
    ensures r.in_phase(r.cuts[e].phase) == Some(e),
{
    let phase = r.cuts[e].phase;
    phase_found(r, phase);
    let n = r.in_phase(phase);
    assert(r.is_newest(|i: int| r.cuts[i].phase == phase, e)) by {
        assert forall|j: int| #[trigger] r.held(j) && r.cuts[j].phase == phase implies r.cuts[j].number <= r.cuts[e].number by { assert(r.entries_right(e, j)); }
    }
    assert(n is Some);
    assert(r.entries_right(e, n->0) && r.entries_right(n->0, e));
}

/// The count and the open map's number, in one word.
pub(super) proof fn pack_open(count: u64, map: u64)
    requires count <= 0xff_ffff_ffff_ffff, map <= 0xff,
    ensures count_of(count | (map << 56)) == count, open_of(count | (map << 56)) == map,
{
    assert((count | (map << 56)) & 0xff_ffff_ffff_ffff == count && (count | (map << 56)) >> 56 == map) by (bit_vector)
        requires count <= 0xff_ffff_ffff_ffff, map <= 0xff;
}

/// A word below 2^56 is all count.
pub(super) proof fn all_count(word: u64)
    ensures open_of(word) == 0 ==> count_of(word) == word, word <= 0xff_ffff_ffff_ffff ==> open_of(word) == 0 && count_of(word) == word,
{
    assert(word >> 56 == 0 ==> word & 0xff_ffff_ffff_ffff == word) by (bit_vector);
    assert(word <= 0xff_ffff_ffff_ffff ==> word >> 56 == 0 && word & 0xff_ffff_ffff_ffff == word) by (bit_vector);
}

/// A double that did not change says what it said.
pub(super) proof fn double_same(v0: Seq<u64>, v: Seq<u64>, sel: int, slots: int)
    requires v.len() == v0.len(), 0 <= sel < v.len(), 0 <= slots, slots + 34 <= v.len(), v[sel] == v0[sel], forall|k: int| slots <= k < slots + 34 ==> #[trigger] v[k] == v0[k],
    ensures double(v, sel, slots) == double(v0, sel, slots),
{
    assert(v.subrange(slots, slots + 17) =~= v0.subrange(slots, slots + 17));
    assert(v.subrange(slots + 17, slots + 34) =~= v0.subrange(slots + 17, slots + 34));
}

// ---- the model's steps of a freeze and a release ----

/// The entry that a freeze writes.
pub(super) open(super) spec fn new_cut(w: World) -> theorem::Cut {
    let r = w.region();
    theorem::Cut { number: r.count + 1, first: r.open, also: None, lo: lo_after(r), phase: theorem::Phase::Flushing }
}

/// The first `n` of the three stores that write it (`World::new_cut`).
pub(super) open(super) spec fn new_entry(w: World, n: int) -> World {
    let (r, e, cut) = (w.region(), w.region().free_entry(), new_cut(w));
    let w1 = w.store(r.with_cut(e, theorem::Cut { number: cut.number, ..r.cuts[e] }));
    let w2 = w1.store(w1.region().with_cut(e, theorem::Cut { phase: r.cuts[e].phase, ..cut }));
    if n == 1 { w1 } else if n == 2 { w2 } else { w2.store(w2.region().with_cut(e, cut)) }
}

pub(super) proof fn entry_written(w: World)
    requires good(w), !w.dead, w.steps >= 4, forall|i: int| #[trigger] w.region().held(i) ==> !(w.region().cuts[i].phase is Flushing),
    ensures
        forall|n: int| 1 <= n <= 3 ==> (#[trigger] new_entry(w, n)).state.rule(), !new_entry(w, 3).dead, new_entry(w, 3).steps == w.steps - 3,
        w.new_cut() == new_entry(w, 3).count(w.region().count + 1, w.region().free_map()),
        !w.region().held(w.region().free_entry()), 0 <= w.region().free_entry() < HELD, 0 <= w.region().free_map() < MAPS,
{
    let (r, e, cut) = (w.region(), w.region().free_entry(), new_cut(w));
    calm_room(w.state);
    let (w1, w2) = (new_entry(w, 1), new_entry(w, 2));
    step_entry(w, e, theorem::Cut { number: cut.number, ..r.cuts[e] });
    step_entry(w1, e, theorem::Cut { phase: r.cuts[e].phase, ..cut });
    step_entry(w2, e, cut);
}

/// With every block's content known, `settled` changes nothing.
pub(super) proof fn is_settled(w: World)
    requires w.state.files.image.dom() == ISet::<int>::full(),
    ensures w.settled() == w,
{
    assert(w.settled().state.files.image =~= w.state.files.image);
}

/// The first half of a freeze: a cut in its flush gives way.
pub(super) open(super) spec fn way(w: World) -> World {
    match w.region().in_phase(theorem::Phase::Flushing) { Some(i) => w.give(i, model::Heir::Open).free_unneeded(w.state.cache), None => w }
}

pub(super) proof fn cleared_way(w: World)
    requires good(w), !w.dead, tidy(w.state), w.settled() == w,
    ensures
        good(way(w)), !way(w).dead ==> tidy(way(w).state) && forall|i: int| #[trigger] way(w).region().held(i) ==> !(way(w).region().cuts[i].phase is Flushing),
        !way(w).dead ==> way(w).region().count == w.region().count && way(w).state.files == w.state.files, w.freeze() == way(w).new_cut(),
{
    phase_found(w.region(), theorem::Phase::Flushing);
    if let Some(i) = w.region().in_phase(theorem::Phase::Flushing) { give_way(w, i); }
}

/// The new cut's `lo` fits in its map word.
pub(super) proof fn lo_fits(w: World)
    requires w.state.rule(),
    ensures lo_after(w.region()) <= w.region().count,
{
    assert(w.state.past_right());
    lo_is_a_number(w.region());
}

proof fn lo_is_a_number(r: theorem::Region)
    requires r.none_held() ==> r.open_lo <= r.count,
    ensures lo_after(r) <= r.count,
{
    let any = |i: int| true;
    if !r.none_held() && r.newest(any) is None {
        let k = choose|k: int| #[trigger] r.held(k);
        let a = if r.held(0) && (r.held(1) ==> r.cuts[1].number <= r.cuts[0].number) && (r.held(2) ==> r.cuts[2].number <= r.cuts[0].number) { 0int }
            else if r.held(1) && (r.held(2) ==> r.cuts[2].number <= r.cuts[1].number) { 1 } else { 2 };
        assert(r.held(a) && r.is_newest(any, a));
    }
}

/// The `lo` of a cut frozen now.
pub(super) open(super) spec fn lo_after(r: theorem::Region) -> nat {
    match r.newest(|i: int| true) { Some(i) => r.cuts[i].number, None => r.open_lo }
}

/// A cut `d` that waits gives way to cut `i`, whose flush is done
/// (`World::flushed`), up to the records: `n` of the two steps.
pub(super) open(super) spec fn replacing(w: World, d: int, i: int, n: int) -> World {
    let w1 = w.give(d, model::Heir::Cut(i));
    if n == 1 { w1 } else { w1.store(w1.region().with_phase(i, theorem::Phase::Waiting)) }
}

pub(super) proof fn replacing_steps(w: World, d: int, i: int)
    requires
        good(w), !w.dead, w.region().held(i), w.region().cuts[i].phase is Flushing, w.region().in_phase(theorem::Phase::Waiting) == Some(d),
        w.region().held(d), w.region().cuts[d].phase is Waiting,
    ensures
        may_give(w.region(), d, model::Heir::Cut(i)), good(replacing(w, d, i, 1)), good(replacing(w, d, i, 2)),
        !replacing(w, d, i, 1).dead ==> replacing(w, d, i, 1).region().held(i),
        w.flushed(i, w.state.cache) == replacing(w, d, i, 2).free_unneeded(w.state.cache),
{
    let h = model::Heir::Cut(i);
    let w1 = w.give(d, h);
    flushing_is_last(w.region(), i);
    waiting_before(w.region(), d, i);
    step_give(w, d, h);
    if !w1.dead {
        given_less(w, w1, d, h);
        now_waits(w, w1, i, d);
    }
    step_phase(w1, i, theorem::Phase::Waiting);
}

/// With none that waits, the cut whose flush is done waits itself, or is
/// the one being uploaded.
pub(super) proof fn moves_on(w: World, i: int)
    requires
        good(w), !w.dead, w.steps > 0, w.region().held(i), w.region().cuts[i].phase is Flushing, w.region().in_phase(theorem::Phase::Waiting) is None,
    ensures ({
        let phase = if w.region().in_phase(theorem::Phase::Uploading) is None { theorem::Phase::Uploading } else { theorem::Phase::Waiting };
        good(w.flushed(i, w.state.cache)) && w.flushed(i, w.state.cache) == w.store(w.region().with_phase(i, phase)) && !w.flushed(i, w.state.cache).dead
    }),
{
    phase_found(w.region(), theorem::Phase::Waiting);
    phase_found(w.region(), theorem::Phase::Uploading);
    flushing_is_last(w.region(), i);
    flushed_keeps(w, i, w.state.cache);
}

/// Nothing happens to a cut that is not in its flush.
pub(super) proof fn not_flushing<R: Region>(state: &CutState<R>, number: u64, i: int)
    requires state.region_in(state.words()).shape(), is_numbered(state.region_in(state.words()), number, i), !(state.region_in(state.words()).cuts[i].phase is Flushing),
    ensures
        !state.is_in(number, theorem::Phase::Flushing),
        forall|s: theorem::State, e: int| #[trigger] state.rests(s) && #[trigger] is_numbered(s.region, number, e) ==> state.after_flushed(s, e) == s,
{
    numbers_differ(state.region_in(state.words()));
}

// ---- nothing is left over ----

/// The hole set is needed as long as no cut was released: the oldest cut's
/// `lo` is the last that was, and so is that of the next while none is held.
pub(super) proof fn holes_by_the_past(s: theorem::State)
    requires s.rule(),
    ensures holes_needed(s.region) == (s.past.released == 0),
{
    oldest_found(s.region);
}

/// The pass over the records leaves those that a cut needs.
pub(super) proof fn freed(w: World)
    requires !w.free_unneeded(w.state.cache).dead,
    ensures in_use(w.free_unneeded(w.state.cache).state),
{
    let (s, s2) = (w.state, w.free_unneeded(w.state.cache).state);
    assert forall|k: int| 0 <= k < s2.region.records.len() && s2.region.records[k].block is Some implies #[trigger] s2.needed(k, s2.cache) by { needed_alike(s, s2, k); }
}

/// A record is needed as long as the cuts that read by it are there.
pub(super) proof fn still_in_use(s: theorem::State, s2: theorem::State)
    requires
        in_use(s), s2.cache == s.cache, s2.region.records == s.region.records,
        forall|i: int| #[trigger] s.region.held(i) ==> s2.region.held(i) && s2.region.cuts[i].number == s.region.cuts[i].number && forall|b: int| #[trigger] s.reads(i, b) ==> s2.reads(i, b),
    ensures in_use(s2),
{
    assert forall|k: int| 0 <= k < s2.region.records.len() && s2.region.records[k].block is Some implies #[trigger] s2.needed(k, s2.cache) by {
        assert(s.needed(k, s.cache));
        let b = s.region.records[k].block->0;
        let i = choose|i: int| #[trigger] s.region.held(i) && s.region.records_for(k, b, s.region.cuts[i].number) && (theorem::State { cache: s.cache, ..s }).reads(i, b);
        assert(s.reads(i, b) && s2.region.held(i) && s2.region.records_for(k, b, s2.region.cuts[i].number));
    }
}

/// A cut that is not being uploaded gives its map on.
proof fn give_leaves(w: World, d: int, h: model::Heir)
    requires
        good(w), !w.dead, may_give(w.region(), d, h), nothing_left(w.state), !(w.region().cuts[d].phase is Uploading),
        !w.give(d, h).free_unneeded(w.state.cache).dead,
    ensures ({
        let w2 = w.give(d, h).free_unneeded(w.state.cache);
        nothing_left(w2.state) && fewer(w.state, w2.state) && good(w2)
    }),
{
    hide(World::give);
    hide(theorem::State::rule);
    let (w1, w2) = (w.give(d, h), w.give(d, h).free_unneeded(w.state.cache));
    step_give(w, d, h);
    if w1.dead { assert(w2 == w1); }
    given_less(w, w1, d, h);
    step_free(w1, w.state.cache);
    freed(w1);
    fewer_after(w.state, w1.state, w2.state);
    holes_by_the_past(w.state);
    holes_by_the_past(w2.state);
    let (r, r2) = (w.region(), w2.region());
    phase_found(r2, theorem::Phase::Waiting);
    phase_found(r2, theorem::Phase::Uploading);
    phase_found(r, theorem::Phase::Waiting);
    phase_found(r, theorem::Phase::Uploading);
    if let Some(j) = r2.in_phase(theorem::Phase::Waiting) {
        assert(w1.region().held(j) && r.held(j));
        let u = r.in_phase(theorem::Phase::Uploading)->0;
        assert(w1.region().held(u) && r2.held(u));
    }
}

/// The open map is a cut now.
proof fn new_cut_leaves(w: World)
    requires
        good(w), !w.dead, tidy(w.state), nothing_left(w.state), w.state.files.image.dom() == ISet::<int>::full(),
        forall|i: int| #[trigger] w.region().held(i) ==> !(w.region().cuts[i].phase is Flushing), !w.new_cut().dead,
    ensures nothing_left(w.new_cut().state), how_many(w.new_cut().region()) <= how_many(w.region()) + 1, w.new_cut().region().count == w.region().count + 1,
{
    hide(theorem::State::rule);
    hide(tidy);
    hide(theorem::Region::newest);
    let (s, s2, e) = (w.state, w.new_cut().state, w.region().free_entry());
    let (r, r2) = (s.region, s2.region);
    calm_room(s);
    new_cut_keeps(w);
    assert(r2 == (theorem::Region { count: r.count + 1, open: r.free_map(), cuts: r2.cuts, ..r }) && r2.cuts =~= r.cuts.update(e, new_cut(w)));
    assert(forall|i: int| #[trigger] r.held(i) ==> i != e && r2.held(i) && r2.cuts[i] == r.cuts[i]);
    still_in_use(s, s2);
    holes_by_the_past(s);
    holes_by_the_past(s2);
    phase_found(r2, theorem::Phase::Waiting);
    phase_found(r2, theorem::Phase::Uploading);
    phase_found(r, theorem::Phase::Waiting);
    phase_found(r, theorem::Phase::Uploading);
    if let Some(j) = r2.in_phase(theorem::Phase::Waiting) {
        assert(r.held(j));
        assert(r2.held(r.in_phase(theorem::Phase::Uploading)->0));
    }
}

/// Both parts of a freeze.
proof fn freeze_leaves(w: World)
    requires
        good(w), !w.dead, tidy(w.state), nothing_left(w.state), w.settled() == w, w.state.files.image.dom() == ISet::<int>::full(), !w.freeze().dead,
    ensures nothing_left(w.freeze().state), how_many(w.freeze().region()) <= how_many(w.region()) + 1, w.freeze().region().count == w.region().count + 1,
{
    hide(World::give);
    hide(World::free_unneeded);
    hide(World::new_cut);
    hide(theorem::State::rule);
    hide(tidy);
    hide(nothing_left);
    shape_of(w.state);
    cleared_way(w);
    new_cut_keeps(way(w));
    phase_found(w.region(), theorem::Phase::Flushing);
    if let Some(i) = w.region().in_phase(theorem::Phase::Flushing) { flushing_is_last(w.region(), i); give_leaves(w, i, model::Heir::Open); }
    new_cut_leaves(way(w));
}

/// A flush is done (`World::flushed`).
proof fn flushed_leaves(w: World, i: int)
    requires good(w), !w.dead, nothing_left(w.state), !w.flushed(i, w.state.cache).dead,
    ensures nothing_left(w.flushed(i, w.state.cache).state), fewer(w.state, w.flushed(i, w.state.cache).state),
{
    hide(World::give);
    hide(theorem::State::rule);
    hide(fewer);
    let (r, w2) = (w.region(), w.flushed(i, w.state.cache));
    let r2 = w2.region();
    shape_of(w.state);
    flushed_keeps(w, i, w.state.cache);
    if r.held(i) && r.cuts[i].phase is Flushing {
        reveal(fewer);
        phase_found(r, theorem::Phase::Waiting);
        phase_found(r, theorem::Phase::Uploading);
        phase_found(r2, theorem::Phase::Waiting);
        phase_found(r2, theorem::Phase::Uploading);
        holes_by_the_past(w.state);
        holes_by_the_past(w2.state);
        if let Some(d) = r.in_phase(theorem::Phase::Waiting) {
            let u = r.in_phase(theorem::Phase::Uploading)->0;
            replacing_steps(w, d, i);
            let w1 = w.give(d, model::Heir::Cut(i));
            step_give(w, d, model::Heir::Cut(i));
            given_less(w, w1, d, model::Heir::Cut(i));
            freed(replacing(w, d, i, 2));
            assert(w1.region().held(u) && r2.held(u) && r2.cuts[u].phase is Uploading);
        } else {
            moves_on(w, i);
            assert(forall|j: int| #[trigger] r2.held(j) == r.held(j));
            still_in_use(w.state, w2.state);
            if let Some(u) = r.in_phase(theorem::Phase::Uploading) { assert(r2.held(u)); } else { assert(r2.held(i)); }
        }
    }
}

/// The cut that was uploaded is gone (`World::release`).
#[verifier::spinoff_prover]
proof fn release_leaves(w: World, i: int)
    requires
        good(w), !w.dead, w.steps >= 9, tidy(w.state), nothing_left(w.state), !w.release().dead,
        w.region().in_phase(theorem::Phase::Uploading) == Some(i),
    ensures
        nothing_left(w.release().state), w.release().region().count == w.region().count,
        forall|j: int| #[trigger] w.release().region().held(j) ==> w.region().held(j) && w.release().region().cuts[j].number == w.region().cuts[j].number,
{
    hide(theorem::State::rule);
    hide(tidy);
    hide(letting_go);
    hide(theorem::Region::in_phase);
    hide(theorem::Region::clearing);
    hide(World::free_unneeded);
    hide(World::release);
    hide(World::let_go);
    hide(in_use);
    let r = w.region();
    shape_of(w.state);
    phase_found(r, theorem::Phase::Uploading);
    phase_found(r, theorem::Phase::Waiting);
    release_steps(w, i);
    release_keeps(w);
    let (w2, w4) = (letting_go(w, i, 1), letting_go(w, i, 3));
    let w5 = w4.free_unneeded(w.state.cache);
    let_go_keeps(w2, r.cuts[i].first);
    step_free(w4, w.state.cache);
    if !w5.dead { freed(w4); }
    last_holes(w5);
    let r6 = w.release().region();
    assert(r6.cuts == w4.region().cuts && r6.count == r.count);
    phase_found(r6, theorem::Phase::Waiting);
    phase_found(r6, theorem::Phase::Uploading);
    if let Some(j) = r.in_phase(theorem::Phase::Waiting) { only_in_phase(r, j); assert(r6.held(j)); }
    if let Some(k) = r6.in_phase(theorem::Phase::Waiting) { assert(r.held(k)); only_in_phase(r, k); }
}

/// The hole set goes once no cut can read by it, and no record with it.
pub(super) proof fn last_holes(w: World)
    requires good(w), !w.dead ==> in_use(w.state) && w.state.past.released > 0,
    ensures
        !w.drop_unneeded_holes().dead ==> !w.dead && in_use(w.drop_unneeded_holes().state) && !(w.drop_unneeded_holes().region().holes is Held)
            && w.drop_unneeded_holes().region() == (theorem::Region { holes: w.drop_unneeded_holes().region().holes, ..w.region() })
            && !holes_needed(w.drop_unneeded_holes().region()),
{
    hide(theorem::State::rule);
    let w2 = w.drop_unneeded_holes();
    if !w2.dead {
        step_holes(w);
        holes_by_the_past(w.state);
        holes_by_the_past(w2.state);
        assert(forall|j: int| #[trigger] w2.region().held(j) == w.region().held(j));
        still_in_use(w.state, w2.state);
    }
}

/// No cut was given up, and no more are held than were made: the tally is
/// right still.
pub(super) proof fn tally_stays<R: Region>(before: &CutState<R>, now: &CutState<R>)
    requires
        before.tallied(before.words()), now.note_base == before.note_base, now.holes_base == before.holes_base,
        now.words()[at::VERSION as int] == before.words()[at::VERSION as int], now.words()[at::ABANDONED as int] == before.words()[at::ABANDONED as int],
        ({ let (r, r2) = (before.region_in(before.words()), now.region_in(now.words())); how_many(r2) + r.count <= how_many(r) + r2.count }),
    ensures now.tallied(now.words()),
{
}

/// The last cut made is the same, if it is still held.
pub(super) proof fn newest_stays<R: Region>(before: &CutState<R>, now: &CutState<R>)
    requires
        before.laid_out(), before.newest_known(), now.words().len() == before.words().len(),
        now.region_in(now.words()).count == before.region_in(before.words()).count,
        forall|e: int| #[trigger] now.region_in(now.words()).held(e) ==> before.region_in(before.words()).held(e)
            && now.region_in(now.words()).cuts[e].number == before.region_in(before.words()).cuts[e].number,
        forall|k: int| at::NEWEST_SEL <= k < at::CUTS || (is_of_entry(k) && (k - at::CUTS) % (CUT_WORDS as int) >= 3) ==> #[trigger] now.words()[k] == before.words()[k],
    ensures now.newest_known(),
{
    let (v0, v) = (before.words(), now.words());
    double_same(v0, v, at::NEWEST_SEL as int, at::NEWEST as int);
    let r = now.region_in(v);
    assert forall|e: int| #[trigger] is_numbered(r, r.count as u64, e) implies (newest_of(v).0 matches Some(state) && entry_has(v, e, state, newest_of(v).1 != 0)) by {
        assert(is_numbered(before.region_in(v0), r.count as u64, e));
        entry_words(e);
        assert(v.subrange(cut_at(e) + 4, cut_at(e) + 21) =~= v0.subrange(cut_at(e) + 4, cut_at(e) + 21));
    }
}

/// A freeze makes it the new one.
proof fn newest_made<R: Region>(before: &CutState<R>, now: &CutState<R>, t: theorem::State, state: Seq<u64>, itself: bool)
    requires before.frozen(t, now.words(), state, itself), t.region == now.region_in(now.words()), newest_of(now.words()) == newest_is(state, itself),
    ensures now.newest_known(),
{
}

// ---- what an operation leaves, for every state with that region ----

/// `now` has the region that the model leaves of `s`, so it has the one that
/// the model leaves of every other state at rest.
pub(super) proof fn frozen_right<R: Region>(before: &CutState<R>, now: &CutState<R>, s: theorem::State, state: Seq<u64>, itself: bool)
    requires
        now.note_base == before.note_base, now.holes_base == before.holes_base,
        before.rests(s), s.files.image.dom() == ISet::<int>::full(), now.stands(before.after_freeze(s)),
        before.frozen(before.after_freeze(s), now.words(), state, itself), newest_of(now.words()) == newest_is(state, itself), !before.on(s, s.region.in_phase(theorem::Phase::Flushing), model::Heir::Open).freeze().dead,
    ensures
        forall|s2: theorem::State| #[trigger] before.rests(s2) && s2.files.image.dom() == ISet::<int>::full()
            ==> now.rests(before.after_freeze(s2)) && before.frozen(before.after_freeze(s2), now.words(), state, itself),
{
    hide(CutState::tallied);
    hide(how_many);
    hide(World::freeze);
    hide(theorem::State::rule);
    hide(tidy);
    hide(nothing_left);
    hide(newest_of);
    newest_made(before, now, before.after_freeze(s), state, itself);
    assert forall|s2: theorem::State| #[trigger] before.rests(s2) && s2.files.image.dom() == ISet::<int>::full()
        implies now.rests(before.after_freeze(s2)) && before.frozen(before.after_freeze(s2), now.words(), state, itself) by {
        let flushing = s.region.in_phase(theorem::Phase::Flushing);
        let (w, w2) = (before.on(s, flushing, model::Heir::Open), before.on(s2, flushing, model::Heir::Open));
        rest_is_calm(s2);
        is_settled(w);
        is_settled(w2);
        freeze_keeps(w2);
        twin_freeze(w, w2);
        freeze_leaves(w2);
        calm_rests(w2.freeze().state);
        tally_stays(before, now);
    }
}

pub(super) proof fn flushed_right<R: Region>(before: &CutState<R>, now: &CutState<R>, s: theorem::State, i: int)
    requires
        now.note_base == before.note_base, now.holes_base == before.holes_base,
        before.rests(s), s.region.held(i), now.stands(before.after_flushed(s, i)), before.beside(before.words(), now.words()),
        !before.on(s, s.region.in_phase(theorem::Phase::Waiting), model::Heir::Cut(i)).flushed(i, s.cache).dead,
    ensures
        forall|s2: theorem::State, e: int| #[trigger] before.rests(s2) && #[trigger] is_numbered(s2.region, s.region.cuts[i].number as u64, e) ==> now.rests(before.after_flushed(s2, e)),
{
    hide(CutState::tallied);
    hide(World::flushed);
    hide(theorem::State::rule);
    hide(tidy);
    hide(nothing_left);
    hide(CutState::newest_known);
    numbers_differ(s.region);
    assert forall|s2: theorem::State, e: int| #[trigger] before.rests(s2) && #[trigger] is_numbered(s2.region, s.region.cuts[i].number as u64, e) implies now.rests(before.after_flushed(s2, e)) by {
        let waiting = s.region.in_phase(theorem::Phase::Waiting);
        let (w, w2) = (before.on(s, waiting, model::Heir::Cut(i)), before.on(s2, waiting, model::Heir::Cut(i)));
        assert(e == i);
        rest_is_calm(s2);
        flushed_keeps(w2, i, s2.cache);
        twin_flushed(w, w2, i);
        calm_rests(w2.flushed(i, s2.cache).state);
        flushed_leaves(w2, i);
        newest_stays(before, now);
        tally_stays(before, now);
    }
}

pub(super) proof fn failed_right<R: Region>(before: &CutState<R>, now: &CutState<R>, s: theorem::State, i: int)
    requires
        before.rests(s), s.region.held(i), s.region.cuts[i].phase is Flushing, now.stands(before.after_failed(s, i)), now.went_from(before, 0),
        !before.on(s, Some(i), model::Heir::Open).flush_failed(i).dead,
    ensures
        forall|s2: theorem::State, e: int| #[trigger] before.rests(s2) && #[trigger] is_numbered(s2.region, s.region.cuts[i].number as u64, e) ==> now.rests(before.after_failed(s2, e)),
{
    hide(CutState::tallied);
    hide(nothing_left);
    hide(CutState::newest_known);
    hide(World::give);
    hide(World::free_unneeded);
    hide(theorem::State::rule);
    hide(tidy);
    numbers_differ(s.region);
    flushing_is_last(s.region, i);
    let h = model::Heir::Open;
    assert forall|s2: theorem::State, e: int| #[trigger] before.rests(s2) && #[trigger] is_numbered(s2.region, s.region.cuts[i].number as u64, e) implies now.rests(before.after_failed(s2, e)) by {
        let (w, w2) = (before.on(s, Some(i), h), before.on(s2, Some(i), h));
        assert(e == i);
        rest_is_calm(s2);
        twin_give(w, w2, i, h);
        twin_give(w2, w, i, h);
        twin_free(w.give(i, h), w2.give(i, h));
        give_leaves(w2, i, h);
        calm_rests(w2.flush_failed(i).state);
        newest_stays(before, now);
        tally_stays(before, now);
    }
}

pub(super) proof fn released_right<R: Region>(before: &CutState<R>, now: &CutState<R>, s: theorem::State, i: int)
    requires
        before.rests(s), s.region.in_phase(theorem::Phase::Uploading) == Some(i), now.stands(before.after_release(s)), now.went_from(before, 0),
        !before.on(s, None, model::Heir::Open).release().dead,
    ensures forall|s2: theorem::State| #[trigger] before.rests(s2) ==> now.rests(before.after_release(s2)),
{
    hide(CutState::tallied);
    hide(World::release);
    hide(theorem::State::rule);
    hide(tidy);
    hide(nothing_left);
    hide(CutState::newest_known);
    assert forall|s2: theorem::State| #[trigger] before.rests(s2) implies now.rests(before.after_release(s2)) by {
        let (w, w2) = (before.on(s, None, model::Heir::Open), before.on(s2, None, model::Heir::Open));
        rest_is_calm(s2);
        release_keeps(w2);
        twin_release(w, w2);
        calm_rests(w2.release().state);
        release_leaves(w2, i);
        newest_stays(before, now);
        tally_stays(before, now);
    }
}

// ---- two states with the same region ----

/// All that the model's steps go by is the same: the region that they leave
/// is one, whatever the files hold.
pub(super) open(super) spec fn twins(w: World, w2: World) -> bool {
    w2.state.region == w.state.region && w2.state.cache == w.state.cache && w2.dead == w.dead && w2.steps == w.steps && w2.fate == w.fate
}

pub(super) proof fn twin_finish(w: World, w2: World, heir: model::Heir)
    requires twins(w, w2),
    ensures twins(w.finish(heir), w2.finish(heir)), w.finish(heir).state.cache == w.state.cache,
{
    hide(theorem::Region::moving);
    hide(theorem::Region::with_cut);
    let first = w.region().first_of(heir);
    if let Some(also) = w.region().also_of(heir) {
        let (small, large) = if (w.fate.first_is_larger)(w.steps) { (also, first) } else { (first, also) };
        assert(twins(w.take_discards(first, also, small, large).move_into(small, large), w2.take_discards(first, also, small, large).move_into(small, large)));
    }
}

pub(super) proof fn twin_give(w: World, w2: World, d: int, heir: model::Heir)
    requires twins(w, w2),
    ensures twins(w.give(d, heir), w2.give(d, heir)), w.give(d, heir).state.cache == w.state.cache,
{
    hide(World::finish);
    twin_finish(w, w2, model::Heir::Cut(d));
    let (a, a2) = (w.finish(model::Heir::Cut(d)), w2.finish(model::Heir::Cut(d)));
    twin_finish(a, a2, heir);
    let (b, b2) = (w.name_donor(d, heir), w2.name_donor(d, heir));
    assert(twins(b, b2));
    twin_finish(b.store(b.region().without_cut(d)), b2.store(b2.region().without_cut(d)), heir);
}

pub(super) proof fn twin_free(w: World, w2: World)
    requires twins(w, w2),
    ensures twins(w.free_unneeded(w.state.cache), w2.free_unneeded(w2.state.cache)),
{
    let (s, s2) = (w.state, w2.state);
    assert forall|k: int| #[trigger] s.needed(k, s.cache) == s2.needed(k, s2.cache) by { needed_alike(s2, s, k); }
    assert(s.freeing(s.cache, done()).records =~= s2.freeing(s2.cache, done()).records);
    assert(s.freeing(s.cache, w.fate.reached).records =~= s2.freeing(s2.cache, w.fate.reached).records);
}

pub(super) proof fn twin_flushed(w: World, w2: World, i: int)
    requires twins(w, w2),
    ensures twins(w.flushed(i, w.state.cache), w2.flushed(i, w2.state.cache)), w.flushed(i, w.state.cache).state.cache == w.state.cache,
{
    if let Some(d) = w.region().in_phase(theorem::Phase::Waiting) {
        twin_give(w, w2, d, model::Heir::Cut(i));
        let (a, a2) = (w.give(d, model::Heir::Cut(i)), w2.give(d, model::Heir::Cut(i)));
        twin_free(a.store(a.region().with_phase(i, theorem::Phase::Waiting)), a2.store(a2.region().with_phase(i, theorem::Phase::Waiting)));
    }
}

pub(super) proof fn twin_freeze(w: World, w2: World)
    requires twins(w, w2), w.settled() == w, w2.settled() == w2,
    ensures twins(w.freeze(), w2.freeze()),
{
    hide(World::give);
    hide(World::free_unneeded);
    if let Some(i) = w.region().in_phase(theorem::Phase::Flushing) {
        twin_give(w, w2, i, model::Heir::Open);
        twin_free(w.give(i, model::Heir::Open), w2.give(i, model::Heir::Open));
    }
    twin_cut(way(w), way(w2));
    assert(w.freeze() == way(w).new_cut() && w2.freeze() == way(w2).new_cut());
}

proof fn twin_cut(w: World, w2: World)
    requires twins(w, w2),
    ensures twins(w.new_cut(), w2.new_cut()),
{
}

/// A release up to the records (`World::release`): the cut goes, then its
/// map, and the one that waits is next. `n` of these three.
pub(super) open(super) spec fn letting_go(w: World, i: int, n: int) -> World {
    let r = w.region();
    let w1 = if r.only(i) { w.store(theorem::Region { open_lo: r.cuts[i].number, ..r }) } else { w };
    let w2 = w1.step(theorem::State { region: w1.region().without_cut(i), ..uploaded(w1.state, i) }, w1.state);
    let w3 = w2.let_go(r.cuts[i].first);
    let w4 = match r.in_phase(theorem::Phase::Waiting) { Some(j) => w3.store(w3.region().with_phase(j, theorem::Phase::Uploading)), None => w3 };
    if n == 0 { w1 } else if n == 1 { w2 } else if n == 2 { w3 } else { w4 }
}

pub(super) proof fn release_steps(w: World, i: int)
    requires good(w), !w.dead, w.steps >= 9, tidy(w.state), w.region().held(i), w.region().in_phase(theorem::Phase::Uploading) == Some(i), w.region().cuts[i].phase is Uploading,
    ensures
        forall|n: int| 0 <= n <= 3 ==> (#[trigger] letting_go(w, i, n)).state.rule() && !letting_go(w, i, n).dead && letting_go(w, i, n).steps >= 9 - n - 1,
        forall|n: int| 1 <= n <= 3 ==> good(#[trigger] letting_go(w, i, n)), 0 <= w.region().cuts[i].first < MAPS,
        letting_go(w, i, 0).state == if w.region().only(i) { theorem::State { region: theorem::Region { open_lo: w.region().cuts[i].number, ..w.region() }, ..w.state } } else { w.state },
        letting_go(w, i, 1).state == (theorem::State { region: letting_go(w, i, 0).region().without_cut(i), ..uploaded(w.state, i) }),
        letting_go(w, i, 2) == letting_go(w, i, 1).let_go(w.region().cuts[i].first),
        match w.region().in_phase(theorem::Phase::Waiting) {
            Some(j) => letting_go(w, i, 2).region().held(j) && letting_go(w, i, 3).state == (theorem::State { region: letting_go(w, i, 2).region().with_phase(j, theorem::Phase::Uploading), ..letting_go(w, i, 2).state }),
            None => letting_go(w, i, 3) == letting_go(w, i, 2),
        },
        w.release() == letting_go(w, i, 3).free_unneeded(w.state.cache).drop_unneeded_holes(),
{
    let r = w.region();
    assert(r.entry_right(i));
    assert(r.is_oldest(i)) by {
        assert forall|j: int| #[trigger] r.held(j) implies r.cuts[i].number <= r.cuts[j].number by { assert(r.entries_right(j, i)); }
    }
    open_lo_keeps(w.state, r.cuts[i].number);
    let (w1, w2) = (letting_go(w, i, 0), letting_go(w, i, 1));
    assert(forall|j: int| #[trigger] w1.region().held(j) == r.held(j));
    drop_released(w1.state, i, w2.state);
    released(w.state, w2.state, i);
    release_rest(w, w2, i);
    phase_found(r, theorem::Phase::Waiting);
    if let Some(j) = r.in_phase(theorem::Phase::Waiting) { assert(w1.region().held(j) && w2.region().held(j)); }
}

/// A cut may give its map to the next newer one, or if it is the last to the
/// open map.
pub(super) proof fn may_give_next(s: theorem::State, e: int)
    requires s.rule(), calm(s), s.region.held(e),
    ensures may_give(s.region, e, next_after(s.region, e)),
{
    let r = s.region;
    if !r.is_last(e) {
        next_there(r, e);
        assert(next_after(r, e) is Cut);
    }
}

/// Some cut is newer than `e`, so one of the newer ones is the next.
proof fn next_there(r: theorem::Region, e: int)
    requires !r.is_last(e),
    ensures exists|i: int| #[trigger] r.held(i) && r.next_to(e, i),
{
    let newer = |i: int| r.held(i) && r.cuts[e].number < r.cuts[i].number;
    let first = |i: int| newer(i) && forall|j: int| #[trigger] newer(j) ==> r.cuts[i].number <= r.cuts[j].number;
    let k = choose|k: int| #[trigger] r.held(k) && !(r.cuts[k].number <= r.cuts[e].number);
    assert(newer(k));
    assert forall|j: int| #[trigger] newer(j) implies j == 0 || j == 1 || j == 2 by {}
    let a = if newer(0) && (newer(1) ==> r.cuts[0].number <= r.cuts[1].number) && (newer(2) ==> r.cuts[0].number <= r.cuts[2].number) { 0int }
        else if newer(1) && (newer(2) ==> r.cuts[1].number <= r.cuts[2].number) { 1 } else if newer(2) { 2 } else { 0 };
    assert(first(a));
    assert(r.held(a) && r.next_to(e, a)) by {
        assert forall|j: int| #[trigger] r.held(j) implies r.cuts[j].number <= r.cuts[e].number || r.cuts[a].number <= r.cuts[j].number by { assert(newer(j) || !newer(j)); }
    }
}

pub(super) proof fn twin_release(w: World, w2: World)
    requires twins(w, w2),
    ensures twins(w.release(), w2.release()),
{
    hide(World::free_unneeded);
    if let Some(i) = w.region().in_phase(theorem::Phase::Uploading) {
        twin_free(letting_go(w, i, 3), letting_go(w2, i, 3));
    }
}

/// **What a death leaves while cuts come and go**: what a start can take up,
/// with every held cut whole. The mark and the newest cut's state are as they
/// were.
proof fn a_death_among_the_cuts<R: Region>(state: &CutState<R>, s: theorem::State, v: Seq<u64>)
    requires state.rests(s), state.keeps(s, v),
    ensures
        (theorem::State { region: state.region_in(v), ..s }).rule(), state.summed(v),
        mark_of(v) == mark_of(state.words()), newest_of(v) == newest_of(state.words()),
        forall|e: int| #![trigger state.region_in(v).held(e)] state.region_in(v).held(e) ==> v.subrange(cut_at(e) + 3, cut_at(e) + 21) == state.words().subrange(cut_at(e) + 3, cut_at(e) + 21),
{
    let v0 = state.words();
    double_same(v0, v, at::MARK_SEL as int, at::MARK as int);
    double_same(v0, v, at::NEWEST_SEL as int, at::NEWEST as int);
    assert forall|e: int| #![trigger state.region_in(v).held(e)] state.region_in(v).held(e) implies v.subrange(cut_at(e) + 3, cut_at(e) + 21) == v0.subrange(cut_at(e) + 3, cut_at(e) + 21) by {
        entry_words(e);
        assert(v.subrange(cut_at(e) + 3, cut_at(e) + 21) =~= v0.subrange(cut_at(e) + 3, cut_at(e) + 21));
    }
}

/// **And in a freeze, once the cut is made** (P16, P29, P52): the new cut is
/// whole, as its freeze was told. A mark of another state stays, and that of
/// this state is there or the newest cut has it.
proof fn a_death_in_a_freeze<R: Region>(state: &CutState<R>, s: theorem::State, v: Seq<u64>, new: Seq<u64>, itself: bool, e: int)
    requires
        state.rests(s), s.files.image.dom() == ISet::<int>::full(), state.frozen(state.after_freeze(s), v, new, itself),
        is_numbered(state.region_in(v), state.region_in(v).count as u64, e),
    ensures
        (theorem::State { region: state.region_in(v), ..state.after_freeze(s) }).rule(), state.summed(v), entry_has(v, e, new, itself),
        mark_of(state.words()) matches Some(mark) ==> mark_of(v) == Some(mark) || (mark == new && mark_of(v) is None && newest_of(v) == newest_is(new, itself)),
        newest_of(v) == newest_of(state.words()) || newest_of(v) == newest_is(new, itself),
{
    rest_is_calm(s);
    freeze_keeps(state.on(s, s.region.in_phase(theorem::Phase::Flushing), model::Heir::Open));
}

/// **What there is between two operations**, in the words of the rules: a
/// record that a held cut reads by, in every slot in use (P56); a cut that
/// waits only behind one that is being uploaded (P54); the hole set, if there
/// was one, until the first cut is released (P63); and the newest cut's state
/// (P53).
proof fn a_state_at_rest<R: Region>(state: &CutState<R>, s: theorem::State)
    requires state.rests(s),
    ensures
        forall|k: int| 0 <= k < s.region.records.len() && #[trigger] s.region.records[k].block is Some ==>
            exists|i: int| #[trigger] s.region.held(i) && s.region.records[k].lo <= s.region.cuts[i].number < s.region.records[k].hi && s.reads(i, s.region.records[k].block->0),
        forall|i: int| #[trigger] s.region.held(i) && s.region.cuts[i].phase is Waiting ==>
            exists|j: int| #[trigger] s.region.held(j) && s.region.cuts[j].phase is Uploading && s.region.cuts[j].number < s.region.cuts[i].number,
        s.region.holes is Held ==> s.past.released == 0, s.region.holes is Dropped ==> s.past.released > 0,
        forall|e: int| #[trigger] is_numbered(s.region, s.region.count as u64, e) ==> newest_of(state.words()).0 == Some(state.words().subrange(cut_at(e) + 4, cut_at(e) + 21))
            && (newest_of(state.words()).1 != 0 <==> state.words()[cut_at(e) + 3] == 1),
{
    let r = s.region;
    holes_by_the_past(s);
    assert forall|k: int| 0 <= k < r.records.len() && #[trigger] r.records[k].block is Some implies
        exists|i: int| #[trigger] r.held(i) && r.records[k].lo <= r.cuts[i].number < r.records[k].hi && s.reads(i, r.records[k].block->0) by {
        assert(s.needed(k, s.cache));
        let i = choose|i: int| #[trigger] r.held(i) && r.records_for(k, r.records[k].block->0, r.cuts[i].number) && (theorem::State { cache: s.cache, ..s }).reads(i, r.records[k].block->0);
        assert(r.held(i));
    }
    phase_found(r, theorem::Phase::Uploading);
    assert forall|i: int| #[trigger] r.held(i) && r.cuts[i].phase is Waiting implies
        exists|j: int| #[trigger] r.held(j) && r.cuts[j].phase is Uploading && r.cuts[j].number < r.cuts[i].number by {
        only_in_phase(r, i);
        let j = r.in_phase(theorem::Phase::Uploading)->0;
        assert(r.held(j) && r.entries_right(i, j) && r.entries_right(j, i));
    }
}

/// **What the operations ask for is there after a begin** (`begun` in
/// `spec.rs`, and `begun_as_the_theorem_asks` for `theorem::begun`): every
/// state goes on from one that is at rest.
proof fn a_begun_state_rests<R: Region>(state: &CutState<R>, g: Given, s: theorem::State)
    requires
        state.ready(), state.discards is None, begun(state.words(), g), g.blocks == state.blocks, g.records == state.capacity,
        2 <= g.version <= 4, state.holes_base is Some == (g.version >= 3), state.note_base is Some == (g.version >= 4),
        theorem::begun(s), s.region == state.region_in(state.words()), s.cache == state.is_cache(),
    ensures state.rests(s),
{
    let (v, m) = (state.words(), maps_of(state.blocks as int));
    begun_right(s);
    no_bits();
    assert(v[at::VERSION as int] == g.header(at::VERSION as int) && v[at::ABANDONED as int] == g.header(at::ABANDONED as int));
    all_count(0);
    assert forall|n: int, i: int| 0 <= n < MAPS && 0 <= i < m.bits implies #[trigger] m.noted(v, n, i) by {
        if n > 0 {
            in_maps(m, n, m.summary + i);
            assert(m.stride() <= n * m.stride()) by (nonlinear_arith) requires 0 < n, m.stride() >= 0;
            assert(v[m.at(n, m.summary + i)] == 0);
        }
    }
}

/// Word `at` of map `n` is none of map `m`.
proof fn apart(maps: crate::maps::Maps, n: int, m: int, at: int)
    requires maps.wf(), 0 <= n < MAPS, 0 <= m < MAPS, n != m, 0 <= at < maps.stride(),
    ensures !maps.in_map(m, maps.at(n, at)),
{
    assert(m < n ==> maps.at(m, maps.stride()) <= maps.at(n, 0)) by (nonlinear_arith) requires maps.stride() >= 0;
    assert(n < m ==> maps.at(n, maps.stride()) <= maps.at(m, 0)) by (nonlinear_arith) requires maps.stride() >= 0;
}

} // verus!
