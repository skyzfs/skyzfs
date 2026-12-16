//! Tests 1, 2 and 3 of the note's §9.1: a segment's frames, the widened
//! ranged read, tampering, and equal plaintext.

use std::ops::Range;

use proptest::prelude::*;

use super::{
    ensure, key, key_at, other_vk, pattern, read, ReadError, F, NS, OTHER_NS, OTHER_SEG, SEG,
};
use crate::{AuthKind, CryptError, FrameSize, LineageKey, TAG_LEN};

/// The ranges a boundary test reads of a segment of `n` bytes: the
/// whole, its first and last byte, and the bytes around every frame
/// boundary (up to sixteen of them).
fn boundary_ranges(n: u64) -> Vec<Range<u64>> {
    if n == 0 {
        return Vec::new();
    }
    let mut ranges = vec![0..n, 0..1, n - 1..n];
    let frames = n.div_ceil(F);
    for k in (1..frames).take(16) {
        let at = k * F;
        ranges.push(at - 1..at + 1);
        ranges.push(at - 1..at);
        ranges.push(at..(at + 1).min(n));
        ranges.push(at - F..at);
    }
    ranges.push(n.saturating_sub(F + 3)..n);
    ranges
}

/// Test 1 for one length: the stored length is n + 16·⌈n/F⌉, the plain
/// length is read back from it, and every range in `ranges` reads back
/// exactly its plaintext.
fn check_round_trip(n: u64, seed: u64, ranges: &[Range<u64>]) -> Result<(), String> {
    let key = key();
    let plain = pattern(n, seed);
    let stored = key
        .seal_segment(&NS, &SEG, &plain)
        .map_err(|e| format!("seal of {n}: {e}"))?;
    let want = n + 16 * n.div_ceil(F);
    ensure(stored.len() as u64 == want, || {
        format!("{n} bytes stored in {}, not {want}", stored.len())
    })?;
    ensure(FrameSize::K64.stored_len(n) == want, || {
        format!("stored_len({n}) is not {want}")
    })?;
    ensure(FrameSize::K64.plain_len(want) == Some(n), || {
        format!("plain_len({want}) is not {n}")
    })?;
    for range in ranges {
        let got = read(&key, &NS, &SEG, &stored, range.clone())
            .map_err(|e| format!("{n} bytes, range {range:?}: {e:?}"))?;
        let at = range.start as usize..range.end as usize;
        ensure(got == plain[at], || {
            format!("{n} bytes, range {range:?}: other bytes")
        })?;
    }
    Ok(())
}

/// Test 1 at every boundary around multiples of F, up to 9 MiB: the
/// lengths k·F − 1, k·F and k·F + 1, and a full 8 MiB segment and a
/// 9 MiB one. A segment of a multiple of F is in it (plant P4).
pub(super) fn check_boundaries() -> Result<(), String> {
    let mut lengths = vec![0, 1, 2, 4096];
    for k in [1u64, 2, 3, 128, 144] {
        lengths.extend([k * F - 1, k * F, k * F + 1]);
    }
    for (seed, n) in (1u64..).zip(lengths) {
        check_round_trip(n, seed, &boundary_ranges(n))?;
    }
    Ok(())
}

/// Test 1 (the note's §9.1): seal, then the widened ranged open returns
/// exactly the plaintext, at every boundary around multiples of F.
#[test]
fn frames_round_trip_at_every_boundary() {
    check_boundaries().expect("round trip");
}

/// A length from 0 to 9 MiB, near a multiple of F one time in two.
fn length() -> impl Strategy<Value = u64> {
    prop_oneof![
        0..=9u64 * 1024 * 1024,
        (0..=144u64, -2i64..=2).prop_map(|(k, d)| (k * F).saturating_add_signed(d)),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Test 1, property: for random lengths and random ranges, the
    /// widened ranged open returns exactly the plaintext; the stored
    /// length is n + 16·⌈n/F⌉.
    #[test]
    fn frames_round_trip_for_random_lengths_and_ranges(
        n in length(),
        seed in any::<u64>(),
        cuts in proptest::collection::vec((any::<u64>(), any::<u64>()), 1..6),
    ) {
        let ranges: Vec<Range<u64>> = cuts
            .iter()
            .filter(|_| n > 0)
            .map(|&(a, b)| {
                let (a, b) = (a % n, b % n);
                a.min(b)..a.max(b) + 1
            })
            .collect();
        if let Err(e) = check_round_trip(n, seed, &ranges) {
            return Err(TestCaseError::fail(e));
        }
    }
}

/// [`FrameSize::widen`] by hand: the frames that hold a range and their
/// stored bytes, an empty range, and a range that cannot be read.
#[test]
fn widen_takes_whole_frames() {
    let f = FrameSize::K64;
    let s = F + 16;
    let w = f.widen(0..1).expect("widen");
    assert_eq!((w.frames, w.stored), (0..1, 0..s));
    let w = f.widen(F - 1..F + 1).expect("widen");
    assert_eq!((w.frames, w.stored), (0..2, 0..2 * s));
    let w = f.widen(F..2 * F).expect("widen");
    assert_eq!((w.frames, w.stored), (1..2, s..2 * s));
    let w = f.widen(3 * F + 5..3 * F + 5).expect("widen");
    assert_eq!((w.frames, w.stored), (3..3, 3 * s..3 * s));
    #[allow(clippy::reversed_empty_ranges)]
    let inverted = 5..3;
    assert_eq!(
        f.widen(inverted.clone()),
        Err(CryptError::BadRange(inverted))
    );
    assert!(matches!(
        f.widen(u64::MAX - 1..u64::MAX),
        Err(CryptError::BadRange(_))
    ));
    assert_eq!(f.plain_len(s + 16), None, "a last frame of a tag alone");
    assert_eq!(f.plain_len(s + 17), Some(F + 1));
    assert_eq!(FrameSize::from_bytes(65536), Some(FrameSize::K64));
    for other in [0, 4096, 65535, 65537, 131072, u32::MAX] {
        assert_eq!(FrameSize::from_bytes(other), None, "F = {other}");
    }
}

/// Every result of a read of `range` of a tampered segment must be an
/// error; which kind is `allowed`.
fn refused(
    case: &str,
    got: Result<Vec<u8>, ReadError>,
    allowed: impl Fn(&ReadError) -> bool,
) -> Result<(), String> {
    match got {
        Ok(_) => Err(format!("{case}: read bytes")),
        Err(e) if allowed(&e) => Ok(()),
        Err(e) => Err(format!("{case}: {e:?}")),
    }
}

fn is_auth(e: &ReadError) -> bool {
    *e == ReadError::Crypt(CryptError::Auth(AuthKind::Frame))
}

/// A segment of three frames, the last short, and its plaintext.
fn three_frames() -> (LineageKey, Vec<u8>, Vec<u8>) {
    let key = key();
    let plain = pattern(2 * F + 1000, 7);
    let stored = key.seal_segment(&NS, &SEG, &plain).expect("seal");
    (key, plain, stored)
}

/// Test 2, one byte flipped: anywhere in a frame's ciphertext or tag,
/// a read of that frame fails its tag; a read of another frame reads
/// its own bytes.
pub(super) fn check_flips() -> Result<(), String> {
    let (key, plain, stored) = three_frames();
    let s = (F + 16) as usize;
    let n = plain.len() as u64;
    let mut at: Vec<usize> = Vec::new();
    for frame in 0..3 {
        let start = frame * s;
        let end = (start + s).min(stored.len());
        at.extend([start, start + 1, (start + end) / 2, end - TAG_LEN - 1]);
        at.extend(end - TAG_LEN..end);
    }
    let mut x = 0x2545_f491_u64;
    for _ in 0..64 {
        x = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        at.push((x >> 33) as usize % stored.len());
    }
    for i in at {
        let mut bad = stored.clone();
        bad[i] ^= 0x01;
        let frame = (i / s) as u64;
        let mine = frame * F..((frame + 1) * F).min(n);
        let case = format!("byte {i} flipped");
        refused(&case, read(&key, &NS, &SEG, &bad, 0..n), is_auth)?;
        refused(&case, read(&key, &NS, &SEG, &bad, mine.clone()), is_auth)?;
        let other = if frame == 0 { F..F + 10 } else { 0..10 };
        let got = read(&key, &NS, &SEG, &bad, other.clone())
            .map_err(|e| format!("{case}: frame {other:?} untouched: {e:?}"))?;
        ensure(
            got == plain[other.start as usize..other.end as usize],
            || format!("{case}: other bytes in {other:?}"),
        )?;
    }
    Ok(())
}

/// Test 2, frames swapped: frames 0 and 1, both full, change places;
/// every read of either fails (plant P2).
pub(super) fn check_swap() -> Result<(), String> {
    let (key, _, stored) = three_frames();
    let s = (F + 16) as usize;
    let mut bad = stored.clone();
    bad[..s].copy_from_slice(&stored[s..2 * s]);
    bad[s..2 * s].copy_from_slice(&stored[..s]);
    for range in [0..F, F..2 * F, 0..2 * F, 10..20] {
        refused(
            &format!("frames 0 and 1 swapped, read {range:?}"),
            read(&key, &NS, &SEG, &bad, range),
            is_auth,
        )?;
    }
    Ok(())
}

/// Test 2, a frame moved: frame 1 of a segment with the same plaintext
/// sealed under another segment id, another namespace, another key id
/// (plant P20: the key id case must fail, not succeed on a retry) or
/// another volume key put in its place; and each whole segment read
/// under the context it was not sealed in.
pub(super) fn check_moved() -> Result<(), String> {
    let (key, plain, stored) = three_frames();
    let s = (F + 16) as usize;
    let n = plain.len() as u64;
    let others: [(&str, LineageKey, [u8; 16], [u8; 16]); 4] = [
        ("another segment", super::key(), NS, OTHER_SEG),
        ("another namespace", super::key(), OTHER_NS, SEG),
        ("another key id", key_at(2), NS, SEG),
        ("another volume key", other_vk(), NS, SEG),
    ];
    for (case, other, ns, seg) in others {
        let theirs = other
            .seal_segment(&ns, &seg, &plain)
            .map_err(|e| e.to_string())?;
        let mut bad = stored.clone();
        bad[s..2 * s].copy_from_slice(&theirs[s..2 * s]);
        refused(case, read(&key, &NS, &SEG, &bad, F..F + 1), is_auth)?;
        refused(case, read(&key, &NS, &SEG, &bad, 0..n), is_auth)?;
        refused(
            &format!("{case}, whole"),
            read(&key, &NS, &SEG, &theirs, 0..n),
            is_auth,
        )?;
    }
    Ok(())
}

/// Test 2, truncation: at a frame boundary and inside a frame (in its
/// ciphertext, in its tag, leaving a tag alone or less). A read that
/// needs what was cut is an error (the store's, a short read, a frame
/// that is too short or fails its tag); a read of what is left reads its
/// own bytes. Never other bytes.
pub(super) fn check_truncation() -> Result<(), String> {
    let (key, plain, stored) = three_frames();
    let s = (F + 16) as usize;
    let n = plain.len() as u64;
    let cuts = [
        s,
        2 * s,
        s + 1,
        s + 16,
        s + 17,
        s + 100,
        2 * s - 1,
        2 * s - 16,
        2 * s - 17,
        stored.len() - 1,
        stored.len() - 16,
        stored.len() - 17,
        1,
        16,
        17,
    ];
    for cut in cuts {
        let bad = &stored[..cut];
        let whole = cut / s;
        let kept = whole as u64 * F;
        for range in [
            0..n,
            kept..kept + 1,
            kept.saturating_sub(5)..kept + 5,
            n - 1..n,
        ] {
            let case = format!("cut at {cut}, read {range:?}");
            match read(&key, &NS, &SEG, bad, range.clone()) {
                Ok(got) => {
                    ensure(range.end <= kept, || format!("{case}: read past the cut"))?;
                    ensure(
                        got == plain[range.start as usize..range.end as usize],
                        || format!("{case}: other bytes"),
                    )?;
                }
                Err(_) => ensure(range.end > kept, || format!("{case}: refused what is left"))?,
            }
        }
    }
    Ok(())
}

/// Test 2 (the note's §9.1): one byte flipped anywhere, two frames
/// swapped, a frame moved to another segment, namespace, key id or
/// volume key, a segment truncated at and inside a frame boundary: each
/// read is an authentication error or a short read, never other bytes.
#[test]
fn a_tampered_segment_never_reads_as_other_bytes() {
    check_flips().expect("flips");
    check_swap().expect("swap");
    check_moved().expect("moved");
    check_truncation().expect("truncation");
}

/// More bytes than the frames asked are refused; so are a last frame of
/// 16 bytes or fewer and an empty answer to a non-empty range.
#[test]
fn frames_that_are_not_as_asked_are_refused() {
    let (key, _, stored) = three_frames();
    let s = (F + 16) as usize;
    let too_many = key.open_segment_range(&NS, &SEG, 0..10, &stored[..s + 1]);
    assert!(
        matches!(too_many, Err(CryptError::Frames(_))),
        "{too_many:?}"
    );
    for len in 1..=16 {
        let short = key.open_segment_range(&NS, &SEG, F..F + 1, &stored[s..s + len]);
        assert!(
            matches!(short, Err(CryptError::Frames(_))),
            "{len}: {short:?}"
        );
    }
    let none = key.open_segment_range(&NS, &SEG, 0..1, &[]);
    assert!(matches!(none, Err(CryptError::Short { .. })), "{none:?}");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Garbage as a segment's bytes, for any range: an error, never a
    /// panic and never bytes.
    #[test]
    fn garbage_frames_never_open(
        garbage in proptest::collection::vec(any::<u8>(), 0..3000),
        start in 0u64..200_000,
        len in 1u64..200_000,
    ) {
        let key = key();
        let got = key.open_segment_range(&NS, &SEG, start..start + len, &garbage);
        prop_assert!(got.is_err(), "{} bytes of garbage opened", garbage.len());
    }

    /// A real segment cut anywhere and read anywhere: the right bytes or
    /// an error, never a panic and never other bytes.
    #[test]
    fn a_segment_cut_anywhere_reads_its_bytes_or_nothing(
        n in 1u64..(3 * F),
        cut in any::<prop::sample::Index>(),
        start in any::<prop::sample::Index>(),
        len in 1u64..(2 * F),
    ) {
        let key = key();
        let plain = pattern(n, n);
        let stored = key.seal_segment(&NS, &SEG, &plain).expect("seal");
        let cut = cut.index(stored.len() + 1);
        let start = start.index(n as usize) as u64;
        let range = start..(start + len).min(n);
        if let Ok(got) = read(&key, &NS, &SEG, &stored[..cut], range.clone()) {
            prop_assert_eq!(got, plain[range.start as usize..range.end as usize].to_vec());
        }
    }
}

/// The ciphertext of each frame of `stored`, tags left out.
fn bodies(stored: &[u8]) -> Vec<&[u8]> {
    stored
        .chunks((F + 16) as usize)
        .map(|c| &c[..c.len() - TAG_LEN])
        .collect()
}

/// Test 3, within a segment: two frames with equal plaintext have
/// different ciphertext (plant P1).
pub(super) fn check_frames_differ() -> Result<(), String> {
    let key = key();
    let mut plain = pattern(F, 3);
    plain.extend_from_within(..);
    let stored = key
        .seal_segment(&NS, &SEG, &plain)
        .map_err(|e| e.to_string())?;
    let b = bodies(&stored);
    ensure(b[0] != b[1], || {
        "two frames of equal plaintext: equal ciphertext".into()
    })
}

/// Test 3, across segments: two segments with equal plaintext have
/// different ciphertext.
pub(super) fn check_segments_differ() -> Result<(), String> {
    let key = key();
    let plain = pattern(F + 5, 4);
    let a = key
        .seal_segment(&NS, &SEG, &plain)
        .map_err(|e| e.to_string())?;
    let b = key
        .seal_segment(&NS, &OTHER_SEG, &plain)
        .map_err(|e| e.to_string())?;
    ensure(bodies(&a) != bodies(&b), || {
        "two segments of equal plaintext: equal ciphertext".into()
    })
}

/// Test 3, across namespaces (review K4): the same segment id with the
/// same plaintext in two namespaces (a base and its clone, one lineage
/// key) gives different ciphertext bodies, tags aside (plant P3: the
/// associated data alone would change only the tags).
pub(super) fn check_namespaces_differ() -> Result<(), String> {
    let key = key();
    let plain = pattern(F + 5, 5);
    let a = key
        .seal_segment(&NS, &SEG, &plain)
        .map_err(|e| e.to_string())?;
    let b = key
        .seal_segment(&OTHER_NS, &SEG, &plain)
        .map_err(|e| e.to_string())?;
    for (x, y) in bodies(&a).into_iter().zip(bodies(&b)) {
        ensure(x != y, || {
            "one segment id and plaintext in two namespaces: equal bodies".into()
        })?;
    }
    Ok(())
}

/// Test 3 (the note's §9.1): equal plaintext never gives equal
/// ciphertext, within a segment, across segments, or across namespaces.
/// And a segment sealed again gives the same bytes (§3.3: a PUT made
/// again sends what the first sent).
#[test]
fn equal_plaintext_gives_different_ciphertext() {
    check_frames_differ().expect("frames");
    check_segments_differ().expect("segments");
    check_namespaces_differ().expect("namespaces");
    let key = key();
    let plain = pattern(3 * F, 6);
    assert_eq!(
        key.seal_segment(&NS, &SEG, &plain).expect("seal"),
        key.seal_segment(&NS, &SEG, &plain).expect("seal"),
        "sealing is deterministic"
    );
}
