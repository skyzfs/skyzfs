//! S3 key scheme (design §5.1). All keys live under `skynbd/v1/{vol}/`.

use skynbd_store::{CryptoBytes, KeyKind};
use skynbd_types::{NodeHash, SegmentId, VolumeId};
use skyzfs_crypt::FrameSize;

use crate::Encryption;

pub const PREFIX: &str = "skynbd/v1";

fn hex(bytes: &[u8; 32]) -> String {
    let mut s = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(s, "{b:02x}");
    }
    s
}

pub fn volume_prefix(vol: VolumeId) -> String {
    format!("{PREFIX}/{vol}/")
}

pub fn superblock(vol: VolumeId, gen: u64) -> String {
    format!("{PREFIX}/{vol}/sb/{gen}")
}

pub fn segment(vol: VolumeId, seg: SegmentId) -> String {
    format!("{PREFIX}/{vol}/seg/{seg}")
}

pub fn snapshot(vol: VolumeId, snap: skynbd_types::SnapId) -> String {
    format!("{PREFIX}/{vol}/snap/{snap}")
}

/// Clone provenance object (CSI design §4.1): fixed key, present only on
/// clone volumes.
pub fn clone_base(vol: VolumeId) -> String {
    format!("{PREFIX}/{vol}/base")
}

pub fn cas_object(vol: VolumeId, hash: &[u8; 32]) -> String {
    format!("{PREFIX}/{vol}/obj/{}", hex(hash))
}

pub fn node(vol: VolumeId, hash: &NodeHash) -> String {
    format!("{PREFIX}/{vol}/node/{}", hex(hash))
}

pub fn commit(vol: VolumeId, hash: &[u8; 32]) -> String {
    format!("{PREFIX}/{vol}/commit/{}", hex(hash))
}

/// The materialized extent map for exactly that commit (design D-M7).
/// Immutable; GC sweeps it with the commit that names it.
pub fn emap(vol: VolumeId, commit: &[u8; 32]) -> String {
    format!("{PREFIX}/{vol}/emap/{}", hex(commit))
}

/// The name-index marker for a volume (design D-M9): `volume_id` is
/// `blake3(name)`, so name → prefix needs no listing — this closes the
/// reverse direction, making the export namespace reconstructible after
/// total refs loss. Written at create, removed at delete; lives outside
/// every volume prefix, so per-volume GC never sees it.
pub fn vol_index(name: &str) -> String {
    format!("{PREFIX}/index/vol/{name}")
}

/// The listing prefix for [`vol_index`] markers.
pub fn vol_index_prefix() -> String {
    format!("{PREFIX}/index/vol/")
}

/// What `key` holds, by its name (M4.1, the bytes PUT by kind): a
/// volume's [`segment`], [`node`] or [`commit`], its refs object
/// (`skynbd_refs::refs_key`), or anything else. Given to
/// `skynbd_store::Meter::new`, which cannot see this crate.
pub fn kind_of(key: &str) -> KeyKind {
    let Some(under) = under_volume(key) else {
        return KeyKind::Other;
    };
    if under.starts_with("seg/") {
        KeyKind::Segment
    } else if under.starts_with("node/") {
        KeyKind::Node
    } else if under.starts_with("commit/") {
        KeyKind::Commit
    } else if under == "refs" {
        KeyKind::Refs
    } else {
        KeyKind::Other
    }
}

/// What lies under the volume's part of `key`, a key of this scheme
/// (`seg/<id>`, `refs`, `snap/<id>`, ...), or `None` for a key of no
/// volume.
fn under_volume(key: &str) -> Option<&str> {
    let rest = key.strip_prefix(PREFIX)?.strip_prefix('/')?;
    Some(rest.split_once('/')?.1)
}

/// The bytes encryption adds to a PUT of `stored` bytes at `key` of an
/// encrypted volume of frame size `frame` (the engine plan's §1.10, the
/// note's §6), within its stored bytes:
///
/// - a segment: its tags, 16 per frame begun, the stored length less the
///   plaintext's ([`FrameSize::plain_len`]); a length no plaintext gives
///   (a last frame of 16 bytes or fewer, which no seal writes) counts 16
///   per frame begun, never more than `stored`;
/// - the refs object (SREF v2), a snapshot manifest (SSNP v2) and the
///   clone base (SCLN v2): 48, the salt and the tag over the plain framed
///   object ([`skyzfs_crypt::OBJECT_OVERHEAD`]);
/// - a ZFS manifest (`SZMN` v1, `skyzfs/manifest/<id>`): 56, the frame
///   too, since the plain one is the agent's bytes with no frame
///   ([`skynbd_format::SEALED_OVERHEAD`]);
/// - anything else 0: `sb/0`'s MAC and slots are not an envelope, and
///   nodes, commits and the name index are plaintext.
pub fn sealed_crypto_bytes(frame: FrameSize, key: &str, stored: u64) -> u64 {
    crypto_of(frame, key, stored, false)
}

/// [`sealed_crypto_bytes`], and under plant P-E13 an SSNP counted as an
/// `SZMN` (`ssnp_as_szmn`).
fn crypto_of(frame: FrameSize, key: &str, stored: u64, ssnp_as_szmn: bool) -> u64 {
    let object = skyzfs_crypt::OBJECT_OVERHEAD as u64;
    let zfs = skynbd_format::SEALED_OVERHEAD as u64;
    let Some(under) = under_volume(key) else {
        return 0;
    };
    let crypto = if under.starts_with("seg/") {
        let tags = skyzfs_crypt::TAG_LEN as u64 * stored.div_ceil(frame.stored_bytes());
        frame.plain_len(stored).map_or(tags, |plain| stored - plain)
    } else if under.starts_with("snap/") && ssnp_as_szmn {
        zfs
    } else if under == "refs" || under == "base" || under.starts_with("snap/") {
        object
    } else if under.starts_with("skyzfs/manifest/") {
        zfs
    } else {
        0
    };
    crypto.min(stored)
}

/// The function a meter of a volume of `enc` counts its crypto bytes
/// with (`skynbd_store::Meter::with_crypto`, the engine plan's §1.10):
/// none for a plain volume, whose crypto bytes are 0, and
/// [`sealed_crypto_bytes`] at the key's frame size for an encrypted one.
/// The daemon's meter takes it in M4.5f, with the status key.
pub fn crypto_bytes(enc: &Encryption) -> Option<CryptoBytes> {
    // The plant: the function by kind off, a plain volume counted as an
    // encrypted one of 64 KiB frames and an SSNP as an SZMN.
    let off = crate::plant::planted(crate::plant::Plant::CryptoByKindOff);
    let frame = match enc {
        Encryption::Sealed(key) => key.frame(),
        Encryption::Plain if off => FrameSize::K64,
        Encryption::Plain => return None,
    };
    Some(std::sync::Arc::new(move |key: &str, stored: u64| {
        crypto_of(frame, key, stored, off)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each key the engine and the refs object write has its kind, and
    /// a key of no known place is `other` (M4.1, test 1).
    ///
    /// Plants: `refs` matched as a prefix (a key under the volume named
    /// `refs...` taken for the row); the volume's part not skipped (no
    /// key read as a segment).
    #[test]
    fn each_key_has_its_kind() {
        let vol = VolumeId(ulid::Ulid::from_parts(1, 2));
        let seg = SegmentId(ulid::Ulid::from_parts(3, 4));
        let snap = skynbd_types::SnapId(ulid::Ulid::from_parts(5, 6));
        for (key, kind) in [
            (segment(vol, seg), KeyKind::Segment),
            (node(vol, &[0xAB; 32]), KeyKind::Node),
            (commit(vol, &[1; 32]), KeyKind::Commit),
            (skynbd_refs::refs_key(vol), KeyKind::Refs),
            (superblock(vol, 0), KeyKind::Other),
            (snapshot(vol, snap), KeyKind::Other),
            (clone_base(vol), KeyKind::Other),
            (cas_object(vol, &[2; 32]), KeyKind::Other),
            (emap(vol, &[3; 32]), KeyKind::Other),
            (vol_index("seg"), KeyKind::Other),
            (format!("{}refsx", volume_prefix(vol)), KeyKind::Other),
            (
                format!("{}skyzfs/manifest/t", volume_prefix(vol)),
                KeyKind::Other,
            ),
            ("seg/a".to_string(), KeyKind::Other),
            ("elsewhere/v/seg/a".to_string(), KeyKind::Other),
        ] {
            assert_eq!(kind_of(&key), kind, "{key}");
        }
    }

    #[test]
    fn keys_are_stable_and_prefixed() {
        let vol = VolumeId(ulid::Ulid::from_parts(1, 2));
        let seg = SegmentId(ulid::Ulid::from_parts(3, 4));
        assert!(superblock(vol, 0).starts_with(&volume_prefix(vol)));
        assert!(segment(vol, seg).contains("/seg/"));
        assert!(node(vol, &[0xAB; 32]).ends_with(&"ab".repeat(32)));
        assert!(commit(vol, &[1; 32]).contains("/commit/"));
        assert!(cas_object(vol, &[2; 32]).contains("/obj/"));
    }
}
