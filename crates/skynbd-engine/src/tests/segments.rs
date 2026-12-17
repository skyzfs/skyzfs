//! E-T10 to E-T14 (the engine plan's §5.1): an encrypted volume's
//! segments, sealed at their one PUT site with their meta of the stored
//! bytes and PUT only where nothing is (§1.5), and read through the
//! widened read (§1.6).

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use skynbd_format::{Codec, Commit, CommitKind, SegmentMeta};
use skynbd_refs::{MemoryRefStore, ObjectRefStore};
use skynbd_store::{FaultOp, FaultStore, KeyKind, MemoryStore, Meter, ObjectStore, View};
use skynbd_types::{DataRef, SegmentId, Target, VolumeId, SECTOR};
use skyzfs_crypt::{FrameSize, LineageKey};

use super::*;
use crate::{Engine, EngineError};

type Result<T> = std::result::Result<T, String>;

const KIB: u64 = 1024;
/// F, the test key's frame size.
const F: u64 = 64 * KIB;
/// A stored frame: F and its tag.
const FS: u64 = F + 16;

/// The tests' random numbers (xorshift64*), from a seed: every run of a
/// check draws the same.
pub(super) struct Rng(u64);

impl Rng {
    pub(super) fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    pub(super) fn bytes(&mut self, n: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(n + 8);
        while out.len() < n {
            out.extend_from_slice(&self.next().to_le_bytes());
        }
        out.truncate(n);
        out
    }
}

/// An engine over `S` with a sealed refs store over the same `S`.
type Sealed<S> = Engine<S, ObjectRefStore<S>>;

/// An encrypted volume `v` of `k` made by its create: its superblock PUT
/// as M4.5f's create will, then `create_reserved`.
pub(super) async fn create_sealed<S: ObjectStore + Clone>(
    store: &S,
    v: VolumeId,
    k: &Arc<LineageKey>,
    cfg: EngineConfig,
) -> Result<Sealed<S>> {
    let sb = sealed_sb(k, v);
    put(store, &keys::superblock(v, 0), sb.clone()).await?;
    let refs = ObjectRefStore::sealed(store.clone(), Arc::clone(k));
    named(
        "create_reserved",
        Engine::create_reserved(store.clone(), refs, v, &sb, cfg).await,
    )
}

/// `v` opened again with `k`.
pub(super) async fn reopen<S: ObjectStore + Clone>(
    store: &S,
    v: VolumeId,
    k: &Arc<LineageKey>,
    cfg: EngineConfig,
) -> Result<Sealed<S>> {
    let refs = ObjectRefStore::sealed(store.clone(), Arc::clone(k));
    named("open", Engine::open(store.clone(), refs, v, cfg).await)
}

/// The keys of `v`'s segments in `store`.
pub(super) async fn segment_keys<S: ObjectStore>(store: &S, v: VolumeId) -> Result<Vec<String>> {
    let prefix = format!("{}seg/", keys::volume_prefix(v));
    named("a list of segments", store.list(&prefix).await)
}

/// The requests of `log` that name a segment.
fn segment_requests(log: &[String]) -> Vec<String> {
    log.iter()
        .filter(|r| r.contains("/seg/"))
        .cloned()
        .collect()
}

/// The GETs of `log` that name a segment.
fn segment_gets(log: &[String]) -> Vec<String> {
    segment_requests(log)
        .into_iter()
        .filter(|r| r.starts_with("GET "))
        .collect()
}

/// Where `got` and `want` first differ, if they do.
fn differs(got: &[u8], want: &[u8]) -> Option<usize> {
    if got.len() != want.len() {
        return Some(got.len().min(want.len()));
    }
    got.iter().zip(want).position(|(a, b)| a != b)
}

/// A read of `[off, off + len)` checked against `model`.
pub(super) async fn read_as_model<S: ObjectStore, R: skynbd_refs::RefStore>(
    e: &Engine<S, R>,
    off: u64,
    len: u64,
    model: &[u8],
    at: &str,
) -> Result<()> {
    let got = e
        .read(off, len)
        .await
        .map_err(|err| format!("{at}: a read of {off}+{len}: {err:?}"))?;
    let want = &model[off as usize..(off + len) as usize];
    match differs(&got, want) {
        None => Ok(()),
        Some(d) => Err(format!(
            "{at}: a read of {off}+{len} differs from the model at byte {d}"
        )),
    }
}

// ------------------------------------------------------------- E-T10

/// The plaintext length of each segment `e` holds in memory (sealed and
/// not PUT; with `open`, the open one too, which a commit seals), noted
/// before a PUT so that each stored segment's length can be checked.
fn note_lengths<S, R>(e: &Engine<S, R>, open: bool, lengths: &mut BTreeMap<SegmentId, u64>) {
    for (id, bytes) in &e.pending_segments {
        lengths.insert(*id, bytes.len() as u64);
    }
    if open {
        if let Some(seg) = e.open_seg.as_ref().filter(|s| !s.buf.is_empty()) {
            lengths.insert(seg.id, seg.buf.len() as u64);
        }
    }
}

/// A random I/O of the volume: half of them start within a sector or two
/// of a volume offset k·F, and they run up to two frames.
fn io(rng: &mut Rng) -> (u64, u64) {
    let sectors = SIZE / SECTOR;
    let start = if rng.below(2) == 0 {
        let edge = rng.below(SIZE / F + 1) * F / SECTOR;
        (edge + rng.below(5)).saturating_sub(2).min(sectors - 1)
    } else {
        rng.below(sectors)
    };
    let len = (1 + rng.below(2 * F / SECTOR)).min(sectors - start);
    (start * SECTOR, len * SECTOR)
}

/// The volume offsets of `e`'s committed map at which a segment's frame
/// begins: for each run that reads a segment from offset o for l bytes,
/// run.start + k·F − o for every k·F in [o, o + l). Each is a sector's
/// multiple, since runs and segment offsets are.
pub(super) async fn frame_edges<S: ObjectStore, R: skynbd_refs::RefStore>(
    e: &Engine<S, R>,
) -> Result<Vec<u64>> {
    let runs = named(
        "the committed map",
        e.committed.query(&e.store, &e.resolver, 0, SIZE).await,
    )?;
    let mut edges = std::collections::BTreeSet::new();
    for run in runs {
        if let Some(Target::Data(DataRef::Seg { offset, .. })) = run.value {
            let mut k = offset.div_ceil(F);
            while k * F < offset + run.len {
                edges.insert(run.start + k * F - offset);
                k += 1;
            }
        }
    }
    Ok(edges.into_iter().collect())
}

/// One run of E-T10's property from `seed`; the count of frame edges
/// read at its end.
async fn model_run(seed: u64, k: &Arc<LineageKey>) -> Result<usize> {
    let mut rng = Rng::new(seed);
    let store = MemoryStore::new();
    let v = vol(0x60);
    // Segments seal at 150 KiB, not a multiple of F: their last frames
    // are short.
    let cfg = EngineConfig {
        segment_max_bytes: 150 * KIB,
        ..sealed_cfg(k)
    };
    let mut e = create_sealed(&store, v, k, cfg.clone()).await?;
    let mut model = vec![0u8; SIZE as usize];
    let mut committed = model.clone();
    let mut lengths = BTreeMap::new();
    for i in 0..48 {
        let at = format!("seed {seed} op {i}");
        match rng.below(10) {
            0..=3 => {
                let (off, len) = io(&mut rng);
                let data = rng.bytes(len as usize);
                named(&at, e.write(off, &data))?;
                model[off as usize..(off + len) as usize].copy_from_slice(&data);
            }
            4 => {
                let (off, len) = io(&mut rng);
                named(&at, e.write_zeroes(off, len))?;
                model[off as usize..(off + len) as usize].fill(0);
            }
            5 => {
                note_lengths(&e, false, &mut lengths);
                named(&format!("{at}: put_sealed"), e.put_sealed().await)?;
            }
            6 => {
                note_lengths(&e, true, &mut lengths);
                named(
                    &format!("{at}: a commit"),
                    e.commit(CommitKind::Flush).await,
                )?;
                committed.clone_from(&model);
            }
            7 => {
                e = reopen(&store, v, k, cfg.clone()).await?;
                model.clone_from(&committed);
            }
            _ => {
                for _ in 0..3 {
                    let (off, len) = io(&mut rng);
                    read_as_model(&e, off, len, &model, &at).await?;
                }
            }
        }
    }
    note_lengths(&e, true, &mut lengths);
    named("the last commit", e.commit(CommitKind::Flush).await)?;
    let e = reopen(&store, v, k, cfg).await?;
    // Every frame's edge in every segment the volume reads from, at the
    // volume offset that reads it, from a sector before it to a sector
    // after (the edges are segment offsets k·F, not volume offsets).
    let edges = frame_edges(&e).await?;
    let count = edges.len();
    if count == 0 {
        return Err(format!("seed {seed}: no frame's edge is read"));
    }
    for edge in edges {
        for off in [edge.saturating_sub(SECTOR), edge, edge + SECTOR] {
            let len = (2 * SECTOR).min(SIZE.saturating_sub(off));
            if len > 0 {
                read_as_model(&e, off, len, &model, &format!("seed {seed} at the end")).await?;
            }
        }
    }
    read_as_model(
        &e,
        0,
        SIZE,
        &model,
        &format!("seed {seed}, the whole volume"),
    )
    .await?;
    // Each stored segment is n + 16·⌈n/F⌉ bytes, n its plaintext.
    let stored = segment_keys(&store, v).await?;
    if stored.is_empty() {
        return Err(format!("seed {seed}: no segment was stored"));
    }
    for key in stored {
        let id = key.rsplit('/').next().unwrap_or("");
        let Some((_, n)) = lengths.iter().find(|(s, _)| s.to_string() == id) else {
            return Err(format!("seed {seed}: {key} was never written"));
        };
        let len = named(&key, store.get(&key, None).await)?.len() as u64;
        if len != FrameSize::K64.stored_len(*n) {
            return Err(format!(
                "seed {seed}: {key} of {n} bytes of plaintext is stored in {len}"
            ));
        }
    }
    Ok(count)
}

/// E-T10 (the note's test 1, the engine's half): random writes, zeroes,
/// `put_sealed`, commits, reopenings and reads, on an encrypted engine
/// read as a model of the volume says, and at the end reads about every
/// frame's edge of every segment the volume reads (segment offsets k·F,
/// found through the committed map; to the sector, the engine's unit);
/// each stored segment is n + 16·⌈n/F⌉ bytes.
pub(super) fn check_encrypted_reads_equal_the_model() -> Result<()> {
    run(async {
        let k = key();
        let mut edges = Vec::new();
        for seed in 0..6 {
            edges.push(model_run(seed, &k).await?);
        }
        eprintln!("E-T10: frame edges read at the end, by seed: {edges:?}");
        let total: usize = edges.iter().sum();
        if total < 40 {
            return Err(format!("only {total} frame edges were read: {edges:?}"));
        }
        Ok(())
    })
}

#[test]
fn encrypted_reads_equal_the_model() {
    check_encrypted_reads_equal_the_model().unwrap();
}

// ------------------------------------------------------------- E-T11

/// The writes of E-T11: 130 KiB of random bytes at three places.
fn canary_writes() -> Vec<(u64, Vec<u8>)> {
    let mut rng = Rng::new(11);
    [0, 300 * KIB, 600 * KIB]
        .into_iter()
        .map(|lba| (lba, rng.bytes(130 * KIB as usize)))
        .collect()
}

/// Whether some 64-byte window of `written` is in an object of `store`
/// (the in-process canary). Each such window holds one of the 32-byte
/// pieces at a multiple of 32 in its write, so the pieces are looked for
/// at every offset of every object.
async fn leaks<S: ObjectStore>(store: &S, written: &[(u64, Vec<u8>)]) -> Result<Option<String>> {
    let pieces: HashSet<&[u8]> = written
        .iter()
        .flat_map(|(_, w)| w.as_chunks::<32>().0.iter().map(|c| &c[..]))
        .collect();
    for key in named("a list of every object", store.list("").await)? {
        let bytes = named(&key, store.get(&key, None).await)?;
        if bytes.windows(32).any(|w| pieces.contains(w)) {
            return Ok(Some(key));
        }
    }
    Ok(None)
}

/// The segments every commit of `v` in `store` records.
async fn commit_metas<S: ObjectStore>(store: &S, v: VolumeId) -> Result<Vec<SegmentMeta>> {
    let prefix = format!("{}commit/", keys::volume_prefix(v));
    let mut metas = Vec::new();
    for key in named("a list of commits", store.list(&prefix).await)? {
        let bytes = named(&key, store.get(&key, None).await)?;
        metas.extend(named(&key, Commit::decode(&bytes))?.segments);
    }
    Ok(metas)
}

/// E-T11 (the note's test 15 and its canary): each `SegmentMeta` is the
/// stored object's length and BLAKE3; no 64-byte window of what was
/// written is in any object of the store; the meter's segment bytes are
/// the sum of the `SegmentMeta` lengths. The canary's control: a plain
/// volume of the same writes holds them.
pub(super) fn check_segments_are_sealed_and_their_meta_is_of_stored_bytes() -> Result<()> {
    run(async {
        let k = key();
        let written = canary_writes();

        let plain = MemoryStore::new();
        let cfg = EngineConfig {
            segment_max_bytes: 100 * KIB,
            shard_bytes: SHARD,
            ..EngineConfig::default()
        };
        let mut p = named(
            "a plain create",
            Engine::create_volume(plain.clone(), MemoryRefStore::new(), vol(0x50), SIZE, cfg).await,
        )?;
        for (lba, data) in &written {
            named("a plain write", p.write(*lba, data))?;
        }
        named("a plain commit", p.commit(CommitKind::Flush).await)?;
        if leaks(&plain, &written).await?.is_none() {
            return Err("the control: no plaintext found in a plain volume".into());
        }

        let meter = Meter::new(keys::kind_of);
        let store = meter.view(MemoryStore::new(), View::Cut);
        let v = vol(0x60);
        let cfg = EngineConfig {
            segment_max_bytes: 100 * KIB,
            ..sealed_cfg(&k)
        };
        let mut e = create_sealed(&store, v, &k, cfg).await?;
        for (i, (lba, data)) in written.iter().enumerate() {
            named("a write", e.write(*lba, data))?;
            if i == 1 {
                named("put_sealed", e.put_sealed().await)?;
                named("a commit", e.commit(CommitKind::Flush).await)?;
            }
        }
        named("the last commit", e.commit(CommitKind::Flush).await)?;

        let metas = commit_metas(&store, v).await?;
        if metas.len() < 3 {
            return Err(format!("{} segments recorded, want 3 or more", metas.len()));
        }
        let mut sum = 0;
        for m in &metas {
            let stored = named("a segment", store.get(&keys::segment(v, m.id), None).await)?;
            if m.len != stored.len() as u64 || m.blake3 != *blake3::hash(&stored).as_bytes() {
                return Err(format!(
                    "segment {}: its SegmentMeta (len {}) is not of the {} bytes stored",
                    m.id,
                    m.len,
                    stored.len()
                ));
            }
            sum += m.len;
        }
        if let Some(key) = leaks(store.inner(), &written).await? {
            return Err(format!("plaintext written is in {key}"));
        }
        let put = meter.figures().put_bytes[KeyKind::Segment.index()];
        if put != sum {
            return Err(format!(
                "the meter's segment bytes are {put}, the SegmentMeta lengths {sum}"
            ));
        }
        Ok(())
    })
}

#[test]
fn segments_are_sealed_and_their_meta_is_of_stored_bytes() {
    check_segments_are_sealed_and_their_meta_is_of_stored_bytes().unwrap();
}

// ------------------------------------------------------------- E-T12

/// A tampered segment of E-T12: what was done, its bytes, and the reads
/// that take a frame it changed, as (offset, length).
type Tampered = (&'static str, Vec<u8>, Vec<(u64, u64)>);

/// `bytes` with byte `at` flipped.
fn flipped(bytes: &[u8], at: u64) -> Vec<u8> {
    let mut out = bytes.to_vec();
    out[at as usize] ^= 0x01;
    out
}

/// E-T12 (the note's test 2, the engine's half): a segment with a byte
/// flipped at a frame's edge, with two frames swapped, or cut inside a
/// frame or at its end, reads as `EngineError::Crypt` wherever the read
/// takes a frame it changed, never as other bytes.
pub(super) fn check_a_tampered_segment_never_reads_as_data() -> Result<()> {
    run(async {
        let k = key();
        let store = MemoryStore::new();
        let v = vol(0x60);
        let cfg = sealed_cfg(&k);
        let mut e = create_sealed(&store, v, &k, cfg.clone()).await?;
        // 200 KiB: frames 0 to 2 whole, frame 3 of 8 KiB.
        let data = Rng::new(12).bytes(200 * KIB as usize);
        named("a write", e.write(0, &data))?;
        named("a commit", e.commit(CommitKind::Flush).await)?;
        let segs = segment_keys(&store, v).await?;
        let [seg] = segs.as_slice() else {
            return Err(format!("one segment, not {segs:?}"));
        };
        let whole = named("the segment", store.get(seg, None).await)?;

        // The control: the segment as stored reads.
        let e = reopen(&store, v, &k, cfg.clone()).await?;
        read_as_model(&e, 0, 200 * KIB, &data, "the segment as stored").await?;

        let mut swapped = whole.to_vec();
        swapped[..FS as usize].copy_from_slice(&whole[FS as usize..2 * FS as usize]);
        swapped[FS as usize..2 * FS as usize].copy_from_slice(&whole[..FS as usize]);
        let frame = |n: u64| (n * F, 4 * KIB);
        let all = (0, 200 * KIB);
        let cases: [Tampered; 5] = [
            (
                "a flipped byte at frame 0's end",
                flipped(&whole, FS - 1),
                vec![frame(0), all],
            ),
            (
                "a flipped byte at frame 1's start",
                flipped(&whole, FS),
                vec![frame(1), all],
            ),
            ("frames 0 and 1 swapped", swapped, vec![frame(0), frame(1)]),
            (
                "a segment cut inside frame 1",
                whole[..FS as usize + 100].to_vec(),
                vec![frame(1), all],
            ),
            (
                "a segment cut at frame 1's end",
                whole[..2 * FS as usize].to_vec(),
                vec![(F, 200 * KIB - F)],
            ),
        ];
        for (what, bytes, reads) in cases {
            put(&store, seg, bytes).await?;
            let e = reopen(&store, v, &k, cfg.clone()).await?;
            for (off, len) in reads {
                match e.read(off, len).await {
                    Err(EngineError::Crypt(_)) => {}
                    got => {
                        return Err(format!(
                            "{what}: a read of {off}+{len}: {:?}",
                            got.map(|b| b.len())
                        ))
                    }
                }
            }
        }
        Ok(())
    })
}

#[test]
fn a_tampered_segment_never_reads_as_data() {
    check_a_tampered_segment_never_reads_as_data().unwrap();
}

// ------------------------------------------------------------- E-T13

/// E-T13 (the note's test 13): an encrypted engine PUTs a segment only
/// where nothing is; another object at the segment's id fails the commit
/// with `SegmentIdReused`, the head unmoved and the writes kept; a PUT
/// that landed with its reply lost is read back at the retry's 412,
/// found equal, and the commit lands. A plain engine still PUTs with
/// `put`.
pub(super) fn check_segment_puts_are_conditional() -> Result<()> {
    run(async {
        let k = key();
        let mut rng = Rng::new(13);

        let rec = Recording::new();
        let cfg = EngineConfig {
            shard_bytes: SHARD,
            ..EngineConfig::default()
        };
        let mut p = named(
            "a plain create",
            Engine::create_volume(
                rec.clone(),
                ObjectRefStore::new(rec.clone()),
                vol(0x50),
                SIZE,
                cfg,
            )
            .await,
        )?;
        named("a plain write", p.write(0, &rng.bytes(8 * KIB as usize)))?;
        rec.clear();
        named("a plain commit", p.commit(CommitKind::Flush).await)?;
        let segs = segment_requests(&rec.log());
        if segs.len() != 1 || !segs[0].starts_with("PUT ") {
            return Err(format!("a plain commit's segment requests: {segs:?}"));
        }

        let rec = Recording::new();
        let fault = FaultStore::new(rec.clone());
        let v = vol(0x60);
        let cfg = sealed_cfg(&k);
        let mut e = create_sealed(&fault, v, &k, cfg.clone()).await?;
        named("a write", e.write(0, &rng.bytes(8 * KIB as usize)))?;
        rec.clear();
        named("a commit", e.commit(CommitKind::Flush).await)?;
        let segs = segment_requests(&rec.log());
        if segs.len() != 1 || !segs[0].starts_with("PUTIF ") {
            return Err(format!("a sealed commit's segment requests: {segs:?}"));
        }

        // Another object at the open segment's id.
        let data = rng.bytes(8 * KIB as usize);
        named("a write", e.write(8 * KIB, &data))?;
        let id = e.open_seg.as_ref().map(|s| s.id).ok_or("no open segment")?;
        let key = keys::segment(v, id);
        let other = b"another object at the segment's key".to_vec();
        put(&rec.inner, &key, other.clone()).await?;
        let before = e.head_commit_hash();
        let got = e.commit(CommitKind::Flush).await;
        if !matches!(got, Err(EngineError::SegmentIdReused(r)) if r == id) {
            return Err(format!(
                "another object at a segment's id: the commit: {:?}",
                got.map(|_| "landed")
            ));
        }
        let refs = ObjectRefStore::sealed(rec.inner.clone(), Arc::clone(&k));
        let head = named("the head", refs.get(v, "head").await)?.map(|h| h.commit);
        if head != Some(before) || e.head_commit_hash() != before {
            return Err(format!("a reused id: the head moved to {head:?}"));
        }
        let kept = named("a read", e.read(8 * KIB, 8 * KIB).await)?;
        if kept != data {
            return Err("a reused id: the writes were not kept".into());
        }
        if named("the other object", rec.inner.get(&key, None).await)? != other {
            return Err("a reused id: the other object was overwritten".into());
        }

        // The PUT lands and its reply is lost; the retry's 412 is read
        // back, equal.
        named("the other object", rec.inner.delete(&key).await)?;
        fault.arm_after(FaultOp::Put, "/seg/", 0).await;
        let got = e.commit(CommitKind::Flush).await;
        if !matches!(got, Err(EngineError::Store(_))) {
            return Err(format!("a lost reply: the commit: {got:?}"));
        }
        fault.disarm().await;
        rec.clear();
        let head = named("the retried commit", e.commit(CommitKind::Flush).await)?;
        let segs = segment_requests(&rec.log());
        if segs != [format!("PUTIF {key}"), format!("GET {key}")] {
            return Err(format!("the retried commit's segment requests: {segs:?}"));
        }
        let e = reopen(&rec.inner, v, &k, cfg).await?;
        if e.head_commit_hash() != head {
            return Err("a lost reply: the retried commit is not the head".into());
        }
        if named("a read", e.read(8 * KIB, 8 * KIB).await)? != data {
            return Err("a lost reply: the volume does not read its writes".into());
        }
        Ok(())
    })
}

#[test]
fn segment_puts_are_conditional() {
    check_segment_puts_are_conditional().unwrap();
}

// ------------------------------------------------------------- E-T14

/// E-T14 (the note's §3.4): the cold ranges of one read that share a
/// frame are fetched in one GET; ranges in frames apart, or in frames
/// that only touch, in one each; the short last frame is asked with a
/// range past the object's end, which the store clamps.
pub(super) fn check_a_frame_is_fetched_once_per_read() -> Result<()> {
    run(async {
        let k = key();
        let rec = Recording::new();
        let v = vol(0x60);
        let cfg = sealed_cfg(&k);
        let mut e = create_sealed(&rec, v, &k, cfg.clone()).await?;
        let len = 200 * KIB;
        let data = Rng::new(14).bytes(len as usize);
        named("a write", e.write(0, &data))?;
        named("a commit", e.commit(CommitKind::Flush).await)?;
        let segs = segment_keys(&rec.inner, v).await?;
        let [seg] = segs.as_slice() else {
            return Err(format!("one segment, not {segs:?}"));
        };

        let cases = [
            ("two ranges that share frame 0", (4 * KIB, 4 * KIB), 1),
            ("ranges in frames 0 and 2", (F, 72 * KIB), 2),
            (
                "ranges in frames 0 and 1, which touch",
                (60 * KIB, 8 * KIB),
                2,
            ),
        ];
        for (what, (off, zeroes), gets) in cases {
            let mut e = reopen(&rec, v, &k, cfg.clone()).await?;
            named(what, e.write_zeroes(off, zeroes))?;
            let mut model = data.clone();
            model[off as usize..(off + zeroes) as usize].fill(0);
            rec.clear();
            read_as_model(&e, 0, len, &model, what).await?;
            let seen = segment_gets(&rec.log());
            if seen.len() != gets {
                return Err(format!(
                    "{what}: {} GETs of the segment, want {gets}: {seen:?}",
                    seen.len()
                ));
            }
        }

        let e = reopen(&rec, v, &k, cfg).await?;
        rec.clear();
        read_as_model(&e, len - 4 * KIB, 4 * KIB, &data, "the last frame").await?;
        let seen = segment_gets(&rec.log());
        let want = format!("GET {seg} {}..{}", 3 * FS, 4 * FS);
        if seen != [want] {
            return Err(format!("the last frame: {seen:?}"));
        }
        let stored = named("the segment", rec.inner.get(seg, None).await)?.len() as u64;
        if stored >= 4 * FS {
            return Err(format!("the last frame is not short: {stored} bytes"));
        }
        Ok(())
    })
}

#[test]
fn a_frame_is_fetched_once_per_read() {
    check_a_frame_is_fetched_once_per_read().unwrap();
}
