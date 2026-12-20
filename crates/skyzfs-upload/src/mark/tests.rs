//! D-T14 `the_refs_mark` (the daemon plan's §4; the encryption note's test
//! 17, (a) to (j), and the plan's (k) and (l)), on the mark, the guard of
//! a sealed refs store and the start's check: a volume's refs sealed under
//! its key in a store of memory, a stand-in writer with the key (node B,
//! or the one who replays an old version) and the guarded store of node
//! A. The daemon's halves (the commands, their exits, the channel) are in
//! `skyzfsd`'s tests; (f), the uploader's, is in `crate::tests::held`.
//!
//! Each check is a function that returns why it failed, so that the
//! plants' meta-test (`crate::tests::plants`) runs the same check with a
//! plant set and pins the failure.

use std::ops::Range;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use skynbd_format::{Codec, Commit, CommitKind};
use skynbd_refs::{refs_key, ObjectRefStore, RefError, RefOp, RefStore, RefValue, TxnOutcome};
use skynbd_store::{MemoryStore, ObjectStore, Precondition, StoreError};
use skynbd_types::{CommitHash, VolumeId};
use skyzfs_crypt::{FrameSize, KeyId, LineageKey, Suite, VolumeKey};

use super::*;

/// A runtime for one check, on this thread (a plant is set per thread).
fn run<F: Future<Output = Result<(), String>>>(check: F) -> Result<(), String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?
        .block_on(check)
}

/// What the rig's store does to the next refs PUT.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lost {
    /// Applied, then answered with a timeout: the reply was lost.
    Applied,
    /// Not applied, and answered with a timeout.
    NotApplied,
    /// Not applied now, answered with a timeout, and applied just before
    /// the next refs PUT reaches the store: it lands late.
    Late,
}

#[derive(Default)]
struct Faults {
    /// GETs of keys holding this fail with these words.
    get_fails: Option<(String, String)>,
    /// GETs of commits.
    commit_gets: u64,
    lost: Option<Lost>,
    late: Option<(String, Bytes, Precondition)>,
}

/// The rig's object store: memory, with the faults of (i) and (k).
#[derive(Clone, Default)]
struct Rig {
    inner: MemoryStore,
    faults: Arc<Mutex<Faults>>,
}

impl Rig {
    fn faults(&self) -> std::sync::MutexGuard<'_, Faults> {
        self.faults.lock().expect("the faults")
    }

    fn fail_gets(&self, of: &str, why: &str) {
        self.faults().get_fails = Some((of.into(), why.into()));
    }

    fn heal(&self) {
        self.faults().get_fails = None;
    }

    fn lose_next(&self, lost: Lost) {
        self.faults().lost = Some(lost);
    }

    fn commit_gets(&self) -> u64 {
        self.faults().commit_gets
    }

    fn check_get(&self, key: &str) -> Result<(), StoreError> {
        let mut faults = self.faults();
        if key.contains("/commit/") {
            faults.commit_gets += 1;
        }
        match &faults.get_fails {
            Some((of, why)) if key.contains(of.as_str()) => Err(StoreError::Backend(why.clone())),
            _ => Ok(()),
        }
    }
}

#[async_trait::async_trait]
impl ObjectStore for Rig {
    async fn put(&self, key: &str, data: Bytes) -> Result<(), StoreError> {
        self.inner.put(key, data).await
    }
    async fn get(&self, key: &str, range: Option<Range<u64>>) -> Result<Bytes, StoreError> {
        self.check_get(key)?;
        self.inner.get(key, range).await
    }
    async fn exists(&self, key: &str) -> Result<bool, StoreError> {
        self.inner.exists(key).await
    }
    async fn list(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        self.inner.list(prefix).await
    }
    async fn delete(&self, key: &str) -> Result<(), StoreError> {
        self.inner.delete(key).await
    }
    async fn get_versioned(&self, key: &str) -> Result<(Bytes, String), StoreError> {
        self.check_get(key)?;
        self.inner.get_versioned(key).await
    }
    async fn put_if(
        &self,
        key: &str,
        data: Bytes,
        pre: Precondition,
    ) -> Result<String, StoreError> {
        let (lost, late) = {
            let mut faults = self.faults();
            (faults.lost.take(), faults.late.take())
        };
        if let Some((late_key, late_data, late_pre)) = late {
            let _ = self.inner.put_if(&late_key, late_data, late_pre).await;
        }
        let timeout = || StoreError::Backend("request timed out".into());
        match lost {
            None => self.inner.put_if(key, data, pre).await,
            Some(Lost::Applied) => {
                self.inner.put_if(key, data, pre).await?;
                Err(timeout())
            }
            Some(Lost::NotApplied) => Err(timeout()),
            Some(Lost::Late) => {
                self.faults().late = Some((key.to_string(), data, pre));
                Err(timeout())
            }
        }
    }
}

type Refs = ObjectRefStore<Rig>;

/// A sealed volume in the rig's store, its head at a first commit, and
/// node A's mark of it (none accepted yet: the start's check comes
/// first).
struct Vol {
    store: Rig,
    vol: VolumeId,
    key: Arc<LineageKey>,
    identity: Identity,
    files: MemoryFiles,
    mark: Arc<Mark>,
    first: CommitHash,
    made: u64,
}

fn key_of(vol: VolumeId, byte: u8) -> Arc<LineageKey> {
    Arc::new(LineageKey::new(
        VolumeKey::from_bytes(&core::array::from_fn(|i| byte + i as u8)),
        vol.0.to_bytes(),
        KeyId(1),
        Suite::One,
        FrameSize::K64,
    ))
}

fn identity_of(vol: VolumeId, key: &LineageKey) -> Result<Identity, String> {
    Ok(Identity {
        volume: vol,
        lineage: VolumeId(ulid::Ulid::from_bytes(*key.lineage())),
        kcv: key.kcv().map_err(|e| e.to_string())?,
    })
}

/// The lazy period of the tests' marks: longer than any test.
const LAZY: Duration = Duration::from_secs(3600);

impl Vol {
    async fn new(seed: u64) -> Result<Self, String> {
        let vol = VolumeId(ulid::Ulid::from_parts(
            1_753_000_000_000 + seed,
            u128::from(seed),
        ));
        let key = key_of(vol, 7);
        let identity = identity_of(vol, &key)?;
        let files = MemoryFiles::default();
        let mark =
            Mark::new(identity, None, Box::new(files.clone()), LAZY).map_err(|e| e.to_string())?;
        let mut v = Self {
            store: Rig::default(),
            vol,
            key,
            identity,
            files,
            mark,
            first: [0; 32],
            made: 0,
        };
        let first = v.put_commit(None).await?;
        v.first = first;
        let out = v
            .writer()
            .transact(
                vol,
                vec![RefOp::CasRef {
                    name: "head".into(),
                    expected: None,
                    new_commit: Some(first),
                }],
            )
            .await
            .map_err(|e| format!("create head: {e}"))?;
        if out != TxnOutcome::Committed {
            return Err(format!("create head: {out:?}"));
        }
        Ok(v)
    }

    /// A commit made on `parent`, PUT where the walk reads it.
    async fn put_commit(&mut self, parent: Option<CommitHash>) -> Result<CommitHash, String> {
        self.made += 1;
        let commit = Commit {
            vol_id: self.vol,
            parent,
            shard_index: [0; 32],
            segments: Vec::new(),
            flush_seq: self.made,
            created_at_ms: 1_753_000_000_000 + self.made,
            kind: CommitKind::Flush,
            group: Some(self.made),
            epoch: 0,
        };
        let bytes = commit.encode().map_err(|e| e.to_string())?;
        let hash = *blake3::hash(&bytes).as_bytes();
        self.store
            .inner
            .put(&skynbd_engine::keys::commit(self.vol, &hash), bytes.into())
            .await
            .map_err(|e| e.to_string())?;
        Ok(hash)
    }

    /// A writer with the key and no mark: node B, or the one who replays.
    fn writer(&self) -> Refs {
        ObjectRefStore::sealed(self.store.clone(), Arc::clone(&self.key))
    }

    /// Node A's store, guarded by its mark.
    fn guarded(&self) -> Refs {
        self.writer()
            .with_guard(Arc::clone(&self.mark) as Arc<dyn RefsGuard>)
    }

    /// The start's check of the mark, once.
    async fn start(&self) -> StartChecked {
        MarkCheck::new(
            Arc::clone(&self.mark),
            Arc::new(self.writer()),
            self.store.clone(),
            self.vol,
        )
        .run()
        .await
    }

    /// The start's check, which must pass.
    async fn started(&self) -> Result<(), String> {
        match self.start().await {
            StartChecked::Passed => Ok(()),
            other => Err(format!("the start's check: {other:?}")),
        }
    }

    /// Node A restarted: its mark read again from its file (`kill -9`:
    /// nothing flushed).
    fn restart(&mut self) -> Result<(), String> {
        let file = read_mark(&self.files).map_err(|e| e.to_string())?;
        self.mark = Mark::new(self.identity, file, Box::new(self.files.clone()), LAZY)
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// The refs object's bytes as they are.
    async fn bytes(&self) -> Result<Bytes, String> {
        self.store
            .inner
            .get(&refs_key(self.vol), None)
            .await
            .map_err(|e| e.to_string())
    }

    /// `bytes` put back as the refs object: a replay of an old version.
    async fn replay(&self, bytes: Bytes) -> Result<(), String> {
        self.store
            .inner
            .put(&refs_key(self.vol), bytes)
            .await
            .map_err(|e| e.to_string())
    }

    async fn view(&self) -> Result<VersionView, String> {
        self.writer()
            .version_view(self.vol)
            .await
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "no refs object".to_string())
    }

    /// A commit made on head through `refs`: the new head.
    async fn commit(&mut self, refs: &Refs) -> Result<CommitHash, RefError> {
        let head = refs.get(self.vol, "head").await?;
        let parent = head.map(|h| h.commit);
        let next = self.put_commit(parent).await.map_err(RefError::Backend)?;
        self.commit_as(refs, head, next).await
    }

    /// `next` made the head through `refs`, expecting head at `head`.
    async fn commit_as(
        &self,
        refs: &Refs,
        head: Option<RefValue>,
        next: CommitHash,
    ) -> Result<CommitHash, RefError> {
        let out = refs
            .transact(
                self.vol,
                vec![RefOp::CasRef {
                    name: "head".into(),
                    expected: head,
                    new_commit: Some(next),
                }],
            )
            .await?;
        match out {
            TxnOutcome::Committed => Ok(next),
            other => Err(RefError::Backend(format!("the commit: {other:?}"))),
        }
    }

    /// A write that changes no snapshot row and no head: a lease's
    /// renewal, node B's pin or its reader row.
    async fn renew(&self, refs: &Refs, n: u64) -> Result<(), RefError> {
        refs.transact(
            self.vol,
            vec![RefOp::MetaPut {
                key: "skyzfs/reader/node-b".into(),
                value: n.to_be_bytes().to_vec(),
            }],
        )
        .await
        .map(|_| ())
    }

    /// A publish of the snapshot `t` at head through `refs`.
    async fn publish(&self, refs: &Refs, t: &str) -> Result<(), RefError> {
        let head = refs
            .get(self.vol, "head")
            .await?
            .ok_or_else(|| RefError::Backend("no head".into()))?;
        refs.transact(
            self.vol,
            vec![
                RefOp::CasRef {
                    name: format!("snap/{t}"),
                    expected: None,
                    new_commit: Some(head.commit),
                },
                RefOp::MetaPut {
                    key: format!("{SNAP_ROW}{t}"),
                    value: format!("published {t}").into_bytes(),
                },
            ],
        )
        .await
        .map(|_| ())
    }

    /// A retire of the snapshot `t` through `refs`.
    async fn retire(&self, refs: &Refs, t: &str) -> Result<(), RefError> {
        let snap = refs.get(self.vol, &format!("snap/{t}")).await?;
        refs.transact(
            self.vol,
            vec![
                RefOp::CasRef {
                    name: format!("snap/{t}"),
                    expected: snap,
                    new_commit: None,
                },
                RefOp::MetaDelete {
                    key: format!("{SNAP_ROW}{t}"),
                },
            ],
        )
        .await
        .map(|_| ())
    }

    /// `count` writes by node B that change no row the mark covers: the
    /// `seq` pushed past the mark's.
    async fn push_seq(&self, count: u64) -> Result<(), String> {
        let writer = self.writer();
        for n in 0..count {
            self.renew(&writer, 1000 + n)
                .await
                .map_err(|e| format!("node B's renewal: {e}"))?;
        }
        Ok(())
    }

    fn figures(&self) -> MarkFigures {
        self.mark.figures()
    }

    /// The refusal in the file, by rule; or why there is none.
    fn refused_in_file(&self, rule: Rule) -> Result<(), String> {
        let file = self.files.mark().ok_or("no refs.mark on disk")?;
        match file.refused {
            Some(r) if r.rule == rule => Ok(()),
            other => Err(format!(
                "refs.mark records {other:?}, not rule {}",
                rule.number()
            )),
        }
    }
}

/// `result` a refusal by the mark, by `rule`.
fn refused_by(
    result: Result<impl std::fmt::Debug, RefError>,
    rule: Rule,
    what: &str,
) -> Result<(), String> {
    match result {
        Err(RefError::Refused(why)) if why.contains(&format!("rule {}", rule.number())) => Ok(()),
        other => Err(format!(
            "{what}: {other:?}, not refused by rule {}",
            rule.number()
        )),
    }
}

fn admitted<T>(result: Result<T, RefError>, what: &str) -> Result<T, String> {
    result.map_err(|e| format!("{what}: {e}"))
}

/// D-T14 (a): a version below the mark, refused running and, after a
/// restart, from the file.
pub(crate) fn check_below_the_mark() -> Result<(), String> {
    run(async {
        let mut v = Vol::new(1).await?;
        v.started().await?;
        let a = v.guarded();
        admitted(v.commit(&a).await, "the first commit")?;
        let old = v.bytes().await?;
        admitted(v.commit(&a).await, "the second commit")?;
        // Running: the old version put back, and node A's next write.
        v.replay(old.clone()).await?;
        refused_by(v.commit(&a).await, Rule::Seq, "a commit on the old version")?;
        if v.figures().refusals != [1, 0, 0, 0] {
            return Err(format!("refusals {:?}", v.figures().refusals));
        }
        v.refused_in_file(Rule::Seq)?;

        // After a restart: the mark's file is all that is left of the
        // running daemon's.
        let mut v = Vol::new(2).await?;
        v.started().await?;
        let a = v.guarded();
        admitted(v.commit(&a).await, "the first commit")?;
        let old = v.bytes().await?;
        admitted(v.commit(&a).await, "the second commit")?;
        v.mark.flush().map_err(|e| e.to_string())?;
        v.replay(old).await?;
        v.restart()?;
        match v.start().await {
            StartChecked::Retry(why) if why.contains("rule 1") => {}
            other => return Err(format!("the start after a restart: {other:?}, not rule 1")),
        }
        v.refused_in_file(Rule::Seq)
    })
}

/// D-T14 (b): a fork pushed past the mark by node B's pin and renewals:
/// refused by rule 3, running, and at a start by the walk.
pub(crate) fn check_a_fork_past_the_mark() -> Result<(), String> {
    run(async {
        let mut v = Vol::new(3).await?;
        v.started().await?;
        let a = v.guarded();
        admitted(v.commit(&a).await, "C1")?;
        let at_c1 = v.bytes().await?;
        let c1 = v.view().await?.rows.head().ok_or("no head")?;
        admitted(v.commit(&a).await, "C2")?;
        // A fork made on C1 by someone with the key, replayed, and pushed
        // past the mark's seq by node B.
        v.replay(at_c1.clone()).await?;
        let fork = v.put_commit(Some(c1)).await?;
        let w = v.writer();
        let head = w.get(v.vol, "head").await.map_err(|e| e.to_string())?;
        v.commit_as(&w, head, fork)
            .await
            .map_err(|e| e.to_string())?;
        v.push_seq(4).await?;
        refused_by(v.renew(&a, 1).await, Rule::Head, "a renewal on the fork")?;
        v.refused_in_file(Rule::Head)?;

        // At a start, from a mark at C2: the walk from the fork meets C1,
        // C0 and no parent.
        let mut v = Vol::new(4).await?;
        v.started().await?;
        let a = v.guarded();
        admitted(v.commit(&a).await, "C1")?;
        let at_c1 = v.bytes().await?;
        let c1 = v.view().await?.rows.head().ok_or("no head")?;
        admitted(v.commit(&a).await, "C2")?;
        v.mark.flush().map_err(|e| e.to_string())?;
        v.replay(at_c1).await?;
        let fork = v.put_commit(Some(c1)).await?;
        let w = v.writer();
        let head = w.get(v.vol, "head").await.map_err(|e| e.to_string())?;
        v.commit_as(&w, head, fork)
            .await
            .map_err(|e| e.to_string())?;
        v.push_seq(4).await?;
        v.restart()?;
        match v.start().await {
            StartChecked::Retry(why) if why.contains("rule 3") => {}
            other => return Err(format!("the start on the fork: {other:?}, not rule 3")),
        }
        v.refused_in_file(Rule::Head)
    })
}

/// D-T14 (c): the mark's `seq` with another body, refused by rule 2.
pub(crate) fn check_same_seq_another_body() -> Result<(), String> {
    run(async {
        let mut v = Vol::new(5).await?;
        v.started().await?;
        let a = v.guarded();
        admitted(v.commit(&a).await, "C1")?;
        let before = v.bytes().await?;
        admitted(v.renew(&a, 1).await, "node A's renewal")?;
        // The version before put back, and another write on it: the same
        // seq as the mark's, another body, the same head and rows.
        v.replay(before).await?;
        v.renew(&v.writer(), 2)
            .await
            .map_err(|e| format!("the other write: {e}"))?;
        let other = v.view().await?;
        let file = v.mark.file().ok_or("no mark")?;
        if other.seq != file.seq || other.digest == file.body {
            return Err(format!(
                "the rig: seq {} body same {} against the mark's seq {}",
                other.seq,
                other.digest == file.body,
                file.seq
            ));
        }
        refused_by(
            v.renew(&a, 3).await,
            Rule::Body,
            "a renewal on the other body",
        )?;
        v.refused_in_file(Rule::Body)
    })
}

/// D-T14 (d), first half: an undone publish and an undone retire,
/// pushed past the mark, refused by rule 4.
pub(crate) fn check_undone_publish_and_retire() -> Result<(), String> {
    run(async {
        let mut v = Vol::new(6).await?;
        v.started().await?;
        let a = v.guarded();
        admitted(v.commit(&a).await, "C1")?;
        let before = v.bytes().await?;
        admitted(v.publish(&a, "t1").await, "the publish of t1")?;
        let file = v.mark.file().ok_or("no mark")?;
        if file.inflight.is_some() || !file.snaps.contains_key("snap/t1") {
            return Err(format!("after the publish landed: {file:?}"));
        }
        v.replay(before).await?;
        v.push_seq(3).await?;
        refused_by(
            v.renew(&a, 1).await,
            Rule::Rows,
            "a renewal on the undone publish",
        )?;
        v.refused_in_file(Rule::Rows)?;

        let v = Vol::new(7).await?;
        v.started().await?;
        let a = v.guarded();
        admitted(v.publish(&a, "t1").await, "the publish of t1")?;
        let before = v.bytes().await?;
        admitted(v.retire(&a, "t1").await, "the retire of t1")?;
        v.replay(before).await?;
        v.push_seq(3).await?;
        refused_by(
            v.renew(&a, 1).await,
            Rule::Rows,
            "a renewal on the undone retire",
        )?;
        v.refused_in_file(Rule::Rows)
    })
}

/// D-T14 (d), second half: a kill between S′ and the publish's
/// transaction, which `landed` says, accepted at the restart and settled
/// (the bucket's rows S, no S′, before anything else): at the start where
/// the publish landed, and where it did not, at the lease's take, the first
/// guarded write, since the start reads the version the publish was
/// admitted on and its PUT may still land (S′ kept until then, the review
/// of #364, thread 4991587837); then a replay to the other outcome,
/// refused by rule 4.
pub(crate) fn check_a_kill_between_s_prime_and_the_publish(landed: bool) -> Result<(), String> {
    run(async move {
        let mut v = Vol::new(if landed { 8 } else { 9 }).await?;
        v.started().await?;
        let a = v.guarded();
        admitted(v.commit(&a).await, "C1")?;
        let before = v.bytes().await?;
        v.store.lose_next(if landed {
            Lost::Applied
        } else {
            Lost::NotApplied
        });
        // The daemon "killed" in the PUT: the publish's outcome unknown.
        if v.publish(&a, "t1").await.is_ok() {
            return Err("the rig: the publish's reply was not lost".into());
        }
        let on_disk = v.files.mark().ok_or("no refs.mark")?;
        if on_disk.inflight.is_none() {
            return Err("S′ was not written before the publish's PUT".into());
        }
        // The other outcome, as a version a replay would put back.
        let other = if landed {
            before
        } else {
            let w = v.writer();
            v.publish(&w, "t1").await.map_err(|e| e.to_string())?;
            let made = v.bytes().await?;
            v.replay(before).await?;
            made
        };
        v.restart()?;
        v.started().await?;
        if !landed {
            // The start reads the version the publish was admitted on, whose
            // If-Match its PUT leaves valid: S′ is kept (the review of #364,
            // thread 4991587837), and settled once the first guarded write,
            // the lease's take, lands past it.
            if v.files.mark().and_then(|f| f.inflight) != on_disk.inflight {
                return Err("S′ not kept at a start on the version it was admitted on".into());
            }
            v.renew(&v.guarded(), 0)
                .await
                .map_err(|e| format!("the lease's take on the version: {e}"))?;
        }
        let settled = v.files.mark().ok_or("no refs.mark")?;
        let bucket = rows_digest(&v.view().await?.rows);
        if settled.inflight.is_some() || settled.rows != bucket {
            return Err(format!(
                "not settled at the start: inflight {:?}, rows the bucket's {}",
                settled.inflight.map(|d| hex(&d[..4])),
                settled.rows == bucket
            ));
        }
        v.replay(other).await?;
        v.push_seq(3).await?;
        refused_by(
            v.renew(&v.guarded(), 1).await,
            Rule::Rows,
            "a renewal on the other outcome",
        )
    })
}

/// D-T14 (e): a refusal is sticky, across later versions and a `kill -9`,
/// until `accept-refs --yes` writes the mark from the bucket's version.
pub(crate) fn check_a_refusal_is_sticky() -> Result<(), String> {
    run(async {
        let mut v = Vol::new(10).await?;
        v.started().await?;
        let a = v.guarded();
        admitted(v.commit(&a).await, "C1")?;
        let old = v.bytes().await?;
        admitted(v.commit(&a).await, "C2")?;
        let good = v.bytes().await?;
        v.replay(old).await?;
        refused_by(v.commit(&a).await, Rule::Seq, "a commit on the old version")?;
        // The good version back: still refused, by the recorded refusal.
        v.replay(good).await?;
        match v.renew(&a, 1).await {
            Err(RefError::Refused(why)) if why.contains("accept-refs") => {}
            other => {
                return Err(format!(
                    "a renewal on the good version after the refusal: {other:?}"
                ))
            }
        }
        // `kill -9` and a start: refused before any read.
        v.restart()?;
        let gets = v.store.commit_gets();
        match v.start().await {
            StartChecked::Retry(why) if why.contains("accept-refs") => {}
            other => return Err(format!("the start after the kill: {other:?}")),
        }
        if v.store.commit_gets() != gets {
            return Err("the start read commits before refusing".into());
        }
        // `accept-refs --yes`, in its own process: the mark from the
        // bucket's version.
        let view = v.view().await?;
        let accepted = MarkFile::of(v.identity, &view).ok_or("no head")?;
        v.files
            .write(&accepted.encode())
            .map_err(|e| e.to_string())?;
        v.restart()?;
        v.started().await?;
        admitted(v.commit(&v.guarded()).await, "a commit after accept-refs")?;
        if v.figures().refused {
            return Err("still refused after accept-refs".into());
        }
        Ok(())
    })
}

/// D-T14 (g): a mark of another volume, lineage or key, replaced by
/// `create` and `clone`, and refused by a serve's mark (exit 2 in the
/// daemon); the volume's own kept.
pub(crate) fn check_a_foreign_mark() -> Result<(), String> {
    run(async {
        let v = Vol::new(11).await?;
        let own = MarkFile {
            identity: v.identity,
            seq: 3,
            body: [1; 32],
            head: v.first,
            rows: [2; 32],
            inflight: None,
            refused: None,
            snaps: BTreeMap::new(),
        };
        let other_vol = VolumeId(ulid::Ulid::from_parts(1_753_000_000_999, 99));
        let variants = [
            (
                "another volume",
                Identity {
                    volume: other_vol,
                    ..v.identity
                },
                "its volume id",
            ),
            (
                "another lineage",
                Identity {
                    lineage: other_vol,
                    ..v.identity
                },
                "its lineage",
            ),
            (
                "another key",
                Identity {
                    kcv: [9; 16],
                    ..v.identity
                },
                "its KCV",
            ),
        ];
        for (what, identity, words) in variants {
            let files = MemoryFiles::default();
            let foreign = MarkFile {
                identity,
                ..own.clone()
            };
            files.put(Some(foreign.encode()));
            match keep_or_replace(&files, Some(&v.identity)) {
                Ok(Kept::Replaced(why)) if why.contains(words) => {}
                other => return Err(format!("{what}: create kept it: {other:?}")),
            }
            if files.bytes().is_some() {
                return Err(format!("{what}: the mark is still there"));
            }
            match Mark::new(v.identity, Some(foreign), Box::new(files), LAZY) {
                Err(MarkError::Foreign(why)) if why.contains(words) => {}
                other => return Err(format!("{what}: serve took it: {other:?}")),
            }
        }
        let files = MemoryFiles::default();
        files.put(Some(b"not a mark\n".to_vec()));
        match keep_or_replace(&files, Some(&v.identity)) {
            Ok(Kept::Replaced(_)) => {}
            other => return Err(format!("not a mark: {other:?}")),
        }
        // A plain clone has no mark: any is another volume's.
        files.put(Some(own.encode()));
        match keep_or_replace(&files, None) {
            Ok(Kept::Replaced(why)) if why.contains("this volume is plain") => {}
            other => return Err(format!("a plain clone kept a mark: {other:?}")),
        }
        files.put(Some(own.encode()));
        match keep_or_replace(&files, Some(&v.identity)) {
            Ok(Kept::Own) if files.mark() == Some(own.clone()) => Ok(()),
            other => Err(format!("its own: {other:?}")),
        }
    })
}

/// D-T14 (h): at a start, `commits` made since the mark accepted, on its
/// head or (`branch`) on another branch: accepted where 256 or fewer
/// descend from it, after one commit GET each.
pub(crate) fn check_commits_since_the_mark(commits: u64, branch: bool) -> Result<(), String> {
    run(async move {
        let mut v = Vol::new(12 + commits + u64::from(branch)).await?;
        v.started().await?;
        v.mark.flush().map_err(|e| e.to_string())?;
        let w = v.writer();
        let mut head = w.get(v.vol, "head").await.map_err(|e| e.to_string())?;
        let mut parent = if branch { None } else { head.map(|h| h.commit) };
        for _ in 0..commits {
            let next = v.put_commit(parent).await?;
            head = Some(RefValue {
                commit: v
                    .commit_as(&w, head, next)
                    .await
                    .map_err(|e| e.to_string())?,
                generation: head.map_or(0, |h| h.generation + 1),
            });
            parent = Some(next);
        }
        v.restart()?;
        let gets = v.store.commit_gets();
        let checked = v.start().await;
        let read = v.store.commit_gets() - gets;
        match checked {
            StartChecked::Passed if commits <= WALK_LIMIT && !branch => {
                if read == commits {
                    Ok(())
                } else {
                    Err(format!("{read} commit GETs for {commits} commits"))
                }
            }
            StartChecked::Retry(why)
                if (commits > WALK_LIMIT || branch) && why.contains("rule 3") =>
            {
                Ok(())
            }
            other => Err(format!(
                "{commits} commits{}: {other:?}",
                if branch { " on another branch" } else { "" }
            )),
        }
    })
}

/// D-T14 (i): a store error and a timeout on the refs GET and on a commit
/// GET of the walk, and a commit not found: nothing recorded, retried,
/// accepted once the store answers; a tag that fails: counted, nothing
/// recorded; a rule failing in the same run: recorded.
pub(crate) fn check_no_verdict_records_nothing() -> Result<(), String> {
    run(async {
        let mut v = Vol::new(20).await?;
        v.started().await?;
        let a = v.guarded();
        admitted(v.commit(&a).await, "C1")?;
        v.mark.flush().map_err(|e| e.to_string())?;
        admitted(v.commit(&a).await, "C2")?;
        let after = v.view().await?;
        let c2 = after.rows.head().ok_or("no head")?;
        let nothing = |v: &Vol, what: &str| -> Result<(), String> {
            if v.mark.refused().is_some() || v.files.mark().and_then(|f| f.refused).is_some() {
                return Err(format!("{what}: a refusal recorded"));
            }
            Ok(())
        };
        for (of, why) in [
            ("/refs", "backend error: connection reset"),
            ("/refs", "request timed out"),
            ("/commit/", "backend error: connection reset"),
            ("/commit/", "request timed out"),
        ] {
            v.restart()?;
            v.store.fail_gets(of, why);
            match v.start().await {
                StartChecked::Retry(said) if said.contains(why) => {}
                other => return Err(format!("{why} on {of}: {other:?}")),
            }
            nothing(&v, why)?;
            v.store.heal();
        }
        // A commit not found: waiting, counted, nothing recorded.
        let key = skynbd_engine::keys::commit(v.vol, &c2);
        let held = v
            .store
            .inner
            .get(&key, None)
            .await
            .map_err(|e| e.to_string())?;
        v.store
            .inner
            .delete(&key)
            .await
            .map_err(|e| e.to_string())?;
        v.restart()?;
        match v.start().await {
            StartChecked::Retry(said)
                if said.contains("waiting: commit") && said.contains(&hex(&c2[..8])) => {}
            other => return Err(format!("a commit not found: {other:?}")),
        }
        nothing(&v, "a commit not found")?;
        if v.figures().walk_missing != 1 {
            return Err(format!("refs_walk_missing {}", v.figures().walk_missing));
        }
        v.store
            .inner
            .put(&key, held)
            .await
            .map_err(|e| e.to_string())?;
        v.started().await?;
        // A tag that fails: counted, nothing recorded.
        let good = v.bytes().await?;
        let mut bad = good.to_vec();
        let last = bad.len() - 1;
        bad[last] ^= 1;
        v.replay(bad.into()).await?;
        v.restart()?;
        match v.start().await {
            StartChecked::Retry(said) if said.contains("refused") => {}
            other => return Err(format!("a tag that fails: {other:?}")),
        }
        nothing(&v, "a tag that fails")?;
        if v.figures().auth_object != 1 {
            return Err(format!("auth_failures_object {}", v.figures().auth_object));
        }
        // A rule failing in the same run, once the store answers: recorded.
        v.replay(good).await?;
        v.mark.flush().map_err(|e| e.to_string())?;
        let w = v.writer();
        let head = w.get(v.vol, "head").await.map_err(|e| e.to_string())?;
        let fork = v.put_commit(Some(v.first)).await?;
        v.commit_as(&w, head, fork)
            .await
            .map_err(|e| e.to_string())?;
        v.store.fail_gets("/refs", "request timed out");
        v.restart()?;
        if !matches!(v.start().await, StartChecked::Retry(_)) {
            return Err("the start passed with the refs GET failing".into());
        }
        nothing(&v, "the timeout before the rule")?;
        v.store.heal();
        match v.start().await {
            StartChecked::Retry(said) if said.contains("rule 3") => {}
            other => return Err(format!("the rule in the same run: {other:?}")),
        }
        v.refused_in_file(Rule::Head)
    })
}

/// D-T14 (j): node B's pin, renewals and release, `clone`'s pin and
/// `delete --clone`'s release, accepted: no refusal.
pub(crate) fn check_pins_are_not_the_rows() -> Result<(), String> {
    run(async {
        let mut v = Vol::new(21).await?;
        v.started().await?;
        let a = v.guarded();
        admitted(v.publish(&a, "t1").await, "the publish")?;
        let w = v.writer();
        let pin_row = format!("{}node-b", crate::publish::PIN_ROW_PREFIX);
        let ops: Vec<(&str, Vec<RefOp>)> = vec![
            (
                "node B's pin",
                vec![
                    RefOp::Pin {
                        name: "snap/t1".into(),
                        holder: "reader:node-b".into(),
                    },
                    RefOp::MetaPut {
                        key: pin_row.clone(),
                        value: b"pinned".to_vec(),
                    },
                ],
            ),
            (
                "node B's renewal",
                vec![RefOp::MetaPut {
                    key: pin_row.clone(),
                    value: b"renewed".to_vec(),
                }],
            ),
            (
                "clone's pin",
                vec![RefOp::Pin {
                    name: "snap/t1".into(),
                    holder: "clone:01JCLONE".into(),
                }],
            ),
            (
                "node B's release",
                vec![
                    RefOp::Unpin {
                        name: "snap/t1".into(),
                        holder: "reader:node-b".into(),
                    },
                    RefOp::MetaDelete {
                        key: pin_row.clone(),
                    },
                ],
            ),
            (
                "delete --clone's release",
                vec![RefOp::Unpin {
                    name: "snap/t1".into(),
                    holder: "clone:01JCLONE".into(),
                }],
            ),
        ];
        for (what, ops) in ops {
            w.transact(v.vol, ops)
                .await
                .map_err(|e| format!("{what}: {e}"))?;
            v.renew(&a, 1)
                .await
                .map_err(|e| format!("node A's write after {what}: {e}"))?;
        }
        admitted(v.commit(&a).await, "a commit after the pins")?;
        let f = v.figures();
        if f.refusals != [0; 4] || f.refused {
            return Err(format!("refs_replay_refusals {:?}", f.refusals));
        }
        Ok(())
    })
}

/// D-T14 (k): a commit's reply lost, with its compare-and-swap applied
/// (`Lost::Applied`), not applied (`Lost::NotApplied`), or landing late
/// after a read saw head at H (`Lost::Late`): accepted, H moved to the
/// commit that landed, no refusal.
pub(crate) fn check_a_commits_reply_lost(lost: Lost) -> Result<(), String> {
    run(async move {
        let mut v = Vol::new(match lost {
            Lost::Applied => 30,
            Lost::NotApplied => 31,
            Lost::Late => 32,
        })
        .await?;
        v.started().await?;
        let a = v.guarded();
        admitted(v.commit(&a).await, "C1")?;
        v.store.lose_next(lost);
        let c1 = v.view().await?.rows.head().ok_or("no head")?;
        let head = a.get(v.vol, "head").await.map_err(|e| e.to_string())?;
        let c2 = v.put_commit(Some(c1)).await?;
        if v.commit_as(&a, head, c2).await.is_ok() {
            return Err("the rig: the commit's reply was not lost".into());
        }
        let landed = match lost {
            Lost::Applied | Lost::Late => {
                // The renewal, a reader pin's clean-up, then the next
                // commit made on the one that landed.
                admitted(v.renew(&a, 1).await, "the renewal after the lost reply")?;
                a.transact(
                    v.vol,
                    vec![RefOp::MetaDelete {
                        key: "skyzfs/reader/node-b".into(),
                    }],
                )
                .await
                .map_err(|e| format!("a reader pin's clean-up: {e}"))?;
                admitted(v.commit(&a).await, "the commit made on the lost one")?
            }
            Lost::NotApplied => {
                // The commit made again on H.
                let head = a.get(v.vol, "head").await.map_err(|e| e.to_string())?;
                let again = v.put_commit(Some(c1)).await?;
                admitted(
                    v.commit_as(&a, head, again).await,
                    "the commit made again on H",
                )?
            }
        };
        let file = v.mark.file().ok_or("no mark")?;
        if file.head != landed {
            return Err("H did not move to the commit that landed".into());
        }
        let f = v.figures();
        if f.refusals != [0; 4] || f.refused || v.files.mark().and_then(|m| m.refused).is_some() {
            return Err(format!(
                "refs_replay_refusals {:?}, refs_refused {}",
                f.refusals, f.refused
            ));
        }
        Ok(())
    })
}

/// D-T14 (l): `accept-refs` proves the key on a serving daemon. The
/// client's half is its MAC under the key it opened.
pub(crate) fn check_accept_refs_proves_the_key() -> Result<(), String> {
    run(async {
        let mut v = Vol::new(40).await?;
        v.started().await?;
        let a = v.guarded();
        admitted(v.commit(&a).await, "C1")?;
        let old = v.bytes().await?;
        admitted(v.commit(&a).await, "C2")?;
        v.replay(old).await?;
        refused_by(v.commit(&a).await, Rule::Seq, "a commit on the old version")?;
        let desk = AcceptOn {
            mark: Arc::clone(&v.mark),
            refs: Arc::new(v.writer()),
            objects: v.store.clone(),
            vol: v.vol,
            key: Arc::clone(&v.key),
        };
        let answer_with = |key: &LineageKey, c: &Challenge| -> Result<Answer, String> {
            Ok(Answer {
                challenge: c.challenge,
                seq: c.view.seq,
                digest: c.view.digest,
                mac: key
                    .accept_refs_mac(
                        &v.vol.0.to_bytes(),
                        &c.challenge,
                        c.view.seq,
                        &c.view.digest,
                    )
                    .map_err(|e| e.to_string())?,
            })
        };
        // Another volume's key: refused, nothing written, counted.
        let writes = v.files.writes();
        let c = desk.begin().await?;
        if c.refused.is_none() || c.mark.is_none() {
            return Err(format!("the begin does not say the refusal: {c:?}"));
        }
        let other = key_of(v.vol, 99);
        match desk.answer(answer_with(&other, &c)?).await {
            Err(AcceptRefused::Proof) => {}
            other => return Err(format!("a wrong key's answer: {other:?}")),
        }
        if v.files.writes() != writes || v.mark.refused().is_none() {
            return Err("a wrong key's answer wrote the mark".into());
        }
        if v.figures().accept_refused != 1 {
            return Err(format!(
                "accept_refs_refused {}",
                v.figures().accept_refused
            ));
        }
        // A challenge that a later begin replaced.
        let first = desk.begin().await?;
        let second = desk.begin().await?;
        match desk.answer(answer_with(&v.key, &first)?).await {
            Err(AcceptRefused::Unknown) => {}
            other => return Err(format!("an answer to a replaced challenge: {other:?}")),
        }
        // An answer after 60 s.
        let now = Instant::now();
        let late =
            v.mark
                .begin_accept(now, v.view().await?, Descent::Unknown("not walked".into()))?;
        match v.mark.take_challenge(
            now + CHALLENGE_LIFE + Duration::from_secs(1),
            &late.challenge,
        ) {
            Err(AcceptRefused::Expired) => {}
            other => return Err(format!("an answer after 60 s: {other:?}")),
        }
        // The bucket's version moved between begin and answer.
        let c = desk.begin().await?;
        v.push_seq(1).await?;
        match desk.answer(answer_with(&v.key, &c)?).await {
            Err(AcceptRefused::Moved(_)) => {}
            other => return Err(format!("an answer after the refs moved: {other:?}")),
        }
        let _ = second;
        // The right answer: the refusal cleared, the mark of V.
        let c = desk.begin().await?;
        let right = answer_with(&v.key, &c)?;
        desk.answer(right)
            .await
            .map_err(|e| format!("the right answer: {e}"))?;
        let file = v.files.mark().ok_or("no refs.mark")?;
        if file.refused.is_some() || file.seq != c.view.seq || file.body != c.view.digest {
            return Err(format!("the mark after the right answer: {file:?}"));
        }
        // Again on the mark of V, which an answer leaves as it is: the
        // same right answer sent twice is refused by its challenge alone
        // (the mark has not moved since the begin).
        let c = desk.begin().await?;
        let again = answer_with(&v.key, &c)?;
        desk.answer(again)
            .await
            .map_err(|e| format!("the right answer on the mark of V: {e}"))?;
        match desk.answer(again).await {
            Err(AcceptRefused::Unknown) => {}
            other => return Err(format!("the right answer sent twice: {other:?}")),
        }
        // The first answer again: no such challenge.
        match desk.answer(right).await {
            Err(AcceptRefused::Unknown) => {}
            other => return Err(format!("the first right answer sent again: {other:?}")),
        }
        admitted(v.commit(&a).await, "a commit after accept-refs")?;
        Ok(())
    })
}

/// The answer to `c` that `key` makes, as the client makes it.
fn answer_to(vol: VolumeId, key: &LineageKey, c: &Challenge) -> Result<Answer, String> {
    Ok(Answer {
        challenge: c.challenge,
        seq: c.view.seq,
        digest: c.view.digest,
        mac: key
            .accept_refs_mac(&vol.0.to_bytes(), &c.challenge, c.view.seq, &c.view.digest)
            .map_err(|e| e.to_string())?,
    })
}

/// Neither the mark in memory nor its file holds a refusal.
fn nothing_recorded(v: &Vol, what: &str) -> Result<(), String> {
    if let Some(r) = v.mark.refused() {
        return Err(format!("{what}: the mark records {r:?}"));
    }
    if let Some(r) = v.files.mark().and_then(|f| f.refused) {
        return Err(format!("{what}: refs.mark records {r:?}"));
    }
    Ok(())
}

/// D-T14 (l), the mark moving under an answer, on a served volume with no
/// refusal: an answer reads the bucket's version, then writes the mark
/// from it. A commit that lands between that read and the write is not
/// undone (the answer is refused as moved, and the next commit, made on
/// the one that landed, is admitted with nothing recorded); a commit
/// admitted in that gap whose reply is lost stays in H′ (the next commit,
/// made on it, admitted).
pub(crate) fn check_accept_refs_while_the_mark_moves() -> Result<(), String> {
    run(async {
        let mut v = Vol::new(41).await?;
        v.started().await?;
        let a = v.guarded();
        admitted(v.commit(&a).await, "C1")?;
        let desk = AcceptOn {
            mark: Arc::clone(&v.mark),
            refs: Arc::new(v.writer()),
            objects: v.store.clone(),
            vol: v.vol,
            key: Arc::clone(&v.key),
        };
        // A commit lands between the answer's read and its write.
        let c = desk.begin().await?;
        let right = answer_to(v.vol, &v.key, &c)?;
        let pending = v
            .mark
            .take_challenge(Instant::now(), &right.challenge)
            .map_err(|e| format!("the challenge: {e}"))?;
        let current = v.view().await?;
        admitted(v.commit(&a).await, "C2, landing in the gap")?;
        match v.mark.finish_accept(&pending, &right, &v.key, &current) {
            Err(AcceptRefused::Moved(_)) => {}
            other => return Err(format!("an answer over a commit that landed: {other:?}")),
        }
        admitted(v.commit(&a).await, "the commit after the answer")?;
        nothing_recorded(&v, "a commit landed under an answer")?;
        // A commit admitted in the gap, its reply lost, applied.
        let c = desk.begin().await?;
        let right = answer_to(v.vol, &v.key, &c)?;
        let pending = v
            .mark
            .take_challenge(Instant::now(), &right.challenge)
            .map_err(|e| format!("the challenge: {e}"))?;
        let current = v.view().await?;
        v.store.lose_next(Lost::Applied);
        if let Ok(c) = v.commit(&a).await {
            return Err(format!("the commit whose reply is lost answered {c:?}"));
        }
        v.mark
            .finish_accept(&pending, &right, &v.key, &current)
            .map_err(|e| format!("an answer with a commit in flight: {e}"))?;
        admitted(v.commit(&a).await, "the commit made on the lost one")?;
        nothing_recorded(&v, "a commit in flight under an answer")?;
        let f = v.figures();
        if f.refusals.iter().any(|&n| n != 0) {
            return Err(format!("refs_replay_refusals {:?}", f.refusals));
        }
        Ok(())
    })
}

/// D-T14 (i), no refs object: a guarded write finds the object absent
/// (deleted by a bucket writer). Nothing was read that could be
/// authenticated, so the write is refused, nothing is recorded, and no
/// refs object is made anew; once the object is back, the write is
/// admitted.
pub(crate) fn check_no_refs_object_records_nothing() -> Result<(), String> {
    run(async {
        let mut v = Vol::new(22).await?;
        v.started().await?;
        let a = v.guarded();
        admitted(v.commit(&a).await, "C1")?;
        let held = v.bytes().await?;
        v.store
            .inner
            .delete(&refs_key(v.vol))
            .await
            .map_err(|e| e.to_string())?;
        match v.renew(&a, 1).await {
            Err(RefError::Refused(_)) => {}
            other => return Err(format!("a renewal with no refs object: {other:?}")),
        }
        nothing_recorded(&v, "no refs object")?;
        match v.store.inner.get(&refs_key(v.vol), None).await {
            Err(StoreError::NotFound(_)) => {}
            other => return Err(format!("the refs object after the renewal: {other:?}")),
        }
        v.replay(held).await?;
        admitted(v.renew(&a, 2).await, "the renewal with the object back")?;
        admitted(v.commit(&a).await, "C2")?;
        nothing_recorded(&v, "the object back")
    })
}

/// The mark is written: at the start's acceptance, at a refusal, at each
/// S′, and lazily; and read back as it was written.
pub(crate) fn check_the_file_is_written() -> Result<(), String> {
    run(async {
        let mut v = Vol::new(50).await?;
        v.started().await?;
        let written = v.files.mark().ok_or("refs.mark not written at the start")?;
        if written != v.mark.file().ok_or("no mark")? {
            return Err("the file is not the mark".into());
        }
        let a = v.guarded();
        let before = v.files.writes();
        for _ in 0..LAZY_COMMITS {
            admitted(v.commit(&a).await, "a commit")?;
        }
        if v.files.writes() <= before {
            return Err(format!("{LAZY_COMMITS} commits and no write of refs.mark"));
        }
        let on_disk = v.files.mark().ok_or("no refs.mark")?;
        if on_disk.seq + LAZY_COMMITS < v.figures().seq_high {
            return Err(format!(
                "refs.mark at seq {} with seq {} accepted",
                on_disk.seq,
                v.figures().seq_high
            ));
        }
        Ok(())
    })
}

#[test]
fn the_mark_file_reads_as_it_was_written() {
    let vol = VolumeId(ulid::Ulid::from_parts(1_753_000_000_000, 1));
    let mut snaps = BTreeMap::new();
    snaps.insert("snap/t1".to_string(), [3; 32]);
    snaps.insert("skyzfs/snap/t1".to_string(), [4; 32]);
    let file = MarkFile {
        identity: Identity {
            volume: vol,
            lineage: vol,
            kcv: [5; 16],
        },
        seq: 17,
        body: [1; 32],
        head: [2; 32],
        rows: [6; 32],
        inflight: Some([7; 32]),
        refused: Some(Refusal {
            seq: 12,
            head: Some([8; 32]),
            rule: Rule::Rows,
        }),
        snaps,
    };
    let bytes = file.encode();
    assert_eq!(MarkFile::decode(&bytes), Ok(file.clone()));
    let text = String::from_utf8(bytes.clone()).expect("text");
    assert!(text.starts_with("skyzfs-refs-mark 1\nvolume "), "{text}");
    for bad in [
        text.replace("skyzfs-refs-mark 1", "skyzfs-refs-mark 2"),
        text.replace("seq 17", "seq 017"),
        text.replace("refused 12", "refused x12"),
        format!("{text}extra\n"),
        text.trim_end().to_string(),
    ] {
        assert!(MarkFile::decode(bad.as_bytes()).is_err(), "{bad}");
    }
}

#[test]
fn the_rows_digest_is_the_snapshot_rows_only() {
    let mut rows = RefsRows::default();
    rows.refs.insert(
        "head".into(),
        RefValue {
            commit: [1; 32],
            generation: 0,
        },
    );
    let empty = rows_digest(&rows);
    rows.pins
        .entry("head".into())
        .or_default()
        .insert("reader:b".into());
    rows.meta.insert(
        format!("{}b", crate::publish::PIN_ROW_PREFIX),
        b"x".to_vec(),
    );
    rows.meta.insert("skyzfs/reader/b".into(), b"y".to_vec());
    rows.refs.insert(
        "head".into(),
        RefValue {
            commit: [2; 32],
            generation: 1,
        },
    );
    assert_eq!(
        rows_digest(&rows),
        empty,
        "head, pins and pin rows are not in it"
    );
    rows.refs.insert(
        "snap/t1".into(),
        RefValue {
            commit: [2; 32],
            generation: 0,
        },
    );
    let one = rows_digest(&rows);
    assert_ne!(one, empty);
    rows.meta.insert(format!("{SNAP_ROW}t1"), b"meta".to_vec());
    assert_ne!(rows_digest(&rows), one);
}

#[test]
fn a_version_below_the_mark_is_refused() {
    check_below_the_mark().expect("D-T14 (a)");
}

#[test]
fn a_fork_past_the_mark_is_refused() {
    check_a_fork_past_the_mark().expect("D-T14 (b)");
}

#[test]
fn the_same_seq_with_another_body_is_refused() {
    check_same_seq_another_body().expect("D-T14 (c)");
}

#[test]
fn an_undone_publish_or_retire_is_refused() {
    check_undone_publish_and_retire().expect("D-T14 (d)");
}

#[test]
fn a_kill_between_s_prime_and_the_publish_is_settled() {
    check_a_kill_between_s_prime_and_the_publish(true).expect("D-T14 (d), landed");
    check_a_kill_between_s_prime_and_the_publish(false).expect("D-T14 (d), not landed");
}

#[test]
fn a_refusal_is_sticky_until_accept_refs() {
    check_a_refusal_is_sticky().expect("D-T14 (e)");
}

#[test]
fn a_mark_of_another_volume_is_replaced_or_refused() {
    check_a_foreign_mark().expect("D-T14 (g)");
}

#[test]
fn the_walk_reads_one_commit_per_commit_since_the_mark() {
    check_commits_since_the_mark(200, false).expect("D-T14 (h), 200");
    check_commits_since_the_mark(WALK_LIMIT, false).expect("D-T14 (h), 256");
    check_commits_since_the_mark(WALK_LIMIT + 1, false).expect("D-T14 (h), 257");
    check_commits_since_the_mark(3, true).expect("D-T14 (h), another branch");
}

#[test]
fn no_verdict_records_nothing() {
    check_no_verdict_records_nothing().expect("D-T14 (i)");
}

#[test]
fn pins_and_their_rows_are_not_refused() {
    check_pins_are_not_the_rows().expect("D-T14 (j)");
}

#[test]
fn a_commits_lost_reply_is_accepted() {
    check_a_commits_reply_lost(Lost::Applied).expect("D-T14 (k), applied");
    check_a_commits_reply_lost(Lost::NotApplied).expect("D-T14 (k), not applied");
    check_a_commits_reply_lost(Lost::Late).expect("D-T14 (k), late");
}

#[test]
fn accept_refs_proves_the_key() {
    check_accept_refs_proves_the_key().expect("D-T14 (l)");
}

#[test]
fn accept_refs_does_not_undo_a_moving_mark() {
    check_accept_refs_while_the_mark_moves().expect("D-T14 (l), the mark moving");
}

#[test]
fn no_refs_object_records_nothing() {
    check_no_refs_object_records_nothing().expect("D-T14 (i), no refs object");
}

#[test]
fn the_mark_is_written_lazily_and_at_its_events() {
    check_the_file_is_written().expect("the mark's writes");
}
