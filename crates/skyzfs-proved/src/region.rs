//! Where the proved code stores: words that a death of the process
//! leaves as the last store left them, and the rule that every store is
//! held to.
//!
//! This module is specification only. The traits are implemented outside
//! this crate, so what they promise is **assumed**: the first row of
//! `TRUSTED.md`.
//!
//! # A death at any store
//!
//! `docs/skyzfs-design.md` §5.2, "The cut state outlives the daemon, all
//! of it": the words are in memory that the kernel keeps when the
//! process dies, and a death can fall between any two stores. So a region
//! has a rule, `Region::rule`: which states may be left in it. Each
//! store must leave a state that the rule allows.
//!
//! The rule belongs to the region and not to the store, so the code
//! between a caller and its stores can neither weaken it nor pass another
//! one for a store: [`Region::store`] leaves it as it is, and nothing
//! else changes it. A function here is proved for every rule that allows
//! the states it names (`spec.rs`), one that allows no other among them.
//! So it makes no store that leaves another state, not even one that the
//! next store repairs.
//!
//! # What is beside the words
//!
//! A rule may speak of more than the words: that of the cut state speaks
//! of the image and of the copies file too
//! (`docs/fip-0001-stage2-model.md` §2.4). [`Region::Rest`] is what a
//! region keeps beside its words, as the proofs see it, and a store of a
//! word does not touch it. Each function here that stores says so of
//! itself as well, so a caller still knows it after the call. A region
//! that is words and nothing else has `()`.
//!
//! The rule and the rest are there for the proofs alone: they are erased
//! when the code is compiled, and who implements the traits writes `load`
//! and `store`, and names a type for the rest.

use vstd::prelude::*;

verus! {

/// Words that can be read.
pub trait Words {
    /// The words, in order.
    spec fn view(&self) -> Seq<u64>;

    /// The word at `at`.
    fn load(&self, at: usize) -> (word: u64)
        requires at < self.view().len(),
        ensures word == self.view()[at as int];
}

/// Words that can be stored one at a time, each store whole, and seen by
/// the next process in the order they were made.
pub trait Region: Words {
    /// The states that may be left between two stores.
    spec fn rule(&self) -> spec_fn(Seq<u64>) -> bool;

    /// What the region keeps beside its words: `()` where there is
    /// nothing that a proof speaks of.
    type Rest;

    /// It, as it is now. No store of a word touches it.
    spec fn rest(&self) -> Self::Rest;

    /// Store `value` at `at`: the word is whole, no other changes, and
    /// the rule and the rest are as they were.
    fn store(&mut self, at: usize, value: u64)
        requires
            at < old(self).view().len(),
            (old(self).rule())(old(self).view().update(at as int, value)),
        ensures
            final(self).view() == old(self).view().update(at as int, value),
            final(self).rule() == old(self).rule(),
            final(self).rest() == old(self).rest();
}

} // verus!
