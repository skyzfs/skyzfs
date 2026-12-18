//! The note's tests 1, 2, 3, 5 and 6 (§9.1), known-answer and
//! cross-implementation vectors, and the plants of those tests (§9.2).
//!
//! Each test's property is a `check_*` function that says what failed;
//! the tests call it with no plant set and `plants` calls it with one,
//! where it must fail.

use std::cell::Cell;
use std::ops::Range;

use crate::keys::KEY_LEN;
use crate::{
    CryptError, FrameSize, Kdf, KeyId, LineageKey, Passphrase, SegmentId, SlotParams, Suite,
    VolumeId, VolumeKey, KDF_OUT_LEN, SALT_LEN,
};

mod accept;
mod frames;
mod kat;
mod objects;
mod plants;
mod secret;
mod slots;

/// F, in bytes.
const F: u64 = 64 * 1024;
const VK: [u8; 32] = {
    let mut b = [0u8; 32];
    let mut i = 0;
    while i < 32 {
        b[i] = i as u8;
        i += 1;
    }
    b
};

/// Sixteen bytes counting up from `from`.
const fn id(from: u8) -> [u8; 16] {
    let mut b = [0u8; 16];
    let mut i = 0;
    while i < 16 {
        b[i] = from + i as u8;
        i += 1;
    }
    b
}

const LINEAGE: VolumeId = id(0x40);
const NS: VolumeId = id(0x60);
const OTHER_NS: VolumeId = id(0x70);
const SEG: SegmentId = id(0x80);
const OTHER_SEG: SegmentId = id(0x90);

/// The test volume key with its context, at `key_id`.
fn key_at(key_id: u32) -> LineageKey {
    LineageKey::new(
        VolumeKey::from_bytes(&VK),
        LINEAGE,
        KeyId(key_id),
        Suite::One,
        FrameSize::K64,
    )
}

/// The test volume key with its context, key id 1.
fn key() -> LineageKey {
    key_at(1)
}

/// Another volume key of the same lineage and key id.
fn other_vk() -> LineageKey {
    LineageKey::new(
        VolumeKey::from_bytes(&[0x5a; KEY_LEN]),
        LINEAGE,
        KeyId(1),
        Suite::One,
        FrameSize::K64,
    )
}

/// `n` bytes of a pattern that starts from `seed`, with no period of F.
fn pattern(n: u64, seed: u64) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

/// Why a read failed: the store refused its range, or the crate.
#[derive(Debug, PartialEq, Eq)]
enum ReadError {
    /// The store's `BadRange`: a non-empty range that starts at or past
    /// the object's end.
    BadRange,
    /// The crate's error.
    Crypt(CryptError),
}

/// What the store returns for a ranged GET of `stored`, by the contract
/// of the note's §3.4: the bytes to the end where the range ends past
/// it; `None`, its `BadRange`, where a non-empty range starts at or past
/// it.
fn store_get(stored: &[u8], range: Range<u64>) -> Option<&[u8]> {
    if range.start == range.end {
        return Some(&[]);
    }
    let len = stored.len() as u64;
    if range.start >= len {
        return None;
    }
    Some(&stored[range.start as usize..range.end.min(len) as usize])
}

/// A read of `plain` from a segment stored as `stored`, as the engine
/// makes it: widened to frames, one GET, opened.
fn read(
    key: &LineageKey,
    ns: &VolumeId,
    seg: &SegmentId,
    stored: &[u8],
    plain: Range<u64>,
) -> Result<Vec<u8>, ReadError> {
    let widened = key.frame().widen(plain.clone()).map_err(ReadError::Crypt)?;
    let got = store_get(stored, widened.stored).ok_or(ReadError::BadRange)?;
    key.open_segment_range(ns, seg, plain, got)
        .map_err(ReadError::Crypt)
}

/// A stand-in KDF that counts its runs: SHA-512 of the passphrase, the
/// salt and the parameters (m, t, p, four bytes big-endian each). The
/// Python vectors of `kat` compute it the same way.
#[derive(Default)]
struct Counting {
    runs: Cell<u32>,
}

impl Kdf for Counting {
    fn derive(
        &self,
        passphrase: &Passphrase,
        salt: &[u8; SALT_LEN],
        params: SlotParams,
        out: &mut [u8; KDF_OUT_LEN],
    ) -> Result<(), CryptError> {
        self.runs.set(self.runs.get() + 1);
        let mut ctx = ring::digest::Context::new(&ring::digest::SHA512);
        ctx.update(passphrase.as_bytes());
        ctx.update(salt);
        ctx.update(&params.m_kib.to_be_bytes());
        ctx.update(&params.t.to_be_bytes());
        ctx.update(&params.p.to_be_bytes());
        out.copy_from_slice(ctx.finish().as_ref());
        Ok(())
    }
}

/// `Ok` where `cond`, else `Err(why)`.
fn ensure(cond: bool, why: impl FnOnce() -> String) -> Result<(), String> {
    if cond {
        Ok(())
    } else {
        Err(why())
    }
}
