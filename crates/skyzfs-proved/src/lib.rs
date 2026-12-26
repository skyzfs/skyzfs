//! The rules of SkyZFS that are proved with [Verus], on the code that
//! ships (FIP-0001, `docs/fip-0001-verus.md`): decisions and data
//! structures, with no I/O.
//!
//! It holds [`maps`], the maps of changed blocks of a held cut,
//! [`mod@intent`], the intent map, and [`state`], the cut state
//! (`docs/skyzfs-design.md` §5.2 has all three). [`cuts`] is no code: it
//! has the theorem of the held cuts and a model of the cut state.
//!
//! A function is proved when it is in this crate, but for two modules,
//! which say so themselves: [`intent::format`], and for now [`state`],
//! which moved here to be proved. What is proved of a function
//! is in the module's `spec.rs`, apart from the proofs, and what the
//! proofs assume is in `TRUSTED.md`, which CI holds against the source.
//! A plain `cargo build` or `cargo test` erases the specifications and
//! the proofs and needs no Verus; `scripts/ci/verus.sh` gets the pinned
//! release (`verus-pin.env`) and runs the proofs, as the job `verify`
//! does.
//!
//! [Verus]: https://github.com/verus-lang/verus
#![forbid(unsafe_code)]

pub mod cuts;
pub mod intent;
pub mod maps;
pub mod region;
// For now the verifier does not look at it: TRUSTED.md has the row.
#[cfg_attr(verus_keep_ghost, verifier::external)]
pub mod state;

// The layouts are computed in `usize`, and the proofs ask for 64 bits.
const _: () = assert!(usize::BITS == 64);
