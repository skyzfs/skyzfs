//! Test 6 of the note's §9.1: key slots and the superblock's steps 3 to
//! 5 (and 8). SSUP v3's encoding is M4.5d's; these tests MAC a stand-in
//! encoding of every field the note names (frame flags, size, the eight
//! positions, the generation), so that what they show is that the MAC is
//! over every byte given and that each field is bounded before the KDF.

use super::{ensure, key, Counting, LINEAGE, NS, OTHER_NS};
use crate::{
    make_passphrase_slot, open_slot, unlock, verify_header, Argon2id, AuthKind, CryptError,
    Expectation, HeaderMac, Kdf, KeyHeader, KeyId, LineageKey, Passphrase, Slot, SlotChoice,
    SlotParams, SlotPosition, SLOT_POSITIONS,
};

const OPERATOR: &[u8] = b"the operator's passphrase";
const RECOVERY: &[u8] = b"the recovery passphrase";

fn pass(bytes: &[u8]) -> Passphrase {
    Passphrase::new(bytes.to_vec())
}

fn at(n: u8) -> SlotPosition {
    SlotPosition::new(n).expect("a position")
}

/// A stand-in for SSUP v3's encoding: magic, version, flags, size, the
/// key fields, the generation and the eight positions.
fn encode(h: &KeyHeader, flags: u8, size: u64) -> Vec<u8> {
    let mut v = b"SSUP".to_vec();
    v.push(3);
    v.push(flags);
    v.extend_from_slice(&size.to_be_bytes());
    v.push(h.suite);
    v.extend_from_slice(&h.frame.to_be_bytes());
    v.extend_from_slice(&h.lineage);
    v.extend_from_slice(&h.key_id.to_be_bytes());
    v.extend_from_slice(&h.kcv);
    v.extend_from_slice(&h.generation.to_be_bytes());
    for slot in &h.slots {
        match slot {
            None => v.push(0),
            Some(s) => {
                v.push(1);
                v.push(s.kind);
                v.extend_from_slice(&s.params.m_kib.to_be_bytes());
                v.extend_from_slice(&s.params.t.to_be_bytes());
                v.extend_from_slice(&s.params.p.to_be_bytes());
                v.extend_from_slice(&s.salt);
                v.extend_from_slice(&s.check);
                v.extend_from_slice(&s.wrapped);
            }
        }
    }
    v
}

/// A superblock as `create` makes it: the operator's slot at 0, the
/// recovery slot at 1, generation 2; encoded, and its MAC for volume
/// `NS`.
struct Fixture {
    key: LineageKey,
    header: KeyHeader,
    signed: Vec<u8>,
    mac: [u8; 32],
}

impl Fixture {
    fn new() -> Fixture {
        let key = key();
        let kdf = Counting::default();
        let slot = |p: &[u8], n| {
            make_passphrase_slot(&kdf, &pass(p), &key, at(n), SlotParams::GENERATED)
                .expect("a slot")
        };
        let mut slots: [Option<Slot>; SLOT_POSITIONS] = Default::default();
        slots[0] = Some(slot(OPERATOR, 0));
        slots[1] = Some(slot(RECOVERY, 1));
        let header = KeyHeader {
            suite: 1,
            frame: 65536,
            lineage: LINEAGE,
            key_id: 1,
            kcv: key.kcv().expect("kcv"),
            generation: 2,
            slots,
        };
        let signed = encode(&header, 0, 1 << 40);
        let mac = key.superblock_mac(&NS, &signed).expect("mac");
        Fixture {
            key,
            header,
            signed,
            mac,
        }
    }

    /// `header`, encoded and MACed by the key's holder: what only a
    /// writer who has the volume key can make.
    fn signed_by_holder(&self, header: &KeyHeader) -> (Vec<u8>, [u8; 32]) {
        let signed = encode(header, 0, 1 << 40);
        let mac = self.key.superblock_mac(&NS, &signed).expect("mac");
        (signed, mac)
    }
}

fn mac_of<'a>(signed: &'a [u8], mac: &'a [u8]) -> HeaderMac<'a> {
    HeaderMac {
        volume: &NS,
        signed,
        mac,
    }
}

/// The header's out-of-bounds variants, each with what it changes.
fn out_of_bounds(base: &KeyHeader) -> Vec<(String, KeyHeader)> {
    let mut cases = Vec::new();
    let mut with = |case: String, f: &dyn Fn(&mut KeyHeader)| {
        let mut h = base.clone();
        f(&mut h);
        cases.push((case, h));
    };
    for suite in [0u8, 2, 255] {
        with(format!("suite {suite}"), &|h| h.suite = suite);
    }
    for frame in [0u32, 4096, 65535, 65537, 131072, u32::MAX] {
        with(format!("F {frame}"), &|h| h.frame = frame);
    }
    with("no slot".into(), &|h| h.slots = Default::default());
    for kind in [0u8, 2, 255] {
        with(format!("slot kind {kind}"), &|h| {
            if let Some(s) = h.slots[0].as_mut() {
                s.kind = kind;
            }
        });
    }
    let (lo, hi) = (SlotParams::FLOOR, SlotParams::CEILING);
    let params: [(&str, SlotParams); 10] = [
        (
            "m below the floor",
            SlotParams {
                m_kib: lo.m_kib - 1,
                ..SlotParams::GENERATED
            },
        ),
        (
            "m above the ceiling",
            SlotParams {
                m_kib: hi.m_kib + 1,
                ..SlotParams::GENERATED
            },
        ),
        (
            "m 0",
            SlotParams {
                m_kib: 0,
                ..SlotParams::GENERATED
            },
        ),
        (
            "m u32::MAX",
            SlotParams {
                m_kib: u32::MAX,
                ..SlotParams::GENERATED
            },
        ),
        (
            "t below the floor",
            SlotParams {
                t: lo.t - 1,
                ..SlotParams::GENERATED
            },
        ),
        (
            "t above the ceiling",
            SlotParams {
                t: hi.t + 1,
                ..SlotParams::GENERATED
            },
        ),
        (
            "t u32::MAX",
            SlotParams {
                t: u32::MAX,
                ..SlotParams::GENERATED
            },
        ),
        (
            "p 0",
            SlotParams {
                p: 0,
                ..SlotParams::GENERATED
            },
        ),
        (
            "p above the ceiling",
            SlotParams {
                p: hi.p + 1,
                ..SlotParams::GENERATED
            },
        ),
        (
            "p u32::MAX",
            SlotParams {
                p: u32::MAX,
                ..SlotParams::GENERATED
            },
        ),
    ];
    for (case, params) in params {
        with(format!("slot 0: {case}"), &|h| {
            if let Some(s) = h.slots[0].as_mut() {
                s.params = params;
            }
        });
        // Every slot is bounded, not only the one tried.
        with(format!("slot 1: {case}"), &|h| {
            if let Some(s) = h.slots[1].as_mut() {
                s.params = params;
            }
        });
    }
    cases
}

/// Test 6, bounds first: each field out of bounds is refused before the
/// KDF runs (a counting KDF stub), by [`unlock`] whichever slot is
/// tried, by [`open_slot`], and by [`verify_header`] (plant P6).
pub(super) fn check_bounds_before_kdf() -> Result<(), String> {
    let fx = Fixture::new();
    for (case, h) in out_of_bounds(&fx.header) {
        let (signed, mac) = fx.signed_by_holder(&h);
        for choice in [SlotChoice::At(at(0)), SlotChoice::Each] {
            let kdf = Counting::default();
            let got = unlock(
                &kdf,
                &pass(OPERATOR),
                &h,
                mac_of(&signed, &mac),
                choice,
                None,
            );
            ensure(matches!(got, Err(CryptError::DoesNotOpen)), || {
                format!("{case}, {choice:?}: {got:?}")
            })?;
            ensure(kdf.runs.get() == 0, || {
                format!("{case}, {choice:?}: {} KDF runs", kdf.runs.get())
            })?;
        }
        let got = verify_header(&fx.key, &h, mac_of(&signed, &mac), None);
        ensure(got == Err(CryptError::Auth(AuthKind::Superblock)), || {
            format!("{case}, step 8: {got:?}")
        })?;
        for (n, slot) in h.slots.iter().enumerate() {
            let Some(slot) = slot else { continue };
            let kdf = Counting::default();
            let n = n as u8;
            let got = open_slot(&kdf, &pass(OPERATOR), slot, &LINEAGE, KeyId(1), at(n));
            if slot.params.within_bounds() && slot.kind == 1 {
                continue;
            }
            ensure(
                matches!(got, Err(CryptError::DoesNotOpen)) && kdf.runs.get() == 0,
                || {
                    format!(
                        "{case}, open_slot {n}: {got:?}, {} KDF runs",
                        kdf.runs.get()
                    )
                },
            )?;
        }
    }
    Ok(())
}

/// Test 6, the check first: a slot whose check differs is refused before
/// any unwrap, though its wrap would open and the MAC holds (plant P7);
/// and a slot whose wrap is damaged, its check intact, is refused.
pub(super) fn check_slot_check_first() -> Result<(), String> {
    let fx = Fixture::new();
    let mut h = fx.header.clone();
    if let Some(s) = h.slots[0].as_mut() {
        s.check[7] ^= 0x10;
    }
    let (signed, mac) = fx.signed_by_holder(&h);
    let kdf = Counting::default();
    let got = unlock(
        &kdf,
        &pass(OPERATOR),
        &h,
        mac_of(&signed, &mac),
        SlotChoice::At(at(0)),
        None,
    );
    ensure(matches!(got, Err(CryptError::DoesNotOpen)), || {
        format!("a slot whose check differs: {got:?}")
    })?;
    let mut h = fx.header.clone();
    if let Some(s) = h.slots[0].as_mut() {
        s.wrapped[3] ^= 0x01;
    }
    let (signed, mac) = fx.signed_by_holder(&h);
    let got = unlock(
        &kdf,
        &pass(OPERATOR),
        &h,
        mac_of(&signed, &mac),
        SlotChoice::At(at(0)),
        None,
    );
    ensure(matches!(got, Err(CryptError::DoesNotOpen)), || {
        format!("a slot whose wrap is damaged: {got:?}")
    })
}

/// Test 6, the MAC over the whole object: a flipped flag bit, a changed
/// size, a removed slot, a lowered generation, another reader's volume
/// id or a MAC cut short are each refused, at steps 3 to 5 and at step 8.
pub(super) fn check_mac_covers_all() -> Result<(), String> {
    let fx = Fixture::new();
    let kdf = Counting::default();
    let good = unlock(
        &kdf,
        &pass(OPERATOR),
        &fx.header,
        mac_of(&fx.signed, &fx.mac),
        SlotChoice::At(at(0)),
        None,
    )
    .map_err(|e| format!("the superblock as made: {e}"))?;
    ensure(good.kcv() == fx.key.kcv(), || "another key".into())?;
    verify_header(&fx.key, &fx.header, mac_of(&fx.signed, &fx.mac), None)
        .map_err(|e| format!("step 8, the superblock as made: {e}"))?;
    let mut changed: Vec<(&str, KeyHeader, Vec<u8>)> = Vec::new();
    changed.push((
        "a flag bit",
        fx.header.clone(),
        encode(&fx.header, 0x01, 1 << 40),
    ));
    changed.push((
        "the size",
        fx.header.clone(),
        encode(&fx.header, 0, (1 << 40) + 4096),
    ));
    let mut h = fx.header.clone();
    h.slots[1] = None;
    let e = encode(&h, 0, 1 << 40);
    changed.push(("a slot removed", h, e));
    let mut h = fx.header.clone();
    h.generation -= 1;
    let e = encode(&h, 0, 1 << 40);
    changed.push(("the generation lowered", h, e));
    for (case, h, signed) in &changed {
        let got = unlock(
            &kdf,
            &pass(OPERATOR),
            h,
            mac_of(signed, &fx.mac),
            SlotChoice::At(at(0)),
            None,
        );
        ensure(matches!(got, Err(CryptError::DoesNotOpen)), || {
            format!("{case}: {got:?}")
        })?;
        let got = verify_header(&fx.key, h, mac_of(signed, &fx.mac), None);
        ensure(got == Err(CryptError::Auth(AuthKind::Superblock)), || {
            format!("{case}, step 8: {got:?}")
        })?;
    }
    let elsewhere = HeaderMac {
        volume: &OTHER_NS,
        signed: &fx.signed,
        mac: &fx.mac,
    };
    let got = unlock(
        &kdf,
        &pass(OPERATOR),
        &fx.header,
        elsewhere,
        SlotChoice::At(at(0)),
        None,
    );
    ensure(matches!(got, Err(CryptError::DoesNotOpen)), || {
        format!("another reader's volume id: {got:?}")
    })?;
    let got = unlock(
        &kdf,
        &pass(OPERATOR),
        &fx.header,
        mac_of(&fx.signed, &fx.mac[..31]),
        SlotChoice::At(at(0)),
        None,
    );
    ensure(matches!(got, Err(CryptError::DoesNotOpen)), || {
        format!("a MAC cut short: {got:?}")
    })
}

/// Every way steps 3 to 5 can fail, each giving its error.
fn every_failure() -> Vec<(String, Result<LineageKey, CryptError>)> {
    let fx = Fixture::new();
    let kdf = Counting::default();
    let mut out = Vec::new();
    let mut try_ = |case: &str,
                    h: &KeyHeader,
                    signed: &[u8],
                    mac: &[u8],
                    p: &[u8],
                    choice,
                    expect: Option<&Expectation>| {
        out.push((
            case.to_string(),
            unlock(&kdf, &pass(p), h, mac_of(signed, mac), choice, expect),
        ));
    };
    let first = SlotChoice::At(at(0));
    try_(
        "a wrong passphrase",
        &fx.header,
        &fx.signed,
        &fx.mac,
        b"wrong",
        first,
        None,
    );
    try_(
        "a wrong passphrase, each slot",
        &fx.header,
        &fx.signed,
        &fx.mac,
        b"wrong",
        SlotChoice::Each,
        None,
    );
    try_(
        "an empty position",
        &fx.header,
        &fx.signed,
        &fx.mac,
        OPERATOR,
        SlotChoice::At(at(5)),
        None,
    );
    try_(
        "the recovery passphrase on the operator's slot",
        &fx.header,
        &fx.signed,
        &fx.mac,
        RECOVERY,
        first,
        None,
    );
    for (case, h) in out_of_bounds(&fx.header).into_iter().take(4) {
        let (signed, mac) = fx.signed_by_holder(&h);
        try_(&case, &h, &signed, &mac, OPERATOR, first, None);
    }
    let mut h = fx.header.clone();
    if let Some(s) = h.slots[0].as_mut() {
        s.check[0] ^= 1;
    }
    let (signed, mac) = fx.signed_by_holder(&h);
    try_("the check", &h, &signed, &mac, OPERATOR, first, None);
    let mut h = fx.header.clone();
    if let Some(s) = h.slots[0].as_mut() {
        s.wrapped[40] ^= 1;
    }
    let (signed, mac) = fx.signed_by_holder(&h);
    try_("the wrap", &h, &signed, &mac, OPERATOR, first, None);
    let mut bad_mac = fx.mac;
    bad_mac[0] ^= 1;
    try_(
        "the MAC", &fx.header, &fx.signed, &bad_mac, OPERATOR, first, None,
    );
    let mut h = fx.header.clone();
    h.kcv[0] ^= 1;
    let (signed, mac) = fx.signed_by_holder(&h);
    try_(
        "a KCV that is not the key's",
        &h,
        &signed,
        &mac,
        OPERATOR,
        first,
        None,
    );
    let kcv = fx.key.kcv().expect("kcv");
    let expect = |lineage, key_id, kcv| Expectation {
        lineage,
        key_id: KeyId(key_id),
        kcv,
    };
    let mut other_kcv = kcv;
    other_kcv[15] ^= 1;
    for (case, e) in [
        ("another lineage expected", expect(OTHER_NS, 1, kcv)),
        ("another key id expected", expect(LINEAGE, 2, kcv)),
        ("another KCV expected", expect(LINEAGE, 1, other_kcv)),
    ] {
        try_(
            case,
            &fx.header,
            &fx.signed,
            &fx.mac,
            OPERATOR,
            first,
            Some(&e),
        );
    }
    out
}

/// Test 6 (the note's §9.1): each field out of bounds is refused before
/// the KDF runs; a slot whose check differs is refused before any
/// unwrap; the MAC covers the whole object; all failures of steps 3 to 5
/// give the same error.
#[test]
fn a_superblock_is_bounded_then_opened_then_authenticated() {
    check_bounds_before_kdf().expect("bounds");
    check_slot_check_first().expect("check");
    check_mac_covers_all().expect("MAC");
    let failures = every_failure();
    assert!(failures.len() > 10);
    let words = CryptError::DoesNotOpen.to_string();
    assert_eq!(
        words,
        "the passphrase does not open this volume, or its header is damaged"
    );
    for (case, got) in failures {
        match got {
            Err(e) => {
                assert_eq!(e, CryptError::DoesNotOpen, "{case}");
                assert_eq!(e.to_string(), words, "{case}");
            }
            Ok(_) => panic!("{case}: opened"),
        }
    }
}

/// Each slot opens with its own passphrase only, at its own position,
/// and the expectation pinned locally is met; step 8 takes a slot added
/// by the key's holder, at the ceiling's parameters, with no KDF.
#[test]
fn each_slot_opens_with_its_own_passphrase() {
    let fx = Fixture::new();
    let kdf = Counting::default();
    let kcv = fx.key.kcv().expect("kcv");
    let expect = Expectation {
        lineage: LINEAGE,
        key_id: KeyId(1),
        kcv,
    };
    for (p, n) in [(OPERATOR, 0), (RECOVERY, 1)] {
        let got = unlock(
            &kdf,
            &pass(p),
            &fx.header,
            mac_of(&fx.signed, &fx.mac),
            SlotChoice::At(at(n)),
            Some(&expect),
        )
        .expect("opens");
        assert_eq!(got.kcv().expect("kcv"), kcv);
        assert_eq!((got.lineage(), got.key_id()), (&LINEAGE, KeyId(1)));
        let got = unlock(
            &kdf,
            &pass(p),
            &fx.header,
            mac_of(&fx.signed, &fx.mac),
            SlotChoice::Each,
            Some(&expect),
        )
        .expect("opens");
        assert_eq!(got.kcv().expect("kcv"), kcv);
    }
    // A slot added elsewhere by the key's holder, at the ceiling: step 8
    // takes it by its MAC, lineage, key id and KCV alone.
    let mut h = fx.header.clone();
    let mut ceiling = fx.header.slots[1].clone().expect("slot 1");
    ceiling.params = SlotParams::CEILING;
    h.slots[2] = Some(ceiling);
    h.generation += 1;
    let (signed, mac) = fx.signed_by_holder(&h);
    let before = kdf.runs.get();
    verify_header(&fx.key, &h, mac_of(&signed, &mac), Some(&expect)).expect("step 8");
    assert_eq!(kdf.runs.get(), before);
}

/// A slot is made only with parameters within the bounds, and none runs
/// the KDF otherwise.
#[test]
fn a_slot_is_made_only_within_the_bounds() {
    let key = key();
    let kdf = Counting::default();
    for params in [
        SlotParams {
            m_kib: 1024,
            ..SlotParams::GENERATED
        },
        SlotParams {
            t: 1,
            ..SlotParams::GENERATED
        },
        SlotParams {
            p: 64,
            ..SlotParams::GENERATED
        },
    ] {
        let got = make_passphrase_slot(&kdf, &pass(OPERATOR), &key, at(0), params);
        assert!(
            matches!(got, Err(CryptError::Params(_))),
            "{params:?}: {got:?}"
        );
    }
    assert_eq!(kdf.runs.get(), 0);
    for params in [
        SlotParams::FLOOR,
        SlotParams::DEFAULT,
        SlotParams::GENERATED,
        SlotParams::CEILING,
    ] {
        assert!(params.within_bounds(), "{params:?}");
    }
    assert_eq!(
        SlotParams::DEFAULT,
        SlotParams {
            m_kib: 262144,
            t: 3,
            p: 4
        }
    );
    assert_eq!(
        SlotParams::GENERATED,
        SlotParams {
            m_kib: 65536,
            t: 3,
            p: 4
        }
    );
    assert_eq!(
        SlotParams::CEILING,
        SlotParams {
            m_kib: 1048576,
            t: 10,
            p: 16
        }
    );
    assert_eq!(SlotPosition::new(8), None);
    assert_eq!(SlotPosition::all().count(), SLOT_POSITIONS);
}

/// Argon2id for real, at the floor: a slot opens with its passphrase and
/// not with another; and the KDF itself refuses parameters out of bounds
/// without taking their memory.
#[test]
fn a_slot_made_with_argon2id_opens_with_its_passphrase_only() {
    let key = key();
    let slot = make_passphrase_slot(
        &Argon2id,
        &pass(OPERATOR),
        &key,
        at(0),
        SlotParams::GENERATED,
    )
    .expect("a slot");
    let vk =
        open_slot(&Argon2id, &pass(OPERATOR), &slot, &LINEAGE, KeyId(1), at(0)).expect("opens");
    assert_eq!(vk.expose(), key.vk.expose());
    let got = open_slot(
        &Argon2id,
        &pass(b"another"),
        &slot,
        &LINEAGE,
        KeyId(1),
        at(0),
    );
    assert!(matches!(got, Err(CryptError::DoesNotOpen)), "{got:?}");
    let mut out = [0u8; 64];
    let salt = [0u8; 32];
    for m_kib in [u32::MAX, SlotParams::CEILING.m_kib + 1, 8] {
        let params = SlotParams {
            m_kib,
            ..SlotParams::GENERATED
        };
        let got = Argon2id.derive(&pass(OPERATOR), &salt, params, &mut out);
        assert!(
            matches!(got, Err(CryptError::Params(_))),
            "{m_kib}: {got:?}"
        );
    }
}

/// No `Debug` shows a volume key, a passphrase or its length, a slot's
/// check or its wrapped key.
#[test]
fn debug_shows_no_secret() {
    let fx = Fixture::new();
    let slot = fx.header.slots[0].clone().expect("slot");
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    let shown = format!(
        "{:?} {:?} {:?} {:?} {:?}",
        fx.key,
        pass(OPERATOR),
        slot,
        fx.header,
        CryptError::DoesNotOpen
    );
    for secret in [
        hex(fx.key.vk.expose()),
        format!("{:?}", fx.key.vk.expose()),
        String::from_utf8_lossy(OPERATOR).to_string(),
        hex(&slot.check),
        format!("{:?}", &slot.check[..4]),
        hex(&slot.wrapped),
        format!("{:?}", &slot.wrapped[..4]),
    ] {
        assert!(!shown.contains(&secret), "{secret} shown in {shown}");
    }
    // Not the passphrase's length either.
    assert_eq!(format!("{:?}", pass(OPERATOR)), "Passphrase(..)");
    assert_eq!(format!("{:?}", fx.key.vk), "VolumeKey(..)");
}

/// An empty passphrase makes no slot, at any position and for any
/// parameters, and the KDF never runs (M4.5d, P-F10).
pub(super) fn check_empty_passphrase_makes_no_slot() -> Result<(), String> {
    let key = key();
    let kdf = Counting::default();
    for n in 0..SLOT_POSITIONS as u8 {
        for params in [SlotParams::DEFAULT, SlotParams::GENERATED] {
            let got = make_passphrase_slot(&kdf, &pass(b""), &key, at(n), params);
            ensure(matches!(got, Err(CryptError::EmptyPassphrase)), || {
                format!("position {n}, {params:?}: {got:?}")
            })?;
        }
    }
    ensure(kdf.runs.get() == 0, || {
        format!("{} KDF runs for an empty passphrase", kdf.runs.get())
    })
}

#[test]
fn an_empty_passphrase_makes_no_slot() {
    check_empty_passphrase_makes_no_slot().expect("an empty passphrase makes no slot");
}

/// The empty check comes before the bounds check: an empty passphrase
/// with parameters out of bounds is `EmptyPassphrase`, not `Params`.
#[test]
fn the_empty_check_comes_before_the_bounds_check() {
    let kdf = Counting::default();
    let params = SlotParams {
        m_kib: 1,
        ..SlotParams::GENERATED
    };
    let got = make_passphrase_slot(&kdf, &pass(b""), &key(), at(0), params);
    assert!(matches!(got, Err(CryptError::EmptyPassphrase)), "{got:?}");
    assert_eq!(kdf.runs.get(), 0);
}
