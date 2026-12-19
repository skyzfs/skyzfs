//! `map --commit HEX` (M4.T0a; `docs/skyzfs-m4-t0-plan.md` §5): the
//! ranges of the volume whose content commit N changed against its
//! parent N-1, read from the public tree (`commit_extents`), for the
//! efficiency harness's Map(N). Read-only but for a reader's pin, held
//! while N is head (`map_with`, `pin.rs`). A clone (a volume with a
//! base) is out of scope and refused.
//!
//! Two rules, which must give the same runs for the uploader's commits
//! (a commit writes only new data, into new segments):
//!
//! - Rule A, the map: the extents of N whose target is data in one of
//!   the segments N introduced (the commit's `segments`), and the runs
//!   where N reads zeros (an explicit zero or a hole) and N-1 read data.
//! - Rule B, the cross-check: the boundary walk of N-1 against N, each
//!   target rebased to the run's start and a zero equal to a hole, as
//!   `skynbd-stream` computes its diff.
//!
//! Both are sorted and merged, adjacent runs of one kind joined, and cut
//! at the volume's shard boundaries (a write that straddles one is two
//! extents, as the tree holds it).
//!
//! Output, on agreement (exit 0):
//!
//! ```text
//! extent OFF LEN data|zero     (one per run, sorted)
//! parent HEX|none
//! segment ID LEN               (one per segment N introduced, in the
//!                               commit's order; its key is seg/ID: M4.T0b)
//! segments COUNT BYTES         (the segments N introduced, from the commit)
//! map_data_bytes N             (the bytes of the data runs)
//! segment_bytes stored         (an encrypted volume only: M4.5f step f8)
//! ```
//!
//! A segment's length is its bytes as stored (`SegmentMeta.len`): on an
//! encrypted volume the sealed frames, their tags and salts included,
//! which the last line says (the plan's §1.9: "labels segment bytes as
//! stored"); `map_data_bytes` is plaintext either way. On an encrypted
//! volume the superblock is verified under the volume's key and the trees
//! read with it.
//!
//! `commit none HEX` and exit 3 where the commit is not in the bucket;
//! exit 4 where the commit is there and its tree or its parent's cannot
//! be read (an object not there, that does not decode, or of another
//! hash), or where the two rules disagree (the harness's
//! `map_rules_agree`), with the first difference on stderr and nothing
//! on stdout. A commit that changed content-addressed (`Cas`) extents,
//! which the uploader never writes, is outside rule A and inside rule B,
//! so it ends with 4 as a disagreement (the review of #301).
//! Exit 2 for a clone, for a store that does not answer, and for a pin
//! that could not be taken or kept.
//! Fields are separated by tabs, as every other command's.

use std::collections::HashSet;

use skynbd_format::{Codec, Commit, Superblock, UnverifiedSuperblock};
use skynbd_store::ObjectStore;
use skynbd_types::{DataRef, Extent, SegmentId, Target, VolumeId};

use super::keyed::{agree, Failure, Volume};
use super::pin::{self, NoPause, Pause, Reading, Refs, Stage};
use super::{about_content, hex, open, Args, Opened};

/// What a run of the map holds at N.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Data, which the commit uploaded.
    Data,
    /// Zeros where N-1 read data: no bytes uploaded, reported apart.
    Zero,
}

/// A run: offset, length, kind.
pub(crate) type Run = (u64, u64, Kind);

/// The map of a commit, both rules agreeing.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Mapped {
    pub(crate) runs: Vec<Run>,
    pub(crate) parent: Option<[u8; 32]>,
    /// The segments the commit introduced: their count and bytes.
    pub(crate) segments: usize,
    pub(crate) segment_bytes: u64,
    /// Each segment the commit introduced, in its order: id and length.
    pub(crate) segment_list: Vec<(SegmentId, u64)>,
    /// Whether the volume is encrypted: the segments' bytes are sealed.
    pub(crate) sealed: bool,
}

impl Mapped {
    /// The bytes of the data runs.
    pub(crate) fn data_bytes(&self) -> u64 {
        data_bytes(&self.runs)
    }
}

/// The bytes of the data runs among `runs`.
pub(crate) fn data_bytes(runs: &[Run]) -> u64 {
    runs.iter().filter(|r| r.2 == Kind::Data).map(|r| r.1).sum()
}

/// What `map` found.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum MapGot {
    /// The commit is not in the bucket.
    Absent,
    /// The commit is there and its tree, or its parent's, is not.
    Unreadable(String),
    /// Rule A and rule B gave different runs.
    Disagree {
        a: Vec<Run>,
        b: Vec<Run>,
    },
    Map(Mapped),
}

/// Rule A over N's extents (`next`) and N-1's (`prev`), with the
/// segments N introduced.
pub(crate) fn rule_a(
    next: &[Extent],
    prev: &[Extent],
    introduced: &HashSet<SegmentId>,
    shard: u64,
) -> Vec<Run> {
    let mut runs: Vec<Run> = next
        .iter()
        .filter(|e| {
            matches!(&e.target, Target::Data(DataRef::Seg { segment, .. })
                if introduced.contains(segment))
        })
        .map(|e| (e.lba_start, e.len, Kind::Data))
        .collect();
    for (p, q) in windows(next, prev) {
        let was_data = matches!(at(prev, p), Some(e) if matches!(e.target, Target::Data(_)));
        if was_data && zeroish(at(next, p)) {
            runs.push((p, q - p, Kind::Zero));
        }
    }
    normalize(runs, shard)
}

/// Rule B over N's extents and N-1's.
pub(crate) fn rule_b(next: &[Extent], prev: &[Extent], shard: u64) -> Vec<Run> {
    diff(next, prev, Rebase::Yes, shard)
}

/// Whether the walk rebases each target to the run's start. Only
/// rule B's own test turns it off, to show that the rebasing matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rebase {
    Yes,
    #[cfg_attr(not(test), allow(dead_code))]
    No,
}

/// The boundary walk of `prev` against `next`.
pub(crate) fn diff(next: &[Extent], prev: &[Extent], rebase: Rebase, shard: u64) -> Vec<Run> {
    let mut runs = vec![];
    for (p, q) in windows(next, prev) {
        let (n, o) = (at(next, p), at(prev, p));
        if same_reading(o, n, p, rebase) {
            continue;
        }
        let kind = if zeroish(n) { Kind::Zero } else { Kind::Data };
        runs.push((p, q - p, kind));
    }
    normalize(runs, shard)
}

/// The comparison windows of a boundary walk: between consecutive
/// edges of either list's extents.
fn windows(a: &[Extent], b: &[Extent]) -> Vec<(u64, u64)> {
    let mut edges: Vec<u64> = a
        .iter()
        .chain(b)
        .flat_map(|e| [e.lba_start, e.lba_start + e.len])
        .collect();
    edges.sort_unstable();
    edges.dedup();
    edges.windows(2).map(|w| (w[0], w[1])).collect()
}

/// The extent of the sorted, disjoint `list` that holds `p`, if any.
fn at(list: &[Extent], p: u64) -> Option<&Extent> {
    let i = list.partition_point(|e| e.lba_start <= p);
    let e = list.get(i.checked_sub(1)?)?;
    (p < e.lba_start + e.len).then_some(e)
}

/// Does the volume read zeros there: an explicit zero or a hole?
fn zeroish(e: Option<&Extent>) -> bool {
    matches!(e.map(|e| &e.target), None | Some(Target::Zero))
}

/// The target of `e` at `p`: rebased to `p`, or as the extent holds it.
fn target_at(e: &Extent, p: u64, rebase: Rebase) -> Target {
    let delta = p - e.lba_start;
    match (&e.target, rebase) {
        (_, Rebase::No) | (Target::Zero, _) => e.target.clone(),
        (Target::Data(DataRef::Seg { segment, offset }), Rebase::Yes) => {
            Target::Data(DataRef::Seg {
                segment: *segment,
                offset: offset + delta,
            })
        }
        (Target::Data(DataRef::Cas { hash, offset }), Rebase::Yes) => Target::Data(DataRef::Cas {
            hash: *hash,
            offset: offset + delta,
        }),
    }
}

/// Does position `p` read the same under `a` and `b`? A zero equals a
/// hole (`skynbd-stream`'s `same_reading`).
fn same_reading(a: Option<&Extent>, b: Option<&Extent>, p: u64, rebase: Rebase) -> bool {
    if zeroish(a) && zeroish(b) {
        return true;
    }
    match (a, b) {
        (Some(x), Some(y)) => target_at(x, p, rebase) == target_at(y, p, rebase),
        _ => false,
    }
}

/// `runs` sorted, adjacent runs of one kind joined, and cut at the
/// boundaries of shards of `shard` bytes.
pub(crate) fn normalize(mut runs: Vec<Run>, shard: u64) -> Vec<Run> {
    runs.sort_by_key(|r| r.0);
    let mut merged: Vec<Run> = Vec::with_capacity(runs.len());
    for r in runs.into_iter().filter(|r| r.1 > 0) {
        match merged.last_mut() {
            Some(m) if m.2 == r.2 && m.0 + m.1 == r.0 => m.1 += r.1,
            _ => merged.push(r),
        }
    }
    let mut out = Vec::with_capacity(merged.len());
    for (mut start, len, kind) in merged {
        let end = start + len;
        while start < end {
            let stop = start
                .checked_div(shard)
                .map_or(end, |no| ((no + 1) * shard).min(end));
            out.push((start, stop - start, kind));
            start = stop;
        }
    }
    out
}

/// `map` on any store.
pub(crate) async fn map_on<S: ObjectStore>(
    store: &S,
    vol: &Volume,
    commit: [u8; 32],
) -> Result<MapGot, String> {
    let (volume, vol) = (vol, vol.id);
    let bkey = skynbd_engine::keys::clone_base(vol);
    if store
        .exists(&bkey)
        .await
        .map_err(|e| format!("exists {bkey}: {e}"))?
    {
        return Err(format!(
            "volume {vol} is a clone (it has {bkey}): out of map's scope"
        ));
    }
    let c = match read_commit(store, vol, &commit).await? {
        Read::Absent => return Ok(MapGot::Absent),
        Read::Unreadable(why) => return Ok(MapGot::Unreadable(why)),
        Read::Commit(c) => c,
    };
    let sbkey = skynbd_engine::keys::superblock(vol, 0);
    let shard = match store.get(&sbkey, None).await {
        Ok(b) => match superblock_of(&b, volume) {
            Ok(sb) => sb.shard_bytes,
            Err(skynbd_format::FormatError::SealedWherePlain { .. }) => {
                return Err(format!("{sbkey}: {}", super::keyed::ENCRYPTED_WORDS))
            }
            Err(e) => return Ok(MapGot::Unreadable(format!("{sbkey}: {e}"))),
        },
        Err(skynbd_store::StoreError::NotFound(_)) => {
            return Ok(MapGot::Unreadable(format!("{sbkey} is not there")))
        }
        Err(e) => return Err(format!("{sbkey}: {e}")),
    };
    let next = match tree(store, volume, &commit).await? {
        Ok(e) => e,
        Err(why) => return Ok(MapGot::Unreadable(why)),
    };
    let prev = match c.parent {
        None => vec![],
        Some(p) => match tree(store, volume, &p).await? {
            Ok(e) => e,
            Err(why) => return Ok(MapGot::Unreadable(format!("the parent: {why}"))),
        },
    };
    let introduced: HashSet<SegmentId> = c.segments.iter().map(|s| s.id).collect();
    let a = rule_a(&next, &prev, &introduced, shard);
    let b = rule_b(&next, &prev, shard);
    if a != b {
        return Ok(MapGot::Disagree { a, b });
    }
    Ok(MapGot::Map(Mapped {
        runs: a,
        parent: c.parent,
        segments: c.segments.len(),
        segment_bytes: c.segments.iter().map(|s| s.len).sum(),
        segment_list: c.segments.iter().map(|s| (s.id, s.len)).collect(),
        sealed: volume.key.is_some(),
    }))
}

/// The superblock `bytes` of `vol`: decoded where it is plain, verified
/// under its key (its MAC, no KDF) where it is encrypted.
fn superblock_of(bytes: &[u8], vol: &Volume) -> Result<Superblock, skynbd_format::FormatError> {
    match &vol.key {
        None => Superblock::decode(bytes),
        Some(key) => Ok(UnverifiedSuperblock::parse(bytes)?
            .verify(key, vol.id, None)?
            .plain()
            .clone()),
    }
}

/// `map` under a reader's pin (`pin.rs`): while `commit` is head, the
/// pin holds it and its parent, both read; otherwise no pin is taken,
/// and a line on stderr says so. The pin is checked before the read and
/// after it: a read that outlived its pin is the rig's own error. The
/// refs store agrees with the volume before the first request (D-T16).
pub(crate) async fn map_with<S: ObjectStore + Clone + 'static, P: Pause>(
    store: &S,
    refs: &Refs<S>,
    vol: &Volume,
    commit: [u8; 32],
    rd: &Reading,
    pause: &mut P,
) -> Result<MapGot, String> {
    agree(&**refs, vol)?;
    let (volume, vol) = (vol, vol.id);
    // The parent, from the commit's own bytes checked against its name:
    // a fact of the commit, and what the pin must hold with it. Where
    // the commit cannot be read, `map_on` says so, with no pin.
    let mut held = match read_commit(store, vol, &commit).await? {
        Read::Commit(c) => pin::pin_head(store, refs, vol, commit, c.parent, rd, pause).await?,
        Read::Absent | Read::Unreadable(_) => pin::Held::none(),
    };
    if !held.pinned() {
        eprintln!("{}", pin::unpinned_note(&commit));
    }
    pause.at(Stage::Pinned).await;
    let got = match held.check().await {
        Ok(()) => match map_on(store, volume, commit).await {
            Ok(got) => held.check().await.map(|()| got),
            Err(e) => Err(e),
        },
        Err(e) => Err(e),
    };
    held.release().await;
    got
}

/// A commit object as `map` reads it.
enum Read {
    Absent,
    Unreadable(String),
    Commit(Commit),
}

/// The commit named `hash` from `vol`'s namespace, checked against its
/// name as `log` checks it. Err is the rig's own error.
async fn read_commit<S: ObjectStore>(
    store: &S,
    vol: VolumeId,
    hash: &[u8; 32],
) -> Result<Read, String> {
    let key = skynbd_engine::keys::commit(vol, hash);
    let bytes = match store.get(&key, None).await {
        Ok(b) => b,
        Err(skynbd_store::StoreError::NotFound(_)) => return Ok(Read::Absent),
        Err(e) => return Err(format!("get {key}: {e}")),
    };
    if blake3::hash(&bytes).as_bytes() != hash {
        return Ok(Read::Unreadable(format!(
            "the commit {} holds bytes of another hash",
            hex(hash)
        )));
    }
    Ok(match Commit::decode(&bytes) {
        Ok(c) => Read::Commit(c),
        Err(e) => Read::Unreadable(format!("the commit {} does not decode: {e}", hex(hash))),
    })
}

/// The extents of the commit `hash` from its tree: Ok(Err(why)) where
/// the bucket's content cannot be read, Err where the store does not
/// answer.
async fn tree<S: ObjectStore>(
    store: &S,
    vol: &Volume,
    hash: &[u8; 32],
) -> Result<Result<Vec<Extent>, String>, String> {
    match skynbd_engine::commit_extents(store, vol.id, &vol.encryption(), hash).await {
        Ok(e) => Ok(Ok(e)),
        Err(e) if about_content(&e) => Ok(Err(format!("the tree of {}: {e}", hex(hash)))),
        Err(e) => Err(format!("the tree of {}: {e}", hex(hash))),
    }
}

/// `map`'s lines on stdout, its line on stderr, if any, and its exit
/// code.
pub(crate) fn map_said(commit: &[u8; 32], got: &MapGot) -> (Vec<String>, Option<String>, u8) {
    match got {
        MapGot::Absent => (vec![format!("commit\tnone\t{}", hex(commit))], None, 3),
        MapGot::Unreadable(why) => (vec![], Some(why.clone()), 4),
        MapGot::Disagree { a, b } => {
            let first = a
                .iter()
                .zip(b)
                .position(|(x, y)| x != y)
                .unwrap_or(a.len().min(b.len()));
            let show = |r: Option<&Run>| {
                r.map_or("nothing".to_string(), |r| {
                    format!("{} {} {}", r.0, r.1, kind_word(r.2))
                })
            };
            let why = format!(
                "the rules disagree at run {first}: rule A has {}, rule B has {} ({} and {} runs)",
                show(a.get(first)),
                show(b.get(first)),
                a.len(),
                b.len()
            );
            (vec![], Some(why), 4)
        }
        MapGot::Map(m) => {
            let mut lines: Vec<String> = m
                .runs
                .iter()
                .map(|r| format!("extent\t{}\t{}\t{}", r.0, r.1, kind_word(r.2)))
                .collect();
            lines.push(format!(
                "parent\t{}",
                m.parent.map_or("none".to_string(), |p| hex(&p))
            ));
            for (id, len) in &m.segment_list {
                lines.push(format!("segment\t{id}\t{len}"));
            }
            lines.push(format!("segments\t{}\t{}", m.segments, m.segment_bytes));
            lines.push(format!("map_data_bytes\t{}", m.data_bytes()));
            if m.sealed {
                lines.push("segment_bytes\tstored".to_string());
            }
            (lines, None, 0)
        }
    }
}

fn kind_word(k: Kind) -> &'static str {
    match k {
        Kind::Data => "data",
        Kind::Zero => "zero",
    }
}

/// `map` -> the exit code.
pub(crate) async fn map(a: &Args) -> Result<u8, Failure> {
    let Some(commit) = a.commit else {
        return Err(Failure::from("map needs --commit".to_string()));
    };
    let Opened { store, refs, vol } = open(a).await?;
    let got = map_with(
        &store,
        &refs,
        &vol,
        commit,
        &Reading::default(),
        &mut NoPause,
    )
    .await?;
    let (lines, err, code) = map_said(&commit, &got);
    for l in lines {
        println!("{l}");
    }
    if let Some(e) = err {
        eprintln!(
            "skyzfs-nodeb: map of {} of volume {}: {e}",
            hex(&commit),
            a.volume
        );
    }
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use skynbd_engine::{Engine, EngineConfig};
    use skynbd_format::{CommitKind, Node};
    use skynbd_refs::{ObjectRefStore, RefStore};
    use skynbd_store::{FaultOp, FaultStore, MemoryStore};
    use std::sync::Arc;

    const SHARD: u64 = 128 << 20;
    const B: u64 = 4096;

    type Eng<S> = Engine<S, Arc<ObjectRefStore<S>>>;

    async fn volume<S: ObjectStore + Clone + 'static>(
        store: S,
        name: &str,
        size: u64,
    ) -> (VolumeId, Eng<S>) {
        let refs = Arc::new(ObjectRefStore::new(store.clone()));
        let vol = crate::volume_id(name);
        let cfg = EngineConfig {
            shard_bytes: SHARD,
            ..EngineConfig::default()
        };
        let eng = Engine::create_volume(store, refs, vol, size, cfg)
            .await
            .expect("create");
        (vol, eng)
    }

    /// A small deterministic generator (xorshift64*).
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
        fn bytes(&mut self, n: usize) -> Vec<u8> {
            let mut v = Vec::with_capacity(n + 8);
            while v.len() < n {
                v.extend_from_slice(&self.next().to_le_bytes());
            }
            v.truncate(n);
            v
        }
    }

    /// The commit's object, decoded.
    async fn commit_of<S: ObjectStore>(store: &S, vol: VolumeId, c: &[u8; 32]) -> Commit {
        let b = store
            .get(&skynbd_engine::keys::commit(vol, c), None)
            .await
            .expect("commit");
        Commit::decode(&b).expect("decode")
    }

    async fn extents<S: ObjectStore>(store: &S, vol: VolumeId, c: &[u8; 32]) -> Vec<Extent> {
        skynbd_engine::commit_extents(store, vol, &skynbd_engine::Encryption::Plain, c)
            .await
            .expect("extents")
    }

    fn introduced(c: &Commit) -> HashSet<SegmentId> {
        c.segments.iter().map(|s| s.id).collect()
    }

    fn mapped(got: MapGot) -> Mapped {
        match got {
            MapGot::Map(m) => m,
            other => panic!("not a map: {other:?}"),
        }
    }

    /// The 4 KiB blocks where the content at `next` differs from the
    /// content at `prev`, as runs: zero where `next` reads zeros.
    async fn read_differs(
        store: &MemoryStore,
        vol: VolumeId,
        prev: [u8; 32],
        next: [u8; 32],
        size: u64,
    ) -> Vec<Run> {
        let refs = Arc::new(ObjectRefStore::new(store.clone()));
        let open = |c| {
            Engine::open_at_commit(
                store.clone(),
                Arc::clone(&refs),
                vol,
                c,
                EngineConfig::default(),
            )
        };
        let (a, b) = (open(prev).await.expect("N-1"), open(next).await.expect("N"));
        let (old, new) = (
            a.read(0, size).await.expect("read"),
            b.read(0, size).await.expect("read"),
        );
        let mut runs = vec![];
        for (k, (o, n)) in old
            .chunks(B as usize)
            .zip(new.chunks(B as usize))
            .enumerate()
        {
            if o != n {
                let kind = if n.iter().all(|&x| x == 0) {
                    Kind::Zero
                } else {
                    Kind::Data
                };
                runs.push((k as u64 * B, B, kind));
            }
        }
        normalize(runs, SHARD)
    }

    /// Plan §5, test 1: random writes over three commits. Rule A's runs
    /// of N are the blocks whose content differs from N-1's, its data
    /// bytes are `skynbd-stream`'s diff's, and `map` reports them.
    #[tokio::test]
    async fn the_map_is_what_changed_and_what_the_stream_sends() {
        let store = MemoryStore::new();
        let size = 4 << 20;
        let (vol, mut eng) = volume(store.clone(), "map-random", size).await;
        let mut rng = Rng(0x5eed_0001);
        let mut commits = vec![];
        for _ in 0..3 {
            for _ in 0..24 {
                let at = rng.below(size / B - 16) * B;
                let len = (1 + rng.below(16)) * B;
                if rng.below(5) == 0 {
                    eng.write_zeroes(at, len).expect("zeroes");
                } else {
                    eng.write(at, &rng.bytes(len as usize)).expect("write");
                }
            }
            commits.push(eng.commit(CommitKind::Flush).await.expect("commit"));
        }
        for w in commits.windows(2) {
            let (prev, next) = (w[0], w[1]);
            let c = commit_of(&store, vol, &next).await;
            assert_eq!(c.parent, Some(prev));
            let (ne, pe) = (
                extents(&store, vol, &next).await,
                extents(&store, vol, &prev).await,
            );
            let a = rule_a(&ne, &pe, &introduced(&c), SHARD);
            assert!(!a.is_empty());
            assert!(a.iter().any(|r| r.2 == Kind::Zero), "{a:?}");
            assert_eq!(a, read_differs(&store, vol, prev, next, size).await);
            assert_eq!(a, rule_b(&ne, &pe, SHARD));
            let refs = Arc::new(ObjectRefStore::new(store.clone()));
            let mut out = vec![];
            let sent = skynbd_stream::send(
                store.clone(),
                refs,
                vol,
                Some(prev),
                next,
                EngineConfig::default(),
                &mut out,
            )
            .await
            .expect("send");
            assert_eq!(data_bytes(&a), sent.data_bytes);
            let m = mapped(
                map_on(&store, &Volume::plain(vol), next)
                    .await
                    .expect("map"),
            );
            assert_eq!(m.runs, a);
            assert_eq!(m.parent, Some(prev));
            assert_eq!(m.segments, c.segments.len());
            assert_eq!(
                m.segment_bytes,
                c.segments.iter().map(|s| s.len).sum::<u64>()
            );
            assert!(m.data_bytes() <= m.segment_bytes);
        }
    }

    /// Plan §5, test 2: a commit made after a failed commit names the
    /// failed attempt's segments, and the two rules still agree.
    #[tokio::test]
    async fn a_commit_after_a_failed_commit_carries_its_segments() {
        let store = FaultStore::new(MemoryStore::new());
        let (vol, mut eng) = volume(store.clone(), "map-failed", 4 << 20).await;
        let mut rng = Rng(0x5eed_0002);
        eng.write(0, &rng.bytes(64 << 10)).expect("write");
        let first = eng.commit(CommitKind::Flush).await.expect("commit");
        eng.write(1 << 20, &rng.bytes(32 << 10)).expect("write");
        store.arm(FaultOp::Put, "/commit/", 0).await;
        assert!(eng.commit(CommitKind::Flush).await.is_err());
        store.disarm().await;
        let segs = store
            .list(&format!("{}seg/", skynbd_engine::keys::volume_prefix(vol)))
            .await
            .expect("list");
        let first_segs: Vec<String> = commit_of(&store, vol, &first)
            .await
            .segments
            .iter()
            .map(|s| s.id.to_string())
            .collect();
        let lost: Vec<&String> = segs
            .iter()
            .filter(|k| !first_segs.iter().any(|f| k.ends_with(f.as_str())))
            .collect();
        assert!(!lost.is_empty(), "the failed attempt put no segment");
        eng.write(2 << 20, &rng.bytes(16 << 10)).expect("write");
        let next = eng.commit(CommitKind::Flush).await.expect("commit");
        let c = commit_of(&store, vol, &next).await;
        assert_eq!(c.parent, Some(first));
        for k in &lost {
            assert!(
                c.segments.iter().any(|s| k.ends_with(&s.id.to_string())),
                "{k} is not among the commit's segments"
            );
        }
        let m = mapped(
            map_on(&store, &Volume::plain(vol), next)
                .await
                .expect("map"),
        );
        assert_eq!(
            m.runs,
            vec![
                (1 << 20, 32 << 10, Kind::Data),
                (2 << 20, 16 << 10, Kind::Data)
            ]
        );
        assert_eq!(m.segments, c.segments.len());
        // The harness's u_segments_match (plan §3) reads each segment's
        // key and length from these lines, the failed attempt's included.
        let (lines, _, _) = map_said(&next, &MapGot::Map(m));
        let listed: Vec<&String> = lines
            .iter()
            .filter(|l| l.starts_with("segment\t"))
            .collect();
        assert_eq!(listed.len(), c.segments.len());
        for s in &c.segments {
            let want = format!("segment\t{}\t{}", s.id, s.len);
            assert!(lines.contains(&want), "{want} not in {lines:?}");
            assert!(skynbd_engine::keys::segment(vol, s.id).ends_with(&format!("seg/{}", s.id)));
        }
        let at = |p: &str| lines.iter().position(|l| l.starts_with(p)).expect(p);
        assert!(at("parent\t") < at("segment\t") && at("segment\t") < at("segments\t"));
    }

    /// Plan §5, test 3: a write across a 128 MiB shard boundary is two
    /// extents that sum to the write.
    #[tokio::test]
    async fn a_write_across_a_shard_boundary_is_two_extents() {
        let store = MemoryStore::new();
        let (vol, mut eng) = volume(store.clone(), "map-shard", 2 * SHARD).await;
        let mut rng = Rng(0x5eed_0003);
        eng.write(0, &rng.bytes(B as usize)).expect("write");
        eng.commit(CommitKind::Flush).await.expect("commit");
        eng.write(SHARD - 2 * B, &rng.bytes(4 * B as usize))
            .expect("write");
        let next = eng.commit(CommitKind::Flush).await.expect("commit");
        let m = mapped(
            map_on(&store, &Volume::plain(vol), next)
                .await
                .expect("map"),
        );
        assert_eq!(
            m.runs,
            vec![
                (SHARD - 2 * B, 2 * B, Kind::Data),
                (SHARD, 2 * B, Kind::Data)
            ]
        );
        assert_eq!(m.data_bytes(), 4 * B);
        let (lines, _, code) = map_said(&next, &MapGot::Map(m));
        assert_eq!(code, 0);
        assert_eq!(
            lines[0],
            format!("extent\t{}\t{}\tdata", SHARD - 2 * B, 2 * B)
        );
        assert_eq!(lines[1], format!("extent\t{SHARD}\t{}\tdata", 2 * B));
    }

    /// Plan §5, test 4: a block rewritten with the content it had is in
    /// the map: the commit uploaded it again, in a new segment.
    #[tokio::test]
    async fn a_block_rewritten_with_its_own_content_is_in_the_map() {
        let store = MemoryStore::new();
        let (vol, mut eng) = volume(store.clone(), "map-same", 1 << 20).await;
        let block = Rng(0x5eed_0004).bytes(B as usize);
        eng.write(8 * B, &block).expect("write");
        let prev = eng.commit(CommitKind::Flush).await.expect("commit");
        eng.write(8 * B, &block).expect("write");
        let next = eng.commit(CommitKind::Flush).await.expect("commit");
        assert!(read_differs(&store, vol, prev, next, 1 << 20)
            .await
            .is_empty());
        let m = mapped(
            map_on(&store, &Volume::plain(vol), next)
                .await
                .expect("map"),
        );
        assert_eq!(m.runs, vec![(8 * B, B, Kind::Data)]);
        assert_eq!(m.segment_bytes, B);
    }

    /// Plan §5, test 5: zeros over data are in the map as `zero`; zeros
    /// over a hole are not.
    #[tokio::test]
    async fn zeros_over_data_are_in_the_map_and_over_a_hole_are_not() {
        let store = MemoryStore::new();
        let (vol, mut eng) = volume(store.clone(), "map-zero", 1 << 20).await;
        eng.write(0, &Rng(0x5eed_0005).bytes(4 * B as usize))
            .expect("write");
        let prev = eng.commit(CommitKind::Flush).await.expect("commit");
        eng.write_zeroes(B, 2 * B).expect("zeroes over data");
        eng.write_zeroes(64 * B, 4 * B).expect("zeroes over a hole");
        let next = eng.commit(CommitKind::Flush).await.expect("commit");
        let m = mapped(
            map_on(&store, &Volume::plain(vol), next)
                .await
                .expect("map"),
        );
        assert_eq!(m.runs, vec![(B, 2 * B, Kind::Zero)]);
        assert_eq!(m.data_bytes(), 0);
        assert_eq!(m.parent, Some(prev));
        let (lines, err, code) = map_said(&next, &MapGot::Map(m));
        assert_eq!((err, code), (None, 0));
        assert_eq!(
            lines,
            vec![
                format!("extent\t{B}\t{}\tzero", 2 * B),
                format!("parent\t{}", hex(&prev)),
                "segments\t0\t0".to_string(),
                "map_data_bytes\t0".to_string(),
            ]
        );
    }

    /// Plan §5, test 6, first plant: a map that takes in N-1's segments
    /// as well differs from rule B and holds more data than N's segments.
    #[tokio::test]
    async fn plant_a_map_with_the_parents_segments_is_caught() {
        let store = MemoryStore::new();
        let (vol, mut eng) = volume(store.clone(), "map-plant-old", 4 << 20).await;
        let mut rng = Rng(0x5eed_0006);
        eng.write(0, &rng.bytes(1 << 20)).expect("write");
        let prev = eng.commit(CommitKind::Flush).await.expect("commit");
        eng.write(2 << 20, &rng.bytes(B as usize)).expect("write");
        let next = eng.commit(CommitKind::Flush).await.expect("commit");
        let (c, p) = (
            commit_of(&store, vol, &next).await,
            commit_of(&store, vol, &prev).await,
        );
        let (ne, pe) = (
            extents(&store, vol, &next).await,
            extents(&store, vol, &prev).await,
        );
        let good = rule_a(&ne, &pe, &introduced(&c), SHARD);
        assert_eq!(good, rule_b(&ne, &pe, SHARD));
        let mut both = introduced(&c);
        both.extend(introduced(&p));
        let planted = rule_a(&ne, &pe, &both, SHARD);
        assert_ne!(planted, rule_b(&ne, &pe, SHARD), "rule A = rule B");
        let seg_bytes: u64 = c.segments.iter().map(|s| s.len).sum();
        assert!(
            data_bytes(&planted) > seg_bytes,
            "map_data_bytes {} <= segments {seg_bytes}",
            data_bytes(&planted)
        );
    }

    /// A commit put by hand on `parent` with `extents` (each within one
    /// shard) and no segments of its own: the second plant's commit.
    async fn commit_by_hand(
        store: &MemoryStore,
        vol: VolumeId,
        parent: [u8; 32],
        extents: &[Extent],
        size: u64,
    ) -> [u8; 32] {
        let mut roots: Vec<Option<[u8; 32]>> = vec![None; size.div_ceil(SHARD) as usize];
        for (no, root) in roots.iter_mut().enumerate() {
            let mine: Vec<Extent> = extents
                .iter()
                .filter(|e| e.lba_start / SHARD == no as u64)
                .cloned()
                .collect();
            if mine.is_empty() {
                continue;
            }
            let leaf = Node::leaf_from_extents(&mine).expect("leaf");
            let h = leaf.content_hash().expect("hash");
            store
                .put(
                    &skynbd_engine::keys::node(vol, &h),
                    leaf.encode().expect("encode").into(),
                )
                .await
                .expect("put");
            *root = Some(h);
        }
        let index = Node::ShardIndex(roots);
        let ih = index.content_hash().expect("hash");
        store
            .put(
                &skynbd_engine::keys::node(vol, &ih),
                index.encode().expect("encode").into(),
            )
            .await
            .expect("put");
        let c = Commit {
            vol_id: vol,
            parent: Some(parent),
            shard_index: ih,
            segments: vec![],
            flush_seq: 99,
            created_at_ms: 1,
            kind: CommitKind::Flush,
            group: None,
            epoch: 0,
        };
        let h = c.content_hash().expect("hash");
        store
            .put(
                &skynbd_engine::keys::commit(vol, &h),
                c.encode().expect("encode").into(),
            )
            .await
            .expect("put");
        h
    }

    /// Plan §5, test 6, second plant: a commit that refers to an old
    /// segment at a new place changed what the volume reads there and
    /// uploaded nothing for it. Rule A misses it, rule B sees it: exit 4.
    #[tokio::test]
    async fn plant_an_old_segment_at_a_new_place_is_caught() {
        let store = MemoryStore::new();
        let size = 1 << 20;
        let (vol, mut eng) = volume(store.clone(), "map-plant-move", size).await;
        eng.write(0, &Rng(0x5eed_0007).bytes(2 * B as usize))
            .expect("write");
        let prev = eng.commit(CommitKind::Flush).await.expect("commit");
        let mut ex = extents(&store, vol, &prev).await;
        let Target::Data(DataRef::Seg { segment, .. }) = ex[0].target.clone() else {
            panic!("not a segment: {:?}", ex[0]);
        };
        ex.push(
            Extent::new(32 * B, B, Target::Data(DataRef::Seg { segment, offset: 0 }))
                .expect("extent"),
        );
        let planted = commit_by_hand(&store, vol, prev, &ex, size).await;
        let got = map_on(&store, &Volume::plain(vol), planted)
            .await
            .expect("map");
        assert_eq!(
            got,
            MapGot::Disagree {
                a: vec![],
                b: vec![(32 * B, B, Kind::Data)]
            }
        );
        let (lines, err, code) = map_said(&planted, &got);
        assert_eq!(code, 4);
        assert!(lines.is_empty(), "{lines:?}");
        assert!(err.expect("why").contains("rules"));
    }

    /// Plan §5, test 6, third plant: without rebasing, the tail of an
    /// extent split by a write in its middle reads as a change.
    #[tokio::test]
    async fn plant_a_diff_without_rebasing_is_caught() {
        let store = MemoryStore::new();
        let (vol, mut eng) = volume(store.clone(), "map-plant-rebase", 1 << 20).await;
        let mut rng = Rng(0x5eed_0008);
        eng.write(0, &rng.bytes(3 * B as usize)).expect("write");
        let prev = eng.commit(CommitKind::Flush).await.expect("commit");
        eng.write(B, &rng.bytes(B as usize)).expect("write");
        let next = eng.commit(CommitKind::Flush).await.expect("commit");
        let c = commit_of(&store, vol, &next).await;
        let (ne, pe) = (
            extents(&store, vol, &next).await,
            extents(&store, vol, &prev).await,
        );
        assert_eq!(ne.len(), 3, "{ne:?}");
        let a = rule_a(&ne, &pe, &introduced(&c), SHARD);
        assert_eq!(a, vec![(B, B, Kind::Data)]);
        assert_eq!(rule_b(&ne, &pe, SHARD), a);
        let planted = diff(&ne, &pe, Rebase::No, SHARD);
        assert_eq!(planted, vec![(B, 2 * B, Kind::Data)]);
    }

    /// The commit's absence, a tree that cannot be read, a parent that
    /// cannot be read, and a clone.
    #[tokio::test]
    async fn map_says_what_it_could_not_read() {
        let store = MemoryStore::new();
        let (vol, mut eng) = volume(store.clone(), "map-gone", 1 << 20).await;
        eng.write(0, &Rng(0x5eed_0009).bytes(B as usize))
            .expect("write");
        let prev = eng.commit(CommitKind::Flush).await.expect("commit");
        eng.write(B, &Rng(0x5eed_000a).bytes(B as usize))
            .expect("write");
        let next = eng.commit(CommitKind::Flush).await.expect("commit");

        let unknown = [9u8; 32];
        let got = map_on(&store, &Volume::plain(vol), unknown)
            .await
            .expect("map");
        assert_eq!(got, MapGot::Absent);
        assert_eq!(
            map_said(&unknown, &got),
            (vec![format!("commit\tnone\t{}", hex(&unknown))], None, 3)
        );

        // A tree node of N gone.
        let index = commit_of(&store, vol, &next).await.shard_index;
        let nkey = skynbd_engine::keys::node(vol, &index);
        let nbytes = store.get(&nkey, None).await.expect("node");
        store.delete(&nkey).await.expect("delete");
        let got = map_on(&store, &Volume::plain(vol), next)
            .await
            .expect("map");
        assert!(matches!(got, MapGot::Unreadable(_)), "{got:?}");
        assert_eq!(map_said(&next, &got).2, 4);
        store.put(&nkey, nbytes).await.expect("put back");

        // The parent's object holds other bytes.
        let pkey = skynbd_engine::keys::commit(vol, &prev);
        let pbytes = store.get(&pkey, None).await.expect("parent");
        let mut bad = pbytes.to_vec();
        let last = bad.len() - 1;
        bad[last] ^= 1;
        store.put(&pkey, bad.into()).await.expect("put");
        let got = map_on(&store, &Volume::plain(vol), next)
            .await
            .expect("map");
        assert!(matches!(got, MapGot::Unreadable(_)), "{got:?}");
        store.put(&pkey, pbytes).await.expect("put back");

        // N's own object holds another commit's bytes, which decode.
        let key = skynbd_engine::keys::commit(vol, &next);
        let bytes = store.get(&key, None).await.expect("commit");
        let theirs = store
            .get(&skynbd_engine::keys::commit(vol, &prev), None)
            .await
            .expect("parent");
        store.put(&key, theirs).await.expect("put");
        let got = map_on(&store, &Volume::plain(vol), next)
            .await
            .expect("map");
        assert!(
            matches!(got, MapGot::Unreadable(ref why) if why.contains("another hash")),
            "{got:?}"
        );
        store.put(&key, bytes).await.expect("put back");
        assert!(matches!(
            map_on(&store, &Volume::plain(vol), next)
                .await
                .expect("map"),
            MapGot::Map(_)
        ));

        // A clone is out of scope: the rig's own error.
        let cb = skynbd_format::CloneBase {
            base_vol: crate::volume_id("map-base"),
            base_commit: prev,
            created_at_ms: 1,
        };
        store
            .put(
                &skynbd_engine::keys::clone_base(vol),
                cb.encode().expect("encode").into(),
            )
            .await
            .expect("put");
        let err = map_on(&store, &Volume::plain(vol), next)
            .await
            .expect_err("a clone");
        assert!(err.contains("clone"), "{err}");
    }

    /// The disagreement names the first run where the rules differ.
    #[test]
    fn a_disagreement_is_exit_4_with_nothing_on_stdout() {
        let got = MapGot::Disagree {
            a: vec![(0, B, Kind::Data)],
            b: vec![(0, B, Kind::Data), (B, B, Kind::Zero)],
        };
        let (lines, err, code) = map_said(&[1; 32], &got);
        assert!(lines.is_empty());
        assert_eq!(code, 4);
        let err = err.expect("why");
        assert!(err.contains(&format!("{B}")), "{err}");
        assert_eq!(
            map_said(&[1; 32], &MapGot::Unreadable("x".into())),
            (vec![], Some("x".to_string()), 4)
        );
    }

    /// Runs are sorted, adjacent runs of one kind joined, and cut at the
    /// shard boundaries.
    #[test]
    fn runs_are_sorted_merged_and_cut_at_shards() {
        let runs = vec![
            (3 * B, B, Kind::Data),
            (0, B, Kind::Data),
            (B, 2 * B, Kind::Data),
            (4 * B, B, Kind::Zero),
            (SHARD - B, 3 * B, Kind::Data),
        ];
        assert_eq!(
            normalize(runs, SHARD),
            vec![
                (0, 4 * B, Kind::Data),
                (4 * B, B, Kind::Zero),
                (SHARD - B, B, Kind::Data),
                (SHARD, 2 * B, Kind::Data),
            ]
        );
    }

    /// A first commit has no parent: its map is its data.
    #[tokio::test]
    async fn the_first_commit_has_no_parent() {
        let store = MemoryStore::new();
        let refs = Arc::new(ObjectRefStore::new(store.clone()));
        let vol = crate::volume_id("map-root");
        Engine::create_volume(
            store.clone(),
            Arc::clone(&refs),
            vol,
            1 << 20,
            EngineConfig::default(),
        )
        .await
        .expect("create");
        let root = refs
            .get(vol, "head")
            .await
            .expect("refs")
            .expect("head")
            .commit;
        let m = mapped(
            map_on(&store, &Volume::plain(vol), root)
                .await
                .expect("map"),
        );
        assert_eq!(m.parent, None);
        assert!(m.runs.is_empty());
        let (lines, _, _) = map_said(&root, &MapGot::Map(m));
        assert!(lines.contains(&"parent\tnone".to_string()));
    }
}
