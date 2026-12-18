//! How segments are read (M4.5b, the encryption design's §1 and §3.4).
//!
//! - Segment bytes are read only through `Engine::read` (the design's §1:
//!   the frames of an encrypted segment are opened in one place, called
//!   from there). Every other path of the engine reads no segment: the
//!   closure walks of fsck and GC probe segments for existence, and the
//!   rest reads commits, nodes, refs and emaps. The one exception is an
//!   encrypted volume's segment PUT that is answered 412 (M4.5e step e3):
//!   it reads the object there whole and compares it with the bytes it
//!   sent, and never opens it. Pinned two ways: every public path of the
//!   engine but `read` runs over a store that counts segment GETs and
//!   counts none (but that exception's one), and the places in the
//!   workspace's code that name a segment's key are a list, which a new
//!   one must join on purpose.
//! - A segment cut short in the store reads as an error where the tree
//!   points past the cut, and never as other bytes: the store clamps a
//!   range that ends past an object (the one contract of every store,
//!   `skynbd_store::conformance::exercise_ranges_past_the_end`), and
//!   `Engine::read` refuses a short answer.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use bytes::Bytes;
use skynbd_engine::maintenance::emap_extents;
use skynbd_engine::{
    commit_extents, fsck, has_history, keys, volume_size, Encryption, Engine, EngineConfig,
    EngineError,
};
use skynbd_format::{CommitKind, NewSuperblock, Superblock};
use skynbd_refs::{MemoryRefStore, ObjectRefStore, RefStore};
use skynbd_store::{FaultOp, FaultStore, MemoryStore, ObjectStore, Precondition, StoreError};
use skynbd_types::VolumeId;
use skyzfs_crypt::{
    make_passphrase_slot, CryptError, FrameSize, Kdf, KeyId, LineageKey, Passphrase, Slot,
    SlotParams, SlotPosition, Suite, VolumeKey, KDF_OUT_LEN, SALT_LEN, SLOT_POSITIONS,
};

const KIB: u64 = 1024;

fn cfg() -> EngineConfig {
    EngineConfig {
        shard_bytes: 64 * KIB,
        ..EngineConfig::default()
    }
}

fn pattern(len: usize, seed: u8) -> Vec<u8> {
    (0..len).map(|i| seed.wrapping_add(i as u8)).collect()
}

/// The keys of the volume's segments.
async fn segments(store: &MemoryStore, vol: VolumeId) -> Vec<String> {
    store
        .list(&format!("{}seg/", keys::volume_prefix(vol)))
        .await
        .unwrap()
}

#[tokio::test]
async fn a_segment_cut_short_reads_as_an_error_and_never_as_other_bytes() {
    let store = MemoryStore::new();
    let refs: Arc<dyn RefStore> = Arc::new(MemoryRefStore::new());
    let vol = VolumeId(ulid::Ulid::from(0x5e9u128));
    let data = pattern(8192, 3);
    let mut e = Engine::create_volume(store.clone(), Arc::clone(&refs), vol, 64 * KIB, cfg())
        .await
        .unwrap();
    e.write(0, &data).unwrap();
    e.commit(CommitKind::Flush).await.unwrap();
    let seg = segments(&store, vol).await;
    assert_eq!(seg.len(), 1, "{seg:?}");
    let whole = store.get(&seg[0], None).await.unwrap();

    // Cut inside the second block: the first reads, the second does not.
    store.put(&seg[0], whole.slice(..4096 + 100)).await.unwrap();
    let e = Engine::open(store.clone(), Arc::clone(&refs), vol, cfg())
        .await
        .unwrap();
    assert_eq!(e.read(0, 4096).await.unwrap(), data[..4096]);
    let past = e.read(0, 8192).await;
    assert!(
        matches!(past, Err(EngineError::Corrupt(ref why)) if why.contains("short ranged read")),
        "{past:?}"
    );
    let past = e.read(4096, 4096).await;
    assert!(matches!(past, Err(EngineError::Corrupt(_))), "{past:?}");

    // Cut at the second block's start: a range that starts at the end.
    store.put(&seg[0], whole.slice(..4096)).await.unwrap();
    let e = Engine::open(store.clone(), Arc::clone(&refs), vol, cfg())
        .await
        .unwrap();
    let past = e.read(4096, 4096).await;
    assert!(
        matches!(past, Err(EngineError::Store(StoreError::BadRange { .. }))),
        "{past:?}"
    );

    // Whole again, it reads.
    store.put(&seg[0], Bytes::clone(&whole)).await.unwrap();
    let e = Engine::open(store, refs, vol, cfg()).await.unwrap();
    assert_eq!(e.read(0, 8192).await.unwrap(), data);
}

/// A store that counts the GETs of segments, whole or ranged, and the
/// whole ones apart; over a fault store, so that a PUT's reply can be
/// lost.
#[derive(Clone)]
struct SegGets {
    inner: FaultStore<MemoryStore>,
    gets: Arc<AtomicU64>,
    whole: Arc<AtomicU64>,
}

impl Default for SegGets {
    fn default() -> Self {
        Self {
            inner: FaultStore::new(MemoryStore::new()),
            gets: Arc::default(),
            whole: Arc::default(),
        }
    }
}

impl SegGets {
    fn note(&self, key: &str, whole: bool) {
        if key.contains("/seg/") {
            self.gets.fetch_add(1, Ordering::SeqCst);
            if whole {
                self.whole.fetch_add(1, Ordering::SeqCst);
            }
        }
    }

    fn count(&self) -> u64 {
        self.gets.load(Ordering::SeqCst)
    }

    fn whole(&self) -> u64 {
        self.whole.load(Ordering::SeqCst)
    }
}

#[async_trait::async_trait]
impl ObjectStore for SegGets {
    async fn put(&self, key: &str, data: Bytes) -> skynbd_store::Result<()> {
        self.inner.put(key, data).await
    }
    async fn get(&self, key: &str, range: Option<Range<u64>>) -> skynbd_store::Result<Bytes> {
        self.note(key, range.is_none());
        self.inner.get(key, range).await
    }
    async fn exists(&self, key: &str) -> skynbd_store::Result<bool> {
        self.inner.exists(key).await
    }
    async fn list(&self, prefix: &str) -> skynbd_store::Result<Vec<String>> {
        self.inner.list(prefix).await
    }
    async fn delete(&self, key: &str) -> skynbd_store::Result<()> {
        self.inner.delete(key).await
    }
    async fn list_with_mtime(
        &self,
        prefix: &str,
    ) -> skynbd_store::Result<Vec<(String, Option<u64>)>> {
        self.inner.list_with_mtime(prefix).await
    }
    async fn get_versioned(&self, key: &str) -> skynbd_store::Result<(Bytes, String)> {
        self.note(key, true);
        self.inner.get_versioned(key).await
    }
    async fn put_if(
        &self,
        key: &str,
        data: Bytes,
        pre: Precondition,
    ) -> skynbd_store::Result<String> {
        self.inner.put_if(key, data, pre).await
    }
}

/// Every public path of the engine but `read`, on a volume and its clone
/// with segments in the store, GETs no segment; `read` does (the
/// control), its own and, through the clone, its base's.
#[tokio::test]
async fn no_path_but_read_gets_a_segment() {
    let store = SegGets::default();
    let refs = MemoryRefStore::new();
    let vol = VolumeId(ulid::Ulid::from(0x5e1u128));
    let cfg = EngineConfig {
        segment_max_bytes: 4 * KIB,
        shard_bytes: 64 * KIB,
        ..EngineConfig::default()
    };
    let size = 256 * KIB;
    let mut e = Engine::create_volume(store.clone(), refs.clone(), vol, size, cfg.clone())
        .await
        .unwrap();
    e.write(0, &pattern(8192, 1)).unwrap();
    e.write(100 * KIB, &pattern(4096, 2)).unwrap();
    e.put_sealed().await.unwrap();
    e.write_zeroes(512, 512).unwrap();
    let first = e.commit(CommitKind::Flush).await.unwrap();
    let (_, snap) = e.snapshot_create("s1").await.unwrap();
    e.write(200 * KIB, &pattern(4096, 3)).unwrap();
    let head = e.commit_with(CommitKind::Flush, vec![]).await.unwrap();
    e.write_emap().await.unwrap();
    e.block_status(0, size).await.unwrap();
    e.snapshot_list().await.unwrap();
    e.snapshot_alias("s1", "s2").await.unwrap();
    e.commit_parent(&head).await.unwrap();
    e.commit_group(&head).await.unwrap();
    e.rpo_advance().await.unwrap();
    e.rpo_is_current().await.unwrap();
    e.gc().await.unwrap();
    e.write(0, &pattern(4096, 4)).unwrap();
    e.discard_uncommitted();
    e.rollback("s1").await.unwrap();
    e.snapshot_delete("s2").await.unwrap();
    for use_emap in [true, false] {
        let cfg = EngineConfig {
            use_emap,
            ..cfg.clone()
        };
        let o = Engine::open(store.clone(), refs.clone(), vol, cfg.clone())
            .await
            .unwrap();
        o.block_status(0, size).await.unwrap();
        Engine::open_ref(store.clone(), refs.clone(), vol, "snap/s1", cfg.clone())
            .await
            .unwrap()
            .block_status(0, size)
            .await
            .unwrap();
        Engine::open_at_commit(store.clone(), refs.clone(), vol, first, cfg)
            .await
            .unwrap()
            .block_status(0, size)
            .await
            .unwrap();
    }
    let clone = VolumeId(ulid::Ulid::from(0x5e2u128));
    let mut c = Engine::clone_volume(
        store.clone(),
        refs.clone(),
        clone,
        size,
        vol,
        snap,
        cfg.clone(),
    )
    .await
    .unwrap();
    c.write(8 * KIB, &pattern(4096, 5)).unwrap();
    c.commit(CommitKind::Flush).await.unwrap();
    c.block_status(0, size).await.unwrap();
    for v in [vol, clone] {
        assert!(fsck(&store, &refs, v, &skynbd_engine::Encryption::Plain)
            .await
            .unwrap()
            .ok());
        assert!(has_history(&store, v).await.unwrap());
        volume_size(&store, v).await.unwrap();
    }
    commit_extents(&store, vol, &skynbd_engine::Encryption::Plain, &head)
        .await
        .unwrap();
    emap_extents(&store, vol, &snap).await.unwrap();
    assert_eq!(store.count(), 0, "a segment GET outside Engine::read");

    // The control: a read of data in the store GETs its segments, the
    // clone's own and its base's.
    let o = Engine::open(store.clone(), refs.clone(), vol, cfg.clone())
        .await
        .unwrap();
    let mut expect = pattern(8192, 1);
    expect[512..1024].fill(0);
    assert_eq!(o.read(0, 8192).await.unwrap(), expect);
    let own = store.count();
    assert!(own > 0, "the read GETs its segments");
    let c = Engine::open(store.clone(), refs, clone, cfg).await.unwrap();
    assert_eq!(c.read(100 * KIB, 4096).await.unwrap(), pattern(4096, 2));
    assert_eq!(c.read(8 * KIB, 4096).await.unwrap(), pattern(4096, 5));
    assert!(store.count() > own, "the clone's read GETs segments");
}

/// A stand-in KDF (BLAKE3 of the passphrase and the salt): the slot of
/// an encrypted test volume's superblock is made with it, never opened.
struct Stand;

impl Kdf for Stand {
    fn derive(
        &self,
        passphrase: &Passphrase,
        salt: &[u8; SALT_LEN],
        _: SlotParams,
        out: &mut [u8; KDF_OUT_LEN],
    ) -> Result<(), CryptError> {
        let mut h = blake3::Hasher::new();
        h.update(passphrase.as_bytes());
        h.update(salt);
        h.finalize_xof().fill(out);
        Ok(())
    }
}

/// The paths of [`no_path_but_read_gets_a_segment`] that an encrypted
/// volume has (M4.5e step e3), on one: no segment GET, but the read-back
/// of a segment PUT answered 412 after its reply was lost, which GETs
/// the object whole, once; the read GETs its segments (the control).
#[tokio::test]
async fn no_path_but_read_gets_a_segment_of_an_encrypted_volume() {
    let store = SegGets::default();
    let key = Arc::new(LineageKey::new(
        VolumeKey::from_bytes(&core::array::from_fn(|i| i as u8)),
        core::array::from_fn(|i| 0x40 + i as u8),
        KeyId(1),
        Suite::One,
        FrameSize::K64,
    ));
    let refs = Arc::new(ObjectRefStore::sealed(store.clone(), Arc::clone(&key)));
    let vol = VolumeId(ulid::Ulid::from(0x5e3u128));
    let size = 256 * KIB;
    let mut slots: [Option<Slot>; SLOT_POSITIONS] = Default::default();
    slots[0] = Some(
        make_passphrase_slot(
            &Stand,
            &Passphrase::new(b"a passphrase".to_vec()),
            &key,
            SlotPosition::new(0).unwrap(),
            SlotParams::DEFAULT,
        )
        .unwrap(),
    );
    let sb = NewSuperblock {
        plain: Superblock {
            vol_id: vol,
            size,
            format_major: 1,
            created_at_ms: 1_753_000_000_000,
            shard_bytes: 64 * KIB,
        },
        generation: 1,
        slots,
    }
    .encode(&key, vol)
    .unwrap();
    store
        .put(&keys::superblock(vol, 0), sb.clone().into())
        .await
        .unwrap();
    let enc = Encryption::Sealed(Arc::clone(&key));
    let cfg = EngineConfig {
        segment_max_bytes: 4 * KIB,
        encryption: enc.clone(),
        ..EngineConfig::default()
    };
    let mut e = Engine::create_reserved(store.clone(), refs.clone(), vol, &sb, cfg.clone())
        .await
        .unwrap();
    e.write(0, &pattern(8192, 1)).unwrap();
    e.write(100 * KIB, &pattern(4096, 2)).unwrap();
    e.put_sealed().await.unwrap();
    e.write_zeroes(512, 512).unwrap();
    let first = e.commit(CommitKind::Flush).await.unwrap();
    e.write(200 * KIB, &pattern(4096, 3)).unwrap();
    let head = e.commit_with(CommitKind::Flush, vec![]).await.unwrap();
    e.block_status(0, size).await.unwrap();
    e.commit_parent(&head).await.unwrap();
    e.commit_group(&head).await.unwrap();
    e.write(0, &pattern(4096, 4)).unwrap();
    e.discard_uncommitted();
    let o = Engine::open(store.clone(), refs.clone(), vol, cfg.clone())
        .await
        .unwrap();
    o.block_status(0, size).await.unwrap();
    Engine::open_ref(store.clone(), refs.clone(), vol, "head", cfg.clone())
        .await
        .unwrap()
        .block_status(0, size)
        .await
        .unwrap();
    Engine::open_at_commit(store.clone(), refs.clone(), vol, first, cfg.clone())
        .await
        .unwrap()
        .block_status(0, size)
        .await
        .unwrap();
    assert!(fsck(&store, &refs, vol, &enc).await.unwrap().ok());
    assert!(has_history(&store, vol).await.unwrap());
    commit_extents(&store, vol, &enc, &head).await.unwrap();
    assert_eq!(store.count(), 0, "a segment GET outside Engine::read");

    // The exception: a segment PUT lands and its reply is lost; the
    // commit made again is answered 412 and reads the object back whole.
    e.write(8 * KIB, &pattern(4096, 5)).unwrap();
    store.inner.arm_after(FaultOp::Put, "/seg/", 0).await;
    e.commit(CommitKind::Flush).await.unwrap_err();
    store.inner.disarm().await;
    e.commit(CommitKind::Flush).await.unwrap();
    assert_eq!(
        (store.count(), store.whole()),
        (1, 1),
        "the 412's read-back is one whole GET"
    );

    // The control: a read of data in the store GETs its segments.
    let o = Engine::open(store.clone(), refs, vol, cfg).await.unwrap();
    let mut expect = pattern(8192, 1);
    expect[512..1024].fill(0);
    assert_eq!(o.read(0, 8192).await.unwrap(), expect);
    assert_eq!(o.read(8 * KIB, 4096).await.unwrap(), pattern(4096, 5));
    assert!(store.count() > 1, "the read GETs its segments");
}

/// The places in the workspace's code (comments and tests aside) that
/// name a segment's key or the key's `seg/` part, as `(file, the line
/// trimmed)`. Each one is read for
/// whether it GETs a segment's bytes: only `Engine::read` may.
const SEGMENT_KEY_SITES: &[(&str, &str)] = &[
    // The key itself, and the meter's kind of a key.
    (
        "crates/skynbd-engine/src/keys.rs",
        "format!(\"{PREFIX}/{vol}/seg/{seg}\")",
    ),
    (
        "crates/skynbd-engine/src/keys.rs",
        "if under.starts_with(\"seg/\") {",
    ),
    // The meter's crypto bytes of a PUT at a segment's key (M4.5e step
    // e6): the key's name and the stored length, never the object.
    (
        "crates/skynbd-engine/src/keys.rs",
        "let crypto = if under.starts_with(\"seg/\") {",
    ),
    // `DataKey::key`: the key `Engine::read` GETs through
    // `Resolver::get` and the closure walks probe with `exists`.
    (
        "crates/skynbd-engine/src/maintenance.rs",
        "DataKey::Seg(s) => keys::segment(vol, *s),",
    ),
    // The closure walk's probe of a leaf's segment (`exists`).
    (
        "crates/skynbd-engine/src/maintenance.rs",
        "DataKey::Seg(segment)",
    ),
    // `Engine::place`: a store-resident piece queued for `read`'s GET.
    (
        "crates/skynbd-engine/src/lib.rs",
        "(maintenance::DataKey::Seg(segment), offset)",
    ),
    // `Engine::read`'s own (M4.5e step e3): `fetches` widening a cold
    // piece of a segment to its frames, and the GET's frames opened
    // under the namespace the segment was found in.
    (
        "crates/skynbd-engine/src/lib.rs",
        "let maintenance::DataKey::Seg(segment) = c.obj else {",
    ),
    (
        "crates/skynbd-engine/src/lib.rs",
        "(Encryption::Sealed(key), maintenance::DataKey::Seg(segment)) => Bytes::from(",
    ),
    // `Engine::put_segment`, the one PUT of a segment (`put_sealed` and
    // the commit call it), and on an encrypted volume the read-back of a
    // PUT answered 412: the object there GET whole and compared with the
    // bytes sent, never opened (M4.5e step e3).
    (
        "crates/skynbd-engine/src/lib.rs",
        "let key = keys::segment(self.vol_id, id);",
    ),
    // GC's sweep lists `seg/` and deletes what the mark did not reach.
    (
        "crates/skynbd-engine/src/lib.rs",
        "for sub in [\"seg/\", \"node/\", \"commit/\", \"obj/\", \"snap/\", \"emap/\"] {",
    ),
    // The store's conformance suite, which runs against stores and not
    // against a volume.
    (
        "crates/skynbd-store/src/lib.rs",
        "let key = format!(\"{p}seg/a\");",
    ),
    // The segment key's HKDF label in the encryption's primitives
    // (M4.5c): a label, not an object key; the crate does no I/O.
    (
        "crates/skyzfs-crypt/src/frames.rs",
        "const SEGMENT_LABEL: &[u8] = b\"skyzfs/seg/v1\";",
    ),
    // The daemon's test hooks: a kill at a segment's PUT.
    (
        "bins/skyzfsd/src/kill.rs",
        "if self.at != CarryAt::Put || !key.contains(\"/seg/\") {",
    ),
    (
        "bins/skyzfsd/src/kill.rs",
        "Self::Segment => key.contains(\"/seg/\"),",
    ),
    // The sweep (M4.4): the `seg/` prefix it lists, the key of a leaf's
    // segment it marks live and probes with `exists` (as the closure
    // walk does), and the key it sizes and deletes. It never GETs a
    // segment's bytes.
    (
        "crates/skynbd-engine/src/sweep.rs",
        "Phase::Segments => vec![format!(\"{p}seg/\")],",
    ),
    (
        "crates/skynbd-engine/src/sweep.rs",
        "keys::segment(self.vol, segment)",
    ),
    (
        "crates/skynbd-engine/src/sweep.rs",
        "crate::maintenance::DataKey::Seg(segment)",
    ),
    (
        "crates/skynbd-engine/src/sweep.rs",
        "(keys::segment(self.vol, *seg), total)",
    ),
];

/// The workspace's root, two levels above this crate.
fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .to_path_buf()
}

/// The `.rs` files under `dir`, recursively.
fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Whether a file holds only tests: a `tests.rs`, a `*_tests.rs`, or a
/// file under a directory named `tests`.
fn test_file(rel: &Path) -> bool {
    let name = rel.file_name().and_then(|n| n.to_str()).unwrap_or("");
    name == "tests.rs"
        || name.ends_with("_tests.rs")
        || rel.components().any(|c| c.as_os_str() == "tests")
}

/// The lines of `text` outside its `#[cfg(test)] mod … { … }` blocks,
/// with their numbers. A block ends at the first line that is its
/// opening line's indent and `}`.
fn code_lines(text: &str) -> Vec<(usize, &str)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if line.trim() == "#[cfg(test)]" {
            let indent = &line[..line.len() - line.trim_start().len()];
            let next = lines.get(i + 1).copied().unwrap_or("");
            if next.trim_start().starts_with("mod ") && next.trim_end().ends_with('{') {
                let end = format!("{indent}}}");
                let mut j = i + 2;
                while j < lines.len() && lines[j] != end {
                    j += 1;
                }
                i = j + 1;
                continue;
            }
        }
        out.push((i + 1, line));
        i += 1;
    }
    out
}

/// Every place outside tests that names a segment's key is one of
/// [`SEGMENT_KEY_SITES`], and each of those is still there: a new reader
/// of segments cannot come in unseen.
#[test]
fn the_places_that_name_a_segments_key_are_known() {
    let root = workspace();
    let mut files = Vec::new();
    for top in ["crates", "bins"] {
        rust_files(&root.join(top), &mut files);
    }
    files.sort();
    assert!(files.len() > 50, "the workspace's code was not found");
    let mut found = Vec::new();
    for file in &files {
        let rel = file.strip_prefix(&root).unwrap();
        if test_file(rel) || rel.components().any(|c| c.as_os_str() == "target") {
            continue;
        }
        let text = std::fs::read_to_string(file).unwrap();
        for (n, line) in code_lines(&text) {
            if line.trim_start().starts_with("//") {
                continue;
            }
            if line.contains("keys::segment(")
                || line.contains("DataKey::Seg(")
                || line.contains("seg/")
            {
                found.push((
                    rel.to_string_lossy().into_owned(),
                    n,
                    line.trim().to_string(),
                ));
            }
        }
    }
    let unknown: Vec<_> = found
        .iter()
        .filter(|(f, _, l)| !SEGMENT_KEY_SITES.contains(&(f.as_str(), l.as_str())))
        .collect();
    assert!(
        unknown.is_empty(),
        "places that name a segment's key and are not known; segment bytes \
         are read only through Engine::read (M4.5b): {unknown:#?}"
    );
    let gone: Vec<_> = SEGMENT_KEY_SITES
        .iter()
        .filter(|(f, l)| !found.iter().any(|(ff, _, ll)| ff == f && ll == l))
        .collect();
    assert!(gone.is_empty(), "known places no longer there: {gone:#?}");
}
