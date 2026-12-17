//! F-T1, the sealed half (the formats plan's §4.1, Q8): known answers
//! made by an independent implementation, `tests/vectors/m4_formats_kat.py`
//! (Python's standard library alone: AES-256-GCM, HKDF and postcard's
//! encoding written there from their specifications and the plan's §1).
//! CI runs the generator and fails when its output differs from the
//! committed vectors, which these tests read: so the bytes the Rust
//! code opens and encodes are pinned by something other than itself.
//!
//! Each vector is a stored object with a fixed salt, under the test key
//! and the real frame header (`53 52 45 46 02 00 00 00` for SREF v2); the
//! format's open must give the known body, and postcard's encoding of the
//! expected value must be that body byte for byte.

use std::collections::BTreeMap;

use super::sealed::{clone_base, key, manifest, refs, snap, volume, zfs_manifest};
use crate::*;

const VECTORS: &str = include_str!("../../../../tests/vectors/m4_formats_kat.txt");

fn vectors() -> BTreeMap<&'static str, Vec<u8>> {
    VECTORS
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .map(|l| {
            let (name, hex) = l.split_once(' ').expect("name and hex");
            let bytes = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex"))
                .collect();
            (name, bytes)
        })
        .collect()
}

/// The vector `name`'s header, salt, body and stored bytes, checked for
/// their shape: the real frame, the salt after it, 56 bytes more than
/// the body.
fn vector(name: &str, magic: [u8; 4], version: u16) -> (Vec<u8>, Vec<u8>) {
    let v = vectors();
    let get = |field: &str| {
        v.get(format!("{name}.{field}").as_str())
            .unwrap_or_else(|| panic!("no {name}.{field}"))
            .clone()
    };
    let (header, salt, body, stored) = (get("header"), get("salt"), get("body"), get("stored"));
    assert_eq!(header, frame(magic, version, 0, &[]), "{name}: the frame");
    assert_eq!(&stored[..8], &header[..], "{name}: stored frame");
    assert_eq!(&stored[8..40], &salt[..], "{name}: salt");
    assert_eq!(stored.len(), body.len() + SEALED_OVERHEAD, "{name}: length");
    // The envelope alone, through the crate: the body is the plaintext.
    let kind = match magic {
        magic::REFS => skyzfs_crypt::ObjectKind::Refs,
        magic::SNAPSHOT => skyzfs_crypt::ObjectKind::SkyNbdManifest,
        magic::ZFS_MANIFEST => skyzfs_crypt::ObjectKind::ZfsManifest,
        _ => skyzfs_crypt::ObjectKind::CloneBase,
    };
    let plain = key()
        .open_object(kind, &crypt_id(volume()), &header, &stored[8..])
        .expect("the crate opens the vector");
    assert_eq!(plain, body, "{name}: the plaintext");
    (body, stored)
}

#[test]
fn kat_sref2() {
    let (body, stored) = vector("sref2", magic::REFS, 2);
    assert_eq!(
        &stored[..8],
        &[0x53, 0x52, 0x45, 0x46, 0x02, 0x00, 0x00, 0x00]
    );
    let want = refs();
    assert_eq!(
        postcard::to_allocvec(&(&want.rows, want.seq)).expect("body"),
        body
    );
    assert_eq!(SealedRefs::open(&stored, &key(), volume()), Ok(want));
}

#[test]
fn kat_ssnp2() {
    let (body, stored) = vector("ssnp2", magic::SNAPSHOT, 2);
    let want = manifest();
    assert_eq!(postcard::to_allocvec(&want).expect("body"), body);
    assert_eq!(
        SnapshotManifest::open_sealed(&stored, &key(), volume(), snap(0xa0)),
        Ok(want)
    );
}

#[test]
fn kat_scln2() {
    let (body, stored) = vector("scln2", magic::CLONE_BASE, 2);
    let want = clone_base();
    assert_eq!(postcard::to_allocvec(&want).expect("body"), body);
    assert_eq!(CloneBase::open_sealed(&stored, &key(), volume()), Ok(want));
}

#[test]
fn kat_szmn1() {
    let (body, stored) = vector("szmn1", magic::ZFS_MANIFEST, 1);
    assert_eq!(body, zfs_manifest());
    assert_eq!(
        open_zfs_manifest(
            &stored,
            &key(),
            volume(),
            body.len() as u32,
            blake3::hash(&body).as_bytes()
        ),
        Ok(body)
    );
}
