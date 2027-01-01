//! The proofs of `bound.rs`. Nothing here needs a review as a
//! statement; the verifier checks all of it.

#[cfg(verus_keep_ghost)]
use super::proof::a_change_keeps_the_rule;
#[cfg(verus_keep_ghost)]
use super::{cuts::lives, plane::none_noted, steps::*, stores::*};
use super::{spec::Turn, *};
use crate::cuts::spec as theorem;
#[cfg(verus_keep_ghost)]
use crate::cuts::{
    model::{self, done, World},
    proof::*,
    stores::*,
    takings::*,
};
#[cfg(verus_keep_ghost)]
use crate::maps::{proof::*, spec::*};

verus! {

// ---- a cut is given up ----

/// The word of the abandoned cuts, with entry `e` beside the count.
pub(super) proof fn pack_entry(count: u64, e: u64)
    requires count <= 0xff_ffff_ffff_ffff, e < HELD,
    ensures ({
        let word = count | ((e + 1) as u64) << 56;
        count_of(word) == count && open_of(word) == e + 1 && count_of(count) == count && open_of(count) == 0
    }),
{
    assert(count & 0xff_ffff_ffff_ffff == count && count >> 56 == 0) by (bit_vector) requires count <= 0xff_ffff_ffff_ffff;
    pack_open(count, (e + 1) as u64);
}

/// The steps of `World::give_up`.
pub(super) proof fn given_up_steps(w: World, e: int, h: model::Heir)
    requires good(w), !w.dead, w.steps >= 20, may_give(w.region(), e, h),
    ensures good(w.give(e, h)), good(w.give(e, h).next_uploads()), w.give_up(e, h) == w.give(e, h).next_uploads().free_unneeded(w.state.cache),
        !w.give(e, h).next_uploads().dead ==> w.give(e, h).next_uploads().state.cache == w.state.cache,
{
    hide(theorem::State::rule);
    step_give(w, e, h);
    now_uploads(w.give(e, h));
}

impl<R: Region> CutState<R> {
    /// Nothing changed but the word at `at`, which does not tell of cuts.
    pub(super) proof fn one_aside(&self, now: &Self, at: usize, value: u64)
        requires
            self.ready(), self.summed(self.words()), self.plane_fits(), self.is_aside(at as int), at < self.words().len(),
            now.words() == self.words().update(at as int, value), *now == (CutState { region: now.region, ..*self }),
        ensures
            now.region_in(now.words()) == self.region_in(self.words()), now.ready(), now.summed(now.words()), now.plane_fits(),
            forall|s: theorem::State| #[trigger] self.stands(s) ==> now.stands(s),
    {
        self.beside_cuts(now.words());
    }

    /// The words of the maps are the same, and so is what the maps cost.
    pub(super) proof fn same_weights(&self, now: &Self)
        requires
            self.laid_out(), self.maps.inner().wf(), now.blocks == self.blocks, self.region_in(self.words()).shape(), now.region_in(now.words()) == self.region_in(self.words()),
            forall|k: int| at::HEADER <= k < record_at(self.blocks as int, self.capacity as int) ==> #[trigger] now.words()[k] == self.words()[k],
        ensures
            forall|m: int| 0 <= m < MAPS ==> #[trigger] weight_of(maps_of(self.blocks as int), now.words(), m) == weight_of(maps_of(self.blocks as int), self.words(), m),
            ({ let r = self.region_in(self.words()); forall|d: int, h: model::Heir| r.held(d) && (h matches model::Heir::Cut(i) ==> r.held(i)) ==> #[trigger] now.heir_stays(d, h) == self.heir_stays(d, h) }),
    {
        maps_fit(self);
        let (m, r) = (maps_of(self.blocks as int), self.region_in(self.words()));
        assert forall|n: int| 0 <= n < MAPS implies #[trigger] weight_of(m, now.words(), n) == weight_of(m, self.words(), n) by {
            assert forall|i: int| 0 <= i < m.summary implies now.words()[#[trigger] m.at(n, i)] == self.words()[m.at(n, i)] by { in_maps(m, n, i); }
            weight_same(m, self.words(), now.words(), n, m.summary as int);
        }
        assert forall|d: int, h: model::Heir| r.held(d) && (h matches model::Heir::Cut(i) ==> r.held(i)) implies #[trigger] now.heir_stays(d, h) == self.heir_stays(d, h) by {
            assert(r.entry_right(d));
            if let model::Heir::Cut(i) = h { assert(r.entry_right(i)); }
        }
    }

    /// The region allows the store of `word`, which records entry `e`.
    pub(super) proof fn entry_recorded(&self, s: theorem::State, e: int, word: u64)
        requires
            self.rests(s), s.region.held(e), forall|v: Seq<u64>| #[trigger] self.abandoning(s, v, e) ==> (self.over_region().rule())(v),
            word == self.words()[at::ABANDONED as int] | ((e + 1) as u64) << 56,
        ensures (self.over_region().rule())(self.words().update(at::ABANDONED as int, word)), self.words()[at::ABANDONED as int] < 0xffff_ffff,
    {
        let v = self.words().update(at::ABANDONED as int, word);
        all_count(self.words()[at::ABANDONED as int]);
        pack_entry(self.words()[at::ABANDONED as int], e as u64);
        assert(but(self.words(), v, at::ABANDONED) =~= self.words());
        assert(self.abandoning(s, v, e));
    }

    /// Once it is recorded, the region allows all that it does while cuts
    /// come and go.
    pub(super) proof fn is_recorded(&self, now: &Self, s: theorem::State, e: int, word: u64)
        requires
            self.rests(s), s.region.held(e), forall|v: Seq<u64>| #[trigger] self.abandoning(s, v, e) ==> (self.over_region().rule())(v),
            word == self.words()[at::ABANDONED as int] | ((e + 1) as u64) << 56,
            now.words() == self.words().update(at::ABANDONED as int, word), *now == (CutState { region: now.region, ..*self }), now.beside_same(self),
        ensures now.stands(s), now.held_to(s), now.region_in(now.words()) == s.region, forall|d: int, h: model::Heir| s.region.held(d) && (h matches model::Heir::Cut(i) ==> s.region.held(i)) ==> #[trigger] now.heir_stays(d, h) == self.heir_stays(d, h),
    {
        self.one_aside(now, at::ABANDONED, word);
        self.same_weights(now);
        all_count(self.words()[at::ABANDONED as int]);
        pack_entry(self.words()[at::ABANDONED as int], e as u64);
        assert forall|v: Seq<u64>| #[trigger] now.keeps(s, v) implies (now.over_region().rule())(v) by {
            self.cuts_beside(v, but(self.words(), v, at::ABANDONED));
            assert(self.abandoning(s, v, e));
        }
    }

    /// The cut is gone, and the region allows the store that counts it. `mid`
    /// is the state after the entry was recorded.
    pub(super) proof fn may_count(&self, mid: &Self, now: &Self, s: theorem::State, e: int, word: u64)
        requires
            self.rests(s), s.region.held(e), self.words()[at::ABANDONED as int] < 0xffff_ffff, forall|v: Seq<u64>| #[trigger] self.abandoning(s, v, e) ==> (self.over_region().rule())(v),
            mid.words() == self.words().update(at::ABANDONED as int, word), *mid == (CutState { region: mid.region, ..*self }),
            ({ let w = self.on(s, Some(e), next_after(s.region, e)); now.went(mid, w.give_up(e, next_after(s.region, e)).state) && !w.give_up(e, next_after(s.region, e)).dead }),
        ensures (self.over_region().rule())(now.words().update(at::ABANDONED as int, (self.words()[at::ABANDONED as int] + 1) as u64)),
    {
        hide(theorem::State::rule);
        hide(World::give_up);
        hide(how_many);
        hide(theorem::Region::shape);
        let (a0, h) = (self.words()[at::ABANDONED as int], next_after(s.region, e));
        let (v, t) = (now.words().update(at::ABANDONED as int, (a0 + 1) as u64), self.on(s, Some(e), h).give_up(e, h).state);
        let b = but(self.words(), v, at::ABANDONED);
        rest_is_calm(s);
        may_give_next(s, e);
        given_up_leaves(self.on(s, Some(e), h), e, h);
        self.cuts_beside(now.words(), v);
        self.cuts_beside(now.words(), b);
        discards_keep(t, s.discards);
        assert(theorem::State { region: self.region_in(b), ..s } == theorem::State { discards: s.discards, ..t });
        assert forall|k: int| 0 <= k < b.len() && !self.tells(k) implies #[trigger] b[k] == self.words()[k] by { assert(now.words()[k] == mid.words()[k]); }
        assert(self.abandoning(s, v, e));
    }
}

/// `World::next_uploads` changes one phase at most, and leaves no cut waiting
/// while none is being uploaded.
pub(super) proof fn next_same(w: World)
    requires good(w), !w.next_uploads().dead,
    ensures ({
        let (r, r2) = (w.region(), w.next_uploads().region());
        &&& r2 == (theorem::Region { cuts: r2.cuts, ..r }) && forall|i: int| 0 <= i < theorem::most_held() ==> (#[trigger] r2.cuts[i]).number == r.cuts[i].number
        &&& r2.in_phase(theorem::Phase::Waiting) is Some ==> r2.in_phase(theorem::Phase::Uploading) is Some
    }),
{
    let (r, r2) = (w.region(), w.next_uploads().region());
    phase_found(r, theorem::Phase::Waiting);
    phase_found(r2, theorem::Phase::Waiting);
    phase_found(r2, theorem::Phase::Uploading);
    if let Some(i) = r.in_phase(theorem::Phase::Waiting) { assert(r2.held(i)); }
}

/// A cut that is given up leaves nothing over, and the others are there.
#[verifier::spinoff_prover]
pub(super) proof fn given_up_leaves(w: World, d: int, h: model::Heir)
    requires good(w), !w.dead, may_give(w.region(), d, h), !w.give_up(d, h).dead,
    ensures ({
        let w2 = w.give_up(d, h);
        &&& good(w2) && fewer(w.state, w2.state) && (nothing_left(w.state) ==> nothing_left(w2.state))
        &&& how_many(w2.region()) + 1 == how_many(w.region()) && forall|i: int| #[trigger] w2.region().held(i) == (w.region().held(i) && i != d)
    }),
{
    hide(World::give);
    hide(World::free_unneeded);
    hide(theorem::State::rule);
    hide(how_many);
    hide(in_use);
    hide(World::next_uploads);
    let (w1, w2, w3) = (w.give(d, h), w.give(d, h).next_uploads(), w.give_up(d, h));
    given_up_keeps(w, d, h);
    step_give(w, d, h);
    now_uploads(w1);
    step_free(w2, w.state.cache);
    given_less(w, w1, d, h);
    next_same(w1);
    same_many(w1.region(), w2.region());
    same_many(w2.region(), w3.region());
    freed(w2);
    if nothing_left(w.state) { holes_by_the_past(w.state); holes_by_the_past(w3.state); }
    assert(w3.region().cuts == w2.region().cuts && w3.region().count == w2.region().count);
    phase_found(w3.region(), theorem::Phase::Waiting);
    phase_found(w3.region(), theorem::Phase::Uploading);
    phase_found(w2.region(), theorem::Phase::Waiting);
    phase_found(w2.region(), theorem::Phase::Uploading);
    if let Some(j) = w3.region().in_phase(theorem::Phase::Waiting) { assert(w2.region().held(j)); assert(w3.region().held(w2.region().in_phase(theorem::Phase::Uploading)->0)); }
}

proof fn twin_given_up(w: World, w2: World, d: int, h: model::Heir)
    requires twins(w, w2),
    ensures twins(w.give_up(d, h), w2.give_up(d, h)),
{
    hide(World::give);
    hide(World::free_unneeded);
    twin_give(w, w2, d, h);
    twin_free(w.give(d, h).next_uploads(), w2.give(d, h).next_uploads());
}

/// `now` is the state before the store that counts the cut, and `last` the one
/// after it.
#[verifier::spinoff_prover]
pub(super) proof fn abandoned_right<R: Region>(before: &CutState<R>, now: &CutState<R>, last: &CutState<R>, s: theorem::State, e: int)
    requires
        before.rests(s), s.region.held(e), now.stands(before.after_abandon(s, e)), now.like(before, 0),
        before.beside(before.words(), but(before.words(), now.words(), at::ABANDONED)),
        !before.on(s, Some(e), next_after(s.region, e)).give_up(e, next_after(s.region, e)).dead,
        last.words() == now.words().update(at::ABANDONED as int, (before.words()[at::ABANDONED as int] + 1) as u64),
        *last == (CutState { region: last.region, ..*now }), last.beside_same(before),
    ensures
        last.went_without(before, 1), forall|s2: theorem::State| #[trigger] before.rests(s2) ==> last.rests(before.after_abandon(s2, e)),
{
    hide(nothing_left);
    hide(World::give_up);
    hide(theorem::State::rule);
    hide(tidy);
    hide(how_many);
    let (h, a0) = (next_after(s.region, e), before.words()[at::ABANDONED as int]);
    now.one_aside(last, at::ABANDONED, (a0 + 1) as u64);
    all_count(a0);
    all_count((a0 + 1) as u64);
    assert(but(before.words(), last.words(), at::ABANDONED) =~= but(before.words(), now.words(), at::ABANDONED));
    assert forall|k: int| 0 <= k < last.words().len() && !before.tells(k) && k != at::ABANDONED implies #[trigger] last.words()[k] == before.words()[k] by {
        assert(but(before.words(), last.words(), at::ABANDONED)[k] == before.words()[k]);
    }
    assert forall|s2: theorem::State| #[trigger] before.rests(s2) implies last.rests(before.after_abandon(s2, e)) by {
        let (w, w2) = (before.on(s, Some(e), h), before.on(s2, Some(e), h));
        rest_is_calm(s2);
        may_give_next(s2, e);
        twin_given_up(w, w2, e, h);
        given_up_leaves(w2, e, h);
        calm_rests(w2.give_up(e, h).state);
        newest_stays(before, last);
    }
}

// ---- a change ----

/// Block `b` is in the open map, and not noted there as discarded.
pub(super) open(super) spec fn wrote(s: theorem::State, b: int) -> bool {
    s.region.in_open(b) && !s.discards[s.region.open].contains(b)
}

/// So is each block in `s2` that was in `s`.
pub(super) open(super) spec fn still_wrote(s: theorem::State, s2: theorem::State) -> bool {
    forall|b: int| #![trigger wrote(s, b)] #![trigger wrote(s2, b)] wrote(s, b) ==> wrote(s2, b)
}

/// How a change, or the giving up of every cut, has gone so far: what there
/// was and what everything was as it began, what everything is now, and the
/// steps of the change up to `end`, from the first.
#[allow(dead_code, reason = "only proofs read it")]
#[verifier::reject_recursive_types(R)]
pub ghost struct Way<R: Region> {
    pub first: CutState<R>,
    pub s0: theorem::State,
    pub s: theorem::State,
    pub turns: Seq<Turn<R>>,
    pub start: Turn<R>,
    pub end: int,
}

impl<R: Region<Rest = Beside>> Way<R> {
    /// It has come to `now`.
    pub(super) open(super) spec fn is_at(self, now: &CutState<R>) -> bool {
        self.first.open_to(self.s0) && self.first.further(self.s0, now, self.s)
    }

    /// And the last of the steps is `last`.
    pub(super) open(super) spec fn leads_to(self, now: &CutState<R>, last: Turn<R>) -> bool {
        self.is_at(now) && last.at == *now && leads(self.turns, self.end, self.start, last)
    }

    /// It is the same change as `before`.
    pub(super) open(super) spec fn is_of(self, before: Self) -> bool {
        self == (Way { s: self.s, turns: self.turns, ..before })
    }

    /// One step more, after which everything is `s`.
    pub(super) proof fn on(self, before: &CutState<R>, now: &CutState<R>, s: theorem::State, was: Turn<R>, last: Turn<R>) -> (way: Way<R>)
        requires self.leads_to(before, was), last.at == *now, self.first.further(self.s0, now, s), was.goes_to(last, self.end),
        ensures way.leads_to(now, last), way.is_of(self), way.s == s,
    {
        hide(Turn::goes_to);
        let turns = self.turns.push(last);
        assert forall|i: int| 0 <= i < turns.len() - 1 implies #[trigger] follows(turns, self.end, i) by { if i < self.turns.len() - 1 { assert(follows(self.turns, self.end, i)); } }
        Way { s, turns, ..self }
    }

    /// The discards of blocks `from..to` went.
    pub(super) proof fn cleared(self, before: &CutState<R>, now: &CutState<R>, was: Turn<R>, from: int, to: int) -> (way: Way<R>)
        requires
            self.leads_to(before, was), now.plane_moved(before), was.first <= from <= to <= self.end,
            now.noted_discards() == alive(self.s, true).clear_written(from, to).state.discards,
        ensures
            way.leads_to(now, Turn { at: *now, ..was }), way.is_of(self), way.s.region == self.s.region, fewer(self.s, way.s),
            still_wrote(self.s, way.s), forall|b: int| from <= b < to && self.s.region.in_open(b) ==> #[trigger] wrote(way.s, b),
    {
        let s = alive(self.s, true).clear_written(from, to).state;
        before.forgets(now, self.s, from, to);
        self.first.further_cleared(self.s0, before, now, self.s, s.discards);
        self.on(before, now, alive(self.s, true).clear_written(from, to).state, was, Turn { at: *now, ..was })
    }

    /// All of the change is done.
    pub(super) proof fn is_done(self, now: &CutState<R>, first: int, end: int)
        requires self.is_at(now), forall|b: int| first <= b < end ==> #[trigger] wrote(self.s, b),
        ensures
            now.rests(self.s) && self.s.files == now.files(),
            forall|b: int| first <= b < end ==> #[trigger] now.region_in(now.words()).in_open(b) && !now.noted_open(b),
    {
        assert forall|b: int| first <= b < end implies #[trigger] now.region_in(now.words()).in_open(b) && !now.noted_open(b) by { assert(wrote(self.s, b)); }
    }

    /// What a change of the plane, or a part, asks for.
    pub(super) proof fn plane_ready(self, now: &CutState<R>)
        requires self.is_at(now), now.maps.inner().wf(),
        ensures now.plane_is(alive(self.s, true)), self.s.region.shape(), now.ready(), now.blocks == self.first.blocks, self.s.region == now.region_in(now.words()),
    {
    }

    pub(super) proof fn went_on(self, before: &CutState<R>, now: &CutState<R>, was: Turn<R>, last: Turn<R>) -> (way: Way<R>)
        requires
            self.leads_to(before, was), last.first == was.first, was.failed is None, was.next < self.end, before.fits(was.next, part_to(was.next, self.end)), last.at == *now, now.ready(), now.rule_beside(), was.calls.is_prefix_of(last.calls),
            now.went_on(before, was.next, part_to(was.next, self.end), last.next, more(was.calls, last.calls)),
            if last.failed is None { last.next == part_to(was.next, self.end) } else { last.failed == Some(last.next) && before.seen(before.words()).planned(was.next, part_to(was.next, self.end), last.next) },
        ensures
            way.leads_to(now, last), way.is_of(self), before.still_open(now), how_many(now.region_in(now.words())) == how_many(before.region_in(before.words())),
            forall|b: int| was.next <= b < last.next ==> #[trigger] now.region_in(now.words()).in_open(b), still_wrote(self.s, way.s),
    {
        hide(leads);
        hide(CutState::rests);
        hide(how_many);
        self.first.further_part(self.s0, before, now, self.s, was.next, part_to(was.next, self.end), last.next, more(was.calls, last.calls));
        self.on(before, now, now.now(self.s), was, last)
    }
}

/// A record of a copy that a held cut reads by.
pub(super) open(super) spec fn is_new(s: theorem::State, record: theorem::Record) -> bool {
    exists|i: int| #[trigger] s.region.held(i) && record.lo <= s.region.cuts[i].number < record.hi && s.reads(i, record.block->0)
}

impl<R: Region<Rest = Beside>> CutState<R> {
    /// A change that began with this, where everything was as `s0` says, has
    /// come to `now` and `s`.
    pub(super) open(super) spec fn further(&self, s0: theorem::State, now: &Self, s: theorem::State) -> bool {
        &&& self.rests(s0) && s0.files == self.files() && now.rests(s) && s.files == now.files() && s.past == s0.past
        &&& now.like(self, 0) && now.over_region().rest().allows == self.over_region().rest().allows && now.files() == (Files { copies: now.files().copies, ..self.files() })
        &&& self.beside(self.words(), but(self.words(), now.words(), at::ABANDONED))
        &&& now.words()[at::ABANDONED as int] + how_many(s.region) == self.words()[at::ABANDONED as int] + how_many(s0.region)
        &&& forall|i: int| #[trigger] s.region.held(i) ==> s0.region.held(i)
        &&& s.region.count == s0.region.count && s.region.whole == s0.region.whole
        &&& now.rule_beside() && now.ready() && now.plane_fits() && s.region == now.region_in(now.words())
    }

    /// What was in the open map is there still.
    pub(super) open(super) spec fn still_open(&self, now: &Self) -> bool {
        forall|b: int| self.region_in(self.words()).in_open(b) ==> #[trigger] now.region_in(now.words()).in_open(b)
    }

    pub(super) proof fn sets_out(&self, start: Turn<R>, end: int) -> (way: Way<R>)
        requires self.may_change(), self.rule_beside(), start.at == *self,
        ensures way.leads_to(self, start), way.first == *self, way.start == start, way.end == end,
    {
        let s = choose|s: theorem::State| #[trigger] self.rests(s) && s.files == self.files() && self.open_to(s);
        self.begins_at(s);
        Way { first: *self, s0: s, s, turns: seq![start], start, end }
    }

    pub(super) proof fn begins_at(&self, s0: theorem::State)
        requires self.rests(s0), s0.files == self.files(), self.rule_beside(),
        ensures self.further(s0, self, s0),
    {
        assert(but(self.words(), self.words(), at::ABANDONED) =~= self.words());
    }

    /// The discards of blocks `from..to` went, and nothing else did.
    pub(super) proof fn forgets(&self, now: &Self, s: theorem::State, from: int, to: int)
        requires self.rests(s), now.plane_moved(self), now.noted_discards() == alive(s, true).clear_written(from, to).state.discards,
        ensures
            now.forgot(self, from, to), fewer(s, alive(s, true).clear_written(from, to).state),
            forall|b: int| from <= b < to ==> !#[trigger] alive(s, true).clear_written(from, to).state.discards[s.region.open].contains(b),
    {
        hide(theorem::State::rule);
        assert forall|s2: theorem::State| #[trigger] self.rests(s2) implies now.rests(alive(s2, true).clear_written(from, to).state) by {
            rest_is_calm(s2);
            step_clear(alive(s2, true), from, to);
            calm_rests(alive(s2, true).clear_written(from, to).state);
            still_in_use(s2, alive(s2, true).clear_written(from, to).state);
            newest_stays(self, now);
        }
        rest_is_calm(s);
        step_clear(alive(s, true), from, to);
    }

    /// Only the plane changed, and `d` is what it notes.
    pub(super) proof fn further_cleared(&self, s0: theorem::State, before: &Self, now: &Self, s: theorem::State, d: Seq<ISet<int>>)
        requires self.further(s0, before, s), now.plane_moved(before), now.rests(theorem::State { discards: d, ..s }),
        ensures self.further(s0, now, theorem::State { discards: d, ..s }),
    {
    }

    /// Words that a step from `now` may leave are such as a change may leave,
    /// if they keep the rule with the cuts that `now` has.
    proof fn allows_all(&self, s0: theorem::State, now: &Self, s: theorem::State, f: Files, v: Seq<u64>)
        requires
            self.open_to(s0), self.further(s0, now, s), f == (Files { copies: f.copies, ..s.files }), now.keeps(theorem::State { files: f, ..s }, but(now.words(), v, at::ABANDONED)),
            v.len() == now.words().len(),
            ({
                let (a0, a) = (now.words()[at::ABANDONED as int], v[at::ABANDONED as int]);
                if open_of(a) == 0 { a + how_many(now.region_in(v)) == a0 + how_many(s.region) } else { a0 <= count_of(a) < a0 + how_many(s.region) && s.region.held(open_of(a) - 1) }
            }),
        ensures (now.over_region().rest().allows)(f, v),
    {
        hide(theorem::State::rule);
        hide(how_many);
        let (t, b, b2) = (theorem::State { files: f, ..s0 }, but(self.words(), v, at::ABANDONED), but(now.words(), v, at::ABANDONED));
        self.cuts_beside(b2, b);
        now.cuts_beside(b, b2);
        now.cuts_beside(b, v);
        discards_keep(theorem::State { region: now.region_in(b2), files: f, ..s }, s0.discards);
        assert(theorem::State { region: self.region_in(b), ..t } == theorem::State { discards: s0.discards, region: now.region_in(b2), files: f, ..s });
        assert forall|k: int| 0 <= k < b.len() && !self.tells(k) && !(is_of_entry(k) && !self.region_in(b).held(entry_of(k))) implies #[trigger] b[k] == self.words()[k] by {
            assert(but(self.words(), now.words(), at::ABANDONED)[k] == self.words()[k]);
            assert(k != at::ABANDONED ==> b2[k] == now.words()[k]);
        }
        assert(how_many(s.region) <= how_many(s0.region)) by { reveal(how_many); assert(forall|i: int| 0 <= i < 3 ==> (#[trigger] s.region.held(i) ==> s0.region.held(i))); }
        assert(self.abandons(t, v));
    }

    pub(super) proof fn allows_giving_up(&self, s0: theorem::State, now: &Self, s: theorem::State, e: int)
        requires self.open_to(s0), self.further(s0, now, s), s.region.held(e),
        ensures now.may_abandon(e),
    {
        hide(theorem::State::rule);
        hide(nothing_left);
        assert forall|v: Seq<u64>| #[trigger] now.abandoning(s, v, e) implies (now.over_region().rule())(v) by {
            let b = but(now.words(), v, at::ABANDONED);
            now.cuts_beside(b, v);
            all_count(now.words()[at::ABANDONED as int]);
            all_count((now.words()[at::ABANDONED as int] + 1) as u64);
            if open_of(v[at::ABANDONED as int]) == 0 { one_less(s.region, now.region_in(v), e); }
            assert(theorem::State { files: s.files, ..s } == s);
            self.allows_all(s0, now, s, s.files, v);
        }
    }

    pub(super) proof fn further_without(&self, s0: theorem::State, before: &Self, now: &Self, s: theorem::State, e: int)
        requires self.further(s0, before, s), s.region.held(e), now.went_without(before, 1), forall|s2: theorem::State| #[trigger] before.rests(s2) ==> now.rests(before.after_abandon(s2, e)),
        ensures
            self.further(s0, now, before.after_abandon(s, e)), fewer(s, before.after_abandon(s, e)), now.gave_up(before, e), before.still_open(now),
            how_many(now.region_in(now.words())) < how_many(before.region_in(before.words())),
    {
        hide(theorem::State::rule);
        hide(nothing_left);
        hide(World::give_up);
        hide(how_many);
        hide(tidy);
        let (h, w) = (next_after(s.region, e), before.on(s, Some(e), next_after(s.region, e)));
        rest_is_calm(s);
        may_give_next(s, e);
        given_up_alive(w, e, h);
        given_up_leaves(w, e, h);
        assert forall|k: int| 0 <= k < now.words().len() && !self.tells(k) implies #[trigger] but(self.words(), now.words(), at::ABANDONED)[k] == self.words()[k] by {
            assert(but(self.words(), before.words(), at::ABANDONED)[k] == self.words()[k]);
            assert(but(before.words(), now.words(), at::ABANDONED)[k] == before.words()[k]);
        }
    }

    // ---- a part of it, and a bit ----

    pub(super) proof fn allows_part(&self, s0: theorem::State, now: &Self, s: theorem::State, from: int, to: int)
        requires self.open_to(s0), self.further(s0, now, s),
        ensures forall|v: Seq<u64>, f: Files, fail: int, slot: spec_fn(int) -> int, reached: spec_fn(int) -> nat|
            #[trigger] now.changing(now.words(), now.files(), from, to, v, f, fail, slot, reached) ==> (now.over_region().rest().allows)(f, v),
    {
        hide(theorem::State::rule);
        hide(nothing_left);
        assert forall|v: Seq<u64>, f: Files, fail: int, slot: spec_fn(int) -> int, reached: spec_fn(int) -> nat|
            #[trigger] now.changing(now.words(), now.files(), from, to, v, f, fail, slot, reached) implies (now.over_region().rest().allows)(f, v) by {
            a_change_keeps_the_rule(now, now.words(), s, from, to, v, f, fail, slot, reached);
            self.allows_framed(s0, now, s, f, v);
        }
    }

    proof fn allows_framed(&self, s0: theorem::State, now: &Self, s: theorem::State, f: Files, v: Seq<u64>)
        requires
            self.open_to(s0), self.further(s0, now, s), f == (Files { copies: f.copies, ..s.files }), now.framed(now.words(), v), now.region_in(v).cuts == s.region.cuts,
            now.region_in(v).count == s.region.count, (theorem::State { region: now.region_in(v), files: f, ..s }).rule(),
        ensures (now.over_region().rest().allows)(f, v),
    {
        hide(theorem::State::rule);
        hide(nothing_left);
        let b = but(now.words(), v, at::ABANDONED);
        now.framed_is_beside(v);
        assert(b =~= v);
        assert(v[at::ABANDONED as int] == now.words()[at::ABANDONED as int]);
        same_many(s.region, now.region_in(v));
        self.allows_all(s0, now, s, f, v);
    }

    pub(super) proof fn allows_bit(&self, s0: theorem::State, now: &Self, s: theorem::State, b: int)
        requires self.open_to(s0), self.further(s0, now, s), !now.is_read(b),
        ensures forall|v: Seq<u64>, reached: spec_fn(int) -> nat| #[trigger] now.setting(now.words(), v, b, b + 1, reached) ==> (now.over_region().rule())(v),
    {
        hide(theorem::State::rule);
        hide(nothing_left);
        assert forall|v: Seq<u64>, reached: spec_fn(int) -> nat| #[trigger] now.setting(now.words(), v, b, b + 1, reached) implies (now.over_region().rule())(v) by {
            now.bit_keeps(s, b, v, reached);
            self.allows_framed(s0, now, s, s.files, v);
        }
    }

    /// The bit of a block that no cut reads may be set.
    proof fn bit_keeps(&self, s: theorem::State, b: int, v: Seq<u64>, reached: spec_fn(int) -> nat)
        requires self.rests(s), !self.is_read(b), self.setting(self.words(), v, b, b + 1, reached),
        ensures (theorem::State { region: self.region_in(v), ..s }).rule(),
    {
        assert forall|c: int| #[trigger] unset(s.region, b, b + 1).contains(c) implies may_set(s, c) by {
            assert forall|i: int| #[trigger] s.region.held(i) && s.carries(i, c) implies s.region.covered(i, c) by {
                let j = choose|j: int| #[trigger] s.region.held(j) && s.region.cuts[j].number <= s.region.cuts[i].number && s.reads(j, c);
                assert(self.seen(self.words()).reads(j, b));
            }
        }
        bits_keep(s, unset(s.region, b, b + 1), reached);
    }

    pub(super) proof fn further_bit(&self, s0: theorem::State, before: &Self, now: &Self, s: theorem::State, b: int)
        requires
            self.further(s0, before, s), !before.is_read(b), now.ready(), now.as_it_was(before), now.beside_same(before),
            before.setting(before.words(), now.words(), b, b + 1, done()),
        ensures
            self.further(s0, now, now.now(s)), now.region_in(now.words()).in_open(b), before.still_open(now), how_many(now.region_in(now.words())) == how_many(s.region),
            forall|s2: theorem::State| #[trigger] before.rests(s2) && s2.files == before.files() ==> now.rests(now.now(s2)),
    {
        hide(theorem::State::rule);
        hide(nothing_left);
        assert forall|s2: theorem::State| #[trigger] before.rests(s2) && s2.files == before.files() implies now.rests(now.now(s2)) by {
            before.bit_keeps(s2, b, now.words(), done());
            before.goes_into_rest(now, s2);
        }
        before.goes_into_rest(now, s);
        self.further_framed(s0, before, now, s);
        assert(unset(s.region, b, b + 1).contains(b) || s.region.in_open(b));
    }

    /// Only maps, records and copies changed.
    proof fn further_framed(&self, s0: theorem::State, before: &Self, now: &Self, s: theorem::State)
        requires
            self.further(s0, before, s), now.as_it_was(before), before.framed(before.words(), now.words()), now.rests(now.now(s)), now.rule_beside(),
            now.over_region().rest().allows == before.over_region().rest().allows, now.files() == (Files { copies: now.files().copies, ..before.files() }),
            now.region_in(now.words()).cuts == s.region.cuts, now.region_in(now.words()).count == s.region.count, now.region_in(now.words()).whole == s.region.whole,
        ensures self.further(s0, now, now.now(s)), how_many(now.region_in(now.words())) == how_many(s.region),
    {
        hide(theorem::State::rule);
        hide(nothing_left);
        before.framed_is_beside(now.words());
        same_many(s.region, now.region_in(now.words()));
        assert forall|k: int| 0 <= k < now.words().len() && !self.tells(k) implies #[trigger] but(self.words(), now.words(), at::ABANDONED)[k] == self.words()[k] by {
            assert(but(self.words(), before.words(), at::ABANDONED)[k] == self.words()[k]);
        }
    }

    /// A part or a bit, once it is done, leaves everything at rest.
    proof fn goes_into_rest(&self, now: &Self, s: theorem::State)
        requires
            self.rests(s), s.files == self.files(), now.ready(), now.as_it_was(self), self.framed(self.words(), now.words()), now.now(s).rule(),
            ({
                let (r, r2) = (s.region, now.region_in(now.words()));
                &&& r2 == (theorem::Region { maps: r2.maps, records: r2.records, ..r }) && r2.maps.len() == r.maps.len() && r2.records.len() == r.records.len()
                &&& forall|m: int| 0 <= m < MAPS && m != r.open ==> #[trigger] r2.maps[m] == r.maps[m]
                &&& forall|k: int| 0 <= k < r.records.len() && (#[trigger] r2.records[k]).block is Some && r2.records[k] != r.records[k] ==> is_new(s, r2.records[k])
            }),
        ensures now.rests(now.now(s)),
    {
        hide(theorem::State::rule);
        let (s2, r, r2) = (now.now(s), s.region, now.region_in(now.words()));
        self.framed_is_beside(now.words());
        assert(s2.cache == s.cache);
        assert(forall|i: int| #[trigger] r2.held(i) == r.held(i));
        assert forall|i: int, b: int| r.held(i) implies #[trigger] s2.reads(i, b) == s.reads(i, b) by { assert(r.entry_right(i)); }
        assert forall|m: int| 0 <= m < MAPS && !#[trigger] r2.named(m) implies s2.clean(m) by { named_same(r, r2, m); assert(s.clean(m)); }
        assert forall|b: int| #[trigger] s2.free_in(r2.open, r2.also, s2.past.free, b) by { assert(s.free_in(r.open, r.also, s.past.free, b)); }
        assert forall|i: int, b: int| r2.held(i) implies #[trigger] s2.free_in(r2.cuts[i].first, r2.cuts[i].also, s2.instant(i).free, b) by { assert(s.free_in(r.cuts[i].first, r.cuts[i].also, s.instant(i).free, b)); }
        assert forall|k: int| 0 <= k < r2.records.len() && r2.records[k].block is Some implies #[trigger] s2.needed(k, s2.cache) by {
            let (b, t) = (r2.records[k].block->0, theorem::State { cache: s2.cache, ..s2 });
            if r2.records[k] == r.records[k] { assert(s.needed(k, s.cache)); }
            let i = choose|i: int| #[trigger] r.held(i) && r2.records[k].lo <= r.cuts[i].number < r2.records[k].hi && s.reads(i, b);
            assert(r2.held(i) && r2.records_for(k, b, r2.cuts[i].number) && s2.reads(i, b) && t == s2);
        }
        holes_by_the_past(s);
        holes_by_the_past(s2);
        newest_stays(self, now);
        same_many(r, r2);
    }

    pub(super) proof fn further_part(&self, s0: theorem::State, before: &Self, now: &Self, s: theorem::State, from: int, to: int, fail: int, calls: Seq<Call>)
        requires self.further(s0, before, s), now.ready(), now.went_on(before, from, to, fail, calls), now.rule_beside(),
        ensures
            self.further(s0, now, now.now(s)), before.still_open(now), how_many(now.region_in(now.words())) == how_many(s.region),
            forall|b: int| from <= b < fail ==> #[trigger] now.region_in(now.words()).in_open(b),
            forall|s2: theorem::State| #[trigger] before.rests(s2) && s2.files == before.files() ==> now.rests(now.now(s2)),
    {
        hide(theorem::State::rule);
        hide(nothing_left);
        let slot = choose|slot: spec_fn(int) -> int| #[trigger] before.changed(before.words(), before.files(), from, to, now.words(), now.files(), fail, slot) && before.called(from, to, fail, slot, calls);
        assert forall|s2: theorem::State| #[trigger] before.rests(s2) && s2.files == before.files() implies now.rests(now.now(s2)) by {
            a_change_keeps_the_rule(before, before.words(), s2, from, to, now.words(), now.files(), fail, slot, done());
            before.new_records(now, s2, from, to, fail, slot);
            before.goes_into_rest(now, s2);
        }
        self.further_framed(s0, before, now, s);
        assert forall|b: int| from <= b < fail implies #[trigger] now.region_in(now.words()).in_open(b) by { assert(unset(s.region, from, fail).contains(b) || s.region.in_open(b)); }
    }

    /// The records that a part makes are each of a copy that a cut needs.
    proof fn new_records(&self, now: &Self, s: theorem::State, from: int, to: int, fail: int, slot: spec_fn(int) -> int)
        requires self.rests(s), self.changed(self.words(), self.files(), from, to, now.words(), now.files(), fail, slot),
        ensures ({
            let (r, r2) = (s.region, self.region_in(now.words()));
            forall|k: int| 0 <= k < r.records.len() && (#[trigger] r2.records[k]).block is Some && r2.records[k] != r.records[k] ==> is_new(s, r2.records[k])
        }),
    {
        let (r, r2, t) = (s.region, self.region_in(now.words()), self.seen(self.words()));
        assert forall|k: int| 0 <= k < r.records.len() && (#[trigger] r2.records[k]).block is Some && r2.records[k] != r.records[k] implies is_new(s, r2.records[k]) by {
            let b = t.copied_to(from, to, slot, k)->0;
            assert(t.planned(from, to, b));
            lemma_newest(r, |i: int| r.in_cut(i, b));
            let i = match r.newest(|i: int| r.in_cut(i, b)) { Some(i) => i, None => choose|i: int| #[trigger] r.held(i) && t.reads(i, b) };
            assert(r.held(i) && t.reads(i, b) && r.entry_right(i));
            assert(s.reads(i, b));
        }
    }
}

// ---- the whole volume counts as changed ----

impl<R: Region<Rest = Beside>> CutState<R> {
    /// Blocks were put in the open map with no cut held, and then perhaps the
    /// whole volume was marked. `before` is the state with no cut, `s` what it
    /// was, and `first` the one with all of them.
    pub(super) open(super) spec fn opened(&self, before: &Self, v: Seq<u64>, blocks: ISet<int>, whole: nat) -> bool {
        let r = before.region_in(before.words());
        &&& v.len() == before.words().len() && before.summed(v) && before.region_in(v) == (theorem::Region { whole, ..r.setting(blocks, done()) })
        &&& forall|k: int| 0 <= k < v.len() && !before.tells(k) && k != at::WHOLE ==> #[trigger] v[k] == before.words()[k]
        &&& forall|i: int| 0 <= i < before.capacity ==> v[#[trigger] record_at(before.blocks as int, i)] == before.words()[record_at(before.blocks as int, i)]
    }

    #[verifier::spinoff_prover]
    pub(super) proof fn allows_opened(&self, s0: theorem::State, before: &Self, s: theorem::State, v: Seq<u64>, blocks: ISet<int>, whole: nat)
        requires
            self.further(s0, before, s), s.region.none_held(), before.opened(before, v, blocks, whole), whole == s.region.whole || whole == s.region.count + 1,
            whole != s.region.whole ==> s.cache ==> forall|b: int| #[trigger] s.files.present.contains(b) ==> blocks.contains(b),
        ensures self.starting_over(theorem::State { files: s.files, ..s0 }, v), (theorem::State { region: before.region_in(v), ..s }).rule(),
    {
        hide(nothing_left);
        hide(tidy);
        hide(theorem::State::rule);
        rest_is_calm(s);
        bits_keep(s, blocks, done());
        let s1 = theorem::State { region: s.region.setting(blocks, done()), ..s };
        assert forall|i: int| !#[trigger] s1.region.held(i) by { assert(!s.region.held(i)); }
        if whole != s.region.whole { whole_keeps(s1); } else { assert(s1.region == theorem::Region { whole, ..s1.region }); }
        discards_keep(theorem::State { region: before.region_in(v), ..s }, s0.discards);
        assert forall|k: int| 0 <= k < v.len() && !self.tells(k) && k != at::ABANDONED && k != at::WHOLE implies #[trigger] v[k] == self.words()[k] by {
            assert(but(self.words(), before.words(), at::ABANDONED)[k] == self.words()[k]);
        }
        assert(how_many(s.region) == 0);
    }

    /// A range is being put in the open map.
    pub(super) proof fn range_put(&self, before: &Self, v: Seq<u64>, blocks: ISet<int>, first: int, end: int) -> (some: ISet<int>)
        requires
            before.laid_out(), before.maps.inner().wf(), self.laid_out(), self.as_it_was(before), before.opened(before, self.words(), blocks, before.region_in(before.words()).whole), 0 <= before.region_in(before.words()).open < MAPS,
            maps_of(self.blocks as int).inserting_range(self.words(), v, before.region_in(before.words()).open, first, end), 0 <= first, end <= self.blocks,
        ensures
            before.opened(before, v, some, before.region_in(before.words()).whole), forall|b: int| #[trigger] some.contains(b) ==> blocks.contains(b) || first <= b < end,
            maps_of(self.blocks as int).inserted_range(self.words(), v, before.region_in(before.words()).open, first, end) ==> some == blocks.union(ISet::new(|b: int| first <= b < end)),
    {
        maps_fit(before);
        let (m, v0, n) = (maps_of(self.blocks as int), self.words(), before.region_in(before.words()).open);
        or_zero();
        assert forall|i: int| 0 <= i < m.bits implies #[trigger] m.noted(v, n, i) by { assert(m.noted(v0, n, i)); }
        before.maps_changed(v0, v, n, n);
        let (r0, r1, r) = (before.region_in(before.words()), before.region_in(v0), before.region_in(v));
        let some = blocks.union(ISet::new(|b: int| first <= b < end && r.has(n, b)));
        assert forall|b: int| 0 <= b < self.blocks implies #[trigger] r.has(n, b) == (r1.has(n, b) || some.contains(b)) by {
            let (x, y) = (m.word_of(v0, n, b / 64), m.word_of(v, n, b / 64));
            assert(y == x || y == x | range_mask(b / 64, first, end));
            range_bit(x, first, end, b);
            assert(r.has(n, b) == m.has(v, n, b) && r1.has(n, b) == m.has(v0, n, b));
            assert(r1.has(n, b) == (r0.has(n, b) || blocks.contains(b)));
        }
        assert forall|b: int| r.maps[n].contains(b) == #[trigger] r0.setting(some, done()).maps[n].contains(b) by {
            assert(r1.maps[n].contains(b) == (r0.maps[n].contains(b) || blocks.contains(b)));
            if 0 <= b < self.blocks { assert(r.has(n, b) == (r1.has(n, b) || some.contains(b))); } else { assert(!r1.has(n, b) && !r.has(n, b)); }
        }
        assert(r.maps[n] =~= r0.setting(some, done()).maps[n]);
        assert(r.maps =~= r0.setting(some, done()).maps);
        if m.inserted_range(v0, v, n, first, end) {
            assert forall|b: int| first <= b < end && 0 <= b implies r.has(n, b) by { assert(m.has(v, n, b)); }
            assert(some =~= blocks.union(ISet::new(|b: int| first <= b < end)));
        }
        some
    }

    pub(super) proof fn none_opened(&self)
        requires self.laid_out(), self.summed(self.words()),
        ensures self.opened(self, self.words(), ISet::empty(), self.region_in(self.words()).whole),
    {
        let r = self.region_in(self.words());
        assert(r.setting(ISet::empty(), done()).maps =~= r.maps) by { assert(r.setting(ISet::empty(), done()).maps[r.open] =~= r.maps[r.open]); }
    }

    pub(super) proof fn opened_still(&self, now: &Self, blocks: ISet<int>)
        requires self.ready(), *now == (CutState { region: now.region, ..*self }), self.opened(self, now.words(), blocks, self.region_in(self.words()).whole),
        ensures now.laid_out(), at::WHOLE < now.words().len(), count_of(now.words()[at::COUNT as int]) == self.region_in(self.words()).count, 0 <= self.region_in(self.words()).open < MAPS,
    {
        maps_fit(self);
        assert(now.region_in(now.words()).count == self.region_in(self.words()).count);
    }

    /// The whole volume is marked.
    pub(super) proof fn marked_whole(&self, v: Seq<u64>, blocks: ISet<int>, epoch: u64)
        requires self.laid_out(), self.maps.inner().wf(), self.opened(self, v, blocks, self.region_in(self.words()).whole),
        ensures self.opened(self, v.update(at::WHOLE as int, epoch), blocks, epoch as nat),
    {
        maps_fit(self);
        self.header_changed(v, v.update(at::WHOLE as int, epoch));
        assert(self.region_in(v.update(at::WHOLE as int, epoch)).cuts =~= self.region_in(v).cuts);
    }

    /// And that is what was to be done. `before` is `self` without its
    /// discards.
    pub(super) proof fn started(&self, before: &Self, now: &Self, s: theorem::State, present: Seq<(u64, u64)>, blocks: ISet<int>)
        requires
            self.rests(s), s.files == self.files(), s.region.none_held(), *before == (CutState { discards: None, ..*self }), *now == (CutState { region: now.region, ..*before }), now.beside_same(self),
            before.opened(before, now.words(), blocks, s.region.count + 1), blocks == ISet::new(|b: int| in_ranges(self.blocks as int, present, b)),
            s.cache ==> forall|b: int| #[trigger] s.files.present.contains(b) ==> blocks.contains(b),
        ensures now.started_over(self, present),
    {
        hide(nothing_left);
        assert forall|s2: theorem::State| #[trigger] self.rests(s2) && s2.files == self.files() implies now.rests(theorem::State {
            region: now.region_in(now.words()), discards: Seq::new(MAPS as nat, |m: int| ISet::empty()), ..s2 }) by { self.starts_over(before, now, s2, blocks); }
    }

    proof fn starts_over(&self, before: &Self, now: &Self, s: theorem::State, blocks: ISet<int>)
        requires
            self.rests(s), s.files == self.files(), s.region.none_held(), *before == (CutState { discards: None, ..*self }), *now == (CutState { region: now.region, ..*before }),
            before.opened(before, now.words(), blocks, s.region.count + 1), s.cache ==> forall|b: int| #[trigger] s.files.present.contains(b) ==> blocks.contains(b),
        ensures now.rests(theorem::State { region: now.region_in(now.words()), discards: Seq::new(MAPS as nat, |m: int| ISet::empty()), ..s }),
    {
        let none = Seq::new(MAPS as nat, |m: int| ISet::<int>::empty());
        let (r, s1) = (s.region, theorem::State { region: s.region.setting(blocks, done()), ..s });
        let s2 = theorem::State { region: now.region_in(now.words()), discards: none, ..s };
        rest_is_calm(s);
        bits_keep(s, blocks, done());
        assert forall|i: int| !#[trigger] s1.region.held(i) && !s2.region.held(i) by { assert(!r.held(i)); }
        whole_keeps(s1);
        discards_keep(theorem::State { region: s2.region, ..s }, none);
        emptied(s, s2);
        calm_rests(s2);
        holes_by_the_past(s);
        holes_by_the_past(s2);
        phase_found(s2.region, theorem::Phase::Waiting);
        same_many(r, s2.region);
        none_noted(self.blocks as int);
        assert forall|k: int| 0 <= k < r.records.len() && #[trigger] r.records[k].block is Some implies false by { assert(s.needed(k, s.cache)); }
    }
}

/// `in_ranges` of one range more.
pub(super) proof fn one_range_more(blocks: int, ranges: Seq<(u64, u64)>, j: int)
    requires 0 <= j < ranges.len(),
    ensures forall|b: int| #[trigger] in_ranges(blocks, ranges.take(j + 1), b) == (in_ranges(blocks, ranges.take(j), b) || (b < blocks && ranges[j].0 <= b < ranges[j].0 + ranges[j].1)),
{
    let (one, more) = (ranges.take(j), ranges.take(j + 1));
    assert forall|b: int| #[trigger] in_ranges(blocks, more, b) == (in_ranges(blocks, one, b) || (b < blocks && ranges[j].0 <= b < ranges[j].0 + ranges[j].1)) by {
        if in_ranges(blocks, one, b) { let k = choose|k: int| 0 <= k < j && (#[trigger] one[k]).0 <= b < one[k].0 + one[k].1; assert(more[k] == one[k]); }
        if in_ranges(blocks, more, b) { let k = choose|k: int| 0 <= k < j + 1 && (#[trigger] more[k]).0 <= b < more[k].0 + more[k].1; assert(k < j ==> one[k] == more[k]); }
        assert(more[j] == ranges[j]);
    }
}

/// The cut that is given up is gone, and nobody died.
proof fn given_up_alive(w: World, d: int, h: model::Heir)
    requires good(w), !w.dead, w.steps >= 20, may_give(w.region(), d, h),
    ensures !w.give_up(d, h).dead,
{
    hide(theorem::State::rule);
    step_give(w, d, h);
}

/// A block that is to be copied is needed by a cut.
pub(super) proof fn some_held<R: Region>(state: &CutState<R>, from: int, to: int)
    requires exists|blocks: Seq<int>| state.crowded(from, to, blocks),
    ensures !state.region_in(state.words()).none_held(),
{
    let blocks = choose|blocks: Seq<int>| state.crowded(from, to, blocks);
    let r = state.region_in(state.words());
    assert(state.seen(state.words()).planned(from, to, blocks[0]));
    lemma_newest(r, |i: int| r.in_cut(i, blocks[0]));
}

/// The list of the cuts begins with the oldest and ends with the newest.
pub(super) proof fn ends_of_list(holds: Seq<Held>, r: theorem::Region)
    requires lists_cuts(holds, r),
    ensures (holds.len() == 0) == r.none_held(), holds.len() > 0 ==> r.is_oldest(holds[0].entry as int) && r.is_last(holds.last().entry as int),
{
    if holds.len() > 0 {
        assert(holds[0].is_cut(r) && holds.last().is_cut(r));
        assert forall|e: int| #[trigger] r.held(e) implies holds[0].number <= r.cuts[e].number <= holds.last().number by {
            let j = choose|j: int| 0 <= j < holds.len() && (#[trigger] holds[j]).entry == e;
            assert(holds[j].is_cut(r));
        }
    }
}

// ---- in the words of the rules ----

/// **A death while a cut is given up** (P27): what a start takes up, with
/// every held cut whole, and the cut counts exactly if it is gone.
proof fn a_death_while_a_cut_is_given_up<R: Region>(state: &CutState<R>, s: theorem::State, v: Seq<u64>, e: int)
    requires state.rests(s), s.region.held(e), state.abandoning(s, v, e),
    ensures
        (theorem::State { region: state.region_in(v), ..s }).rule(),
        state.abandoned_in(v) == state.abandoned_in(state.words()) + if state.region_in(v).held(e) { 0int } else { 1 },
{
    hide(theorem::State::rule);
    state.cuts_beside(but(state.words(), v, at::ABANDONED), v);
    all_count(state.words()[at::ABANDONED as int]);
    all_count(v[at::ABANDONED as int]);
}

/// **No cut goes in a change but for the bound or a failed copy** (P13, P14,
/// P45): the oldest where copies do not fit, and the newest where one failed
/// for a block that some held cut reads.
proof fn a_cut_goes_in_a_change_for_a_reason<R: Region<Rest = Beside>>(turn: Turn<R>, after: Turn<R>, end: int, s: theorem::State, e: int)
    requires
        turn.goes_to(after, end), turn.at.rests(s), turn.at.region_in(turn.at.words()).held(e), !after.at.region_in(after.at.words()).held(e),
    ensures ({
        let r = turn.at.region_in(turn.at.words());
        ||| turn.failed is None && r.is_oldest(e) && exists|blocks: Seq<int>| turn.at.crowded(turn.next, part_to(turn.next, end), blocks)
        ||| turn.failed matches Some(f) && r.is_last(e) && turn.at.is_read(f)
    }),
{
    hide(nothing_left);
    hide(theorem::State::rule);
    hide(World::give_up);
    hide(tidy);
    let (a, b) = (turn.at, after.at);
    assert forall|d: int| #[trigger] a.region_in(a.words()).held(d) && b.gave_up(&a, d) implies d == e by {
        let (h, w) = (next_after(s.region, d), a.on(s, Some(d), next_after(s.region, d)));
        rest_is_calm(s);
        may_give_next(s, d);
        given_up_alive(w, d, h);
        given_up_leaves(w, d, h);
        assert(b.rests(a.after_abandon(s, d)));
    }
}

/// **A copy fails only where the oldest cut need not go** (P13, P24): the
/// bound had room for all that the part needed. So the newest cut never goes
/// in the place of the oldest.
proof fn a_copy_fails_only_under_the_bound<R: Region<Rest = Beside>>(turn: Turn<R>, after: Turn<R>, end: int, blocks: Seq<int>)
    requires turn.goes_to(after, end), turn.failed is None, after.failed is Some,
    ensures !turn.at.crowded(turn.next, part_to(turn.next, end), blocks),
{
}

// ---- a discard ----

impl<R: Region> CutState<R> {
    pub(super) proof fn forgets_every(&self, now: &Self)
        requires *now == self.no_discards(),
        ensures now.forgot_all(self),
    {
        none_noted(self.blocks as int);
        assert forall|s: theorem::State| #[trigger] self.rests(s) implies now.rests(theorem::State { discards: Seq::new(MAPS as nat, |m: int| ISet::empty()), ..s }) by { self.forgets_all(now, s); }
    }

    /// Every discard went.
    pub(super) proof fn forgets_all(&self, now: &Self, s: theorem::State)
        requires self.rests(s), *now == self.no_discards(),
        ensures now.rests(theorem::State { discards: Seq::new(MAPS as nat, |m: int| ISet::empty()), ..s }),
    {
        hide(theorem::State::rule);
        let none = Seq::new(MAPS as nat, |m: int| ISet::<int>::empty());
        let w = alive(s, true);
        none_noted(self.blocks as int);
        rest_is_calm(s);
        cleared_keeps(w);
        calm_rests(w.note(none).state);
        still_in_use(s, w.note(none).state);
        newest_stays(self, now);
    }
}

proof fn of_no_block(s: theorem::State, first: int, end: int)
    requires end <= first, 0 <= s.region.open < s.discards.len(), !s.cache,
    ensures alive(s, true).discard(first, end).state == s,
{
    let (d, none) = (s.discards, ISet::new(|b: int| first <= b < end));
    assert(d[s.region.open].union(none) =~= d[s.region.open]);
    assert(d.update(s.region.open, d[s.region.open]) =~= d);
    assert(s.past.free.union(none) =~= s.past.free);
}

impl<R: Region> CutState<R> {
    /// None was noted, and that is the model's step too.
    pub(super) proof fn notes_nothing(&self, first: int, end: int)
        requires self.is_cache() || end <= first,
        ensures forall|s: theorem::State| #[trigger] self.rests(s) ==> self.rests(alive(s, true).discard(first, end).state),
    {
        assert forall|s: theorem::State| #[trigger] self.rests(s) implies self.rests(alive(s, true).discard(first, end).state) by {
            if !s.cache { of_no_block(s, first, end); }
        }
    }

    pub(super) proof fn notes_more(&self, now: &Self, first: int, end: int)
        requires
            now.plane_moved(self), !self.is_cache(),
            ({
                let (open, d) = (self.region_in(self.words()).open, self.noted_discards());
                now.noted_discards() == d.update(open, d[open].union(ISet::new(|b: int| first <= b < end)))
            }),
        ensures forall|s: theorem::State| #[trigger] self.rests(s) ==> now.rests(alive(s, true).discard(first, end).state),
    {
        hide(theorem::State::rule);
        assert forall|s: theorem::State| #[trigger] self.rests(s) implies now.rests(alive(s, true).discard(first, end).state) by {
            rest_is_calm(s);
            discard_rests(alive(s, true), first, end);
            calm_rests(alive(s, true).discard(first, end).state);
            still_in_use(s, alive(s, true).discard(first, end).state);
            newest_stays(self, now);
        }
    }
}

// ---- a promotion ----

/// Cut `j` of the list is the first in it that counts the whole volume.
pub(super) proof fn first_of_list(holds: Seq<Held>, r: theorem::Region, j: int)
    requires lists_cuts(holds, r), 0 <= j < holds.len(), r.is_whole(holds[j].entry as int), forall|k: int| 0 <= k < j ==> !r.is_whole((#[trigger] holds[k]).entry as int),
    ensures is_numbered(r, holds[j].number, holds[j].entry as int), forall|o: int| #[trigger] r.held(o) && r.is_whole(o) ==> holds[j].number <= r.cuts[o].number,
{
    assert(holds[j].is_cut(r));
    assert forall|o: int| #[trigger] r.held(o) && r.is_whole(o) implies holds[j].number <= r.cuts[o].number by {
        let k = choose|k: int| 0 <= k < holds.len() && (#[trigger] holds[k]).entry == o;
        assert(holds[k].is_cut(r) && k >= j);
        assert(k > j ==> holds[j].number <= holds[k].number);
    }
}

pub(super) proof fn none_of_list(holds: Seq<Held>, r: theorem::Region)
    requires lists_cuts(holds, r), forall|k: int| 0 <= k < holds.len() ==> !r.is_whole((#[trigger] holds[k]).entry as int),
    ensures forall|o: int| #[trigger] r.held(o) ==> !r.is_whole(o), holds.len() > 0 ==> is_numbered(r, holds.last().number, holds.last().entry as int),
{
    assert(holds.len() > 0 ==> holds.last().is_cut(r));
    assert forall|o: int| #[trigger] r.held(o) implies !r.is_whole(o) by { let k = choose|k: int| 0 <= k < holds.len() && (#[trigger] holds[k]).entry == o; }
}

impl<R: Region> CutState<R> {
    pub(super) proof fn is_the_one(&self, number: u64, e: int)
        requires is_waited_for(self.region_in(self.words()), number, e),
        ensures self.waits_for(Some(number)),
    {
    }

    /// What `insert_range` leaves of the open map, for the whole volume.
    pub(super) proof fn fills(&self, v: Seq<u64>)
        requires
            self.laid_out(), self.maps.inner().wf(), self.summed(self.words()), 0 <= self.region_in(self.words()).open < MAPS,
            maps_of(self.blocks as int).inserting_range(self.words(), v, self.region_in(self.words()).open, 0, self.blocks as int),
        ensures
            self.filling(v, |b: int| if self.region_in(v).has(self.region_in(self.words()).open, b) { 2nat } else { 0 }),
            maps_of(self.blocks as int).inserted_range(self.words(), v, self.region_in(self.words()).open, 0, self.blocks as int) ==> self.filling(v, done()),
    {
        maps_fit(self);
        let (m, v0, n, end) = (maps_of(self.blocks as int), self.words(), self.region_in(self.words()).open, self.blocks as int);
        let (r0, r, all) = (self.region_in(v0), self.region_in(v), ISet::new(|b: int| 0 <= b < self.blocks));
        or_zero();
        assert forall|i: int| 0 <= i < m.bits implies #[trigger] m.noted(v, n, i) by { assert(m.noted(v0, n, i)); }
        self.maps_changed(v0, v, n, n);
        assert forall|b: int| 0 <= b < self.blocks && r0.has(n, b) implies #[trigger] r.has(n, b) by {
            let (x, y) = (m.word_of(v0, n, b / 64), m.word_of(v, n, b / 64));
            assert(y == x || y == x | range_mask(b / 64, 0, end));
            range_bit(x, 0, end, b);
        }
        let reached = |b: int| if r.has(n, b) { 2nat } else { 0 };
        assert forall|b: int| r.maps[n].contains(b) == #[trigger] r0.setting(all, reached).maps[n].contains(b) by {
            assert(r.maps[n].contains(b) == r.has(n, b) && r0.maps[n].contains(b) == r0.has(n, b));
            assert(r.has(n, b) || r0.has(n, b) ==> 0 <= b < self.blocks);
        }
        assert(r.maps[n] =~= r0.setting(all, reached).maps[n]);
        assert(r.maps =~= r0.setting(all, reached).maps);
        if m.inserted_range(v0, v, n, 0, end) {
            assert forall|b: int| 0 <= b < self.blocks implies r.has(n, b) by { assert(m.has(v, n, b)); }
            assert(r.maps[n] =~= r0.setting(all, done()).maps[n]);
            assert(r.maps =~= r0.setting(all, done()).maps);
        }
    }

    /// What a fill leaves outside the maps is as it was.
    proof fn filled_outside_maps(&self, v: Seq<u64>)
        requires
            self.laid_out(), self.maps.inner().wf(), 0 <= self.region_in(self.words()).open < MAPS,
            v.len() == self.words().len(),
            maps_of(self.blocks as int).only(self.words(), v, self.region_in(self.words()).open, self.region_in(self.words()).open),
        ensures
            forall|k: int| 0 <= k < v.len() && !(at::HEADER <= k < record_at(self.blocks as int, 0)) ==> #[trigger] v[k] == self.words()[k],
    {
        maps_fit(self);
        maps_of(self.blocks as int).layout(self.region_in(self.words()).open);
    }

    /// Filling the open map keeps everything at rest.
    pub(super) proof fn fill_rests(&self, now: &Self)
        requires
            self.ready(), self.summed(self.words()), *now == (CutState { region: now.region, ..*self }), now.beside_same(self),
            if self.is_to_fill() { self.filling(now.words(), done()) } else { now.words() == self.words() },
        ensures now.filled(self),
    {
        hide(theorem::State::rule);
        let r2 = now.region_in(now.words());
        assert forall|s: theorem::State| #[trigger] self.rests(s) implies now.rests(theorem::State { region: r2, ..s }) by {
            let s2 = theorem::State { region: r2, ..s };
            if self.is_to_fill() {
                let all = ISet::new(|b: int| 0 <= b < self.blocks);
                self.filled_outside_maps(now.words());
                rest_is_calm(s);
                fill_keeps(s, all, done());
                step_bits(alive(s, true), all);
                assert(alive(s, true).set_bits(all).state == s2);
                calm_rests(s2);
                still_in_use(s, s2);
                newest_stays(self, now);
                same_many(s.region, r2);
            } else {
                assert(s2 == s);
            }
        }
    }

    /// That word says nothing that the theorem looks at.
    pub(super) proof fn said_so(&self, now: &Self, vouched: bool)
        requires
            self.laid_out(), self.maps.inner().wf(), *now == (CutState { region: now.region, ..*self }), now.beside_same(self), now.words() == self.vouched_as(vouched),
        ensures now.said(self, vouched),
    {
        let (v0, v) = (self.words(), now.words());
        maps_fit(self);
        self.header_changed(v0, v);
        assert(now.region_in(v).cuts =~= self.region_in(v0).cuts);
        assert(now.region_in(v) == self.region_in(v0));
        assert forall|s: theorem::State| #[trigger] self.rests(s) implies now.rests(s) by {
            newest_stays(self, now);
            assert(now.indexed());
        }
    }
}

/// With no cut held any block may go into the open map.
pub(super) proof fn fill_keeps(s: theorem::State, all: ISet<int>, reached: spec_fn(int) -> nat)
    requires s.rule(), s.region.also is None, s.region.none_held(),
    ensures (theorem::State { region: s.region.setting(all, reached), ..s }).rule(), forall|b: int| #[trigger] all.contains(b) ==> may_set(s, b),
{
    assert forall|b: int| #[trigger] all.contains(b) implies may_set(s, b) by { assert forall|i: int| #[trigger] s.region.held(i) && s.carries(i, b) implies s.region.covered(i, b) by {} }
    bits_keep(s, all, reached);
}

} // verus!
