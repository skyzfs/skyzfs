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
//! has a rule, [`Region::rule`]: which states may be left in it. Each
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
//! The rule is there for the proofs alone: it is erased when the code is
//! compiled, and who implements the traits writes `load` and `store`.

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

    /// Store `value` at `at`: the word is whole, no other changes, and
    /// the rule is as it was.
    fn store(&mut self, at: usize, value: u64)
        requires
            at < old(self).view().len(),
            (old(self).rule())(old(self).view().update(at as int, value)),
        ensures
            final(self).view() == old(self).view().update(at as int, value),
            final(self).rule() == old(self).rule();
}

} // verus!
