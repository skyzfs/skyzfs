//! The sealed small objects (the formats plan's §1.1, §1.3 to §1.6, step
//! d3): F-T2, F-T4, F-T5 (the sealed rows), F-T8 to F-T13, and the sealed
//! kinds of F-T3. Each property the plants must break is a `check_*`
//! function that says what failed; its test calls it with no plant set
//! and `plants` calls it with one, where it must fail.
//!
//! The key and the ids are the crates' test constants (the plan's §4.1):
//! VK 00..1f, lineage 40..4f, volume 60..6f, another volume 70..7f.

use proptest::prelude::*;
use skyzfs_crypt::{AuthKind, CryptError, FrameSize, KeyId, LineageKey, Suite, VolumeKey};

use super::golden;
use crate::*;

/// Sixteen bytes counting up from `from`.
pub(super) fn id(from: u8) -> [u8; 16] {
    core::array::from_fn(|i| from + i as u8)
}

/// The volume whose ULID's bytes count up from `from`.
pub(super) fn vol(from: u8) -> VolumeId {
    VolumeId(ulid::Ulid::from_bytes(id(from)))
}

/// The snapshot whose ULID's bytes count up from `from`.
pub(super) fn snap(from: u8) -> SnapId {
    SnapId(ulid::Ulid::from_bytes(id(from)))
}

/// The test volume: 60..6f.
pub(super) fn volume() -> VolumeId {
    vol(0x60)
}

/// Another volume of the same lineage: 70..7f.
pub(super) fn other() -> VolumeId {
    vol(0x70)
}

/// The test key: VK 00..1f, lineage 40..4f, key id 1, suite 1, 64 KiB.
pub(super) fn key() -> LineageKey {
    LineageKey::new(
        VolumeKey::from_bytes(&core::array::from_fn(|i| i as u8)),
        id(0x40),
        KeyId(1),
        Suite::One,
        FrameSize::K64,
    )
}

const AUTH: FormatError = FormatError::Crypt(CryptError::Auth(AuthKind::Object));

/// `body` sealed by hand under the test key, as an object of `kind` of
/// `cvol` with the frame `magic`, `version`, `flags`: what a writer
/// holding the key could put in the bucket, whatever the format's own
/// seal refuses to write.
pub(super) fn raw_seal(
    magic: [u8; 4],
    version: u16,
    flags: u16,
    kind: skyzfs_crypt::ObjectKind,
    cvol: [u8; 16],
    body: &[u8],
) -> Vec<u8> {
    let mut out = frame(magic, version, flags, &[]);
    let sealed = key()
        .seal_object(kind, &cvol, &out, body)
        .expect("seal by hand");
    out.extend_from_slice(&sealed);
    out
}

/// The rows of the test's refs object (F-T16's, which the KAT's are too).
pub(super) fn refs() -> SealedRefs {
    SealedRefs {
        rows: golden::refs(),
        seq: 300,
    }
}

/// A manifest of snapshot a0..af of the test volume.
pub(super) fn manifest() -> SnapshotManifest {
    SnapshotManifest {
        snap_id: snap(0xa0),
        vol_id: volume(),
        ref_name: "snap/nightly".into(),
        commit: [7u8; 32],
        parent_snap: Some(snap(0xb0)),
        kind: SnapKind::Rpo,
        created_at_ms: 1_753_000_000_000,
    }
}

/// The base of the test volume as a clone of 50..5f.
pub(super) fn clone_base() -> CloneBase {
    CloneBase {
        base_vol: vol(0x50),
        base_commit: [5u8; 32],
        created_at_ms: 1_753_000_000_000,
    }
}

/// A ZFS manifest's bytes.
pub(super) fn zfs_manifest() -> Vec<u8> {
    let mut m = b"a ZFS manifest\n".to_vec();
    m.extend(0..=255u8);
    m
}

/// `bytes` opened as a ZFS manifest of the test volume, held to the row
/// of [`zfs_manifest`].
fn open_zfs(bytes: &[u8], vol: VolumeId) -> Result<Vec<u8>, FormatError> {
    let m = zfs_manifest();
    open_zfs_manifest(
        bytes,
        &key(),
        vol,
        m.len() as u32,
        blake3::hash(&m).as_bytes(),
    )
}

/// A sealed decoder, reduced to "did it take the bytes", as the reader
/// `vol` with the test key.
type Opener = fn(&[u8], VolumeId) -> Result<(), FormatError>;

/// A sealed kind: its name, magic, sealed version, the bytes the format
/// sealed for the test volume, and its decoder.
pub(super) type SealedKind = (&'static str, [u8; 4], u16, Vec<u8>, Opener);

/// Every sealed kind of step d3, each sealed for the test volume.
pub(super) fn every_sealed_kind() -> Result<Vec<SealedKind>, String> {
    let k = key();
    let s = |r: Result<Vec<u8>, FormatError>| r.map_err(|e| e.to_string());
    Ok(vec![
        (
            "SREF v2",
            magic::REFS,
            2,
            s(refs().seal(&k, volume()))?,
            |b, v| SealedRefs::open(b, &key(), v).map(drop),
        ),
        (
            "SSNP v2",
            magic::SNAPSHOT,
            2,
            s(manifest().seal(&k, volume()))?,
            |b, v| SnapshotManifest::open_sealed(b, &key(), v, snap(0xa0)).map(drop),
        ),
        (
            "SCLN v2",
            magic::CLONE_BASE,
            2,
            s(clone_base().seal(&k, volume()))?,
            |b, v| CloneBase::open_sealed(b, &key(), v).map(drop),
        ),
        (
            "SZMN v1",
            magic::ZFS_MANIFEST,
            1,
            s(seal_zfs_manifest(&zfs_manifest(), &k, volume()))?,
            |b, v| open_zfs(b, v).map(drop),
        ),
    ])
}

/// `bytes` with its frame's version set to `version`.
fn with_version(bytes: &[u8], version: u16) -> Vec<u8> {
    let mut out = bytes.to_vec();
    out[4..6].copy_from_slice(&version.to_le_bytes());
    out
}

/// `bytes` with its frame's flags set to `flags`.
fn with_flags(bytes: &[u8], flags: u16) -> Vec<u8> {
    let mut out = bytes.to_vec();
    out[6..8].copy_from_slice(&flags.to_le_bytes());
    out
}

pub(super) fn expect<T: std::fmt::Debug>(
    what: &str,
    got: Result<T, FormatError>,
    want: &FormatError,
) -> Result<(), String> {
    match got {
        Err(e) if &e == want => Ok(()),
        other => {
            // A value opened by mistake can be a manifest of kilobytes.
            let mut got = format!("{other:?}");
            if got.len() > 300 {
                got = format!("{}...", got.chars().take(300).collect::<String>());
            }
            Err(format!("{what}: {got}, not {want:?}"))
        }
    }
}

// ------------------------------------------------------------------ F-T2

prop_compose! {
    fn arb_rows()(
        refs in prop::collection::vec((".{0,24}", any::<[u8; 32]>(), any::<u64>()), 0..=300),
        pins in prop::collection::vec((".{0,24}", ".{0,24}"), 0..=20),
        meta in prop::collection::vec((".{0,24}", prop::collection::vec(any::<u8>(), 0..64)), 0..=20),
        owner in prop::option::of((".{0,24}", any::<u64>(), any::<u64>())),
    ) -> RefsObject {
        RefsObject { refs, pins, meta, owner }
    }
}

fn arb_kind() -> impl Strategy<Value = SnapKind> {
    prop_oneof![
        Just(SnapKind::Manual),
        Just(SnapKind::Rpo),
        Just(SnapKind::Imported)
    ]
}

prop_compose! {
    fn arb_manifest()(
        snap_id in any::<u128>(),
        ref_name in ".{0,64}",
        commit in any::<[u8; 32]>(),
        parent in prop::option::of(any::<u128>()),
        kind in arb_kind(),
        created_at_ms in any::<u64>(),
    ) -> SnapshotManifest {
        SnapshotManifest {
            snap_id: SnapId(ulid::Ulid(snap_id)),
            vol_id: volume(),
            ref_name,
            commit,
            parent_snap: parent.map(|p| SnapId(ulid::Ulid(p))),
            kind,
            created_at_ms,
        }
    }
}

/// `n` bytes of a pattern from `seed` (a 64-bit xorshift).
fn pattern(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    /// F-T2: random rows and `seq` seal and open to equal values, in
    /// their plaintext's length plus 56.
    #[test]
    fn prop_round_trip_sref2(rows in arb_rows(), seq in 1..u64::MAX) {
        let k = key();
        let value = SealedRefs { rows, seq };
        let sealed = value.seal(&k, volume()).expect("seal");
        let plain = postcard::to_allocvec(&(&value.rows, value.seq)).expect("body");
        prop_assert_eq!(sealed.len(), plain.len() + SEALED_OVERHEAD);
        prop_assert_eq!(&sealed[..8], &[0x53, 0x52, 0x45, 0x46, 2, 0, 0, 0][..]);
        prop_assert_eq!(SealedRefs::open(&sealed, &k, volume()).expect("open"), value);
    }

    /// F-T2: random manifests of the test volume.
    #[test]
    fn prop_round_trip_ssnp2(m in arb_manifest()) {
        let k = key();
        let sealed = m.seal(&k, volume()).expect("seal");
        let plain = postcard::to_allocvec(&m).expect("body");
        prop_assert_eq!(sealed.len(), plain.len() + SEALED_OVERHEAD);
        prop_assert_eq!(&sealed[..8], b"SSNP\x02\x00\x00\x00");
        let back = SnapshotManifest::open_sealed(&sealed, &k, volume(), m.snap_id).expect("open");
        prop_assert_eq!(back, m);
    }

    /// F-T2: random clone bases of the test volume.
    #[test]
    fn prop_round_trip_scln2(base in any::<u128>(), commit in any::<[u8; 32]>(), at in any::<u64>()) {
        let base_vol = VolumeId(ulid::Ulid(base));
        prop_assume!(base_vol != volume());
        let k = key();
        let cb = CloneBase { base_vol, base_commit: commit, created_at_ms: at };
        let sealed = cb.seal(&k, volume()).expect("seal");
        let plain = postcard::to_allocvec(&cb).expect("body");
        prop_assert_eq!(sealed.len(), plain.len() + SEALED_OVERHEAD);
        prop_assert_eq!(&sealed[..8], b"SCLN\x02\x00\x00\x00");
        prop_assert_eq!(CloneBase::open_sealed(&sealed, &k, volume()).expect("open"), cb);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]

    /// F-T2: ZFS manifests of 0 to 1 MiB.
    #[test]
    fn prop_round_trip_szmn1(n in 0usize..=(1 << 20), seed in any::<u64>()) {
        let k = key();
        let m = pattern(n, seed);
        let sealed = seal_zfs_manifest(&m, &k, volume()).expect("seal");
        prop_assert_eq!(sealed.len(), n + SEALED_OVERHEAD);
        prop_assert_eq!(&sealed[..8], b"SZMN\x01\x00\x00\x00");
        let back = open_zfs_manifest(&sealed, &k, volume(), n as u32, blake3::hash(&m).as_bytes())
            .expect("open");
        prop_assert_eq!(back, m);
    }
}

// ------------------------------------------------------------------ F-T4

/// F-T4: every prefix of every sealed kind is refused, and so is the
/// object with one byte more.
#[test]
fn every_prefix_and_one_byte_more_never_open() {
    for (name, _, _, good, open) in every_sealed_kind().expect("kinds") {
        assert_eq!(open(&good, volume()), Ok(()), "{name} itself");
        for n in 0..good.len() {
            assert!(open(&good[..n], volume()).is_err(), "{name}: {n} bytes");
        }
        let mut more = good.clone();
        more.push(0);
        assert!(open(&more, volume()).is_err(), "{name}: one byte more");
        // Short of the 48 bytes of the envelope, after a good frame: the
        // envelope's refusal, not the body's.
        if name != "SZMN v1" {
            for n in 8..56 {
                assert_eq!(open(&good[..n], volume()), Err(AUTH), "{name}: {n} bytes");
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// F-T4: random bytes never open as any sealed kind.
    #[test]
    fn prop_garbage_never_opens(bytes in prop::collection::vec(any::<u8>(), 0..2048)) {
        for (name, _, _, _, open) in every_sealed_kind().expect("kinds") {
            prop_assert!(open(&bytes, volume()).is_err(), "{} opened garbage", name);
        }
    }

    /// F-T4: random bytes after a valid frame never open.
    #[test]
    fn prop_garbage_after_a_frame_never_opens(bytes in prop::collection::vec(any::<u8>(), 0..2048)) {
        for (name, magic, version, _, open) in every_sealed_kind().expect("kinds") {
            let mut b = frame(magic, version, 0, &[]);
            b.extend_from_slice(&bytes);
            prop_assert!(open(&b, volume()).is_err(), "{} opened garbage", name);
        }
    }
}

// ------------------------------------------------------------- F-T3, sealed

/// F-T3's sealed half: each of the 16 flag bits, and all of them, on
/// every sealed kind is `Flags`, before any crypto: also on an object
/// whose tag is wrong.
pub(super) fn check_each_flag_bit_refused_sealed() -> Result<(), String> {
    for (name, magic, _, good, open) in every_sealed_kind()? {
        open(&good, volume()).map_err(|e| format!("{name} with flags 0 refused: {e}"))?;
        let mut bad_tag = good.clone();
        if let Some(last) = bad_tag.last_mut() {
            *last ^= 1;
        }
        expect(
            &format!("{name}, tag broken"),
            open(&bad_tag, volume()),
            &AUTH,
        )?;
        for flags in (0..16).map(|bit| 1u16 << bit).chain([u16::MAX]) {
            let want = FormatError::Flags { magic, flags };
            let what = format!("{name} with flags {flags:#06x}");
            expect(&what, open(&with_flags(&good, flags), volume()), &want)?;
            let what = format!("{name} with flags {flags:#06x}, tag broken");
            expect(&what, open(&with_flags(&bad_tag, flags), volume()), &want)?;
        }
    }
    Ok(())
}

#[test]
fn each_flag_bit_is_refused_by_every_sealed_decoder() {
    assert_eq!(check_each_flag_bit_refused_sealed(), Ok(()));
}

// ------------------------------------------------------------------ F-T5

/// F-T5's sealed rows (the plan's §2.2): R0 a build from before M4.5d,
/// pinned by `unframe` with R0's highest version as its decoders call it;
/// R1 this build's plain decoder; R2 its sealed one. With the plain
/// decoders' refusal of a sealed superblock (R1's SSUP rows).
pub(super) fn check_version_matrix() -> Result<(), String> {
    let k = key();
    let v = volume();
    let e = |r: Result<Vec<u8>, FormatError>| r.map_err(|e| e.to_string());
    let unsupported = |got, supported| FormatError::UnsupportedVersion { got, supported };

    // SREF.
    let m = magic::REFS;
    let v1 = e(golden::refs().encode())?;
    let v2 = e(refs().seal(&k, v))?;
    let v3 = with_version(&v2, 3);
    expect("R0 SREF v2", unframe(&v2, m, 1), &unsupported(2, 1))?;
    expect("R0 SREF v3", unframe(&v3, m, 1), &unsupported(3, 1))?;
    if RefsObject::decode(&v1) != Ok(golden::refs()) {
        return Err("R1 SREF v1 not read".into());
    }
    let sealed = FormatError::SealedWherePlain {
        magic: m,
        version: 2,
    };
    expect("R1 SREF v2", RefsObject::decode(&v2), &sealed)?;
    expect("R1 SREF v3", RefsObject::decode(&v3), &unsupported(3, 2))?;
    let plain = FormatError::PlainWhereSealed {
        magic: m,
        version: 1,
    };
    expect("R2 SREF v1", SealedRefs::open(&v1, &k, v), &plain)?;
    if SealedRefs::open(&v2, &k, v) != Ok(refs()) {
        return Err("R2 SREF v2 not opened".into());
    }
    expect(
        "R2 SREF v3",
        SealedRefs::open(&v3, &k, v),
        &unsupported(3, 2),
    )?;

    // SSNP.
    let m = magic::SNAPSHOT;
    let s = snap(0xa0);
    let v1 = e(manifest().encode())?;
    let v2 = e(manifest().seal(&k, v))?;
    let v3 = with_version(&v2, 3);
    expect("R0 SSNP v2", unframe(&v2, m, 1), &unsupported(2, 1))?;
    if SnapshotManifest::decode(&v1) != Ok(manifest()) {
        return Err("R1 SSNP v1 not read".into());
    }
    let sealed = FormatError::SealedWherePlain {
        magic: m,
        version: 2,
    };
    expect("R1 SSNP v2", SnapshotManifest::decode(&v2), &sealed)?;
    expect(
        "R1 SSNP v3",
        SnapshotManifest::decode(&v3),
        &unsupported(3, 2),
    )?;
    let plain = FormatError::PlainWhereSealed {
        magic: m,
        version: 1,
    };
    expect(
        "R2 SSNP v1",
        SnapshotManifest::open_sealed(&v1, &k, v, s),
        &plain,
    )?;
    if SnapshotManifest::open_sealed(&v2, &k, v, s) != Ok(manifest()) {
        return Err("R2 SSNP v2 not opened".into());
    }
    expect(
        "R2 SSNP v3",
        SnapshotManifest::open_sealed(&v3, &k, v, s),
        &unsupported(3, 2),
    )?;

    // SCLN.
    let m = magic::CLONE_BASE;
    let v1 = e(clone_base().encode())?;
    let v2 = e(clone_base().seal(&k, v))?;
    let v3 = with_version(&v2, 3);
    expect("R0 SCLN v2", unframe(&v2, m, 1), &unsupported(2, 1))?;
    if CloneBase::decode(&v1) != Ok(clone_base()) {
        return Err("R1 SCLN v1 not read".into());
    }
    let sealed = FormatError::SealedWherePlain {
        magic: m,
        version: 2,
    };
    expect("R1 SCLN v2", CloneBase::decode(&v2), &sealed)?;
    expect("R1 SCLN v3", CloneBase::decode(&v3), &unsupported(3, 2))?;
    let plain = FormatError::PlainWhereSealed {
        magic: m,
        version: 1,
    };
    expect("R2 SCLN v1", CloneBase::open_sealed(&v1, &k, v), &plain)?;
    if CloneBase::open_sealed(&v2, &k, v) != Ok(clone_base()) {
        return Err("R2 SCLN v2 not opened".into());
    }
    expect(
        "R2 SCLN v3",
        CloneBase::open_sealed(&v3, &k, v),
        &unsupported(3, 2),
    )?;

    // The ZFS manifest: raw where plain, SZMN v1 where encrypted.
    let m = magic::ZFS_MANIFEST;
    let raw = zfs_manifest();
    let bad_magic = FormatError::BadMagic {
        expected: m,
        got: *b"a ZF",
    };
    expect("R2 raw manifest", open_zfs(&raw, v), &bad_magic)?;
    expect(
        "R2 raw, short",
        open_zfs(&raw[..7], v),
        &FormatError::Truncated,
    )?;
    // A raw manifest whose first 8 bytes happen to be SZMN v1's frame:
    // held to its own row, its length is refused before any decryption;
    // held to a row 56 bytes shorter, it fails its tag.
    let mut lookalike = b"SZMN\x01\x00\x00\x00".to_vec();
    lookalike.extend(pattern(200, 7));
    let n = lookalike.len() as u32;
    let hash = *blake3::hash(&lookalike).as_bytes();
    expect(
        "R2 raw manifest framed as SZMN v1, its own row",
        open_zfs_manifest(&lookalike, &k, v, n, &hash),
        &FormatError::Length {
            magic: m,
            version: 1,
            got: u64::from(n),
            want: u64::from(n) + 56,
        },
    )?;
    expect(
        "R2 raw manifest framed as SZMN v1, a row 56 shorter",
        open_zfs_manifest(&lookalike, &k, v, n - 56, &hash),
        &AUTH,
    )?;
    let v1 = e(seal_zfs_manifest(&raw, &k, v))?;
    if open_zfs(&v1, v) != Ok(raw.clone()) {
        return Err("R2 SZMN v1 not opened".into());
    }
    expect(
        "R2 SZMN v2",
        open_zfs(&with_version(&v1, 2), v),
        &unsupported(2, 1),
    )?;
    expect(
        "R2 SZMN v0",
        open_zfs(&with_version(&v1, 0), v),
        &FormatError::PlainWhereSealed {
            magic: m,
            version: 0,
        },
    )?;

    // SSUP, R1's rows: a plain decoder names an encrypted superblock.
    let m = magic::SUPERBLOCK;
    let v3 = frame(m, 3, 0, &[0u8; SSUP_V3_LEN - FRAME_LEN]);
    let v4 = with_version(&v3, 4);
    expect("R0 SSUP v3", unframe(&v3, m, 2), &unsupported(3, 2))?;
    expect(
        "R1 SSUP v3",
        Superblock::decode(&v3),
        &FormatError::SealedWherePlain {
            magic: m,
            version: 3,
        },
    )?;
    expect("R1 SSUP v4", Superblock::decode(&v4), &unsupported(4, 3))?;

    // SSUP, R2's rows (step d4): the sealed decoder parses a v3, then
    // `verify` (or `unlock`) takes it; it refuses a v1 or v2 as plain and
    // a v4 as unsupported, and a flag bit before anything else.
    let real = super::superblock3::created()?;
    let real4 = with_version(&real, 4);
    expect("R0 SSUP v4", unframe(&real4, m, 2), &unsupported(4, 2))?;
    expect(
        "R1 SSUP v4, real",
        Superblock::decode(&real4),
        &unsupported(4, 3),
    )?;
    let sb2 = e(golden::superblock().encode())?;
    let sb1 = with_version(&sb2, 1);
    for (name, b, version) in [("R2 SSUP v1", &sb1, 1), ("R2 SSUP v2", &sb2, 2)] {
        expect(
            name,
            UnverifiedSuperblock::parse(b),
            &FormatError::PlainWhereSealed { magic: m, version },
        )?;
    }
    if UnverifiedSuperblock::parse(&real)
        .and_then(|u| u.verify(&k, v, None))
        .is_err()
    {
        return Err("R2 SSUP v3 not read".into());
    }
    expect(
        "R2 SSUP v4",
        UnverifiedSuperblock::parse(&real4),
        &unsupported(4, 3),
    )?;
    expect(
        "R2 SSUP v3, a flag bit",
        UnverifiedSuperblock::parse(&with_flags(&real, 4)),
        &FormatError::Flags { magic: m, flags: 4 },
    )?;
    expect(
        "R2 SSUP v4, a flag bit",
        UnverifiedSuperblock::parse(&with_flags(&real4, 4)),
        &unsupported(4, 3),
    )?;

    // A flag bit, R2: `Flags` on each sealed kind (F-T3's sealed half has
    // every bit); and the version comes before the flags.
    for (name, magic, version, good, open) in every_sealed_kind()? {
        let flagged = with_flags(&good, 0x0004);
        expect(
            &format!("R2 {name}, a flag bit"),
            open(&flagged, v),
            &FormatError::Flags { magic, flags: 4 },
        )?;
        expect(
            &format!("R2 {name} v+1, a flag bit"),
            open(&with_version(&flagged, version + 1), v),
            &unsupported(version + 1, version),
        )?;
    }
    Ok(())
}

#[test]
fn version_matrix() {
    assert_eq!(check_version_matrix(), Ok(()));
}

// ------------------------------------------------------------------ F-T8

/// F-T8's sealed half: every sealed kind sealed for X and opened as Y
/// fails its tag, whatever its body says of its volume.
#[test]
fn the_volume_is_the_readers() {
    for (name, _, _, good, open) in every_sealed_kind().expect("kinds") {
        assert_eq!(open(&good, other()), Err(AUTH), "{name} opened as Y");
    }
    use skyzfs_crypt::ObjectKind;
    // A manifest of Y's, sealed for X: refused as Y by its tag.
    let mut m = manifest();
    m.vol_id = other();
    let body = postcard::to_allocvec(&m).expect("body");
    let b = raw_seal(
        magic::SNAPSHOT,
        2,
        0,
        ObjectKind::SkyNbdManifest,
        id(0x60),
        &body,
    );
    assert_eq!(
        SnapshotManifest::open_sealed(&b, &key(), other(), m.snap_id),
        Err(AUTH)
    );
    // The same body sealed for Y opens as Y.
    let b = raw_seal(
        magic::SNAPSHOT,
        2,
        0,
        ObjectKind::SkyNbdManifest,
        id(0x70),
        &body,
    );
    assert_eq!(
        SnapshotManifest::open_sealed(&b, &key(), other(), m.snap_id),
        Ok(m)
    );
    assert_eq!(crypt_id(volume()), id(0x60));
    assert_eq!(crypt_id(other()), id(0x70));
}

// ------------------------------------------------------------------ F-T9

/// F-T9: each postcard body sealed with one byte after it is `Trailing`.
pub(super) fn check_trailing_refused() -> Result<(), String> {
    use skyzfs_crypt::ObjectKind;
    let k = key();
    let v = volume();
    let plus = |mut b: Vec<u8>| {
        b.push(0);
        b
    };
    let r = refs();
    let body = plus(postcard::to_allocvec(&(&r.rows, r.seq)).map_err(|e| e.to_string())?);
    let b = raw_seal(magic::REFS, 2, 0, ObjectKind::Refs, id(0x60), &body);
    let trailing = |magic| FormatError::Trailing { magic, extra: 1 };
    expect(
        "SREF v2",
        SealedRefs::open(&b, &k, v),
        &trailing(magic::REFS),
    )?;

    let m = manifest();
    let body = plus(postcard::to_allocvec(&m).map_err(|e| e.to_string())?);
    let b = raw_seal(
        magic::SNAPSHOT,
        2,
        0,
        ObjectKind::SkyNbdManifest,
        id(0x60),
        &body,
    );
    expect(
        "SSNP v2",
        SnapshotManifest::open_sealed(&b, &k, v, m.snap_id),
        &trailing(magic::SNAPSHOT),
    )?;

    let cb = clone_base();
    let body = plus(postcard::to_allocvec(&cb).map_err(|e| e.to_string())?);
    let b = raw_seal(
        magic::CLONE_BASE,
        2,
        0,
        ObjectKind::CloneBase,
        id(0x60),
        &body,
    );
    expect(
        "SCLN v2",
        CloneBase::open_sealed(&b, &k, v),
        &trailing(magic::CLONE_BASE),
    )?;
    Ok(())
}

#[test]
fn a_sealed_body_with_bytes_after_it_is_refused() {
    assert_eq!(check_trailing_refused(), Ok(()));
}

// ----------------------------------------------------------------- F-T10

/// F-T10: a sealed manifest names its snapshot and its volume, and the
/// reader holds it to both.
pub(super) fn check_ssnp2_names_its_snapshot_and_volume() -> Result<(), String> {
    use skyzfs_crypt::ObjectKind;
    let k = key();
    let v = volume();
    let a = manifest();
    let sealed_a = a.seal(&k, v).map_err(|e| e.to_string())?;
    // A's manifest found at B's key.
    expect(
        "A's manifest at B's key",
        SnapshotManifest::open_sealed(&sealed_a, &k, v, snap(0xc0)),
        &FormatError::Mismatch {
            magic: magic::SNAPSHOT,
            what: "snapshot id is not the one asked",
        },
    )?;
    // A body that names another volume, sealed by the key's holder for
    // this one.
    let mut m = manifest();
    m.vol_id = other();
    let body = postcard::to_allocvec(&m).map_err(|e| e.to_string())?;
    let b = raw_seal(
        magic::SNAPSHOT,
        2,
        0,
        ObjectKind::SkyNbdManifest,
        id(0x60),
        &body,
    );
    expect(
        "a body of another volume",
        SnapshotManifest::open_sealed(&b, &k, v, m.snap_id),
        &FormatError::Mismatch {
            magic: magic::SNAPSHOT,
            what: "volume id is not the reader's",
        },
    )?;
    if SnapshotManifest::open_sealed(&sealed_a, &k, v, a.snap_id) != Ok(a) {
        return Err("A's manifest at A's key not opened".into());
    }
    Ok(())
}

#[test]
fn ssnp2_names_its_snapshot_and_volume() {
    assert_eq!(check_ssnp2_names_its_snapshot_and_volume(), Ok(()));
}

/// The seal does not write what the open refuses: a manifest of another
/// volume.
#[test]
fn ssnp2_seal_refuses_another_volumes_manifest() {
    let mut m = manifest();
    m.vol_id = other();
    assert!(matches!(
        m.seal(&key(), volume()),
        Err(FormatError::Mismatch {
            magic: magic::SNAPSHOT,
            ..
        })
    ));
}

// ----------------------------------------------------------------- F-T11

/// F-T11: a ZFS manifest is held to its snapshot's row: its length
/// before any decryption, its hash after.
pub(super) fn check_szmn_is_held_to_its_row() -> Result<(), String> {
    let k = key();
    let v = volume();
    let e = |r: Result<Vec<u8>, FormatError>| r.map_err(|e| e.to_string());
    let a = pattern(4000, 1);
    let b = pattern(4000, 2);
    let (len, hash_a, hash_b) = (
        a.len() as u32,
        *blake3::hash(&a).as_bytes(),
        *blake3::hash(&b).as_bytes(),
    );
    let sealed_a = e(seal_zfs_manifest(&a, &k, v))?;
    let sealed_b = e(seal_zfs_manifest(&b, &k, v))?;
    // A row of L + 1: `Length`, before any decryption (the tag broken as
    // well changes nothing).
    let length = FormatError::Length {
        magic: magic::ZFS_MANIFEST,
        version: 1,
        got: u64::from(len) + 56,
        want: u64::from(len) + 57,
    };
    expect(
        "a row of L + 1",
        open_zfs_manifest(&sealed_a, &k, v, len + 1, &hash_a),
        &length,
    )?;
    let mut broken = sealed_a.clone();
    if let Some(last) = broken.last_mut() {
        *last ^= 1;
    }
    expect(
        "a row of L + 1, the tag broken",
        open_zfs_manifest(&broken, &k, v, len + 1, &hash_a),
        &length,
    )?;
    expect(
        "the row's length, the tag broken",
        open_zfs_manifest(&broken, &k, v, len, &hash_a),
        &AUTH,
    )?;
    // Another hash.
    let mismatch = FormatError::Mismatch {
        magic: magic::ZFS_MANIFEST,
        what: "manifest's hash is not its row's",
    };
    expect(
        "a row with another hash",
        open_zfs_manifest(&sealed_a, &k, v, len, &[0u8; 32]),
        &mismatch,
    )?;
    // Two sealed manifests of one volume swapped.
    expect(
        "A at B's row",
        open_zfs_manifest(&sealed_a, &k, v, len, &hash_b),
        &mismatch,
    )?;
    expect(
        "B at A's row",
        open_zfs_manifest(&sealed_b, &k, v, len, &hash_a),
        &mismatch,
    )?;
    if open_zfs_manifest(&sealed_a, &k, v, len, &hash_a) != Ok(a) {
        return Err("A at its own row not opened".into());
    }
    Ok(())
}

#[test]
fn szmn_is_held_to_its_row() {
    assert_eq!(check_szmn_is_held_to_its_row(), Ok(()));
}

/// F-T11: a manifest of 1 MiB, the most a row may name, round-trips in
/// 1 MiB + 56 bytes.
#[test]
fn szmn_of_one_mib_round_trips() {
    let k = key();
    let m = pattern(1 << 20, 3);
    let sealed = seal_zfs_manifest(&m, &k, volume()).expect("seal");
    assert_eq!(sealed.len(), (1 << 20) + 56);
    let back = open_zfs_manifest(&sealed, &k, volume(), 1 << 20, blake3::hash(&m).as_bytes())
        .expect("open");
    assert_eq!(back, m);
}

// ----------------------------------------------------------------- F-T12

/// F-T12: two clones of one lineage (one key) share no object: C1's
/// refs, base, SkyNBD manifest and ZFS manifest at C2's keys each fail
/// their tag; and a base that names its own clone is refused.
pub(super) fn check_a_lineages_clones_do_not_share_objects() -> Result<(), String> {
    use skyzfs_crypt::ObjectKind;
    let k = key();
    let (c1, c2) = (volume(), other());
    let e = |r: Result<Vec<u8>, FormatError>| r.map_err(|e| e.to_string());
    let r = e(refs().seal(&k, c1))?;
    expect("C1's refs at C2", SealedRefs::open(&r, &k, c2), &AUTH)?;
    let b = e(clone_base().seal(&k, c1))?;
    expect("C1's base at C2", CloneBase::open_sealed(&b, &k, c2), &AUTH)?;
    let m = e(manifest().seal(&k, c1))?;
    expect(
        "C1's SkyNBD manifest at C2",
        SnapshotManifest::open_sealed(&m, &k, c2, snap(0xa0)),
        &AUTH,
    )?;
    let z = e(seal_zfs_manifest(&zfs_manifest(), &k, c1))?;
    expect("C1's ZFS manifest at C2", open_zfs(&z, c2), &AUTH)?;

    // A base that names its own clone, sealed by the key's holder.
    let own = CloneBase {
        base_vol: c1,
        ..clone_base()
    };
    let body = postcard::to_allocvec(&own).map_err(|e| e.to_string())?;
    let b = raw_seal(
        magic::CLONE_BASE,
        2,
        0,
        ObjectKind::CloneBase,
        id(0x60),
        &body,
    );
    expect(
        "a base of its own clone",
        CloneBase::open_sealed(&b, &k, c1),
        &FormatError::Mismatch {
            magic: magic::CLONE_BASE,
            what: "base is its own volume",
        },
    )?;
    Ok(())
}

#[test]
fn a_lineages_clones_do_not_share_objects() {
    assert_eq!(check_a_lineages_clones_do_not_share_objects(), Ok(()));
}

/// The seal does not write what the open refuses: a base of itself.
#[test]
fn scln2_seal_refuses_a_base_of_itself() {
    let own = CloneBase {
        base_vol: volume(),
        ..clone_base()
    };
    assert!(matches!(
        own.seal(&key(), volume()),
        Err(FormatError::Mismatch {
            magic: magic::CLONE_BASE,
            ..
        })
    ));
}

// ----------------------------------------------------------------- F-T13

/// F-T13: `seq` 0 is refused at open, `next_seq` refuses to pass
/// `u64::MAX`, and two seals of one body differ in salt and ciphertext
/// under the real header.
pub(super) fn check_sref2_seq_rules() -> Result<(), String> {
    use skyzfs_crypt::ObjectKind;
    let k = key();
    let v = volume();
    let zero = SealedRefs { seq: 0, ..refs() };
    let field = |what| FormatError::Field {
        magic: magic::REFS,
        what,
    };
    expect("seal of seq 0", zero.seal(&k, v), &field("seq is 0"))?;
    let body = postcard::to_allocvec(&(&zero.rows, 0u64)).map_err(|e| e.to_string())?;
    let b = raw_seal(magic::REFS, 2, 0, ObjectKind::Refs, id(0x60), &body);
    expect(
        "open of seq 0",
        SealedRefs::open(&b, &k, v),
        &field("seq is 0"),
    )?;

    let at = |seq| SealedRefs { seq, ..refs() }.next_seq();
    if at(1) != Ok(2) || at(300) != Ok(301) || at(u64::MAX - 1) != Ok(u64::MAX) {
        return Err(format!(
            "next_seq: {:?} {:?} {:?}",
            at(1),
            at(300),
            at(u64::MAX - 1)
        ));
    }
    expect(
        "next_seq at u64::MAX",
        at(u64::MAX),
        &field("seq would pass u64::MAX"),
    )?;

    let one = refs().seal(&k, v).map_err(|e| e.to_string())?;
    let two = refs().seal(&k, v).map_err(|e| e.to_string())?;
    if one[..8] != [0x53, 0x52, 0x45, 0x46, 0x02, 0x00, 0x00, 0x00] || one[..8] != two[..8] {
        return Err(format!("headers {:02x?} {:02x?}", &one[..8], &two[..8]));
    }
    if one[8..40] == two[8..40] {
        return Err("two seals with one salt".into());
    }
    if one[40..] == two[40..] {
        return Err("two seals with one ciphertext".into());
    }
    Ok(())
}

#[test]
fn sref2_seq_rules() {
    assert_eq!(check_sref2_seq_rules(), Ok(()));
}
