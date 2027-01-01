//! The defects of the cut state that the tests and the rigs plant, to show
//! that they notice them (`serve --plant` among them, `docs/fip-0001-verus.md`
//! §5.1).
//!
//! **They are in a build only with the feature `planted-defects`**, which
//! the tests of `skyzfs-local` and its feature `test-hooks` turn on. Any other
//! build has the names of the defects alone, and nothing that asks for one:
//! `scripts/ci/planted_off.sh` sees to it that no program has the feature by
//! default. The proved code carries no branch for a defect. What a test needs
//! of one is planted around it: by the functions of this module, in place of
//! the call, or by `skyzfs-local` (below). A patch in `defects/` makes the
//! defect itself.
//!
//! Defects that need no place inside the cut state are planted around it, by
//! `skyzfs-local` (`inplace/state/planted.rs`). Its own lists of defects have
//! these by the same numbers, and take the numbers from here.

use vstd::prelude::*;
#[cfg(feature = "planted-defects")]
use {
    super::{
        at, discard::Plane, records::Step, Beside, CutState, Heir, Held, Holes, Medium, Phase,
        Region, Slice, ABANDONING_SHIFT, MAPS, RUN_BLOCKS, SLICE_ZERO_RUNS,
    },
    skyzfs_uberblock::State,
    std::{cell::Cell, io},
};

verus! {

/// Defects of the cut state, one a bit. A bit with no name here is one of
/// `skyzfs-local`'s, and means nothing here.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mutants(pub u128);

impl Mutants {
    /// At the bound, the abandoned cut's map is dropped, not given on.
    pub const ABANDONED_MAP_DROPPED: u128 = 1 << 43;
    /// A cut that replaces the one that waits does not take its map.
    pub const REPLACED_MAP_DROPPED: u128 = 1 << 44;
    /// At the bound, every copy the abandoned cut needed is freed.
    pub const ABANDONED_COPIES_FREED: u128 = 1 << 45;
    /// Every copy a replaced cut needed is freed.
    pub const REPLACED_COPIES_FREED: u128 = 1 << 46;
    /// At the bound, the abandoned map goes to a cut whose flush is under
    /// way, though another waits.
    pub const ABANDONED_TO_FLUSHING: u128 = 1 << 47;
    /// At the bound, with none waiting, the abandoned map goes to the open
    /// map though a cut's flush is under way.
    pub const ABANDONED_TO_OPEN: u128 = 1 << 48;
    /// The cut that waits is replaced at the newer cut's instant.
    pub const REPLACED_AT_INSTANT: u128 = 1 << 49;
    /// A copy that cannot be made fails the change.
    pub const COPY_FAILURE_FAILS: u128 = 1 << 61;

    #[cfg(feature = "planted-defects")]
    pub(super) fn has(self, flag: u128) -> bool {
        self.0 & flag != 0
    }
}

/// Defects of discard tracking, likewise.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MoreMutants(pub u32);

impl MoreMutants {
    /// A write does not clear the discard bit of its blocks.
    pub const DISCARD_KEEPS_ON_WRITE: u32 = 1 << 8;
    /// A heir takes a donor's discard bits whole, not masked by its own
    /// changed blocks.
    pub const GIVE_NO_MASK: u32 = 1 << 9;
    /// A map let go keeps its discard bits.
    pub const D_NOT_CLEARED_AT_LET_GO: u32 = 1 << 10;
    /// A pass over the discard plane walks the changed blocks' summary.
    pub const D_BY_C_SUMMARY: u32 = 1 << 11;
    /// A rewind keeps every discard bit.
    pub const REWIND_KEEPS_D: u32 = 1 << 12;
    /// A freeze leaves the open map's discard bits to the next cut.
    pub const DISCARD_NOT_FROZEN: u32 = 1 << 15;
    /// No copy is made for a block a held cut has discarded.
    pub const DISCARD_COPY_SKIPPED: u32 = 1 << 16;
    /// A slice of a cut that reads holes as zeros does not count the
    /// discarded blocks in its limit.
    pub const SLICE_DISCARDS_UNCOUNTED: u32 = 1 << 21;

    #[cfg(feature = "planted-defects")]
    pub(super) fn has(self, flag: u32) -> bool {
        self.0 & flag != 0
    }
}

} // verus!

/// For the proved functions that are called here, which want a state of the
/// theorem named: nothing here is proved.
#[cfg(feature = "planted-defects")]
#[cfg_attr(verus_keep_ghost, verifier::external)]
fn unproved<T>() -> Ghost<T> {
    Ghost::assume_new()
}

#[cfg(feature = "planted-defects")]
thread_local! {
    static PLANE_LOADS: Cell<u64> = const { Cell::new(0) };
}

/// A word of a plane of discards was read.
#[cfg(feature = "planted-defects")]
pub(super) fn count_load() {
    PLANE_LOADS.with(|loads| loads.set(loads.get() + 1));
}

/// How many words of the planes of discards this thread has read, for the tests
/// of what a list costs.
#[cfg(feature = "planted-defects")]
pub fn plane_loads() -> u64 {
    PLANE_LOADS.with(Cell::get)
}

/// The defects of the plane of discards. The proved operation runs without a
/// plane, and what it would do to it is done here first, with the defect.
#[cfg(feature = "planted-defects")]
#[cfg_attr(verus_keep_ghost, verifier::external)]
impl<R: Region> CutState<R> {
    /// The operation `op`, in which the map `gives.1` goes to the part
    /// `gives.0`, or the map `goes` is let go, if either does.
    fn with_defects<T>(
        &mut self,
        gives: Option<(usize, usize)>,
        goes: Option<usize>,
        op: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let asked = MoreMutants::GIVE_NO_MASK
            | MoreMutants::D_BY_C_SUMMARY
            | MoreMutants::D_NOT_CLEARED_AT_LET_GO;
        if !self.more.has(asked) {
            return op(self);
        }
        let mut plane = self.discards.take();
        if let Some(plane) = &mut plane {
            if let Some((first, also)) = gives {
                self.give_discards(plane, first, also);
            }
            let keeps = self.more.has(MoreMutants::D_NOT_CLEARED_AT_LET_GO);
            if let Some(map) = goes.filter(|_| !keeps) {
                let words = self.discard_words(plane, map);
                self.dmaps.0.clear_words(plane, map, &words);
            }
        }
        let done = op(self);
        self.discards = plane;
        done
    }

    /// `take_discards`, with [`MoreMutants::GIVE_NO_MASK`] and
    /// [`MoreMutants::D_BY_C_SUMMARY`].
    fn give_discards(&self, plane: &mut Plane, first: usize, also: usize) {
        if !self.more.has(MoreMutants::GIVE_NO_MASK) {
            for word in self.discard_words(plane, also) {
                let changed = self.maps.0.word(&self.region, first, word);
                let bits = self.dmaps.0.word(plane, also, word);
                self.dmaps.0.put_word(plane, also, word, bits & !changed);
            }
        }
        let weight = |map| self.maps.weight(&self.region, map);
        let (small, large) = if weight(also) <= weight(first) {
            (also, first)
        } else {
            (first, also)
        };
        let words = self.discard_words(plane, small);
        self.dmaps.0.move_words(plane, small, large, &words);
    }

    /// The words of `map` that a pass over the plane walks: the plane's own
    /// summary's, or under the defect [`MoreMutants::D_BY_C_SUMMARY`] the
    /// changed blocks'.
    fn discard_words(&self, plane: &Plane, map: usize) -> Vec<usize> {
        if self.more.has(MoreMutants::D_BY_C_SUMMARY) {
            return self.maps.0.noted_words(&self.region, map);
        }
        self.dmaps.0.noted_words(plane, map)
    }

    /// The part that held cut `cut`'s map goes to if the cut goes, and that
    /// map.
    fn gives(&self, cut: &Held) -> (usize, usize) {
        let holds = self.holds();
        let next = holds.iter().find(|h| h.number > cut.number);
        let heir = next.map_or(self.open().first, |h| h.parts.first);
        (heir, cut.parts.first)
    }

    /// Whether the state holds a `D` anywhere: for the tests.
    pub fn holds_discards(&self) -> bool {
        self.discards.as_ref().is_some_and(|plane| {
            (0..MAPS).any(|map| {
                self.dmaps
                    .noted_words(plane, map)
                    .into_iter()
                    .any(|word| self.dmaps.0.word(plane, map, word) != 0)
            })
        })
    }

    fn store(&mut self, at: usize, value: u64) {
        self.region.store(at, value);
    }
}

/// The operations with a defect beside them. Where it can be, the proved
/// function does its part, and the defect is done before or after it; where it
/// cannot, the operation is here once more, with the defect in it.
#[cfg(feature = "planted-defects")]
#[cfg_attr(verus_keep_ghost, verifier::external)]
impl<R: Region> CutState<R> {
    /// [`CutState::freeze`], with [`MoreMutants::DISCARD_NOT_FROZEN`] and
    /// [`Mutants::REPLACED_AT_INSTANT`].
    pub fn freeze_planted(&mut self, state: &State, itself: bool) -> u64 {
        let flushing = self
            .in_phase_now(Phase::Flushing)
            .map(|cut| self.gives(&cut));
        let number = self.with_defects(flushing, None, |s| s.freeze(state, itself));
        let Some(cut) = self.hold(number) else {
            return number;
        };
        if self.more.has(MoreMutants::DISCARD_NOT_FROZEN) {
            // The defect: the open map's discards go to the next cut.
            self.move_discards(cut.parts.first, self.open().first, unproved());
        }
        if self.mutants.has(Mutants::REPLACED_AT_INSTANT) {
            // The defect: the cut that waits is replaced at the newer
            // cut's instant, not when its flush completes.
            if let Some(waiting) = self.in_phase_now(Phase::Waiting) {
                self.give(waiting.entry, Heir::Cut(cut.entry), unproved());
                self.free_all_of(waiting.number);
                self.free_unneeded();
                self.replaced += 1;
            }
        }
        number
    }

    /// [`CutState::flushed`], with [`Mutants::REPLACED_MAP_DROPPED`] and
    /// [`Mutants::REPLACED_COPIES_FREED`].
    pub fn flushed_planted(&mut self, number: u64) {
        let flushing = self
            .hold(number)
            .is_some_and(|cut| cut.phase == Phase::Flushing);
        let waiting = self.in_phase_now(Phase::Waiting).filter(|_| flushing);
        if let (true, Some(waiting)) = (self.mutants.has(Mutants::REPLACED_MAP_DROPPED), waiting) {
            // The defect: the cut that waits goes, and its map with it. The
            // newer cut then finds none to replace.
            self.drop_map(waiting);
            self.free_unneeded();
            self.replaced += 1;
        }
        let gives = self.in_phase_now(Phase::Waiting).filter(|_| flushing);
        let gives = gives.map(|cut| self.gives(&cut));
        self.with_defects(gives, None, |s| s.flushed(number));
        if let (true, Some(waiting)) = (self.mutants.has(Mutants::REPLACED_COPIES_FREED), waiting) {
            self.free_all_of(waiting.number);
        }
    }

    /// The cut in this phase.
    fn in_phase_now(&self, phase: Phase) -> Option<Held> {
        self.holds().into_iter().find(|h| h.phase == phase)
    }

    /// [`CutState::flush_failed`], with the defects of the plane.
    pub fn flush_failed_planted(&mut self, number: u64) {
        let gives = self.hold(number).map(|cut| self.gives(&cut));
        self.with_defects(gives, None, |s| s.flush_failed(number));
    }

    /// [`CutState::release`], likewise.
    pub fn release_planted(&mut self, number: u64) -> bool {
        let uploading = self.in_phase_now(Phase::Uploading);
        let goes = uploading.filter(|cut| cut.number == number);
        self.with_defects(None, goes.map(|cut| cut.parts.first), |s| s.release(number))
    }

    /// `abandon`, likewise.
    fn abandon_planted(&mut self, cut: &Held) {
        let gives = self.gives(cut);
        self.with_defects(Some(gives), None, |s| s.abandon(cut));
    }

    /// [`CutState::change`], with [`Mutants::COPY_FAILURE_FAILS`], those of
    /// `abandon_oldest`, [`MoreMutants::DISCARD_COPY_SKIPPED`],
    /// [`MoreMutants::DISCARD_KEEPS_ON_WRITE`] and those of the plane:
    /// the same loop, with the defects in it.
    pub fn change_planted<Io: ?Sized>(
        &mut self,
        first: u64,
        count: u64,
        io: &mut Io,
    ) -> io::Result<()>
    where
        R: Medium<Io>,
    {
        if !self.abandons_wrongly()
            && !self.mutants.has(Mutants::COPY_FAILURE_FAILS)
            && self.more == MoreMutants::default()
        {
            self.change(first, count, io);
            return Ok(());
        }
        let end = first.saturating_add(count).min(self.blocks);
        let clears = !self.more.has(MoreMutants::DISCARD_KEEPS_ON_WRITE);
        if clears {
            self.clear_written(first, end, unproved());
        }
        let mut from = first;
        while from < end {
            let to = end.min(from.saturating_add(RUN_BLOCKS));
            if self.more.has(MoreMutants::DISCARD_COPY_SKIPPED) {
                self.skip_discarded(from, to);
            }
            let next = match self.change_part(from, to, io) {
                Step::Done => to,
                Step::AtBound => {
                    if self.abandons_wrongly() {
                        self.abandon_oldest();
                    } else if let Some(oldest) = self.holds().first() {
                        self.abandon_planted(oldest);
                    }
                    continue;
                }
                Step::Failed(block) => {
                    if self.mutants.has(Mutants::COPY_FAILURE_FAILS) {
                        return Err(io::Error::other("a copy could not be made"));
                    }
                    while let Some(newest) = self.needing(block) {
                        self.abandon_planted(&newest);
                    }
                    self.set_bits(block, block + 1);
                    block + 1
                }
            };
            if clears {
                self.clear_written(from, next, unproved());
            }
            from = next;
        }
        Ok(())
    }

    /// The defect: no copy for a block a held cut discarded. Its bit is set
    /// first, so the change takes it for one that has its copy.
    fn skip_discarded(&mut self, from: u64, to: u64) {
        let holds = self.holds();
        for block in from..to {
            if holds.iter().any(|h| self.discarded_in(h.parts, block)) {
                self.set_bits(block, block + 1);
            }
        }
    }

    /// [`CutState::slice_from`], with
    /// [`MoreMutants::SLICE_DISCARDS_UNCOUNTED`].
    pub fn slice_from_planted(&self, number: u64, from: u64, limit: usize) -> Option<Slice> {
        let mut slice = self.slice_from(number, from, limit)?;
        let cut = self.hold(number)?;
        let uncounted = self.more.has(MoreMutants::SLICE_DISCARDS_UNCOUNTED)
            && cut.lo == 0
            && self.counts_every_block(&cut)
            && self.holes() == Holes::Held;
        // The defect: the slice goes on until the blocks to read alone are
        // as many as the limit.
        while uncounted && slice.blocks.len() < limit && slice.zeroes.len() < SLICE_ZERO_RUNS {
            let Some(next) = slice.next else { break };
            let more = self.slice_from(number, next, limit - slice.blocks.len())?;
            slice.blocks.extend(more.blocks);
            slice.zeroes.extend(more.zeroes);
            for (first, count) in more.discards {
                match slice.discards.last_mut() {
                    Some((before, blocks)) if *before + *blocks == first => *blocks += count,
                    _ => slice.discards.push((first, count)),
                }
            }
            slice.discard_saved += more.discard_saved;
            slice.next = more.next;
        }
        Some(slice)
    }

    /// Whether one of the defects of `abandon_oldest` is planted. Where
    /// none is, the proved functions run.
    fn abandons_wrongly(&self) -> bool {
        [
            Mutants::ABANDONED_MAP_DROPPED,
            Mutants::ABANDONED_COPIES_FREED,
            Mutants::ABANDONED_TO_FLUSHING,
            Mutants::ABANDONED_TO_OPEN,
        ]
        .iter()
        .any(|&defect| self.mutants.has(defect))
    }

    /// The oldest held cut is abandoned, as [`CutState::change`] and the
    /// others do it, with the defects of the heir, the map and the copies. Its
    /// number.
    fn abandon_oldest(&mut self) -> Option<u64> {
        let holds = self.holds();
        let oldest = holds.first().copied()?;
        let abandoned = self.begin_abandoning(&oldest);
        let waiting = holds.iter().find(|h| h.phase == Phase::Waiting).copied();
        let flushing = holds.iter().find(|h| h.phase == Phase::Flushing).copied();
        let heir = if oldest.phase == Phase::Uploading {
            match (waiting, flushing) {
                (Some(_), Some(flushing)) if self.mutants.has(Mutants::ABANDONED_TO_FLUSHING) => {
                    Heir::Cut(flushing.entry)
                }
                (Some(waiting), _) => Heir::Cut(waiting.entry),
                (None, Some(_)) if self.mutants.has(Mutants::ABANDONED_TO_OPEN) => Heir::Open,
                (None, Some(flushing)) => Heir::Cut(flushing.entry),
                (None, None) => Heir::Open,
            }
        } else {
            holds
                .get(1)
                .map_or(Heir::Open, |next| Heir::Cut(next.entry))
        };
        if self.mutants.has(Mutants::ABANDONED_MAP_DROPPED) {
            if heir == Heir::Open && holds.len() == 1 {
                self.store(at::OPEN_LO, oldest.number);
            }
            self.drop_map(oldest);
        } else {
            self.give(oldest.entry, heir, unproved());
        }
        if oldest.phase == Phase::Uploading {
            if let Some(waiting) = waiting {
                self.set_phase(waiting.entry, Phase::Uploading, unproved());
            }
        }
        self.store(at::ABANDONED, abandoned + 1);
        if self.mutants.has(Mutants::ABANDONED_COPIES_FREED) {
            self.free_all_of(oldest.number);
        }
        self.free_unneeded();
        Some(oldest.number)
    }

    /// [`CutState::abandon_uploading`], with the defects of
    /// `abandon_oldest`.
    pub fn abandon_uploading_planted(&mut self, number: u64) -> bool {
        if !self.abandons_wrongly() {
            let uploading = self.in_phase_now(Phase::Uploading);
            let goes = uploading.filter(|cut| cut.number == number);
            let gives = goes.map(|cut| self.gives(&cut));
            return self.with_defects(gives, None, |s| s.abandon_uploading(number));
        }
        let uploading = self
            .hold(number)
            .is_some_and(|cut| cut.phase == Phase::Uploading);
        uploading && self.abandon_oldest() == Some(number)
    }

    /// Record that `held` is being abandoned, before anything of it
    /// changes: the count of abandoned cuts, which the caller stores
    /// plus one once the cut is gone, and which a start finishes after
    /// a death.
    fn begin_abandoning(&mut self, held: &Held) -> u64 {
        let abandoned = self.abandoned();
        self.store(
            at::ABANDONED,
            abandoned | ((held.entry as u64 + 1) << ABANDONING_SHIFT),
        );
        abandoned
    }

    /// `donor`, a held cut, is let go and its map with it (a defect).
    fn drop_map(&mut self, donor: Held) {
        self.drop_cut(donor.entry, unproved(), unproved());
        self.let_go(donor.parts.first, unproved());
    }

    /// The defect: every record that holds a block for cut `number`, which
    /// was just let go, is freed, whatever other cut needs it.
    fn free_all_of(&mut self, number: u64) {
        for slot in 0..self.capacity {
            let Some(record) = self.record(slot) else {
                continue;
            };
            if record.lo <= number && number < record.hi {
                self.free_record(slot, record.block);
            }
        }
    }
}

#[cfg(feature = "planted-defects")]
#[cfg_attr(verus_keep_ghost, verifier::external)]
impl<R: Region<Rest = Beside>> CutState<R> {
    /// [`CutState::abandon_all_present`], with the defects of
    /// `abandon_oldest` and [`MoreMutants::REWIND_KEEPS_D`].
    pub fn abandon_all_planted(&mut self, present: &[(u64, u64)]) -> Vec<u64> {
        let mut abandoned = Vec::new();
        let keeps = self.more.has(MoreMutants::REWIND_KEEPS_D);
        while self.abandons_wrongly() || keeps {
            let Some(number) = self.abandon_oldest() else {
                break;
            };
            abandoned.push(number);
        }
        let kept = self.discards.clone();
        abandoned.extend(self.abandon_all_present(present));
        if keeps {
            self.discards = kept;
        }
        abandoned
    }
}
