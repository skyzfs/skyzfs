//! Where the proved code stores: words that a death of the process
//! leaves as the last store left them, and the permission that every
//! store needs.
//!
//! This module is specification, but for one line. The traits are
//! implemented outside this crate, so what they promise is **assumed**:
//! the first row of `TRUSTED.md`.
//!
//! # A death at any store
//!
//! `docs/skyzfs-design.md` §5.2, "The cut state outlives the daemon, all
//! of it": the words are in memory that the kernel keeps when the
//! process dies, and a death can fall between any two stores. So each
//! store is held to a rule of its own: [`Region::store`] takes a
//! [`Perm`], which says what states the caller allows, and the state
//! that the store is about to leave must be one of them. A function that
//! is proved for every permission that allows a set of states makes no
//! store that leaves another one. The permission is erased when the code
//! is compiled.

use vstd::prelude::*;

/// An argument for the proofs alone, which the compiler erases: for
/// those who implement [`Region`].
pub use vstd::prelude::Ghost;

verus! {

/// The states of a region that may be left between two stores.
pub ghost struct Perm {
    pub ok: spec_fn(Seq<u64>) -> bool,
}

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
    /// Store `value` at `at`: the word is whole, and no other changes.
    fn store(&mut self, at: usize, value: u64, perm: Ghost<Perm>)
        requires
            at < old(self).view().len(),
            (perm@.ok)(old(self).view().update(at as int, value)),
        ensures final(self).view() == old(self).view().update(at as int, value);
}

/// The permission of a caller that is not verified, and so has nothing
/// to say about the states between the stores: it allows every state.
/// What a function promises of its own stores does not rest on it.
pub fn any_state() -> (perm: Ghost<Perm>)
    ensures forall|state: Seq<u64>| #[trigger] (perm@.ok)(state),
{
    Ghost(Perm { ok: |state: Seq<u64>| true })
}

} // verus!
