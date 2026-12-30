//! What happens to the held cuts: a map is taken over, a cut is frozen, its
//! flush completes or fails, and a cut is let go; and the pool's states that
//! lie beside them, the mark and the newest cut's. All of it is proved:
//! `spec.rs` has what, under "cuts come and go", "the pool's states beside
//! the cuts" and "a freeze". The functions make the stores of the model's
//! ([`crate::cuts::model`]) that have their names, in the same order.

use super::*;
#[cfg(verus_keep_ghost)]
use super::{steps::*, stores::*};
#[cfg(verus_keep_ghost)]
use crate::cuts::{
    model::done,
    proof::*,
    stores::*,
    takings::{self, *},
};
use crate::cuts::{
    model::{self, World},
    spec as theorem,
};

verus! {

/// Who takes a map that a cut lets go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Heir {
    /// The held cut in this entry.
    Cut(usize),
    /// The open map: the next cut.
    Open,
}

impl Heir {
    /// The same in the model.
    pub(super) open(super) spec fn it(self) -> model::Heir {
        match self { Heir::Cut(entry) => model::Heir::Cut(entry as int), Heir::Open => model::Heir::Open }
    }
}

impl Phase {
    /// The same in the theorem.
    pub(super) open(super) spec fn it(self) -> theorem::Phase {
        match self {
            Phase::Flushing => theorem::Phase::Flushing,
            Phase::Waiting => theorem::Phase::Waiting,
            Phase::Uploading => theorem::Phase::Uploading,
        }
    }
}

/// `w` lives, with steps to spare.
pub(super) open(super) spec fn lives(w: World, steps: int) -> bool {
    !w.dead && w.steps >= steps
}

// ---- a map is taken over ----

impl<R: Region> CutState<R> {
    /// `before` went on to this, and `s2` is everything now.
    pub(super) open(super) spec fn went(&self, before: &Self, s2: theorem::State) -> bool {
        self.stands(s2) && self.held_to(s2) && self.went_from(before, 0)
    }

    /// The words of the maps and of the records are the same.
    pub(super) open(super) spec fn maps_same(&self, before: &Self) -> bool {
        forall|k: int| at::HEADER <= k < record_at(self.blocks as int, self.capacity as int) ==> #[trigger] self.words()[k] == before.words()[k]
    }

    /// Store one word that tells of cuts, in the header or the hole set's
    /// first: `s2` is everything after it.
    pub(super) fn put(&mut self, at: usize, value: u64, Ghost(s): Ghost<theorem::State>, Ghost(s2): Ghost<theorem::State>)
        requires
            old(self).stands(s), old(self).held_on(s, s2), old(self).tells(at as int), at < at::HEADER || old(self).holes_base == Some(at) && holes_of(value) is Dropped,
            old(self).region_in(old(self).words().update(at as int, value)) == s2.region, s2.rule(), s2.cache == s.cache, s2.region.count == s.region.count,
        ensures final(self).words() == old(self).words().update(at as int, value), final(self).went(old(self), s2),
    {
        proof {
            self.held_over(s, s2);
            self.one_word(at as int, value);
            assert(self.keeps(s2, self.words().update(at as int, value)));
        }
        self.region.store(at, value);
        proof { self.goes_on(old(self), s2, s2); }
    }

    /// The parts of `heir`'s map.
    pub(super) fn parts_of(&self, heir: Heir) -> (parts: Parts)
        requires
            self.laid_out(), self.region_in(self.words()).shape(), heir matches Heir::Cut(entry) ==> self.region_in(self.words()).held(entry as int),
        ensures
            parts.first == self.region_in(self.words()).first_of(heir.it()), parts.first < MAPS, parts.also matches Some(also) ==> also < MAPS,
            self.region_in(self.words()).also_of(heir.it()) == match parts.also { Some(also) => Some(also as int), None => None },
    {
        proof { if let Heir::Cut(entry) = heir { assert(self.region_in(self.words()).entry_right(entry as int)); } }
        match heir {
            Heir::Open => self.open(),
            Heir::Cut(entry) => Parts::of(self.load(cut_base(entry) + 1)),
        }
    }

    /// The `lo` of held cut `entry`.
    fn lo(&self, entry: usize) -> (lo: u64)
        requires self.laid_out(), entry < HELD,
        ensures lo == self.region_in(self.words()).cuts[entry as int].lo, lo < 0x1_0000_0000_0000,
    {
        let word = self.load(cut_base(entry) + 1);
        assert(word >> 16 < 0x1_0000_0000_0000) by (bit_vector);
        word >> LO_SHIFT
    }

    /// The map word of the cut in `entry` names these parts, with this `lo`.
    fn name(&mut self, entry: usize, parts: Parts, lo: u64, Ghost(s): Ghost<theorem::State>, Ghost(r): Ghost<theorem::Region>)
        requires
            old(self).stands(s), old(self).held_to(s), s.region.held(entry as int), parts.first < MAPS, parts.also matches Some(also) ==> also < MAPS,
            lo < 0x1_0000_0000_0000, (theorem::State { region: r, ..s }).rule(),
            r == s.region.with_cut(entry as int, theorem::Cut {
                first: parts.first as int, also: match parts.also { Some(also) => Some(also as int), None => None }, lo: lo as nat, ..s.region.cuts[entry as int] }),
        ensures final(self).went(old(self), theorem::State { region: r, ..s }), final(self).maps_same(old(self)),
    {
        let (at, word) = (cut_base(entry) + 1, parts.with_lo(lo));
        proof { entry_words(entry as int); self.one_word(at as int, word); }
        self.put(at, word, Ghost(s), Ghost(theorem::State { region: r, ..s }));
    }

    /// The part `also` that `heir` takes over, or its own, is moved into the
    /// other: into the one whose summary names more words (P59). Which one
    /// that is.
    #[verifier::spinoff_prover]
    fn join(&mut self, first: usize, also: usize, Ghost(heir): Ghost<model::Heir>, Ghost(w): Ghost<World>) -> (large: usize)
        requires
            old(self).stands(w.state), old(self).held_to(w.state), lives(w, 1), taken(w.region(), heir, also as int),
            first == w.region().first_of(heir), first < MAPS, also < MAPS,
        ensures ({
            let small = if large == first { also } else { first };
            &&& large == if old(self).stays(also as int, first as int) { first } else { also }
            &&& final(self).went(old(self), w.take_discards(first as int, also as int, small as int, large as int).move_into(small as int, large as int).state)
        }),
    {
        let (small, large) = if self.maps.weight(&self.region, also) <= self.maps.weight(&self.region, first) { (also, first) } else { (first, also) };
        // The discard bits first, by role, while `first`'s changed blocks are
        // as they were before the move (M4.2).
        self.take_discards(first, also, small, large);
        let ghost s = w.state;
        let ghost now = *self;
        proof {
            maps_fit(self);
            let m = maps_of(self.blocks as int);
            assert forall|v: Seq<u64>| #[trigger] m.moving(self.words(), v, small as int, large as int, m.named_by(self.words(), small as int))
                implies (self.region.rule())(v) by {
                let reached = self.while_moving(v, small as int, large as int);
                move_keeps(s, heir, also as int, small as int, large as int, reached);
                assert(old(self).keeps(s, v));
            }
        }
        self.maps.0.move_into(&mut self.region, small, large);
        proof {
            let s2 = w.take_discards(first as int, also as int, small as int, large as int).move_into(small as int, large as int).state;
            let m = maps_of(self.blocks as int);
            assert(m.moving(now.words(), self.words(), small as int, large as int, m.named_by(now.words(), small as int)));
            now.while_moving(self.words(), small as int, large as int);
            move_keeps(s, heir, also as int, small as int, large as int, done());
            discards_keep(theorem::State { region: s2.region, ..s }, s2.discards);
            self.goes_on(old(self), s, s2);
        }
        large
    }

    /// Finish a taking: move the smaller part of `heir`'s map into the
    /// larger, then name the larger alone.
    #[verifier::spinoff_prover]
    pub(super) fn finish(&mut self, heir: Heir, Ghost(w): Ghost<World>)
        requires
            old(self).stands(w.state), old(self).held_to(w.state), lives(w, 4), w.state.noted_right(), takings::ready(w.region(), heir.it()),
            w.region().also_of(heir.it()) matches Some(also) ==> forall|n: nat| #[trigger] (w.fate.first_is_larger)(n) == old(self).stays(also, w.region().first_of(heir.it())),
        ensures
            final(self).went(old(self), w.finish(heir.it()).state), lives(w.finish(heir.it()), w.steps - 4),
            w.region().also_of(heir.it()) is None ==> *final(self) == *old(self),
    {
        let parts = self.parts_of(heir);
        let Some(also) = parts.also else {
            return;
        };
        let mut large = parts.first;
        let ghost mut s = w.state;
        if also != parts.first {
            large = self.join(parts.first, also, Ghost(heir.it()), Ghost(w));
            proof {
                let small = if large == parts.first { also } else { parts.first };
                moved_keeps(w, heir.it(), also as int, small as int, large as int);
                s = w.take_discards(parts.first as int, also as int, small as int, large as int).move_into(small as int, large as int).state;
            }
        }
        match heir {
            Heir::Cut(entry) => {
                proof { name_cut_keeps(s, entry as int, also as int, large as int); }
                let lo = self.lo(entry);
                self.name(entry, Parts { first: large, also: None }, lo, Ghost(s), Ghost(s.region.with_cut(entry as int, theorem::Cut { first: large as int, also: None, ..s.region.cuts[entry as int] })));
            }
            Heir::Open => {
                if large != parts.first {
                    // Both parts are the larger map first, then the second goes.
                    let word = self.count() | ((large as u64) << OPEN_SHIFT);
                    proof {
                        name_open_keeps(s, large as int);
                        pack_open(count_of(self.words()[at::COUNT as int]), large as u64);
                        self.one_word(at::COUNT as int, word);
                    }
                    self.put(at::COUNT, word, Ghost(s), Ghost(theorem::State { region: theorem::Region { open: large as int, ..s.region }, ..s }));
                    proof { s = theorem::State { region: theorem::Region { open: large as int, ..s.region }, ..s }; }
                }
                proof { unname_open_keeps(s); self.one_word(at::OPEN_ALSO as int, NO_MAP); }
                self.put(at::OPEN_ALSO, NO_MAP, Ghost(s), Ghost(theorem::State { region: theorem::Region { also: None, ..s.region }, ..s }));
            }
        }
    }

    /// Held cut `donor` gives its map to `heir` and is let go: the taking,
    /// then the donor goes, then the move.
    #[verifier::spinoff_prover]
    pub(super) fn give(&mut self, donor: usize, heir: Heir, Ghost(w): Ghost<World>)
        requires
            old(self).stands(w.state), old(self).held_to(w.state), lives(w, 9), w.state.noted_right(), takings::may_give(w.region(), donor as int, heir.it()),
            forall|n: nat| #[trigger] (w.fate.first_is_larger)(n) == old(self).heir_stays(donor as int, heir.it()),
        ensures final(self).went(old(self), w.give(donor as int, heir.it()).state), lives(w.give(donor as int, heir.it()), w.steps - 9),
    {
        let ghost (d, h, s) = (donor as int, heir.it(), w.name_donor(donor as int, heir.it()).state);
        self.take(donor, heir, Ghost(w));
        proof { name_donor_keeps(w, d, h); donor_gone(s, d, h); drop_donor(s, d, h); }
        self.drop_cut(donor, Ghost(s), Ghost(theorem::State { region: s.region.without_cut(d), ..s }));
        proof {
            maps_fit(self);
            let m = maps_of(self.blocks as int);
            assert forall|n: int, i: int| 0 <= n < MAPS && 0 <= i < m.summary implies self.words()[#[trigger] m.at(n, i)] == old(self).words()[m.at(n, i)] by { in_maps(m, n, i); }
            assert(w.region().entry_right(d));
            weight_same(m, old(self).words(), self.words(), w.region().cuts[d].first, m.summary as int);
            if let model::Heir::Cut(e) = h { assert(w.region().entry_right(e)); }
            weight_same(m, old(self).words(), self.words(), w.region().first_of(h), m.summary as int);
        }
        self.finish(heir, Ghost(w.name_donor(d, h).store(s.region.without_cut(d))));
    }

    /// The taking is one store: a cut names the donor's map as a second part
    /// of its own, with the lower `lo`, in its map word (the open map takes
    /// its `lo` first, which counts only once no cut is held).
    #[verifier::spinoff_prover]
    fn take(&mut self, donor: usize, heir: Heir, Ghost(w): Ghost<World>)
        requires
            old(self).stands(w.state), old(self).held_to(w.state), lives(w, 9), w.state.noted_right(), takings::may_give(w.region(), donor as int, heir.it()),
        ensures
            final(self).went(old(self), w.name_donor(donor as int, heir.it()).state), lives(w.name_donor(donor as int, heir.it()), 7),
            final(self).maps_same(old(self)), w.name_donor(donor as int, heir.it()).fate == w.fate,
    {
        let ghost (d, h, r) = (donor as int, heir.it(), w.region());
        proof { assert(r.entry_right(d)); if names(r, h, d) { donor_facts(r, d, h); } }
        self.finish(Heir::Cut(donor), Ghost(w));
        let (map, lo) = (self.parts_of(Heir::Cut(donor)).first, self.lo(donor));
        let parts = self.parts_of(heir);
        if parts.also == Some(map) {
            return;
        }
        self.finish(heir, Ghost(w));
        let ghost mut s = w.state;
        match heir {
            Heir::Cut(entry) => {
                proof { take_cut(s, d, entry as int); }
                let own = self.lo(entry);
                self.name(entry, Parts { also: Some(map), ..parts }, own.min(lo), Ghost(s), Ghost(r.taking(h, map as int, lo as nat)));
            }
            Heir::Open => {
                let holds = self.holds();
                proof { only_one(holds@, r, d); }
                if holds.len() == 1 {
                    proof { open_lo_keeps(s, lo as nat); self.one_word(at::OPEN_LO as int, lo); }
                    self.put(at::OPEN_LO, lo, Ghost(s), Ghost(theorem::State { region: theorem::Region { open_lo: lo as nat, ..r }, ..s }));
                    proof { s = theorem::State { region: theorem::Region { open_lo: lo as nat, ..r }, ..s }; }
                }
                proof { take_open(s, d); self.one_word(at::OPEN_ALSO as int, map as u64); }
                self.put(at::OPEN_ALSO, map as u64, Ghost(s), Ghost(theorem::State { region: s.region.taking(h, map as int, lo as nat), ..s }));
            }
        }
    }

    /// Held cut `entry` is one no more: its number is 0. `s2` is everything
    /// after that.
    pub(super) fn drop_cut(&mut self, entry: usize, Ghost(s): Ghost<theorem::State>, Ghost(s2): Ghost<theorem::State>)
        requires
            old(self).stands(s), old(self).held_on(s, s2), s.region.held(entry as int), s2.rule(), s2.cache == s.cache,
            s2.region == s.region.without_cut(entry as int),
        ensures final(self).went(old(self), s2), final(self).maps_same(old(self)),
    {
        proof { entry_words(entry as int); self.one_word(cut_at(entry as int), 0); }
        self.put(cut_base(entry), 0, Ghost(s), Ghost(s2));
    }

    /// Held cut `entry` is in this phase now.
    pub(super) fn set_phase(&mut self, entry: usize, phase: Phase, Ghost(s): Ghost<theorem::State>)
        requires
            old(self).stands(s), old(self).held_to(s), s.region.held(entry as int), (theorem::State { region: s.region.with_phase(entry as int, phase.it()), ..s }).rule(),
        ensures final(self).went(old(self), theorem::State { region: s.region.with_phase(entry as int, phase.it()), ..s }), final(self).maps_same(old(self)),
    {
        let code = phase.code();
        proof { entry_words(entry as int); self.one_word(cut_at(entry as int) + 2, code); }
        self.put(cut_base(entry) + 2, code, Ghost(s), Ghost(theorem::State { region: s.region.with_phase(entry as int, phase.it()), ..s }));
    }

    /// The records that no held cut needs are freed.
    pub(super) fn free(&mut self, Ghost(w): Ghost<World>)
        requires old(self).stands(w.state), old(self).held_to(w.state), good(w), lives(w, 1),
        ensures final(self).went(old(self), w.free_unneeded(w.state.cache).state), lives(w.free_unneeded(w.state.cache), w.steps - 1),
    {
        let ghost (s, v0) = (w.state, self.words());
        proof {
            step_free(w, s.cache);
            assert forall|v: Seq<u64>, reached: spec_fn(int) -> nat| #[trigger] self.freeing(v0, v, reached) implies (self.region.rule())(v) by {
                free_steps_keep(s, self.seen(v0), reached);
                self.framed_is_beside(v);
                assert(self.keeps(s, v));
            }
        }
        self.free_unneeded();
        proof {
            free_steps_keep(s, old(self).seen(v0), done());
            old(self).framed_is_beside(self.words());
            self.goes_on(old(self), s, w.free_unneeded(s.cache).state);
        }
    }

    /// Clear map `map` if nothing names it any more: its discard bits
    /// too, so that a map the next freeze takes as the clean open map
    /// carries none (M4.2, hazard H). They are cleared first, while the
    /// changed blocks' summary still names its words (which only the
    /// defect `D_BY_C_SUMMARY` walks).
    pub(super) fn let_go(&mut self, map: usize, Ghost(w): Ghost<World>)
        requires old(self).stands(w.state), old(self).held_to(w.state), good(w), lives(w, 1), map < MAPS,
        ensures final(self).went(old(self), w.let_go(map as int).state), lives(w.let_go(map as int), w.steps - 1),
    {
        proof { let_go_keeps(w, map as int); }
        if self.is_named(map) {
            return;
        }
        self.let_go_discards(map);
        let ghost now = *self;
        proof {
            maps_fit(self);
            let m = maps_of(self.blocks as int);
            assert forall|v: Seq<u64>| #[trigger] m.clearing(self.words(), v, map as int, m.named_by(self.words(), map as int)) implies (self.region.rule())(v) by {
                let reached = self.while_clearing(v, map as int);
                clear_keeps(w.state, map as int, reached);
                assert(old(self).keeps(w.state, v));
            }
        }
        self.maps.0.clear(&mut self.region, map);
        proof {
            now.while_clearing(self.words(), map as int);
            self.goes_on(old(self), w.state, w.let_go(map as int).state);
        }
    }

    /// Drop the hole set once no cut can read by it: no held cut has
    /// `lo` 0, and the next cut's `lo` is not 0. Only a cut with `lo` 0
    /// gives another cut, or the open map with no cut held, a `lo` of
    /// 0, so no later cut reads by the set. One store; the bits stay,
    /// unread.
    pub(super) fn drop_unneeded_holes(&mut self, Ghost(w): Ghost<World>)
        requires old(self).stands(w.state), old(self).held_to(w.state), good(w), lives(w, 1),
        ensures final(self).went(old(self), w.drop_unneeded_holes().state), lives(w.drop_unneeded_holes(), w.steps - 1),
    {
        let ghost r = w.region();
        proof { step_holes(w); }
        let Some(base) = self.holes_base else {
            return;
        };
        if !matches!(self.holes(), Holes::Held) {
            return;
        }
        let holds = self.holds();
        let mut needed = holds.is_empty() && self.load(at::OPEN_LO) == 0;
        let mut j: usize = 0;
        while j < holds.len()
            invariant
                j <= holds.len(), needed == ((holds.len() == 0 && r.open_lo == 0) || exists|k: int| 0 <= k < j && (#[trigger] holds@[k]).lo == 0),
            decreases holds.len() - j,
        {
            needed = needed || holds[j].lo == 0;
            j += 1;
        }
        proof { lists_all(holds@, r); }
        if !needed {
            let dropped = Holes::Dropped.code();
            proof { self.one_word(base as int, dropped); }
            self.put(base, dropped, Ghost(w.state), Ghost(w.drop_unneeded_holes().state));
        }
    }
}

// ---- what happens to cuts ----

impl<R: Region> CutState<R> {
    /// Freeze the open map as a new cut at its instant, marked by
    /// `state`: its number. The cut is held, its flush under way.
    #[verifier::spinoff_prover]
    pub fn freeze(&mut self, state: &State, itself: bool) -> (number: u64)
        requires
            old(self).may_freeze(state_words(*state), itself), old(self).can_count(),
            count_of(old(self).words()[at::COUNT as int]) + 1 < 0xffff_ffff,
        ensures
            number == count_of(old(self).words()[at::COUNT as int]) + 1, final(self).beside_same(old(self)),
            final(self).like(old(self), if old(self).region_in(old(self).words()).in_phase(theorem::Phase::Flushing) is Some { 1 } else { 0 }),
            forall|s: theorem::State| #[trigger] old(self).rests(s) && s.files.image.dom() == ISet::<int>::full() ==> final(self).rests(old(self).after_freeze(s))
                && old(self).frozen(old(self).after_freeze(s), final(self).words(), state_words(*state), itself),
            newest_of(final(self).words()) == newest_is(state_words(*state), itself),
            mark_of(final(self).words()) == if mark_of(old(self).words()) == Some(state_words(*state)) { None } else { mark_of(old(self).words()) },
    {
        hide(nothing_left);
        hide(CutState::newest_known);
        hide(CutState::frozen);
        hide(theorem::State::rule);
        hide(World::freeze);
        hide(World::new_cut);
        hide(way);
        hide(tidy);
        hide(newest_of);
        hide(mark_of);
        let ghost now = state_words(*state);
        let ghost s = choose|s: theorem::State| #[trigger] self.rests(s) && self.held_to(s) && s.files.image.dom() == ISet::<int>::full()
            && forall|v: Seq<u64>| #[trigger] self.frozen(self.after_freeze(s), v, now, itself) ==> (self.over_region().rule())(v);
        let ghost w = self.on(s, s.region.in_phase(theorem::Phase::Flushing), model::Heir::Open);
        proof { rest_is_calm(s); is_settled(w); cleared_way(w); }
        self.clear_way(Ghost(w));
        let number = self.make_cut(state, itself, Ghost(way(w)), Ghost(*old(self)));
        proof { frozen_right(old(self), self, s, now, itself); }
        number
    }

    /// A cut whose flush is under way gives its map to the open map first,
    /// and is no longer held (see the module documentation).
    fn clear_way(&mut self, Ghost(w): Ghost<World>)
        requires
            old(self).stands(w.state), old(self).held_to(w.state), good(w), lives(w, 20), old(self).can_count(),
            w.region().in_phase(theorem::Phase::Flushing) matches Some(i) ==> forall|n: nat| #[trigger] (w.fate.first_is_larger)(n) == old(self).heir_stays(i, model::Heir::Open),
        ensures
            final(self).stands(way(w).state), final(self).held_to(way(w).state), lives(way(w), 9),
            final(self).went_from(old(self), if w.region().in_phase(theorem::Phase::Flushing) is Some { 1 } else { 0 }),
    {
        if let Some(flushing) = self.in_phase(Phase::Flushing) {
            let ghost i = flushing as int;
            proof { phase_found(w.region(), theorem::Phase::Flushing); flushing_is_last(w.region(), i); step_give(w, i, model::Heir::Open); }
            self.give(flushing, Heir::Open, Ghost(w));
            self.free(Ghost(w.give(i, model::Heir::Open)));
            let ghost now = *self;
            self.replaced += 1;
            proof { self.goes_on(&now, way(w).state, way(w).state); }
        }
    }

    /// The open map is a cut, once no flush is under way. The entry comes
    /// first and then the count, which makes it one; the newest state and
    /// the mark after that. `first` is the state before the freeze.
    #[verifier::spinoff_prover]
    fn make_cut(&mut self, state: &State, itself: bool, Ghost(w): Ghost<World>, Ghost(first): Ghost<Self>) -> (number: u64)
        requires
            old(self).stands(w.state), old(self).held_to(w.state), good(w), tidy(w.state), lives(w, 9), w.region().count + 1 < 0xffff_ffff,
            w.state.files.image.dom() == ISet::<int>::full(), forall|i: int| #[trigger] w.region().held(i) ==> !(w.region().cuts[i].phase is Flushing),
            first.ready(), old(self).went_from(&first, old(self).replaced - first.replaced),
            forall|v: Seq<u64>| #[trigger] first.frozen(w.new_cut().state, v, state_words(*state), itself) ==> (first.over_region().rule())(v),
        ensures
            number == w.region().count + 1, final(self).stands(w.new_cut().state), final(self).like(old(self), 0), final(self).beside_same(old(self)),
            first.frozen(w.new_cut().state, final(self).words(), state_words(*state), itself),
            newest_of(final(self).words()) == newest_is(state_words(*state), itself), !w.new_cut().dead,
            mark_of(final(self).words()) == if mark_of(first.words()) == Some(state_words(*state)) { None } else { mark_of(first.words()) },
    {
        hide(CutState::frozen);
        hide(World::new_cut);
        hide(new_entry);
        hide(lo_after);
        hide(theorem::State::rule);
        hide(tidy);
        hide(newest_of);
        hide(mark_of);
        let ghost now = state_words(*state);
        let (number, open, lo) = (self.count() + 1, self.parts_of(Heir::Open).first, self.next_lo());
        let (entry, clean) = (self.free_entry(), self.free_map());
        proof { entry_written(w); lo_fits(w); }
        self.write_cut(entry, number, Parts { first: open, also: None }.with_lo(lo), state, itself, Ghost(w));
        let word = number | ((clean as u64) << OPEN_SHIFT);
        let ghost before = *self;
        proof { pack_open(number, clean as u64); self.cut_made(&first, old(self).words(), w, word, now, itself); }
        self.region.store(at::COUNT, word);
        self.note_cut(state, itself, Ghost(w.new_cut().state), Ghost(first));
        proof { before.cuts_beside(before.words().update(at::COUNT as int, word), self.words()); before.ready_still(self); }
        number
    }

    /// The cut's state is the newest one, and the mark goes if it was that
    /// state.
    fn note_cut(&mut self, state: &State, itself: bool, Ghost(t): Ghost<theorem::State>, Ghost(first): Ghost<Self>)
        requires
            old(self).laid_out(), first.ready(), first.words().len() == old(self).words().len(), first.over_region().rule() == old(self).over_region().rule(),
            first.frozen(t, old(self).words(), state_words(*state), itself),
            newest_of(old(self).words()) == newest_of(first.words()), mark_of(old(self).words()) == mark_of(first.words()),
            forall|v: Seq<u64>| #[trigger] first.frozen(t, v, state_words(*state), itself) ==> (first.over_region().rule())(v),
        ensures
            *final(self) == (CutState { region: final(self).region, ..*old(self) }), final(self).beside_same(old(self)),
            final(self).words().len() == old(self).words().len(),
            forall|k: int| 0 <= k < old(self).words().len() && !(at::MARK_SEL <= k < at::CUTS) ==> #[trigger] final(self).words()[k] == old(self).words()[k],
            first.frozen(t, final(self).words(), state_words(*state), itself), newest_of(final(self).words()) == newest_is(state_words(*state), itself),
            mark_of(final(self).words()) == if mark_of(first.words()) == Some(state_words(*state)) { None } else { mark_of(first.words()) },
    {
        hide(CutState::frozen);
        hide(CutState::ready);
        hide(newest_of);
        let ghost (now, v1) = (state_words(*state), self.words());
        proof {
            assert forall|v: Seq<u64>| #[trigger] doubling(v1, v, at::NEWEST_SEL as int, at::NEWEST as int, Some(now), newest_is(now, itself).1) implies (self.region.rule())(v) by {
                first.newest_moves(t, v1, v, now, itself);
            }
        }
        self.put_newest(state, itself);
        let ghost v2 = self.words();
        proof { first.newest_moves(t, v1, v2, now, itself); }
        if let Some(mark) = self.mark() {
            if is_same(&mark, state) {
                proof {
                    assert forall|v: Seq<u64>| #[trigger] doubling(v2, v, at::MARK_SEL as int, at::MARK as int, None, 0) implies (self.region.rule())(v) by {
                        first.mark_moves(t, v2, v, now, itself);
                    }
                }
                self.put_double(at::MARK_SEL, at::MARK, None, 0);
                proof { first.mark_moves(t, v2, self.words(), now, itself); }
            }
        }
    }

    /// The entry of the new cut, which is no cut yet: its number, the word of
    /// its map, its phase, whether it opens as itself, and its state.
    #[verifier::spinoff_prover]
    fn write_cut(&mut self, entry: usize, number: u64, map: u64, state: &State, itself: bool, Ghost(w): Ghost<World>)
        requires
            old(self).stands(w.state), old(self).held_to(w.state), lives(w, 4), forall|n: int| 1 <= n <= 3 ==> (#[trigger] new_entry(w, n)).state.rule(), entry == w.region().free_entry(), !w.region().held(entry as int),
            entry < HELD, number == w.region().count + 1, number <= 0xffff_ffff,
            lo_of(map) == new_cut(w).lo, parts_of(map).first == w.region().open, parts_of(map).also is None,
        ensures
            final(self).stands(new_entry(w, 3).state), final(self).like(old(self), 0), final(self).beside_same(old(self)), final(self).words().len() == old(self).words().len(),
            forall|k: int| 0 <= k < old(self).words().len() && !(is_of_entry(k) && entry_of(k) == entry) ==> #[trigger] final(self).words()[k] == old(self).words()[k],
            entry_has(final(self).words(), entry as int, state_words(*state), itself),
    {
        hide(theorem::State::rule);
        hide(theorem::Region::shape);
        hide(CutState::indexed);
        let base = cut_base(entry);
        let ghost (e, a, b, c) = (entry as int, new_entry(w, 1).state, new_entry(w, 2).state, new_entry(w, 3).state);
        proof { entry_words(e); self.one_word(base as int, number); }
        self.put(base, number, Ghost(w.state), Ghost(a));
        proof { self.one_word(base + 1, map); }
        self.put(base + 1, map, Ghost(a), Ghost(b));
        let code = Phase::Flushing.code();
        proof { self.one_word(base + 2, code); }
        self.put(base + 2, code, Ghost(b), Ghost(c));
        let ghost now = *self;
        let word = if itself { 1 } else { 0 };
        proof { now.spare_words(now.words().update(base + 3, word), e); assert(now.keeps(c, now.words().update(base + 3, word))); }
        self.region.store(base + 3, word);
        proof {
            assert forall|v: Seq<u64>| #[trigger] beside_state(self.words(), v, base + 4) implies (self.region.rule())(v) by {
                now.spare_words(v, e);
                assert(now.keeps(c, v));
            }
        }
        self.put_state(base + 4, state);
        proof { now.spare_words(self.words(), e); now.ready_still(self); }
    }

    /// The flush of cut `number` has completed without error: it
    /// replaces the cut that waits and takes its map, or is the one
    /// being uploaded if none is.
    #[verifier::spinoff_prover]
    pub fn flushed(&mut self, number: u64)
        requires old(self).may_go(), old(self).can_count(),
        ensures
            !old(self).is_in(number, theorem::Phase::Flushing) ==> *final(self) == *old(self),
            old(self).is_in(number, theorem::Phase::Flushing) ==> final(self).went_from(old(self), if old(self).region_in(old(self).words()).in_phase(theorem::Phase::Waiting) is Some { 1 } else { 0 }),
            forall|s: theorem::State, e: int| #[trigger] old(self).rests(s) && #[trigger] is_numbered(s.region, number, e) ==> final(self).rests(old(self).after_flushed(s, e)),
    {
        hide(nothing_left);
        hide(CutState::newest_known);
        hide(World::give);
        hide(World::flushed);
        hide(theorem::State::rule);
        hide(tidy);
        let ghost s = choose|s: theorem::State| #[trigger] self.rests(s) && self.held_to(s);
        proof { numbers_differ(s.region); rest_is_calm(s); }
        let Some(cut) = self.hold(number) else {
            return;
        };
        let ghost i = cut.entry as int;
        assert(is_numbered(s.region, number, i));
        if !matches!(cut.phase, Phase::Flushing) {
            proof { not_flushing(old(self), number, i); }
            return;
        }
        let ghost w = self.on(s, s.region.in_phase(theorem::Phase::Waiting), model::Heir::Cut(i));
        self.flush_done(cut.entry, Ghost(w));
        assert(s.region.cuts[i].number as u64 == number);
        proof { flushed_right(old(self), self, s, i); }
    }

    /// The flush of the cut in `entry` is done: it replaces the one that
    /// waits, or is the next itself.
    pub(super) fn flush_done(&mut self, entry: usize, Ghost(w): Ghost<World>)
        requires
            old(self).stands(w.state), old(self).held_to(w.state), old(self).can_count(), good(w), lives(w, 20), w.region().held(entry as int), w.region().cuts[entry as int].phase is Flushing,
            w.region().in_phase(theorem::Phase::Waiting) matches Some(d) ==> forall|n: nat| #[trigger] (w.fate.first_is_larger)(n) == old(self).heir_stays(d, model::Heir::Cut(entry as int)),
        ensures
            final(self).stands(w.flushed(entry as int, w.state.cache).state), final(self).held_to(w.flushed(entry as int, w.state.cache).state), lives(w.flushed(entry as int, w.state.cache), w.steps - 11),
            final(self).went_from(old(self), if w.region().in_phase(theorem::Phase::Waiting) is Some { 1 } else { 0 }),
    {
        hide(World::give);
        hide(theorem::State::rule);
        proof {
            shape_of(w.state);
            flushing_is_last(w.region(), entry as int);
            phase_found(w.region(), theorem::Phase::Waiting);
            phase_found(w.region(), theorem::Phase::Uploading);
        }
        if let Some(waiting) = self.in_phase(Phase::Waiting) {
            self.replace(waiting, entry, Ghost(w));
        } else {
            let phase = if self.in_phase(Phase::Uploading).is_none() { Phase::Uploading } else { Phase::Waiting };
            proof { moves_on(w, entry as int); }
            self.set_phase(entry, phase, Ghost(w.state));
        }
    }

    /// The cut in `entry`, whose flush is done, replaces the one that waits.
    #[verifier::spinoff_prover]
    fn replace(&mut self, waiting: usize, entry: usize, Ghost(w): Ghost<World>)
        requires
            old(self).stands(w.state), old(self).held_to(w.state), old(self).can_count(), good(w), lives(w, 20), w.region().held(entry as int),
            w.region().cuts[entry as int].phase is Flushing, w.region().in_phase(theorem::Phase::Waiting) == Some(waiting as int),
            forall|n: nat| #[trigger] (w.fate.first_is_larger)(n) == old(self).heir_stays(waiting as int, model::Heir::Cut(entry as int)),
        ensures
            final(self).stands(w.flushed(entry as int, w.state.cache).state), final(self).held_to(w.flushed(entry as int, w.state.cache).state), lives(w.flushed(entry as int, w.state.cache), w.steps - 11),
            final(self).went_from(old(self), 1),
    {
        hide(World::give);
        hide(World::flushed);
        hide(theorem::State::rule);
        let ghost (d, i) = (waiting as int, entry as int);
        let ghost (w1, w2) = (replacing(w, d, i, 1), replacing(w, d, i, 2));
        proof { phase_found(w.region(), theorem::Phase::Waiting); replacing_steps(w, d, i); }
        self.give(waiting, Heir::Cut(entry), Ghost(w));
        self.set_phase(entry, Phase::Waiting, Ghost(w1.state));
        self.free(Ghost(w2));
        let ghost now = *self;
        self.replaced += 1;
        proof { self.goes_on(&now, w.flushed(i, w.state.cache).state, w.flushed(i, w.state.cache).state); }
    }

    /// The flush of cut `number` failed: the volume has failed, and the
    /// cut is never uploaded. Its map goes to the next cut held after
    /// it, or to the open map: an older cut reads by it which blocks
    /// changed after its instant. A cut whose flush has completed is not to
    /// be told of here; the store tells of each flush once.
    #[verifier::spinoff_prover]
    pub fn flush_failed(&mut self, number: u64)
        requires old(self).may_fail(number),
        ensures
            final(self).went_from(old(self), 0),
            (forall|e: int| !#[trigger] is_numbered(old(self).region_in(old(self).words()), number, e)) ==> *final(self) == *old(self),
            forall|s: theorem::State, e: int| #[trigger] old(self).rests(s) && #[trigger] is_numbered(s.region, number, e) ==> final(self).rests(old(self).after_failed(s, e)),
    {
        hide(nothing_left);
        hide(CutState::newest_known);
        hide(World::give);
        hide(World::free_unneeded);
        hide(theorem::State::rule);
        hide(tidy);
        let ghost s = choose|s: theorem::State| #[trigger] self.rests(s) && self.held_to(s);
        proof { numbers_differ(s.region); rest_is_calm(s); }
        let Some(cut) = self.hold(number) else {
            return;
        };
        let heir = self.heir_of(&cut);
        let ghost (i, h) = (cut.entry as int, heir.it());
        assert(is_numbered(s.region, number, i));
        let ghost w = self.on(s, Some(i), h);
        proof { flushing_is_last(s.region, i); assert(h is Open); may_give_next(s, i); step_give(w, i, h); }
        self.give(cut.entry, heir, Ghost(w));
        self.free(Ghost(w.give(i, h)));
        proof { step_free(w.give(i, h), s.cache); assert(s.region.cuts[i].number as u64 == number); failed_right(old(self), self, s, i); }
    }

    /// Cut `number`, the one being uploaded, is uploaded: it is let go,
    /// and the cut that waits is the next to be uploaded. Whether it was
    /// that cut.
    #[verifier::spinoff_prover]
    pub fn release(&mut self, number: u64) -> (released: bool)
        requires old(self).may_release(number),
        ensures
            released == old(self).is_in(number, theorem::Phase::Uploading), final(self).went_from(old(self), 0), !released ==> *final(self) == *old(self),
            released ==> forall|s: theorem::State| #[trigger] old(self).rests(s) ==> final(self).rests(old(self).after_release(s)),
    {
        hide(nothing_left);
        hide(CutState::newest_known);
        hide(World::release);
        hide(World::let_go);
        hide(theorem::State::rule);
        hide(tidy);
        let ghost s = choose|s: theorem::State| #[trigger] self.rests(s) && self.held_to(s)
            && forall|e: int| #[trigger] is_numbered(s.region, number, e) ==> self.held_to(uploaded(s, e));
        let ghost r = s.region;
        proof { numbers_differ(r); rest_is_calm(s); }
        let Some(cut) = self.hold(number) else {
            return false;
        };
        let ghost i = cut.entry as int;
        assert(is_numbered(r, number, i));
        if !matches!(cut.phase, Phase::Uploading) {
            return false;
        }
        let ghost w = self.on(s, None, model::Heir::Open);
        proof { only_in_phase(r, i); assert(self.held_to(uploaded(s, i))); }
        self.let_go_cut(&cut, Ghost(w));
        proof { released_right(old(self), self, s, i); }
        true
    }

    /// The stores of a release, of the cut `cut`.
    #[verifier::spinoff_prover]
    fn let_go_cut(&mut self, cut: &Held, Ghost(w): Ghost<World>)
        requires
            old(self).stands(w.state), old(self).held_to(w.state), old(self).held_to(uploaded(w.state, cut.entry as int)), good(w), tidy(w.state), lives(w, 9),
            cut.is_cut(w.region()), cut.phase is Uploading, w.region().in_phase(theorem::Phase::Uploading) == Some(cut.entry as int),
        ensures final(self).went(old(self), w.release().state), !w.release().dead,
    {
        hide(World::let_go);
        hide(World::free_unneeded);
        hide(World::drop_unneeded_holes);
        hide(World::release);
        hide(letting_go);
        hide(theorem::Region::shape);
        hide(good);
        hide(theorem::State::rule);
        hide(tidy);
        let waiting = self.in_phase(Phase::Waiting);
        let ghost (i, r, s) = (cut.entry as int, w.region(), w.state);
        proof { release_steps(w, i); }
        let ghost (w0, w1, w2, w3) = (letting_go(w, i, 0), letting_go(w, i, 1), letting_go(w, i, 2), letting_go(w, i, 3));
        self.take_off(cut, Ghost(w));
        self.let_go(cut.parts.first, Ghost(w1));
        if let Some(waiting) = waiting {
            self.set_phase(waiting, Phase::Uploading, Ghost(w2.state));
        }
        self.free(Ghost(w3));
        proof { step_free(w3, s.cache); }
        self.drop_unneeded_holes(Ghost(w3.free_unneeded(s.cache)));
    }

    /// The first two of them: the cut is one no more. If it was the only one,
    /// the open map's `lo` is its number.
    fn take_off(&mut self, cut: &Held, Ghost(w): Ghost<World>)
        requires
            old(self).stands(w.state), old(self).held_to(w.state), old(self).held_to(uploaded(w.state, cut.entry as int)), lives(w, 9), cut.is_cut(w.region()),
            forall|n: int| 0 <= n <= 1 ==> (#[trigger] letting_go(w, cut.entry as int, n)).state.rule(),
        ensures final(self).went(old(self), letting_go(w, cut.entry as int, 1).state), final(self).held_to(letting_go(w, cut.entry as int, 1).state),
    {
        hide(theorem::State::rule);
        let ghost (i, s) = (cut.entry as int, w.state);
        let ghost (w0, w1) = (letting_go(w, i, 0), letting_go(w, i, 1));
        let holds = self.holds();
        proof { only_one(holds@, w.region(), i); }
        if holds.len() == 1 {
            proof { self.one_word(at::OPEN_LO as int, cut.number); }
            self.put(at::OPEN_LO, cut.number, Ghost(s), Ghost(w0.state));
        }
        proof { self.goes_on(old(self), uploaded(s, i), w1.state); }
        self.drop_cut(cut.entry, Ghost(w0.state), Ghost(w1.state));
    }
}

// ---- looking ----

impl<R: Region> CutState<R> {
    /// Whether the open map or a held cut names map `map`.
    fn is_named(&self, map: usize) -> (named: bool)
        requires self.laid_out(), self.region_in(self.words()).shape(), map < MAPS,
        ensures named == self.region_in(self.words()).named(map as int),
    {
        let ghost r = self.region_in(self.words());
        let open = self.parts_of(Heir::Open);
        let mut named = open.first == map || open.also == Some(map);
        let mut entry: usize = 0;
        while entry < HELD
            invariant
                self.laid_out(), r == self.region_in(self.words()), entry <= HELD, map < MAPS,
                named == (r.open == map || r.also == Some(map as int) || exists|i: int| 0 <= i < entry && #[trigger] r.held(i) && (r.cuts[i].first == map || r.cuts[i].also == Some(map as int))),
            decreases HELD - entry,
        {
            if let Some(held) = self.held_at(entry) {
                named = named || held.parts.first == map || held.parts.also == Some(map);
            }
            entry += 1;
        }
        named
    }

    /// A map that nothing names: clean, since a map is cleared when it
    /// is let go.
    fn free_map(&self) -> (map: usize)
        requires self.laid_out(), self.region_in(self.words()).shape(),
        ensures map == self.region_in(self.words()).free_map(),
    {
        if !self.is_named(0) { 0 } else if !self.is_named(1) { 1 } else if !self.is_named(2) { 2 } else { 3 }
    }

    /// An entry with no held cut.
    fn free_entry(&self) -> (entry: usize)
        requires self.laid_out(),
        ensures entry == self.region_in(self.words()).free_entry(),
    {
        if self.held_at(0).is_none() { 0 } else if self.held_at(1).is_none() { 1 } else { 2 }
    }

    /// The held cut with this number.
    pub(super) fn hold(&self, number: u64) -> (hold: Option<Held>)
        requires self.laid_out(),
        ensures match hold {
            Some(held) => held.is_cut(self.region_in(self.words())) && held.number == number,
            None => forall|e: int| !#[trigger] is_numbered(self.region_in(self.words()), number, e),
        },
    {
        let ghost r = self.region_in(self.words());
        let mut entry: usize = 0;
        while entry < HELD
            invariant self.laid_out(), r == self.region_in(self.words()), entry <= HELD, forall|e: int| 0 <= e < entry ==> !#[trigger] is_numbered(r, number, e),
            decreases HELD - entry,
        {
            if let Some(held) = self.held_at(entry) {
                if held.number == number {
                    return Some(held);
                }
            }
            entry += 1;
        }
        None
    }

    /// The held cut in this phase.
    pub(super) fn in_phase(&self, phase: Phase) -> (entry: Option<usize>)
        requires self.laid_out(), self.region_in(self.words()).shape(),
        ensures self.region_in(self.words()).in_phase(phase.it()) == match entry { Some(entry) => Some(entry as int), None => None },
    {
        let ghost r = self.region_in(self.words());
        let mut entry: usize = 0;
        while entry < HELD
            invariant self.laid_out(), r == self.region_in(self.words()), r.shape(), entry <= HELD, forall|e: int| 0 <= e < entry && #[trigger] r.held(e) ==> r.cuts[e].phase != phase.it(),
            decreases HELD - entry,
        {
            if let Some(held) = self.held_at(entry) {
                if held.phase.code() == phase.code() {
                    proof { only_in_phase(r, entry as int); }
                    return Some(entry);
                }
            }
            entry += 1;
        }
        None
    }

    /// The `lo` of a cut frozen now: the newest held cut's number, or
    /// the open map's own `lo` when none is held.
    pub(super) fn next_lo(&self) -> (lo: u64)
        requires self.laid_out(),
        ensures lo == lo_after(self.region_in(self.words())),
    {
        let holds = self.holds();
        proof { lists_all(holds@, self.region_in(self.words())); }
        if holds.is_empty() { self.load(at::OPEN_LO) } else { holds[holds.len() - 1].number }
    }

    /// Who takes the map of the held cut `cut` if it goes: the next newer
    /// one, or the open map.
    pub(super) fn heir_of(&self, cut: &Held) -> (heir: Heir)
        requires self.laid_out(), self.region_in(self.words()).shape(), cut.is_cut(self.region_in(self.words())),
        ensures heir.it() == next_after(self.region_in(self.words()), cut.entry as int),
    {
        hide(theorem::Region::shape);
        hide(lists_cuts);
        let ghost r = self.region_in(self.words());
        let holds = self.holds();
        let mut j: usize = 0;
        while j < holds.len()
            invariant r == self.region_in(self.words()), j <= holds.len(), lists_cuts(holds@, r), r.shape(), cut.is_cut(r), forall|k: int| 0 <= k < j ==> (#[trigger] holds@[k]).number <= cut.number,
            decreases holds.len() - j,
        {
            if holds[j].number > cut.number {
                proof { next_in_list(holds@, r, j as int, cut.entry as int); }
                return Heir::Cut(holds[j].entry);
            }
            j += 1;
        }
        proof { last_in_list(holds@, r, cut.entry as int); }
        Heir::Open
    }

    /// Whether held cut `number` holds the whole volume: the first cut
    /// of a state begun with nothing known, the first after a mismatch,
    /// or a cut that took such a cut's map. Its upload needs no base.
    pub fn is_whole_cut(&self, number: u64) -> (whole: bool)
        requires self.ready(),
        ensures whole == exists|e: int| #[trigger] is_numbered(self.region_in(self.words()), number, e) && self.region_in(self.words()).is_whole(e),
    {
        proof { numbers_differ(self.region_in(self.words())); }
        match self.hold(number) {
            Some(held) => {
                assert(is_numbered(self.region_in(self.words()), number, held.entry as int));
                self.is_whole(&held)
            }
            None => false,
        }
    }

    /// The held cuts, oldest first.
    pub fn held(&self) -> (held: Vec<HeldCut>)
        requires self.laid_out(),
        ensures self.tells_all(held@),
    {
        let holds = self.holds();
        let mut held: Vec<HeldCut> = Vec::with_capacity(HELD);
        let mut j: usize = 0;
        while j < holds.len()
            invariant
                self.laid_out(), j <= holds.len(), held.len() == j, lists_cuts(holds@, self.region_in(self.words())),
                forall|k: int| 0 <= k < j ==> (#[trigger] held@[k]).tells(holds@[k], self.words()),
            decreases holds.len() - j,
        {
            let cut = holds[j];
            let base = cut_base(cut.entry);
            held.push(HeldCut { number: cut.number, lo: cut.lo, phase: cut.phase, itself: self.load(base + 3) == 1, state: self.state_at(base + 4) });
            j += 1;
        }
        held
    }
}

// ---- the pool's states: the mark and the newest cut's ----

impl<R: Region> CutState<R> {
    pub(super) fn state_at(&self, base: usize) -> (state: State)
        requires base + STATE_WORDS <= self.words().len(), base + STATE_WORDS <= usize::MAX,
        ensures state_words(state) == self.words().subrange(base as int, base + STATE_WORDS),
    {
        let mut root = [0u64; ROOT];
        let mut i: usize = 0;
        while i < ROOT
            invariant
                base + STATE_WORDS <= self.words().len(), base + STATE_WORDS <= usize::MAX, i <= ROOT,
                forall|k: int| 0 <= k < i ==> #[trigger] root@[k] == self.words()[base + 1 + k],
            decreases ROOT - i,
        {
            root[i] = self.load(base + 1 + i);
            i += 1;
        }
        let state = State { txg: self.load(base), root };
        proof {
            let words = self.words().subrange(base as int, base + STATE_WORDS);
            assert forall|k: int| 0 <= k < STATE_WORDS implies #[trigger] words[k] == state_words(state)[k] by { if k > 0 { assert(self.words()[base + 1 + (k - 1)] == root@[k - 1]); } }
            assert(words =~= state_words(state));
        }
        state
    }

    /// Store the words of `state` from `base` on.
    fn put_state(&mut self, base: usize, state: &State)
        requires
            base + STATE_WORDS <= old(self).words().len(), base + STATE_WORDS <= usize::MAX,
            forall|v: Seq<u64>| #[trigger] beside_state(old(self).words(), v, base as int) ==> (old(self).over_region().rule())(v),
        ensures
            *final(self) == (CutState { region: final(self).region, ..*old(self) }), final(self).beside_same(old(self)),
            beside_state(old(self).words(), final(self).words(), base as int),
            final(self).words().subrange(base as int, base + STATE_WORDS) == state_words(*state),
    {
        assert(beside_state(self.words(), self.words().update(base as int, state.txg), base as int));
        self.region.store(base, state.txg);
        let mut i: usize = 0;
        while i < ROOT
            invariant
                base + STATE_WORDS <= self.words().len(), base + STATE_WORDS <= usize::MAX, i <= ROOT,
                forall|v: Seq<u64>| #[trigger] beside_state(old(self).words(), v, base as int) ==> (old(self).over_region().rule())(v),
                *self == (CutState { region: self.region, ..*old(self) }), self.beside_same(old(self)),
                beside_state(old(self).words(), self.words(), base as int),
                self.words()[base as int] == state.txg, forall|k: int| 0 <= k < i ==> #[trigger] self.words()[base + 1 + k] == state.root@[k],
            decreases ROOT - i,
        {
            assert(beside_state(old(self).words(), self.words().update(base + 1 + i, state.root@[i as int]), base as int));
            self.region.store(base + 1 + i, state.root[i]);
            i += 1;
        }
        proof {
            let words = self.words().subrange(base as int, base + STATE_WORDS);
            assert forall|k: int| 0 <= k < STATE_WORDS implies #[trigger] words[k] == state_words(*state)[k] by { if k > 0 { assert(self.words()[base + 1 + (k - 1)] == state.root@[k - 1]); } }
            assert(words =~= state_words(*state));
        }
    }

    /// A state held in one of two slots, chosen by `sel`: written into
    /// the other slot, then chosen by one store.
    /// `flags` go into the selector beside the slot's number.
    pub(super) fn put_double(&mut self, sel: usize, slots: usize, state: Option<&State>, flags: u64)
        requires
            sel < slots, slots + 34 <= old(self).words().len(), slots + 34 <= usize::MAX, flags == 0 || (flags == 0x100 && state is Some),
            forall|v: Seq<u64>| #[trigger] doubling(old(self).words(), v, sel as int, slots as int, words_in(state), flags) ==> (old(self).over_region().rule())(v),
        ensures
            *final(self) == (CutState { region: final(self).region, ..*old(self) }), final(self).beside_same(old(self)),
            beside_double(old(self).words(), final(self).words(), sel as int, slots as int),
            chosen(final(self).words(), sel as int, slots as int, words_in(state), flags),
    {
        let ghost v0 = self.words();
        assert(0u64 & 0xff == 0 && 0u64 & 0x100 == 0) by (bit_vector);
        let Some(state) = state else {
            assert(doubling(v0, v0.update(sel as int, 0), sel as int, slots as int, None, 0));
            self.region.store(sel, 0);
            return;
        };
        let next: u64 = if self.load(sel) & SEL_SLOT == 1 { 2 } else { 1 };
        let base = slots + (next as usize - 1) * STATE_WORDS;
        proof {
            assert forall|v: Seq<u64>| #[trigger] beside_state(v0, v, base as int) implies (self.region.rule())(v) by {
                assert(v.subrange(slots as int, slots + 17) =~= v0.subrange(slots as int, slots + 17) || next == 1);
                assert(v.subrange(slots + 17, slots + 34) =~= v0.subrange(slots + 17, slots + 34) || next == 2);
                assert(doubling(v0, v, sel as int, slots as int, words_in(Some(state)), flags));
            }
        }
        self.put_state(base, state);
        proof {
            let (v1, v) = (self.words(), self.words().update(sel as int, next | flags));
            assert((next | flags) & 0xff == next && (next | flags) & 0x100 == flags && (next | flags) < 0x200) by (bit_vector)
                requires next == 1 || next == 2, flags == 0 || flags == 0x100;
            assert(v.subrange(base as int, base + 17) =~= v1.subrange(base as int, base + 17));
            assert(doubling(v0, v, sel as int, slots as int, words_in(Some(state)), flags));
        }
        self.region.store(sel, next | flags);
    }

    fn double(&self, sel: usize, slots: usize) -> (state: Option<State>)
        requires sel < self.words().len(), slots + 34 <= self.words().len(), slots + 34 <= usize::MAX,
        ensures words_of_state(state) == double(self.words(), sel as int, slots as int),
    {
        let slot = self.load(sel) & SEL_SLOT;
        if slot == 1 { Some(self.state_at(slots)) } else if slot == 2 { Some(self.state_at(slots + STATE_WORDS)) } else { None }
    }

    /// The mark: the state of an applied uberblock write that no cut has
    /// taken yet.
    pub fn mark(&self) -> (state: Option<State>)
        requires self.laid_out(),
        ensures words_of_state(state) == mark_of(self.words()),
    {
        self.double(at::MARK_SEL, at::MARK)
    }

    /// Record the mark, before the write's completion goes to the
    /// transport; `None` clears it.
    pub fn set_mark(&mut self, state: Option<&State>)
        requires
            old(self).ready(),
            forall|v: Seq<u64>| #[trigger] doubling(old(self).words(), v, at::MARK_SEL as int, at::MARK as int, words_in(state), 0) ==> (old(self).over_region().rule())(v),
        ensures
            final(self).ready(), final(self).like(old(self), 0), final(self).beside_same(old(self)),
            beside_double(old(self).words(), final(self).words(), at::MARK_SEL as int, at::MARK as int),
            chosen(final(self).words(), at::MARK_SEL as int, at::MARK as int, words_in(state), 0),
            forall|s: theorem::State| #[trigger] old(self).rests(s) ==> final(self).rests(s),
    {
        self.put_double(at::MARK_SEL, at::MARK, state, 0);
        proof {
            old(self).beside_cuts(self.words());
            if old(self).newest_known() { newest_stays(old(self), self); }
        }
    }

    /// The newest cut's state, which a repeat may equal.
    pub fn newest(&self) -> (state: Option<State>)
        requires self.laid_out(),
        ensures words_of_state(state) == newest_of(self.words()).0,
    {
        self.double(at::NEWEST_SEL, at::NEWEST)
    }

    /// The newest cut's state and whether that cut opens as itself,
    /// which stays known after the cut is let go or abandoned.
    pub fn newest_cut(&self) -> (newest: Option<(State, bool)>)
        requires self.laid_out(),
        ensures match newest {
            Some((state, itself)) => newest_of(self.words()).0 == Some(state_words(state)) && itself == (newest_of(self.words()).1 != 0),
            None => newest_of(self.words()).0 is None,
        },
    {
        let itself = self.load(at::NEWEST_SEL) & NEWEST_ITSELF != 0;
        let state = self.newest()?;
        Some((state, itself))
    }

    pub(super) fn put_newest(&mut self, state: &State, itself: bool)
        requires
            old(self).laid_out(),
            forall|v: Seq<u64>| #[trigger] doubling(old(self).words(), v, at::NEWEST_SEL as int, at::NEWEST as int, Some(state_words(*state)), newest_is(state_words(*state), itself).1)
                ==> (old(self).over_region().rule())(v),
        ensures
            *final(self) == (CutState { region: final(self).region, ..*old(self) }), final(self).beside_same(old(self)),
            beside_double(old(self).words(), final(self).words(), at::NEWEST_SEL as int, at::NEWEST as int),
            newest_of(final(self).words()) == newest_is(state_words(*state), itself),
            chosen(final(self).words(), at::NEWEST_SEL as int, at::NEWEST as int, Some(state_words(*state)), newest_is(state_words(*state), itself).1),
    {
        let flags = if itself { NEWEST_ITSELF } else { 0 };
        assert(words_in(Some(state)) == Some(state_words(*state)) && flags == newest_is(state_words(*state), itself).1);
        self.put_double(at::NEWEST_SEL, at::NEWEST, Some(state), flags);
    }
}

/// The words of a state's root block pointer.
const ROOT: usize = STATE_WORDS - 1;

/// Whether `state` is `other`, word by word.
pub(super) fn is_same(state: &State, other: &State) -> (same: bool)
    ensures same == (state_words(*state) == state_words(*other)),
{
    let mut same = state.txg == other.txg;
    let mut i: usize = 0;
    while i < ROOT
        invariant i <= ROOT, same == (state.txg == other.txg && forall|k: int| 0 <= k < i ==> #[trigger] state.root@[k] == other.root@[k]),
        decreases ROOT - i,
    {
        same = same && state.root[i] == other.root[i];
        i += 1;
    }
    proof {
        let (a, b) = (state_words(*state), state_words(*other));
        if same { assert(a =~= b); }
        if a == b {
            assert(a[0] == b[0]);
            assert forall|k: int| 0 <= k < ROOT implies #[trigger] state.root@[k] == other.root@[k] by { assert(a[k + 1] == b[k + 1]); }
        }
    }
    same
}

} // verus!
