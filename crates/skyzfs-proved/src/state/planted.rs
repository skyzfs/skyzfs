//! The defects of the cut state that the tests and the rigs plant, to show
//! that they notice them (`serve --plant` among them, `docs/fip-0001-verus.md`
//! §5.1).
//!
//! **They are in a build only with the feature `planted-defects`**, which
//! the tests of `skyzfs-local` and its feature `test-hooks` turn on. In any
//! other build each question below is answered `false` by the compiler, so
//! the branch that it guards is not in the program: `scripts/ci/planted_off.sh`
//! sees to it that no program has the feature by default. The module is
//! here for as long as a part of [`super`] is not proved: what is proved of
//! the cut state carries no such branch, but for three in
//! `state/discard.rs`, whose proof so far says only what they leave alone.
//! What a test still needs of a defect in proved code is planted around it:
//! by the functions at the end of this module, in place of the call, or by
//! `skyzfs-local` (below). A patch in `defects/` makes the defect itself.
//!
//! Defects that need no place inside the cut state are planted around it, by
//! `skyzfs-local` (`inplace/state/planted.rs`). Its own lists of defects have
//! these by the same numbers, and take the numbers from here.

use vstd::prelude::*;
#[cfg(feature = "planted-defects")]
use {
    super::{CutState, Heir, Phase, Region},
    skyzfs_uberblock::State,
};

verus! {

/// Whether a defect can be planted in this build.
const PLANTED: bool = cfg!(feature = "planted-defects");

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

    pub(super) fn has(self, flag: u128) -> bool {
        PLANTED && self.0 & flag != 0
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

    pub(super) fn has(self, flag: u32) -> bool {
        PLANTED && self.0 & flag != 0
    }
}

} // verus!

/// A freeze and the end of a flush with a defect beside them: the proved
/// function does its part, and the defect is done before or after it.
#[cfg(feature = "planted-defects")]
#[cfg_attr(verus_keep_ghost, verifier::external)]
impl<R: Region> CutState<R> {
    /// [`CutState::freeze`], with [`MoreMutants::DISCARD_NOT_FROZEN`] and
    /// [`Mutants::REPLACED_AT_INSTANT`].
    pub fn freeze_planted(&mut self, state: &State, itself: bool) -> u64 {
        let number = self.freeze(state, itself);
        let Some(cut) = self.hold(number) else {
            return number;
        };
        if self.more.has(MoreMutants::DISCARD_NOT_FROZEN) {
            // The defect: the open map's discards go to the next cut.
            self.move_discards(cut.parts.first, self.open().first);
        }
        if self.mutants.has(Mutants::REPLACED_AT_INSTANT) {
            // The defect: the cut that waits is replaced at the newer
            // cut's instant, not when its flush completes.
            if let Some(waiting) = self.waiting() {
                self.give(waiting.entry, Heir::Cut(cut.entry), super::unproved());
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
        let waiting = self.waiting().filter(|_| flushing);
        if let (true, Some(waiting)) = (self.mutants.has(Mutants::REPLACED_MAP_DROPPED), waiting) {
            // The defect: the cut that waits goes, and its map with it. The
            // newer cut then finds none to replace.
            self.drop_map(waiting);
            self.free_unneeded();
            self.replaced += 1;
        }
        self.flushed(number);
        if let (true, Some(waiting)) = (self.mutants.has(Mutants::REPLACED_COPIES_FREED), waiting) {
            self.free_all_of(waiting.number);
        }
    }

    /// The cut that waits.
    fn waiting(&self) -> Option<super::Held> {
        self.holds().into_iter().find(|h| h.phase == Phase::Waiting)
    }
}
