//! Known answers: the standards' vectors for each primitive as this
//! crate calls it, and vectors of this crate's own layouts computed by an
//! independent implementation of the note's §3.1 to §3.3 (Python's
//! `cryptography` 50: HKDF, AES-GCM, HMAC and Argon2id), so that the
//! bytes are pinned by something other than the crate itself.

use super::{key, Counting, LINEAGE, NS, SEG, VK};
use crate::keys::{aead_key, hkdf_sha256, nonce};
use crate::{
    open_slot, Argon2id, Kdf, KeyId, ObjectKind, Passphrase, Slot, SlotParams, SlotPosition,
};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
        .collect()
}

/// RFC 5869, test case 1, through the crate's HKDF.
#[test]
fn hkdf_sha256_is_rfc_5869() {
    let salt: Vec<u8> = (0..13).collect();
    let info: Vec<u8> = (0xf0..0xfa).collect();
    let mut okm = [0u8; 42];
    hkdf_sha256(&salt, &[0x0b; 22], &[&info[..4], &info[4..]], &mut okm).expect("hkdf");
    assert_eq!(
        hex(&okm),
        "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865"
    );
}

/// RFC 4231, test case 2: the HMAC-SHA256 the superblock's MAC and the
/// KCV use.
#[test]
fn hmac_sha256_is_rfc_4231() {
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, b"Jefe");
    let tag = ring::hmac::sign(&key, b"what do ya want for nothing?");
    assert_eq!(
        hex(tag.as_ref()),
        "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
    );
}

/// The GCM specification's test case 16 (AES-256, 96-bit IV, associated
/// data), through the crate's key: ciphertext and tag.
#[test]
fn aes_256_gcm_is_the_gcm_specifications_case_16() {
    let key: [u8; 32] = unhex(&"feffe9928665731c6d6a8f9467308308".repeat(2))
        .try_into()
        .expect("32");
    let key = aead_key(&key).expect("key");
    let mut data = unhex(
        "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a721c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39",
    );
    let aad = unhex("feedfacedeadbeeffeedfacedeadbeefabaddad2");
    let iv: [u8; 12] = unhex("cafebabefacedbaddecaf888").try_into().expect("12");
    let tag = key
        .seal_in_place_separate_tag(
            ring::aead::Nonce::assume_unique_for_key(iv),
            ring::aead::Aad::from(&aad[..]),
            &mut data,
        )
        .expect("seal");
    data.extend_from_slice(tag.as_ref());
    assert_eq!(
        hex(&data),
        "522dc1f099567d07f47f37a32a84427d643a8cdcbfe5c0c97598a2bd2555d1aa8cb08e48590dbb3da7b08b1056828838c5f61e6393ba7a0abcc9f66276fc6ece0f4e1768cddf8853bb2d551b"
    );
    // The crate's nonce for an index is that index, big-endian, in the
    // last eight bytes.
    assert_eq!(
        nonce(0x0102).as_ref(),
        &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2]
    );
}

/// RFC 9106, §5.3: Argon2id version 0x13 of the `argon2` crate, with the
/// secret and associated data the crate's own KDF does not use.
#[test]
fn argon2id_is_rfc_9106() {
    // The associated data goes in through the parameters' `data`.
    let data = argon2::AssociatedData::new(&[4; 12]).expect("ad");
    let params = argon2::ParamsBuilder::new()
        .m_cost(32)
        .t_cost(3)
        .p_cost(4)
        .output_len(32)
        .data(data)
        .build()
        .expect("params");
    let argon = argon2::Argon2::new_with_secret(
        &[3; 8],
        argon2::Algorithm::Argon2id,
        argon2::Version::V0x13,
        params,
    )
    .expect("secret");
    let mut out = [0u8; 32];
    let mut blocks = vec![argon2::Block::default(); 32];
    argon
        .hash_password_into_with_memory(&[1; 32], &[2; 16], &mut out, &mut blocks)
        .expect("argon2id");
    assert_eq!(
        hex(&out),
        "0d640df58d78766c08c037a34a8b53c9d01ef0452d75b65eb52520e96b01e659"
    );
}

/// The crate's Argon2id at the floor (64 MiB, 3 passes, 4 lanes, 64
/// bytes out), against Python's.
#[test]
fn the_crates_argon2id_is_an_independent_implementations() {
    let salt: [u8; 32] = core::array::from_fn(|i| 0x20 + i as u8);
    let mut out = [0u8; 64];
    Argon2id
        .derive(
            &Passphrase::new(b"correct horse battery staple".to_vec()),
            &salt,
            SlotParams::GENERATED,
            &mut out,
        )
        .expect("argon2id");
    assert_eq!(
        hex(&out),
        "2d9d5cd783a7861b78b2180cae5dd4ae2a7973a83e83907cd114af66117bd22710013c0d400da2da3d2e6766b48485e210284e00f9fd97b05a7a90a651d3a877"
    );
}

/// The KCV and the superblock's MAC, against Python's.
#[test]
fn kcv_and_superblock_mac_are_an_independent_implementations() {
    let key = key();
    assert_eq!(
        hex(&key.kcv().expect("kcv")),
        "6d3537724ae62af7883688ee81d0d627"
    );
    assert_eq!(
        hex(&key
            .superblock_mac(&NS, b"a stand-in superblock")
            .expect("mac")),
        "3400ca3d9d398fd69e92aed045fc24c5a2a13ad76a559772a82ee6f60fff4b9a"
    );
}

/// A segment's frames, against Python's: five bytes in full, and two
/// frames (64 KiB and 100 bytes) by their SHA-256.
#[test]
fn frames_are_an_independent_implementations() {
    let key = key();
    assert_eq!(
        hex(&key.seal_segment(&NS, &SEG, b"hello").expect("seal")),
        "fb585d0fb0e73c455adf9cef345c56d90c1652ba34"
    );
    let plain: Vec<u8> = (0..65536u64 + 100)
        .map(|i| ((i * 7 + 3) % 251) as u8)
        .collect();
    let stored = key.seal_segment(&NS, &SEG, &plain).expect("seal");
    assert_eq!(stored.len(), 65668);
    assert_eq!(
        hex(ring::digest::digest(&ring::digest::SHA256, &stored).as_ref()),
        "c4d041b99492906f4264bea4262924d3f9d386c77e25c960bf9c78c9c7b8a73a"
    );
}

/// A sealed refs object with a known salt, against Python's.
#[test]
fn a_sealed_object_is_an_independent_implementations() {
    let key = key();
    let salt: [u8; 32] = core::array::from_fn(|i| 0xc0 + i as u8);
    let sealed = key
        .seal_object_with_salt(
            ObjectKind::Refs,
            &NS,
            // A stand-in header, not SREF v2's real one (`SREF` 02 00 00 00).
            b"SREF\x00\x02\x00\x00",
            b"refs body",
            &salt,
        )
        .expect("seal");
    assert_eq!(
        hex(&sealed),
        "c0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe7f7e9c79821b84609b52e5b8f71a55b741edba14398fd5bf2"
    );
    assert_eq!(
        key.open_object(ObjectKind::Refs, &NS, b"SREF\x00\x02\x00\x00", &sealed)
            .expect("open"),
        b"refs body"
    );
}

/// A slot wrapped by Python under the stand-in KDF (SHA-512 of the
/// passphrase, salt and parameters) at position 1 opens to the volume
/// key here: the check and the wrap's associated data are laid out as
/// the note says.
#[test]
fn a_slot_is_an_independent_implementations() {
    let slot = Slot {
        kind: 1,
        params: SlotParams::GENERATED,
        salt: core::array::from_fn(|i| 0x20 + i as u8),
        check: unhex("07ae358189eaa627425b7552263191223830f8c36e33bd393b6121d85f925f1e")
            .try_into()
            .expect("32"),
        wrapped: unhex("1c427ee7d98909beb0db13797442a898e4d87305499bb67bd5d756e5354cc0e431f01a4eb2e1831f3ba8552f13f0d0ec")
            .try_into()
            .expect("48"),
    };
    let kdf = Counting::default();
    let pass = Passphrase::new(b"correct horse battery staple".to_vec());
    let at = SlotPosition::new(1).expect("1");
    let vk = open_slot(&kdf, &pass, &slot, &LINEAGE, KeyId(1), at).expect("opens");
    assert_eq!(vk.expose(), &VK);
    let at0 = SlotPosition::new(0).expect("0");
    assert!(
        open_slot(&kdf, &pass, &slot, &LINEAGE, KeyId(1), at0).is_err(),
        "the position is in the wrap"
    );
}
