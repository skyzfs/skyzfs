//! The bytes of the manifests a volume's writers PUT (the engine plan's
//! §1.9): the engine's snapshot manifest (`snap/<SnapId>`, SSNP) and the
//! uploader's ZFS manifest (`skyzfs/manifest/<SnapId>`, `SZMN`). One
//! function for each, which every writer calls with its volume's
//! expectation, so that the writers of an encrypted volume seal what the
//! writers of a plain one encode, and M4.5f has one function to call.

use skynbd_format::{seal_zfs_manifest, Codec, FormatError, SnapshotManifest};
use skynbd_types::VolumeId;

use crate::Encryption;

/// The bytes of `manifest` as a volume of `enc` stores them: plain, SSNP
/// v1 as [`skynbd_format::Codec::encode`] writes it, byte for byte as
/// before; sealed, SSNP v2 sealed for the manifest's own volume
/// ([`SnapshotManifest::seal`]).
pub fn snapshot_manifest_bytes(
    enc: &Encryption,
    manifest: &SnapshotManifest,
) -> Result<Vec<u8>, FormatError> {
    match enc {
        Encryption::Plain => manifest.encode(),
        Encryption::Sealed(key) => manifest.seal(key, manifest.vol_id),
    }
}

/// The bytes of a ZFS manifest of `vol` as a volume of `enc` stores
/// them: plain, the agent's bytes as given; sealed, `SZMN` v1 for `vol`
/// ([`skynbd_format::seal_zfs_manifest`]). The snapshot's row keeps the
/// length and BLAKE3 hash of the plaintext either way; a reader opens a
/// sealed one with [`skynbd_format::open_zfs_manifest`] against its row.
pub fn zfs_manifest_bytes(
    enc: &Encryption,
    manifest: &[u8],
    vol: VolumeId,
) -> Result<Vec<u8>, FormatError> {
    match enc {
        Encryption::Plain => Ok(manifest.to_vec()),
        Encryption::Sealed(key) => seal_zfs_manifest(manifest, key, vol),
    }
}
