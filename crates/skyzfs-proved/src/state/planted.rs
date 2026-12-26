//! The defects of the cut state that the tests and the rigs plant, to show
//! that they notice them (`serve --plant` among them, `docs/fip-0001-verus.md`
//! §5.1).
//!
//! **They are in a build only with the feature `planted-defects`**, which
//! the tests of `skyzfs-local` and its feature `test-hooks` turn on. In any
//! other build each question below is answered `false` by the compiler, so
//! the branch that it guards is not in the program: `scripts/ci/planted_off.sh`
//! sees to it that no program has the feature by default. The module is
//! here for as long as [`super`] is not proved: proved code carries no
//! such branch, and what a test still needs then becomes a patch in
//! `defects/`.
//!
//! Defects that need no place inside the cut state are planted around it, by
//! `skyzfs-local` (`inplace/state/planted.rs`). Its own lists of defects have
//! these by the same numbers, and take the numbers from here.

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
    /// At a freeze the count moves on before the cut is recorded.
    pub const FREEZE_SPLIT: u128 = 1 << 50;
    /// A state that has made more than [`super::MOST_CUTS_AT_START`] cuts
    /// is taken up.
    pub const COUNT_UNCHECKED: u128 = 1 << 53;
    /// A map let go is not cleared, at a release or at a start.
    pub const MAP_NOT_CLEARED: u128 = 1 << 55;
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
