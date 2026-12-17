//! Test 5 of the note's §9.1: the sealed small object.

use proptest::prelude::*;

use super::{ensure, key, key_at, other_vk, NS, OTHER_NS, VK};
use crate::{
    AuthKind, CryptError, FrameSize, KeyId, LineageKey, ObjectKind, Suite, VolumeKey,
    OBJECT_OVERHEAD, SALT_LEN,
};

const KINDS: [ObjectKind; 4] = [
    ObjectKind::Refs,
    ObjectKind::SkyNbdManifest,
    ObjectKind::ZfsManifest,
    ObjectKind::CloneBase,
];

/// A stand-in frame header, not SREF v2's real one (`SREF` 02 00 00 00:
/// the version is little-endian). It is an opaque input to the
/// associated data here; the real headers' vectors are in `skynbd-format`.
const HEADER: &[u8] = b"SREF\x00\x02\x00\x00";

fn refused(case: &str, got: Result<Vec<u8>, CryptError>) -> Result<(), String> {
    match got {
        Err(CryptError::Auth(AuthKind::Object)) => Ok(()),
        other => Err(format!("{case}: {other:?}")),
    }
}

/// Test 5, opening: each kind seals and opens, an empty body too; and an
/// object is refused when opened as another kind, for another volume id,
/// another key id, another lineage or another volume key, with any bit
/// of its header flipped, with any byte of it flipped, or cut short.
pub(super) fn check_objects() -> Result<(), String> {
    let key = key();
    for kind in KINDS {
        for body in [&b""[..], b"a body", &[0xa5; 5000][..]] {
            let sealed = key
                .seal_object(kind, &NS, HEADER, body)
                .map_err(|e| e.to_string())?;
            ensure(sealed.len() == body.len() + OBJECT_OVERHEAD, || {
                format!("{kind:?}: {} bytes sealed", sealed.len())
            })?;
            let opened = key.open_object(kind, &NS, HEADER, &sealed);
            ensure(opened.as_deref() == Ok(body), || {
                format!("{kind:?}: opened {opened:?}")
            })?;
        }
    }
    let body = b"a refs body that names a volume".to_vec();
    let sealed = key
        .seal_object(ObjectKind::Refs, &NS, HEADER, &body)
        .map_err(|e| e.to_string())?;
    for kind in &KINDS[1..] {
        refused(
            &format!("refs opened as {kind:?}"),
            key.open_object(*kind, &NS, HEADER, &sealed),
        )?;
    }
    refused(
        "another volume id",
        key.open_object(ObjectKind::Refs, &OTHER_NS, HEADER, &sealed),
    )?;
    refused(
        "another key id",
        key_at(2).open_object(ObjectKind::Refs, &NS, HEADER, &sealed),
    )?;
    let other_lineage = LineageKey::new(
        VolumeKey::from_bytes(&VK),
        OTHER_NS,
        KeyId(1),
        Suite::One,
        FrameSize::K64,
    );
    refused(
        "another lineage",
        other_lineage.open_object(ObjectKind::Refs, &NS, HEADER, &sealed),
    )?;
    refused(
        "another volume key",
        other_vk().open_object(ObjectKind::Refs, &NS, HEADER, &sealed),
    )?;
    for bit in 0..HEADER.len() * 8 {
        let mut header = HEADER.to_vec();
        header[bit / 8] ^= 1 << (bit % 8);
        refused(
            &format!("header bit {bit} flipped"),
            key.open_object(ObjectKind::Refs, &NS, &header, &sealed),
        )?;
    }
    for at in 0..sealed.len() {
        let mut bad = sealed.clone();
        bad[at] ^= 0x80;
        refused(
            &format!("byte {at} flipped"),
            key.open_object(ObjectKind::Refs, &NS, HEADER, &bad),
        )?;
    }
    for len in 0..sealed.len() {
        refused(
            &format!("cut to {len} bytes"),
            key.open_object(ObjectKind::Refs, &NS, HEADER, &sealed[..len]),
        )?;
    }
    Ok(())
}

/// Test 5, the volume id is the reader's (§3.2): an object sealed for
/// volume X and put under volume Y is opened with Y's id and fails,
/// whatever volume id its body says.
pub(super) fn check_volume_is_the_readers() -> Result<(), String> {
    let key = key();
    let mut body = b"volume ".to_vec();
    body.extend_from_slice(&OTHER_NS);
    let sealed = key
        .seal_object(ObjectKind::CloneBase, &NS, HEADER, &body)
        .map_err(|e| e.to_string())?;
    refused(
        "sealed for X, opened as Y's",
        key.open_object(ObjectKind::CloneBase, &OTHER_NS, HEADER, &sealed),
    )
}

/// Test 5, two seals of one body (review K4): under the same kind,
/// volume and key id they differ in salt and in ciphertext (plant P22).
pub(super) fn check_two_seals() -> Result<(), String> {
    let key = key();
    let body = b"the same refs body, resealed at a renewal";
    let a = key
        .seal_object(ObjectKind::Refs, &NS, HEADER, body)
        .map_err(|e| e.to_string())?;
    let b = key
        .seal_object(ObjectKind::Refs, &NS, HEADER, body)
        .map_err(|e| e.to_string())?;
    ensure(a[..SALT_LEN] != b[..SALT_LEN], || {
        "two seals, one salt".into()
    })?;
    ensure(a[SALT_LEN..] != b[SALT_LEN..], || {
        "two seals, one ciphertext".into()
    })
}

/// Test 5 (the note's §9.1): seal and open; a refs body opened as a
/// manifest, under another volume id or key id, or with a flag bit set,
/// is refused; two seals of one body differ in salt and ciphertext; an
/// object sealed for volume X opened with Y's id fails.
#[test]
fn sealed_objects_open_only_as_what_they_were_sealed() {
    check_objects().expect("objects");
    check_volume_is_the_readers().expect("volume");
    check_two_seals().expect("two seals");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Garbage as a sealed object: an error, never a panic.
    #[test]
    fn garbage_objects_never_open(garbage in proptest::collection::vec(any::<u8>(), 0..300)) {
        let got = key().open_object(ObjectKind::Refs, &NS, HEADER, &garbage);
        prop_assert_eq!(got, Err(CryptError::Auth(AuthKind::Object)));
    }
}
