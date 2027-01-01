//! Discard tracking (work package M4.2, `docs/skyzfs-m4-discard-plan.md`;
//! design §4.1, §5.2): a discarded block goes into the next cut as a
//! hole with no content, a write after the discard always wins, and a
//! crash may forget a discard.
//!
//! # The plane
//!
//! A discard bit `D` a block, in each map, beside the changed bit `C`
//! of the region: a second plane of the same map numbers, laid out as
//! the maps are (`state/maps.rs`, words and a summary a word, the
//! summary's bit set before the word's), but **in memory only**: not in
//! the region, not in the intent map. A restart takes every held cut up
//! with its `C` map and no `D`, so its blocks carry their content again,
//! which is correct and only larger. The plane is made at the first
//! discard (none on a `cache` volume, which notes none).
//!
//! # The rules
//!
//! - **A discard** of blocks sets their `D` in the open map's first part
//!   ([`CutState::discard`]), on the request queue's thread, as it is
//!   executed: in the order the requests arrive, so that one received
//!   behind a flush that waits for its cut's freeze lands in the next
//!   cut. It sets no `C`, makes no copy and changes no content (R6).
//! - **A write or a write-zeroes** clears the `D` of its blocks in the
//!   open map, both parts, before the write begins
//!   ([`CutState::change`]). A discard after a write in one epoch wins:
//!   `D` and `C`, a hole.
//! - **A freeze** renames the open map as the cut's: its `D` goes with
//!   it, and the clean map that becomes the open one has none (cleared
//!   when it was let go).
//! - **What a cut reads**: a block whose `D` its map holds reads as zeros
//!   ([`Read::Zero`](super::Read::Zero)), whatever the image holds.
//!   Copies stay decided by `C` alone (the plan's Q3): a held cut still
//!   gets its copy of a `D` block at the block's first change, so that a
//!   restart, which forgets `D`, finds it.
//! - **The upload's list** is `C` union `D` ([`CutState::map_from`]):
//!   a `D` block is not read; it goes as a zero extent
//!   ([`Slice::discards`](super::Slice::discards)).
//! - **A map handed on** (`finish`, the end of every taking: a freeze's,
//!   `flushed`, `flush_failed`, every abandoning) gives
//!   the heir `D_heir | (D_donor & !C_heir)`, by role and not by size:
//!   `first` is the heir, `also` the donor, `C_first` read before the
//!   move. A donor's discard stands for a block the heir did not change;
//!   a block the heir changed was written after the discard.
//! - **A map let go** loses its `D` with its `C` (`let_go`), so that the
//!   next freeze's open map carries no stale bit (hazard H).
//! - **A rewind**, and any `abandon_all`, clears every `D`.
//!
//! Every pass over the plane walks the plane's own summary: most `D`
//! blocks lie in words where `C` has no bit.

use vstd::prelude::*;

use super::planted::MoreMutants;
#[cfg(verus_keep_ghost)]
use super::{lists::*, plane::*, spec::*, steps::*, stores::*, MAPS};
use super::{maps::list_word, reads::stretch_end, CutState, Parts, Region};
use crate::cuts::model::World;
use crate::region::Words;

verus! {

/// A plane of words in memory, laid out as the region's maps: the
/// discard bits ([module docs](self)). What a death leaves of it is
/// nothing, so it may be left as anything between two stores.
#[derive(Debug, Clone, Default)]
pub(super) struct Plane(Vec<u64>);

impl Words for Plane {
    closed spec fn view(&self) -> Seq<u64> {
        self.0@
    }

    fn load(&self, at: usize) -> u64 {
        // Counted for a test, in a build that has the planted defects alone.
        // The verifier does not see it (`TRUSTED.md`).
        #[cfg(all(feature = "planted-defects", not(verus_keep_ghost)))]
        super::planted::count_load();
        if at < self.0.len() { self.0[at] } else { 0 }
    }
}

impl crate::region::Region for Plane {
    type Rest = ();

    closed spec fn rule(&self) -> spec_fn(Seq<u64>) -> bool {
        |v: Seq<u64>| true
    }

    closed spec fn rest(&self) -> () {
        ()
    }

    fn store(&mut self, at: usize, value: u64) {
        if at < self.0.len() {
            self.0.set(at, value);
        }
    }
}

impl Region for Plane {
    fn words(&self) -> usize {
        self.0.len()
    }
}

impl<R: Region> CutState<R> {
    /// Only the plane changed. It has its room, and its summaries name every
    /// word that is not zero.
    pub(super) open(super) spec fn plane_moved(&self, before: &Self) -> bool {
        *self == (CutState { discards: self.discards, ..*before }) && self.plane_fits() && self.plane_summed()
    }

    /// This with no plane.
    pub open(super) spec fn no_discards(self) -> Self {
        CutState { discards: None, ..self }
    }

    /// What a change of the plane needs of the state, where `w` is the model's
    /// process with these discards.
    pub(super) open(super) spec fn plane_is(&self, w: World) -> bool {
        &&& self.laid_out() && self.maps.inner().wf() && self.plane_fits() && self.plane_summed()
        &&& !w.dead && w.region() == self.region_in(self.words()) && w.state.discards == self.noted_discards()
    }

    /// A taking is finished (`finish`): `first` is the heir's part,
    /// `also` the donor's, and the smaller part `small` is moved into
    /// `large`. The donor's `D` is masked by the heir's `C` first, read
    /// before the changed blocks move: `D_first | (D_also & !C_first)`.
    pub(super) fn take_discards(&mut self, first: usize, also: usize, small: usize, large: usize, Ghost(w): Ghost<World>)
        requires
            old(self).plane_is(w), first < MAPS, also < MAPS, first != also,
            (small, large) == (also, first) || (small, large) == (first, also),
        ensures
            final(self).plane_moved(old(self)),
            final(self).noted_discards() == w.take_discards(first as int, also as int, small as int, large as int).state.discards,
    {
        let ghost masked = w.note(w.state.discards.update(also as int, left_of(w, first as int, also as int)));
        proof { use_type_invariant(&self.maps.0); use_type_invariant(&self.dmaps.0); maps_fit(self); is_maps_of_plane(self); }
        if let Some(mut plane) = self.discards.take() {
            let ghost v0 = plane.view();
            let words = self.dmaps.0.noted_words(&plane, also);
            let mut j: usize = 0;
            while j < words.len()
                invariant
                    j <= words.len(), first < MAPS, also < MAPS, self.laid_out(), self.maps.inner() == maps_of(self.blocks as int), self.dmaps.inner() == maps_of_plane(self.blocks as int),
                    self.maps.inner().fits(self.words().len()), self.dmaps.inner().fits(plane.view().len()),
                    *self == (CutState { discards: None, ..*old(self) }), self.dmaps.inner().lists_names(v0, also as int, words@),
                    is_masked(self.dmaps.inner(), v0, plane.view(), also as int, |i: int| self.maps.inner().word_of(self.words(), first as int, i), words@.take(j as int)),
                decreases words.len() - j,
            {
                let ghost before = plane.view();
                let changed = self.maps.0.word(&self.region, first, words[j]);
                let bits = self.dmaps.0.word(&plane, also, words[j]);
                if bits & changed != 0 {
                    self.dmaps.0.put_word(&mut plane, also, words[j], bits & !changed);
                }
                proof {
                    masked_on(self.dmaps.inner(), v0, before, plane.view(), also as int, |i: int| self.maps.inner().word_of(self.words(), first as int, i), words@, j as int, bits, changed);
                }
                j += 1;
            }
            proof {
                assert(words@.take(j as int) =~= words@);
                plane_masked(old(self), v0, plane, first as int, also as int, words@);
                assert(masked.state.discards =~= discards_in(self.blocks as int, Some(plane)));
            }
            self.discards = Some(plane);
        } else {
            proof { assert(masked.state.discards =~~= self.noted_discards()); }
        }
        self.move_discards(small, large, Ghost(masked));
        proof { taken_whole(w, first as int, also as int, small as int, large as int); }
    }

    /// Move map `from`'s `D` into map `to`'s, whole.
    pub(super) fn move_discards(&mut self, from: usize, to: usize, Ghost(w): Ghost<World>)
        requires old(self).plane_is(w), from < MAPS, to < MAPS, from != to,
        ensures
            final(self).plane_moved(old(self)),
            final(self).noted_discards() == joined_in(w.state.discards, from as int, to as int),
    {
        proof { use_type_invariant(&self.maps.0); use_type_invariant(&self.dmaps.0); is_maps_of_plane(self); }
        if let Some(mut plane) = self.discards.take() {
            let ghost v0 = plane.view();
            self.dmaps.0.move_into(&mut plane, from, to);
            proof { plane_joined(old(self), v0, plane, from as int, to as int); }
            self.discards = Some(plane);
        } else {
            proof { assert(joined_in(w.state.discards, from as int, to as int) =~~= self.noted_discards()); }
        }
    }

    /// Map `map` is let go: its `D` goes.
    pub(super) fn let_go_discards(&mut self, map: usize, Ghost(w): Ghost<World>)
        requires old(self).plane_is(w), map < MAPS,
        ensures
            final(self).plane_moved(old(self)),
            final(self).noted_discards() == w.state.discards.update(map as int, ISet::empty()),
    {
        proof { use_type_invariant(&self.maps.0); use_type_invariant(&self.dmaps.0); is_maps_of_plane(self); }
        if let Some(mut plane) = self.discards.take() {
            let ghost v0 = plane.view();
            self.dmaps.0.clear(&mut plane, map);
            proof { plane_emptied(old(self), v0, plane, map as int); }
            self.discards = Some(plane);
        } else {
            proof { assert(w.state.discards.update(map as int, ISet::empty()) =~~= self.noted_discards()); }
        }
    }

    /// Every `D` goes: a rewind's, and every `abandon_all`'s.
    pub fn clear_discards(&mut self)
        ensures final(self).forgot_all(old(self)),
    {
        self.discards = None;
        proof { old(self).forgets_every(self); }
    }

    /// Blocks `first` to `end` are about to be written or zeroed: their
    /// `D` goes from the open map, both its parts.
    pub(super) fn clear_written(&mut self, first: u64, end: u64, Ghost(w): Ghost<World>)
        requires old(self).plane_is(w), w.region().shape(), end <= old(self).blocks,
        ensures
            final(self).plane_moved(old(self)),
            final(self).noted_discards() == w.clear_written(first as int, end as int).state.discards,
    {
        let ghost r = w.region();
        let open = self.open();
        proof { use_type_invariant(&self.maps.0); use_type_invariant(&self.dmaps.0); is_maps_of_plane(self); }
        if end <= first {
            proof { assert(w.clear_written(first as int, end as int).state.discards =~~= self.noted_discards()); }
            return;
        }
        if let Some(mut plane) = self.discards.take() {
            let ghost p0 = plane;
            self.dmaps.0.remove_range(&mut plane, open.first, first, end - first);
            proof { plane_ranged(old(self), w.state.discards, p0, plane, open.first as int, first as int, end as int, true); }
            if let Some(also) = open.also {
                let ghost p1 = plane;
                let ghost d = discards_in(self.blocks as int, Some(plane));
                self.dmaps.0.remove_range(&mut plane, also, first, end - first);
                proof { plane_ranged(old(self), d, p1, plane, also as int, first as int, end as int, true); }
            }
            proof { assert(w.clear_written(first as int, end as int).state.discards =~= discards_in(self.blocks as int, Some(plane))); }
            self.discards = Some(plane);
        } else {
            proof { assert(w.clear_written(first as int, end as int).state.discards =~~= self.noted_discards()); }
        }
    }
}

// What a cut holds as discarded.
impl<R: Region> CutState<R> {
    /// Whether the map `parts` make up holds `block` as discarded.
    pub(super) fn discarded_in(&self, parts: Parts, block: u64) -> (is_in: bool)
        requires self.laid_out(), self.plane_fits(), parts.first < MAPS, parts.also matches Some(also) ==> also < MAPS,
        ensures is_in == (self.noted_discards()[parts.first as int].contains(block as int)
            || (parts.also matches Some(also) && self.noted_discards()[also as int].contains(block as int))),
    {
        let Some(plane) = &self.discards else {
            return false;
        };
        proof { use_type_invariant(&self.dmaps.0); }
        self.dmaps.0.contains(plane, parts.first, block) || match parts.also {
            Some(also) => self.dmaps.0.contains(plane, also, block),
            None => false,
        }
    }

    /// The blocks held cut `number` holds as discarded, in order; none if
    /// no such cut is held.
    pub fn discarded(&self, number: u64) -> (blocks: Vec<u64>)
        requires self.listable(),
        ensures
            forall|e: int| #[trigger] is_numbered(self.region_in(self.words()), number, e)
                ==> lists(self.discarded_blocks(e), blocks@, 0, self.volume()),
            (forall|e: int| !#[trigger] is_numbered(self.region_in(self.words()), number, e)) ==> blocks.len() == 0,
    {
        let cut = match self.hold(number) {
            Some(cut) => cut,
            None => return Vec::new(),
        };
        proof {
            use_type_invariant(&self.dmaps.0);
            numbers_differ(self.region_in(self.words()));
            cut_found(self, &cut);
            assert(is_numbered(self.region_in(self.words()), number, cut.entry as int));
        }
        match &self.discards {
            Some(plane) => self.dmaps.blocks(plane, &cut.parts.list()),
            None => Vec::new(),
        }
    }

    /// The blocks of `maps` from `from` on as the upload lists them: the
    /// changed ones, by the region, and the discarded ones, by the plane, in
    /// order, at most `limit` of them (at least one), and the block after
    /// them. It looks in both over one stretch of [`RUN_LOOK`] blocks, and
    /// goes on to the next when neither has more in it: a look in the one to
    /// the volume's end for each slice of what the other has would read its
    /// summary again and again (the review of #429). In the plane it looks no
    /// further than the word that the region has next.
    pub(super) fn with_discarded(&self, plane: &Plane, maps: &[usize], from: u64, limit: usize) -> (list: (Vec<u64>, Option<u64>))
        requires self.laid_out(), self.discards == Some(*plane), self.plane_fits(),
        ensures lists_first(self.either_found(maps@), from as int, self.blocks as int, limit, (list.0@, list.1)),
    {
        proof { use_type_invariant(&self.maps.0); maps_fit(self); }
        let ghost set = self.either_found(maps@);
        let mut blocks: Vec<u64> = Vec::new();
        let mut at = from;
        while at < self.blocks
            invariant
                self.laid_out(), self.discards == Some(*plane), self.plane_fits(), self.maps.inner().fits(self.words().len()),
                self.maps.inner().block_count() == self.blocks, self.dmaps.inner().block_count() == self.blocks,
                set == self.either_found(maps@), from <= at, at <= self.blocks || at == from, blocks.len() <= at_most(limit), lists(set, blocks@, from as int, at as int),
            decreases self.blocks - at,
        {
            let stretch = stretch_end(at, self.blocks);
            let changed = self.maps.next_word(&self.region, maps, at, stretch);
            // The discards are looked at no further than the end of the
            // changed word: a look to the end of the stretch for each word
            // would read the plane again and again (the review of #429).
            let upto = if changed.0 < (stretch - 1) / 64 { 64 * changed.0 + 64 } else { stretch };
            let discarded = self.dmaps.next_word(plane, maps, at, upto);
            let next = if changed.0 < discarded.0 {
                changed
            } else if discarded.0 < changed.0 {
                discarded
            } else {
                (changed.0, changed.1 | discarded.1)
            };
            proof { either_next(self, maps@, at as int, changed, discarded); }
            match list_word(&mut blocks, next, limit, self.blocks, Ghost(set), Ghost(from as int), Ghost(at as int)) {
                Ok(after) => at = after,
                Err(block) => return (blocks, Some(block)),
            }
        }
        (blocks, None)
    }
}

// A discard is noted.
impl<R: Region> CutState<R> {
    /// Plant the defects of discard tracking (the tests', and the test
    /// build's `serve --plant`): nothing in a build that has none
    /// ([`super::planted`]).
    pub fn plant_more(&mut self, more: MoreMutants)
        ensures final(self).is_planted(old(self), more),
    {
        self.more = more;
    }

    /// Blocks `first` to `first + count` are discarded: their `D` is set
    /// in the open map (the module's documentation), in the plane, which is
    /// made at its first use. The blocks noted, 0 on a state that notes none:
    /// a `cache` volume's (the lead's decision N5 for M4.2; the store gates it
    /// on the volume's policy at its start too).
    pub fn discard(&mut self, first: u64, count: u64) -> (noted: u64)
        requires old(self).ready(), old(self).plane_fits(), old(self).plane_summed(),
        ensures final(self).noted_more(old(self), first as int, count as int, noted as int),
    {
        let end = if count <= self.blocks && first <= self.blocks - count { first + count } else { self.blocks };
        if self.present_only || end <= first {
            proof { self.notes_nothing(first as int, end as int); }
            return 0;
        }
        let open = self.open().first;
        let mut plane = match self.discards.take() {
            Some(plane) => plane,
            None => Plane(vec![0; super::Maps::words(self.blocks)]),
        };
        let ghost p0 = plane;
        proof {
            use_type_invariant(&self.dmaps.0);
            is_maps_of_plane(self);
            maps_fit(self);
            if old(self).discards is None { a_new_plane(self.blocks as int, p0); }
        }
        self.dmaps.0.insert_range(&mut plane, open, first, end - first);
        proof { plane_ranged(old(self), old(self).noted_discards(), p0, plane, open as int, first as int, end as int, false); }
        self.discards = Some(plane);
        proof { old(self).notes_more(self, first as int, end as int); }
        end - first
    }
}

} // verus!
