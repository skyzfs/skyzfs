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

use serde::de::DeserializeOwned;
use skynbd_types::{SnapId, VolumeId};
use skyzfs_crypt::{LineageKey, ObjectKind};

use crate::plant::{planted, Plant};
use crate::{
    frame, magic, sealed_version, CloneBase, FormatError, RefsObject, SnapshotManifest, FRAME_LEN,
};

/// A volume id as `skyzfs_crypt` takes it: the sixteen big-endian bytes
/// of its ULID (the note's §3.2).
pub fn crypt_id(v: VolumeId) -> skyzfs_crypt::VolumeId {
    v.0.to_bytes()
}

/// The version `magic` is sealed at. Every magic this module seals has
/// one; a magic without is a mistake of this module, refused as a body
/// that cannot be encoded.
fn version_of(magic: [u8; 4]) -> Result<u16, FormatError> {
    sealed_version(magic).ok_or_else(|| FormatError::Encode("a magic with no sealed form".into()))
}

/// The volume id an object of `vol` is keyed and bound to: `vol`'s own
/// (the reader's, or the writer's), never the lineage's.
fn bound_to(key: &LineageKey, vol: VolumeId) -> skyzfs_crypt::VolumeId {
    if planted(Plant::SealedUnderLineage) {
        return *key.lineage();
    }
    crypt_id(vol)
}

/// `body` sealed as an object of `kind` of `vol` under the frame of
/// `magic` at its sealed version, flags 0.
fn seal_body(
    magic: [u8; 4],
    kind: ObjectKind,
    key: &LineageKey,
    vol: VolumeId,
    body: &[u8],
) -> Result<Vec<u8>, FormatError> {
    let mut out = frame(magic, version_of(magic)?, 0, &[]);
    let sealed = key.seal_object(kind, &bound_to(key, vol), &out, body)?;
    out.extend_from_slice(&sealed);
    Ok(out)
}

/// The frame of a sealed object of `magic`, checked in the order of the
/// module's docs: its length, magic, version and flags, before any
/// crypto. Returns the frame's 8 bytes, the associated data's first.
pub(crate) fn sealed_frame(bytes: &[u8], magic: [u8; 4]) -> Result<&[u8], FormatError> {
    let sealed = version_of(magic)?;
    let Some(header) = bytes.get(..FRAME_LEN) else {
        return Err(FormatError::Truncated);
    };
    let got = [header[0], header[1], header[2], header[3]];
    if got != magic {
        return Err(FormatError::BadMagic {
            expected: magic,
            got,
        });
    }
    let version = u16::from_le_bytes([header[4], header[5]]);
    if version > sealed {
        return Err(FormatError::UnsupportedVersion {
            got: version,
            supported: sealed,
        });
    }
    if version < sealed && !planted(Plant::VersionAtMost) {
        return Err(FormatError::PlainWhereSealed { magic, version });
    }
    let flags = u16::from_le_bytes([header[6], header[7]]);
    if flags != 0 {
        return Err(FormatError::Flags { magic, flags });
    }
    Ok(header)
}

/// The plaintext of a sealed object of `magic` and `kind` of `vol`,
/// whose frame [`sealed_frame`] has taken.
fn open_body(
    bytes: &[u8],
    header: &[u8],
    kind: ObjectKind,
    key: &LineageKey,
    vol: VolumeId,
) -> Result<Vec<u8>, FormatError> {
    let sealed = bytes.get(FRAME_LEN..).unwrap_or_default();
    Ok(key.open_object(kind, &bound_to(key, vol), header, sealed)?)
}

/// A postcard body that must be consumed exactly (the plan's §1.1).
fn decode_exact<T: DeserializeOwned>(magic: [u8; 4], plain: &[u8]) -> Result<T, FormatError> {
    if planted(Plant::SealedTrailingOk) {
        return postcard::from_bytes(plain).map_err(|e| FormatError::Body(e.to_string()));
    }
    let (value, rest) =
        postcard::take_from_bytes(plain).map_err(|e| FormatError::Body(e.to_string()))?;
    if !rest.is_empty() {
        return Err(FormatError::Trailing {
            magic,
            extra: rest.len() as u64,
        });
    }
    Ok(value)
}

/// The postcard encoding of `value`.
fn encode<T: serde::Serialize>(value: &T) -> Result<Vec<u8>, FormatError> {
    postcard::to_allocvec(value).map_err(|e| FormatError::Encode(e.to_string()))
}

/// The refs object of an encrypted volume (SREF v2, the plan's §1.3):
/// v1's rows and `seq`, the count of the object's writes. The first SREF
/// v2 a volume has holds `seq` 1, and every later write, by any writer,
/// holds the `seq` it read plus one ([`SealedRefs::next_seq`]); 0 is
/// refused.
///
/// The plaintext is postcard of v1's four fields and then `seq`, which
/// is postcard of the v1 [`RefsObject`] followed by `seq`'s varint: the
/// frame's version, not the body, tells v1 from v2.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SealedRefs {
    /// The refs, pins, meta rows and owner, as a plain volume's
    /// [`RefsObject`] holds them.
    pub rows: RefsObject,
    /// The object's write count: 1 for the first, never 0.
    pub seq: u64,
}

const SEQ_ZERO: FormatError = FormatError::Field {
    magic: magic::REFS,
    what: "seq is 0",
};

impl SealedRefs {
    /// The object sealed for `vol`, the volume whose `refs` it is. A
    /// `seq` of 0, which [`SealedRefs::open`] refuses, is not written.
    pub fn seal(&self, key: &LineageKey, vol: VolumeId) -> Result<Vec<u8>, FormatError> {
        if self.seq == 0 {
            return Err(SEQ_ZERO);
        }
        let body = encode(&(&self.rows, self.seq))?;
        seal_body(magic::REFS, ObjectKind::Refs, key, vol, &body)
    }

    /// `bytes` opened as `vol`'s refs object.
    pub fn open(bytes: &[u8], key: &LineageKey, vol: VolumeId) -> Result<Self, FormatError> {
        let header = sealed_frame(bytes, magic::REFS)?;
        let plain = open_body(bytes, header, ObjectKind::Refs, key, vol)?;
        let (rows, seq): (RefsObject, u64) = decode_exact(magic::REFS, &plain)?;
        if seq == 0 {
            return Err(SEQ_ZERO);
        }
        Ok(SealedRefs { rows, seq })
    }

    /// The `seq` of the next write: this one's plus one, refused past
    /// `u64::MAX`, which no volume reaches.
    pub fn next_seq(&self) -> Result<u64, FormatError> {
        if planted(Plant::SeqWraps) {
            return Ok(self.seq.wrapping_add(1));
        }
        self.seq.checked_add(1).ok_or(FormatError::Field {
            magic: magic::REFS,
            what: "seq would pass u64::MAX",
        })
    }
}

impl SnapshotManifest {
    /// The manifest sealed for `vol` (SSNP v2, the plan's §1.4), which
    /// must be its own `vol_id`: a manifest that
    /// [`SnapshotManifest::open_sealed`] would refuse is not written.
    pub fn seal(&self, key: &LineageKey, vol: VolumeId) -> Result<Vec<u8>, FormatError> {
        if self.vol_id != vol {
            return Err(FormatError::Mismatch {
                magic: magic::SNAPSHOT,
                what: "volume id is not the one it is sealed for",
            });
        }
        let body = encode(self)?;
        seal_body(magic::SNAPSHOT, ObjectKind::SkyNbdManifest, key, vol, &body)
    }

    /// `bytes` opened as the manifest of snapshot `snap` of `vol`. The
    /// associated data names neither (the note's §3.2), so the body must
    /// name both: else a sealed manifest of a volume put at another
    /// snapshot's key of the same volume would name its commit.
    pub fn open_sealed(
        bytes: &[u8],
        key: &LineageKey,
        vol: VolumeId,
        snap: SnapId,
    ) -> Result<Self, FormatError> {
        let header = sealed_frame(bytes, magic::SNAPSHOT)?;
        let plain = open_body(bytes, header, ObjectKind::SkyNbdManifest, key, vol)?;
        let m: SnapshotManifest = decode_exact(magic::SNAPSHOT, &plain)?;
        if m.snap_id != snap && !planted(Plant::ManifestSnapUnchecked) {
            return Err(FormatError::Mismatch {
                magic: magic::SNAPSHOT,
                what: "snapshot id is not the one asked",
            });
        }
        if m.vol_id != vol {
            return Err(FormatError::Mismatch {
                magic: magic::SNAPSHOT,
                what: "volume id is not the reader's",
            });
        }
        Ok(m)
    }
}

const BASE_OF_ITSELF: FormatError = FormatError::Mismatch {
    magic: magic::CLONE_BASE,
    what: "base is its own volume",
};

impl CloneBase {
    /// The base sealed for `clone`, the clone's own volume (SCLN v2, the
    /// plan's §1.5), so that a base cannot move between clones of one
    /// lineage. A base of itself is not written.
    pub fn seal(&self, key: &LineageKey, clone: VolumeId) -> Result<Vec<u8>, FormatError> {
        if self.base_vol == clone {
            return Err(BASE_OF_ITSELF);
        }
        let body = encode(self)?;
        seal_body(magic::CLONE_BASE, ObjectKind::CloneBase, key, clone, &body)
    }

    /// `bytes` opened as the base of `clone`. A base that names its own
    /// clone is refused.
    pub fn open_sealed(
        bytes: &[u8],
        key: &LineageKey,
        clone: VolumeId,
    ) -> Result<Self, FormatError> {
        let header = sealed_frame(bytes, magic::CLONE_BASE)?;
        let plain = open_body(bytes, header, ObjectKind::CloneBase, key, clone)?;
        let base: CloneBase = decode_exact(magic::CLONE_BASE, &plain)?;
        if base.base_vol == clone {
            return Err(BASE_OF_ITSELF);
        }
        Ok(base)
    }
}

/// A ZFS manifest's bytes sealed for `vol` (`SZMN` v1, the plan's §1.6):
/// the bytes as the agent gave them, with no encoding of their own; the
/// envelope's length gives theirs. The snapshot's row keeps the length
/// and BLAKE3 hash of these plaintext bytes. A manifest longer than a
/// row can name (`u32`) is not sealed.
pub fn seal_zfs_manifest(
    manifest: &[u8],
    key: &LineageKey,
    vol: VolumeId,
) -> Result<Vec<u8>, FormatError> {
    if u32::try_from(manifest.len()).is_err() {
        return Err(FormatError::Encode(
            "a ZFS manifest longer than its row can name".into(),
        ));
    }
    seal_body(
        magic::ZFS_MANIFEST,
        ObjectKind::ZfsManifest,
        key,
        vol,
        manifest,
    )
}

/// `bytes` opened as a ZFS manifest of `vol`, held to its snapshot's
/// row (`row_len` and `row_hash`, from the sealed refs object): after the
/// frame, a stored length other than `row_len` + 56 is
/// [`FormatError::Length`] before any decryption (the row, which is
/// authenticated, bounds what is opened); then the open; then a BLAKE3
/// hash of the plaintext other than `row_hash` is
/// [`FormatError::Mismatch`], which a swap of two sealed manifests of one
/// volume is.
pub fn open_zfs_manifest(
    bytes: &[u8],
    key: &LineageKey,
    vol: VolumeId,
    row_len: u32,
    row_hash: &[u8; 32],
) -> Result<Vec<u8>, FormatError> {
    let m = magic::ZFS_MANIFEST;
    let header = sealed_frame(bytes, m)?;
    let want = u64::from(row_len) + crate::SEALED_OVERHEAD as u64;
    if bytes.len() as u64 != want {
        return Err(FormatError::Length {
            magic: m,
            version: 1,
            got: bytes.len() as u64,
            want,
        });
    }
    let plain = open_body(bytes, header, ObjectKind::ZfsManifest, key, vol)?;
    if blake3::hash(&plain).as_bytes() != row_hash && !planted(Plant::ZfsManifestRowUnchecked) {
        return Err(FormatError::Mismatch {
            magic: m,
            what: "manifest's hash is not its row's",
        });
    }
    Ok(plain)
}
