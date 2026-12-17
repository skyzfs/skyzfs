//! F-T16 `plain_bytes_do_not_change` (the formats plan's §3.1 and §4.1):
//! the bytes every plain kind encodes to, as a build of `main` before
//! M4.5d wrote them. M4.5d changes no plain encoding; a plain object
//! written before it must decode after it to the same value, and one
//! written after it must be the same bytes.

use crate::*;
use skynbd_types::DataRef;

pub(super) fn superblock() -> Superblock {
    Superblock {
        vol_id: VolumeId(ulid::Ulid::from_parts(0x0193_0000_0001, 0x2222)),
        size: 4 << 30,
        format_major: 1,
        created_at_ms: 1_753_000_000_000,
        shard_bytes: 64 << 20,
    }
}

pub(super) fn refs() -> RefsObject {
    RefsObject {
        refs: vec![
            ("head".into(), [0x11; 32], 7),
            ("snap/nightly".into(), [0x22; 32], 1),
        ],
        pins: vec![("snap/nightly".into(), "clone:c1".into())],
        meta: vec![("skyzfs/snap/t".into(), vec![1, 2, 3, 0xff])],
        owner: Some(("node-a:0123".into(), 3, 1_753_000_030_000)),
    }
}

pub(super) fn manifest() -> SnapshotManifest {
    SnapshotManifest {
        snap_id: SnapId(ulid::Ulid::from_parts(9, 9)),
        vol_id: VolumeId(ulid::Ulid::from_parts(1, 1)),
        ref_name: "snap/nightly".into(),
        commit: [7u8; 32],
        parent_snap: Some(SnapId(ulid::Ulid::from_parts(8, 8))),
        kind: SnapKind::Manual,
        created_at_ms: 1_753_000_000_000,
    }
}

pub(super) fn clone_base() -> CloneBase {
    CloneBase {
        base_vol: VolumeId(ulid::Ulid::from_parts(4, 4)),
        base_commit: [5u8; 32],
        created_at_ms: 1_753_000_000_000,
    }
}

pub(super) fn commit() -> Commit {
    Commit {
        vol_id: VolumeId(ulid::Ulid::from_parts(1, 2)),
        parent: Some([3u8; 32]),
        shard_index: [4u8; 32],
        segments: vec![SegmentMeta {
            id: SegmentId(ulid::Ulid::from_parts(5, 6)),
            len: 8 << 20,
            blake3: [7u8; 32],
        }],
        flush_seq: 42,
        created_at_ms: 1_700_000_000_000,
        kind: CommitKind::Checkpoint,
        group: Some(77),
        epoch: 3,
    }
}

pub(super) fn leaf() -> Node {
    Node::Leaf(vec![
        ExtentEnc {
            gap: 0,
            len: 4096,
            target: Target::Data(DataRef::Seg {
                segment: SegmentId(ulid::Ulid::from_parts(1, 0)),
                offset: 512,
            }),
        },
        ExtentEnc {
            gap: 8192,
            len: 1024,
            target: Target::Zero,
        },
        ExtentEnc {
            gap: 0,
            len: 512,
            target: Target::Data(DataRef::Cas {
                hash: [9u8; 32],
                offset: 4096,
            }),
        },
    ])
}

pub(super) fn internal() -> Node {
    Node::Internal(vec![(0, [1u8; 32]), (1 << 30, [2u8; 32])])
}

pub(super) fn shard_index() -> Node {
    Node::ShardIndex(vec![Some([3u8; 32]), None, Some([4u8; 32])])
}

pub(super) fn emap() -> Result<Vec<u8>, FormatError> {
    encode_emap(
        [9u8; 32],
        1 << 30,
        vec![
            EmapObj::Seg(SegmentId(ulid::Ulid::from_parts(1, 1))),
            EmapObj::Cas([7u8; 32]),
        ],
        vec![
            Some(EmapShard {
                gap: vec![0, 4096],
                len: vec![4096, 8192],
                target: vec![0, EMAP_ZERO],
                offset: vec![0, 0],
            }),
            None,
            Some(EmapShard {
                gap: vec![512],
                len: vec![512],
                target: vec![1],
                offset: vec![65536],
            }),
        ],
    )
}

pub(super) fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Bytes from a build of `main` at aa4b2057, before M4.5d.
const SUPERBLOCK: &str = "53535550020000001a30314a433030303030313030303030303030303030303038483280808080100180f4c4b7823380808020";
const REFS: &str = "53524546010000000204686561641111111111111111111111111111111111111111111111111111111111111111070c736e61702f6e696768746c79222222222222222222222222222222222222222222222222222222222222222201010c736e61702f6e696768746c7908636c6f6e653a6331010d736b797a66732f736e61702f7404010203ff010b6e6f64652d613a3031323303b0dec6b78233";
const MANIFEST: &str = "53534e50010000001a30303030303030303039303030303030303030303030303030391a30303030303030303031303030303030303030303030303030310c736e61702f6e696768746c790707070707070707070707070707070707070707070707070707070707070707011a30303030303030303038303030303030303030303030303030380080f4c4b78233";
const CLONE_BASE: &str = "53434c4e010000001a3030303030303030303430303030303030303030303030303034050505050505050505050505050505050505050505050505050505050505050580f4c4b78233";
const COMMIT: &str = "53434d54020000001a30303030303030303031303030303030303030303030303030320103030303030303030303030303030303030303030303030303030303030303030404040404040404040404040404040404040404040404040404040404040404011a30303030303030303035303030303030303030303030303030368080800407070707070707070707070707070707070707070707070707070707070707072a80d095ffbc3101014d03";
const LEAF: &str = "534e4f4401000000000300802000001a303030303030303030313030303030303030303030303030303080048040800801008004000109090909090909090909090909090909090909090909090909090909090909098020";
const INTERNAL: &str = "534e4f4401000000010200010101010101010101010101010101010101010101010101010101010101010180808080040202020202020202020202020202020202020202020202020202020202020202";
const SHARD_INDEX: &str = "534e4f4401000000020301030303030303030303030303030303030303030303030303030303030303030300010404040404040404040404040404040404040404040404040404040404040404";
const EMAP: &str = "53454d50010000006a0000000909090909090909090909090909090909090909090909090909090909090909808080800402001a30303030303030303031303030303030303030303030303030310107070707070707070707070707070707070707070707070707070707070707070300130000130c0200802002802080400200ffffffff0f020000018004018004010101808004";

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("golden hex"))
        .collect()
}

/// `value` encodes to `golden`, and `golden` decodes to `value`.
fn pinned<T: Codec + PartialEq + std::fmt::Debug>(name: &str, value: &T, golden: &str) {
    assert_eq!(
        hex(&value.encode().expect("encode")),
        golden,
        "{name}: the plain encoding changed"
    );
    assert_eq!(
        &T::decode(&unhex(golden)).expect("decode"),
        value,
        "{name}: the golden bytes decode to another value"
    );
}

#[test]
fn plain_bytes_do_not_change() {
    pinned("Superblock v2", &superblock(), SUPERBLOCK);
    pinned("RefsObject", &refs(), REFS);
    pinned("SnapshotManifest", &manifest(), MANIFEST);
    pinned("CloneBase", &clone_base(), CLONE_BASE);
    pinned("Commit v2", &commit(), COMMIT);
    pinned("Node leaf", &leaf(), LEAF);
    pinned("Node internal", &internal(), INTERNAL);
    pinned("Node shard index", &shard_index(), SHARD_INDEX);

    let emap_bytes = emap().expect("encode emap");
    assert_eq!(hex(&emap_bytes), EMAP, "emap: the plain encoding changed");
    let golden = unhex(EMAP);
    let header = decode_emap_header(&golden).expect("emap header");
    assert_eq!(header.commit, [9u8; 32]);
    assert_eq!(header.shard_bytes, 1 << 30);
    assert_eq!(header.shards.len(), 3);
    let start = emap_header_end(&golden).expect("emap header end");
    let (off, len) = header.shards[2];
    let blob = &golden[start + off as usize..start + (off + len) as usize];
    assert_eq!(decode_emap_shard(blob).expect("shard").offset, vec![65536]);
}
