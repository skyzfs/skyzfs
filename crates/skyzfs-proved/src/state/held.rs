//! A held cut as the cut state hands it on. **Not proved yet**: the pool's
//! state in it is a type of `skyzfs-uberblock`, which the verifier does not
//! see. `TRUSTED.md` has the row.

use skyzfs_uberblock::State;

use super::{Parts, Phase};

/// A held cut, as the state records it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeldCut {
    /// Its number in the count of cuts.
    pub number: u64,
    /// Its map is the changes in the epochs after `lo` up to `number`.
    pub lo: u64,
    /// Where it stands.
    pub phase: Phase,
    /// The pool state of the uberblock that marked it.
    pub state: State,
    /// Whether it opens as itself (`cuts.rs`).
    pub itself: bool,
}

/// A held cut with where it lies and its map.
#[derive(Debug, Clone, Copy)]
pub(super) struct Held {
    pub(super) cut: HeldCut,
    pub(super) entry: usize,
    pub(super) parts: Parts,
}
