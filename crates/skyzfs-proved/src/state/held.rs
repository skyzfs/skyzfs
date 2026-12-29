//! A held cut as the cut state hands it on, with the pool's state that
//! marked it. What the cut state itself goes by is `Held` in `records.rs`.

use skyzfs_uberblock::State;
use vstd::prelude::*;

use super::Phase;

verus! {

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

} // verus!
