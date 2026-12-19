//! The encryption's primitives (M4.5c of `docs/skyzfs-m4-encryption-design.md`,
//! "the note" below; design decision D8): what turns a volume key into
//! the keys of its segments, its sealed small objects and its
//! superblock's MAC, and what wraps the volume key in key slots. No I/O,
//! no async, no format: the superblock's, the refs object's and the
//! manifests' encodings are M4.5d's, and they call this crate.
//!
//! Suite 1 (the note's §3.2): AES-256-GCM, HKDF-SHA256 and HMAC-SHA256
//! from `ring`, and Argon2id (version 0x13) from RustCrypto's `argon2`.
//!
//! # What is here
//!
//! - [`VolumeKey`], the 32 random bytes made once per lineage (§3.1), in
//!   a buffer cleared on drop; [`LineageKey`], a volume key with the
//!   context every derivation takes (its lineage id, key id, suite and
//!   frame size): the "verified volume key" an engine is given (§5, B1).
//! - Derivations (§3.2): every key is HKDF-SHA256 with the volume key as
//!   input key material, the lineage id as salt, and a label and the
//!   whole context as `info` ([`LineageKey::kcv`],
//!   [`LineageKey::superblock_mac`], and the keys inside the segment and
//!   object functions). A derived key is made where it is used and
//!   dropped right after; none is cached.
//! - A segment's frames (§3.3, §3.4): [`LineageKey::seal_segment`],
//!   [`FrameSize::widen`] and [`LineageKey::open_segment_range`].
//! - The sealed small object (§2, §3.2): [`LineageKey::seal_object`] and
//!   [`LineageKey::open_object`].
//! - Key slots (§3.1, §5): [`make_passphrase_slot`], [`open_slot`], and
//!   the superblock's steps 3 to 5 in [`unlock`] (and step 8, with no
//!   KDF, in [`verify_header`]). Every field is bounded before any KDF
//!   runs; every failure of those steps is [`CryptError::DoesNotOpen`].
//!
//! # Fixed widths
//!
//! Every `info` and associated data is a concatenation of fixed-width
//! fields (a label, then one byte for a suite or kind, sixteen for an id,
//! four big-endian for a key id or a frame size, eight big-endian for a
//! frame index), so that no two contexts give the same bytes. The one
//! field of varying length, a sealed object's frame header, comes first
//! in its associated data and everything after it is fixed, so it too is
//! read one way only.
//!
//! # Memory
//!
//! The bytes this crate holds itself (the volume key, a passphrase, the
//! KDF's output and its memory, a derived key's bytes) are cleared before
//! they are freed. `ring`'s key types (`aead::LessSafeKey`, `hkdf::Prk`,
//! `hmac::Key`) are not, as the note's §3.2 says: their copies lie in
//! freed memory until it is reused, bounded by the daemon's dump settings
//! and locked memory (§4.1).
//!
//! Since M4.5f1 the volume key and a passphrase are kept on a [`Secret`]:
//! on Linux pages of their own marked `MADV_DONTDUMP`, left out of a core
//! dump even where `fs.suid_dumpable` 2 still makes one of a process that
//! is not dumpable (the daemon plan's §1.5, Q2 = (a)); elsewhere the heap.
//!
//! # `unsafe`
//!
//! The crate denies `unsafe` code but in one module, `secret`, its only
//! `unsafe`: the mapping, the advice and the unmapping of a secret's
//! pages, through `rustix`, each block with why it is sound (the daemon
//! plan's Q2 = (a); `Cargo.toml` says so beside the dependency). Until
//! M4.5f1 the crate forbade it.

#![deny(unsafe_code)]
#![deny(unsafe_op_in_unsafe_fn)]
#![warn(missing_docs)]

mod error;
mod frames;
mod keys;
mod object;
mod plant;
mod secret;
mod slots;

pub use error::{AuthKind, CryptError};
pub use frames::{FrameSize, Widened, FRAME_FORMAT, TAG_LEN};
pub use keys::{
    Kcv, KeyId, LineageKey, SegmentId, Suite, VolumeId, VolumeKey, ACCEPT_REFS_CHALLENGE_LEN,
    ACCEPT_REFS_KEY_INFO, ACCEPT_REFS_MESSAGE, KCV_LEN, KEY_LEN, MAC_LEN,
};
pub use object::{ObjectKind, OBJECT_OVERHEAD, SALT_LEN};
pub use secret::Secret;
pub use slots::{
    make_passphrase_slot, open_slot, unlock, unlock_slot, verify_header, Argon2id, Expectation,
    HeaderMac, Kdf, KeyHeader, Passphrase, Slot, SlotChoice, SlotKind, SlotParams, SlotPosition,
    CHECK_LEN, KDF_OUT_LEN, SLOT_POSITIONS, WRAPPED_LEN,
};

#[cfg(test)]
mod tests;
