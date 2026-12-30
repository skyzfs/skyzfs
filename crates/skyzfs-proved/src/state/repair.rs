//! A start takes the state up: it finishes what a death interrupted, or
//! undoes it (rules P5, P27, P40, P52 to P54, P56, P63). And the note of what
//! the pool's imports read, which it makes room for.

use super::{cuts::is_same, *};
#[cfg(verus_keep_ghost)]
use super::{cuts::lives, lemmas::*, starts::*, steps::*, stores::*};
#[cfg(verus_keep_ghost)]
use crate::cuts::{model, proof::*, stores::*, takings};
use crate::cuts::{model::World, spec as theorem};

verus! {

impl<R: Region> CutState<R> {
    /// Take up this state, read with [`CutState::view`] and trusted, as
    /// a start does once it has written `start` as the volume's start
    /// token: the state is kept under that token from its first store,
    /// and then what a death interrupted is finished. A start lost
    /// while it finishes leaves a state the next start takes up and
    /// finishes; one lost before leaves the token it found, which the
    /// next start no longer finds.
    ///
    /// A state of version 3 becomes one of version 4 where the region has
    /// room for the note: the note's words are zeros, which is no note,
    /// before the store of the version, and nothing else of the state is
    /// changed.
    #[verifier::spinoff_prover]
    pub fn take_up(self, start: [u8; 16]) -> (state: Self)
        requires self.may_take_up(start@),
        ensures state.beside_same(&self), exists|stays: bool| #[trigger] state.taken_up(&self, start@, stays),
    {
        hide(CutState::found);
        hide(CutState::starting);
        hide(CutState::renewed);
        hide(CutState::after_takings);
        hide(CutState::own_stays);
        hide(CutState::so_far);
        hide(CutState::taken_up);
        hide(CutState::newest_due);
        hide(CutState::mark_due);
        hide(CutState::given_up);
        hide(CutState::held_to);
        hide(World::settle_takings);
        hide(World::settle_rest);
        hide(theorem::State::rule);
        hide(gone_counted);
        let ghost s = choose|s: theorem::State| #[trigger] self.found(s) && forall|v: Seq<u64>| #[trigger] self.starting(s, start@, v) ==> (self.over_region().rule())(v);
        let mut state = self;
        state.renew(start, Ghost(s));
        let ghost renewed = state;
        proof { self.renewed_right(&state, s, start@); }
        state.know_newest(Ghost(self), Ghost(s), Ghost(start@));
        let ghost (known, w) = (state, alive(s, self.own_stays()));
        let ghost t = w.settle_takings().state;
        proof { self.is_known(&renewed, &state, s, start@); }
        state.settle_takings(Ghost(w));
        proof { takings_less(w); assert(t == self.after_takings(s)) by { reveal(CutState::after_takings); } self.may_count_gone(&known, &state, s, t, start@); }
        let ghost gone = state;
        state.count_gone();
        let ghost mid = state;
        proof { gone.one_aside(&mid, at::ABANDONED, gone_counted(&gone)); self.repairs(&state, s, t, start@); }
        let Ghost(stays) = state.settle_rest(Ghost(t));
        proof { self.is_taken_up(&known, &gone, &mid, &state, s, start@, stays); }
        state
    }

    /// The stores before the repair: the token, and the note's zeros and then
    /// the version, where there is room for the note.
    fn renew(&mut self, start: [u8; 16], Ghost(s): Ghost<theorem::State>)
        requires old(self).found(s), forall|v: Seq<u64>| #[trigger] old(self).starting(s, start@, v) ==> (old(self).over_region().rule())(v),
        ensures
            final(self).words() == old(self).renewed(start@), final(self).laid_out(), final(self).beside_same(old(self)),
            *final(self) == (CutState { region: final(self).region, note_base: if old(self).has_room() { Some(note_at(old(self).blocks as int, old(self).capacity as int) as usize) } else { old(self).note_base }, ..*old(self) }),
    {
        proof { assert forall|v: Seq<u64>| #[trigger] renamed(self.words(), v, start@) implies (self.region.rule())(v) by { assert(self.starting(s, start@, v)); } }
        self.keep_under(start);
        if self.load(at::VERSION) == NOTE_SINCE - 1 {
            let note = note_base(self.blocks, self.capacity);
            if self.region.words() - note >= NOTE_WORDS {
                let mut i: usize = 0;
                while i < NOTE_WORDS
                    invariant
                        i <= NOTE_WORDS, old(self).has_room(), note == note_at(old(self).blocks as int, old(self).capacity as int), note + 3 <= self.words().len(), note + 3 <= usize::MAX, at::HEADER <= note,
                        self.words().len() == old(self).words().len(), *self == (CutState { region: self.region, ..*old(self) }), self.beside_same(old(self)),
                        forall|v: Seq<u64>| #[trigger] old(self).starting(s, start@, v) ==> (old(self).over_region().rule())(v),
                        forall|k: int| 0 <= k < self.words().len() ==> #[trigger] self.words()[k] == if k == at::VERSION || note + i <= k < note + 3 { old(self).words()[k] } else { old(self).renewed(start@)[k] },
                    decreases NOTE_WORDS - i,
                {
                    assert(old(self).starting(s, start@, self.words().update(note + i, 0)));
                    self.region.store(note + i, 0);
                    i += 1;
                }
                proof {
                    let v = self.words().update(at::VERSION as int, NOTE_SINCE);
                    assert(v =~= old(self).renewed(start@));
                    old(self).renewed_settles(s, start@);
                }
                self.region.store(at::VERSION, NOTE_SINCE);
                self.note_base = Some(note);
            }
        }
        assert(self.words() =~= old(self).renewed(start@));
    }

    /// The newest state is that of the last cut made, if a death came between
    /// the count and the record of it; and the mark goes if it is that one.
    fn know_newest(&mut self, Ghost(before): Ghost<Self>, Ghost(s): Ghost<theorem::State>, Ghost(start): Ghost<Seq<u8>>)
        requires
            before.found(s), forall|v: Seq<u64>| #[trigger] before.starting(s, start, v) ==> (before.over_region().rule())(v), old(self).beside_same(&before),
            old(self).stands(s), old(self).words() == before.renewed(start), old(self).blocks == before.blocks, old(self).capacity == before.capacity,
        ensures
            *final(self) == (CutState { region: final(self).region, ..*old(self) }), final(self).beside_same(old(self)), before.names_move(old(self).words(), final(self).words()),
            newest_of(final(self).words()) == before.newest_due(), mark_of(final(self).words()) == before.mark_due(),
    {
        hide(CutState::starting);
        hide(CutState::newest_due);
        hide(CutState::renewed);
        hide(CutState::found);
        hide(newest_of);
        hide(mark_of);
        let holds = self.holds();
        proof { reveal(CutState::found); before.names_same(start); ends_of_list(holds@, s.region); }
        if !holds.is_empty() && holds[holds.len() - 1].number == self.count() {
            let base = cut_base(holds[holds.len() - 1].entry);
            let (state, itself) = (self.state_at(base + 4), self.load(base + 3) == 1);
            proof { before.last_made(self, s, holds@.last(), state_words(state), itself); }
            let known = match self.newest_cut() { Some((newest, flag)) => is_same(&newest, &state) && flag == itself, None => false };
            proof { flag_of(self.words()); }
            if !known {
                proof {
                    assert forall|v: Seq<u64>| #[trigger] doubling(self.words(), v, at::NEWEST_SEL as int, at::NEWEST as int, Some(state_words(state)), newest_is(state_words(state), itself).1) implies (self.region.rule())(v) by {
                        newest_stored(self.words(), v, state_words(state), itself);
                        before.names_settle(s, start, v);
                    }
                }
                self.put_newest(&state, itself);
                proof { newest_stored(old(self).words(), self.words(), state_words(state), itself); }
            }
        } else {
            proof { before.none_made(holds@, s); }
        }
        assert(newest_of(self.words()) == before.newest_due() && mark_of(self.words()) == mark_of(before.words()));
        if let (Some(mark), Some(newest)) = (self.mark(), self.newest()) {
            if is_same(&mark, &newest) {
                let ghost now = self.words();
                proof {
                    assert forall|v: Seq<u64>| #[trigger] doubling(now, v, at::MARK_SEL as int, at::MARK as int, None, 0) implies (self.region.rule())(v) by {
                        mark_cleared(now, v);
                        before.names_settle(s, start, v);
                    }
                }
                self.put_double(at::MARK_SEL, at::MARK, None, 0);
                proof { mark_cleared(now, self.words()); assert(mark_of(self.words()) is None) by { reveal(mark_of); } }
            }
        }
    }

    /// An entry that was not counted is no cut.
    fn forget(&mut self, entry: usize, Ghost(w): Ghost<World>)
        requires old(self).stands(w.state), old(self).held_to(w.state), lives(w, 1), no_discards(w.state), entry < HELD,
        ensures final(self).went(old(self), w.forget_uncounted(entry as int).state), final(self).maps_same(old(self)), lives(w.forget_uncounted(entry as int), w.steps - 1), w.forget_uncounted(entry as int).fate == w.fate, no_discards(w.forget_uncounted(entry as int).state),
    {
        let base = cut_base(entry);
        proof { forget_keeps(w, entry as int); entry_words(entry as int); }
        if self.load(base) > self.count() {
            proof { self.one_word(base as int, 0); }
            self.put(base, 0, Ghost(w.state), Ghost(w.forget_uncounted(entry as int).state));
        }
    }

    fn forget_all(&mut self, Ghost(w): Ghost<World>)
        requires old(self).stands(w.state), old(self).held_to(w.state), lives(w, 3), no_discards(w.state),
        ensures ({
            let w1 = w.forget_uncounted(0).forget_uncounted(1).forget_uncounted(2);
            final(self).went(old(self), w1.state) && lives(w1, w.steps - 3) && w1.fate == w.fate && final(self).own_stays() == old(self).own_stays()
        }),
    {
        hide(theorem::State::rule);
        hide(World::forget_uncounted);
        hide(CutState::own_stays);
        self.forget(0, Ghost(w));
        self.forget(1, Ghost(w.forget_uncounted(0)));
        self.forget(2, Ghost(w.forget_uncounted(0).forget_uncounted(1)));
        proof { forgotten(w); maps_fit(old(self)); shape_of(w.state); old(self).own_stays_still(self); }
    }

    /// The first part of the repair: no entry is uncounted, and no map is in
    /// two parts. A taking whose donor is still held goes on: the heir names
    /// the donor's map, the donor goes, and the move is finished.
    #[verifier::spinoff_prover]
    fn settle_takings(&mut self, Ghost(w): Ghost<World>)
        requires
            old(self).stands(w.state), old(self).held_to(w.state), lives(w, 30), no_discards(w.state),
            forall|n: nat| #[trigger] (w.fate.first_is_larger)(n) == old(self).own_stays(),
        ensures final(self).went(old(self), w.settle_takings().state), !w.settle_takings().dead,
    {
        hide(theorem::State::rule);
        hide(World::finish);
        hide(World::give);
        hide(World::forget_uncounted);
        hide(World::left_taking);
        hide(CutState::own_stays);
        hide(CutState::held_to);
        hide(CutState::stands);
        hide(CutState::went_from);
        broadcast use went_after;
        let ghost w1 = w.forget_uncounted(0).forget_uncounted(1).forget_uncounted(2);
        self.forget_all(Ghost(w));
        proof { reveal(CutState::stands); all_forgotten(w); left_given(w1); shape_of(w1.state); }
        let ghost mut w2 = w1;
        if let Some((donor, heir)) = self.left_taking() {
            proof { own_part(self.region_in(self.words()), heir.it()); reveal(CutState::own_stays); w2 = w1.give(donor as int, heir.it()); }
            self.give(donor, heir, Ghost(w1));
            proof { takings::give_keeps(w1, donor as int, heir.it()); }
        }
        let ghost w3 = w2.finish_held(0);
        let ghost w4 = w3.finish_held(1);
        let ghost w5 = w4.finish_held(2);
        self.finish_one(Heir::Cut(0), Ghost(w2));
        self.finish_one(Heir::Cut(1), Ghost(w3));
        self.finish_one(Heir::Cut(2), Ghost(w4));
        self.finish_one(Heir::Open, Ghost(w5));
    }

    /// The parts of `heir`'s map are one, if it is there.
    fn finish_one(&mut self, heir: Heir, Ghost(w): Ghost<World>)
        requires
            old(self).stands(w.state), old(self).held_to(w.state), lives(w, 4), resting(w), heir matches Heir::Cut(entry) ==> entry < HELD,
            no_taking(w.region()) || forall|n: nat| #[trigger] (w.fate.first_is_larger)(n) == old(self).own_stays(),
        ensures ({
            let w2 = finish_of(w, heir.it());
            &&& final(self).went(old(self), w2.state) && lives(w2, w.steps - 4) && resting(w2)
            &&& no_taking(w2.region()) || forall|n: nat| #[trigger] (w2.fate.first_is_larger)(n) == final(self).own_stays()
        }),
    {
        hide(theorem::State::rule);
        let there = match heir { Heir::Cut(entry) => self.held_at(entry).is_some(), Heir::Open => true };
        proof { finish_rests(w, heir.it()); }
        if there {
            proof { if w.region().also_of(heir.it()) is Some { own_part(w.region(), heir.it()); } takings::finish_keeps(w, heir.it()); }
            self.finish(heir, Ghost(w));
        }
    }

    /// The taking that a death left, if its donor is still held.
    fn left_taking(&self) -> (taken: Option<(usize, Heir)>)
        requires self.laid_out(), self.region_in(self.words()).shape(),
        ensures forall|w: World| #[trigger] w.region() == self.region_in(self.words()) ==> w.left_taking() == match taken { Some((donor, heir)) => Some((donor as int, heir.it())), None => None },
            taken matches Some((donor, heir)) ==> donor < HELD && names(self.region_in(self.words()), heir.it(), donor as int),
    {
        let ghost r = self.region_in(self.words());
        if let Some(donor) = self.donor_of(Heir::Open) {
            return Some((donor, Heir::Open));
        }
        let mut entry: usize = 0;
        while entry < HELD
            invariant
                self.laid_out(), r == self.region_in(self.words()), r.shape(), entry <= HELD, donor_in(r, model::Heir::Open) is None,
                forall|i: int| 0 <= i < entry && #[trigger] r.held(i) ==> donor_in(r, model::Heir::Cut(i)) is None,
            decreases HELD - entry,
        {
            if self.held_at(entry).is_some() {
                if let Some(donor) = self.donor_of(Heir::Cut(entry)) {
                    return Some((donor, Heir::Cut(entry)));
                }
            }
            entry += 1;
        }
        None
    }

    /// The held cut whose map `heir` names as the second part of its own.
    fn donor_of(&self, heir: Heir) -> (donor: Option<usize>)
        requires self.laid_out(), self.region_in(self.words()).shape(), heir matches Heir::Cut(entry) ==> self.region_in(self.words()).held(entry as int),
        ensures
            donor_in(self.region_in(self.words()), heir.it()) == match donor { Some(donor) => Some(donor as int), None => None },
            donor matches Some(donor) ==> donor < HELD && names(self.region_in(self.words()), heir.it(), donor as int),
    {
        let ghost r = self.region_in(self.words());
        proof { donor_found(r, heir.it()); }
        let also = self.parts_of(heir).also;
        let mut entry: usize = 0;
        while entry < HELD
            invariant
                self.laid_out(), r == self.region_in(self.words()), r.shape(), entry <= HELD, heir matches Heir::Cut(e) ==> r.held(e as int), r.also_of(heir.it()) == match also { Some(also) => Some(also as int), None => None },
                forall|i: int| 0 <= i < entry && #[trigger] r.held(i) ==> r.also_of(heir.it()) != Some(r.cuts[i].first),
            decreases HELD - entry,
        {
            if let Some(held) = self.held_at(entry) {
                if also == Some(held.parts.first) {
                    proof { only_donor(r, heir.it(), entry as int); }
                    return Some(entry);
                }
            }
            entry += 1;
        }
        None
    }

    /// A cut that was being given up counts if it is gone; if it is held, the
    /// death came before its heir named its map, and it is not given up.
    fn count_gone(&mut self)
        requires old(self).laid_out(), open_of(old(self).words()[at::ABANDONED as int]) <= HELD, (old(self).over_region().rule())(old(self).words().update(at::ABANDONED as int, gone_counted(old(self)))),
        ensures
            final(self).words() == old(self).words().update(at::ABANDONED as int, gone_counted(old(self))),
            *final(self) == (CutState { region: final(self).region, ..*old(self) }), final(self).beside_same(old(self)),
    {
        let word = self.load(at::ABANDONED);
        let entry = (word >> ABANDONING_SHIFT) as usize;
        proof { all_count(word); assert(word & 0xff_ffff_ffff_ffff <= 0xff_ffff_ffff_ffff) by (bit_vector); }
        if entry != 0 {
            let gone = if self.held_at(entry - 1).is_none() { 1 } else { 0 };
            self.region.store(at::ABANDONED, (word & COUNT_MASK) + gone);
        } else {
            assert(self.words() =~= self.words().update(at::ABANDONED as int, word));
        }
    }

    /// The second part: every cut whose flush was under way takes the start's
    /// sync as its flush; the oldest whose flush completed is the one being
    /// uploaded if none is; every map nothing names is cleared; and the
    /// records and the hole set go that no cut needs.
    #[verifier::spinoff_prover]
    fn settle_rest(&mut self, Ghost(t): Ghost<theorem::State>) -> (stays: Ghost<bool>)
        requires old(self).stands(t), old(self).held_to(t), old(self).can_count(), calm(t),
        ensures
            final(self).stands(alive(t, stays@).settle_rest().state), !alive(t, stays@).settle_rest().dead,
            final(self).went_from(old(self), if t.region.in_phase(theorem::Phase::Flushing) is Some && t.region.in_phase(theorem::Phase::Waiting) is Some { 1 } else { 0 }),
    {
        hide(theorem::State::rule);
        hide(World::flushed);
        hide(World::let_go);
        hide(World::free_unneeded);
        hide(World::drop_unneeded_holes);
        hide(World::next_uploads);
        hide(calm);
        hide(takings::tidy);
        hide(CutState::held_to);
        hide(CutState::stands);
        hide(CutState::went_from);
        broadcast use went_after;
        proof { reveal(CutState::stands); shape_of(t); }
        let flushing = self.in_phase(Phase::Flushing);
        let ghost stays = t.region.in_phase(theorem::Phase::Waiting) matches Some(d) && flushing matches Some(i) && self.heir_stays(d, model::Heir::Cut(i as int));
        let ghost w = alive(t, stays);
        proof { phase_found(t.region, theorem::Phase::Flushing); }
        if let Some(entry) = flushing {
            self.flush_done(entry, Ghost(w));
        }
        let ghost w1 = if flushing is Some { w.flushed(flushing->0 as int, t.cache) } else { w };
        let ghost w2 = w1.next_uploads();
        proof {
            if flushing is Some { flushed_keeps(w, flushing->0 as int, t.cache); }
            now_uploads(w1);
            let_go_keeps(w2, 0);
            let_go_keeps(w2.let_go(0), 1);
            let_go_keeps(w2.let_go(0).let_go(1), 2);
            let_go_keeps(w2.let_go(0).let_go(1).let_go(2), 3);
        }
        self.next_uploads(Ghost(w1));
        self.let_go(0, Ghost(w2));
        self.let_go(1, Ghost(w2.let_go(0)));
        self.let_go(2, Ghost(w2.let_go(0).let_go(1)));
        self.let_go(3, Ghost(w2.let_go(0).let_go(1).let_go(2)));
        proof { step_free(w2.let_go(0).let_go(1).let_go(2).let_go(3), t.cache); }
        self.free(Ghost(w2.let_go(0).let_go(1).let_go(2).let_go(3)));
        self.drop_unneeded_holes(Ghost(w2.let_go(0).let_go(1).let_go(2).let_go(3).free_unneeded(t.cache)));
        Ghost(stays)
    }

    // ---- the imports' note ----

    /// The note of what the pool's imports read, as [`CutState::set_note`]
    /// left it. `None` where no daemon has kept one: in a state just begun,
    /// and in one from before the note.
    pub fn note(&self) -> (note: Option<[u64; NOTE_WORDS]>)
        requires self.laid_out(),
        ensures note is Some <==> self.has_note(), note matches Some(note) ==> self.notes(note@),
    {
        let base = self.note_base?;
        let first = self.load(base);
        if first & NOTE_KEPT != 0 { Some([first & !NOTE_KEPT, self.load(base + 1), self.load(base + 2)]) } else { None }
    }

    /// Record the note, before the request that changed it is answered: the
    /// first word first, so a death in between leaves its flags as they are
    /// to be, and bits of before. Its top bit is the state's. A state with
    /// no room for a note keeps none.
    pub fn set_note(&mut self, note: [u64; NOTE_WORDS])
        requires
            old(self).ready(),
            forall|n: int| 0 < n <= 3 ==> (old(self).over_region().rule())(#[trigger] old(self).noted(note@, n)),
        ensures
            final(self).ready(), final(self).like(old(self), 0), final(self).beside_same(old(self)), final(self).words() == old(self).noted(note@, 3),
            final(self).keeps_note(note@),
            forall|s: theorem::State| #[trigger] old(self).rests(s) ==> final(self).rests(s),
    {
        let Some(base) = self.note_base else { return; };
        let mut i: usize = 0;
        while i < NOTE_WORDS
            invariant
                i <= NOTE_WORDS, old(self).ready(), old(self).note_base == Some(base), self.words() == old(self).noted(note@, i as int),
                *self == (CutState { region: self.region, ..*old(self) }), self.beside_same(old(self)),
                forall|n: int| 0 < n <= 3 ==> (old(self).over_region().rule())(#[trigger] old(self).noted(note@, n)),
            decreases NOTE_WORDS - i,
        {
            let word = if i == 0 { note[0] | NOTE_KEPT } else { note[i] };
            assert(self.words().update(base + i, word) =~= old(self).noted(note@, i + 1));
            if self.load(base + i) != word { self.region.store(base + i, word); }
            assert(self.words() =~= old(self).noted(note@, i + 1));
            i += 1;
        }
        proof {
            let first = note[0];
            assert((first | (1u64 << 63)) & (1u64 << 63) != 0 && (first & (1u64 << 63) == 0 ==> (first | (1u64 << 63)) & !(1u64 << 63) == first)) by (bit_vector);
            old(self).beside_cuts(self.words());
            if old(self).newest_known() { newest_stays(old(self), self); }
        }
    }
}

} // verus!
