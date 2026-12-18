//! `accept-refs`' proof of the key (M4.5f step f4, the daemon plan's
//! §1.11.7, decision Q8 (b)): a MAC under K_acc = HKDF(VK,
//! `"skyzfs/accept-refs/v1"`) over the label, the volume id, the
//! daemon's challenge, the version's `seq` and its body's digest. The
//! same fields give the same MAC; any other field, or another key, gives
//! another; the check takes the right one and refuses every other,
//! including one of another length.

use super::*;
use crate::{ACCEPT_REFS_CHALLENGE_LEN, ACCEPT_REFS_KEY_INFO, ACCEPT_REFS_MESSAGE};

const VOL: VolumeId = id(0x20);
const CHALLENGE: [u8; ACCEPT_REFS_CHALLENGE_LEN] = [0x5a; ACCEPT_REFS_CHALLENGE_LEN];
const DIGEST: [u8; 32] = [0x33; 32];

/// The proof's MAC and its check, as the module docs say.
fn check_the_proof_of_the_key() -> Result<(), String> {
    let key = key_at(1);
    let mac = key
        .accept_refs_mac(&VOL, &CHALLENGE, 7, &DIGEST)
        .map_err(|e| e.to_string())?;
    if mac == [0u8; 32] {
        return Err("the MAC is all zeros".into());
    }
    let again = key
        .accept_refs_mac(&VOL, &CHALLENGE, 7, &DIGEST)
        .map_err(|e| e.to_string())?;
    if again != mac {
        return Err("the same fields gave another MAC".into());
    }
    let is = |k: &LineageKey, vol: &VolumeId, c: &[u8; 32], seq: u64, d: &[u8; 32], m: &[u8]| {
        k.accept_refs_mac_is(vol, c, seq, d, m)
            .map_err(|e| e.to_string())
    };
    if !is(&key, &VOL, &CHALLENGE, 7, &DIGEST, &mac)? {
        return Err("the right MAC was refused".into());
    }
    let mut other_challenge = CHALLENGE;
    other_challenge[31] ^= 1;
    let mut other_digest = DIGEST;
    other_digest[0] ^= 1;
    let other_key = LineageKey::new(
        VolumeKey::from_bytes(&[0x77; 32]),
        LINEAGE,
        KeyId(1),
        Suite::One,
        FrameSize::K64,
    );
    let cases: [(&str, bool); 6] = [
        (
            "another volume",
            is(&key, &id(0x21), &CHALLENGE, 7, &DIGEST, &mac)?,
        ),
        (
            "another challenge",
            is(&key, &VOL, &other_challenge, 7, &DIGEST, &mac)?,
        ),
        ("another seq", is(&key, &VOL, &CHALLENGE, 8, &DIGEST, &mac)?),
        (
            "another digest",
            is(&key, &VOL, &CHALLENGE, 7, &other_digest, &mac)?,
        ),
        (
            "another key's check",
            is(&other_key, &VOL, &CHALLENGE, 7, &DIGEST, &mac)?,
        ),
        (
            "a MAC cut short",
            is(&key, &VOL, &CHALLENGE, 7, &DIGEST, &mac[..31])?,
        ),
    ];
    for (case, taken) in cases {
        if taken {
            return Err(format!("{case}: the MAC was taken"));
        }
    }
    let other = other_key
        .accept_refs_mac(&VOL, &CHALLENGE, 7, &DIGEST)
        .map_err(|e| e.to_string())?;
    if other == mac {
        return Err("another key gave the same MAC".into());
    }
    Ok(())
}

/// The MAC as the plan writes it, made here with `ring` alone: the key
/// from the lineage key's HKDF with the named info, the message the
/// named label and the fields.
fn check_the_labels() -> Result<(), String> {
    if ACCEPT_REFS_KEY_INFO != b"skyzfs/accept-refs/v1"
        || ACCEPT_REFS_MESSAGE != b"skyzfs/accept-refs/v1"
    {
        return Err("the labels are not the plan's".into());
    }
    let key = key_at(3);
    let k_acc = key
        .derive(&[ACCEPT_REFS_KEY_INFO])
        .map_err(|e| e.to_string())?;
    let mut message = ACCEPT_REFS_MESSAGE.to_vec();
    message.extend_from_slice(&VOL);
    message.extend_from_slice(&CHALLENGE);
    message.extend_from_slice(&9u64.to_be_bytes());
    message.extend_from_slice(&DIGEST);
    let want = ring::hmac::sign(
        &ring::hmac::Key::new(ring::hmac::HMAC_SHA256, k_acc.as_ref()),
        &message,
    );
    let got = key
        .accept_refs_mac(&VOL, &CHALLENGE, 9, &DIGEST)
        .map_err(|e| e.to_string())?;
    if got.as_slice() != want.as_ref() {
        return Err("the MAC is not HMAC-SHA256(K_acc, label ‖ fields)".into());
    }
    Ok(())
}

#[test]
fn accept_refs_proves_the_key() {
    check_the_proof_of_the_key().expect("the proof");
    check_the_labels().expect("the labels");
}
