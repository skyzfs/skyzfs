//! F-T1 (the formats plan's §4.1, Q8): known answers
//! made by an independent implementation, `tests/vectors/m4_formats_kat.py`
//! (Python's standard library alone: AES-256-GCM, HKDF and postcard's
//! encoding written there from their specifications and the plan's §1).
//! CI runs the generator and fails when its output differs from the
//! committed vectors, which these tests read: so the bytes the Rust
//! code opens and encodes are pinned by something other than itself.
//!
//! Each sealed vector is a stored object with a fixed salt, under the
//! test key and the real frame header (`53 52 45 46 02 00 00 00` for SREF
//! v2); the format's open must give the known body, and postcard's
//! encoding of the expected value must be that body byte for byte.
//!
//! The SSUP v3 vectors (step d4) are the 1131 bytes made from given plain
//! fields and two passphrase slots with fixed salts, under the stand-in
//! KDF (`Counting`): `encode` must write them byte for byte from the same
//! fields and the slots as the generator wrote them, and `unlock` with
//! the stand-in KDF must open them; and `for_clone` and `change_slot`
//! must write the generator's clone and slot removal.

use std::collections::BTreeMap;

use skyzfs_crypt::{Passphrase, Slot, SlotChoice, SlotParams, SLOT_POSITIONS};

use super::sealed::{clone_base, key, manifest, other, refs, snap, volume, zfs_manifest};
use super::superblock3::{at, plain, slot_bytes, Counting};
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

/// The vector `name`, whole.
fn whole(name: &str) -> Vec<u8> {
    vectors()
        .get(name)
        .unwrap_or_else(|| panic!("no {name}"))
        .clone()
}

/// A position's 125 bytes as a slot (the plan's §1.2).
fn slot_of(b: &[u8]) -> Slot {
    assert_eq!(b.len(), 125);
    let be = |i: usize| u32::from_be_bytes(b[i..i + 4].try_into().expect("4 bytes"));
    let slot = Slot {
        kind: b[0],
        params: SlotParams {
            m_kib: be(1),
            t: be(5),
            p: be(9),
        },
        salt: b[13..45].try_into().expect("salt"),
        check: b[45..77].try_into().expect("check"),
        wrapped: b[77..125].try_into().expect("wrapped"),
    };
    assert_eq!(slot_bytes(&slot), b);
    slot
}

/// The KAT's two slots, at positions 0 and 1.
fn kat_slots() -> [Option<Slot>; SLOT_POSITIONS] {
    let mut slots: [Option<Slot>; SLOT_POSITIONS] = Default::default();
    slots[0] = Some(slot_of(&whole("ssup3.slot0")));
    slots[1] = Some(slot_of(&whole("ssup3.slot1")));
    slots
}

#[test]
fn kat_ssup3() {
    let slots = kat_slots();
    let params: Vec<_> = slots.iter().flatten().map(|s| s.params).collect();
    assert_eq!(params, [SlotParams::DEFAULT, SlotParams::GENERATED]);
    assert_eq!(whole("ssup3.kcv"), key().kcv().expect("kcv"));
    let stored = whole("ssup3.stored");
    assert_eq!(stored.len(), SSUP_V3_LEN);
    assert_eq!(&stored[1099..], &whole("ssup3.mac")[..]);
    let sb = NewSuperblock {
        plain: plain(volume()),
        generation: 1,
        slots: slots.clone(),
    };
    assert_eq!(sb.encode(&key(), volume()), Ok(stored.clone()));
    // Each passphrase opens its own slot with the stand-in KDF.
    for (p, n) in [("ssup3.passphrase0", 0), ("ssup3.passphrase1", 1)] {
        let kdf = Counting::default();
        let (v, k) = UnverifiedSuperblock::parse(&stored)
            .and_then(|u| {
                u.unlock(
                    &kdf,
                    &Passphrase::new(whole(p)),
                    volume(),
                    SlotChoice::At(at(n)),
                    None,
                )
            })
            .expect("unlock");
        assert_eq!(kdf.runs.get(), 1);
        assert_eq!(k.kcv(), key().kcv());
        assert_eq!(v.bytes(), &stored[..]);
        assert_eq!(v.plain(), &plain(volume()));
        assert_eq!(v.generation(), 1);
        assert_eq!(v.key_header().slots, slots);
    }
}

#[test]
fn kat_ssup3_for_clone_and_a_slot_removed() {
    let stored = whole("ssup3.stored");
    let v = UnverifiedSuperblock::parse(&stored)
        .and_then(|u| u.verify(&key(), volume(), None))
        .expect("verify");
    let clone = Superblock {
        vol_id: other(),
        size: 1 << 41,
        created_at_ms: 1_753_000_100_000,
        ..plain(other())
    };
    assert_eq!(v.for_clone(&key(), clone), Ok(whole("ssup3_clone.stored")));
    assert_eq!(
        v.change_slot(&key(), volume(), at(1), None),
        Ok(whole("ssup3_removed1.stored"))
    );
}
