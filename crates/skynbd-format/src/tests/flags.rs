//! F-T3 `each_flag_bit_is_refused_by_every_decoder` (the formats plan's
//! §2.3 and §4.1), `unframe_strict`'s order of refusals, and the words
//! and constants M4.5d adds. The sealed kinds' half of F-T3 is in
//! `sealed` (d3) and, for SSUP v3, with its decoder (d4).

use super::golden;
use crate::*;

/// A decoder of this crate, reduced to "did it take the bytes".
type Decoder = fn(&[u8]) -> Result<(), FormatError>;

/// A plain kind: its name, its magic, its bytes with flags 0, its
/// decoder.
type Kind = (&'static str, [u8; 4], Vec<u8>, Decoder);

fn v1_superblock() -> Vec<u8> {
    #[derive(Serialize)]
    struct V1 {
        vol_id: VolumeId,
        size: u64,
        format_major: u16,
        created_at_ms: u64,
    }
    let body = postcard::to_allocvec(&V1 {
        vol_id: VolumeId(ulid::Ulid::from(9u128)),
        size: 4 << 30,
        format_major: 1,
        created_at_ms: 42,
    })
    .expect("v1 body");
    frame(magic::SUPERBLOCK, 1, 0, &body)
}

fn v1_commit() -> Vec<u8> {
    #[derive(Serialize)]
    struct V1 {
        vol_id: VolumeId,
        parent: Option<CommitHash>,
        shard_index: NodeHash,
        segments: Vec<SegmentMeta>,
        flush_seq: u64,
        created_at_ms: u64,
        kind: CommitKind,
        group: Option<u64>,
    }
    let body = postcard::to_allocvec(&V1 {
        vol_id: VolumeId(ulid::Ulid::from(11u128)),
        parent: None,
        shard_index: [4u8; 32],
        segments: vec![],
        flush_seq: 9,
        created_at_ms: 42,
        kind: CommitKind::Flush,
        group: None,
    })
    .expect("v1 body");
    frame(magic::COMMIT, 1, 0, &body)
}

/// Every plain kind.
fn every_plain_kind() -> Result<Vec<Kind>, String> {
    let enc = |r: Result<Vec<u8>, FormatError>| r.map_err(|e| e.to_string());
    Ok(vec![
        (
            "Commit v2",
            magic::COMMIT,
            enc(golden::commit().encode())?,
            |b| Commit::decode(b).map(drop),
        ),
        ("Commit v1", magic::COMMIT, v1_commit(), |b| {
            Commit::decode(b).map(drop)
        }),
        (
            "Node leaf",
            magic::NODE,
            enc(golden::leaf().encode())?,
            |b| Node::decode(b).map(drop),
        ),
        (
            "Node internal",
            magic::NODE,
            enc(golden::internal().encode())?,
            |b| Node::decode(b).map(drop),
        ),
        (
            "Node shard index",
            magic::NODE,
            enc(golden::shard_index().encode())?,
            |b| Node::decode(b).map(drop),
        ),
        (
            "Superblock v2",
            magic::SUPERBLOCK,
            enc(golden::superblock().encode())?,
            |b| Superblock::decode(b).map(drop),
        ),
        ("Superblock v1", magic::SUPERBLOCK, v1_superblock(), |b| {
            Superblock::decode(b).map(drop)
        }),
        (
            "SnapshotManifest",
            magic::SNAPSHOT,
            enc(golden::manifest().encode())?,
            |b| SnapshotManifest::decode(b).map(drop),
        ),
        (
            "CloneBase",
            magic::CLONE_BASE,
            enc(golden::clone_base().encode())?,
            |b| CloneBase::decode(b).map(drop),
        ),
        (
            "RefsObject",
            magic::REFS,
            enc(golden::refs().encode())?,
            |b| RefsObject::decode(b).map(drop),
        ),
        ("emap header end", magic::EMAP, enc(golden::emap())?, |b| {
            emap_header_end(b).map(drop)
        }),
        ("emap header", magic::EMAP, enc(golden::emap())?, |b| {
            decode_emap_header(b).map(drop)
        }),
    ])
}

/// F-T3's property: each of the 16 flag bits, and all of them, on every
/// plain kind, is `Flags` with the object's magic and the flags read;
/// and the same bytes with flags 0 decode.
pub(super) fn check_each_flag_bit_refused() -> Result<(), String> {
    for (name, magic, good, decode) in every_plain_kind()? {
        decode(&good).map_err(|e| format!("{name} with flags 0 refused: {e}"))?;
        let bits = (0..16).map(|bit| 1u16 << bit).chain([u16::MAX]);
        for flags in bits {
            let mut bad = good.clone();
            bad[6..8].copy_from_slice(&flags.to_le_bytes());
            match decode(&bad) {
                Err(FormatError::Flags { magic: m, flags: f }) if m == magic && f == flags => {}
                other => return Err(format!("{name} with flags {flags:#06x}: {other:?}")),
            }
        }
    }
    Ok(())
}

#[test]
fn each_flag_bit_is_refused_by_every_decoder() {
    assert_eq!(check_each_flag_bit_refused(), Ok(()));
}

/// `unframe_strict` gives the version and the body of a frame with
/// flags 0, at every version up to the one given.
#[test]
fn unframe_strict_returns_the_version_and_the_body() {
    for version in 0..=3u16 {
        let framed = frame(magic::REFS, version, 0, b"body");
        assert_eq!(
            unframe_strict(&framed, magic::REFS, 3),
            Ok((version, &b"body"[..]))
        );
    }
    let empty = frame(magic::REFS, 1, 0, &[]);
    assert_eq!(unframe_strict(&empty, magic::REFS, 1), Ok((1, &[][..])));
}

/// The order of the refusals (the plan's §1.1): length, magic, version,
/// and only then the flags. A frame wrong in several ways gets the
/// first.
#[test]
fn unframe_strict_refuses_in_order() {
    let framed = frame(magic::SUPERBLOCK, 2, 4, b"x");
    assert_eq!(
        unframe_strict(&framed[..7], magic::SUPERBLOCK, 2),
        Err(FormatError::Truncated)
    );
    assert_eq!(
        unframe_strict(&framed, magic::REFS, 2),
        Err(FormatError::BadMagic {
            expected: magic::REFS,
            got: magic::SUPERBLOCK
        })
    );
    assert_eq!(
        unframe_strict(&framed, magic::SUPERBLOCK, 1),
        Err(FormatError::UnsupportedVersion {
            got: 2,
            supported: 1
        })
    );
    assert_eq!(
        unframe_strict(&framed, magic::SUPERBLOCK, 2),
        Err(FormatError::Flags {
            magic: magic::SUPERBLOCK,
            flags: 4
        })
    );
    // A frame alone, flags set: refused for its flags, not taken as an
    // empty body.
    let bare = frame(magic::NODE, 1, 0x8000, &[]);
    assert_eq!(
        unframe_strict(&bare, magic::NODE, 1),
        Err(FormatError::Flags {
            magic: magic::NODE,
            flags: 0x8000
        })
    );
}

/// `unframe` keeps returning the flags it read: `skynbd-stream` reads
/// its own frame with it.
#[test]
fn unframe_still_returns_the_flags() {
    let framed = frame(magic::DIFF_STREAM, 1, 0x0102, b"b");
    assert_eq!(
        unframe(&framed, magic::DIFF_STREAM, 1),
        Ok((0x0102, &b"b"[..]))
    );
}

/// The words of the new refusals, as the plan's §2.1 proposes them.
#[test]
fn the_new_refusals_say_what_they_refuse() {
    let words = [
        (
            FormatError::Flags {
                magic: magic::SUPERBLOCK,
                flags: 4,
            },
            "unknown flags 0x0004 in an SSUP object",
        ),
        (
            FormatError::SealedWherePlain {
                magic: magic::SUPERBLOCK,
                version: 3,
            },
            "an encrypted SSUP v3 object where a plain volume's is expected",
        ),
        (
            FormatError::PlainWhereSealed {
                magic: magic::REFS,
                version: 1,
            },
            "a plain SREF v1 object where an encrypted volume's is expected",
        ),
        (
            FormatError::Length {
                magic: magic::SUPERBLOCK,
                version: 3,
                got: 1130,
                want: 1131,
            },
            "an SSUP v3 object of 1130 bytes; it is 1131",
        ),
        (
            FormatError::Trailing {
                magic: magic::REFS,
                extra: 3,
            },
            "3 bytes after an SREF object's body",
        ),
        (
            FormatError::Field {
                magic: magic::SUPERBLOCK,
                what: "empty slot position holds bytes",
            },
            "an SSUP object's empty slot position holds bytes",
        ),
        (
            FormatError::Mismatch {
                magic: magic::SNAPSHOT,
                what: "snapshot id is not the one asked",
            },
            "an SSNP object's snapshot id is not the one asked",
        ),
        (
            FormatError::Crypt(skyzfs_crypt::CryptError::Auth(
                skyzfs_crypt::AuthKind::Object,
            )),
            "a sealed object failed its authentication",
        ),
    ];
    for (err, said) in words {
        assert_eq!(err.to_string(), said);
    }
}

#[test]
fn the_new_constants() {
    assert_eq!(SEALED_OVERHEAD, 56, "frame 8, salt 32, tag 16");
    assert_eq!(SSUP_V3_LEN, 1131, "99 fixed, 8 positions of 125, MAC 32");
    assert_eq!(SSUP_V3_LEN, 99 + 8 * 125 + 32);
    assert_eq!(&magic::ZFS_MANIFEST, b"SZMN");
}
