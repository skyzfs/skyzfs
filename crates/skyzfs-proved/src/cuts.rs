//! Held cuts: the theorem of stage 2 and a model of the code that keeps
//! it (`docs/fip-0001-stage2-model.md`, "the note").
//!
//! **Nothing here runs, and nothing here is about words.** The cut state
//! itself is [`crate::state`], which is proved in part: its head says which.
//! This module was written before it moved
//! here, to find out whether the theorem can be proved:
//!
//! > after a death at any store, and in the middle of any write, every
//! > held cut reads as the volume was at its instant.
//!
//! | File | What it has | To be read by |
//! |---|---|---|
//! | [`spec`] | What a held cut reads, and what is right: the statement. And what it takes for granted: what a state begins as, and what the store sees to | Whoever approves the theorem |
//! | [`model`] | What the code does, store by store, and a death | Whoever knows `state.rs`: where that is not proved to do the same, the two are compared by reading alone |
//! | [`rule`] | The rule of the region that every store keeps | Whoever proves `state.rs` |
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
//! the model does what `state.rs` does is itself such a place**, where
//! `state/spec.rs` does not say that they agree.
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
//!   copy is made only when it is needed (P11, P45), is not stated. That a
//!   slot stays in use only while it is needed (P56) is in `state/spec.rs`.
//! - **The mark, the newest cut's state, the figures, the count of
//!   abandoned cuts** (P27, P29, P40, P52, P53) and the word that vouches
//!   for the whole cuts (P69, A18). Of the first two, `state/spec.rs` says
//!   what a freeze does (`frozen`), and of the count of replaced cuts what
//!   each operation adds.
//! - **The imports' note**, and the step of a state of version 3 to
//!   version 4 at a start, which makes room for it: no cut, map or record
//!   is read from its words.
//! - **A begin and the checks of a start** (P3 to P5, P42 to P50, A9): the
//!   model starts when a begin has made its last store, and a start takes
//!   up what the last process left.
//! - **The index in memory** of the records (P15). It is proved with the code
//!   (`indexed` in `state/spec.rs`).
//! - **Slices** and what is made of them (P31 to P33, P60 to P62), and the
//!   reader (A16): the statement is of one block.
//! - **The rest of a promotion** (A17). The state is a `complete` volume's
//!   at once, where the code tells it so at the next start (P68).
//! - That a start has one taking to go on with, and one cut that waits
//!   (P54), is proved (`rule`, the shape), so neither the model nor the code
//!   has a loop there. So is that no newer cut than one in its flush is
//!   held: `flush_failed`'s other heir is not there.
//!
//! # What the store has to see to
//!
//! The assumptions of the note, §3.2, are preconditions where one can be
//! stated: `State::allowed` (A7, A8, A13, A14, A17) and `spec::begun`
//! (A10). The others are in how the model is made:
//!
//! - A3: a write of the copies is whole up to the first that fails, a torn
//!   one changes its own slots alone (`World::write_copies`), and the
//!   threads change no block outside a change's range (`World::change`);
//! - A4: a slot holds what was last written to it, after a death too: no
//!   step but `write_copies` changes `Files::copies`;
//! - A6: `World::freeze` finds no write under way;
//! - A11: `World::discard` changes no content, only what is noted, and a
//!   write after it is a `change` of its own;
//! - A15: the copy of an absent block fails (`World::part`);
//! - A16: the reader leaves out an absent block that was answered `Image`,
//!   and uses an answer in the state in which it was given (`State::right`).
//!
//! # What the note does not say
//!
//! Found while the proof was made. None makes the theorem false.
//!
//! 1. **The chain has an exception.** The note has "a held cut's `lo` is the
//!    number of the held cut before it". `give` stores the donor's `lo` in
//!    the heir before the donor goes. After a death between these two stores
//!    both are held, and the heir's `lo` is the donor's. `State::chained`
//!    says so. Between two operations of a living process nothing is half
//!    done (`State::at_rest`, which the theorem has as well), and the chain
//!    is as in the note. What the heir reads is right in both.
//! 2. **A13 is too weak.** It lets a move of the base change a block that is
//!    present. Take a `cache` volume and a held cut 1 that counts the whole
//!    volume, with block *b* absent and not in its map; *b* is filled, and
//!    then the base moves to a cut that has another content at *b*. Cut 1
//!    answers `Unchanged` for *b*, which means "as the base". That was right
//!    and is wrong now. So a move may not change a block that a whole cut
//!    leaves to the base either, held or still open. `State::allowed` has
//!    A13 so. The store seems to keep to that *(by reading)*. The base moves
//!    to a committed cut of this state, or to one of an earlier state whose
//!    commit was under way when that state ended, and which a later start
//!    finds in object storage (`descends` in the uploader's `driver.rs`).
//!    Such a cut differs from the base only at blocks that were present when
//!    it was frozen. The intent map names them until the cut is let go, so
//!    none was evicted, and all of them are present when a whole epoch
//!    begins. That epoch begins with every present block in the open map.
//! 3. **A `cache` volume's state must note no discard** (P51) for the
//!    theorem and not only for the upload: an absent block that was free,
//!    and is not any more once a write to it is allowed, did not stay as it
//!    was.
//! 4. A start freed records before it was told that the volume is a `cache`
//!    one, and so left some that no cut needs until the next operation. The
//!    store tells it first now.

mod example;
pub mod model;
pub mod proof;
pub mod rule;
pub mod spec;
pub(crate) mod stores;
pub(crate) mod takings;
