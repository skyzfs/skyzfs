//! M4.5g: the sweep over an encrypted volume, at its check of the version
//! it reads its roots from (the encryption note's §6 and tests 14 and 17,
//! the sweep's halves; the daemon plan's §6.2). A volume encrypted as
//! `skyzfsd create` makes one, in a store of memory with the faults the
//! checks need; node A's refs mark, armed by its start's check; node A's
//! commits through its guarded refs; a stand-in writer with the key (node
//! B, or the one who replays an old version); and the sweep of the engine
//! with the uploader's root policy and [`SweepCheck`] as the reader of its
//! version, as `skyzfsd` hands it its sweeps.
//!
//! Each check is a function that returns why it failed, so that the
//! plants' meta-test (`super::plants`) runs the same check with a plant
//! set and pins the failure. The engine's half of test 14 (the closure, a
//! substituted node, a tampered refs object or clone base, the dead slices
//! in plaintext) is in `skynbd-engine`'s `tests/sweep.rs`.

use std::future::Future;
use std::ops::Range;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use skynbd_engine::sweep::{sweep_volume, Gate, Open, Phase, SweepEnd, SweepParams, SweepReport};
use skynbd_engine::{keys, AuthFailed, Encryption, Engine, EngineConfig};
use skynbd_format::{Codec, Commit, CommitKind, NewSuperblock, Superblock};
use skynbd_refs::{refs_key, ObjectRefStore, RefOp, RefStore, RefsGuard, TxnOutcome};
use skynbd_store::{MemoryStore, ObjectStore, Precondition, StoreError};
use skynbd_types::{CommitHash, SnapId, VolumeId};
use skyzfs_crypt::{
    make_passphrase_slot, CryptError, FrameSize, Kdf, KeyId, LineageKey, Passphrase, Slot,
    SlotParams, SlotPosition, Suite, VolumeKey, KDF_OUT_LEN, SALT_LEN, SLOT_POSITIONS,
};
use skyzfs_local::inplace::CommittedCut;

use super::common::*;
use crate::gc::{GcPlants, InProcess, Roots};
use crate::lease::{Chain, Keeper, LeaseState, StartCheck, StartChecked};
use crate::mark::{
    read_mark, rows_digest, snaps_of, walk, AcceptDesk, AcceptOn, Answer, Identity, Judged, Mark,
    MarkCheck, MarkFigures, MarkFile, MemoryFiles, Rule, SweepCheck, Walked, WALK_LIMIT,
};
use crate::publish::{encode_pin_row, manifest_key, pin_row_key, snap_row_key, SnapRow};

/// A runtime for one check, on this thread (a plant is set per thread).
fn run<F: Future<Output = Result<(), String>>>(check: F) -> Result<(), String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?
        .block_on(check)
}

/// Which request on the refs object a write is made inside of ([`Rig`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Read {
    /// A plain GET: the sweep's check reads its version so.
    Plain,
    /// A GET with its etag: a write's read of the version it is made on.
    Versioned,
    /// A conditional PUT, after it landed and before its reply returns: a
    /// write's reply that comes late.
    Reply,
}

/// A write made inside a GET, and what it came to.
type During = Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;

/// The checks' object store: memory, whose GETs of keys holding a string
/// can be made to fail with given words, and inside whose next GET of a
/// key a write can be made once, after the bytes are read and before they
/// are returned: a write that lands while that read is in flight. A write
/// can be made inside a conditional PUT's reply too, once the PUT landed:
/// one that lands before a write's reply returns.
#[derive(Clone, Default)]
struct Rig {
    inner: MemoryStore,
    fails: Arc<Mutex<Option<(String, String)>>>,
    during: Arc<Mutex<Option<(String, Read, During)>>>,
    landed: Arc<Mutex<Vec<Result<(), String>>>>,
}

impl Rig {
    fn fail_gets(&self, of: &str, why: &str) {
        *self.fails.lock().expect("the faults") = Some((of.into(), why.into()));
    }

    fn heal(&self) {
        *self.fails.lock().expect("the faults") = None;
    }

    fn check_get(&self, key: &str) -> Result<(), StoreError> {
        match &*self.fails.lock().expect("the faults") {
            Some((of, why)) if key.contains(of.as_str()) => Err(StoreError::Backend(why.clone())),
            _ => Ok(()),
        }
    }

    /// The write to be made inside the next `read` of `key`, once.
    fn write_during(&self, key: String, read: Read, write: During) {
        *self.during.lock().expect("the hook") = Some((key, read, write));
    }

    /// The write armed for this `read` of `key`, if one is, made now.
    async fn made_during(&self, key: &str, read: Read) {
        let write = {
            let mut during = self.during.lock().expect("the hook");
            match &*during {
                Some((of, at, _)) if of == key && *at == read => during.take(),
                _ => None,
            }
        };
        if let Some((_, _, write)) = write {
            let out = write.await;
            self.landed.lock().expect("the outcomes").push(out);
        }
    }

    /// What the write made inside a read came to: `Err` where none was.
    fn landed_during(&self, what: &str) -> Result<(), String> {
        match self.landed.lock().expect("the outcomes").pop() {
            Some(out) => out.map_err(|e| format!("{what}: {e}")),
            None => Err(format!("{what}: no write was made inside the read")),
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
        let got = self.inner.get(key, range).await;
        self.made_during(key, Read::Plain).await;
        got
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
    async fn list_with_mtime(
        &self,
        prefix: &str,
    ) -> Result<Vec<(String, Option<u64>)>, StoreError> {
        self.inner.list_with_mtime(prefix).await
    }
    async fn list_sized(&self, prefix: &str) -> Result<Vec<skynbd_store::Listed>, StoreError> {
        self.inner.list_sized(prefix).await
    }
    async fn get_versioned(&self, key: &str) -> Result<(Bytes, String), StoreError> {
        self.check_get(key)?;
        let got = self.inner.get_versioned(key).await;
        self.made_during(key, Read::Versioned).await;
        got
    }
    async fn put_if(
        &self,
        key: &str,
        data: Bytes,
        pre: Precondition,
    ) -> Result<String, StoreError> {
        let put = self.inner.put_if(key, data, pre).await;
        if put.is_ok() {
            self.made_during(key, Read::Reply).await;
        }
        put
    }
}

type Refs = ObjectRefStore<Rig>;

/// A stand-in KDF (BLAKE3 of the passphrase and the salt): the slot of
/// the volume's superblock is made with it, never opened.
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

/// The lazy period of the checks' marks: longer than any check, so that
/// the file is written only at its events.
const LAZY: Duration = Duration::from_secs(3600);

/// An encrypted volume, node A's mark of it (armed by its start's check)
/// and node A's engine over its guarded refs.
struct Vol {
    store: Rig,
    vol: VolumeId,
    key: Arc<LineageKey>,
    files: MemoryFiles,
    mark: Arc<Mark>,
    engine: Engine<Rig, Refs>,
    /// Head's commits, oldest first.
    commits: Vec<CommitHash>,
}

impl Vol {
    async fn new(seed: u64) -> Result<Self, String> {
        let vol = VolumeId(ulid::Ulid::from_parts(
            1_753_000_000_000 + seed,
            u128::from(seed),
        ));
        let key = Arc::new(LineageKey::new(
            VolumeKey::from_bytes(&core::array::from_fn(|i| 5 + i as u8)),
            vol.0.to_bytes(),
            KeyId(1),
            Suite::One,
            FrameSize::K64,
        ));
        let mut slots: [Option<Slot>; SLOT_POSITIONS] = Default::default();
        slots[0] = Some(
            make_passphrase_slot(
                &Stand,
                &Passphrase::new(b"a passphrase".to_vec()),
                &key,
                SlotPosition::new(0).ok_or("a position")?,
                SlotParams::DEFAULT,
            )
            .map_err(|e| e.to_string())?,
        );
        let sb = NewSuperblock {
            plain: Superblock {
                vol_id: vol,
                size: SIZE,
                format_major: 1,
                created_at_ms: 1_753_000_000_000,
                shard_bytes: cfg().shard_bytes,
            },
            generation: 1,
            slots,
        }
        .encode(&key, vol)
        .map_err(|e| e.to_string())?;
        let store = Rig::default();
        store
            .inner
            .put(&keys::superblock(vol, 0), sb.clone().into())
            .await
            .map_err(|e| e.to_string())?;
        let config = EngineConfig {
            encryption: Encryption::Sealed(Arc::clone(&key)),
            ..cfg()
        };
        let writer = ObjectRefStore::sealed(store.clone(), Arc::clone(&key));
        let made = Engine::create_reserved(store.clone(), writer, vol, &sb, config.clone())
            .await
            .map_err(|e| format!("the create: {e}"))?;
        let first = made.head_commit_hash();
        let identity = Identity {
            volume: vol,
            lineage: VolumeId(ulid::Ulid::from_bytes(*key.lineage())),
            kcv: key.kcv().map_err(|e| e.to_string())?,
        };
        let files = MemoryFiles::default();
        let mark =
            Mark::new(identity, None, Box::new(files.clone()), LAZY).map_err(|e| e.to_string())?;
        let started = MarkCheck::new(
            Arc::clone(&mark),
            Arc::new(ObjectRefStore::sealed(store.clone(), Arc::clone(&key))),
            store.clone(),
            vol,
        )
        .run()
        .await;
        if started != StartChecked::Passed {
            return Err(format!("the start's check: {started:?}"));
        }
        let guarded = ObjectRefStore::sealed(store.clone(), Arc::clone(&key))
            .with_guard(Arc::clone(&mark) as Arc<dyn RefsGuard>);
        let engine = Engine::open(store.clone(), guarded, vol, config)
            .await
            .map_err(|e| format!("node A's open: {e}"))?;
        Ok(Self {
            store,
            vol,
            key,
            files,
            mark,
            engine,
            commits: vec![first],
        })
    }

    /// A writer with the key and no mark: node B, or the one who replays.
    fn writer(&self) -> Refs {
        ObjectRefStore::sealed(self.store.clone(), Arc::clone(&self.key))
    }

    /// Node A's refs store, guarded by its mark.
    fn guarded(&self) -> Refs {
        self.writer()
            .with_guard(Arc::clone(&self.mark) as Arc<dyn RefsGuard>)
    }

    /// `len` bytes of `seed` at block `block`, committed by node A.
    async fn commit(&mut self, block: u64, len: usize, seed: u8) -> Result<CommitHash, String> {
        let data: Vec<u8> = (0..len)
            .map(|i| seed.wrapping_mul(31).wrapping_add(i as u8))
            .collect();
        self.engine
            .write(block * BLOCK, &data)
            .map_err(|e| e.to_string())?;
        let c = self
            .engine
            .commit(CommitKind::Flush)
            .await
            .map_err(|e| format!("node A's commit: {e}"))?;
        self.commits.push(c);
        Ok(c)
    }

    /// Four commits over the same block: history for the sweep to take.
    async fn history(&mut self) -> Result<(), String> {
        for seed in 1..=4 {
            self.commit(3, BLOCK as usize, seed).await?;
        }
        Ok(())
    }

    /// A write of node A that moves no head and no snapshot row, a few
    /// milliseconds after the objects before it: the sweep's reference is
    /// then later than each of them.
    async fn touch(&self, n: u8) -> Result<(), String> {
        std::thread::sleep(Duration::from_millis(5));
        self.renew(&self.guarded(), "test/touched", n)
            .await
            .map_err(|e| format!("node A's touch: {e}"))
    }

    /// A write of `refs` that changes the meta row `key` only: a lease's
    /// renewal, node B's reader row.
    async fn renew(&self, refs: &Refs, key: &str, n: u8) -> Result<(), skynbd_refs::RefError> {
        refs.transact(
            self.vol,
            vec![RefOp::MetaPut {
                key: key.into(),
                value: vec![n],
            }],
        )
        .await
        .map(|_| ())
    }

    /// Node A's renewal (the meta row `test/during` set to `n`, through
    /// its guarded refs), made inside the next `read` of the refs object,
    /// once: it lands while that read is in flight, as a lease's renewal
    /// polled beside the sweep or a commit lands. Where `restore` is
    /// given, those bytes are put back as the refs object first (the
    /// read has already returned what was there).
    fn renew_during(&self, read: Read, restore: Option<Bytes>, n: u8) {
        let refs = self.guarded();
        let store = self.store.inner.clone();
        let key = refs_key(self.vol);
        let vol = self.vol;
        let write: During = Box::pin(async move {
            if let Some(bytes) = restore {
                store.put(&key, bytes).await.map_err(|e| e.to_string())?;
            }
            refs.transact(
                vol,
                vec![RefOp::MetaPut {
                    key: "test/during".into(),
                    value: vec![n],
                }],
            )
            .await
            .map(|_| ())
            .map_err(|e| format!("node A's renewal during the read: {e}"))
        });
        self.store.write_during(refs_key(self.vol), read, write);
    }

    /// A publish of `t` at head through `refs`, its row naming `snap` and
    /// its two manifests PUT as `manifests` (bytes the sweep never opens).
    async fn publish(&self, refs: &Refs, t: &str, snap: SnapId) -> Result<(), String> {
        let ops = self.publish_ops(t, snap).await?;
        let out = refs
            .transact(self.vol, ops)
            .await
            .map_err(|e| format!("the publish of {t}: {e}"))?;
        if out != TxnOutcome::Committed {
            return Err(format!("the publish of {t}: {out:?}"));
        }
        Ok(())
    }

    /// The ops of a publish of `t` at head, its row naming `snap`, once
    /// its two manifests are PUT (bytes the sweep never opens).
    async fn publish_ops(&self, t: &str, snap: SnapId) -> Result<Vec<RefOp>, String> {
        let head = self.engine.head_commit_hash();
        for key in [manifest_key(self.vol, snap), keys::snapshot(self.vol, snap)] {
            self.store
                .inner
                .put(
                    &key,
                    Bytes::from_static(b"a sealed manifest the sweep never opens"),
                )
                .await
                .map_err(|e| e.to_string())?;
        }
        let row = SnapRow {
            cut: CommittedCut {
                state: [7; 16],
                number: 1,
                group: 1,
            },
            commit: head,
            snap,
            manifest_len: 1,
            manifest_hash: [0; 32],
        };
        Ok(vec![
            RefOp::CasRef {
                name: format!("snap/{t}"),
                expected: None,
                new_commit: Some(head),
            },
            RefOp::MetaPut {
                key: snap_row_key(t),
                value: row.encode(),
            },
        ])
    }

    /// The refs object's bytes as they are.
    async fn bytes(&self) -> Result<Bytes, String> {
        self.store
            .inner
            .get(&refs_key(self.vol), None)
            .await
            .map_err(|e| e.to_string())
    }

    /// `bytes` put back as the refs object: a replay.
    async fn replay(&self, bytes: Bytes) -> Result<(), String> {
        self.store
            .inner
            .put(&refs_key(self.vol), bytes)
            .await
            .map_err(|e| e.to_string())
    }

    /// Every key under the volume's prefix, sorted.
    async fn keys(&self) -> Result<Vec<String>, String> {
        let mut keys = self
            .store
            .inner
            .list(&keys::volume_prefix(self.vol))
            .await
            .map_err(|e| e.to_string())?;
        keys.sort();
        Ok(keys)
    }

    /// A sweep as `skyzfsd` makes one ([`sweep_of`]), under `gate`.
    async fn sweep_gated(&self, gate: &dyn Gate) -> Result<SweepReport, String> {
        sweep_of(&self.store, self.vol, &self.key, &self.mark, gate).await
    }

    async fn sweep(&self) -> Result<SweepReport, String> {
        self.sweep_gated(&Open).await
    }

    fn figures(&self) -> MarkFigures {
        self.mark.figures()
    }

    /// No refusal, in memory or in the file.
    fn nothing_recorded(&self, what: &str) -> Result<(), String> {
        if self.mark.refused().is_some() || self.files.mark().and_then(|f| f.refused).is_some() {
            return Err(format!("{what}: a refusal recorded"));
        }
        if self.figures().refusals != [0; 4] {
            return Err(format!(
                "{what}: refs_replay_refusals {:?}",
                self.figures().refusals
            ));
        }
        Ok(())
    }

    /// The refusal by `rule`, in memory and in the file.
    fn recorded(&self, rule: Rule, what: &str) -> Result<(), String> {
        let file = self.files.mark().ok_or("no refs.mark on disk")?;
        match (self.mark.refused(), file.refused) {
            (Some(a), Some(b)) if a.rule == rule && b.rule == rule => Ok(()),
            other => Err(format!(
                "{what}: refusals {other:?}, not rule {}",
                rule.number()
            )),
        }
    }
}

/// A sweep of `vol` as `skyzfsd` makes one: the uploader's root policy,
/// the version read and judged by [`SweepCheck`] with `mark`, through
/// refs guarded by it, under `gate`.
async fn sweep_of(
    store: &Rig,
    vol: VolumeId,
    key: &Arc<LineageKey>,
    mark: &Arc<Mark>,
    gate: &dyn Gate,
) -> Result<SweepReport, String> {
    let guarded = || {
        ObjectRefStore::sealed(store.clone(), Arc::clone(key))
            .with_guard(Arc::clone(mark) as Arc<dyn RefsGuard>)
    };
    let check = SweepCheck::new(Arc::clone(mark), Arc::new(guarded()), vol);
    let params = SweepParams {
        age_margin_ms: 0,
        version: Some(Arc::new(check)),
        ..SweepParams::default()
    };
    let roots = Roots {
        in_process: InProcess::default(),
        margin_ms: 0,
        instance: None,
        plants: GcPlants::default(),
    };
    sweep_volume(
        store,
        &guarded(),
        vol,
        &Encryption::Sealed(Arc::clone(key)),
        &roots,
        &params,
        gate,
    )
    .await
    .map_err(|e| format!("the sweep: {e}"))
}

/// `report` refused by the mark's `rule`, nothing deleted from `before`.
async fn refused_by(
    v: &Vol,
    report: &SweepReport,
    rule: Rule,
    before: &[String],
    what: &str,
) -> Result<(), String> {
    match &report.ended {
        Some(SweepEnd::Refused(why)) if why.contains(&format!("rule {}", rule.number())) => {}
        other => {
            return Err(format!(
                "{what}: the sweep {other:?}, not refused by rule {}",
                rule.number()
            ))
        }
    }
    nothing_deleted(v, report, before, what).await
}

/// Nothing of `before` deleted by `report`'s sweep.
async fn nothing_deleted(
    v: &Vol,
    report: &SweepReport,
    before: &[String],
    what: &str,
) -> Result<(), String> {
    let after = v.keys().await?;
    if after != before || report.deleted() != 0 {
        return Err(format!(
            "{what}: {} keys deleted",
            before.len().saturating_sub(after.len())
        ));
    }
    Ok(())
}

/// `report` given up in the mark, with `auth` named.
fn gave_up(report: &SweepReport, auth: Option<AuthFailed>, what: &str) -> Result<(), String> {
    match &report.ended {
        Some(SweepEnd::GaveUp { .. }) if report.auth == auth => Ok(()),
        other => Err(format!(
            "{what}: the sweep {other:?} (auth {:?}), not given up with {auth:?}",
            report.auth
        )),
    }
}

/// `report` done, something deleted.
fn swept(report: &SweepReport, what: &str) -> Result<(), String> {
    if report.ended != Some(SweepEnd::Done) || report.deleted() == 0 {
        return Err(format!(
            "{what}: the sweep {:?}, {} deleted",
            report.ended,
            report.deleted()
        ));
    }
    Ok(())
}

/// Test 17 (a), (b) and (d) at the sweep: a replay below the mark, a fork
/// pushed past it by node B's renewals, and a fork that undoes node A's
/// publish (head kept): each refused by its rule with nothing deleted,
/// recorded, and refused again at the next sweep (sticky).
pub(crate) fn check_a_sweep_checks_its_version() -> Result<(), String> {
    run(async {
        // (a) below the mark.
        let mut v = Vol::new(40).await?;
        v.history().await?;
        let old = v.bytes().await?;
        v.commit(4, BLOCK as usize, 9).await?;
        v.touch(1).await?;
        v.replay(old).await?;
        let before = v.keys().await?;
        let report = v.sweep().await?;
        refused_by(&v, &report, Rule::Seq, &before, "a replay below the mark").await?;
        v.recorded(Rule::Seq, "a replay below the mark")?;
        let again = v.sweep().await?;
        refused_by(&v, &again, Rule::Seq, &before, "the next sweep").await?;

        // (b) a fork pushed past the mark.
        let mut v = Vol::new(41).await?;
        v.history().await?;
        let old = v.bytes().await?;
        for i in 0..3 {
            v.commit(4, BLOCK as usize, 20 + i).await?;
        }
        v.touch(1).await?;
        v.replay(old).await?;
        let w = v.writer();
        for n in 0..8 {
            v.renew(&w, "test/node-b", n)
                .await
                .map_err(|e| format!("node B's renewal: {e}"))?;
        }
        let before = v.keys().await?;
        let report = v.sweep().await?;
        refused_by(&v, &report, Rule::Head, &before, "a fork past the mark").await?;
        v.recorded(Rule::Head, "a fork past the mark")?;

        // (d) an undone publish: head kept, the rows of before.
        let mut v = Vol::new(42).await?;
        v.history().await?;
        let snap = SnapId(ulid::Ulid::from_parts(1_753_000_000_000, 42));
        v.publish(&v.guarded(), "t", snap).await?;
        let w = v.writer();
        let t = w.get(v.vol, "snap/t").await.map_err(|e| e.to_string())?;
        w.transact(
            v.vol,
            vec![
                RefOp::CasRef {
                    name: "snap/t".into(),
                    expected: t,
                    new_commit: None,
                },
                RefOp::MetaDelete {
                    key: snap_row_key("t"),
                },
            ],
        )
        .await
        .map_err(|e| format!("the fork's retire: {e}"))?;
        std::thread::sleep(Duration::from_millis(5));
        v.renew(&w, "test/node-b", 1)
            .await
            .map_err(|e| e.to_string())?;
        let before = v.keys().await?;
        let report = v.sweep().await?;
        refused_by(&v, &report, Rule::Rows, &before, "an undone publish").await?;
        v.recorded(Rule::Rows, "an undone publish")
    })
}

/// Test 17 (i) at the sweep: a store error and a timeout on the refs GET
/// of the sweep's check, and on a commit GET of the sweep's own walk,
/// give the sweep up with nothing deleted and nothing recorded; a refs
/// object that fails its tag, and one shorter than its frame's header,
/// give it up with a sealed object named (for `auth_failures`) and nothing
/// recorded; the sweep is made again once the
/// store answers; and a rule failing in the same run, after a timeout, is
/// recorded.
pub(crate) fn check_no_verdict_at_the_sweep_records_nothing() -> Result<(), String> {
    run(async {
        let mut v = Vol::new(43).await?;
        v.history().await?;
        v.touch(1).await?;
        let before = v.keys().await?;
        for (of, why) in [
            ("/refs", "backend error: connection reset"),
            ("/refs", "request timed out"),
            ("/commit/", "backend error: connection reset"),
            ("/commit/", "request timed out"),
        ] {
            v.store.fail_gets(of, why);
            let report = v.sweep().await?;
            v.store.heal();
            gave_up(&report, None, &format!("{why} on {of}"))?;
            v.nothing_recorded(why)?;
            nothing_deleted(&v, &report, &before, why).await?;
        }
        // A tag that fails: named, nothing recorded, nothing deleted.
        let good = v.bytes().await?;
        let mut bad = good.to_vec();
        let last = bad.len() - 1;
        bad[last] ^= 1;
        v.replay(bad.into()).await?;
        let report = v.sweep().await?;
        gave_up(&report, Some(AuthFailed::Object), "a tag that fails")?;
        v.nothing_recorded("a tag that fails")?;
        nothing_deleted(&v, &report, &before, "a tag that fails").await?;
        // An object shorter than its frame's header (a store fault, or a
        // forger): refused at its opening as a tag that fails is, and
        // named the same, as a start's check counts it.
        v.replay(good.slice(..4)).await?;
        let report = v.sweep().await?;
        gave_up(&report, Some(AuthFailed::Object), "a short header")?;
        v.nothing_recorded("a short header")?;
        nothing_deleted(&v, &report, &before, "a short header").await?;
        // The store answers again: swept.
        v.replay(good).await?;
        v.touch(2).await?;
        swept(&v.sweep().await?, "once the store answers")?;
        v.nothing_recorded("once the store answers")?;
        // A rule failing in the same run, after a timeout: recorded.
        let old = v.bytes().await?;
        v.commit(5, BLOCK as usize, 30).await?;
        v.touch(3).await?;
        v.replay(old).await?;
        v.store.fail_gets("/refs", "request timed out");
        let report = v.sweep().await?;
        v.store.heal();
        gave_up(&report, None, "the timeout before the rule")?;
        v.nothing_recorded("the timeout before the rule")?;
        let before = v.keys().await?;
        let report = v.sweep().await?;
        refused_by(&v, &report, Rule::Seq, &before, "the rule in the same run").await?;
        v.recorded(Rule::Seq, "the rule in the same run")
    })
}

/// Test 17 (j) at the sweep: node B's pin, its renewal and release, and
/// `clone`'s pin and `delete --clone`'s release, each on node A's current
/// refs, then a sweep: done, `refs_replay_refusals` 0.
pub(crate) fn check_pins_are_not_the_rows_at_the_sweep() -> Result<(), String> {
    run(async {
        let mut v = Vol::new(44).await?;
        v.history().await?;
        let snap = SnapId(ulid::Ulid::from_parts(1_753_000_000_000, 44));
        v.publish(&v.guarded(), "t1", snap).await?;
        let w = v.writer();
        let head = v.engine.head_commit_hash();
        let pin_row = pin_row_key("t1", "reader:node-b");
        let steps: Vec<(&str, Vec<RefOp>)> = vec![
            (
                "node B's pin",
                vec![
                    RefOp::Pin {
                        name: "snap/t1".into(),
                        holder: "reader:node-b".into(),
                    },
                    RefOp::MetaPut {
                        key: pin_row.clone(),
                        value: encode_pin_row(&head),
                    },
                ],
            ),
            (
                "node B's renewal",
                vec![RefOp::MetaPut {
                    key: "test/node-b".into(),
                    value: b"renewed".to_vec(),
                }],
            ),
            (
                "clone's pin",
                vec![RefOp::Pin {
                    name: "snap/t1".into(),
                    holder: "clone:01JCLONE0000000000000000".into(),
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
                    RefOp::MetaDelete {
                        key: "test/node-b".into(),
                    },
                ],
            ),
            (
                "delete --clone's release",
                vec![RefOp::Unpin {
                    name: "snap/t1".into(),
                    holder: "clone:01JCLONE0000000000000000".into(),
                }],
            ),
        ];
        for (what, ops) in steps {
            std::thread::sleep(Duration::from_millis(5));
            w.transact(v.vol, ops)
                .await
                .map_err(|e| format!("{what}: {e}"))?;
            let report = v.sweep().await?;
            if report.ended != Some(SweepEnd::Done) {
                return Err(format!("the sweep after {what}: {:?}", report.ended));
            }
        }
        let f = v.figures();
        if f.refusals != [0; 4] || f.refused {
            return Err(format!("refs_replay_refusals {:?}", f.refusals));
        }
        Ok(())
    })
}

/// B1 at the sweep: node A's renewal lands while the sweep's check reads
/// its version, so that the read returns the version the renewal was made
/// on, one below the mark the renewal moved. That is no replay: the sweep
/// gives up with nothing recorded and nothing deleted, and the next sweep
/// is made. The control: a replay below the mark as it stood when the
/// read began, with node A's renewal landing during the read (the good
/// version put back first), is still refused by rule 1 and recorded.
pub(crate) fn check_a_renewal_during_the_sweeps_read() -> Result<(), String> {
    run(async {
        let mut v = Vol::new(47).await?;
        v.history().await?;
        v.touch(1).await?;
        let before = v.keys().await?;
        v.renew_during(Read::Plain, None, 1);
        let report = v.sweep().await?;
        v.store
            .landed_during("the renewal during the sweep's read")?;
        let what = "a renewal during the sweep's read";
        gave_up(&report, None, what)?;
        v.nothing_recorded(what)?;
        nothing_deleted(&v, &report, &before, what).await?;
        swept(&v.sweep().await?, "the next sweep")?;
        v.nothing_recorded("the next sweep")?;

        // The control: a replay below the mark the read began at.
        let mut v = Vol::new(48).await?;
        v.history().await?;
        let old = v.bytes().await?;
        v.commit(4, BLOCK as usize, 9).await?;
        v.touch(1).await?;
        let good = v.bytes().await?;
        v.replay(old).await?;
        let before = v.keys().await?;
        v.renew_during(Read::Plain, Some(good), 2);
        let report = v.sweep().await?;
        v.store
            .landed_during("the renewal during the replay's read")?;
        let what = "a replay read while a renewal lands";
        refused_by(&v, &report, Rule::Seq, &before, what).await?;
        v.recorded(Rule::Seq, what)
    })
}

/// B1 on the write path: node A's renewal lands while node A's commit
/// reads the version it is made on, so that the commit's guard is asked
/// to admit a version one below the mark the renewal moved. That is no
/// replay (the commit's PUT would lose its etag race): the commit is made
/// again on a fresh read and lands, nothing is recorded, and a sweep after
/// it is made. The control: a replay below the mark as it stood when the
/// commit's read began, with node A's renewal landing during the read
/// (the good version put back first), is still refused by rule 1 and
/// recorded.
pub(crate) fn check_a_renewal_during_a_commits_read() -> Result<(), String> {
    run(async {
        let mut v = Vol::new(49).await?;
        v.history().await?;
        v.renew_during(Read::Versioned, None, 1);
        let what = "a renewal during a commit's read";
        let c = v
            .commit(5, BLOCK as usize, 50)
            .await
            .map_err(|e| format!("{what}: {e}"))?;
        v.store
            .landed_during("the renewal during the commit's read")?;
        v.nothing_recorded(what)?;
        if v.mark.file().map(|f| f.head) != Some(c) {
            return Err(format!("{what}: the mark's head is not the commit's"));
        }
        v.touch(2).await?;
        swept(&v.sweep().await?, "the sweep after it")?;
        v.nothing_recorded("the sweep after it")?;

        // The control: a replay below the mark the read began at.
        let mut v = Vol::new(50).await?;
        v.history().await?;
        let old = v.bytes().await?;
        v.touch(1).await?;
        let good = v.bytes().await?;
        v.replay(old).await?;
        v.renew_during(Read::Versioned, Some(good), 2);
        let what = "a replay read by a commit while a renewal lands";
        match v.commit(5, BLOCK as usize, 51).await {
            Err(e) if e.contains("rule 1") => {}
            other => return Err(format!("{what}: {other:?}, not refused by rule 1")),
        }
        v.store
            .landed_during("the renewal during the replay's read")?;
        v.recorded(Rule::Seq, what)
    })
}

/// B1's late reply (the review of #364): node A's renewal lands at seq N,
/// and before its reply returns node B pins at N+1 and a sweep reads N+1,
/// passes it and writes it to `refs.mark`. The renewal's completion, older
/// than the mark, then takes nothing back: the mark stays at N+1, its body,
/// rows, head and snapshots N+1's, in memory and in `refs.mark` after a
/// flush; nothing is recorded, and node A's next commit and a sweep after
/// it are made.
pub(crate) fn check_a_late_reply_keeps_the_newer_mark() -> Result<(), String> {
    run(async {
        let mut v = Vol::new(51).await?;
        v.history().await?;
        let snap = SnapId(ulid::Ulid::from_parts(1_753_000_000_000, 51));
        v.publish(&v.guarded(), "t", snap).await?;
        let before = v
            .writer()
            .version_view(v.vol)
            .await
            .map_err(|e| e.to_string())?
            .ok_or("no refs object")?;
        // Node B's pin and a sweep, made after the renewal's PUT landed and
        // before its reply returns.
        let (store, vol, key, mark, files) = (
            v.store.clone(),
            v.vol,
            Arc::clone(&v.key),
            Arc::clone(&v.mark),
            v.files.clone(),
        );
        let node_b = v.writer();
        let head = v.engine.head_commit_hash();
        let during: During = Box::pin(async move {
            std::thread::sleep(Duration::from_millis(5));
            node_b
                .transact(
                    vol,
                    vec![
                        RefOp::Pin {
                            name: "snap/t".into(),
                            holder: "reader:node-b".into(),
                        },
                        RefOp::MetaPut {
                            key: pin_row_key("t", "reader:node-b"),
                            value: encode_pin_row(&head),
                        },
                    ],
                )
                .await
                .map_err(|e| format!("node B's pin: {e}"))?;
            // The sweep's future is not `Send` (its walk's closures), and
            // the store's PUT is: it is made on a thread of its own, the
            // PUT's reply held until it ends.
            let report = std::thread::spawn(move || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| e.to_string())?
                    .block_on(sweep_of(&store, vol, &key, &mark, &Open))
            })
            .join()
            .map_err(|_| "the sweep before the reply panicked".to_string())??;
            if report.ended != Some(SweepEnd::Done) {
                return Err(format!("the sweep before the reply: {:?}", report.ended));
            }
            let on_disk = files.mark().map(|f| f.seq);
            if on_disk != Some(before.seq + 2) {
                return Err(format!(
                    "the mark on disk after the sweep: seq {on_disk:?}, not {}",
                    before.seq + 2
                ));
            }
            Ok(())
        });
        v.store.write_during(refs_key(v.vol), Read::Reply, during);
        let what = "a renewal whose reply is late";
        v.renew(&v.guarded(), "test/renewed", 1)
            .await
            .map_err(|e| format!("{what}: node A's renewal: {e}"))?;
        v.store
            .landed_during("node B's pin and the sweep before the renewal's reply")?;
        let newer = v
            .writer()
            .version_view(v.vol)
            .await
            .map_err(|e| e.to_string())?
            .ok_or("no refs object")?;
        if newer.seq != before.seq + 2 {
            return Err(format!(
                "{what}: the bucket at seq {}, not {}: the race was not made",
                newer.seq,
                before.seq + 2
            ));
        }
        v.mark.flush().map_err(|e| e.to_string())?;
        let in_memory = v.mark.file().ok_or("no mark in memory")?;
        let on_disk = v.files.mark().ok_or("no refs.mark on disk")?;
        for (at, f) in [("in memory", &in_memory), ("on disk", &on_disk)] {
            if f.seq != newer.seq {
                return Err(format!(
                    "{what}: the mark {at} at seq {}, not {}",
                    f.seq, newer.seq
                ));
            }
            if f.body != newer.digest
                || f.rows != rows_digest(&newer.rows)
                || Some(f.head) != newer.rows.head()
                || f.snaps != snaps_of(&newer.rows)
                || f.inflight.is_some()
            {
                return Err(format!(
                    "{what}: the mark {at} at seq {} is not that version's",
                    f.seq
                ));
            }
        }
        v.nothing_recorded(what)?;
        v.commit(7, BLOCK as usize, 52)
            .await
            .map_err(|e| format!("{what}: the next commit: {e}"))?;
        v.touch(2).await?;
        let report = v.sweep().await?;
        if report.ended != Some(SweepEnd::Done) {
            return Err(format!("{what}: the next sweep: {:?}", report.ended));
        }
        v.nothing_recorded("the next sweep")
    })
}

/// How long a step of [`check_a_reply_already_read_keeps_s_prime`] waits
/// for the other thread before it gives up.
const STEP_LIMIT: Duration = Duration::from_secs(30);

/// B1's late reply, for a version already read (the review of #364): node
/// A's renewal lands at seq N, and before its reply returns node A's
/// publish of `snap/u` reads N, writes S′ to the mark with seq N and N's
/// body, and lands at N+1. The renewal's reply then comes, before the
/// publish's: a completion already observed (N's seq and body), it settles
/// nothing, so S′ is kept in memory and on disk, and a start that reopens
/// the mark from disk passes N+1 by rule 4. The publish's reply then
/// settles S to N+1's rows.
pub(crate) fn check_a_reply_already_read_keeps_s_prime() -> Result<(), String> {
    run(async {
        let v = Vol::new(52).await?;
        let vol = v.vol;
        let snap = SnapId(ulid::Ulid::from_parts(1_753_000_000_000, 52));
        let ops = v.publish_ops("u", snap).await?;
        let before = v
            .writer()
            .version_view(vol)
            .await
            .map_err(|e| e.to_string())?
            .ok_or("no refs object")?;
        // The publish's thread, and the word that lets its reply return.
        type Publish = (
            std::thread::JoinHandle<Result<(), String>>,
            std::sync::mpsc::Sender<()>,
        );
        let publishing: Arc<Mutex<Option<Publish>>> = Arc::default();
        let (store, publish_refs, kept) = (v.store.clone(), v.guarded(), Arc::clone(&publishing));
        // Inside the renewal's reply: node A's publish, on a thread of its
        // own, until its PUT landed; its reply is held there until the
        // test lets it go.
        let during: During = Box::pin(async move {
            let (landed_tx, landed_rx) = std::sync::mpsc::channel::<()>();
            let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
            let held: During = Box::pin(async move {
                landed_tx
                    .send(())
                    .map_err(|_| "the publish's PUT landed: no one to tell".to_string())?;
                go_rx
                    .recv_timeout(STEP_LIMIT)
                    .map_err(|_| "the publish's reply was never let go".to_string())
            });
            store.write_during(refs_key(vol), Read::Reply, held);
            let thread = std::thread::spawn(move || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| e.to_string())?
                    .block_on(async move {
                        match publish_refs.transact(vol, ops).await {
                            Ok(TxnOutcome::Committed) => Ok(()),
                            other => Err(format!("the publish of u: {other:?}")),
                        }
                    })
            });
            let landed = landed_rx.recv_timeout(STEP_LIMIT);
            *kept.lock().map_err(|_| "the publish's thread")? = Some((thread, go_tx));
            landed.map_err(|_| "the publish's PUT did not land in the renewal's reply".to_string())
        });
        v.store.write_during(refs_key(vol), Read::Reply, during);
        let what = "a renewal whose reply comes after a publish read its version";
        let renewed = v.renew(&v.guarded(), "test/renewed", 1).await;
        let publish = publishing
            .lock()
            .map_err(|_| "the publish's thread")?
            .take();
        let checked = async {
            renewed.map_err(|e| format!("{what}: node A's renewal: {e}"))?;
            v.store
                .landed_during("node A's publish before the renewal's reply")?;
            let published = v
                .writer()
                .version_view(vol)
                .await
                .map_err(|e| e.to_string())?
                .ok_or("no refs object")?;
            if published.seq != before.seq + 2 {
                return Err(format!(
                    "{what}: the bucket at seq {}, not {}: the race was not made",
                    published.seq,
                    before.seq + 2
                ));
            }
            let s_prime = rows_digest(&published.rows);
            let in_memory = v.mark.file().ok_or("no mark in memory")?;
            let on_disk = v.files.mark().ok_or("no refs.mark on disk")?;
            for (at, f) in [("in memory", &in_memory), ("on disk", &on_disk)] {
                if f.rows == s_prime {
                    return Err(format!("{what}: the mark {at} has S settled already"));
                }
                if f.inflight != Some(s_prime) {
                    return Err(format!(
                        "{what}: the mark {at} at seq {} has S′ {}, not the publish's",
                        f.seq,
                        if f.inflight.is_some() {
                            "another"
                        } else {
                            "none"
                        }
                    ));
                }
            }
            // A start before the publish's reply: the mark reopened from
            // disk judges the bucket's version.
            let reopened = Mark::new(
                v.mark.identity(),
                Some(on_disk),
                Box::new(MemoryFiles::default()),
                LAZY,
            )
            .map_err(|e| e.to_string())?;
            match reopened.judge_start(&published) {
                crate::mark::Judged::Walk { .. } => {}
                other => {
                    return Err(format!(
                        "{what}: a start on the mark reopened: {other:?}, not passed"
                    ))
                }
            }
            v.nothing_recorded(what)
        }
        .await;
        // The publish's reply let go, and the publish ended, whatever the
        // checks found.
        let (thread, go) = publish.ok_or("the publish was never made")?;
        let _ = go.send(());
        let published = thread
            .join()
            .map_err(|_| "the publish's thread panicked".to_string())?;
        checked?;
        published.map_err(|e| format!("{what}: {e}"))?;
        v.store.landed_during("the publish's held reply")?;
        let last = v
            .writer()
            .version_view(vol)
            .await
            .map_err(|e| e.to_string())?
            .ok_or("no refs object")?;
        let f = v.mark.file().ok_or("no mark in memory")?;
        if f.seq != last.seq || f.rows != rows_digest(&last.rows) || f.inflight.is_some() {
            return Err(format!(
                "{what}: after the publish's reply the mark is at seq {}, not {} with S settled",
                f.seq, last.seq
            ));
        }
        v.nothing_recorded("after the publish's reply")
    })
}

/// B1's S′ kept by a write made on the version the mark holds (the review
/// of #364): node A's renewal reads seq N, and before that read returns
/// node A's publish of `snap/v` reads N, writes S′ to the mark at N's seq
/// and body, and lands at N+1, its reply held. The renewal, which leaves
/// the snapshot rows as they are, is admitted on N, the version the mark
/// holds: S′ is kept, since the publish's outcome is not seen. Its PUT
/// loses the etag race, its retry reads N+1, whose rows are S′, and lands
/// at N+2. Nothing is refused; the mark in memory is at N+2 and the mark
/// on disk at N+1 or N+2 (the retry's admission wrote N+1; the renewal's
/// landing changes no rows and is written lazily), both with the
/// snapshot's rows settled and no S′; and a start that reopens the mark
/// from disk passes N+2. The publish's reply then comes and changes
/// nothing.
pub(crate) fn check_a_write_on_the_marks_version_keeps_s_prime() -> Result<(), String> {
    run(async {
        let v = Vol::new(53).await?;
        let vol = v.vol;
        let snap = SnapId(ulid::Ulid::from_parts(1_753_000_000_000, 53));
        let ops = v.publish_ops("v", snap).await?;
        let before = v
            .writer()
            .version_view(vol)
            .await
            .map_err(|e| e.to_string())?
            .ok_or("no refs object")?;
        // The publish's thread, and the word that lets its reply return.
        type Publish = (
            std::thread::JoinHandle<Result<(), String>>,
            std::sync::mpsc::Sender<()>,
        );
        let publishing: Arc<Mutex<Option<Publish>>> = Arc::default();
        let (store, publish_refs, kept) = (v.store.clone(), v.guarded(), Arc::clone(&publishing));
        // Inside the renewal's read of N: node A's publish, on a thread of
        // its own, until its PUT landed; its reply is held there until the
        // test lets it go.
        let during: During = Box::pin(async move {
            let (landed_tx, landed_rx) = std::sync::mpsc::channel::<()>();
            let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
            let held: During = Box::pin(async move {
                landed_tx
                    .send(())
                    .map_err(|_| "the publish's PUT landed: no one to tell".to_string())?;
                go_rx
                    .recv_timeout(STEP_LIMIT)
                    .map_err(|_| "the publish's reply was never let go".to_string())
            });
            store.write_during(refs_key(vol), Read::Reply, held);
            let thread = std::thread::spawn(move || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| e.to_string())?
                    .block_on(async move {
                        match publish_refs.transact(vol, ops).await {
                            Ok(TxnOutcome::Committed) => Ok(()),
                            other => Err(format!("the publish of v: {other:?}")),
                        }
                    })
            });
            let landed = landed_rx.recv_timeout(STEP_LIMIT);
            *kept.lock().map_err(|_| "the publish's thread")? = Some((thread, go_tx));
            landed.map_err(|_| "the publish's PUT did not land in the renewal's read".to_string())
        });
        v.store.write_during(refs_key(vol), Read::Versioned, during);
        let what = "a renewal made on the version a publish read";
        let renewed = v.renew(&v.guarded(), "test/renewed", 1).await;
        let publish = publishing
            .lock()
            .map_err(|_| "the publish's thread")?
            .take();
        // The mark in memory at `at`'s seq and body, and on disk (written
        // lazily: at a seq from the publish's on), with the snapshot's
        // rows settled as S and no S′.
        let settled_at = |at: &skynbd_refs::VersionView, when: &str| -> Result<(), String> {
            let rows = rows_digest(&at.rows);
            let in_memory = v.mark.file().ok_or("no mark in memory")?;
            let on_disk = v.files.mark().ok_or("no refs.mark on disk")?;
            for (on, f) in [("in memory", &in_memory), ("on disk", &on_disk)] {
                let seq_ok = if on == "in memory" {
                    (f.seq, f.body) == (at.seq, at.digest)
                } else {
                    f.seq > before.seq && f.seq <= at.seq
                };
                if !seq_ok || f.rows != rows || f.inflight.is_some() {
                    return Err(format!(
                        "{what}, {when}: the mark {on} at seq {} with S {} and S′ {}, not \
                         at seq {} with the snapshot's rows settled",
                        f.seq,
                        if f.rows == rows {
                            "the snapshot's"
                        } else {
                            "another"
                        },
                        if f.inflight.is_some() { "kept" } else { "none" },
                        at.seq
                    ));
                }
            }
            Ok(())
        };
        // A start: the mark reopened from disk judges `at`.
        let reopened_passes = |at: &skynbd_refs::VersionView, when: &str| -> Result<(), String> {
            let on_disk = v.files.mark().ok_or("no refs.mark on disk")?;
            let reopened = Mark::new(
                v.mark.identity(),
                Some(on_disk),
                Box::new(MemoryFiles::default()),
                LAZY,
            )
            .map_err(|e| e.to_string())?;
            match reopened.judge_start(at) {
                crate::mark::Judged::Walk { .. } => Ok(()),
                other => Err(format!(
                    "{what}, {when}: a start on the mark reopened: {other:?}, not passed"
                )),
            }
        };
        let checked = async {
            renewed.map_err(|e| format!("{what}: node A's renewal: {e}"))?;
            v.store
                .landed_during("node A's publish inside the renewal's read")?;
            let now = v
                .writer()
                .version_view(vol)
                .await
                .map_err(|e| e.to_string())?
                .ok_or("no refs object")?;
            if now.seq != before.seq + 2 {
                return Err(format!(
                    "{what}: the bucket at seq {}, not {}: the race was not made",
                    now.seq,
                    before.seq + 2
                ));
            }
            if !now.rows.refs.contains_key("snap/v") {
                return Err(format!("{what}: the bucket's version has no snap/v"));
            }
            settled_at(&now, "before the publish's reply")?;
            reopened_passes(&now, "before the publish's reply")?;
            v.nothing_recorded(what)?;
            Ok(now)
        }
        .await;
        // The publish's reply let go, and the publish ended, whatever the
        // checks found.
        let (thread, go) = publish.ok_or("the publish was never made")?;
        let _ = go.send(());
        let published = thread
            .join()
            .map_err(|_| "the publish's thread panicked".to_string())?;
        let now = checked?;
        published.map_err(|e| format!("{what}: {e}"))?;
        v.store.landed_during("the publish's held reply")?;
        settled_at(&now, "after the publish's reply")?;
        reopened_passes(&now, "after the publish's reply")?;
        v.nothing_recorded("after the publish's reply")
    })
}

/// A mark kept in memory whose next write fails once it is armed to
/// ([`MemoryFiles`] beneath): a disk that refuses one write of
/// `refs.mark`.
#[derive(Clone, Default)]
struct FailOnce {
    files: MemoryFiles,
    fail: Arc<Mutex<bool>>,
}

impl FailOnce {
    fn fail_next(&self) {
        *self.fail.lock().expect("the fault") = true;
    }
}

impl crate::mark::MarkFiles for FailOnce {
    fn read(&self) -> std::io::Result<Option<Vec<u8>>> {
        crate::mark::MarkFiles::read(&self.files)
    }
    fn write(&self, bytes: &[u8]) -> std::io::Result<()> {
        if std::mem::take(&mut *self.fail.lock().expect("the fault")) {
            return Err(std::io::Error::other("the disk said no"));
        }
        crate::mark::MarkFiles::write(&self.files, bytes)
    }
    fn remove(&self) -> std::io::Result<()> {
        crate::mark::MarkFiles::remove(&self.files)
    }
}

/// B1's S′ not saved (the review of #364, thread 4991206028): node A's
/// publish of `snap/w` is admitted, and the write of its S′ to `refs.mark`
/// fails, so the publish is refused and sends no PUT. The same publish is
/// made again, with the same S′; the mark must write S′ before the PUT,
/// although its memory already holds it. A start that reopens `refs.mark`
/// while the PUT's reply is held judges the bucket's version, whose rows
/// are S′, and passes it.
pub(crate) fn check_a_failed_mark_write_then_the_same_publish() -> Result<(), String> {
    run(async {
        let v = Vol::new(54).await?;
        let vol = v.vol;
        let what = "a failed write of refs.mark, then the same publish";
        let files = FailOnce::default();
        let mark = Mark::new(
            v.mark.identity(),
            v.mark.file(),
            Box::new(files.clone()),
            LAZY,
        )
        .map_err(|e| e.to_string())?;
        let view = v
            .writer()
            .version_view(vol)
            .await
            .map_err(|e| e.to_string())?
            .ok_or("no refs object")?;
        mark.accept_start(&view).map_err(|e| e.to_string())?;
        let guarded = v
            .writer()
            .with_guard(Arc::clone(&mark) as Arc<dyn RefsGuard>);
        let snap = SnapId(ulid::Ulid::from_parts(1_753_000_000_000, 54));
        let ops = v.publish_ops("w", snap).await?;
        files.fail_next();
        match guarded.transact(vol, ops.clone()).await {
            Err(e) if e.to_string().contains("could not be written") => {}
            other => return Err(format!("{what}: the first publish: {other:?}")),
        }
        let unchanged = v
            .writer()
            .version_view(vol)
            .await
            .map_err(|e| e.to_string())?
            .ok_or("no refs object")?;
        if (unchanged.seq, unchanged.digest) != (view.seq, view.digest) {
            return Err(format!(
                "{what}: the refused publish sent its PUT (the bucket at seq {})",
                unchanged.seq
            ));
        }
        // The same publish again; at its held reply, a start reopens the
        // mark on disk and judges the bucket's version.
        let (disk, store, identity, key) = (
            files.files.clone(),
            v.store.inner.clone(),
            v.mark.identity(),
            Arc::clone(&v.key),
        );
        let judged: During = Box::pin(async move {
            let now = ObjectRefStore::sealed(store, key)
                .version_view(vol)
                .await
                .map_err(|e| e.to_string())?
                .ok_or("no refs object")?;
            let reopened = Mark::new(
                identity,
                disk.mark(),
                Box::new(MemoryFiles::default()),
                LAZY,
            )
            .map_err(|e| e.to_string())?;
            match reopened.judge_start(&now) {
                crate::mark::Judged::Walk { .. } => Ok(()),
                crate::mark::Judged::Refused(r) => Err(format!(
                    "a start on the mark reopened at the held reply: refused by rule {} at \
                     seq {}, not passed",
                    r.rule.number(),
                    r.seq
                )),
                other => Err(format!(
                    "a start on the mark reopened at the held reply: {other:?}, not passed"
                )),
            }
        });
        v.store.write_during(refs_key(vol), Read::Reply, judged);
        let out = guarded
            .transact(vol, ops)
            .await
            .map_err(|e| format!("{what}: the publish made again: {e}"))?;
        if out != TxnOutcome::Committed {
            return Err(format!("{what}: the publish made again: {out:?}"));
        }
        v.store
            .landed_during(&format!("{what}: the publish's held reply"))?;
        if mark.refused().is_some() || files.files.mark().and_then(|f| f.refused).is_some() {
            return Err(format!("{what}: a refusal recorded"));
        }
        Ok(())
    })
}

/// A store whose next conditional PUT has its connection closed after the
/// whole body was sent, on every attempt of the client ([`Rig`] beneath;
/// the review of #364, thread 4991428966): the client is told a dispatch
/// failure, as `S3Store::put_if` tells one, and the outcome is not seen.
/// The body is kept with its condition, the If-Match on the version the
/// write read, which the client's attempts all sent: the server may commit
/// it later under that condition ([`land`]), or never.
#[derive(Clone)]
struct Dropped {
    rig: Rig,
    kept: Arc<Mutex<Option<(Bytes, Precondition)>>>,
}

impl Dropped {
    fn new(rig: &Rig) -> Self {
        Self {
            rig: rig.clone(),
            kept: Arc::default(),
        }
    }

    /// The PUT whose connection dropped, taken out: its body and its
    /// condition.
    fn take(&self) -> Result<(Bytes, Precondition), String> {
        self.kept
            .lock()
            .map_err(|_| "the PUT kept")?
            .take()
            .ok_or_else(|| "no PUT kept".to_string())
    }
}

#[async_trait::async_trait]
impl ObjectStore for Dropped {
    async fn put(&self, key: &str, data: Bytes) -> Result<(), StoreError> {
        self.rig.put(key, data).await
    }
    async fn get(&self, key: &str, range: Option<Range<u64>>) -> Result<Bytes, StoreError> {
        self.rig.get(key, range).await
    }
    async fn exists(&self, key: &str) -> Result<bool, StoreError> {
        self.rig.exists(key).await
    }
    async fn list(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        self.rig.list(prefix).await
    }
    async fn delete(&self, key: &str) -> Result<(), StoreError> {
        self.rig.delete(key).await
    }
    async fn list_with_mtime(
        &self,
        prefix: &str,
    ) -> Result<Vec<(String, Option<u64>)>, StoreError> {
        self.rig.list_with_mtime(prefix).await
    }
    async fn list_sized(&self, prefix: &str) -> Result<Vec<skynbd_store::Listed>, StoreError> {
        self.rig.list_sized(prefix).await
    }
    async fn get_versioned(&self, key: &str) -> Result<(Bytes, String), StoreError> {
        self.rig.get_versioned(key).await
    }
    async fn put_if(&self, _: &str, data: Bytes, pre: Precondition) -> Result<String, StoreError> {
        *self.kept.lock().expect("the PUT kept") = Some((data, pre));
        Err(StoreError::Backend(
            "put_if: dispatch failure: the connection closed after the body was sent".into(),
        ))
    }
}

/// A PUT whose connection dropped ([`Dropped`]), committed by the server
/// now under the condition it was sent with: it lands where the object is
/// still the version it was made on, and is refused by its condition
/// otherwise.
async fn land(
    store: &MemoryStore,
    vol: VolumeId,
    put: (Bytes, Precondition),
) -> Result<(), StoreError> {
    let (bytes, pre) = put;
    store.put_if(&refs_key(vol), bytes, pre).await.map(|_| ())
}

/// The bucket's version now, read by a writer with the key.
async fn bucket(v: &Vol) -> Result<skynbd_refs::VersionView, String> {
    v.writer()
        .version_view(v.vol)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "no refs object".to_string())
}

/// `out` is a write deferred by the mark (N1): refused with nothing
/// recorded and nothing sent, as a write that is made again later.
fn deferred(out: Result<TxnOutcome, skynbd_refs::RefError>, what: &str) -> Result<(), String> {
    match out {
        Err(skynbd_refs::RefError::Refused(why)) if why.contains("deferred") => Ok(()),
        other => Err(format!("{what}: {other:?}, not deferred")),
    }
}

/// A start on `refs.mark` as it is on disk passes the bucket's version,
/// and nothing is recorded in memory or on disk.
async fn reopened_passes(v: &Vol, what: &str) -> Result<(), String> {
    let now = bucket(v).await?;
    let on_disk = v.files.mark().ok_or("no refs.mark on disk")?;
    let reopened = Mark::new(
        v.mark.identity(),
        Some(on_disk),
        Box::new(MemoryFiles::default()),
        LAZY,
    )
    .map_err(|e| e.to_string())?;
    match reopened.judge_start(&now) {
        crate::mark::Judged::Walk { .. } => {}
        other => {
            return Err(format!(
                "{what}: a start on the mark reopened at seq {}: {other:?}, not passed",
                now.seq
            ))
        }
    }
    v.nothing_recorded(what)
}

/// N1 of the review of #364: node A's publish p1 is admitted on seq N with
/// S′ its rows, and its conditional PUT's connection drops after the body
/// was sent ([`Dropped`]), its outcome not seen. Publish p2 (a retire would
/// do the same), another change of the rows, reads N, and p1's PUT lands
/// inside that read under its If-Match on N, before p2's PUT. Made on the
/// version p1 was admitted on while p1's S′ is unresolved, p2 is deferred:
/// nothing is sent and nothing recorded, and S′ is not replaced. p2 made
/// again reads N+1, p1's rows, which are S′: S settles to them, p2 lands,
/// nothing is recorded, and a start on the mark reopened passes the
/// bucket's version. First built, S′ was one slot that p2 replaced, and
/// p2's retry on N+1 was refused by rule 4, a sticky refusal of the
/// daemon's own write.
pub(crate) fn check_a_late_publish_after_the_next_rows_write() -> Result<(), String> {
    run(async {
        let v = Vol::new(55).await?;
        let vol = v.vol;
        let what = "a late publish after the next write of the rows";
        let ops1 = v
            .publish_ops("p1", SnapId(ulid::Ulid::from_parts(1_753_000_000_000, 551)))
            .await?;
        let ops2 = v
            .publish_ops("p2", SnapId(ulid::Ulid::from_parts(1_753_000_000_000, 552)))
            .await?;
        let dropped = Dropped::new(&v.store);
        let p1 = ObjectRefStore::sealed(dropped.clone(), Arc::clone(&v.key))
            .with_guard(Arc::clone(&v.mark) as Arc<dyn RefsGuard>);
        match p1.transact(vol, ops1).await {
            Err(e) if e.to_string().contains("dispatch failure") => {}
            other => return Err(format!("{what}: p1's connection did not drop: {other:?}")),
        }
        let put = dropped.take()?;
        // p2 reads N; p1's PUT lands inside that read, before p2's PUT.
        let store = v.store.inner.clone();
        let landing: During = Box::pin(async move {
            land(&store, vol, put)
                .await
                .map_err(|e| format!("p1's PUT under its If-Match: {e}"))
        });
        v.store
            .write_during(refs_key(vol), Read::Versioned, landing);
        let first = v.guarded().transact(vol, ops2.clone()).await;
        v.store.landed_during("p1's late PUT")?;
        deferred(
            first,
            &format!("{what}: p2 made on the version p1 was admitted on"),
        )?;
        v.nothing_recorded(what)?;
        let out = v
            .guarded()
            .transact(vol, ops2)
            .await
            .map_err(|e| format!("{what}: p2 made again: {e}"))?;
        if out != TxnOutcome::Committed {
            return Err(format!("{what}: p2 made again: {out:?}"));
        }
        let now = bucket(&v).await?;
        for t in ["snap/p1", "snap/p2"] {
            if !now.rows.refs.contains_key(t) {
                return Err(format!("{what}: the bucket's version has no {t}"));
            }
        }
        reopened_passes(&v, what).await
    })
}

/// N1 through the lease's renewal (the review of #364, thread 4991428966):
/// node A's publish d1 is admitted on seq N, S′ its rows written to
/// `refs.mark`, and its PUT's connection drops after the body was sent.
/// Publish d2, another change of the rows, reads N: deferred, it sends
/// nothing, records nothing and leaves S′ d1's, in memory and on disk. The
/// lease's renewal, which leaves the rows as they are, is not deferred and
/// moves the version past N. Where `landed`, d1's PUT is committed by the
/// server inside the renewal's read under its If-Match on N: the renewal
/// loses the etag race, is made again on N+1, whose rows are S′, and lands
/// at N+2. Otherwise the renewal lands at N+1, and d1's PUT committed
/// after it is refused by its If-Match: it never lands. Either way S′ is
/// settled to the bucket's rows, d2 made again lands, nothing is recorded,
/// and a start on the mark reopened passes the bucket's version.
pub(crate) fn check_a_dropped_publish_then_another(landed: bool) -> Result<(), String> {
    run(async move {
        let v = Vol::new(if landed { 56 } else { 57 }).await?;
        let vol = v.vol;
        let what = if landed {
            "a publish whose connection dropped, landed late"
        } else {
            "a publish whose connection dropped, never landed"
        };
        let ops1 = v
            .publish_ops("d1", SnapId(ulid::Ulid::from_parts(1_753_000_000_000, 561)))
            .await?;
        let ops2 = v
            .publish_ops("d2", SnapId(ulid::Ulid::from_parts(1_753_000_000_000, 562)))
            .await?;
        let before = bucket(&v).await?;
        let dropped = Dropped::new(&v.store);
        let d1 = ObjectRefStore::sealed(dropped.clone(), Arc::clone(&v.key))
            .with_guard(Arc::clone(&v.mark) as Arc<dyn RefsGuard>);
        match d1.transact(vol, ops1).await {
            Err(e) if e.to_string().contains("dispatch failure") => {}
            other => return Err(format!("{what}: d1's connection did not drop: {other:?}")),
        }
        let put = dropped.take()?;
        let pending = v.mark.file().and_then(|f| f.inflight);
        if pending.is_none() || v.files.mark().and_then(|f| f.inflight) != pending {
            return Err(format!(
                "{what}: d1's S′ not in the mark, in memory and on disk"
            ));
        }
        // d2 on N, d1's outcome not seen.
        deferred(
            v.guarded().transact(vol, ops2.clone()).await,
            &format!("{what}: d2 made on the version d1 was admitted on"),
        )?;
        let now = bucket(&v).await?;
        if (now.seq, now.digest) != (before.seq, before.digest) {
            return Err(format!(
                "{what}: the deferred d2 sent its PUT (the bucket at seq {})",
                now.seq
            ));
        }
        for (on, inflight) in [
            ("in memory", v.mark.file().and_then(|f| f.inflight)),
            ("on disk", v.files.mark().and_then(|f| f.inflight)),
        ] {
            if inflight != pending {
                return Err(format!("{what}: S′ {on} is not d1's after d2 was deferred"));
            }
        }
        v.nothing_recorded(what)?;
        // The lease's renewal moves the version past N.
        let renewal = format!("{what}: the lease's renewal");
        if landed {
            let store = v.store.inner.clone();
            let landing: During = Box::pin(async move {
                land(&store, vol, put)
                    .await
                    .map_err(|e| format!("d1's PUT under its If-Match: {e}"))
            });
            v.store
                .write_during(refs_key(vol), Read::Versioned, landing);
            v.renew(&v.guarded(), "test/renewed", 1)
                .await
                .map_err(|e| format!("{renewal}: {e}"))?;
            v.store
                .landed_during("d1's late PUT inside the renewal's read")?;
        } else {
            v.renew(&v.guarded(), "test/renewed", 1)
                .await
                .map_err(|e| format!("{renewal}: {e}"))?;
            match land(&v.store.inner, vol, put).await {
                Err(StoreError::PreconditionFailed(_)) => {}
                other => {
                    return Err(format!(
                        "{what}: d1's PUT after the renewal: {other:?}, not refused by its If-Match"
                    ))
                }
            }
        }
        let now = bucket(&v).await?;
        let seq = before.seq + if landed { 2 } else { 1 };
        if now.seq != seq
            || now.rows.refs.contains_key("snap/d1") != landed
            || !now.rows.meta.contains_key("test/renewed")
        {
            return Err(format!(
                "{what}: the bucket at seq {} with snap/d1 {} after the renewal, not at seq \
                 {seq} with it {landed}",
                now.seq,
                now.rows.refs.contains_key("snap/d1")
            ));
        }
        let settled = v.mark.file().ok_or("no mark in memory")?;
        if settled.inflight.is_some() || settled.rows != rows_digest(&now.rows) {
            return Err(format!(
                "{what}: S′ not settled by the renewal (S′ {}, S the bucket's {})",
                if settled.inflight.is_some() {
                    "kept"
                } else {
                    "none"
                },
                settled.rows == rows_digest(&now.rows)
            ));
        }
        v.nothing_recorded(what)?;
        let out = v
            .guarded()
            .transact(vol, ops2)
            .await
            .map_err(|e| format!("{what}: d2 made again: {e}"))?;
        if out != TxnOutcome::Committed {
            return Err(format!("{what}: d2 made again: {out:?}"));
        }
        let now = bucket(&v).await?;
        if !now.rows.refs.contains_key("snap/d2") || now.rows.refs.contains_key("snap/d1") != landed
        {
            return Err(format!(
                "{what}: the bucket's version after d2 is not as made"
            ));
        }
        reopened_passes(&v, what).await
    })
}

/// What the lease's read saw ([`check_a_restart_on_a_dropped_publish`]):
/// `refs.mark` on disk, and the bucket's version once d1 landed or not.
type AtTheTake = Arc<Mutex<Option<(Option<MarkFile>, skynbd_refs::VersionView)>>>;

/// S′ across a restart (the review of #364, thread 4991587837): node A's
/// publish d1 is admitted on seq N, S′ its rows written to `refs.mark`,
/// and its PUT's connection drops after the body was sent; d2 is deferred.
/// Node A is killed, and its keeper restarts from `refs.mark` as it is on
/// disk: its start's check ([`MarkCheck`], through [`Keeper::keep`]) reads
/// N, the very version d1's PUT was admitted on, whose If-Match it leaves
/// valid. S′ is kept, in memory and on disk, while the start sees that
/// version. Where `landed`, d1's PUT is committed by the server between
/// the lease's GET and its PUT: the take loses the etag race and is made
/// again on N+1, whose rows are S′, and lands at N+2; a start on the mark
/// as it was on disk when d1 landed passes N+1. Otherwise the take lands
/// at N+1 and d1's PUT committed after it is refused by its If-Match.
/// Either way the take is not refused, S′ is settled to the bucket's rows
/// by the take's landing, in memory and on disk, before any uploader work,
/// d2 made again lands, nothing is recorded, and a start on the mark
/// reopened passes the bucket's version. First built, the start cleared
/// S′ on N, and the take's retry on N+1 was refused by rule 4, a sticky
/// refusal of the daemon's own write.
pub(crate) fn check_a_restart_on_a_dropped_publish(landed: bool) -> Result<(), String> {
    run(async move {
        let mut v = Vol::new(if landed { 58 } else { 59 }).await?;
        let vol = v.vol;
        let what = if landed {
            "a restart on a dropped publish, landed between the take's read and its PUT"
        } else {
            "a restart on a dropped publish, never landed"
        };
        let ops1 = v
            .publish_ops("d1", SnapId(ulid::Ulid::from_parts(1_753_000_000_000, 581)))
            .await?;
        let ops2 = v
            .publish_ops("d2", SnapId(ulid::Ulid::from_parts(1_753_000_000_000, 582)))
            .await?;
        let before = bucket(&v).await?;
        let dropped = Dropped::new(&v.store);
        let d1 = ObjectRefStore::sealed(dropped.clone(), Arc::clone(&v.key))
            .with_guard(Arc::clone(&v.mark) as Arc<dyn RefsGuard>);
        match d1.transact(vol, ops1).await {
            Err(e) if e.to_string().contains("dispatch failure") => {}
            other => return Err(format!("{what}: d1's connection did not drop: {other:?}")),
        }
        let put = dropped.take()?;
        let pending = v.files.mark().and_then(|f| f.inflight);
        if pending.is_none() {
            return Err(format!("{what}: d1's S′ not on disk"));
        }
        deferred(
            v.guarded().transact(vol, ops2.clone()).await,
            &format!("{what}: d2 made on the version d1 was admitted on"),
        )?;
        // `kill -9`: the keeper restarts from `refs.mark` as it is on disk.
        let on_disk = read_mark(&v.files).map_err(|e| e.to_string())?;
        v.mark = Mark::new(v.mark.identity(), on_disk, Box::new(v.files.clone()), LAZY)
            .map_err(|e| e.to_string())?;
        let check = MarkCheck::new(
            Arc::clone(&v.mark),
            Arc::new(v.writer()),
            v.store.clone(),
            vol,
        );
        let mut keeper =
            Keeper::new(v.guarded(), vol, "node-a", 30_000).with_start_check(Box::new(check));
        // Inside the take's read, once the start's check has passed:
        // `refs.mark` on disk read, and d1's PUT committed where `landed`.
        let seen: AtTheTake = Arc::default();
        let store = v.store.inner.clone();
        let key = Arc::clone(&v.key);
        let files = v.files.clone();
        let at = Arc::clone(&seen);
        let (now_put, later_put) = if landed {
            (Some(put), None)
        } else {
            (None, Some(put))
        };
        let inside: During = Box::pin(async move {
            let mark = files.mark();
            if let Some(put) = now_put {
                land(&store, vol, put)
                    .await
                    .map_err(|e| format!("d1's PUT under its If-Match: {e}"))?;
            }
            let now = ObjectRefStore::sealed(store, key)
                .version_view(vol)
                .await
                .map_err(|e| e.to_string())?
                .ok_or("no refs object")?;
            *at.lock().map_err(|_| "the take's read")? = Some((mark, now));
            Ok(())
        });
        v.store.write_during(refs_key(vol), Read::Versioned, inside);
        let state = keeper.keep().await.clone();
        if !matches!(state, LeaseState::Held { .. }) {
            return Err(format!("{what}: the lease's take: {state:?}"));
        }
        v.store.landed_during("inside the lease's read")?;
        v.nothing_recorded(what)?;
        let (at_take, then) = seen
            .lock()
            .map_err(|_| "the take's read")?
            .take()
            .ok_or("the take's read saw nothing")?;
        let at_take = at_take.ok_or("no refs.mark on disk at the take's read")?;
        if at_take.inflight != pending || (at_take.seq, at_take.body) != (before.seq, before.digest)
        {
            return Err(format!(
                "{what}: refs.mark on disk at the take's read: seq {}, S′ {}, not d1's on seq {}",
                at_take.seq,
                if at_take.inflight.is_some() {
                    "another"
                } else {
                    "none"
                },
                before.seq
            ));
        }
        // A start on the mark as it was on disk then passes the bucket's
        // version then (N+1 with d1 where `landed`, N otherwise).
        let reopened = Mark::new(
            v.mark.identity(),
            Some(at_take),
            Box::new(MemoryFiles::default()),
            LAZY,
        )
        .map_err(|e| e.to_string())?;
        match reopened.judge_start(&then) {
            crate::mark::Judged::Walk { .. } => {}
            other => {
                return Err(format!(
                    "{what}: a start on refs.mark at the take's read, of seq {}: {other:?}",
                    then.seq
                ))
            }
        }
        if let Some(put) = later_put {
            match land(&v.store.inner, vol, put).await {
                Err(StoreError::PreconditionFailed(_)) => {}
                other => {
                    return Err(format!(
                        "{what}: d1's PUT after the take: {other:?}, not refused by its If-Match"
                    ))
                }
            }
        }
        let now = bucket(&v).await?;
        let seq = before.seq + if landed { 2 } else { 1 };
        if now.seq != seq || now.rows.refs.contains_key("snap/d1") != landed {
            return Err(format!(
                "{what}: the bucket at seq {} with snap/d1 {} after the take, not at seq {seq} \
                 with it {landed}",
                now.seq,
                now.rows.refs.contains_key("snap/d1")
            ));
        }
        for (on, file) in [("in memory", v.mark.file()), ("on disk", v.files.mark())] {
            let file = file.ok_or_else(|| format!("{what}: no mark {on}"))?;
            if file.inflight.is_some() || file.rows != rows_digest(&now.rows) {
                return Err(format!(
                    "{what}: S′ not settled {on} by the take (S′ {}, S the bucket's {})",
                    if file.inflight.is_some() {
                        "kept"
                    } else {
                        "none"
                    },
                    file.rows == rows_digest(&now.rows)
                ));
            }
        }
        let out = v
            .guarded()
            .transact(vol, ops2)
            .await
            .map_err(|e| format!("{what}: d2 made again: {e}"))?;
        if out != TxnOutcome::Committed {
            return Err(format!("{what}: d2 made again: {out:?}"));
        }
        let now = bucket(&v).await?;
        if !now.rows.refs.contains_key("snap/d2") || now.rows.refs.contains_key("snap/d1") != landed
        {
            return Err(format!(
                "{what}: the bucket's version after d2 is not as made"
            ));
        }
        reopened_passes(&v, what).await
    })
}

/// A commit object made on `parent` (`None`: a root, which shares no
/// history with H), PUT where the walk reads it (no segments: the walk
/// reads only its parent).
async fn put_commit_on(v: &Vol, parent: Option<CommitHash>, n: u64) -> Result<CommitHash, String> {
    let commit = Commit {
        vol_id: v.vol,
        parent,
        shard_index: [0; 32],
        segments: Vec::new(),
        flush_seq: 1000 + n,
        created_at_ms: 1_753_000_000_000 + n,
        kind: CommitKind::Flush,
        group: Some(1000 + n),
        epoch: 0,
    };
    let bytes = commit.encode().map_err(|e| e.to_string())?;
    let hash = *blake3::hash(&bytes).as_bytes();
    v.store
        .inner
        .put(&keys::commit(v.vol, &hash), bytes.into())
        .await
        .map_err(|e| e.to_string())?;
    Ok(hash)
}

/// A commit object made on `parent` by node A, PUT where the walk reads it.
async fn put_commit(v: &Vol, parent: CommitHash, n: u64) -> Result<CommitHash, String> {
    put_commit_on(v, Some(parent), n).await
}

/// `next` made the head through `refs`, on the head the bucket holds now.
async fn commit_on_head(
    v: &Vol,
    refs: &ObjectRefStore<impl ObjectStore>,
    next: CommitHash,
) -> Result<TxnOutcome, skynbd_refs::RefError> {
    let head = v.writer().get(v.vol, "head").await?;
    refs.transact(
        v.vol,
        vec![RefOp::CasRef {
            name: "head".into(),
            expected: head,
            new_commit: Some(next),
        }],
    )
    .await
}

/// A write made inside the next read of the refs object with its etag
/// (the lease's take's), once: another writer with the key (no mark) moves
/// head from `from` to `to`, as node A's commit whose PUT was in flight at
/// a kill lands, or as a forker's lands.
fn head_moved_during(v: &Vol, from: CommitHash, to: CommitHash) {
    let writer = ObjectRefStore::sealed(v.store.inner.clone(), Arc::clone(&v.key));
    let vol = v.vol;
    let write: During = Box::pin(async move {
        let expected = writer
            .get(vol, "head")
            .await
            .map_err(|e| format!("the head read inside the take's read: {e}"))?;
        if expected.as_ref().map(|r| r.commit) != Some(from) {
            return Err("the head inside the take's read is not the one expected".into());
        }
        let out = writer
            .transact(
                vol,
                vec![RefOp::CasRef {
                    name: "head".into(),
                    expected,
                    new_commit: Some(to),
                }],
            )
            .await
            .map_err(|e| format!("the head moved inside the take's read: {e}"))?;
        if out != TxnOutcome::Committed {
            return Err(format!("the head moved inside the take's read: {out:?}"));
        }
        Ok(())
    });
    v.store.write_during(refs_key(vol), Read::Versioned, write);
}

/// A start on `file` (a mark reopened from it, kept in files of its own)
/// judging `view` passes: rules 1, 2 and 4, and the walk from its head by
/// parent hashes to H, with nothing recorded on that mark.
async fn a_start_passes(
    v: &Vol,
    file: MarkFile,
    view: &skynbd_refs::VersionView,
    what: &str,
) -> Result<(), String> {
    let reopened = Mark::new(
        v.mark.identity(),
        Some(file),
        Box::new(MemoryFiles::default()),
        LAZY,
    )
    .map_err(|e| e.to_string())?;
    let to = match reopened.judge_start(view) {
        Judged::Walk { to } => to,
        other => {
            return Err(format!(
                "{what}: a start on the mark reopened, at seq {}: {other:?}, not passed",
                view.seq
            ))
        }
    };
    let head = view
        .rows
        .head()
        .ok_or_else(|| format!("{what}: no head at seq {}", view.seq))?;
    match walk(&v.store.inner, v.vol, head, to, WALK_LIMIT).await {
        Walked::Met(_) => {}
        other => {
            return Err(format!(
                "{what}: the walk of a start on the mark reopened, at seq {}: {other:?}",
                view.seq
            ))
        }
    }
    if reopened.refused().is_some() {
        return Err(format!(
            "{what}: a start on the mark reopened recorded a refusal"
        ));
    }
    Ok(())
}

/// A start on `refs.mark` as it is on disk now passes the bucket's version
/// now (the walk included).
async fn the_mark_on_disk_passes(v: &Vol, what: &str) -> Result<(), String> {
    let now = bucket(v).await?;
    let file = v
        .files
        .mark()
        .ok_or_else(|| format!("{what}: no refs.mark on disk"))?;
    a_start_passes(v, file, &now, what).await
}

/// In the start's window, after a version past the start's with a head the
/// mark does not know was read: the lease's take `state` came to nothing
/// (the uploader does no work without the lease), nothing is recorded and
/// nothing counted, the guard is disarmed, `refs.mark` on disk is still
/// `on_disk`, and no work is done while it is: a commit and a publish are
/// refused with nothing sent, and a sweep is refused before any DELETE.
async fn idle_in_the_window(
    v: &Vol,
    state: &LeaseState,
    on_disk: &MarkFile,
    what: &str,
) -> Result<(), String> {
    if !matches!(state, LeaseState::None(_)) {
        return Err(format!(
            "{what}: the lease's take: {state:?}, not left untaken"
        ));
    }
    v.nothing_recorded(what)?;
    let figures = v.figures();
    if figures.auth_object != 0 || figures.walk_missing != 0 {
        return Err(format!(
            "{what}: counted: auth_object {}, walk_missing {}",
            figures.auth_object, figures.walk_missing
        ));
    }
    if v.mark.armed() {
        return Err(format!("{what}: the guard still armed"));
    }
    if v.files.mark().as_ref() != Some(on_disk) {
        return Err(format!("{what}: refs.mark on disk changed"));
    }
    let before = bucket(v).await?;
    let head = before.rows.head().ok_or("no head")?;
    let c = put_commit(v, head, 90).await?;
    match commit_on_head(v, &v.guarded(), c).await {
        Err(skynbd_refs::RefError::Refused(_)) => {}
        other => return Err(format!("{what}: a commit: {other:?}, not refused")),
    }
    let ops = v
        .publish_ops("w", SnapId(ulid::Ulid::from_parts(1_753_000_000_000, 909)))
        .await?;
    match v.guarded().transact(v.vol, ops).await {
        Err(skynbd_refs::RefError::Refused(_)) => {}
        other => return Err(format!("{what}: a publish: {other:?}, not refused")),
    }
    let keys = v.keys().await?;
    let report = v.sweep().await?;
    match &report.ended {
        Some(SweepEnd::Refused(_)) => {}
        other => return Err(format!("{what}: a sweep: {other:?}, not refused")),
    }
    nothing_deleted(v, &report, &keys, what).await?;
    let after = bucket(v).await?;
    if (after.seq, after.digest) != (before.seq, before.digest) {
        return Err(format!(
            "{what}: the refs object written (seq {} to {})",
            before.seq, after.seq
        ));
    }
    v.nothing_recorded(what)?;
    if v.files.mark().as_ref() != Some(on_disk) {
        return Err(format!(
            "{what}: refs.mark on disk changed by the work refused"
        ));
    }
    Ok(())
}

/// Node A killed and restarted: its mark read again from `refs.mark` as it
/// is on disk (nothing flushed), with no H′, and its keeper with the
/// start's check ([`MarkCheck`]) through [`Keeper::keep`].
fn restarted(v: &mut Vol) -> Result<Keeper<Refs>, String> {
    let check = reopened(v)?;
    Ok(Keeper::new(v.guarded(), v.vol, "node-a", 30_000).with_start_check(Box::new(check)))
}

/// Node A's mark read again from `refs.mark` as it is on disk, with no H′,
/// and the start's check of it.
fn reopened(v: &mut Vol) -> Result<MarkCheck<Rig>, String> {
    let on_disk = read_mark(&v.files).map_err(|e| e.to_string())?;
    v.mark = Mark::new(v.mark.identity(), on_disk, Box::new(v.files.clone()), LAZY)
        .map_err(|e| e.to_string())?;
    Ok(MarkCheck::new(
        Arc::clone(&v.mark),
        Arc::new(v.writer()),
        v.store.clone(),
        v.vol,
    ))
}

/// A start check that passes each time and counts its calls: step 8 of an
/// encrypted volume, before the mark's check in `skyzfsd`'s chain.
struct Step8(Arc<AtomicU64>);

impl StartCheck for Step8 {
    fn check(&mut self) -> Pin<Box<dyn Future<Output = StartChecked> + Send + '_>> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { StartChecked::Passed })
    }
}

/// A walk that cannot be made once in the start's window, through the
/// chain `skyzfsd` gives its keeper (step 8, then the mark's check), not
/// the mark's check alone (the review of #364, thread 4992101824): node A
/// restarts from `refs.mark` at seq N, head H; both checks pass N, and
/// its commit c1 on H lands inside the lease's take's read (no verdict,
/// the guard disarmed). At the next keep the chain makes the mark's check
/// again, and its walk from c1 fails on the store (the commit's GET
/// answers 503): nothing is judged, the lease is not taken and the guard
/// stays disarmed. The store answers again: the next keep makes the mark's
/// check again, not step 8, its walk meets H, and the take lands at N+2,
/// the guard armed. As first built, the keeper took the chain as passed
/// after the walk's failure, made no check at any keep after it, and the
/// guard stayed disarmed: no take, commit, publish or sweep for good.
pub(crate) fn check_a_failed_walk_in_the_start_window() -> Result<(), String> {
    run(async {
        let mut v = Vol::new(66).await?;
        let vol = v.vol;
        let what = "a failed walk in the start's window, through the chain";
        let before = bucket(&v).await?;
        let h = before.rows.head().ok_or("no head")?;
        let c1 = put_commit(&v, h, 1).await?;
        let mark = reopened(&mut v)?;
        let step8 = Arc::new(AtomicU64::new(0));
        let chain = Chain::new(vec![Box::new(Step8(Arc::clone(&step8))), Box::new(mark)]);
        let mut keeper =
            Keeper::new(v.guarded(), vol, "node-a", 30_000).with_start_check(Box::new(chain));
        // Keep 1: c1 lands inside the take's read; no verdict.
        head_moved_during(&v, h, c1);
        let state = keeper.keep().await.clone();
        v.store.landed_during("c1 inside the take's read")?;
        let on_disk = v.files.mark().ok_or("no refs.mark on disk")?;
        idle_in_the_window(&v, &state, &on_disk, &format!("{what}: at the no verdict")).await?;
        // Keep 2: the mark's check made again, its walk failing on the store.
        v.store
            .fail_gets(&keys::commit(vol, &c1), "503 Service Unavailable");
        let state = keeper.keep().await.clone();
        v.store.heal();
        match &state {
            LeaseState::None(why) if why.contains("the mark's walk") => {}
            other => {
                return Err(format!(
                    "{what}: keep 2, the walk failing: {other:?}, not the walk's no verdict"
                ))
            }
        }
        v.nothing_recorded(what)?;
        if v.mark.armed() {
            return Err(format!("{what}: the guard armed after the walk failed"));
        }
        // Keep 3: the walk made again, and the take lands.
        let state = keeper.keep().await.clone();
        if !matches!(state, LeaseState::Held { .. }) {
            return Err(format!(
                "{what}: keep 3, the store answering again: {state:?}, not Held"
            ));
        }
        let calls = step8.load(Ordering::SeqCst);
        if calls != 1 {
            return Err(format!("{what}: step 8 made {calls} times, not once"));
        }
        if !v.mark.armed() {
            return Err(format!("{what}: the guard not armed once the take landed"));
        }
        v.nothing_recorded(what)?;
        let now = bucket(&v).await?;
        if (now.seq, now.rows.head()) != (before.seq + 2, Some(c1)) {
            return Err(format!(
                "{what}: the bucket at seq {} after the take, not at seq {} with head c1",
                now.seq,
                before.seq + 2
            ));
        }
        the_mark_on_disk_passes(&v, &format!("{what}: after the take landed")).await?;
        reopened_passes(&v, what).await
    })
}

/// H′ across a restart (the lead's question after thread 4991587837 of
/// the review of #364, and the lead's ruling: option 2): node A's commit
/// c1 is made on H at seq N, entered in H′ before its PUT, and its PUT's
/// connection drops after the body was sent: its outcome is not known when
/// node A is killed. H′ is kept in memory only, so the keeper restarts
/// from `refs.mark` with none; its start's check ([`MarkCheck`], through
/// [`Keeper::keep`]) reads N, whose head is H, and the walk has nothing to
/// restore. Where `landed`, c1's PUT is committed by the server between
/// the lease's GET and its PUT (still under its If-Match on N): the take
/// loses the etag race and reads N+1, whose head is c1, a commit of this
/// daemon made on H and not in H′. That version is past the start's and
/// read before the first guarded write after the start landed (the start's
/// window): no verdict. Nothing is recorded or counted, the guard is
/// disarmed and no work is done while it is; the keeper makes the start's
/// check again, whose walk from c1 meets H, and the next take is made on
/// N+1 and lands at N+2, H moved to c1. Otherwise the take lands at N+1
/// and c1's PUT committed after it is refused by its If-Match. First
/// built, the take's retry on N+1 was refused by rule 3, a sticky refusal
/// of the daemon's own commit. Either way the next commit made on the
/// bucket's head lands, nothing is recorded, and a start on `refs.mark`
/// as it is on disk passes the bucket's version at each point: at the
/// restart, at the take's read, at the window's no verdict, at the next
/// take's read (the start made again), after the take landed and after the
/// next commit.
pub(crate) fn check_a_restart_on_a_dropped_commit(landed: bool) -> Result<(), String> {
    run(async move {
        let mut v = Vol::new(if landed { 61 } else { 62 }).await?;
        let vol = v.vol;
        let what = if landed {
            "a restart on a dropped commit, landed between the take's read and its PUT"
        } else {
            "a restart on a dropped commit, never landed"
        };
        let before = bucket(&v).await?;
        let h = before.rows.head().ok_or("no head")?;
        let c1 = put_commit(&v, h, 1).await?;
        let dropped = Dropped::new(&v.store);
        let a = ObjectRefStore::sealed(dropped.clone(), Arc::clone(&v.key))
            .with_guard(Arc::clone(&v.mark) as Arc<dyn RefsGuard>);
        match commit_on_head(&v, &a, c1).await {
            Err(e) if e.to_string().contains("dispatch failure") => {}
            other => return Err(format!("{what}: c1's connection did not drop: {other:?}")),
        }
        let put = dropped.take()?;
        if v.mark.inflight_heads() != vec![c1] {
            return Err(format!("{what}: c1 is not in H′ before its PUT"));
        }
        // `kill -9`: the keeper restarts from `refs.mark` as it is on disk,
        // with no H′.
        let mut keeper = restarted(&mut v)?;
        the_mark_on_disk_passes(&v, &format!("{what}: at the restart")).await?;
        // Inside the take's read, once the start's check has passed:
        // `refs.mark` on disk read, and c1's PUT committed where `landed`.
        let seen: AtTheTake = Arc::default();
        let store = v.store.inner.clone();
        let key = Arc::clone(&v.key);
        let files = v.files.clone();
        let at = Arc::clone(&seen);
        let (now_put, later_put) = if landed {
            (Some(put), None)
        } else {
            (None, Some(put))
        };
        let inside: During = Box::pin(async move {
            let mark = files.mark();
            if let Some(put) = now_put {
                land(&store, vol, put)
                    .await
                    .map_err(|e| format!("c1's PUT under its If-Match: {e}"))?;
            }
            let now = ObjectRefStore::sealed(store, key)
                .version_view(vol)
                .await
                .map_err(|e| e.to_string())?
                .ok_or("no refs object")?;
            *at.lock().map_err(|_| "the take's read")? = Some((mark, now));
            Ok(())
        });
        v.store.write_during(refs_key(vol), Read::Versioned, inside);
        let state = keeper.keep().await.clone();
        v.store.landed_during("inside the lease's read")?;
        let (at_take, then) = seen
            .lock()
            .map_err(|_| "the take's read")?
            .take()
            .ok_or("the take's read saw nothing")?;
        let at_take = at_take.ok_or("no refs.mark on disk at the take's read")?;
        if (at_take.seq, at_take.body, at_take.head) != (before.seq, before.digest, h) {
            return Err(format!(
                "{what}: refs.mark on disk at the take's read is of seq {}, not the start's {}",
                at_take.seq, before.seq
            ));
        }
        if then.rows.head() != Some(if landed { c1 } else { h }) {
            return Err(format!("{what}: the bucket's head at the take's read"));
        }
        // A start on the mark as it was on disk then passes the bucket's
        // version then (N+1 with c1 where `landed`, N otherwise).
        a_start_passes(
            &v,
            at_take.clone(),
            &then,
            &format!("{what}: at the take's read"),
        )
        .await?;
        if landed {
            // The take's retry read N+1 in the start's window: no verdict.
            let window = format!("{what}: at the window's no verdict");
            idle_in_the_window(&v, &state, &at_take, &window).await?;
            the_mark_on_disk_passes(&v, &window).await?;
            // The start's check made again at the next keep, before its
            // take: inside that take's read, `refs.mark` on disk is the
            // start's acceptance of N+1, H moved to c1.
            let seen: AtTheTake = Arc::default();
            let store = v.store.inner.clone();
            let key = Arc::clone(&v.key);
            let files = v.files.clone();
            let at = Arc::clone(&seen);
            let inside: During = Box::pin(async move {
                let mark = files.mark();
                let now = ObjectRefStore::sealed(store, key)
                    .version_view(vol)
                    .await
                    .map_err(|e| e.to_string())?
                    .ok_or("no refs object")?;
                *at.lock().map_err(|_| "the take's read")? = Some((mark, now));
                Ok(())
            });
            v.store.write_during(refs_key(vol), Read::Versioned, inside);
            let state = keeper.keep().await.clone();
            if !matches!(state, LeaseState::Held { .. }) {
                return Err(format!(
                    "{what}: the lease's take after the start's check made again: {state:?}"
                ));
            }
            v.store.landed_during("inside the next take's read")?;
            let (again, then) = seen
                .lock()
                .map_err(|_| "the take's read")?
                .take()
                .ok_or("the next take's read saw nothing")?;
            let again = again.ok_or("no refs.mark on disk at the next take's read")?;
            if (again.seq, again.head) != (before.seq + 1, c1) {
                return Err(format!(
                    "{what}: refs.mark on disk at the next take's read is of seq {}, not the \
                     start's acceptance of seq {} with head c1",
                    again.seq,
                    before.seq + 1
                ));
            }
            a_start_passes(
                &v,
                again,
                &then,
                &format!("{what}: at the next take's read"),
            )
            .await?;
        } else if !matches!(state, LeaseState::Held { .. }) {
            return Err(format!("{what}: the lease's take: {state:?}"));
        }
        v.nothing_recorded(what)?;
        if !v.mark.armed() {
            return Err(format!("{what}: the guard not armed once the take landed"));
        }
        if let Some(put) = later_put {
            match land(&v.store.inner, vol, put).await {
                Err(StoreError::PreconditionFailed(_)) => {}
                other => {
                    return Err(format!(
                        "{what}: c1's PUT after the take: {other:?}, not refused by its If-Match"
                    ))
                }
            }
        }
        let now = bucket(&v).await?;
        let (seq, head) = if landed {
            (before.seq + 2, c1)
        } else {
            (before.seq + 1, h)
        };
        if now.seq != seq || now.rows.head() != Some(head) {
            return Err(format!(
                "{what}: the bucket at seq {} after the take, not at seq {seq} with head {}",
                now.seq,
                if landed { "c1" } else { "H" }
            ));
        }
        if v.mark.file().map(|f| f.head) != Some(head) {
            return Err(format!(
                "{what}: the mark in memory is not at the bucket's head"
            ));
        }
        the_mark_on_disk_passes(&v, &format!("{what}: after the take landed")).await?;
        // The uploader's next commit, made on the bucket's head.
        let c2 = put_commit(&v, head, 2).await?;
        let out = commit_on_head(&v, &v.guarded(), c2)
            .await
            .map_err(|e| format!("{what}: the next commit: {e}"))?;
        if out != TxnOutcome::Committed {
            return Err(format!("{what}: the next commit: {out:?}"));
        }
        v.mark.flush().map_err(|e| e.to_string())?;
        the_mark_on_disk_passes(&v, &format!("{what}: after the next commit")).await?;
        reopened_passes(&v, what).await
    })
}

/// A fork in the start's window (the lead's ruling on H′ across a kill):
/// node A restarts from `refs.mark` at seq N, head H, and its start's
/// check passes N. Inside the lease's take's read, another writer with the
/// key makes head a commit F that shares no history with H (a root), at
/// N+1. The take's retry reads N+1, past the start's version with a head
/// the mark does not know, before the first guarded write after the start
/// landed: no verdict, nothing recorded or counted, the guard disarmed and
/// no work done. The keeper makes the start's check again, and its walk
/// from F finds a commit with no parent and not H: rule 3, recorded in
/// memory and on disk (sticky), the lease never taken, nothing written by
/// node A, and every keep after it refused before any write.
pub(crate) fn check_a_fork_in_the_start_window() -> Result<(), String> {
    run(async {
        let mut v = Vol::new(63).await?;
        let what = "a fork in the start's window";
        let before = bucket(&v).await?;
        let h = before.rows.head().ok_or("no head")?;
        let fork = put_commit_on(&v, None, 3).await?;
        let mut keeper = restarted(&mut v)?;
        head_moved_during(&v, h, fork);
        let state = keeper.keep().await.clone();
        v.store.landed_during("the fork inside the take's read")?;
        let on_disk = v.files.mark().ok_or("no refs.mark on disk")?;
        if (on_disk.seq, on_disk.head) != (before.seq, h) {
            return Err(format!(
                "{what}: refs.mark on disk is of seq {}, not the start's {}",
                on_disk.seq, before.seq
            ));
        }
        idle_in_the_window(&v, &state, &on_disk, &format!("{what}: at its no verdict")).await?;
        let state = keeper.keep().await.clone();
        if !matches!(state, LeaseState::None(_)) {
            return Err(format!(
                "{what}: the lease's take after the start's check made again: {state:?}"
            ));
        }
        v.recorded(Rule::Head, &format!("{what}: the start's check made again"))?;
        for n in 0..2 {
            let state = keeper.keep().await.clone();
            if !matches!(state, LeaseState::None(_)) {
                return Err(format!("{what}: keep {n} after the refusal: {state:?}"));
            }
        }
        let now = bucket(&v).await?;
        if (now.seq, now.rows.head()) != (before.seq + 1, Some(fork)) {
            return Err(format!(
                "{what}: the bucket at seq {} after the refusal, not the fork's {}",
                now.seq,
                before.seq + 1
            ));
        }
        v.recorded(Rule::Head, what)
    })
}

/// A replay in the start's window: node A restarts from `refs.mark` at seq
/// N, and its start's check passes N; the refs object is then replaced by
/// an older version, of seq N-1. Where `again` is false, the replay lands
/// inside the lease's take's read, and the take's retry reads it: below
/// the mark and below where the mark stood before the read, refused by
/// rule 1 and recorded at once, as outside the window. Where `again`, a
/// commit made on H lands inside that read first (no verdict in the window,
/// the guard disarmed), and the replay lands before the start's check is
/// made again, which refuses it by rule 1 and records it. Either way the
/// lease is never taken and node A writes nothing.
pub(crate) fn check_a_replay_in_the_start_window(again: bool) -> Result<(), String> {
    run(async move {
        let mut v = Vol::new(if again { 65 } else { 64 }).await?;
        let vol = v.vol;
        let what = if again {
            "a replay in the start's window, before the start's check made again"
        } else {
            "a replay in the start's window, at the take's read"
        };
        let old = v.bytes().await?;
        v.touch(1).await?;
        v.mark.flush().map_err(|e| e.to_string())?;
        let before = bucket(&v).await?;
        let h = before.rows.head().ok_or("no head")?;
        let mut keeper = restarted(&mut v)?;
        if again {
            let c1 = put_commit(&v, h, 1).await?;
            head_moved_during(&v, h, c1);
            let state = keeper.keep().await.clone();
            v.store.landed_during("c1 inside the take's read")?;
            let on_disk = v.files.mark().ok_or("no refs.mark on disk")?;
            idle_in_the_window(&v, &state, &on_disk, &format!("{what}: at the no verdict")).await?;
            v.replay(old.clone()).await?;
        } else {
            let store = v.store.inner.clone();
            let replayed = old.clone();
            let write: During = Box::pin(async move {
                store
                    .put(&refs_key(vol), replayed)
                    .await
                    .map_err(|e| e.to_string())
            });
            v.store.write_during(refs_key(vol), Read::Versioned, write);
        }
        let state = keeper.keep().await.clone();
        if !again {
            v.store.landed_during("the replay inside the take's read")?;
        }
        if !matches!(state, LeaseState::None(_)) {
            return Err(format!("{what}: the lease's take: {state:?}"));
        }
        v.recorded(Rule::Seq, what)?;
        let state = keeper.keep().await.clone();
        if !matches!(state, LeaseState::None(_)) {
            return Err(format!("{what}: a keep after the refusal: {state:?}"));
        }
        if v.bytes().await? != old {
            return Err(format!("{what}: the refs object written over the replay"));
        }
        v.recorded(Rule::Seq, what)
    })
}

/// S′ across a serving daemon's `accept-refs` (the audit after thread
/// 4991587837): node A's publish d1 is admitted on seq N, S′ its rows, and
/// its PUT's connection drops after the body was sent. `accept-refs --yes`
/// then accepts N, the very version d1's PUT was admitted on: S′ is kept,
/// in memory and on disk. d1's PUT committed now lands at N+1, whose rows
/// are S′: the lease's renewal on it is admitted and lands, nothing is
/// recorded, S′ is settled, and a start on the mark reopened passes the
/// bucket's version. First built, the answer wrote the mark from N with no
/// S′, and the renewal on N+1 was refused by rule 4.
pub(crate) fn check_accept_refs_on_a_dropped_publish() -> Result<(), String> {
    run(async {
        let v = Vol::new(60).await?;
        let vol = v.vol;
        let what = "accept-refs on the version a dropped publish was admitted on";
        let ops = v
            .publish_ops("a1", SnapId(ulid::Ulid::from_parts(1_753_000_000_000, 601)))
            .await?;
        let before = bucket(&v).await?;
        let dropped = Dropped::new(&v.store);
        let a1 = ObjectRefStore::sealed(dropped.clone(), Arc::clone(&v.key))
            .with_guard(Arc::clone(&v.mark) as Arc<dyn RefsGuard>);
        match a1.transact(vol, ops).await {
            Err(e) if e.to_string().contains("dispatch failure") => {}
            other => return Err(format!("{what}: a1's connection did not drop: {other:?}")),
        }
        let put = dropped.take()?;
        let pending = v.files.mark().and_then(|f| f.inflight);
        if pending.is_none() {
            return Err(format!("{what}: a1's S′ not on disk"));
        }
        let desk = AcceptOn {
            mark: Arc::clone(&v.mark),
            refs: Arc::new(v.writer()),
            objects: v.store.clone(),
            vol,
            key: Arc::clone(&v.key),
        };
        let c = desk.begin().await.map_err(|e| format!("{what}: {e}"))?;
        if (c.view.seq, c.view.digest) != (before.seq, before.digest) {
            return Err(format!("{what}: the challenge is of seq {}", c.view.seq));
        }
        let answer = Answer {
            challenge: c.challenge,
            seq: c.view.seq,
            digest: c.view.digest,
            mac: v
                .key
                .accept_refs_mac(&vol.0.to_bytes(), &c.challenge, c.view.seq, &c.view.digest)
                .map_err(|e| e.to_string())?,
        };
        desk.answer(answer)
            .await
            .map_err(|e| format!("{what}: the answer: {e}"))?;
        for (on, inflight) in [
            ("in memory", v.mark.file().and_then(|f| f.inflight)),
            ("on disk", v.files.mark().and_then(|f| f.inflight)),
        ] {
            if inflight != pending {
                return Err(format!(
                    "{what}: S′ {on} is not a1's after the accept of seq {}",
                    before.seq
                ));
            }
        }
        land(&v.store.inner, vol, put)
            .await
            .map_err(|e| format!("{what}: a1's PUT under its If-Match: {e}"))?;
        v.renew(&v.guarded(), "test/renewed", 1)
            .await
            .map_err(|e| format!("{what}: the lease's renewal on a1's version: {e}"))?;
        v.nothing_recorded(what)?;
        let now = bucket(&v).await?;
        let settled = v.files.mark().ok_or("no refs.mark on disk")?;
        if settled.inflight.is_some() || settled.rows != rows_digest(&now.rows) {
            return Err(format!("{what}: S′ not settled on disk by the renewal"));
        }
        reopened_passes(&v, what).await
    })
}

/// A gate that reads `refs.mark` on disk at the first DELETE.
struct AtFirstDelete {
    files: MemoryFiles,
    seen: Mutex<Option<Option<u64>>>,
}

impl Gate for AtFirstDelete {
    fn may_delete(&self, _: Phase) -> bool {
        let mut seen = self.seen.lock().expect("the gate");
        if seen.is_none() {
            *seen = Some(self.files.mark().map(|f| f.seq));
        }
        true
    }
}

/// Test 14 at the sweep's check: `refs.mark` on disk at the sweep's first
/// DELETE holds the version the sweep read its roots from (written lazily
/// before, it was behind); the sealed manifests of a live snapshot, never
/// opened, are kept by its row, and a manifest no row names is deleted.
pub(crate) fn check_the_mark_is_written_before_the_first_delete() -> Result<(), String> {
    run(async {
        let mut v = Vol::new(45).await?;
        v.history().await?;
        let live = SnapId(ulid::Ulid::from_parts(1_753_000_000_000, 45));
        v.publish(&v.guarded(), "t", live).await?;
        v.mark.flush().map_err(|e| e.to_string())?;
        v.commit(6, BLOCK as usize, 40).await?;
        v.commit(6, BLOCK as usize, 41).await?;
        let dead = SnapId(ulid::Ulid::from_parts(1_753_000_000_000, 46));
        let orphans = [manifest_key(v.vol, dead), keys::snapshot(v.vol, dead)];
        for key in &orphans {
            v.store
                .inner
                .put(key, Bytes::from_static(b"a manifest no row names"))
                .await
                .map_err(|e| e.to_string())?;
        }
        v.touch(1).await?;
        let version = v
            .writer()
            .version_view(v.vol)
            .await
            .map_err(|e| e.to_string())?
            .ok_or("no refs object")?;
        let on_disk = v.files.mark().map(|f| f.seq);
        if on_disk == Some(version.seq) {
            return Err(format!(
                "the mark on disk is at seq {} already: the check shows nothing",
                version.seq
            ));
        }
        let gate = AtFirstDelete {
            files: v.files.clone(),
            seen: Mutex::new(None),
        };
        let report = v.sweep_gated(&gate).await?;
        swept(&report, "the sweep")?;
        let seen = gate.seen.lock().expect("the gate").unwrap_or(None);
        if seen != Some(version.seq) {
            return Err(format!(
                "the mark on disk at the first DELETE: seq {seen:?}, not {}",
                version.seq
            ));
        }
        for key in [manifest_key(v.vol, live), keys::snapshot(v.vol, live)] {
            if !v
                .store
                .inner
                .exists(&key)
                .await
                .map_err(|e| e.to_string())?
            {
                return Err(format!("the live snapshot's {key} deleted"));
            }
        }
        for key in &orphans {
            if v.store.inner.exists(key).await.map_err(|e| e.to_string())? {
                return Err(format!("{key}, which no row names, kept"));
            }
        }
        Ok(())
    })
}

#[test]
fn a_sweep_checks_the_version_it_reads_its_roots_from() {
    check_a_sweep_checks_its_version().expect("test 17 (a), (b), (d) at the sweep");
}

#[test]
fn no_verdict_at_the_sweep_records_nothing() {
    check_no_verdict_at_the_sweep_records_nothing().expect("test 17 (i) at the sweep");
}

#[test]
fn pins_and_their_rows_are_not_refused_at_the_sweep() {
    check_pins_are_not_the_rows_at_the_sweep().expect("test 17 (j) at the sweep");
}

#[test]
fn a_renewal_during_the_sweeps_read_is_no_verdict() {
    check_a_renewal_during_the_sweeps_read().expect("B1 at the sweep");
}

#[test]
fn a_renewal_during_a_commits_read_is_made_again() {
    check_a_renewal_during_a_commits_read().expect("B1 on the write path");
}

#[test]
fn a_late_reply_keeps_the_newer_mark() {
    check_a_late_reply_keeps_the_newer_mark().expect("B1's late reply");
}

#[test]
fn a_reply_already_read_keeps_s_prime() {
    check_a_reply_already_read_keeps_s_prime().expect("B1's late reply, its version already read");
}

#[test]
fn a_write_on_the_marks_version_keeps_s_prime() {
    check_a_write_on_the_marks_version_keeps_s_prime()
        .expect("B1's S′, a write made on the version the mark holds");
}

#[test]
fn a_failed_mark_write_then_the_same_publish() {
    check_a_failed_mark_write_then_the_same_publish()
        .expect("B1's S′ not saved, the same publish made again");
}

#[test]
fn a_late_publish_after_the_next_rows_write() {
    check_a_late_publish_after_the_next_rows_write().expect("N1, a late publish");
}

#[test]
fn a_dropped_publish_that_lands_late_then_another() {
    check_a_dropped_publish_then_another(true)
        .expect("N1 through the renewal, the dropped PUT landed late");
}

#[test]
fn a_dropped_publish_that_never_lands_then_another() {
    check_a_dropped_publish_then_another(false)
        .expect("N1 through the renewal, the dropped PUT never landed");
}

#[test]
fn a_restart_on_a_dropped_publish_that_lands_at_the_take() {
    check_a_restart_on_a_dropped_publish(true)
        .expect("S′ across a restart, the dropped PUT landed between the take's read and PUT");
}

#[test]
fn a_restart_on_a_dropped_publish_that_never_lands() {
    check_a_restart_on_a_dropped_publish(false)
        .expect("S′ across a restart, the dropped PUT never landed");
}

#[test]
fn a_restart_on_a_dropped_commit_that_lands_at_the_take() {
    check_a_restart_on_a_dropped_commit(true)
        .expect("H′ across a restart, the dropped PUT landed between the take's read and PUT");
}

#[test]
fn a_restart_on_a_dropped_commit_that_never_lands() {
    check_a_restart_on_a_dropped_commit(false)
        .expect("H′ across a restart, the dropped PUT never landed");
}

#[test]
fn a_fork_in_the_start_window_is_refused_by_the_walk() {
    check_a_fork_in_the_start_window().expect("a fork in the start's window");
}

#[test]
fn a_failed_walk_in_the_start_window_is_made_again() {
    check_a_failed_walk_in_the_start_window()
        .expect("a failed walk in the start's window, through the chain");
}

#[test]
fn a_replay_at_the_take_in_the_start_window_is_refused() {
    check_a_replay_in_the_start_window(false).expect("a replay at the take's read");
}

#[test]
fn a_replay_before_the_start_made_again_is_refused() {
    check_a_replay_in_the_start_window(true).expect("a replay before the start's check made again");
}

#[test]
fn accept_refs_on_a_dropped_publish_keeps_s_prime() {
    check_accept_refs_on_a_dropped_publish().expect("S′ across a serving daemon's accept-refs");
}

#[test]
fn the_mark_is_written_before_the_sweeps_first_delete() {
    check_the_mark_is_written_before_the_first_delete().expect("test 14 at the check");
}
