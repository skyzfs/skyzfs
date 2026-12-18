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
    let Some(rest) = key
        .strip_prefix(PREFIX)
        .and_then(|rest| rest.strip_prefix('/'))
    else {
        return KeyKind::Other;
    };
    // The volume's part, then what lies under it.
    let Some((_, under)) = rest.split_once('/') else {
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

/// The bytes encryption adds to a PUT of `stored` bytes at `key` of an
/// encrypted volume of frame size `frame` (the engine plan's §1.10, the
/// note's §6). Not built yet: 0.
pub fn sealed_crypto_bytes(frame: FrameSize, key: &str, stored: u64) -> u64 {
    let _ = (frame, key, stored);
    0
}

/// The function a meter of a volume of `enc` counts its crypto bytes
/// with (`skynbd_store::Meter::with_crypto`). Not built yet: none.
pub fn crypto_bytes(enc: &Encryption) -> Option<CryptoBytes> {
    let _ = (
        enc,
        crate::plant::planted(crate::plant::Plant::CryptoByKindOff),
    );
    None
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
