//! What a change does when a copy does not fit under the bound, or cannot
//! be made: a held cut is given up (rules P11, P13, P14, P24, P27, P45).

use super::*;
#[cfg(verus_keep_ghost)]
use super::{cuts::lives, lemmas::*, steps::*, stores::*};
use super::{lemmas::Way, records::Step, spec::Turn};
#[cfg(verus_keep_ghost)]
use crate::cuts::{model, proof::*, takings::may_give};
use crate::cuts::{model::World, spec as theorem};

verus! {

impl<R: Region> CutState<R> {
    /// Held cut `cut` is given up: its map goes to the next newer cut, or to
    /// the open map if it is the last; and if it was the one being uploaded,
    /// the cut that waits is that now.
    ///
    /// Its entry is recorded first, and the count moves with the store that
    /// takes the entry away, after the cut is gone: a start that finds the
    /// entry counts the cut if it is gone, which is exact whatever store a
    /// death came at (the review of #98).
    #[verifier::spinoff_prover]
    pub(super) fn abandon(&mut self, cut: &Held)
        requires cut.is_cut(old(self).region_in(old(self).words())), old(self).may_abandon(cut.entry as int),
        ensures
            final(self).went_without(old(self), 1),
            forall|s: theorem::State| #[trigger] old(self).rests(s) ==> final(self).rests(old(self).after_abandon(s, cut.entry as int)),
    {
        hide(nothing_left);
        hide(CutState::newest_known);
        hide(World::give);
        hide(World::next_uploads);
        hide(World::free_unneeded);
        hide(theorem::State::rule);
        let ghost e = cut.entry as int;
        let ghost s = choose|s: theorem::State| #[trigger] self.rests(s) && forall|v: Seq<u64>| #[trigger] self.abandoning(s, v, e) ==> (self.over_region().rule())(v);
        let heir = self.heir_of(cut);
        let ghost (h, w) = (heir.it(), self.on(s, Some(e), heir.it()));
        let abandoned = self.load(at::ABANDONED);
        let word = abandoned | ((cut.entry as u64 + 1) << ABANDONING_SHIFT);
        proof {
            rest_is_calm(s);
            may_give_next(s, e);
            self.entry_recorded(s, e, word);
            given_up_steps(w, e, h);
        }
        self.region.store(at::ABANDONED, word);
        let ghost mid = *self;
        proof { old(self).is_recorded(self, s, e, word); }
        self.give(cut.entry, heir, Ghost(w));
        self.next_uploads(Ghost(w.give(e, h)));
        self.free(Ghost(w.give(e, h).next_uploads()));
        let ghost now = *self;
        proof { old(self).may_count(&mid, self, s, e, word); }
        self.region.store(at::ABANDONED, abandoned + 1);
        proof { abandoned_right(old(self), &now, self, s, e); }
    }

    /// The cut that waits is the one being uploaded now, if none is.
    pub(super) fn next_uploads(&mut self, Ghost(w): Ghost<World>)
        requires old(self).stands(w.state), old(self).held_to(w.state), good(w), lives(w, 1),
        ensures final(self).went(old(self), w.next_uploads().state), lives(w.next_uploads(), w.steps - 1),
    {
        hide(theorem::State::rule);
        proof { now_uploads(w); }
        if let Some(waiting) = self.in_phase(Phase::Waiting) {
            if self.in_phase(Phase::Uploading).is_none() {
                self.set_phase(waiting, Phase::Uploading, Ghost(w.state));
            }
        }
    }
}

// ---- a change ----

impl<R: Region<Rest = Beside>> CutState<R> {
    /// Blocks `first` to `first + count` are about to be written or
    /// zeroed in the open epoch. The content a held cut reads of each is
    /// copied first, whole, through `io`, and recorded; then the block's
    /// bit is set in the open map. The caller begins the change only
    /// after this returns.
    ///
    /// The change is made a part of at most [`RUN_BLOCKS`] at a time
    /// (`change_part`): its copies are made in runs, one read of the image and
    /// one write of the copies file a run (M2.2d), and not one of each a block
    /// (M2.2c). The order of the rules is the same for every block: copy
    /// whole, then record, then bit.
    ///
    /// At the bound the oldest cut goes, and with it perhaps the need: the
    /// part is planned again, under the cuts still held, until its copies
    /// fit.
    ///
    /// A copy that cannot be made (the copies file's file system is
    /// full, its write fails, or the read of the image fails) lets go
    /// the cuts that need it (`needing`), then the block's bit is set, and the
    /// change goes on from the next block, planned again, so that nothing is
    /// copied for a cut that is gone (the review of #100, its plant A9): a
    /// recovery point is worth less than the volume (the owner's ruling,
    /// through the lead, M2.2b).
    ///
    /// A run's failure is its first block's (the lead's decision, M2.2d:
    /// it lets more cuts go on an error, the safe side, and errors are
    /// rare): which block a failed read or write of several was at is not
    /// known. Where the error was a later block's own, the cuts that
    /// need the first block go too, which M2.2c, a block at a time,
    /// kept; the later block fails again when the rest is copied. Trying
    /// a failed run again block by block would keep them, but would
    /// also keep the cuts after a refusal that does not come again,
    /// which M2.2c let go (`a_refused_copy_that_lets_every_cut_go_copies_nothing_more`).
    #[verifier::spinoff_prover]
    pub fn change<Io: ?Sized>(&mut self, first: u64, count: u64, io: &mut Io) where R: Medium<Io>
        requires old(self).may_change(),
        ensures
            ({
                let end = old(self).end_of(first as int, count as int);
                &&& exists|turns: Seq<Turn<R>>, next: int| next >= end && #[trigger] leads(turns, end,
                    Turn { at: *old(self), first: first as int, next: first as int, failed: None, calls: R::calls(old(io)) }, Turn { at: *final(self), first: first as int, next, failed: None, calls: R::calls(final(io)) })
                &&& forall|b: int| first <= b < end ==> #[trigger] final(self).region_in(final(self).words()).in_open(b) && !final(self).noted_open(b)
            }),
            exists|s: theorem::State| #[trigger] final(self).rests(s) && s.files == final(self).files(),
    {
        hide(CutState::rests);
        hide(CutState::may_change);
        hide(Turn::goes_to);
        hide(CutState::went_on);
        hide(CutState::gave_up);
        hide(CutState::open_to);
        hide(CutState::crowded);
        hide(CutState::further);
        hide(CutState::plane_is);
        hide(how_many);
        hide(wrote);
        hide(leads);
        let end = if count <= self.blocks && first <= self.blocks - count { first + count } else { self.blocks };
        let ghost (zero, start) = (*self, Turn { at: *self, first: first as int, next: first as int, failed: None, calls: R::calls(io) });
        proof { self.region.rule_is(); }
        let ghost mut way = zero.sets_out(start, end as int);
        // A write wins over a discard before it in the open epoch: its
        // blocks' discard bits go before the write begins (M4.2), and
        // again once each run is recorded, since a cut abandoned at the
        // bound for the run gives its own to the open map before
        // the run's changed blocks are noted there (the heir's mask then
        // does not yet hold them).
        let ghost set_out = way;
        if first < end {
            proof { use_type_invariant(&self.maps.0); way.plane_ready(self); }
            self.clear_written(first, end, Ghost(alive(way.s, true)));
            proof { way = way.cleared(&zero, self, start, first as int, end as int); }
        }
        let mut from = first;
        while from < end
            invariant
                end == zero.end_of(first as int, count as int), end <= zero.blocks, first <= from, way.is_of(set_out), set_out.first == zero, set_out.start == start, set_out.end == end,
                way.leads_to(self, Turn { at: *self, first: first as int, next: from as int, failed: None, calls: R::calls(io) }),
                forall|b: int| first <= b < from ==> #[trigger] wrote(way.s, b),
            decreases end - from, how_many(self.region_in(self.words())),
        {
            let to = if end - from < RUN_BLOCKS { end } else { from + RUN_BLOCKS };
            let ghost (before, was) = (*self, Turn { at: *self, first: first as int, next: from as int, failed: None, calls: R::calls(io) });
            proof { use_type_invariant(&self.maps.0); way.plane_ready(self); zero.allows_part(way.s0, self, way.s, from as int, to as int); }
            let next = match self.change_part(from, to, io) {
                Step::Done => {
                    proof { self.region.rule_is(); way = way.went_on(&before, self, was, Turn { at: *self, first: first as int, next: to as int, failed: None, calls: R::calls(io) }); }
                    to
                }
                Step::AtBound => {
                    proof { some_held(self, from as int, to as int); }
                    if let Some(oldest) = self.oldest() {
                        let Ghost(now) = self.give_up(&oldest, Ghost(way));
                        proof {
                            assert(was.goes_to(Turn { at: *self, ..was }, end as int)) by { reveal(Turn::goes_to); }
                            way = way.on(&before, self, now, was, Turn { at: *self, ..was });
                        }
                    }
                    continue;
                }
                Step::Failed(block) => {
                    let ghost now = Turn { at: *self, first: first as int, next: block as int, failed: Some(block as int), calls: R::calls(io) };
                    proof { self.region.rule_is(); way = way.went_on(&before, self, was, now); use_type_invariant(&self.maps.0); way.plane_ready(self); }
                    let Ghost(went) = self.go_without(block, Ghost(way), Ghost(now));
                    proof { way = went; }
                    block + 1
                }
            };
            let ghost (before, was) = (*self, Turn { at: *self, first: first as int, next: next as int, failed: None, calls: R::calls(io) });
            let ghost ran = way;
            proof { use_type_invariant(&self.maps.0); way.plane_ready(self); }
            self.clear_written(from, next, Ghost(alive(way.s, true)));
            proof {
                way = way.cleared(&before, self, was, from as int, next as int);
                assert forall|b: int| first <= b < next implies #[trigger] wrote(way.s, b) by { assert(wrote(ran.s, b) || self.region_in(self.words()).in_open(b)); }
            }
            from = next;
        }
        proof { way.is_done(self, first as int, end as int); assert(leads(way.turns, end as int, start, Turn { at: *self, first: first as int, next: from as int, failed: None, calls: R::calls(io) })); }
    }

    /// A copy of block `block`'s content now could not be made: let go
    /// the held cut that reads that content, and every newer one, which
    /// would read it as soon as it took that cut's map. Each goes newest
    /// first and gives its map to the open map, as a cut whose flush is
    /// under way does at a freeze, and each counts as abandoned. The
    /// cuts older than the one that reads the content read their own
    /// content of the block (their copy, or the image they are uploaded
    /// onto), so they stay: the block is in the open map by then, or no cut
    /// that is left holds it.
    fn go_without(&mut self, block: u64, Ghost(way): Ghost<Way<R>>, Ghost(was): Ghost<Turn<R>>) -> (went: Ghost<Way<R>>)
        requires way.leads_to(old(self), was), block < old(self).blocks, was.failed == Some(block as int),
        ensures
            went@.leads_to(final(self), Turn { at: *final(self), next: block + 1, failed: None, ..was }), went@.is_of(way),
            how_many(final(self).region_in(final(self).words())) <= how_many(old(self).region_in(old(self).words())),
            final(self).region_in(final(self).words()).in_open(block as int), old(self).still_open(final(self)), still_wrote(way.s, went@.s),
    {
        hide(CutState::rests);
        hide(leads);
        let ghost mut way = way;
        let ghost first = way;
        while let Some(newest) = self.needing(block)
            invariant
                way.leads_to(self, Turn { at: *self, ..was }), way.is_of(first), still_wrote(first.s, way.s), block < self.blocks, was.failed == Some(block as int), old(self).still_open(self),
                how_many(self.region_in(self.words())) <= how_many(old(self).region_in(old(self).words())),
            ensures !self.is_read(block as int),
            decreases how_many(self.region_in(self.words())),
        {
            let ghost before = *self;
            let Ghost(now) = self.give_up(&newest, Ghost(way));
            proof { way = way.on(&before, self, now, Turn { at: before, ..was }, Turn { at: *self, ..was }); }
        }
        let ghost before = *self;
        proof { way.first.allows_bit(way.s0, self, way.s, block as int); }
        self.set_bits(block, block + 1);
        proof {
            way.first.further_bit(way.s0, &before, self, way.s, block as int);
            way = way.on(&before, self, self.now(way.s), Turn { at: before, ..was }, Turn { at: *self, next: block + 1, failed: None, ..was });
        }
        Ghost(way)
    }

    /// `cut` is given up, in the middle of a change or of the giving up of all.
    fn give_up(&mut self, cut: &Held, Ghost(way): Ghost<Way<R>>) -> (now: Ghost<theorem::State>)
        requires way.is_at(old(self)), cut.is_cut(old(self).region_in(old(self).words())),
        ensures
            way.first.further(way.s0, final(self), now@), still_wrote(way.s, now@), final(self).gave_up(old(self), cut.entry as int), final(self).beside_same(old(self)), old(self).still_open(final(self)),
            how_many(final(self).region_in(final(self).words())) < how_many(old(self).region_in(old(self).words())),
    {
        hide(CutState::rests);
        let ghost before = *self;
        proof { way.first.allows_giving_up(way.s0, self, way.s, cut.entry as int); }
        self.abandon(cut);
        proof { way.first.further_without(way.s0, &before, self, way.s, cut.entry as int); }
        Ghost(before.after_abandon(way.s, cut.entry as int))
    }

    /// The oldest held cut.
    fn oldest(&self) -> (oldest: Option<Held>)
        requires self.laid_out(),
        ensures match oldest {
            Some(cut) => cut.is_cut(self.region_in(self.words())) && self.region_in(self.words()).is_oldest(cut.entry as int),
            None => self.region_in(self.words()).none_held(),
        },
    {
        let holds = self.holds();
        proof { ends_of_list(holds@, self.region_in(self.words())); }
        if holds.is_empty() { None } else { Some(holds[0]) }
    }

    /// The newest held cut, if one reads what the image holds of `block` now,
    /// or a copy of it.
    pub(super) fn needing(&self, block: u64) -> (newest: Option<Held>)
        requires self.laid_out(), self.region_in(self.words()).shape(),
        ensures
            newest is Some == self.is_read(block as int),
            newest matches Some(cut) ==> cut.is_cut(self.region_in(self.words())) && self.region_in(self.words()).is_last(cut.entry as int),
    {
        let ghost r = self.region_in(self.words());
        let holds = self.holds();
        proof { ends_of_list(holds@, r); }
        if self.in_parts(self.open(), block) {
            return None;
        }
        let mut j: usize = 0;
        while j < holds.len()
            invariant
                self.laid_out(), r == self.region_in(self.words()), r.shape(), lists_cuts(holds@, r), !r.in_open(block as int), j <= holds.len(),
                forall|k: int| 0 <= k < j ==> !self.seen(self.words()).reads((#[trigger] holds@[k]).entry as int, block as int),
                holds.len() > 0 ==> r.is_last(holds@.last().entry as int),
            decreases holds.len() - j,
        {
            if self.reads_content(&holds[j], block) {
                assert(r.held(holds@[j as int].entry as int));
                return Some(holds[holds.len() - 1]);
            }
            j += 1;
        }
        None
    }
}

// ---- every cut goes ----

impl<R: Region<Rest = Beside>> CutState<R> {
    /// The row in object storage is not what the held cuts were made
    /// against (M2.4, the uploader's check: no row, another cut, another
    /// state, or a head another writer moved): every held cut is
    /// abandoned, oldest first, each counted as at the bound, and the
    /// whole volume counts as changed in the open epoch, so that the
    /// next cut holds all of it. The numbers of the cuts abandoned.
    ///
    /// Each cut goes as `CutState::abandon` lets one go, so a death at
    /// any store counts each once. The open epoch is marked only once
    /// no cut is held: a held cut that counted the whole volume does so
    /// until it is gone, since the mark moves the epoch that counts it.
    /// After a death the uploader checks again before any upload and
    /// does this again; with no cut held it only marks the open epoch.
    pub fn abandon_all(&mut self) -> (abandoned: Vec<u64>)
        requires old(self).may_start_over(Seq::empty()),
        ensures exists|states: Seq<Self>| #[trigger] gives_up_all(states, abandoned@) && states[0] == *old(self) && final(self).started_over(&states.last(), Seq::empty()),
    {
        let none = [];
        proof { assert(none@ =~= Seq::empty()); }
        self.abandon_all_present(&none)
    }

    /// [`CutState::abandon_all`] for a `cache` volume's state (M3.1c):
    /// before the open epoch is marked, the blocks of `present`, each a
    /// `(first, count)`, the blocks present in the image, are put in the
    /// open map, so that the next cut, which counts the whole volume,
    /// holds every present block and no absent one: a delta of them onto
    /// the present map's base. A death between the two stores leaves
    /// blocks in the open map and no mark, a superset of the changes;
    /// the uploader checks again and does this again.
    pub fn abandon_all_present(&mut self, present: &[(u64, u64)]) -> (abandoned: Vec<u64>)
        requires old(self).may_start_over(present@),
        ensures exists|states: Seq<Self>| #[trigger] gives_up_all(states, abandoned@) && states[0] == *old(self) && final(self).started_over(&states.last(), present@),
    {
        hide(CutState::rests);
        hide(CutState::open_to);
        hide(CutState::gave_up);
        hide(how_many);
        let ghost (zero, s0) = (*self, choose|s: theorem::State| #[trigger] self.rests(s) && s.files == self.files() && self.open_to(s)
            && forall|v: Seq<u64>| #[trigger] self.starting_over(s, v) ==> (self.over_region().rule())(v));
        let ghost mut way = Way { first: zero, s0, s: s0, turns: Seq::empty(), start: arbitrary(), end: 0 };
        let ghost mut states = seq![*self];
        let mut abandoned: Vec<u64> = Vec::new();
        proof { self.begins_at(s0); }
        while let Some(oldest) = self.oldest()
            invariant
                way.is_at(self), way.first == zero, way.s0 == s0, states.len() == abandoned.len() + 1, states[0] == zero, states.last() == *self, self.beside_same(&zero),
                forall|i: int| 0 <= i < abandoned.len() ==> #[trigger] gives_up_next(states, abandoned@, i),
            ensures self.region_in(self.words()).none_held(),
            decreases how_many(self.region_in(self.words())),
        {
            let ghost (gone, before) = (abandoned@, states);
            let Ghost(now) = self.give_up(&oldest, Ghost(way));
            abandoned.push(oldest.number);
            proof {
                way = Way { s: now, ..way };
                states = states.push(*self);
                assert forall|i: int| 0 <= i < abandoned.len() implies #[trigger] gives_up_next(states, abandoned@, i) by {
                    if i < gone.len() { assert(gives_up_next(before, gone, i)); } else { assert(before.last().region_in(before.last().words()).is_oldest(oldest.entry as int)); }
                }
            }
        }
        // Every discard bit goes (M4.2): the next cut counts the whole
        // volume (or every present block) and carries content, also for
        // a block trimmed before a rewind that the rewound pool needs.
        // The plane is in memory, so where this falls among the stores
        // changes nothing a death leaves.
        self.clear_discards();
        self.count_all(present, Ghost(way), Ghost(states.last()));
        proof { assert(gives_up_all(states, abandoned@)); }
        abandoned
    }

    /// With no cut held, the blocks of `present` go into the open map, and
    /// the whole volume counts as changed in this epoch. `first` is the
    /// state before any cut went, and `now` the one before the discards did.
    fn count_all(&mut self, present: &[(u64, u64)], Ghost(way): Ghost<Way<R>>, Ghost(now): Ghost<Self>)
        requires
            way.first.further(way.s0, &now, way.s), way.first.may_start_over(present@), now.beside_same(&way.first), way.s.region.none_held(), old(self).forgot_all(&now),
            forall|v: Seq<u64>| #[trigger] way.first.starting_over(way.s0, v) ==> (way.first.over_region().rule())(v),
        ensures final(self).started_over(&now, present@),
    {
        hide(CutState::open_to);
        hide(CutState::starting_over);
        hide(CutState::rests);
        hide(CutState::opened);
        hide(theorem::State::rule);
        hide(theorem::Region::shape);
        hide(CutState::indexed);
        hide(in_ranges);
        let ghost (first, s0) = (way.first, way.s0);
        let ghost s = theorem::State { discards: Seq::new(MAPS as nat, |m: int| ISet::empty()), ..way.s };
        let ghost (before, r, wanted) = (*self, s.region, ISet::new(|b: int| in_ranges(self.blocks as int, present@, b)));
        let ghost at = theorem::State { files: s.files, ..s0 };
        let ghost mut blocks = ISet::<int>::empty();
        proof { use_type_invariant(&self.maps.0); first.further_cleared(s0, &now, self, way.s, s.discards); maps_fit(self); }
        proof { assert(self.summed(self.words())) by { reveal(CutState::rests); } self.none_opened(); self.opened_still(self, blocks); reveal(in_ranges); }
        let open = self.open().first;
        let mut j: usize = 0;
        while j < present.len()
            invariant
                j <= present.len(), *self == (CutState { region: self.region, ..before }), self.beside_same(&before), before.opened(&before, self.words(), blocks, r.whole),
                forall|b: int| #[trigger] blocks.contains(b) == in_ranges(self.blocks as int, present@.take(j as int), b),
                first.further(s0, &before, s), before.rule_beside(), s.region.none_held(), r == s.region, open == r.open, at.files == s.files, at == s0, before.beside_same(&first),
                forall|v: Seq<u64>| #[trigger] first.starting_over(s0, v) ==> (first.over_region().rule())(v),
            decreases present.len() - j,
        {
            let (from, count) = present[j];
            let ghost (mid, m) = (*self, maps_of(self.blocks as int));
            proof {
                before.opened_still(self, blocks);
                maps_fit(self);
                assert forall|v: Seq<u64>| #[trigger] m.inserting_range(mid.words(), v, open as int, from as int, m.up_to(from + count)) implies (self.region.rule())(v) by {
                    let some = mid.range_put(&before, v, blocks, from as int, m.up_to(from + count));
                    first.allows_opened(s0, &before, s, v, some, r.whole);
                }
            }
            self.maps.0.insert_range(&mut self.region, open, from, count);
            proof { blocks = mid.range_put(&before, self.words(), blocks, from as int, m.up_to(from + count)); one_range_more(before.blocks as int, present@, j as int); }
            j += 1;
        }
        proof { before.opened_still(self, blocks); }
        let epoch = self.epoch();
        let ghost v = self.words().update(at::WHOLE as int, epoch);
        proof {
            assert(present@.take(j as int) =~= present@);
            assert(blocks =~= wanted);
            assert(s.cache ==> forall|b: int| #[trigger] s.files.present.contains(b) ==> wanted.contains(b)) by { reveal(CutState::rests); assert(s.cache == first.is_cache() && s.files.present == first.files().present); }
            before.marked_whole(self.words(), blocks, epoch);
            first.allows_opened(s0, &before, s, v, blocks, epoch as nat);
        }
        self.region.store(at::WHOLE, epoch);
        proof { now.started(&before, self, way.s, present@, wanted); }
    }
}

impl<R: Region> CutState<R> {
    /// Cut `number`, the one being uploaded, cannot be uploaded: a read
    /// for it, or the sync of the copies it was read from, failed (M2.4).
    /// It is abandoned as at the bound, its map going to the cut that
    /// waits, and counted. Whether it was that cut.
    pub fn abandon_uploading(&mut self, number: u64) -> (was: bool)
        requires
            old(self).ready(),
            forall|e: int| #[trigger] is_numbered(old(self).region_in(old(self).words()), number, e) && old(self).region_in(old(self).words()).cuts[e].phase is Uploading ==> old(self).may_abandon(e),
        ensures
            was == old(self).is_in(number, theorem::Phase::Uploading), !was ==> *final(self) == *old(self), was ==> final(self).went_without(old(self), 1),
            was ==> forall|s: theorem::State, e: int| #[trigger] old(self).rests(s) && #[trigger] is_numbered(s.region, number, e) ==> final(self).rests(old(self).after_abandon(s, e)),
    {
        proof { numbers_differ(self.region_in(self.words())); }
        match self.hold(number) {
            Some(cut) if matches!(cut.phase, Phase::Uploading) => {
                assert(is_numbered(self.region_in(self.words()), number, cut.entry as int));
                self.abandon(&cut);
                true
            }
            _ => false,
        }
    }
}

} // verus!
