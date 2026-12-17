//! SSUP v3, the encrypted volume's superblock (M4.5d, the formats plan's
//! §1.2; the encryption note's §3.1, §3.5 and §5, B1).
//!
//! Not built yet: the types and their functions are here so that the
//! tests build; every function refuses.
//!
//! # Unverified is not verified (F-T15)
//!
//! What a superblock holds is reached only through a
//! [`VerifiedSuperblock`], which only [`UnverifiedSuperblock::unlock`] and
//! [`UnverifiedSuperblock::verify`] make. This compiles:
//!
//! ```no_run
//! use skynbd_format::{FormatError, UnverifiedSuperblock};
//! use skyzfs_crypt::{Argon2id, Passphrase, SlotChoice};
//!
//! fn open(b: &[u8], vol: skynbd_types::VolumeId, p: &Passphrase) -> Result<u64, FormatError> {
//!     let u = UnverifiedSuperblock::parse(b)?;
//!     let (sb, _key) = u.unlock(&Argon2id, p, vol, SlotChoice::Each, None)?;
//!     let slots = sb.key_header().slots.iter().flatten().count() as u64;
//!     Ok(sb.plain().size + sb.plain().shard_bytes + sb.generation() + slots)
//! }
//! ```
//!
//! and none of these does. An unverified superblock is not a verified
//! one:
//!
//! ```compile_fail
//! use skynbd_format::{UnverifiedSuperblock, VerifiedSuperblock};
//!
//! fn trusted(u: UnverifiedSuperblock) -> VerifiedSuperblock {
//!     u
//! }
//! ```
//!
//! Its size, shard size, generation and slots are not reachable before
//! `unlock` or `verify`:
//!
//! ```compile_fail
//! fn size(u: &skynbd_format::UnverifiedSuperblock) -> u64 {
//!     u.plain().size
//! }
//! ```
//!
//! ```compile_fail
//! fn shard_bytes(u: &skynbd_format::UnverifiedSuperblock) -> u64 {
//!     u.plain().shard_bytes
//! }
//! ```
//!
//! ```compile_fail
//! fn generation(u: &skynbd_format::UnverifiedSuperblock) -> u64 {
//!     u.generation()
//! }
//! ```
//!
//! ```compile_fail
//! fn slots(u: &skynbd_format::UnverifiedSuperblock) -> usize {
//!     u.key_header().slots.iter().flatten().count()
//! }
//! ```
//!
//! ```compile_fail
//! fn fields(u: &skynbd_format::UnverifiedSuperblock) -> u64 {
//!     u.header.generation + u.plain.size
//! }
//! ```
//!
//! ```compile_fail
//! fn bytes(u: &skynbd_format::UnverifiedSuperblock) -> &[u8] {
//!     u.bytes()
//! }
//! ```
//!
//! And there is no function from bytes to "plain or encrypted": the plain
//! decoder gives a plain superblock and the parse an unverified SSUP v3,
//! and neither gives the other (the formats plan's §2.1).
//!
//! ```compile_fail
//! use skynbd_format::{Codec, Superblock, UnverifiedSuperblock};
//!
//! fn either(b: &[u8]) -> Result<UnverifiedSuperblock, skynbd_format::FormatError> {
//!     Superblock::decode(b)
//! }
//! ```
//!
//! ```compile_fail
//! use skynbd_format::{Superblock, UnverifiedSuperblock};
//!
//! fn either(b: &[u8]) -> Result<Superblock, skynbd_format::FormatError> {
//!     UnverifiedSuperblock::parse(b)
//! }
//! ```

use skynbd_types::VolumeId;
use skyzfs_crypt::{
    Expectation, Kdf, KeyHeader, LineageKey, Passphrase, Slot, SlotChoice, SlotPosition,
    SLOT_POSITIONS,
};

use crate::{FormatError, Superblock};

fn not_built<T>() -> Result<T, FormatError> {
    Err(FormatError::Encode("not built".into()))
}

/// A superblock to encode as SSUP v3.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSuperblock {
    /// The plain fields.
    pub plain: Superblock,
    /// The generation, 1 at create.
    pub generation: u64,
    /// The eight positions.
    pub slots: [Option<Slot>; SLOT_POSITIONS],
}

impl NewSuperblock {
    /// The superblock's 1131 bytes, MACed for `vol`.
    pub fn encode(&self, _key: &LineageKey, _vol: VolumeId) -> Result<Vec<u8>, FormatError> {
        not_built()
    }
}

/// An SSUP v3 whose MAC has not been checked.
pub struct UnverifiedSuperblock {
    _bytes: Vec<u8>,
}

impl std::fmt::Debug for UnverifiedSuperblock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("UnverifiedSuperblock(..)")
    }
}

impl UnverifiedSuperblock {
    /// Step 3's parse.
    pub fn parse(_bytes: &[u8]) -> Result<Self, FormatError> {
        not_built()
    }

    /// Steps 3 to 5 with a passphrase.
    pub fn unlock(
        self,
        _kdf: &dyn Kdf,
        _pass: &Passphrase,
        _vol: VolumeId,
        _choice: SlotChoice,
        _expect: Option<&Expectation>,
    ) -> Result<(VerifiedSuperblock, LineageKey), FormatError> {
        not_built()
    }

    /// Step 8, with the key held.
    pub fn verify(
        self,
        _key: &LineageKey,
        _vol: VolumeId,
        _expect: Option<&Expectation>,
    ) -> Result<VerifiedSuperblock, FormatError> {
        not_built()
    }
}

/// An SSUP v3 whose MAC holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedSuperblock {
    bytes: Vec<u8>,
    header: KeyHeader,
    plain: Superblock,
}

impl VerifiedSuperblock {
    /// The plain fields.
    pub fn plain(&self) -> &Superblock {
        &self.plain
    }

    /// The fields the keys rest on.
    pub fn key_header(&self) -> &KeyHeader {
        &self.header
    }

    /// The generation.
    pub fn generation(&self) -> u64 {
        self.header.generation
    }

    /// The 1131 bytes.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// A slot change at one position.
    pub fn change_slot(
        &self,
        _key: &LineageKey,
        _vol: VolumeId,
        _at: SlotPosition,
        _slot: Option<Slot>,
    ) -> Result<Vec<u8>, FormatError> {
        not_built()
    }

    /// The superblock of a clone.
    pub fn for_clone(&self, _key: &LineageKey, _clone: Superblock) -> Result<Vec<u8>, FormatError> {
        not_built()
    }

    /// The superblock at a higher generation.
    pub fn with_generation(
        &self,
        _key: &LineageKey,
        _vol: VolumeId,
        _generation: u64,
    ) -> Result<Vec<u8>, FormatError> {
        not_built()
    }
}
