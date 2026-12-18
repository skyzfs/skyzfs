//! E-T22 (the engine plan's §5.1, the note's test 15): the meter's crypto
//! bytes (§1.10). On an encrypted volume `put_bytes_crypto` is 16 per
//! frame begun of each segment and 48 per sealed refs object, SSNP and
//! SCLN over its plain encoding (56 per `SZMN`, through the function
//! alone: the engine writes none); 0 on a plain volume; and a segment's
//! 412 is booked as a resend of its key, not as a lost race.

use std::ops::Range;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use skynbd_format::{CloneBase, Codec, CommitKind, SealedRefs, SnapshotManifest};
use skynbd_refs::{refs_key, ObjectRefStore};
use skynbd_store::{
    FaultOp, FaultStore, KeyKind, Listed, MemoryStore, Meter, ObjectStore, Outcome, Precondition,
    View,
};
use skynbd_types::{SegmentId, SnapId, VolumeId};
use skyzfs_crypt::{FrameSize, LineageKey};

use super::segments::{create_sealed, Rng};
use super::*;
use crate::{Engine, EngineError};

type Result<T> = std::result::Result<T, String>;

const KIB: u64 = 1024;
/// F, the test key's frame size.
const F: u64 = 64 * KIB;
/// A stored frame: F and its tag.
const FS: u64 = F + 16;

/// A store that keeps the bytes of every PUT it is offered, conditional
/// or not, before the store beneath answers: what the meter counts.
#[derive(Clone)]
struct Capture<S> {
    inner: S,
    puts: Arc<Mutex<Vec<(String, Bytes)>>>,
}

impl<S> Capture<S> {
    fn new(inner: S) -> Self {
        Self {
            inner,
            puts: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn note(&self, key: &str, data: &Bytes) {
        self.puts
            .lock()
            .expect("the puts")
            .push((key.to_string(), data.clone()));
    }

    fn puts(&self) -> Vec<(String, Bytes)> {
        self.puts.lock().expect("the puts").clone()
    }
}

#[async_trait::async_trait]
impl<S: ObjectStore> ObjectStore for Capture<S> {
    async fn put(&self, k: &str, d: Bytes) -> skynbd_store::Result<()> {
        self.note(k, &d);
        self.inner.put(k, d).await
    }
    async fn get(&self, k: &str, r: Option<Range<u64>>) -> skynbd_store::Result<Bytes> {
        self.inner.get(k, r).await
    }
    async fn exists(&self, k: &str) -> skynbd_store::Result<bool> {
        self.inner.exists(k).await
    }
    async fn list(&self, p: &str) -> skynbd_store::Result<Vec<String>> {
        self.inner.list(p).await
    }
    async fn delete(&self, k: &str) -> skynbd_store::Result<()> {
        self.inner.delete(k).await
    }
    async fn list_with_mtime(&self, p: &str) -> skynbd_store::Result<Vec<(String, Option<u64>)>> {
        self.inner.list_with_mtime(p).await
    }
    async fn list_sized(&self, p: &str) -> skynbd_store::Result<Vec<Listed>> {
        self.inner.list_sized(p).await
    }
    async fn get_versioned(&self, k: &str) -> skynbd_store::Result<(Bytes, String)> {
        self.inner.get_versioned(k).await
    }
    async fn put_if(&self, k: &str, d: Bytes, pre: Precondition) -> skynbd_store::Result<String> {
        self.note(k, &d);
        self.inner.put_if(k, d, pre).await
    }
}

/// Of each kind of object: its PUTs, and their crypto bytes.
type ByKind = std::collections::BTreeMap<&'static str, (u64, u64)>;

/// The crypto bytes of each PUT of `puts` worked out from the objects
/// themselves, with what each kind came to: a segment 16 per frame begun
/// (its stored frames are F + 16 bytes, the last fewer); a sealed refs
/// object, SSNP or SCLN its stored length less its plain twin's (the
/// object opened and encoded plain: SSNP v1, SCLN v1, and for the refs
/// object SREF v1 of its rows and `seq`'s one-byte varint, which v2's
/// body adds); anything else 0. `vols` are the volumes the PUTs are of.
fn worked_out(
    puts: &[(String, Bytes)],
    k: &LineageKey,
    vols: &[VolumeId],
) -> Result<(u64, ByKind)> {
    let mut total = 0;
    let mut by = ByKind::new();
    for (key, bytes) in puts {
        let stored = bytes.len() as u64;
        let Some(&v) = vols
            .iter()
            .find(|v| key.starts_with(&keys::volume_prefix(**v)))
        else {
            return Err(format!("a PUT of no volume of the test: {key}"));
        };
        let under = &key[keys::volume_prefix(v).len()..];
        let (what, crypto) = if under.starts_with("seg/") {
            ("segment", 16 * stored.div_ceil(FS))
        } else if under == "refs" {
            let r = named(key, SealedRefs::open(bytes, k, v))?;
            if r.seq >= 128 {
                return Err(format!("{key}: seq {} takes more than a byte", r.seq));
            }
            let twin = named(key, r.rows.encode())?.len() as u64 + 1;
            ("refs", stored - twin)
        } else if let Some(snap) = under.strip_prefix("snap/") {
            let snap = named(key, SnapId::from_string(snap))?;
            let m = named(key, SnapshotManifest::open_sealed(bytes, k, v, snap))?;
            ("ssnp", stored - named(key, m.encode())?.len() as u64)
        } else if under == "base" {
            let b = named(key, CloneBase::open_sealed(bytes, k, v))?;
            ("scln", stored - named(key, b.encode())?.len() as u64)
        } else {
            ("other", 0)
        };
        let entry = by.entry(what).or_default();
        entry.0 += 1;
        entry.1 += crypto;
        total += crypto;
    }
    Ok((total, by))
}

/// The meter of a volume of `enc`, with the engine's crypto function.
fn meter_of(enc: &Encryption) -> Arc<Meter> {
    Meter::with_crypto(keys::kind_of, keys::crypto_bytes(enc))
}

/// An encrypted volume and a clone of it, written, committed, with a
/// snapshot, an alias and an RPO advance: the meter's `put_bytes_crypto`
/// is what the objects PUT work out to, every kind counted at least once.
async fn an_encrypted_volume(k: &Arc<LineageKey>) -> Result<()> {
    let meter = meter_of(&Encryption::Sealed(Arc::clone(k)));
    let cap = Capture::new(MemoryStore::new());
    let store = meter.view(cap.clone(), View::Cut);
    let (v, c) = (vol(0x60), vol(0x70));
    let cfg = EngineConfig {
        segment_max_bytes: 150 * KIB,
        ..sealed_cfg(k)
    };
    let mut e = create_sealed(&store, v, k, cfg.clone()).await?;
    let mut rng = Rng::new(22);
    named("a write", e.write(0, &rng.bytes(300 * KIB as usize)))?;
    named("a write", e.write(512 * KIB, &rng.bytes(4 * KIB as usize)))?;
    named("a commit", e.commit(CommitKind::Flush).await)?;
    let (_, at) = named("snapshot_create", e.snapshot_create("a").await)?;
    named("snapshot_alias", e.snapshot_alias("a", "b").await)?;
    named("a write", e.write(F, &rng.bytes((F + 512) as usize)))?;
    named("rpo_advance", e.rpo_advance().await)?;
    let refs = ObjectRefStore::sealed(store.clone(), Arc::clone(k));
    let mut ce = named(
        "clone_volume_new",
        Engine::clone_volume_new(store.clone(), refs, c, SIZE, v, at, cfg).await,
    )?;
    named("a write to the clone", ce.write(0, &rng.bytes(512)))?;
    named("a commit of the clone", ce.commit(CommitKind::Flush).await)?;

    let (want, by) = worked_out(&cap.puts(), k, &[v, c])?;
    for kind in ["segment", "refs", "ssnp", "scln", "other"] {
        if by.get(kind).is_none_or(|(n, _)| *n == 0) {
            return Err(format!("an encrypted volume: no PUT of a {kind}: {by:?}"));
        }
    }
    let f = meter.figures();
    if f.put_bytes_crypto != want {
        return Err(format!(
            "an encrypted volume: put_bytes_crypto {}, want {want} (PUTs, crypto bytes by kind: {by:?})",
            f.put_bytes_crypto
        ));
    }
    if by["refs"].1 != 48 * by["refs"].0
        || by["ssnp"].1 != 48 * by["ssnp"].0
        || by["scln"].1 != 48 * by["scln"].0
    {
        return Err(format!(
            "a sealed object is not 48 bytes over its plain twin: {by:?}"
        ));
    }
    if f.put_bytes_crypto >= f.put_total() {
        return Err(format!("crypto bytes {f:?} not within put_bytes"));
    }
    Ok(())
}

/// The function alone, by kind: 48 for the refs object, an SSNP and an
/// SCLN, 56 for an `SZMN`, 16 per frame begun of a segment, 0 for the
/// rest.
fn the_function_by_kind(k: &Arc<LineageKey>) -> Result<()> {
    let Some(crypto) = keys::crypto_bytes(&Encryption::Sealed(Arc::clone(k))) else {
        return Err("no crypto function for an encrypted volume".into());
    };
    let v = vol(0x60);
    let seg = SegmentId(ulid::Ulid::from_bytes(id(0x80)));
    let snap = SnapId(ulid::Ulid::from_bytes(id(0x90)));
    let frames = FrameSize::K64;
    let szmn = format!("{}skyzfs/manifest/{snap}", keys::volume_prefix(v));
    let cases: [(&str, String, u64, u64); 13] = [
        ("a refs object", refs_key(v), 300, 48),
        ("an SSNP", keys::snapshot(v, snap), 200, 48),
        ("an SCLN", keys::clone_base(v), 120, 48),
        ("an SZMN", szmn, 1000, 56),
        ("sb/0", keys::superblock(v, 0), 1131, 0),
        ("a node", keys::node(v, &[1; 32]), 4000, 0),
        ("a commit", keys::commit(v, &[2; 32]), 300, 0),
        ("an emap", keys::emap(v, &[3; 32]), 300, 0),
        ("a name's index", keys::vol_index("n"), 30, 0),
        (
            "a segment of one byte",
            keys::segment(v, seg),
            frames.stored_len(1),
            16,
        ),
        (
            "a segment of F",
            keys::segment(v, seg),
            frames.stored_len(F),
            16,
        ),
        (
            "a segment of F + 1",
            keys::segment(v, seg),
            frames.stored_len(F + 1),
            32,
        ),
        (
            "a segment of 150 KiB",
            keys::segment(v, seg),
            frames.stored_len(150 * KIB),
            48,
        ),
    ];
    for (what, key, stored, want) in cases {
        let got = crypto(&key, stored);
        if got != want {
            return Err(format!("{what}: {got} crypto bytes, want {want}"));
        }
    }
    Ok(())
}

/// A plain volume's meter, given the engine's function for a plain
/// expectation, counts no crypto bytes.
async fn a_plain_volume() -> Result<()> {
    let meter = meter_of(&Encryption::Plain);
    let store = meter.view(MemoryStore::new(), View::Cut);
    let p = vol(0x50);
    let cfg = EngineConfig {
        shard_bytes: SHARD,
        segment_max_bytes: 150 * KIB,
        ..EngineConfig::default()
    };
    let refs = ObjectRefStore::new(store.clone());
    let mut e = named(
        "a plain create",
        Engine::create_volume(store.clone(), refs, p, SIZE, cfg).await,
    )?;
    named(
        "a plain write",
        e.write(0, &Rng::new(50).bytes(300 * KIB as usize)),
    )?;
    named("a plain commit", e.commit(CommitKind::Flush).await)?;
    named("a plain snapshot", e.snapshot_create("a").await)?;
    let f = meter.figures();
    if f.put_bytes_crypto != 0 || f.put_total() == 0 {
        return Err(format!(
            "a plain volume: put_bytes_crypto {}, want 0 (of {} bytes PUT)",
            f.put_bytes_crypto,
            f.put_total()
        ));
    }
    Ok(())
}

/// A segment PUT that landed with its reply lost: the cut's attempt ends
/// lost, and the next attempt's `IfNoneMatch` PUT of the same segment is
/// refused 412 and read back equal. The 412's bytes are the segment's in
/// the committed cut (its last copy), not a lost race: `lost_resent` does
/// not grow, and the partition holds.
async fn a_segments_412() -> Result<()> {
    let k = key();
    let meter = meter_of(&Encryption::Sealed(Arc::clone(&k)));
    let fault = FaultStore::new(MemoryStore::new());
    let store = meter.view(fault.clone(), View::Cut);
    let v = vol(0x60);
    let mut e = create_sealed(&store, v, &k, sealed_cfg(&k)).await?;
    meter.close(Outcome::Committed { cut: Some(1) });
    named(
        "a write",
        e.write(0, &Rng::new(412).bytes(8 * KIB as usize)),
    )?;
    fault.arm_after(FaultOp::Put, "/seg/", 0).await;
    let got = e.commit(CommitKind::Flush).await;
    if !matches!(got, Err(EngineError::Store(_))) {
        return Err(format!("a lost reply: the commit: {got:?}"));
    }
    fault.disarm().await;
    meter.close(Outcome::LostCut);
    let before = meter.figures();
    named("the retried commit", e.commit(CommitKind::Flush).await)?;
    meter.close(Outcome::Committed { cut: Some(2) });
    let f = meter.figures();
    let segs = named(
        "the segments",
        fault
            .inner()
            .list(&format!("{}seg/", keys::volume_prefix(v)))
            .await,
    )?;
    let [seg] = segs.as_slice() else {
        return Err(format!("one segment, not {segs:?}"));
    };
    let stored = named("the segment", fault.inner().get(seg, None).await)?.len() as u64;
    let cut_seg = f.last_cut_bytes[KeyKind::Segment.index()];
    let resent = f.lost_resent - before.lost_resent;
    if cut_seg != stored || resent != 0 {
        return Err(format!(
            "a segment's 412: the committed cut's segment bytes {cut_seg}, want {stored}; lost_resent rose by {resent}, want 0"
        ));
    }
    if f.put_total() != f.partitioned() {
        return Err(format!("a segment's 412: the partition: {f:?}"));
    }
    Ok(())
}

/// E-T22 (plant P-E13). Every part is run and its failures said
/// together, so that a plant is named by each part it breaks.
pub(super) fn check_the_meter_counts_crypto_bytes() -> Result<()> {
    run(async {
        let k = key();
        let failures: Vec<String> = [
            a_plain_volume().await,
            the_function_by_kind(&k),
            an_encrypted_volume(&k).await,
            a_segments_412().await,
        ]
        .into_iter()
        .filter_map(|r| r.err())
        .collect();
        if failures.is_empty() {
            Ok(())
        } else {
            Err(failures.join("; "))
        }
    })
}

#[test]
fn the_meter_counts_crypto_bytes() {
    check_the_meter_counts_crypto_bytes().unwrap();
}
