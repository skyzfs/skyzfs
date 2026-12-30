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
//!   `flushed`, `flush_failed`, every abandoning, `abandon_needing`) gives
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
use super::{spec::*, steps::*};
use super::{CutState, Held, Parts, Region, Slice, MAPS};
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

// Of these it is proved so far that they change the plane alone and never
// store outside it. What they leave in it is proved with the other
// discards (pull request 10 of stage 2, `docs/fip-0001-phase2-notes.md`),
// and until then they carry what is planted in them.
impl<R: Region> CutState<R> {
    /// Only the plane changed, and it has its room.
    pub(super) open(super) spec fn plane_moved(&self, before: &Self) -> bool {
        *self == (CutState { discards: self.discards, ..*before }) && self.plane_fits()
    }

    /// This with no plane.
    pub open(super) spec fn no_discards(self) -> Self {
        CutState { discards: None, ..self }
    }

    /// The words of `map` a pass over the plane walks: the plane's own
    /// summary's, or under the defect `D_BY_C_SUMMARY` the changed
    /// blocks'.
    fn discard_words(&self, plane: &Plane, map: usize) -> (words: Vec<usize>)
        requires self.laid_out(), self.maps.inner().wf(), self.dmaps.inner().fits(plane.view().len()),
    {
        if self.more.has(MoreMutants::D_BY_C_SUMMARY) {
            proof { maps_fit(self); }
            return self.maps.0.noted_words(&self.region, map);
        }
        self.dmaps.0.noted_words(plane, map)
    }

    /// A taking is finished (`finish`): `first` is the heir's part,
    /// `also` the donor's, and the smaller part `small` is moved into
    /// `large`. The donor's `D` is masked by the heir's `C` first, read
    /// before the changed blocks move: `D_first | (D_also & !C_first)`.
    pub(super) fn take_discards(&mut self, first: usize, also: usize, small: usize, large: usize)
        requires old(self).laid_out(), old(self).maps.inner().wf(), old(self).plane_fits(),
        ensures final(self).plane_moved(old(self)),
    {
        if let Some(mut plane) = self.discards.take() {
            if !self.more.has(MoreMutants::GIVE_NO_MASK) {
                let words = self.discard_words(&plane, also);
                let mut j: usize = 0;
                while j < words.len()
                    invariant self.laid_out(), self.maps.inner().wf(), self.dmaps.inner().fits(plane.view().len()),
                    decreases words.len() - j,
                {
                    proof { maps_fit(self); }
                    let changed = self.maps.0.word(&self.region, first, words[j]);
                    let bits = self.dmaps.0.word(&plane, also, words[j]);
                    if bits & changed != 0 {
                        self.dmaps.0.put_word(&mut plane, also, words[j], bits & !changed);
                    }
                    j += 1;
                }
            }
            self.discards = Some(plane);
        }
        self.move_discards(small, large);
    }

    /// Move map `from`'s `D` into map `to`'s, whole.
    pub(super) fn move_discards(&mut self, from: usize, to: usize)
        requires old(self).laid_out(), old(self).maps.inner().wf(), old(self).plane_fits(),
        ensures final(self).plane_moved(old(self)),
    {
        if let Some(mut plane) = self.discards.take() {
            let words = self.discard_words(&plane, from);
            self.dmaps.0.move_words(&mut plane, from, to, &words);
            self.discards = Some(plane);
        }
    }

    /// Map `map` is let go: its `D` goes (but under the defect
    /// `D_NOT_CLEARED_AT_LET_GO`).
    pub(super) fn let_go_discards(&mut self, map: usize)
        requires old(self).laid_out(), old(self).maps.inner().wf(), old(self).plane_fits(),
        ensures final(self).plane_moved(old(self)),
    {
        if self.more.has(MoreMutants::D_NOT_CLEARED_AT_LET_GO) {
            return;
        }
        if let Some(mut plane) = self.discards.take() {
            let words = self.discard_words(&plane, map);
            self.dmaps.0.clear_words(&mut plane, map, &words);
            self.discards = Some(plane);
        }
    }

    /// Every `D` goes: a rewind's, and every `abandon_all`'s.
    pub fn clear_discards(&mut self)
        ensures *final(self) == old(self).no_discards(),
    {
        self.discards = None;
    }

    /// Blocks `first` to `end` are about to be written or zeroed: their
    /// `D` goes from the open map, both its parts.
    pub(super) fn clear_written(&mut self, first: u64, end: u64)
        requires old(self).laid_out(), old(self).region_in(old(self).words()).shape(), old(self).plane_fits(),
        ensures final(self).plane_moved(old(self)),
    {
        if self.more.has(MoreMutants::DISCARD_KEEPS_ON_WRITE) || end <= first {
            return;
        }
        let open = self.open();
        if let Some(mut plane) = self.discards.take() {
            self.dmaps.0.remove_range(&mut plane, open.first, first, end - first);
            if let Some(also) = open.also {
                self.dmaps.0.remove_range(&mut plane, also, first, end - first);
            }
            self.discards = Some(plane);
        }
    }
}

} // verus!

// What follows is not proved yet: `TRUSTED.md` has the row.
#[cfg_attr(verus_keep_ghost, verifier::external)]
impl<R: Region> CutState<R> {
    /// Plant the defects of discard tracking (the tests', and the test
    /// build's `serve --plant`): nothing in a build that has none
    /// ([`super::planted`]).
    pub fn plant_more(&mut self, more: MoreMutants) {
        self.more = more;
    }

    /// Whether this state notes discards: not a `cache` volume's (the
    /// lead's decision N5 for M4.2; the store gates it on the volume's
    /// policy at its start too).
    fn notes_discards(&self) -> bool {
        !self.present_only
    }

    /// The plane, made at its first use.
    fn plane(&mut self) -> &mut Plane {
        let words = super::Maps::words(self.blocks);
        self.discards.get_or_insert_with(|| Plane(vec![0; words]))
    }

    /// Blocks `first` to `first + count` are discarded: their `D` is set
    /// in the open map (the module's documentation). The blocks noted, 0 on a
    /// state that notes none.
    pub fn discard(&mut self, first: u64, count: u64) -> u64 {
        if !self.notes_discards() {
            return 0;
        }
        let end = first.saturating_add(count).min(self.blocks);
        if end <= first {
            return 0;
        }
        let open = self.open().first;
        if open >= MAPS {
            return 0;
        }
        let dmaps = self.dmaps;
        dmaps.insert_range(self.plane(), open, first, end - first);
        end - first
    }

    /// Whether the map `parts` make up holds `block` as discarded.
    pub(super) fn discarded_in(&self, parts: Parts, block: u64) -> bool {
        let Some(plane) = &self.discards else {
            return false;
        };
        if block >= self.blocks {
            return false;
        }
        std::iter::once(parts.first)
            .chain(parts.also)
            .any(|map| map < MAPS && self.dmaps.contains(plane, map, block))
    }

    /// Whether the state holds a `D` anywhere: for the tests.
    #[cfg(feature = "planted-defects")]
    pub fn holds_discards(&self) -> bool {
        self.discards.as_ref().is_some_and(|plane| {
            (0..MAPS).any(|map| {
                self.dmaps
                    .noted_words(plane, map)
                    .into_iter()
                    .any(|word| self.dmaps.word(plane, map, word) != 0)
            })
        })
    }

    /// The blocks held cut `number` holds as discarded, in order; none if
    /// no such cut is held.
    pub fn discarded(&self, number: u64) -> Vec<u64> {
        let (Some(cut), Some(plane)) = (self.hold(number), &self.discards) else {
            return Vec::new();
        };
        let maps: Vec<usize> = std::iter::once(cut.parts.first)
            .chain(cut.parts.also)
            .filter(|&map| map < MAPS)
            .collect();
        self.dmaps.blocks(plane, &maps)
    }

    /// The blocks of `maps` from `from` on as the upload lists them: the
    /// changed ones (`changed`, from the region) and the discarded ones,
    /// in order, at most `limit` of them, and the block after them.
    pub(super) fn with_discarded(
        &self,
        maps: &[usize],
        changed: (Vec<u64>, Option<u64>),
        from: u64,
        limit: usize,
    ) -> (Vec<u64>, Option<u64>) {
        let Some(plane) = &self.discards else {
            return changed;
        };
        let maps: Vec<usize> = maps.iter().copied().filter(|&map| map < MAPS).collect();
        let (discarded, dnext) = self.dmaps.blocks_from(plane, &maps, from, limit);
        if discarded.is_empty() && dnext.is_none() {
            return changed;
        }
        let (blocks, cnext) = changed;
        let mut all: Vec<u64> = blocks.into_iter().chain(discarded).collect();
        all.sort_unstable();
        all.dedup();
        let limit = limit.max(1);
        // Every block of either list below the other's next is in `all`,
        // so the first `limit` of it are the first of the union.
        let mut next = all.get(limit).copied();
        all.truncate(limit);
        for after in [cnext, dnext].into_iter().flatten() {
            next = Some(next.map_or(after, |next| next.min(after)));
        }
        (all, next)
    }

    /// Whether `block` of `cut` is one it holds as discarded: if so, it
    /// goes into `slice`'s runs of discards (counted as saved where the
    /// cut's map holds it as changed too, or the cut counts every
    /// block).
    pub(super) fn take_discarded(&self, cut: &Held, block: u64, slice: &mut Slice) -> bool {
        if !self.discarded_in(cut.parts, block) {
            return false;
        }
        if self.in_parts(cut.parts, block) || self.counts_every_block(cut) {
            slice.discard_saved += 1;
        }
        match slice.discards.last_mut() {
            Some((first, count)) if *first + *count == block => *count += 1,
            _ => slice.discards.push((block, 1)),
        }
        true
    }
}
