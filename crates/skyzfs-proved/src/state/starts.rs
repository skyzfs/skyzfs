//! The proofs of `repair.rs`. Nothing here needs a review as a statement; the
//! verifier checks all of it.

use super::*;
#[cfg(verus_keep_ghost)]
use super::{cuts::lives, lemmas::*, steps::*, stores::*};
#[cfg(verus_keep_ghost)]
use crate::cuts::{
    model::{self, World},
    proof::*,
    spec as theorem,
    stores::*,
    takings::{self, *},
};

verus! {

/// What the word of the cuts given up is once the one half given up is counted
/// or not.
pub(super) open(super) spec fn gone_counted<R: Region>(state: &CutState<R>) -> u64 {
    let a = state.words()[at::ABANDONED as int];
    if open_of(a) == 0 { a } else { (count_of(a) + if state.region_in(state.words()).held(open_of(a) - 1) { 0int } else { 1 }) as u64 }
}

/// The donor of a taking by `heir`, as the model finds it.
pub(super) open(super) spec fn donor_in(r: theorem::Region, heir: model::Heir) -> Option<int> {
    r.newest(|i: int| r.also_of(heir) == Some(r.cuts[i].first))
}

/// There is one at most.
pub(super) proof fn only_donor(r: theorem::Region, heir: model::Heir, d: int)
    requires r.shape(), r.held(d), r.also_of(heir) == Some(r.cuts[d].first),
    ensures donor_in(r, heir) == Some(d),
{
    donor_found(r, heir);
    let p = |i: int| r.also_of(heir) == Some(r.cuts[i].first);
    assert forall|j: int| #[trigger] r.held(j) && p(j) implies j == d by { assert(r.entries_right(j, d)); }
    assert(r.is_newest(p, d));
}

/// The flag of the newest state is a bit.
pub(super) proof fn flag_of(v: Seq<u64>)
    ensures newest_of(v).1 == 0 || newest_of(v).1 == 0x100,
{
    let x = v[at::NEWEST_SEL as int];
    assert(x & 0x100 == 0 || x & 0x100 == 0x100) by (bit_vector);
}

/// The newest state is stored: it is the old one or the new one, and nothing
/// but the names of the two doubles differs.
pub(super) proof fn newest_stored(v0: Seq<u64>, v: Seq<u64>, state: Seq<u64>, itself: bool)
    requires at::CUTS <= v0.len(), doubling(v0, v, at::NEWEST_SEL as int, at::NEWEST as int, Some(state), newest_is(state, itself).1),
    ensures newest_of(v) == newest_of(v0) || newest_of(v) == newest_is(state, itself), mark_of(v) == mark_of(v0), v.len() == v0.len(), forall|k: int| 0 <= k < v.len() && !(at::MARK_SEL <= k < at::CUTS) ==> #[trigger] v[k] == v0[k],
{
    double_same(v0, v, at::MARK_SEL as int, at::MARK as int);
}

pub(super) proof fn mark_cleared(v0: Seq<u64>, v: Seq<u64>)
    requires at::CUTS <= v0.len(), doubling(v0, v, at::MARK_SEL as int, at::MARK as int, None, 0),
    ensures newest_of(v) == newest_of(v0), mark_of(v) == mark_of(v0) || mark_of(v) is None, v.len() == v0.len(), forall|k: int| 0 <= k < v.len() && !(at::MARK_SEL <= k < at::CUTS) ==> #[trigger] v[k] == v0[k],
{
    double_same(v0, v, at::NEWEST_SEL as int, at::NEWEST as int);
}

/// One went on to the next, and that one to the last.
pub(super) broadcast proof fn went_after<R: Region>(a: &CutState<R>, b: &CutState<R>, c: &CutState<R>, n: int, m: int)
    requires #[trigger] b.went_from(a, n), #[trigger] c.went_from(b, m),
    ensures c.went_from(a, n + m),
{
}

/// One heir at most has a second part.
pub(super) proof fn own_part(r: theorem::Region, heir: model::Heir)
    requires r.shape(), heir matches model::Heir::Cut(i) ==> r.held(i), r.also_of(heir) is Some,
    ensures forall|h: model::Heir| (h matches model::Heir::Cut(i) ==> r.held(i)) && #[trigger] r.also_of(h) is Some ==> h == heir,
{
    assert forall|h: model::Heir| (h matches model::Heir::Cut(i) ==> r.held(i)) && #[trigger] r.also_of(h) is Some implies h == heir by {
        if let model::Heir::Cut(i) = h { assert(r.entry_right(i)); }
        if let model::Heir::Cut(j) = heir { assert(r.entry_right(j)); if let model::Heir::Cut(i) = h { assert(r.entries_right(i, j)); } }
    }
}

// ---- the words beside the cuts ----

impl<R: Region> CutState<R> {
    /// `now` lies over the same words, with the note or without.
    pub(super) open(super) spec fn is_over(&self, now: &Self) -> bool {
        &&& now.blocks == self.blocks && now.capacity == self.capacity && now.maps == self.maps && now.holes_base == self.holes_base
        &&& now.words().len() == self.words().len() && now.beside_same(self) && (self.note_base is Some ==> self.holes_base is Some) && (now.note_base is Some ==> now.holes_base is Some)
    }

    pub(super) proof fn same_region(&self, now: &Self, v: Seq<u64>)
        requires self.is_over(now),
        ensures now.region_in(v) == self.region_in(v),
    {
    }

    /// The newest state and the mark may be what they are to be.
    pub(super) open(super) spec fn names_right(&self, v1: Seq<u64>, v: Seq<u64>) -> bool {
        (newest_of(v) == self.newest_due() || (newest_of(v) == newest_of(v1) && mark_of(v) == mark_of(v1))) && (mark_of(v) == mark_of(v1) || mark_of(v) == self.mark_due())
    }

    pub(super) open(super) spec fn names_move(&self, v1: Seq<u64>, v: Seq<u64>) -> bool {
        v.len() == v1.len() && self.names_right(v1, v) && forall|k: int| 0 <= k < v.len() && !(at::MARK_SEL <= k < at::CUTS) ==> #[trigger] v[k] == v1[k]
    }

    pub(super) proof fn names_same(&self, start: Seq<u8>)
        requires self.laid_out(), self.maps.inner().wf(),
        ensures
            self.renewed(start).len() == self.words().len(), newest_of(self.renewed(start)) == newest_of(self.words()), mark_of(self.renewed(start)) == mark_of(self.words()), self.names_move(self.renewed(start), self.renewed(start)),
            forall|k: int| 0 <= k < self.words().len() && !self.is_aside(k) ==> #[trigger] self.renewed(start)[k] == self.words()[k],
    {
        maps_fit(self);
        double_same(self.words(), self.renewed(start), at::MARK_SEL as int, at::MARK as int);
        double_same(self.words(), self.renewed(start), at::NEWEST_SEL as int, at::NEWEST as int);
    }

    pub(super) proof fn names_settle(&self, s: theorem::State, start: Seq<u8>, v: Seq<u64>)
        requires self.found(s), self.names_move(self.renewed(start), v),
        ensures self.starting(s, start, v),
    {
        hide(theorem::State::rule);
        self.names_same(start);
        self.beside_cuts(v);
        assert(self.settling(s, self.renewed(start), v));
    }

    pub(super) proof fn renewed_settles(&self, s: theorem::State, start: Seq<u8>)
        requires self.found(s),
        ensures self.starting(s, start, self.renewed(start)),
    {
        self.names_same(start);
        self.names_settle(s, start, self.renewed(start));
    }

    pub(super) proof fn renewed_right(&self, now: &Self, s: theorem::State, start: Seq<u8>)
        requires
            self.found(s), now.words() == self.renewed(start), now.laid_out(), now.beside_same(self),
            *now == (CutState { region: now.region, note_base: if self.has_room() { Some(note_at(self.blocks as int, self.capacity as int) as usize) } else { self.note_base }, ..*self }),
        ensures now.stands(s), self.is_over(now), self.names_move(self.renewed(start), now.words()), newest_of(now.words()) == newest_of(self.words()), mark_of(now.words()) == mark_of(self.words()), now.versioned(now.words()),
    {
        hide(theorem::State::rule);
        hide(theorem::Region::shape);
        hide(CutState::renewed);
        hide(newest_of);
        hide(mark_of);
        assert(now.words().len() == self.words().len() && now.versioned(now.words())) by { reveal(CutState::renewed); }
        self.names_same(start);
        self.beside_cuts(now.words());
        self.same_region(now, now.words());
    }

    /// The cuts are as they were found, and the region allows what the repair
    /// does with them.
    pub(super) proof fn is_known(&self, renewed: &Self, known: &Self, s: theorem::State, start: Seq<u8>)
        requires
            self.found(s), forall|v: Seq<u64>| #[trigger] self.starting(s, start, v) ==> (self.over_region().rule())(v), self.is_over(renewed), renewed.stands(s), renewed.words() == self.renewed(start), renewed.versioned(renewed.words()),
            self.names_move(self.renewed(start), known.words()), *known == (CutState { region: known.region, ..*renewed }), known.beside_same(renewed),
        ensures known.stands(s), known.held_to(s), known.own_stays() == self.own_stays(), self.is_over(known), self.so_far(s, self.renewed(start), known.words()), no_discards(s), known.versioned(known.words()),
    {
        hide(theorem::State::rule);
        hide(CutState::starting);
        hide(CutState::newest_due);
        hide(CutState::mark_due);
        hide(CutState::given_up);
        hide(CutState::own_stays);
        hide(newest_of);
        hide(mark_of);
        hide(theorem::Region::shape);
        self.names_same(start);
        self.beside_cuts(known.words());
        renewed.beside_cuts(known.words());
        assert forall|i: int| 0 <= i < known.capacity implies #[trigger] known.by_block@[i] == renewed.by_block@[i] && known.words()[record_at(self.blocks as int, i)] == renewed.words()[record_at(self.blocks as int, i)] by {}
        self.same_region(known, known.words());
        self.repairs(known, s, s, start);
        maps_fit(self);
        self.own_stays_still(known);
    }

    /// The last cut of the list is the last made.
    pub(super) proof fn last_made(&self, now: &Self, s: theorem::State, cut: Held, state: Seq<u64>, itself: bool)
        requires
            self.found(s), cut.is_cut(s.region), cut.number == s.region.count, now.words().len() == self.words().len(), forall|k: int| at::CUTS <= k < at::HEADER ==> #[trigger] now.words()[k] == self.words()[k],
            state == now.words().subrange(cut_at(cut.entry as int) + 4, cut_at(cut.entry as int) + 21), itself == (now.words()[cut_at(cut.entry as int) + 3] == 1),
        ensures self.newest_due() == newest_is(state, itself),
    {
        let (r, e) = (s.region, cut.entry as int);
        numbers_differ(r);
        entry_words(e);
        assert(is_numbered(r, r.count as u64, e));
        assert(state =~= self.words().subrange(cut_at(e) + 4, cut_at(e) + 21));
    }

    /// No cut of the list is.
    pub(super) proof fn none_made(&self, holds: Seq<Held>, s: theorem::State)
        requires self.found(s), lists_cuts(holds, s.region), holds.len() > 0 ==> holds.last().number != s.region.count,
        ensures self.newest_due() == newest_of(self.words()),
    {
        let r = s.region;
        assert forall|e: int| !#[trigger] is_numbered(r, r.count as u64, e) by {
            if is_numbered(r, r.count as u64, e) {
                let j = choose|j: int| 0 <= j < holds.len() && (#[trigger] holds[j]).entry == e;
                assert(holds[j].is_cut(r) && holds.last().is_cut(r) && holds[j].number <= holds.last().number);
            }
        }
    }

    // ---- the repair ----

    /// So far only what a start may change of the words beside the cuts did.
    pub(super) open(super) spec fn so_far(&self, s: theorem::State, v1: Seq<u64>, v: Seq<u64>) -> bool {
        &&& self.names_right(v1, v) && (v[at::ABANDONED as int] == v1[at::ABANDONED as int] || v[at::ABANDONED as int] == self.given_up(s))
        &&& forall|k: int| 0 <= k < v.len() && !self.tells(k) && k != at::ABANDONED && !(at::MARK_SEL <= k < at::CUTS) ==> #[trigger] v[k] == v1[k]
    }

    /// Then the region allows all that it does while cuts come and go.
    pub(super) proof fn repairs(&self, now: &Self, s: theorem::State, t: theorem::State, start: Seq<u8>)
        requires
            self.found(s), forall|v: Seq<u64>| #[trigger] self.starting(s, start, v) ==> (self.over_region().rule())(v), self.is_over(now), self.so_far(s, self.renewed(start), now.words()),
            t.cache == s.cache, t.files == s.files, t.past == s.past,
        ensures now.held_to(t),
    {
        hide(theorem::State::rule);
        hide(CutState::found);
        let v1 = self.renewed(start);
        assert(self.ready() && s.cache == self.is_cache()) by { reveal(CutState::found); }
        assert forall|v: Seq<u64>| #[trigger] now.keeps(t, v) implies (now.over_region().rule())(v) by {
            self.same_region(now, v);
            maps_fit(self);
            double_same(now.words(), v, at::MARK_SEL as int, at::MARK as int);
            double_same(now.words(), v, at::NEWEST_SEL as int, at::NEWEST as int);
            discards_keep(theorem::State { region: self.region_in(v), ..t }, s.discards);
            assert(theorem::State { region: self.region_in(v), ..s } == theorem::State { discards: s.discards, ..theorem::State { region: self.region_in(v), ..t } });
            assert(self.settling(s, v1, v));
            assert(self.starting(s, start, v));
        }
    }

    /// What the maps cost is the same, and so are the names: the same part of
    /// a map stays.
    pub(super) proof fn own_stays_still(&self, now: &Self)
        requires
            self.laid_out(), self.maps.inner().wf(), self.region_in(self.words()).shape(), now.blocks == self.blocks, now.maps_same(self),
            ({
                let (r, r2) = (self.region_in(self.words()), now.region_in(now.words()));
                r2.open == r.open && r2.also == r.also && forall|i: int| #![trigger r2.held(i)] #![trigger r.held(i)] r2.held(i) == r.held(i) && (r.held(i) ==> r2.cuts[i] == r.cuts[i])
            }),
        ensures now.own_stays() == self.own_stays(),
    {
        maps_fit(self);
        let (m, r, r2) = (maps_of(self.blocks as int), self.region_in(self.words()), now.region_in(now.words()));
        assert forall|n: int| 0 <= n < MAPS implies #[trigger] weight_of(m, now.words(), n) == weight_of(m, self.words(), n) by {
            assert forall|i: int| 0 <= i < m.summary implies now.words()[#[trigger] m.at(n, i)] == self.words()[m.at(n, i)] by { in_maps(m, n, i); }
            weight_same(m, self.words(), now.words(), n, m.summary as int);
        }
        assert forall|h: model::Heir| #![trigger r2.also_of(h)] #![trigger r.also_of(h)] (h matches model::Heir::Cut(i) ==> r.held(i)) implies (r2.also_of(h) == r.also_of(h) && r2.first_of(h) == r.first_of(h)
            && (r.also_of(h) matches Some(also) ==> now.stays(also, r.first_of(h)) == self.stays(also, r.first_of(h)))) by {
            if let model::Heir::Cut(i) = h { assert(r2.held(i) && r.entry_right(i)); }
        }
    }

    /// The cut that was half given up is counted.
    pub(super) proof fn may_count_gone(&self, known: &Self, now: &Self, s: theorem::State, t: theorem::State, start: Seq<u8>)
        requires
            self.found(s), forall|v: Seq<u64>| #[trigger] self.starting(s, start, v) ==> (self.over_region().rule())(v), self.is_over(known), self.names_move(self.renewed(start), known.words()), now.went_from(known, 0), t == self.after_takings(s), now.stands(t), t.cache == s.cache, t.files == s.files, t.past == s.past,
        ensures ({
            let v = now.words().update(at::ABANDONED as int, gone_counted(now));
            self.is_over(now) && open_of(now.words()[at::ABANDONED as int]) <= HELD && gone_counted(now) == self.given_up(s) && (now.over_region().rule())(v) && self.so_far(s, self.renewed(start), v)
        }),
    {
        hide(theorem::State::rule);
        hide(CutState::after_takings);
        let (v0, v) = (now.words(), now.words().update(at::ABANDONED as int, gone_counted(now)));
        self.names_same(start);
        assert(self.so_far(s, self.renewed(start), v0)) by {
            double_same(known.words(), v0, at::MARK_SEL as int, at::MARK as int);
            double_same(known.words(), v0, at::NEWEST_SEL as int, at::NEWEST as int);
        }
        all_count(v0[at::ABANDONED as int]);
        now.beside_cuts(v);
        self.same_region(now, v);
        self.same_region(now, v0);
        double_same(v0, v, at::MARK_SEL as int, at::MARK as int);
        double_same(v0, v, at::NEWEST_SEL as int, at::NEWEST as int);
        discards_keep(t, s.discards);
        assert(theorem::State { region: self.region_in(v), ..s } == theorem::State { discards: s.discards, ..t });
        assert(self.settling(s, self.renewed(start), v));
        assert(self.starting(s, start, v));
    }
}

// ---- what is left ----

/// `s2` is `s` with cuts gone, if with any change.
pub(super) open(super) spec fn less(s: theorem::State, s2: theorem::State) -> bool {
    &&& kept(s, s2) && s2.region.holes == s.region.holes
    &&& forall|i: int| #[trigger] s2.region.held(i) ==> s.region.held(i) && s2.region.cuts[i].number == s.region.cuts[i].number
}

proof fn less_after(s: theorem::State, s2: theorem::State, s3: theorem::State)
    requires less(s, s2), less(s2, s3),
    ensures less(s, s3),
{
    assert forall|i: int| #[trigger] s3.region.held(i) implies s.region.held(i) && s3.region.cuts[i].number == s.region.cuts[i].number by { assert(s2.region.held(i)); }
}

/// With cuts gone, fewer are held, by one at least for one that is.
proof fn less_many(r: theorem::Region, r2: theorem::Region, e: int)
    requires forall|i: int| #[trigger] r2.held(i) ==> r.held(i),
    ensures how_many(r2) + (if r.held(e) && !r2.held(e) { 1int } else { 0 }) <= how_many(r),
{
    assert(r2.held(0) ==> r.held(0));
    assert(r2.held(1) ==> r.held(1));
    assert(r2.held(2) ==> r.held(2));
}

/// The first part of the repair only lets cuts go.
#[verifier::spinoff_prover]
pub(super) proof fn takings_less(w: World)
    requires w.state.rule(), no_discards(w.state), !w.settle_takings().dead,
    ensures good(w.settle_takings()), less(w.state, w.settle_takings().state),
{
    hide(theorem::State::rule);
    hide(theorem::State::noted_right);
    hide(World::finish);
    hide(World::give);
    hide(World::left_taking);
    hide(World::forget_uncounted);
    takings_settled(w);
    let (a, b) = (w.forget_uncounted(0), w.forget_uncounted(0).forget_uncounted(1));
    let c = b.forget_uncounted(2);
    all_forgotten(w);
    left_given(c);
    let d = match c.left_taking() { Some((donor, heir)) => c.give(donor, heir), None => c };
    let (e, f, g) = (d.finish_held(0), d.finish_held(0).finish_held(1), d.finish_held(0).finish_held(1).finish_held(2));
    let z = g.finish(model::Heir::Open);
    finish_less(d, model::Heir::Cut(0));
    finish_less(e, model::Heir::Cut(1));
    finish_less(f, model::Heir::Cut(2));
    finish_less(g, model::Heir::Open);
    left_less(c);
    forget_less(w, 0);
    forget_less(a, 1);
    forget_less(b, 2);
    less_after(w.state, a.state, b.state);
    less_after(w.state, b.state, c.state);
    less_after(w.state, c.state, d.state);
    less_after(w.state, d.state, e.state);
    less_after(w.state, e.state, f.state);
    less_after(w.state, f.state, g.state);
    less_after(w.state, g.state, z.state);
}

/// The cuts are the same.
pub(super) proof fn forgotten(w: World)
    requires w.state.rule(), no_discards(w.state), !w.dead,
    ensures ({
        let (r, w2) = (w.region(), w.forget_uncounted(0).forget_uncounted(1).forget_uncounted(2));
        let r2 = w2.region();
        !w2.dead ==> r2.open == r.open && r2.also == r.also && forall|i: int| #![trigger r2.held(i)] #![trigger r.held(i)] r2.held(i) == r.held(i) && (r.held(i) ==> r2.cuts[i] == r.cuts[i])
    }),
{
    forget_keeps(w, 0);
    forget_keeps(w.forget_uncounted(0), 1);
    forget_keeps(w.forget_uncounted(0).forget_uncounted(1), 2);
}

proof fn forget_less(w: World, i: int)
    requires w.state.rule(), 0 <= i < theorem::most_held(), !w.dead ==> no_discards(w.state),
    ensures !w.forget_uncounted(i).dead ==> !w.dead && less(w.state, w.forget_uncounted(i).state), w.forget_uncounted(i).state.rule(), !w.forget_uncounted(i).dead ==> no_discards(w.forget_uncounted(i).state),
{
    forget_keeps(w, i);
}

proof fn left_less(w: World)
    requires w.state.rule(), !w.dead ==> w.state.noted_right(),
    ensures ({ let w2 = match w.left_taking() { Some((donor, heir)) => w.give(donor, heir), None => w }; !w2.dead ==> !w.dead && less(w.state, w2.state) }),
{
    hide(World::give);
    left_found(w);
    if let Some((donor, heir)) = w.left_taking() { takings::give_keeps(w, donor, heir); }
}

proof fn finish_less(w: World, heir: model::Heir)
    requires resting(w), heir matches model::Heir::Cut(i) ==> 0 <= i < theorem::most_held(),
    ensures !finish_of(w, heir).dead ==> !w.dead && less(w.state, finish_of(w, heir).state), resting(finish_of(w, heir)),
{
    hide(World::finish);
    finish_rests(w, heir);
    if !w.dead && (heir matches model::Heir::Cut(i) ==> w.region().held(i)) { takings::finish_keeps(w, heir); }
}

/// The second part only lets cuts go too, and leaves nothing over.
#[verifier::spinoff_prover]
pub(super) proof fn rest_leaves(w: World)
    requires good(w), !(w.region().holes is Dropped && holes_needed(w.region())), !w.settle_rest().dead,
    ensures
        good(w.settle_rest()), tidy(w.settle_rest().state), nothing_left(w.settle_rest().state), w.settle_rest().region().count == w.region().count,
        forall|i: int| #[trigger] w.settle_rest().region().held(i) ==> w.region().held(i) && w.settle_rest().region().cuts[i].number == w.region().cuts[i].number,
        w.settle_rest().state.files == w.state.files, w.settle_rest().state.past == w.state.past, w.settle_rest().state.cache == w.state.cache,
{
    hide(theorem::State::rule);
    hide(World::flushed);
    hide(World::let_go);
    hide(World::free_unneeded);
    hide(World::next_uploads);
    hide(tidy);
    hide(in_use);
    rest_settled(w);
    let w1 = match w.region().in_phase(theorem::Phase::Flushing) { Some(i) => w.flushed(i, w.state.cache), None => w };
    if let Some(i) = w.region().in_phase(theorem::Phase::Flushing) { flushed_keeps(w, i, w.state.cache); }
    let w2 = w1.next_uploads();
    let d = w2.let_go(0).let_go(1).let_go(2).let_go(3);
    let e = d.free_unneeded(w.state.cache);
    now_uploads(w1);
    all_let_go(w2);
    assert(!e.dead) by { if e.dead { assert(e.drop_unneeded_holes().dead); } }
    assert(!d.dead) by { reveal(World::free_unneeded); }
    step_free(d, w.state.cache);
    step_holes(e);
    freed(d);
    next_same(w1);
    let (r2, r) = (w2.region(), w.settle_rest().region());
    assert(r.cuts == r2.cuts && r.count == r2.count && r.open_lo == r2.open_lo);
    assert(forall|j: int| #[trigger] r.held(j) == r2.held(j));
    still_in_use(e.state, w.settle_rest().state);
    phase_found(r2, theorem::Phase::Waiting);
    phase_found(r2, theorem::Phase::Uploading);
    phase_found(r, theorem::Phase::Waiting);
    phase_found(r, theorem::Phase::Uploading);
    if let Some(i) = r.in_phase(theorem::Phase::Waiting) { assert(r2.held(i)); assert(r.held(r2.in_phase(theorem::Phase::Uploading)->0)); }
    holes_by_the_past(w.state);
    holes_by_the_past(e.state);
    holes_by_the_past(w.settle_rest().state);
}

proof fn twin_takings(w: World, w2: World)
    requires twins(w, w2),
    ensures twins(w.settle_takings(), w2.settle_takings()),
{
    hide(World::finish);
    hide(World::give);
    let (c, c2) = (w.forget_uncounted(0).forget_uncounted(1).forget_uncounted(2), w2.forget_uncounted(0).forget_uncounted(1).forget_uncounted(2));
    if let Some((donor, heir)) = c.left_taking() { twin_give(c, c2, donor, heir); }
    let (d, d2) = match c.left_taking() { Some((donor, heir)) => (c.give(donor, heir), c2.give(donor, heir)), None => (c, c2) };
    twin_finish(d, d2, model::Heir::Cut(0));
    twin_finish(d.finish_held(0), d2.finish_held(0), model::Heir::Cut(1));
    twin_finish(d.finish_held(0).finish_held(1), d2.finish_held(0).finish_held(1), model::Heir::Cut(2));
    twin_finish(d.finish_held(0).finish_held(1).finish_held(2), d2.finish_held(0).finish_held(1).finish_held(2), model::Heir::Open);
}

proof fn twin_let_go(w: World, w2: World, m: int)
    requires twins(w, w2),
    ensures twins(w.let_go(m), w2.let_go(m)), w.let_go(m).state.cache == w.state.cache,
{
}

proof fn twin_rest(w: World, w2: World)
    requires twins(w, w2),
    ensures twins(w.settle_rest(), w2.settle_rest()),
{
    hide(World::flushed);
    hide(World::free_unneeded);
    hide(World::let_go);
    let (a, a2) = match w.region().in_phase(theorem::Phase::Flushing) { Some(i) => (w.flushed(i, w.state.cache), w2.flushed(i, w2.state.cache)), None => (w, w2) };
    if let Some(i) = w.region().in_phase(theorem::Phase::Flushing) { twin_flushed(w, w2, i); }
    let (b, b2) = (a.next_uploads(), a2.next_uploads());
    assert(twins(b, b2));
    twin_let_go(b, b2, 0);
    twin_let_go(b.let_go(0), b2.let_go(0), 1);
    twin_let_go(b.let_go(0).let_go(1), b2.let_go(0).let_go(1), 2);
    twin_let_go(b.let_go(0).let_go(1).let_go(2), b2.let_go(0).let_go(1).let_go(2), 3);
    twin_free(b.let_go(0).let_go(1).let_go(2).let_go(3), b2.let_go(0).let_go(1).let_go(2).let_go(3));
}

impl<R: Region> CutState<R> {
    /// The words beside the cuts are as they are to be: `now` went on from
    /// `mid`, where the cuts given up were counted, and `known` is from before
    /// the cuts were repaired.
    pub(super) open(super) spec fn is_repaired(&self, known: &Self, gone: &Self, mid: &Self, now: &Self, s: theorem::State, start: Seq<u8>, n: int) -> bool {
        &&& self.is_over(known) && self.names_move(self.renewed(start), known.words()) && newest_of(known.words()) == self.newest_due() && mark_of(known.words()) == self.mark_due()
        &&& known.like(&CutState { note_base: known.note_base, ..*self }, 0) && known.versioned(known.words())
        &&& gone.went_from(known, 0) && gone.stands(self.after_takings(s))
        &&& mid.words() == gone.words().update(at::ABANDONED as int, self.given_up(s) as u64) && *mid == (CutState { region: mid.region, ..*gone }) && mid.beside_same(gone) && now.went_from(mid, n)
    }

    proof fn names_kept(&self, known: &Self, gone: &Self, mid: &Self, now: &Self, s: theorem::State, start: Seq<u8>, n: int)
        requires
            self.found(s), self.is_repaired(known, gone, mid, now, s, start, n), less(s, self.after_takings(s)), now.region_in(now.words()).count == s.region.count,
            forall|i: int| #[trigger] now.region_in(now.words()).held(i) ==> self.after_takings(s).region.held(i) && now.region_in(now.words()).cuts[i].number == self.after_takings(s).region.cuts[i].number,
        ensures
            now.newest_known(), now.tallied(now.words()), self.so_far(s, self.renewed(start), now.words()), now.words()[at::ABANDONED as int] == self.given_up(s),
            newest_of(now.words()) == self.newest_due(), mark_of(now.words()) == self.mark_due(), now.like(&CutState { note_base: now.note_base, ..*self }, n), self.is_over(now),
    {
        hide(theorem::State::rule);
        hide(CutState::after_takings);
        let (v0, v, r, r2) = (self.words(), now.words(), s.region, now.region_in(now.words()));
        self.names_same(start);
        double_same(known.words(), v, at::MARK_SEL as int, at::MARK as int);
        double_same(known.words(), v, at::NEWEST_SEL as int, at::NEWEST as int);
        all_count(v0[at::ABANDONED as int]);
        all_count(v[at::ABANDONED as int]);
        let t = self.after_takings(s).region;
        less_many(r, t, open_of(v0[at::ABANDONED as int]) - 1);
        less_many(t, r2, -1);
        numbers_differ(r);
        assert forall|e: int| #[trigger] is_numbered(r2, r2.count as u64, e) implies (newest_of(v).0 matches Some(state) && entry_has(v, e, state, newest_of(v).1 != 0)) by {
            assert(t.held(e) && is_numbered(r, r.count as u64, e));
            entry_words(e);
            assert(v.subrange(cut_at(e) + 4, cut_at(e) + 21) =~= v0.subrange(cut_at(e) + 4, cut_at(e) + 21));
        }
    }

    /// A start leaves what it is to, for every state that it may have found.
    #[verifier::spinoff_prover]
    pub(super) proof fn is_taken_up(&self, known: &Self, gone: &Self, mid: &Self, now: &Self, s: theorem::State, start: Seq<u8>, stays: bool)
        requires
            self.found(s), ({
                let (w, t) = (alive(s, self.own_stays()).settle_takings(), self.after_takings(s));
                &&& !w.dead && !alive(t, stays).settle_rest().dead && now.stands(self.after_start(s, stays))
                &&& self.is_repaired(known, gone, mid, now, s, start, if t.region.in_phase(theorem::Phase::Flushing) is Some && t.region.in_phase(theorem::Phase::Waiting) is Some { 1 } else { 0 })
            }),
        ensures now.taken_up(self, start, stays),
    {
        hide(theorem::State::rule);
        hide(World::settle_takings);
        hide(World::settle_rest);
        hide(CutState::own_stays);
        hide(CutState::is_repaired);
        hide(CutState::so_far);
        hide(tidy);
        hide(nothing_left);
        hide(newest_of);
        hide(mark_of);
        assert forall|s2: theorem::State| #[trigger] self.found(s2) implies now.starts_with(self, s2, start, stays) by {
            let (w, w2) = (alive(s, self.own_stays()), alive(s2, self.own_stays()));
            let (t, t2) = (self.after_takings(s), self.after_takings(s2));
            let (u, u2) = (alive(t, stays), alive(t2, stays));
            takings_less(w);
            twin_takings(w, w2);
            takings_less(w2);
            twin_rest(u, u2);
            holes_by_the_past(s2);
            holes_by_the_past(t2);
            rest_leaves(u2);
            calm_rests(u2.settle_rest().state);
            self.names_kept(known, gone, mid, now, s, start, if t.region.in_phase(theorem::Phase::Flushing) is Some && t.region.in_phase(theorem::Phase::Waiting) is Some { 1 } else { 0 });
            self.same_region(now, now.words());
            discards_keep(u2.settle_rest().state, s2.discards);
            assert(theorem::State { region: now.region_in(now.words()), ..s2 } == theorem::State { discards: s2.discards, ..u2.settle_rest().state });
            assert(self.settling(s2, self.renewed(start), now.words())) by { reveal(CutState::so_far); }
        }
    }
}

/// **What a start leaves, in the words of the rules**: the state is its own
/// (P5), nothing is half done, a cut that was half given up is counted if it is
/// gone (P27, P40), no cut is in its flush, and the newest cut is not the one
/// that is marked (P29, P52).
proof fn a_state_taken_up<R: Region>(before: &CutState<R>, now: &CutState<R>, s: theorem::State, start: Seq<u8>, stays: bool)
    requires before.found(s), now.taken_up(before, start, stays), start.len() == 16,
    ensures
        now.rests(before.after_start(s, stays)),
        holds_id(now.words(), at::START as int, start), now.words()[at::ABANDONED as int] == before.given_up(s),
        mark_of(now.words()) matches Some(mark) ==> newest_of(now.words()).0 != Some(mark),
        mark_of(before.words()) matches Some(mark) ==> mark_of(now.words()) == Some(mark) || newest_of(now.words()).0 == Some(mark),
{
    hide(theorem::State::rule);
    hide(World::settle_rest);
    hide(World::settle_takings);
    hide(CutState::rests);
    hide(CutState::own_stays);
    hide(newest_of);
    hide(mark_of);
    hide(tidy);
    hide(nothing_left);
    assert(now.starts_with(before, s, start, stays));
    before.names_same(start);
}

} // verus!
