//! Held cuts: the theorem of stage 2 and a model of the code that keeps
//! it (`docs/fip-0001-stage2-model.md`, "the note").
//!
//! **Nothing here runs, and nothing here is about words.** The cut state
//! itself is still `skyzfs-local`'s `inplace/state.rs`. This module was
//! written before it moves, to find out whether the theorem can be proved:
//!
//! > after a death at any store, and in the middle of any write, every
//! > held cut reads as the volume was at its instant.
//!
//! | File | What it has | To be read by |
//! |---|---|---|
//! | [`spec`] | What a held cut reads, and what is right: the statement | Whoever approves the theorem |
//! | [`model`] | What the code does, store by store, and a death | Whoever knows `state.rs`: the two are compared by reading alone |
//! | [`rule`] | The rule of the region that every store keeps | Whoever moves `state.rs` |
//! | [`proof`] | The theorem, `held_cuts_always_read_right`, and each operation | The verifier |
//! | `stores`, `takings` | Each store, and a map that is taken over | The verifier |
//! | `example` | A run in which a cut is held and reads a copy: the model is not empty | The verifier |
//!
//! The theorem is of every state that a cut state can begin as, and of
//! every sequence of operations. Each operation has a fate of its own: the
//! step at which the process dies, which bits and records a pass had got to
//! then, what a torn copy or a torn write left, which copy fails, how many
//! cuts the bound takes. After a death the next operation is a start, and
//! that can die too, any number of times.
//!
//! # What the model leaves out
//!
//! A defect of the code in one of these is seen by no proof here. **That
//! the model does what `state.rs` does is itself such a place.**
//!
//! - **Words.** A number of a cut has no upper limit (in a record it has 32
//!   bits: P1, P2, and the check of 2^31), a map is a set of blocks, and the
//!   layout and its bounds are not there. Every whole number is a block
//!   (P57). A map's summary is stage 1's.
//! - **The order inside a pass.** Many stores of bits, or of records, are
//!   one step here, and a death leaves *any* part of them. The code leaves
//!   fewer. The order between two words of one record is kept.
//! - **The runs of a copy.** The copies of up to 256 blocks are one write,
//!   whole up to the first that fails.
//! - **The bound.** Any number of the oldest cuts goes at the start of a
//!   part of a change. The code counts slots and lets them go in between,
//!   so a `lo` may have been planned before a cut went; the model takes any
//!   such `lo` (`planned_lo`). That a cut goes *only* when it must, and a
//!   copy is made only when it is needed (P11, P45, P56), is not stated.
//! - **The mark, the newest cut's state, the figures, the count of
//!   abandoned cuts** (P27, P29, P40, P52, P53) and the word that vouches
//!   for the whole cuts (P69, A18).
//! - **A begin and the checks of a start** (P3 to P5, P42 to P50, A9): the
//!   model starts when a begin has made its last store, and a start takes
//!   up what the last process left.
//! - **The index in memory** of the records (P15).
//! - **Slices** and what is made of them (P31 to P33, P60 to P62), and the
//!   reader (A16): the statement is of one block.
//! - **The rest of a promotion** (A17). The state is a `complete` volume's
//!   at once, where the code tells it so at the next start (P68).
//! - Two loops of `settle` that turn once: a death leaves one taking with
//!   its donor held, and one cut that waits (P54). The first is proved
//!   (`rule`, the shape), and so is that no newer cut than one in its flush
//!   is held, so `flush_failed`'s other heir is not there.
//!
//! What the store has to see to is in `State::allowed` (A7, A8, A13, A14,
//! A17) and at `freeze` (A6), `part` (A15) and `begun` (A10).
//!
//! # What the note does not say
//!
//! Found while the proof was made. None makes the theorem false.
//!
//! 1. **The chain has an exception.** The note has "a held cut's `lo` is the
//!    number of the held cut before it". `give` stores the donor's `lo` in
//!    the heir before the donor goes. After a death between these two stores
//!    both are held, and the heir's `lo` is the donor's. `State::chained`
//!    says so, and the chain is as in the note once nothing is half done.
//!    What the heir reads is right in both.
//! 2. **A13 is too weak.** It lets a move of the base change a block that is
//!    present. Take a `cache` volume and a held cut 1 that counts the whole
//!    volume, with block *b* absent and not in its map; *b* is filled, and
//!    then the base moves to a cut that has another content at *b*. Cut 1
//!    answers `Unchanged` for *b*, which means "as the base". That was right
//!    and is wrong now. So a move may not change a block that a whole cut
//!    leaves to the base either, held or still open. The store seems to keep
//!    to that *(by reading)*: the base moves only to a cut of this state, or
//!    to one whose commit was under way.
//! 3. **A `cache` volume's state must note no discard** (P51) for the
//!    theorem and not only for the upload: an absent block that was free,
//!    and is not any more once a write to it is allowed, did not stay as it
//!    was.
//! 4. A start frees records before it is told that the volume is a `cache`
//!    one. Then it frees fewer, which does no harm.

mod example;
pub mod model;
pub mod proof;
pub mod rule;
pub mod spec;
mod stores;
mod takings;
