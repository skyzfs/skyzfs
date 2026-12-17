//! SSUP v3, the encrypted superblock (the formats plan's §1.2, step d4):
//! F-T2, F-T3 and F-T4 for SSUP v3, F-T6, F-T7, F-T8's superblock half
//! and F-T14. F-T1's SSUP half is in `kat`, F-T5's SSUP rows in
//! `sealed::check_version_matrix`, F-T15 in the module's doc-tests. Each
//! property the plants must break is a `check_*` function that says what
//! failed; its test calls it with no plant set and `plants` calls it with
//! one, where it must fail.
//!
//! The offsets below are the plan's table, written here from the plan
//! and not from the code. The key and the ids are the crates' test
//! constants: VK 00..1f, lineage 40..4f, volume 60..6f, another volume
//! 70..7f.

use std::cell::Cell;

use proptest::prelude::*;
use skyzfs_crypt::{
    make_passphrase_slot, AuthKind, CryptError, Expectation, Kdf, KeyId, LineageKey, Passphrase,
    Slot, SlotChoice, SlotParams, SlotPosition, KDF_OUT_LEN, SALT_LEN, SLOT_POSITIONS,
};

use super::sealed::{expect, id, key, other, volume};
use crate::*;

// The plan's §1.2: offsets of the fixed fields, the positions and the MAC.
pub(super) const VOL: usize = 8;
const SIZE: usize = 24;
const FORMAT_MAJOR: usize = 32;
const CREATED: usize = 34;
const SHARD: usize = 42;
const SUITE: usize = 50;
const F: usize = 51;
const LINEAGE: usize = 55;
const KEY_ID: usize = 71;
const KCV: usize = 75;
const GENERATION: usize = 91;
const POSITIONS: usize = 99;
const POSITION: usize = 125;
pub(super) const MAC: usize = 1099;
const LEN: usize = 1131;

const OPERATOR: &[u8] = b"the operator's passphrase";
const RECOVERY: &[u8] = b"the recovery passphrase";
const NEW: &[u8] = b"a new passphrase";

/// A stand-in KDF that counts its runs: SHA-512 of the passphrase, the
/// salt and the parameters (m, t, p, four bytes big-endian each), as
/// `skyzfs-crypt`'s tests have it and the generator of the KAT computes
/// it.
#[derive(Default)]
pub(super) struct Counting {
    pub(super) runs: Cell<u32>,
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

/// A KDF that cannot run: its memory could not be had.
struct NoMemory;

impl Kdf for NoMemory {
    fn derive(
        &self,
        _: &Passphrase,
        _: &[u8; SALT_LEN],
        _: SlotParams,
        _: &mut [u8; KDF_OUT_LEN],
    ) -> Result<(), CryptError> {
        Err(CryptError::Kdf("no memory".into()))
    }
}

pub(super) fn pass(bytes: &[u8]) -> Passphrase {
    Passphrase::new(bytes.to_vec())
}

pub(super) fn at(n: u8) -> SlotPosition {
    SlotPosition::new(n).expect("a position")
}

/// The plain fields of the test's superblock of `vol` (the KAT's too).
pub(super) fn plain(vol: VolumeId) -> Superblock {
    Superblock {
        vol_id: vol,
        size: 1 << 40,
        format_major: 1,
        created_at_ms: 1_753_000_000_000,
        shard_bytes: 64 << 20,
    }
}

/// A passphrase slot of the test key at position `n`.
fn slot(p: &[u8], n: u8, params: SlotParams) -> Result<Slot, String> {
    make_passphrase_slot(&Counting::default(), &pass(p), &key(), at(n), params)
        .map_err(|e| format!("a slot at {n}: {e}"))
}

/// What `create` writes, at `generation`: the operator's slot at 0, the
/// recovery slot at 1, for the test volume.
pub(super) fn created_at(generation: u64) -> Result<Vec<u8>, String> {
    let mut slots: [Option<Slot>; SLOT_POSITIONS] = Default::default();
    slots[0] = Some(slot(OPERATOR, 0, SlotParams::DEFAULT)?);
    slots[1] = Some(slot(RECOVERY, 1, SlotParams::GENERATED)?);
    NewSuperblock {
        plain: plain(volume()),
        generation,
        slots,
    }
    .encode(&key(), volume())
    .map_err(|e| format!("encode: {e}"))
}

/// [`created_at`] generation 1, as `create` writes it.
pub(super) fn created() -> Result<Vec<u8>, String> {
    created_at(1)
}

/// What node A's `remote` pins for the test key.
fn expectation() -> Expectation {
    Expectation {
        lineage: id(0x40),
        key_id: KeyId(1),
        kcv: key().kcv().expect("kcv"),
    }
}

/// `bytes` parsed and verified with the test key as `vol` (step 8).
fn verified(bytes: &[u8], vol: VolumeId) -> Result<VerifiedSuperblock, FormatError> {
    UnverifiedSuperblock::parse(bytes)?.verify(&key(), vol, Some(&expectation()))
}

/// `bytes` parsed and unlocked with `p` as `vol`, by `kdf`.
fn unlocked(
    kdf: &dyn Kdf,
    bytes: &[u8],
    p: &[u8],
    vol: VolumeId,
    choice: SlotChoice,
) -> Result<(VerifiedSuperblock, LineageKey), FormatError> {
    UnverifiedSuperblock::parse(bytes)?.unlock(kdf, &pass(p), vol, choice, Some(&expectation()))
}

/// `bytes` with its MAC made again for `vol` by the key's holder: what
/// only a writer who has the volume key can make.
pub(super) fn remac(bytes: &mut [u8], vol: VolumeId) {
    let mac = key()
        .superblock_mac(&crypt_id(vol), &bytes[..MAC])
        .expect("mac");
    bytes[MAC..].copy_from_slice(&mac);
}

/// Position `k`'s 125 bytes.
fn position(bytes: &[u8], k: usize) -> &[u8] {
    &bytes[POSITIONS + POSITION * k..POSITIONS + POSITION * (k + 1)]
}

/// A slot's 125 bytes as a position holds it (the plan's §1.2).
pub(super) fn slot_bytes(s: &Slot) -> Vec<u8> {
    let mut out = vec![s.kind];
    out.extend_from_slice(&s.params.m_kib.to_be_bytes());
    out.extend_from_slice(&s.params.t.to_be_bytes());
    out.extend_from_slice(&s.params.p.to_be_bytes());
    out.extend_from_slice(&s.salt);
    out.extend_from_slice(&s.check);
    out.extend_from_slice(&s.wrapped);
    out
}

/// The plain fields' 42 bytes at offsets 8 to 50.
fn plain_bytes(p: &Superblock) -> Vec<u8> {
    let mut out = p.vol_id.0.to_bytes().to_vec();
    out.extend_from_slice(&p.size.to_be_bytes());
    out.extend_from_slice(&p.format_major.to_be_bytes());
    out.extend_from_slice(&p.created_at_ms.to_be_bytes());
    out.extend_from_slice(&p.shard_bytes.to_be_bytes());
    out
}

fn field(what: &'static str) -> FormatError {
    FormatError::Field {
        magic: magic::SUPERBLOCK,
        what,
    }
}

fn mismatch(what: &'static str) -> FormatError {
    FormatError::Mismatch {
        magic: magic::SUPERBLOCK,
        what,
    }
}

fn length(got: u64) -> FormatError {
    FormatError::Length {
        magic: magic::SUPERBLOCK,
        version: 3,
        got,
        want: LEN as u64,
    }
}

const SB_AUTH: FormatError = FormatError::Crypt(CryptError::Auth(AuthKind::Superblock));
const DOES_NOT_OPEN: FormatError = FormatError::Crypt(CryptError::DoesNotOpen);

fn ok<T, E: std::fmt::Display>(what: &str, r: Result<T, E>) -> Result<T, String> {
    r.map_err(|e| format!("{what}: {e}"))
}

// ------------------------------------------------------------- the layout

/// The bytes `encode` writes are the plan's table, field by field.
#[test]
fn ssup3_is_the_plans_layout() {
    let k = key();
    let b = created().expect("created");
    assert_eq!(b.len(), LEN);
    assert_eq!(&b[..8], b"SSUP\x03\x00\x00\x00");
    assert_eq!(&b[VOL..SIZE], &id(0x60));
    assert_eq!(&b[SIZE..FORMAT_MAJOR], &(1u64 << 40).to_be_bytes());
    assert_eq!(&b[FORMAT_MAJOR..CREATED], &[0, 1]);
    assert_eq!(&b[CREATED..SHARD], &1_753_000_000_000u64.to_be_bytes());
    assert_eq!(&b[SHARD..SUITE], &(64u64 << 20).to_be_bytes());
    assert_eq!(b[SUITE], 1);
    assert_eq!(&b[F..LINEAGE], &65536u32.to_be_bytes());
    assert_eq!(&b[LINEAGE..KEY_ID], &id(0x40));
    assert_eq!(&b[KEY_ID..KCV], &1u32.to_be_bytes());
    assert_eq!(&b[KCV..GENERATION], &k.kcv().expect("kcv"));
    assert_eq!(&b[GENERATION..POSITIONS], &1u64.to_be_bytes());
    assert_eq!(position(&b, 0)[0], 1);
    assert_eq!(
        &position(&b, 0)[1..13],
        &[0, 4, 0, 0, 0, 0, 0, 3, 0, 0, 0, 4]
    );
    assert_eq!(position(&b, 1)[0], 1);
    assert_eq!(
        &position(&b, 1)[1..13],
        &[0, 1, 0, 0, 0, 0, 0, 3, 0, 0, 0, 4]
    );
    for k in 2..8 {
        assert_eq!(position(&b, k), &[0u8; POSITION][..], "position {k}");
    }
    let mac = key().superblock_mac(&id(0x60), &b[..MAC]).expect("the MAC");
    assert_eq!(&b[MAC..], &mac);
}

/// `encode` refuses what no reader may be given: no slot, a slot out of
/// bounds, generation 0, a superblock of another volume.
#[test]
fn ssup3_encode_refuses() {
    let k = key();
    let good = slot(OPERATOR, 0, SlotParams::GENERATED).expect("slot");
    let with = |slots: [Option<Slot>; SLOT_POSITIONS], generation, p: Superblock| NewSuperblock {
        plain: p,
        generation,
        slots,
    };
    let mut one: [Option<Slot>; SLOT_POSITIONS] = Default::default();
    one[0] = Some(good.clone());
    assert!(with(one.clone(), 1, plain(volume()))
        .encode(&k, volume())
        .is_ok());
    assert_eq!(
        with(Default::default(), 1, plain(volume())).encode(&k, volume()),
        Err(field("no slot"))
    );
    assert_eq!(
        with(one.clone(), 0, plain(volume())).encode(&k, volume()),
        Err(field("generation is 0"))
    );
    assert_eq!(
        with(one.clone(), 1, plain(other())).encode(&k, volume()),
        Err(mismatch("volume id is not the one it is MACed for"))
    );
    let (lo, hi) = (SlotParams::FLOOR, SlotParams::CEILING);
    let bad_params = [
        SlotParams {
            m_kib: lo.m_kib - 1,
            ..lo
        },
        SlotParams { t: hi.t + 1, ..hi },
        SlotParams { p: 0, ..lo },
    ];
    for params in bad_params {
        let mut slots = one.clone();
        slots[3] = Some(Slot {
            params,
            ..good.clone()
        });
        assert_eq!(
            with(slots, 1, plain(volume())).encode(&k, volume()),
            Err(field("slot out of bounds")),
            "{params:?}"
        );
    }
    for kind in [0u8, 2, 255] {
        let mut slots = one.clone();
        slots[0] = Some(Slot {
            kind,
            ..good.clone()
        });
        assert_eq!(
            with(slots, 1, plain(volume())).encode(&k, volume()),
            Err(field("slot out of bounds")),
            "kind {kind}"
        );
    }
}

// ------------------------------------------------------------------ F-T2

/// The slots of every position, made once.
fn eight_slots() -> [Option<Slot>; SLOT_POSITIONS] {
    core::array::from_fn(|n| Some(slot(OPERATOR, n as u8, SlotParams::GENERATED).expect("a slot")))
}

/// `slots` kept where `mask` has a bit.
fn subset(slots: &[Option<Slot>; SLOT_POSITIONS], mask: u8) -> [Option<Slot>; SLOT_POSITIONS] {
    core::array::from_fn(|n| slots[n].clone().filter(|_| mask & (1 << n) != 0))
}

/// One round trip: encode, then parse and verify, to equal values.
fn round_trip(sb: &NewSuperblock) -> Result<(), String> {
    let bytes = ok("encode", sb.encode(&key(), sb.plain.vol_id))?;
    if bytes.len() != LEN {
        return Err(format!("{} bytes", bytes.len()));
    }
    let v = ok("verify", verified(&bytes, sb.plain.vol_id))?;
    if v.plain() != &sb.plain
        || v.generation() != sb.generation
        || v.key_header().slots != sb.slots
        || v.bytes() != &bytes[..]
    {
        return Err(format!("{v:?} is not {sb:?}"));
    }
    for (n, s) in sb.slots.iter().enumerate() {
        let want = match s {
            None => vec![0u8; POSITION],
            Some(s) => slot_bytes(s),
        };
        if position(&bytes, n) != &want[..] {
            return Err(format!("position {n}"));
        }
    }
    Ok(())
}

/// F-T2: each of the 255 non-empty subsets of positions round-trips.
#[test]
fn every_subset_of_positions_round_trips() {
    let all = eight_slots();
    for mask in 1..=255u8 {
        let sb = NewSuperblock {
            plain: plain(volume()),
            generation: u64::from(mask),
            slots: subset(&all, mask),
        };
        assert_eq!(round_trip(&sb), Ok(()), "mask {mask:#010b}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// F-T2: random plain fields, generation and positions.
    #[test]
    fn prop_round_trip_ssup3(
        mask in 1..=255u8,
        vol_id in any::<u128>(),
        size in any::<u64>(),
        format_major in any::<u16>(),
        created_at_ms in any::<u64>(),
        shard_bytes in any::<u64>(),
        generation in 1..=u64::MAX,
    ) {
        let sb = NewSuperblock {
            plain: Superblock {
                vol_id: VolumeId(ulid::Ulid(vol_id)),
                size,
                format_major,
                created_at_ms,
                shard_bytes,
            },
            generation,
            slots: subset(&eight_slots(), mask),
        };
        prop_assert_eq!(round_trip(&sb), Ok(()));
    }
}

// ------------------------------------------------------------- F-T3, SSUP

/// F-T3's SSUP v3 half: each of the 16 flag bits, and all of them, is
/// `Flags` at the parse, before any MAC: also with the MAC broken.
#[test]
fn each_flag_bit_is_refused_by_the_ssup3_parse() {
    let good = created().expect("created");
    let mut bad_mac = good.clone();
    bad_mac[LEN - 1] ^= 1;
    assert!(UnverifiedSuperblock::parse(&bad_mac).is_ok());
    for flags in (0..16).map(|bit| 1u16 << bit).chain([u16::MAX]) {
        for (what, b) in [("", &good), (", the MAC broken", &bad_mac)] {
            let mut b = b.clone();
            b[6..8].copy_from_slice(&flags.to_le_bytes());
            let want = FormatError::Flags {
                magic: magic::SUPERBLOCK,
                flags,
            };
            assert_eq!(
                expect(
                    &format!("flags {flags:#06x}{what}"),
                    UnverifiedSuperblock::parse(&b),
                    &want
                ),
                Ok(())
            );
        }
    }
}

// ------------------------------------------------------------------ F-T4

/// F-T4: every prefix of an SSUP v3 is refused, and one byte more is
/// `Length`.
#[test]
fn every_ssup3_prefix_and_one_byte_more_are_refused() {
    let good = created().expect("created");
    assert!(verified(&good, volume()).is_ok());
    for n in 0..LEN {
        let want = if n < FRAME_LEN {
            FormatError::Truncated
        } else {
            length(n as u64)
        };
        assert_eq!(
            expect(
                &format!("{n} bytes"),
                UnverifiedSuperblock::parse(&good[..n]),
                &want
            ),
            Ok(())
        );
    }
    let mut more = good.clone();
    more.push(0);
    assert_eq!(
        expect(
            "one byte more",
            UnverifiedSuperblock::parse(&more),
            &length(1132)
        ),
        Ok(())
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// F-T4: random bytes never parse and verify.
    #[test]
    fn prop_garbage_is_never_a_superblock(bytes in prop::collection::vec(any::<u8>(), 0..2048)) {
        prop_assert!(verified(&bytes, volume()).is_err());
    }

    /// F-T4: random bytes after a valid frame never parse and verify,
    /// of any length and of SSUP v3's.
    #[test]
    fn prop_garbage_after_a_frame_is_never_a_superblock(
        any_len in prop::collection::vec(any::<u8>(), 0..2048),
        its_len in prop::collection::vec(any::<u8>(), LEN - FRAME_LEN),
    ) {
        for bytes in [any_len, its_len] {
            let mut b = frame(magic::SUPERBLOCK, 3, 0, &[]);
            b.extend_from_slice(&bytes);
            prop_assert!(verified(&b, volume()).is_err());
        }
    }
}

// ------------------------------------------------------------------ F-T6

/// What a case of F-T6 must be refused with: at the parse, or by
/// `unlock` (with `DoesNotOpen`).
enum Refused {
    Parse(FormatError),
    Unlock,
}

/// F-T6: every field the parse or `unlock` bounds is refused with no KDF
/// run, also where the key's holder made the MAC again over the bad
/// field.
pub(super) fn check_ssup3_parse_bounds_run_no_kdf() -> Result<(), String> {
    let good = created()?;
    let mut cases: Vec<(String, Vec<u8>, Refused)> = Vec::new();
    // A case made from the good bytes by `f`, re-MACed by the key's holder.
    let mut with = |case: &str, refused: Refused, f: &dyn Fn(&mut Vec<u8>)| {
        let mut b = good.clone();
        f(&mut b);
        if b.len() == LEN {
            remac(&mut b, volume());
        }
        cases.push((case.to_string(), b, refused));
    };
    with("1130 bytes", Refused::Parse(length(1130)), &|b| {
        b.truncate(1130)
    });
    with("1132 bytes", Refused::Parse(length(1132)), &|b| b.push(0));
    // 1132 bytes, MACed by the key's holder over its first 1100.
    with(
        "1132 bytes, MACed over 1100",
        Refused::Parse(length(1132)),
        &|b| {
            b.truncate(MAC);
            b.push(0);
            let mac = key().superblock_mac(&id(0x60), b).expect("mac");
            b.extend_from_slice(&mac);
        },
    );
    let kind = field("slot position's kind is not 0 or 1");
    for (k, byte) in [(2usize, 2u8), (0, 2), (5, 0x80), (1, 255)] {
        with(
            &format!("kind {byte} at position {k}"),
            Refused::Parse(kind.clone()),
            &|b| b[POSITIONS + POSITION * k] = byte,
        );
    }
    let loose = field("empty slot position holds bytes");
    for (k, off) in [(2usize, 1usize), (2, 124), (7, 60), (3, 13)] {
        with(
            &format!("empty position {k}, byte {off} set"),
            Refused::Parse(loose.clone()),
            &|b| b[POSITIONS + POSITION * k + off] = 1,
        );
    }
    with(
        "generation 0",
        Refused::Parse(field("generation is 0")),
        &|b| b[GENERATION..POSITIONS].fill(0),
    );
    with("no slot at all", Refused::Unlock, &|b| {
        b[POSITIONS..MAC].fill(0)
    });
    for suite in [0u8, 2, 255] {
        with(&format!("suite {suite}"), Refused::Unlock, &|b| {
            b[SUITE] = suite
        });
    }
    for f in [131_072u32, 4096, 65535, 0] {
        with(&format!("F {f}"), Refused::Unlock, &|b| {
            b[F..LINEAGE].copy_from_slice(&f.to_be_bytes())
        });
    }
    let (lo, hi) = (SlotParams::FLOOR, SlotParams::CEILING);
    // (name, offset in the position, value)
    let params = [
        ("m below the floor", 1usize, lo.m_kib - 1),
        ("m above the ceiling", 1, hi.m_kib + 1),
        ("t below the floor", 5, lo.t - 1),
        ("t above the ceiling", 5, hi.t + 1),
        ("p below the floor", 9, lo.p - 1),
        ("p above the ceiling", 9, hi.p + 1),
    ];
    for (name, off, value) in params {
        // At position 1: the KDF of position 0 must not run either.
        with(&format!("{name} at position 1"), Refused::Unlock, &|b| {
            let at = POSITIONS + POSITION + off;
            b[at..at + 4].copy_from_slice(&value.to_be_bytes())
        });
    }
    for (case, bytes, refused) in cases {
        let kdf = Counting::default();
        let got = UnverifiedSuperblock::parse(&bytes).and_then(|u| {
            u.unlock(
                &kdf,
                &pass(OPERATOR),
                volume(),
                SlotChoice::Each,
                Some(&expectation()),
            )
        });
        let want = match refused {
            Refused::Parse(e) => e,
            Refused::Unlock => DOES_NOT_OPEN,
        };
        expect(&case, got, &want)?;
        if kdf.runs.get() != 0 {
            return Err(format!("{case}: {} KDF runs", kdf.runs.get()));
        }
    }
    // The good bytes themselves: one KDF.
    let kdf = Counting::default();
    ok(
        "the good superblock",
        unlocked(&kdf, &good, OPERATOR, volume(), SlotChoice::Each),
    )?;
    if kdf.runs.get() != 1 {
        return Err(format!("the good superblock: {} KDF runs", kdf.runs.get()));
    }
    Ok(())
}

#[test]
fn ssup3_parse_bounds_run_no_kdf() {
    assert_eq!(check_ssup3_parse_bounds_run_no_kdf(), Ok(()));
}

// ------------------------------------------------------------------ F-T7

/// F-T7: each bit of the object flipped in turn, the MAC's included:
/// parse and verify (no KDF) refuse each. And the note's named cases: a
/// changed size, a removed slot, a lowered generation.
pub(super) fn check_ssup3_every_bit_is_under_the_mac() -> Result<(), String> {
    let good = created_at(5)?;
    let k = key();
    let exp = expectation();
    let check =
        |b: &[u8]| UnverifiedSuperblock::parse(b).and_then(|u| u.verify(&k, volume(), Some(&exp)));
    ok("the good superblock", check(&good))?;
    for byte in 0..LEN {
        for bit in 0..8 {
            let mut b = good.clone();
            b[byte] ^= 1 << bit;
            if let Ok(v) = check(&b) {
                return Err(format!("byte {byte} bit {bit} flipped verifies: {v:?}"));
            }
        }
    }
    type Change<'a> = &'a dyn Fn(&mut [u8]);
    let named: [(&str, Change); 3] = [
        ("a changed size", &|b| b[SIZE + 7] ^= 0x10),
        ("a removed slot", &|b| {
            b[POSITIONS + POSITION..POSITIONS + 2 * POSITION].fill(0)
        }),
        ("a lowered generation", &|b| {
            b[GENERATION..POSITIONS].copy_from_slice(&4u64.to_be_bytes())
        }),
    ];
    for (case, f) in named {
        let mut b = good.clone();
        f(&mut b);
        expect(case, check(&b), &SB_AUTH)?;
    }
    Ok(())
}

#[test]
fn ssup3_every_bit_is_under_the_mac() {
    assert_eq!(check_ssup3_every_bit_is_under_the_mac(), Ok(()));
}

// ------------------------------------------------------------------ F-T8

/// F-T8's superblock half: an SSUP v3 of X read as Y fails its MAC, by
/// `verify` and by `unlock`; one whose body names X but which the key's
/// holder MACed for Y is `Mismatch` after the MAC.
pub(super) fn check_the_volume_is_the_readers_ssup3() -> Result<(), String> {
    let x = created()?;
    let kdf = Counting::default();
    ok("X as X", verified(&x, volume()))?;
    ok(
        "X as X, unlocked",
        unlocked(&kdf, &x, OPERATOR, volume(), SlotChoice::Each),
    )?;
    expect("X as Y", verified(&x, other()), &SB_AUTH)?;
    expect(
        "X as Y, unlocked",
        unlocked(&kdf, &x, OPERATOR, other(), SlotChoice::Each),
        &DOES_NOT_OPEN,
    )?;
    let mut y = x.clone();
    remac(&mut y, other());
    let not_the_readers = mismatch("volume id is not the reader's");
    expect(
        "X's body MACed for Y",
        verified(&y, other()),
        &not_the_readers,
    )?;
    expect(
        "X's body MACed for Y, unlocked",
        unlocked(&kdf, &y, OPERATOR, other(), SlotChoice::Each),
        &not_the_readers,
    )?;
    expect(
        "X's body MACed for Y, as X",
        verified(&y, volume()),
        &SB_AUTH,
    )?;
    Ok(())
}

#[test]
fn the_volume_is_the_readers_ssup3() {
    assert_eq!(check_the_volume_is_the_readers_ssup3(), Ok(()));
}

/// `unlock` and `verify` hold the superblock to what is expected, to the
/// key, and to the passphrase; a KDF that could not run is not a verdict.
#[test]
fn ssup3_unlock_and_verify_refuse() {
    let b = created().expect("created");
    let kdf = Counting::default();
    // Each passphrase opens its own slot, with one KDF per slot tried.
    let (v, k) = unlocked(&kdf, &b, OPERATOR, volume(), SlotChoice::Each).expect("operator");
    assert_eq!(kdf.runs.get(), 1);
    assert_eq!(k.kcv(), key().kcv());
    assert_eq!(k.lineage(), &id(0x40));
    assert_eq!(v.bytes(), &b[..]);
    assert_eq!(v.plain(), &plain(volume()));
    assert_eq!(v.generation(), 1);
    let kdf = Counting::default();
    unlocked(&kdf, &b, RECOVERY, volume(), SlotChoice::Each).expect("recovery");
    assert_eq!(kdf.runs.get(), 2);
    let kdf = Counting::default();
    unlocked(&kdf, &b, RECOVERY, volume(), SlotChoice::At(at(1))).expect("recovery at 1");
    assert_eq!(kdf.runs.get(), 1);
    // A wrong passphrase, the right one at the wrong position.
    let kdf = Counting::default();
    assert_eq!(
        unlocked(&kdf, &b, NEW, volume(), SlotChoice::Each).map(drop),
        Err(DOES_NOT_OPEN)
    );
    assert_eq!(kdf.runs.get(), 2);
    assert_eq!(
        unlocked(&kdf, &b, OPERATOR, volume(), SlotChoice::At(at(1))).map(drop),
        Err(DOES_NOT_OPEN)
    );
    // Another expectation.
    let other_kcv = Expectation {
        kcv: [0u8; 16],
        ..expectation()
    };
    let u = || UnverifiedSuperblock::parse(&b).expect("parse");
    assert_eq!(
        u().unlock(
            &kdf,
            &pass(OPERATOR),
            volume(),
            SlotChoice::Each,
            Some(&other_kcv)
        )
        .map(drop),
        Err(DOES_NOT_OPEN)
    );
    assert_eq!(
        u().verify(&key(), volume(), Some(&other_kcv)).map(drop),
        Err(SB_AUTH)
    );
    // No expectation (node B): the MAC under its own volume id.
    assert!(u()
        .unlock(&kdf, &pass(OPERATOR), volume(), SlotChoice::Each, None)
        .is_ok());
    assert!(u().verify(&key(), volume(), None).is_ok());
    // Another volume key of the same lineage and key id.
    let other_vk = LineageKey::new(
        skyzfs_crypt::VolumeKey::from_bytes(&[0x5a; 32]),
        id(0x40),
        KeyId(1),
        skyzfs_crypt::Suite::One,
        skyzfs_crypt::FrameSize::K64,
    );
    assert_eq!(
        u().verify(&other_vk, volume(), None).map(drop),
        Err(SB_AUTH)
    );
    // A KDF that cannot run passes through.
    assert_eq!(
        unlocked(&NoMemory, &b, OPERATOR, volume(), SlotChoice::Each).map(drop),
        Err(FormatError::Crypt(CryptError::Kdf("no memory".into())))
    );
}

// ----------------------------------------------------------------- F-T14

/// The positions other than `k` of `a` and `b` are the same bytes.
fn others_same(a: &[u8], b: &[u8], k: usize) -> Result<(), String> {
    for n in (0..SLOT_POSITIONS).filter(|&n| n != k) {
        if position(a, n) != position(b, n) {
            return Err(format!("position {n} changed by a change at {k}"));
        }
    }
    Ok(())
}

/// F-T14: a slot change re-encodes its own position only, raises the
/// generation by one and is MACed for the same volume; the last slot is
/// not removed; a clone's superblock copies the key's fields and the
/// positions and is MACed for the clone; a generation is only raised.
pub(super) fn check_slot_changes_touch_one_position() -> Result<(), String> {
    let k = key();
    let good = created()?;
    let v = ok("verify", verified(&good, volume()))?;
    let new_at = |n: u8| slot(NEW, n, SlotParams::DEFAULT);
    let cases: [(&str, u8, Option<Slot>); 3] = [
        ("add at 2", 2, Some(new_at(2)?)),
        ("replace at 0", 0, Some(new_at(0)?)),
        ("remove at 1", 1, None),
    ];
    for (case, n, s) in cases {
        let out = ok(case, v.change_slot(&k, volume(), at(n), s.clone()))?;
        if out.len() != LEN {
            return Err(format!("{case}: {} bytes", out.len()));
        }
        others_same(&good, &out, usize::from(n)).map_err(|e| format!("{case}: {e}"))?;
        let want = s.as_ref().map_or(vec![0u8; POSITION], slot_bytes);
        if position(&out, usize::from(n)) != &want[..] {
            return Err(format!("{case}: its own position"));
        }
        if out[..GENERATION] != good[..GENERATION] {
            return Err(format!("{case}: the fixed fields changed"));
        }
        let w = ok(case, verified(&out, volume()))?;
        if w.generation() != 2 {
            return Err(format!("{case}: generation {}", w.generation()));
        }
        if w.key_header().slots[usize::from(n)] != s {
            return Err(format!("{case}: the slot read back"));
        }
        let kdf = Counting::default();
        if s.is_some() {
            ok(
                &format!("{case}: the new slot"),
                unlocked(&kdf, &out, NEW, volume(), SlotChoice::At(at(n))),
            )?;
        }
    }
    // The replaced slot's passphrase no longer opens position 0.
    let replaced = ok(
        "replace",
        v.change_slot(&k, volume(), at(0), Some(new_at(0)?)),
    )?;
    expect(
        "the replaced passphrase",
        unlocked(
            &Counting::default(),
            &replaced,
            OPERATOR,
            volume(),
            SlotChoice::At(at(0)),
        ),
        &DOES_NOT_OPEN,
    )?;

    // Remove position 0, then add at the lowest empty position: the slot
    // at 1 has not moved and still opens.
    let out = ok("remove 0", v.change_slot(&k, volume(), at(0), None))?;
    others_same(&good, &out, 0).map_err(|e| format!("remove 0: {e}"))?;
    let w = ok("remove 0", verified(&out, volume()))?;
    let lowest = w
        .key_header()
        .slots
        .iter()
        .position(Option::is_none)
        .ok_or("no empty position")? as u8;
    let out2 = ok(
        "add at the lowest",
        w.change_slot(&k, volume(), at(lowest), Some(new_at(lowest)?)),
    )?;
    let w2 = ok("add at the lowest", verified(&out2, volume()))?;
    if w2.generation() != 3 {
        return Err(format!("two changes: generation {}", w2.generation()));
    }
    ok(
        "the recovery slot after a removal and an add",
        unlocked(
            &Counting::default(),
            &out2,
            RECOVERY,
            volume(),
            SlotChoice::At(at(1)),
        ),
    )?;
    ok(
        "the new slot at the lowest empty position",
        unlocked(
            &Counting::default(),
            &out2,
            NEW,
            volume(),
            SlotChoice::At(at(lowest)),
        ),
    )?;

    // The last slot is not removed.
    let mut one: [Option<Slot>; SLOT_POSITIONS] = Default::default();
    one[3] = Some(slot(OPERATOR, 3, SlotParams::GENERATED)?);
    let lone = NewSuperblock {
        plain: plain(volume()),
        generation: 1,
        slots: one,
    };
    let lone = ok("one slot", lone.encode(&k, volume()))?;
    let lone = ok("one slot", verified(&lone, volume()))?;
    expect(
        "the last slot removed",
        lone.change_slot(&k, volume(), at(3), None),
        &field("no slot would be left"),
    )?;

    // A clone's superblock.
    let clone_plain = Superblock {
        vol_id: other(),
        size: 1 << 41,
        created_at_ms: 1_753_000_100_000,
        ..plain(other())
    };
    let c = ok("for_clone", v.for_clone(&k, clone_plain.clone()))?;
    if c.len() != LEN || c[..VOL] != good[..VOL] || c[SUITE..MAC] != good[SUITE..MAC] {
        return Err("for_clone: the key's fields and the positions not copied".into());
    }
    if c[VOL..SUITE] != plain_bytes(&clone_plain)[..] {
        return Err("for_clone: the plain fields are not the clone's".into());
    }
    let cv = ok("the clone as itself", verified(&c, other()))?;
    if cv.plain() != &clone_plain || cv.generation() != 1 {
        return Err(format!("the clone read back: {cv:?}"));
    }
    expect("the clone as its source", verified(&c, volume()), &SB_AUTH)?;
    ok(
        "the clone unlocked",
        unlocked(
            &Counting::default(),
            &c,
            RECOVERY,
            other(),
            SlotChoice::At(at(1)),
        ),
    )?;

    // A generation only raised.
    for g in [0u64, 1] {
        expect(
            &format!("with_generation({g}) at 1"),
            v.with_generation(&k, volume(), g),
            &field("generation is not above the current one"),
        )?;
    }
    for g in [2u64, 7, u64::MAX] {
        let out = ok("with_generation", v.with_generation(&k, volume(), g))?;
        let w = ok("with_generation", verified(&out, volume()))?;
        if w.generation() != g
            || out[..GENERATION] != good[..GENERATION]
            || out[POSITIONS..MAC] != good[POSITIONS..MAC]
        {
            return Err(format!("with_generation({g}): {w:?}"));
        }
    }
    Ok(())
}

#[test]
fn slot_changes_touch_one_position() {
    assert_eq!(check_slot_changes_touch_one_position(), Ok(()));
}

/// The changes refuse a key or a volume that is not the superblock's, a
/// slot out of bounds, a generation past `u64::MAX`, and a clone of
/// itself.
#[test]
fn ssup3_changes_refuse() {
    let k = key();
    let good = created_at(u64::MAX).expect("created");
    let v = verified(&good, volume()).expect("verify");
    let new = slot(NEW, 2, SlotParams::DEFAULT).expect("slot");
    assert_eq!(
        v.change_slot(&k, volume(), at(2), Some(new.clone())),
        Err(field("generation would pass u64::MAX"))
    );
    let good = created().expect("created");
    let v = verified(&good, volume()).expect("verify");
    assert_eq!(
        v.change_slot(&k, other(), at(2), Some(new.clone())),
        Err(mismatch("volume id is not the one it is MACed for"))
    );
    assert_eq!(
        v.with_generation(&k, other(), 2),
        Err(mismatch("volume id is not the one it is MACed for"))
    );
    let not_its_key = mismatch("key is not the superblock's");
    let other_vk = LineageKey::new(
        skyzfs_crypt::VolumeKey::from_bytes(&[0x5a; 32]),
        id(0x40),
        KeyId(1),
        skyzfs_crypt::Suite::One,
        skyzfs_crypt::FrameSize::K64,
    );
    let other_lineage = LineageKey::new(
        skyzfs_crypt::VolumeKey::from_bytes(&core::array::from_fn(|i| i as u8)),
        id(0x50),
        KeyId(1),
        skyzfs_crypt::Suite::One,
        skyzfs_crypt::FrameSize::K64,
    );
    for (what, wrong) in [
        ("another VK", &other_vk),
        ("another lineage", &other_lineage),
    ] {
        assert_eq!(
            v.change_slot(wrong, volume(), at(2), Some(new.clone())),
            Err(not_its_key.clone()),
            "{what}"
        );
        assert_eq!(
            v.with_generation(wrong, volume(), 2),
            Err(not_its_key.clone()),
            "{what}"
        );
        assert_eq!(
            v.for_clone(wrong, plain(other())),
            Err(not_its_key.clone()),
            "{what}"
        );
    }
    let out_of_bounds = Slot {
        params: SlotParams {
            m_kib: SlotParams::CEILING.m_kib + 1,
            ..SlotParams::CEILING
        },
        ..new
    };
    assert_eq!(
        v.change_slot(&k, volume(), at(2), Some(out_of_bounds)),
        Err(field("slot out of bounds"))
    );
    assert_eq!(
        v.for_clone(&k, plain(volume())),
        Err(mismatch("clone is its source's volume"))
    );
}
