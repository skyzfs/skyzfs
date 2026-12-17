//! The sealed small objects of an encrypted volume (M4.5d, the formats
//! plan's §1.1 and §1.3 to §1.6): SREF v2 (the refs object, with `seq`),
//! SSNP v2 (the SkyNBD snapshot manifest), SCLN v2 (the clone base) and
//! `SZMN` v1 (the ZFS manifest).
//!
//! Each is its frame (`magic ‖ version ‖ flags`, flags 0) and then
//! `skyzfs_crypt`'s sealed envelope (`salt ‖ ciphertext ‖ tag`), of
//! [`SEALED_OVERHEAD`] bytes beyond the plaintext body; the associated
//! data begins with the frame's 8 bytes as stored. The volume id the
//! object is sealed under is **the one the reader derived itself** (the
//! volume under whose prefix it asked for the object, the clone's own
//! for a clone base), never one read from the object (the note's §3.2).
//!
//! # The order of a sealed open
//!
//! The plan's §1.1, the same for every kind: fewer than 8 bytes is
//! [`FormatError::Truncated`]; then the magic ([`FormatError::BadMagic`]);
//! then the version: below the sealed version
//! [`FormatError::PlainWhereSealed`], above it
//! [`FormatError::UnsupportedVersion`]; then a flag bit
//! ([`FormatError::Flags`]); then the envelope's open, where any failure,
//! fewer than 48 bytes after the frame included, is
//! [`FormatError::Crypt`] of an object's authentication; then the body's
//! decode ([`FormatError::Body`], and [`FormatError::Trailing`] for bytes
//! after it); then the body's own checks ([`FormatError::Mismatch`],
//! [`FormatError::Field`]).
//!
//! # The expectation picks the decoder
//!
//! Nothing here looks at an object to choose between plain and sealed
//! (the plan's §2.1, B1): the caller, who knows whether the volume is
//! encrypted, calls the plain decoder ([`Codec::decode`]) or the sealed
//! one, and each refuses the other's objects by their version
//! ([`FormatError::SealedWherePlain`], [`FormatError::PlainWhereSealed`]).

use skynbd_types::{SnapId, VolumeId};
use skyzfs_crypt::LineageKey;

use crate::{CloneBase, FormatError, RefsObject, SnapshotManifest};

/// A volume id as `skyzfs_crypt` takes it: the sixteen big-endian bytes
/// of its ULID (the note's §3.2).
pub fn crypt_id(v: VolumeId) -> skyzfs_crypt::VolumeId {
    v.0.to_bytes()
}

fn not_built<T>() -> Result<T, FormatError> {
    Err(FormatError::Encode("not built".into()))
}

/// The refs object of an encrypted volume (SREF v2, the plan's §1.3):
/// v1's rows and `seq`, the count of the object's writes. The first SREF
/// v2 a volume has holds `seq` 1, and every later write holds the `seq`
/// it read plus one ([`SealedRefs::next_seq`]); 0 is refused.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SealedRefs {
    /// The refs, pins, meta rows and owner, as a plain volume's
    /// [`RefsObject`] holds them.
    pub rows: RefsObject,
    /// The object's write count: 1 for the first, never 0.
    pub seq: u64,
}

impl SealedRefs {
    /// The object sealed for `vol`, the volume whose `refs` it is.
    pub fn seal(&self, _key: &LineageKey, _vol: VolumeId) -> Result<Vec<u8>, FormatError> {
        not_built()
    }

    /// `bytes` opened as `vol`'s refs object.
    pub fn open(_bytes: &[u8], _key: &LineageKey, _vol: VolumeId) -> Result<Self, FormatError> {
        not_built()
    }

    /// The `seq` of the next write: this one's plus one, refused past
    /// `u64::MAX`.
    pub fn next_seq(&self) -> Result<u64, FormatError> {
        not_built()
    }
}

impl SnapshotManifest {
    /// The manifest sealed for `vol` (SSNP v2, the plan's §1.4), which
    /// must be its own `vol_id`.
    pub fn seal(&self, _key: &LineageKey, _vol: VolumeId) -> Result<Vec<u8>, FormatError> {
        not_built()
    }

    /// `bytes` opened as the manifest of snapshot `snap` of `vol`: its
    /// body must name both.
    pub fn open_sealed(
        _bytes: &[u8],
        _key: &LineageKey,
        _vol: VolumeId,
        _snap: SnapId,
    ) -> Result<Self, FormatError> {
        not_built()
    }
}

impl CloneBase {
    /// The base sealed for `clone`, the clone's own volume (SCLN v2, the
    /// plan's §1.5), which must not be its base.
    pub fn seal(&self, _key: &LineageKey, _clone: VolumeId) -> Result<Vec<u8>, FormatError> {
        not_built()
    }

    /// `bytes` opened as the base of `clone`.
    pub fn open_sealed(
        _bytes: &[u8],
        _key: &LineageKey,
        _clone: VolumeId,
    ) -> Result<Self, FormatError> {
        not_built()
    }
}

/// A ZFS manifest's bytes sealed for `vol` (`SZMN` v1, the plan's §1.6):
/// the bytes as the agent gave them, with no encoding of their own.
pub fn seal_zfs_manifest(
    _manifest: &[u8],
    _key: &LineageKey,
    _vol: VolumeId,
) -> Result<Vec<u8>, FormatError> {
    not_built()
}

/// `bytes` opened as a ZFS manifest of `vol`, held to its snapshot's row.
pub fn open_zfs_manifest(
    _bytes: &[u8],
    _key: &LineageKey,
    _vol: VolumeId,
    _row_len: u32,
    _row_hash: &[u8; 32],
) -> Result<Vec<u8>, FormatError> {
    not_built()
}
