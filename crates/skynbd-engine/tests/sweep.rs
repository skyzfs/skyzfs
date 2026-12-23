//! The sweep of M4.4 (`docs/skyzfs-m4-gc-design.md`), in process: the
//! engine's half of the design note's tests 1, 4, 6, 7 and 9. Each
//! scenario is a function that says whether the sweep did what the note
//! asks; the tests run each with no defect, and
//! `the_tests_notice_each_defect_of_the_sweep` runs each with the defect
//! planted that it must catch.
//!
//! M4.5g adds the engine's half of the encryption note's test 14: the same
//! world encrypted (a sealed superblock, sealed refs and segments, a
//! sealed clone base), swept to exactly its closure and killed in each
//! phase; a node substituted, a refs object and a clone base tampered
//! with, each giving the sweep up with nothing deleted and the kind
//! named; the dead slices in plaintext. Their plants (P18, P19 and
//! P-G2) are caught with the failure each pins
//! (`the_tests_notice_each_defect_of_an_encrypted_sweep`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use skynbd_engine::sweep::{
    fsck_exact, sweep_volume, ClonePin, Gate, Open, Phase, Plants, RootPolicy, RootSet, Stage,
    SweepEnd, SweepParams, SweepReport,
};
use skynbd_engine::{keys, AuthFailed, Encryption, Engine, EngineConfig, EngineError};
use skynbd_format::{CloneBase, Codec, Commit, CommitKind, NewSuperblock, Node, Superblock};
use skynbd_refs::{refs_key, ObjectRefStore, RefOp, RefStore, Rows};
use skynbd_store::{FaultOp, FaultStore, Listed, MemoryStore, ObjectStore, Precondition};
use skynbd_types::{CommitHash, VolumeId};
use skyzfs_crypt::{
    make_passphrase_slot, CryptError, FrameSize, Kdf, KeyId, LineageKey, Passphrase, Slot,
    SlotParams, SlotPosition, Suite, VolumeKey, KDF_OUT_LEN, SALT_LEN, SLOT_POSITIONS,
};

const KIB: u64 = 1024;

fn cfg() -> EngineConfig {
    EngineConfig {
        segment_max_bytes: 4 * KIB,
        shard_bytes: 64 * KIB,
        epoch: 0,
        ..EngineConfig::default()
    }
}

fn pattern(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| seed.wrapping_mul(31).wrapping_add(i as u8))
        .collect()
}

/// A memory store with a clock of the test's own: each PUT is stamped
/// with the next tick, so that "older than the reference" is exact; and
/// DELETEs that can be slowed or held for ever.
#[derive(Clone, Default)]
struct Clocked {
    inner: MemoryStore,
    now: Arc<AtomicU64>,
    mtimes: Arc<Mutex<HashMap<String, u64>>>,
    /// Each DELETE takes this long.
    delay: Arc<Mutex<Option<Duration>>>,
    /// A DELETE of a key containing this never answers.
    hang: Arc<Mutex<Option<String>>>,
}

impl Clocked {
    fn stamp(&self, key: &str) {
        let t = self.now.fetch_add(1, Ordering::SeqCst) + 1;
        self.mtimes
            .lock()
            .expect("lock")
            .insert(key.to_string(), 1_000_000 + t);
    }

    fn mtime(&self, key: &str) -> Option<u64> {
        self.mtimes.lock().expect("lock").get(key).copied()
    }
}

#[async_trait::async_trait]
impl ObjectStore for Clocked {
    async fn put(&self, key: &str, data: Bytes) -> skynbd_store::Result<()> {
        self.inner.put(key, data).await?;
        self.stamp(key);
        Ok(())
    }
    async fn get(
        &self,
        key: &str,
        range: Option<std::ops::Range<u64>>,
    ) -> skynbd_store::Result<Bytes> {
        self.inner.get(key, range).await
    }
    async fn exists(&self, key: &str) -> skynbd_store::Result<bool> {
        self.inner.exists(key).await
    }
    async fn list(&self, prefix: &str) -> skynbd_store::Result<Vec<String>> {
        self.inner.list(prefix).await
    }
    async fn delete(&self, key: &str) -> skynbd_store::Result<()> {
        let hang = self.hang.lock().expect("lock").clone();
        if hang.is_some_and(|h| key.contains(&h)) {
            std::future::pending::<()>().await;
        }
        let delay = *self.delay.lock().expect("lock");
        if let Some(d) = delay {
            tokio::time::sleep(d).await;
        }
        self.inner.delete(key).await
    }
    async fn list_with_mtime(
        &self,
        prefix: &str,
    ) -> skynbd_store::Result<Vec<(String, Option<u64>)>> {
        Ok(self
            .list_sized(prefix)
            .await?
            .into_iter()
            .map(|l| (l.key, l.mtime))
            .collect())
    }
    async fn list_sized(&self, prefix: &str) -> skynbd_store::Result<Vec<Listed>> {
        Ok(self
            .inner
            .list_sized(prefix)
            .await?
            .into_iter()
            .map(|l| Listed {
                mtime: self.mtime(&l.key),
                ..l
            })
            .collect())
    }
    async fn get_versioned(&self, key: &str) -> skynbd_store::Result<(Bytes, String)> {
        self.inner.get_versioned(key).await
    }
    async fn put_if(
        &self,
        key: &str,
        data: Bytes,
        pre: Precondition,
    ) -> skynbd_store::Result<String> {
        let v = self.inner.put_if(key, data, pre).await?;
        self.stamp(key);
        Ok(v)
    }
}

type Store = FaultStore<Clocked>;
type Refs = Arc<ObjectRefStore<Store>>;

/// The margin past a reader row's expiry before the test's policy ignores
/// it, ms of the store's clock.
const READER_MARGIN_MS: u64 = 15_000;

/// A reader row `reader/<n>`: the commit it holds, then its expiry in ms
/// of the store's clock (little endian).
fn reader_row(commit: &CommitHash, expires_ms: u64) -> Vec<u8> {
    let mut row = commit.to_vec();
    row.extend_from_slice(&expires_ms.to_le_bytes());
    row
}

/// The test's root policy: every ref, head with its parent; meta rows
/// `root/<n>` (a commit), `keep/<n>` (a key), `reader/<n>` (a commit
/// until its expiry and [`READER_MARGIN_MS`] are past at the reference);
/// rowless pins of clones as clone pins, and any other rowless pin
/// refuses.
#[derive(Default)]
struct Policy {
    in_process: Vec<CommitHash>,
}

impl RootPolicy for Policy {
    fn roots(&self, _vol: VolumeId, rows: &Rows, reference_ms: u64) -> RootSet {
        let mut set = RootSet::default();
        let names: Vec<&str> = rows.refs.iter().map(|(n, _)| n.as_str()).collect();
        for (name, value) in &rows.refs {
            if name == "head" {
                set.with_parent.push(value.commit);
            } else {
                set.commits.push(value.commit);
            }
        }
        for (key, value) in &rows.meta {
            if key.starts_with("root/") {
                let mut c = [0u8; 32];
                c.copy_from_slice(&value[..32]);
                set.commits.push(c);
            }
            if key.starts_with("keep/") {
                set.keys.push(String::from_utf8_lossy(value).into_owned());
            }
            if key.starts_with("reader/") {
                let mut c = [0u8; 32];
                c.copy_from_slice(&value[..32]);
                let mut expiry = [0u8; 8];
                expiry.copy_from_slice(&value[32..40]);
                let expires_ms = u64::from_le_bytes(expiry);
                if expires_ms.saturating_add(READER_MARGIN_MS) >= reference_ms {
                    set.commits.push(c);
                }
            }
        }
        for (r, holder) in &rows.pins {
            if names.contains(&r.as_str()) {
                continue;
            }
            match holder.strip_prefix("clone:") {
                Some(id) => set.clone_pins.push(ClonePin {
                    pin: format!("{r} by {holder}"),
                    clone: VolumeId(id.parse().expect("a ulid")),
                }),
                None => set.refused = Some(format!("{r} by {holder}")),
            }
        }
        set.commits.extend(self.in_process.iter().copied());
        set
    }
}

/// The size of a world's volume.
const WORLD_BYTES: u64 = 256 * KIB;

/// A stand-in KDF for the encrypted world's superblock slot (BLAKE3 of the
/// passphrase and the salt): made here, never opened.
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

/// The key of an encrypted world: its own lineage, 64 KiB frames.
fn key_of(vol: VolumeId) -> Arc<LineageKey> {
    Arc::new(LineageKey::new(
        VolumeKey::from_bytes(&core::array::from_fn(|i| 9 + i as u8)),
        vol.0.to_bytes(),
        KeyId(1),
        Suite::One,
        FrameSize::K64,
    ))
}

/// `vol`'s SSUP v3 under `key`, as `skyzfsd create` makes it.
fn sealed_sb(key: &LineageKey, vol: VolumeId) -> Vec<u8> {
    let slot: Slot = make_passphrase_slot(
        &Stand,
        &Passphrase::new(b"the world's passphrase".to_vec()),
        key,
        SlotPosition::new(0).expect("a position"),
        SlotParams::DEFAULT,
    )
    .expect("a slot");
    let mut slots: [Option<Slot>; SLOT_POSITIONS] = Default::default();
    slots[0] = Some(slot);
    NewSuperblock {
        plain: Superblock {
            vol_id: vol,
            size: WORLD_BYTES,
            format_major: 1,
            created_at_ms: 1_753_000_000_000,
            shard_bytes: cfg().shard_bytes,
        },
        generation: 1,
        slots,
    }
    .encode(key, vol)
    .expect("an SSUP v3")
}

struct World {
    clocked: Clocked,
    store: Store,
    refs: Refs,
    vol: VolumeId,
    /// Plain, or the world's key (M4.5g).
    enc: Encryption,
    eng: Engine<Store, Refs>,
    /// Head's commits, oldest first.
    commits: Vec<CommitHash>,
}

impl World {
    async fn new() -> Self {
        let clocked = Clocked::default();
        let store = FaultStore::new(clocked.clone());
        let refs = Arc::new(ObjectRefStore::new(store.clone()));
        let vol = VolumeId(ulid::Ulid::new());
        let eng = Engine::create_volume(store.clone(), refs.clone(), vol, WORLD_BYTES, cfg())
            .await
            .expect("create");
        let first = eng.head_commit_hash();
        Self {
            clocked,
            store,
            refs,
            vol,
            enc: Encryption::Plain,
            eng,
            commits: vec![first],
        }
    }

    /// The world encrypted (M4.5g): its superblock reserved and sealed,
    /// its refs and segments sealed under its key.
    async fn sealed() -> Self {
        let clocked = Clocked::default();
        let store = FaultStore::new(clocked.clone());
        let vol = VolumeId(ulid::Ulid::new());
        let key = key_of(vol);
        let sb = sealed_sb(&key, vol);
        store
            .put(&keys::superblock(vol, 0), sb.clone().into())
            .await
            .expect("sb/0");
        let refs = Arc::new(ObjectRefStore::sealed(store.clone(), Arc::clone(&key)));
        let enc = Encryption::Sealed(key);
        let eng = Engine::create_reserved(
            store.clone(),
            refs.clone(),
            vol,
            &sb,
            EngineConfig {
                encryption: enc.clone(),
                ..cfg()
            },
        )
        .await
        .expect("the encrypted create");
        let first = eng.head_commit_hash();
        Self {
            clocked,
            store,
            refs,
            vol,
            enc,
            eng,
            commits: vec![first],
        }
    }

    /// A plain world, or an encrypted one.
    async fn of(sealed: bool) -> Self {
        if sealed {
            Self::sealed().await
        } else {
            Self::new().await
        }
    }

    fn cfg(&self) -> EngineConfig {
        EngineConfig {
            encryption: self.enc.clone(),
            ..cfg()
        }
    }

    /// The world's key, where it is encrypted.
    fn key(&self) -> Option<&Arc<LineageKey>> {
        match &self.enc {
            Encryption::Sealed(key) => Some(key),
            Encryption::Plain => None,
        }
    }

    /// `clone`'s base, of this volume at `commit`: sealed for `clone` on
    /// an encrypted world.
    fn base_bytes(&self, clone: VolumeId, commit: CommitHash) -> Result<Vec<u8>, String> {
        let base = CloneBase {
            base_vol: self.vol,
            base_commit: commit,
            created_at_ms: 1,
        };
        match self.key() {
            Some(key) => base.seal(key, clone),
            None => base.encode(),
        }
        .map_err(|e| e.to_string())
    }

    /// Every key under the volume's prefix, sorted.
    async fn keys(&self) -> Vec<String> {
        let mut keys = self.clocked.inner.list(&self.prefix()).await.expect("list");
        keys.sort();
        keys
    }

    /// Commit `len` bytes of `seed` at `off`.
    async fn commit(&mut self, off: u64, len: usize, seed: u8) -> CommitHash {
        self.eng.write(off, &pattern(len, seed)).expect("write");
        let c = self.eng.commit(CommitKind::Flush).await.expect("commit");
        self.commits.push(c);
        c
    }

    /// Five commits overwriting the same 8 KiB: history to prune.
    async fn history(&mut self) {
        for seed in 1..=5 {
            self.commit(0, 8 * KIB as usize, seed).await;
        }
    }

    async fn meta(&self, key: &str, value: Vec<u8>) {
        self.refs
            .transact(
                self.vol,
                vec![RefOp::MetaPut {
                    key: key.into(),
                    value,
                }],
            )
            .await
            .expect("meta");
    }

    async fn set_ref(&self, name: &str, commit: CommitHash) {
        let current = self.refs.get(self.vol, name).await.expect("get");
        self.refs
            .transact(
                self.vol,
                vec![RefOp::CasRef {
                    name: name.into(),
                    expected: current,
                    new_commit: Some(commit),
                }],
            )
            .await
            .expect("ref");
    }

    fn prefix(&self) -> String {
        keys::volume_prefix(self.vol)
    }

    fn commit_key(&self, c: &CommitHash) -> String {
        keys::commit(self.vol, c)
    }

    async fn has(&self, key: &str) -> bool {
        self.clocked.inner.exists(key).await.expect("exists")
    }

    async fn sweep(&self, policy: &Policy, params: &SweepParams) -> SweepReport {
        self.sweep_gated(policy, params, &Open).await
    }

    async fn sweep_gated(
        &self,
        policy: &Policy,
        params: &SweepParams,
        gate: &dyn Gate,
    ) -> SweepReport {
        sweep_volume(
            &self.store,
            &self.refs,
            self.vol,
            &self.enc,
            policy,
            params,
            gate,
        )
        .await
        .expect("sweep")
    }

    async fn exact(&self, policy: &Policy) -> skynbd_engine::sweep::ExactReport {
        fsck_exact(&self.store, &self.refs, self.vol, &self.enc, policy)
            .await
            .expect("fsck")
    }

    /// Every block of head reads as written.
    async fn reads(&mut self, seed: u8) -> Result<(), String> {
        let eng = Engine::open(self.store.clone(), self.refs.clone(), self.vol, self.cfg())
            .await
            .map_err(|e| e.to_string())?;
        let got = eng.read(0, 8 * KIB).await.map_err(|e| e.to_string())?;
        if got != pattern(8 * KIB as usize, seed) {
            return Err("head reads other bytes".into());
        }
        Ok(())
    }
}

fn params(plants: u32) -> SweepParams {
    SweepParams {
        age_margin_ms: 0,
        plants: Plants(plants),
        ..SweepParams::default()
    }
}

fn check(ok: bool, why: impl Into<String>) -> Result<(), String> {
    if ok {
        Ok(())
    } else {
        Err(why.into())
    }
}

// ------------------------------------------------------------ scenarios

/// History is pruned to the roots: head and head's parent stay, with a
/// snapshot's commit and a commit a row roots; the older commits go, and
/// after the sweep the store holds exactly the roots' closures (test 7,
/// in part; Q1). Head's parent stays also where head's commit is rooted
/// another way first: a snapshot at head, or head in the uploader's known
/// window (B1 of the review of #313). Catches: head's parent not rooted.
async fn pruned_to_the_roots(plants: u32) -> Result<(), String> {
    pruned_to_the_roots_of(plants, false).await
}

/// [`pruned_to_the_roots`] on a plain or an encrypted world.
async fn pruned_to_the_roots_of(plants: u32, sealed: bool) -> Result<(), String> {
    // (snapshot's commit, head in process, commits kept)
    for (snap, in_process, kept) in [
        (1usize, false, [false, true, true, false, true, true]),
        (5, false, [false, false, true, false, true, true]),
        (1, true, [false, true, true, false, true, true]),
    ] {
        let mut w = World::of(sealed).await;
        w.history().await;
        let c = w.commits.clone();
        w.set_ref("snap/a", c[snap]).await;
        w.meta("root/x", c[2].to_vec()).await;
        let policy = Policy {
            in_process: if in_process { vec![c[5]] } else { Vec::new() },
        };
        let case = format!("snap/a at {snap}, head in process {in_process}");
        let report = w.sweep(&policy, &params(plants)).await;
        check(
            report.ended == Some(SweepEnd::Done),
            format!("{case}: {:?}", report.ended),
        )?;
        for (i, keep) in kept.iter().enumerate() {
            check(
                w.has(&w.commit_key(&c[i])).await == *keep,
                format!("{case}: commit {i} kept: {}", !keep),
            )?;
        }
        let exact = w.exact(&policy).await;
        check(exact.exact(), format!("{case}: {exact:?}"))?;
        w.reads(5).await?;
    }
    Ok(())
}

/// A sweep killed at the Nth DELETE of each phase leaves every commit
/// with its whole closure (`fsck_exact`'s `missing` empty at once), and
/// the next sweep leaves the store exact (test 6, B2). Catches: the
/// bottom-up order; a phase begun before the last drained.
async fn killed_in_each_phase(plants: u32) -> Result<(), String> {
    killed_in_each_phase_of(plants, false).await
}

/// [`killed_in_each_phase`] on a plain or an encrypted world.
async fn killed_in_each_phase_of(plants: u32, sealed: bool) -> Result<(), String> {
    for (phase, n) in [
        (Phase::Manifests, 1),
        (Phase::Commits, 1),
        (Phase::Commits, 2),
        (Phase::Nodes, 1),
        (Phase::Nodes, 4),
        (Phase::Segments, 1),
        (Phase::Segments, 3),
    ] {
        let mut w = World::of(sealed).await;
        w.history().await;
        w.commit(8 * KIB, 4 * KIB as usize, 9).await;
        // Garbage manifests: a failed publish's.
        for i in 0..3 {
            let key = format!("{}snap/{i:026}", w.prefix());
            w.store
                .put(&key, Bytes::from_static(b"m"))
                .await
                .map_err(|e| e.to_string())?;
            let key = format!("{}skyzfs/manifest/{i:026}", w.prefix());
            w.store
                .put(&key, Bytes::from_static(b"z"))
                .await
                .map_err(|e| e.to_string())?;
        }
        w.meta("touch", vec![1]).await;
        let substr = match phase {
            Phase::Manifests => "/snap/",
            Phase::Commits => "/commit/",
            Phase::Nodes => "/node/",
            Phase::Segments => "/seg/",
        };
        // The kill: the Nth DELETE of the phase lands, and none after.
        w.store.arm_after(FaultOp::Delete, substr, n - 1).await;
        let policy = Policy::default();
        let killed = w.sweep(&policy, &params(plants)).await;
        w.store.disarm().await;
        let after = w.exact(&policy).await;
        check(
            after.missing.is_empty(),
            format!(
                "killed at {phase:?} {n}: a commit left misses {:?}",
                after.missing
            ),
        )?;
        check(
            !matches!(killed.ended, Some(SweepEnd::Done)),
            format!("killed at {phase:?} {n}: the sweep says done"),
        )?;
        let again = w.sweep(&policy, &params(plants)).await;
        check(
            again.ended == Some(SweepEnd::Done),
            format!("{:?}", again.ended),
        )?;
        let exact = w.exact(&policy).await;
        check(exact.exact(), format!("after the next sweep: {exact:?}"))?;
        w.reads(5).await.ok();
    }
    Ok(())
}

/// The stop's limit is reached inside a phase on a store whose DELETEs
/// are slow: the DELETEs not sent are given up, the sweep ends there,
/// and the next marks anew and finishes (test 6, N1). Catches: the
/// limit applied to the mark only.
async fn limit_reached_in_a_phase(plants: u32) -> Result<(), String> {
    let w = World::new().await;
    for i in 0..60 {
        let key = format!("{}seg/{:026}", w.prefix(), i);
        w.store
            .put(&key, Bytes::from_static(b"s"))
            .await
            .map_err(|e| e.to_string())?;
    }
    w.meta("touch", vec![1]).await;
    *w.clocked.delay.lock().expect("lock") = Some(Duration::from_secs(1));
    let p = SweepParams {
        limit: Duration::from_secs(10),
        concurrency: 4,
        ..params(plants)
    };
    let policy = Policy::default();
    let began = tokio::time::Instant::now();
    let first = w.sweep(&policy, &p).await;
    let took = began.elapsed();
    let segs = first.phase(Phase::Segments);
    check(
        took <= Duration::from_secs(11),
        format!("the stop took {took:?}, past its limit"),
    )?;
    check(segs.given_up > 0 && segs.deleted > 0, format!("{segs:?}"))?;
    check(
        matches!(
            first.ended,
            Some(SweepEnd::GaveUp {
                at: Stage::Phase(Phase::Segments),
                ..
            })
        ),
        format!("{:?}", first.ended),
    )?;
    *w.clocked.delay.lock().expect("lock") = None;
    let second = w.sweep(&policy, &p).await;
    check(
        second.ended == Some(SweepEnd::Done),
        format!("{:?}", second.ended),
    )?;
    check(
        segs.deleted + second.phase(Phase::Segments).deleted == 60,
        "the second sweep collects what the first left",
    )
}

/// A DELETE that the store never answers is given up after its own
/// limit, and the sweep ends with nothing of the next phase sent (test
/// 4). Catches: a DELETE with no time limit (the test's own timeout).
async fn a_delete_never_answered(plants: u32) -> Result<(), String> {
    let mut w = World::new().await;
    w.history().await;
    w.meta("touch", vec![1]).await;
    let dead = w.commit_key(&w.commits[1]);
    *w.clocked.hang.lock().expect("lock") = Some(dead.clone());
    let p = SweepParams {
        delete_limit: Duration::from_secs(5),
        ..params(plants)
    };
    let policy = Policy::default();
    let report = tokio::time::timeout(Duration::from_secs(30), w.sweep(&policy, &p))
        .await
        .map_err(|_| "the sweep waited for a DELETE with no answer".to_string())?;
    check(
        report.phase(Phase::Commits).given_up == 1,
        format!("{report:?}"),
    )?;
    check(
        report.phase(Phase::Nodes).deleted == 0,
        "a node deleted after a commit given up",
    )?;
    *w.clocked.hang.lock().expect("lock") = None;
    check(
        w.exact(&policy).await.missing.is_empty(),
        "a commit misses its closure",
    )
}

/// Garbage younger than the reference less the margin is kept: written
/// by a new holder after our reference, or listed with no time (test 4).
/// Catches: no age rule; the reference from the node's clock when that
/// clock runs ahead; the reference from a key that only begins with
/// `refs`.
async fn young_garbage_kept(plants: u32) -> Result<(), String> {
    let mut w = World::new().await;
    w.history().await;
    w.meta("touch", vec![1]).await;
    // A new holder's segment and node, PUT after the refs object.
    let seg = format!("{}seg/{:026}", w.prefix(), 77);
    w.store
        .put(&seg, Bytes::from_static(b"new"))
        .await
        .map_err(|e| e.to_string())?;
    let node = format!("{}node/{}", w.prefix(), "cd".repeat(32));
    w.store
        .put(&node, Bytes::from_static(b"new"))
        .await
        .map_err(|e| e.to_string())?;
    // A key that begins with the refs key, written later still.
    let later = format!("{}.later", refs_key(w.vol));
    w.store
        .put(&later, Bytes::from_static(b"x"))
        .await
        .map_err(|e| e.to_string())?;
    let p = SweepParams {
        node_clock: Arc::new(|| u64::MAX / 2),
        ..params(plants)
    };
    let report = w.sweep(&Policy::default(), &p).await;
    check(
        report.ended == Some(SweepEnd::Done),
        format!("{:?}", report.ended),
    )?;
    check(w.has(&seg).await, "a young segment deleted")?;
    check(w.has(&node).await, "a young node deleted")?;
    check(
        !w.has(&w.commit_key(&w.commits[1])).await,
        "old garbage kept",
    )
}

/// A young commit is a root: a commit a new holder made, not named by
/// any ref yet, keeps the old nodes and segments it shares with a dead
/// commit (test 4). Catches: young commits not rooted.
async fn young_commit_rooted(plants: u32) -> Result<(), String> {
    let mut w = World::new().await;
    w.history().await;
    let old = w.commits[1];
    w.meta("touch", vec![1]).await;
    let bytes = w
        .store
        .get(&w.commit_key(&old), None)
        .await
        .map_err(|e| e.to_string())?;
    let mut young = Commit::decode(&bytes).map_err(|e| e.to_string())?;
    young.created_at_ms += 1;
    let hash = young.content_hash().map_err(|e| e.to_string())?;
    w.store
        .put(
            &w.commit_key(&hash),
            young.encode().map_err(|e| e.to_string())?.into(),
        )
        .await
        .map_err(|e| e.to_string())?;
    let report = w.sweep(&Policy::default(), &params(plants)).await;
    check(
        report.ended == Some(SweepEnd::Done),
        format!("{:?}", report.ended),
    )?;
    check(!w.has(&w.commit_key(&old)).await, "the dead commit kept")?;
    let exact = w.exact(&Policy::default()).await;
    check(
        exact.missing.is_empty(),
        format!("the young commit lost {:?}", exact.missing),
    )
}

/// A young commit whose closure cannot be walked gives the sweep up with
/// nothing deleted (test 4). Catches: such a commit skipped.
async fn young_commit_unwalkable(plants: u32) -> Result<(), String> {
    let mut w = World::new().await;
    w.history().await;
    w.meta("touch", vec![1]).await;
    let bytes = w
        .store
        .get(&w.commit_key(&w.commits[1]), None)
        .await
        .map_err(|e| e.to_string())?;
    let mut young = Commit::decode(&bytes).map_err(|e| e.to_string())?;
    young.shard_index = [0xee; 32];
    let hash = young.content_hash().map_err(|e| e.to_string())?;
    w.store
        .put(
            &w.commit_key(&hash),
            young.encode().map_err(|e| e.to_string())?.into(),
        )
        .await
        .map_err(|e| e.to_string())?;
    let report = w.sweep(&Policy::default(), &params(plants)).await;
    check(
        matches!(
            report.ended,
            Some(SweepEnd::GaveUp {
                at: Stage::Mark,
                ..
            })
        ),
        format!("{:?}", report.ended),
    )?;
    check(
        report.deleted() == 0,
        "deleted while a young commit could not be walked",
    )
}

/// An engine holding segments PUT and not committed refuses to sweep
/// (test 4). Catches: `DirtyGc` removed (the commit that follows names
/// segments the sweep deleted).
async fn a_dirty_engine_refuses(plants: u32) -> Result<(), String> {
    let mut w = World::new().await;
    w.history().await;
    w.eng
        .write(16 * KIB, &pattern(12 * KIB as usize, 40))
        .map_err(|e| e.to_string())?;
    w.eng.put_sealed().await.map_err(|e| e.to_string())?;
    w.meta("touch", vec![1]).await;
    match w
        .eng
        .sweep(&Policy::default(), &params(plants), &Open)
        .await
    {
        Err(EngineError::DirtyGc) => Ok(()),
        Err(e) => Err(e.to_string()),
        Ok(_) => {
            w.eng
                .commit(CommitKind::Flush)
                .await
                .map_err(|e| e.to_string())?;
            let exact = w.exact(&Policy::default()).await;
            check(exact.missing.is_empty(), format!("{:?}", exact.missing))?;
            Err("a dirty engine swept".into())
        }
    }
}

/// Rows not read as one version refuse the sweep (test 1: the roots
/// read in two versions with a pin landing between). Catches: such rows
/// accepted.
async fn rows_in_pieces_refused(plants: u32) -> Result<(), String> {
    /// A refs store whose rows are read piece by piece: the default.
    struct Pieces(Refs);
    #[async_trait::async_trait]
    impl RefStore for Pieces {
        fn expectation(&self) -> skynbd_refs::RefExpectation {
            self.0.expectation()
        }

        async fn get(
            &self,
            v: VolumeId,
            n: &str,
        ) -> skynbd_refs::Result<Option<skynbd_refs::RefValue>> {
            self.0.get(v, n).await
        }
        async fn compare_and_swap(
            &self,
            v: VolumeId,
            n: &str,
            e: Option<skynbd_refs::RefValue>,
            c: Option<CommitHash>,
        ) -> skynbd_refs::Result<skynbd_refs::CasOutcome> {
            self.0.compare_and_swap(v, n, e, c).await
        }
        async fn list(
            &self,
            v: VolumeId,
        ) -> skynbd_refs::Result<Vec<(String, skynbd_refs::RefValue)>> {
            self.0.list(v).await
        }
        fn watch(&self) -> tokio::sync::broadcast::Receiver<skynbd_refs::RefEvent> {
            self.0.watch()
        }
        async fn transact(
            &self,
            v: VolumeId,
            o: Vec<RefOp>,
        ) -> skynbd_refs::Result<skynbd_refs::TxnOutcome> {
            self.0.transact(v, o).await
        }
        async fn transact_as(
            &self,
            v: VolumeId,
            o: Vec<RefOp>,
            h: &str,
            e: u64,
        ) -> skynbd_refs::Result<skynbd_refs::TxnOutcome> {
            self.0.transact_as(v, o, h, e).await
        }
        async fn pins(&self, v: VolumeId, n: &str) -> skynbd_refs::Result<Vec<String>> {
            self.0.pins(v, n).await
        }
        async fn meta_get(&self, v: VolumeId, k: &str) -> skynbd_refs::Result<Option<Vec<u8>>> {
            self.0.meta_get(v, k).await
        }
        async fn meta_list(
            &self,
            v: VolumeId,
            p: &str,
        ) -> skynbd_refs::Result<Vec<(String, Vec<u8>)>> {
            self.0.meta_list(v, p).await
        }
        async fn lease_acquire(
            &self,
            v: VolumeId,
            h: &str,
            t: u64,
        ) -> skynbd_refs::Result<skynbd_refs::LeaseOutcome> {
            self.0.lease_acquire(v, h, t).await
        }
        async fn lease_renew(
            &self,
            v: VolumeId,
            h: &str,
            e: u64,
            t: u64,
        ) -> skynbd_refs::Result<skynbd_refs::RenewOutcome> {
            self.0.lease_renew(v, h, e, t).await
        }
        async fn lease_release(&self, v: VolumeId, h: &str) -> skynbd_refs::Result<()> {
            self.0.lease_release(v, h).await
        }
        async fn lease_get(&self, v: VolumeId) -> skynbd_refs::Result<Option<skynbd_refs::Lease>> {
            self.0.lease_get(v).await
        }
    }
    let mut w = World::new().await;
    w.history().await;
    w.meta("touch", vec![1]).await;
    let report = sweep_volume(
        &w.store,
        &Pieces(w.refs.clone()),
        w.vol,
        &skynbd_engine::Encryption::Plain,
        &Policy::default(),
        &params(plants),
        &Open,
    )
    .await
    .map_err(|e| e.to_string())?;
    check(
        matches!(report.ended, Some(SweepEnd::Refused(_))),
        format!("{:?}", report.ended),
    )?;
    check(report.deleted() == 0, "deleted from rows read in pieces")
}

/// A pin with no row whose ref is gone, held by a clone: the commit the
/// clone's `base` names is a root; with no `base` object the sweep is
/// refused (test 1, L3). Catches: a rowless pin ignored.
async fn a_rowless_clone_pin(plants: u32) -> Result<(), String> {
    let mut w = World::new().await;
    w.history().await;
    let held = w.commits[1];
    let clone = VolumeId(ulid::Ulid::new());
    w.refs
        .transact(
            w.vol,
            vec![RefOp::Pin {
                name: "snap/gone".into(),
                holder: format!("clone:{}", clone.0),
            }],
        )
        .await
        .map_err(|e| e.to_string())?;
    // No base object: refused.
    let refused = w.sweep(&Policy::default(), &params(plants)).await;
    if plants & Plants::ROWLESS_IGNORED == 0 {
        check(
            matches!(refused.ended, Some(SweepEnd::Refused(_))),
            format!("{:?}", refused.ended),
        )?;
    }
    check(
        w.has(&w.commit_key(&held)).await,
        "the pinned commit deleted on a guess",
    )?;
    let base = CloneBase {
        base_vol: w.vol,
        base_commit: held,
        created_at_ms: 1,
    };
    w.store
        .put(
            &keys::clone_base(clone),
            base.encode().map_err(|e| e.to_string())?.into(),
        )
        .await
        .map_err(|e| e.to_string())?;
    w.meta("touch", vec![2]).await;
    let report = w.sweep(&Policy::default(), &params(plants)).await;
    check(
        report.ended == Some(SweepEnd::Done),
        format!("{:?}", report.ended),
    )?;
    check(
        w.has(&w.commit_key(&held)).await,
        "the clone's base commit deleted",
    )?;
    check(!w.has(&w.commit_key(&w.commits[2])).await, "garbage kept")
}

/// The mark's GETs on a volume with K snapshots sharing most nodes are
/// the distinct commits and nodes, not K times them (test 9's cost).
/// Catches: no memory across roots.
async fn the_mark_fetches_each_node_once(plants: u32) -> Result<(), String> {
    let mut w = World::new().await;
    // A wide tree: four shards written, then eight commits each touching
    // one shard, a snapshot on each.
    for shard in 0..4u64 {
        w.commit(shard * 64 * KIB, 8 * KIB as usize, shard as u8)
            .await;
    }
    for i in 0..8u64 {
        let c = w
            .commit((i % 4) * 64 * KIB + 8 * KIB, 4 * KIB as usize, 50 + i as u8)
            .await;
        w.set_ref(&format!("snap/s{i}"), c).await;
    }
    let report = w.sweep(&Policy::default(), &params(plants)).await;
    check(
        report.ended == Some(SweepEnd::Done),
        format!("{:?}", report.ended),
    )?;
    let nodes = w
        .store
        .list(&format!("{}node/", w.prefix()))
        .await
        .map_err(|e| e.to_string())?;
    let commits = w
        .store
        .list(&format!("{}commit/", w.prefix()))
        .await
        .map_err(|e| e.to_string())?;
    let distinct = (nodes.len() + commits.len()) as u64;
    check(
        report.gets <= distinct,
        format!("{} GETs for {distinct} distinct objects", report.gets),
    )
}

/// The manifests of live snapshots (kept by the policy) stay; every
/// other `snap/` and `skyzfs/manifest/` key goes (test 7: an extra
/// object planted in each prefix is collected).
async fn manifests_and_extras(plants: u32) -> Result<(), String> {
    let mut w = World::new().await;
    w.history().await;
    let p = w.prefix();
    let live = format!("{p}skyzfs/manifest/LIVE");
    let live_snap = format!("{p}snap/LIVE");
    let extras = [
        format!("{p}snap/DEAD"),
        format!("{p}skyzfs/manifest/DEAD"),
        format!("{p}commit/{}", "ab".repeat(32)),
        format!("{p}node/{}", "ab".repeat(32)),
        format!("{p}seg/{:026}", 5),
    ];
    for key in extras.iter().chain([&live, &live_snap]) {
        w.store
            .put(key, Bytes::from_static(b"x"))
            .await
            .map_err(|e| e.to_string())?;
    }
    w.meta("keep/1", live.clone().into_bytes()).await;
    w.meta("keep/2", live_snap.clone().into_bytes()).await;
    let policy = Policy::default();
    let before = w.exact(&policy).await;
    check(
        before.extra.len() >= extras.len(),
        format!("extras not seen: {before:?}"),
    )?;
    let report = w.sweep(&policy, &params(plants)).await;
    check(
        report.ended == Some(SweepEnd::Done),
        format!("{:?}", report.ended),
    )?;
    for key in &extras {
        check(!w.has(key).await, format!("{key} kept"))?;
    }
    check(
        w.has(&live).await && w.has(&live_snap).await,
        "a live manifest deleted",
    )?;
    let exact = w.exact(&policy).await;
    check(exact.exact(), format!("{exact:?}"))
}

// ------------------------------------------------- an encrypted volume

/// The world's shard 0 root, as the commit `c` reaches it: its key and
/// its bytes.
async fn shard_root(w: &World, c: &CommitHash) -> Result<(String, Bytes), String> {
    let bytes = w
        .clocked
        .inner
        .get(&w.commit_key(c), None)
        .await
        .map_err(|e| e.to_string())?;
    let commit = Commit::decode(&bytes).map_err(|e| e.to_string())?;
    let index = w
        .clocked
        .inner
        .get(&keys::node(w.vol, &commit.shard_index), None)
        .await
        .map_err(|e| e.to_string())?;
    let Node::ShardIndex(shards) = Node::decode(&index).map_err(|e| e.to_string())? else {
        return Err("the shard index is not one".into());
    };
    let root = shards
        .first()
        .copied()
        .flatten()
        .ok_or("shard 0 has no root")?;
    let key = keys::node(w.vol, &root);
    let bytes = w
        .clocked
        .inner
        .get(&key, None)
        .await
        .map_err(|e| e.to_string())?;
    Ok((key, bytes))
}

/// `report` given up in the mark on `auth`, and `w` holding `before`:
/// nothing deleted.
async fn gave_up_on(
    w: &World,
    report: &SweepReport,
    auth: AuthFailed,
    before: &[String],
    case: &str,
) -> Result<(), String> {
    check(
        matches!(
            report.ended,
            Some(SweepEnd::GaveUp {
                at: Stage::Mark,
                ..
            })
        ),
        format!(
            "{case}: the sweep did not give up in the mark: {:?}",
            report.ended
        ),
    )?;
    check(
        report.auth == Some(auth),
        format!("{case}: the kind named is {:?}, not {auth:?}", report.auth),
    )?;
    let after = w.keys().await;
    check(
        after == before && report.deleted() == 0,
        format!(
            "{case}: {} keys deleted",
            before.len().saturating_sub(after.len())
        ),
    )
}

/// The encryption note's test 14, the engine's half (M4.4's tests 1 and
/// 7 with encryption on): an encrypted volume with history, a snapshot, a
/// row's root, a lost attempt's segment and a clone's rowless pin on its
/// sealed base is swept to exactly its roots' closure, and reads every
/// block. Catches: a rowless pin ignored.
async fn an_encrypted_volume_swept_to_its_closure(plants: u32) -> Result<(), String> {
    let mut w = World::sealed().await;
    w.history().await;
    let c = w.commits.clone();
    w.set_ref("snap/a", c[1]).await;
    w.meta("root/x", c[2].to_vec()).await;
    let clone = VolumeId(ulid::Ulid::new());
    w.refs
        .transact(
            w.vol,
            vec![RefOp::Pin {
                name: "snap/gone".into(),
                holder: format!("clone:{}", clone.0),
            }],
        )
        .await
        .map_err(|e| e.to_string())?;
    let base = w.base_bytes(clone, c[3])?;
    w.store
        .put(&keys::clone_base(clone), base.into())
        .await
        .map_err(|e| e.to_string())?;
    let lost = format!("{}seg/{}", w.prefix(), ulid::Ulid::new());
    w.store
        .put(&lost, Bytes::from_static(b"a lost attempt's sealed bytes"))
        .await
        .map_err(|e| e.to_string())?;
    w.meta("touch", vec![1]).await;
    let policy = Policy::default();
    let report = w.sweep(&policy, &params(plants)).await;
    check(
        report.ended == Some(SweepEnd::Done),
        format!("{:?}", report.ended),
    )?;
    for (i, keep) in [false, true, true, true, true, true].iter().enumerate() {
        check(
            w.has(&w.commit_key(&c[i])).await == *keep,
            format!("commit {i} kept: {}", !keep),
        )?;
    }
    check(!w.has(&lost).await, "the lost attempt's segment kept")?;
    let exact = w.exact(&policy).await;
    check(exact.exact(), format!("{exact:?}"))?;
    w.reads(5).await
}

/// Test 14: a node of head's tree replaced by another node's bytes (an
/// older commit's shard root, which decodes as well): the sweep gives up
/// in the mark, the hash named, nothing deleted. Catches: P18, the walk
/// unverified (it marks the older tree and deletes head's segment).
async fn a_substituted_node_gives_the_sweep_up(plants: u32) -> Result<(), String> {
    let mut w = World::sealed().await;
    w.history().await;
    let c = w.commits.clone();
    let (key, _) = shard_root(&w, &c[5]).await?;
    let (_, older) = shard_root(&w, &c[1]).await?;
    w.store.put(&key, older).await.map_err(|e| e.to_string())?;
    w.meta("touch", vec![1]).await;
    let before = w.keys().await;
    let report = w.sweep(&Policy::default(), &params(plants)).await;
    gave_up_on(&w, &report, AuthFailed::Hash, &before, "a substituted node").await
}

/// Test 14: the refs object with a byte flipped (its tag fails): the
/// sweep gives up in the mark, a sealed object named, nothing deleted.
/// Catches: P19, the refs object skipped (no rows: everything old goes).
async fn a_tampered_refs_object_gives_the_sweep_up(plants: u32) -> Result<(), String> {
    let mut w = World::sealed().await;
    w.history().await;
    w.meta("touch", vec![1]).await;
    let key = refs_key(w.vol);
    let mut bytes = w
        .clocked
        .inner
        .get(&key, None)
        .await
        .map_err(|e| e.to_string())?
        .to_vec();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    w.store
        .put(&key, bytes.into())
        .await
        .map_err(|e| e.to_string())?;
    let before = w.keys().await;
    let report = w.sweep(&Policy::default(), &params(plants)).await;
    gave_up_on(
        &w,
        &report,
        AuthFailed::Object,
        &before,
        "a tampered refs object",
    )
    .await
}

/// Test 14: a rowless pin's clone base with a byte flipped, and one put
/// back plain (SCLN v1 where a sealed one is expected): the sweep gives
/// up in the mark, a sealed object named, nothing deleted. Catches: P19,
/// the base skipped (the commit only it holds is deleted).
async fn a_tampered_base_gives_the_sweep_up(plants: u32) -> Result<(), String> {
    for plain in [false, true] {
        let case = if plain {
            "a plain base"
        } else {
            "a base with a byte flipped"
        };
        let mut w = World::sealed().await;
        w.history().await;
        let held = w.commits[1];
        let clone = VolumeId(ulid::Ulid::new());
        w.refs
            .transact(
                w.vol,
                vec![RefOp::Pin {
                    name: "snap/gone".into(),
                    holder: format!("clone:{}", clone.0),
                }],
            )
            .await
            .map_err(|e| e.to_string())?;
        let mut base = w.base_bytes(clone, held)?;
        if plain {
            base = CloneBase {
                base_vol: w.vol,
                base_commit: held,
                created_at_ms: 1,
            }
            .encode()
            .map_err(|e| e.to_string())?;
        } else {
            let last = base.len() - 1;
            base[last] ^= 1;
        }
        w.store
            .put(&keys::clone_base(clone), base.into())
            .await
            .map_err(|e| e.to_string())?;
        w.meta("touch", vec![1]).await;
        let before = w.keys().await;
        let report = w.sweep(&Policy::default(), &params(plants)).await;
        gave_up_on(&w, &report, AuthFailed::Object, &before, case).await?;
    }
    Ok(())
}

/// The dead slices in plaintext (the encryption note's §6): a segment
/// of 4 KiB a quarter overwritten, beside two of 1 KiB, gives the same
/// *L* and *D* on an encrypted volume as on a plain one, though each
/// segment is stored with its frame's 16-byte tag. Catches: P-G2, *D*
/// from the stored sizes.
async fn dead_slices_in_plaintext(plants: u32) -> Result<(), String> {
    for sealed in [false, true] {
        let mut w = World::of(sealed).await;
        w.commit(0, 4 * KIB as usize, 1).await;
        w.commit(0, KIB as usize, 2).await;
        w.commit(0, KIB as usize, 3).await;
        w.meta("touch", vec![1]).await;
        let report = w.sweep(&Policy::default(), &params(plants)).await;
        let case = if sealed { "encrypted" } else { "plain" };
        check(
            report.ended == Some(SweepEnd::Done),
            format!("{case}: {:?}", report.ended),
        )?;
        let stored: u64 = w
            .store
            .list_sized(&format!("{}seg/", w.prefix()))
            .await
            .map_err(|e| e.to_string())?
            .iter()
            .filter_map(|l| l.size)
            .sum();
        check(
            report.segment_bytes == stored,
            format!("{case}: segment bytes {} of {stored}", report.segment_bytes),
        )?;
        check(
            (
                report.live_slice_bytes,
                report.dead_slice_bytes,
                report.unsized_segments,
            ) == (5 * KIB, KIB, 0),
            format!(
                "{case}: L {} and D {} ({} unsized), not {} and {}",
                report.live_slice_bytes,
                report.dead_slice_bytes,
                report.unsized_segments,
                5 * KIB,
                KIB
            ),
        )?;
    }
    Ok(())
}

/// M4.4's test 1 on an encrypted world: history pruned to the roots.
async fn sealed_pruned_to_the_roots(plants: u32) -> Result<(), String> {
    pruned_to_the_roots_of(plants, true).await
}

/// M4.4's test 6 on an encrypted world: a kill in each phase.
async fn sealed_killed_in_each_phase(plants: u32) -> Result<(), String> {
    killed_in_each_phase_of(plants, true).await
}

type Scenario = fn(u32) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>>>>;

fn scenarios() -> Vec<(&'static str, Scenario, u32)> {
    vec![
        (
            "pruned_to_the_roots",
            |p| Box::pin(pruned_to_the_roots(p)),
            Plants::PARENT_NOT_ROOTED,
        ),
        (
            "killed_in_each_phase",
            |p| Box::pin(killed_in_each_phase(p)),
            Plants::BOTTOM_UP,
        ),
        (
            "killed_in_each_phase",
            |p| Box::pin(killed_in_each_phase(p)),
            Plants::PHASE_NOT_DRAINED,
        ),
        (
            "young_garbage_kept",
            |p| Box::pin(young_garbage_kept(p)),
            Plants::NO_AGE_RULE,
        ),
        (
            "young_garbage_kept",
            |p| Box::pin(young_garbage_kept(p)),
            Plants::NODE_CLOCK,
        ),
        (
            "young_garbage_kept",
            |p| Box::pin(young_garbage_kept(p)),
            Plants::REFS_BY_PREFIX,
        ),
        (
            "young_commit_rooted",
            |p| Box::pin(young_commit_rooted(p)),
            Plants::YOUNG_NOT_ROOTED,
        ),
        (
            "young_commit_unwalkable",
            |p| Box::pin(young_commit_unwalkable(p)),
            Plants::YOUNG_WALK_SKIPPED,
        ),
        (
            "a_dirty_engine_refuses",
            |p| Box::pin(a_dirty_engine_refuses(p)),
            Plants::DIRTY_SWEPT,
        ),
        (
            "rows_in_pieces_refused",
            |p| Box::pin(rows_in_pieces_refused(p)),
            Plants::ROWS_IN_PIECES,
        ),
        (
            "a_rowless_clone_pin",
            |p| Box::pin(a_rowless_clone_pin(p)),
            Plants::ROWLESS_IGNORED,
        ),
        (
            "the_mark_fetches_each_node_once",
            |p| Box::pin(the_mark_fetches_each_node_once(p)),
            Plants::NO_MEMORY,
        ),
        (
            "sealed_pruned_to_the_roots",
            |p| Box::pin(sealed_pruned_to_the_roots(p)),
            Plants::PARENT_NOT_ROOTED,
        ),
        (
            "sealed_killed_in_each_phase",
            |p| Box::pin(sealed_killed_in_each_phase(p)),
            Plants::BOTTOM_UP,
        ),
    ]
}

/// The encrypted sweep's scenarios (M4.5g, test 14), each with the plant
/// it must catch and the failure that pins it.
fn encrypted_scenarios() -> Vec<(&'static str, Scenario, u32, &'static str)> {
    vec![
        (
            "an_encrypted_volume_swept_to_its_closure",
            |p| Box::pin(an_encrypted_volume_swept_to_its_closure(p)),
            Plants::ROWLESS_IGNORED,
            "commit 3 kept: false",
        ),
        (
            "a_substituted_node_gives_the_sweep_up",
            |p| Box::pin(a_substituted_node_gives_the_sweep_up(p)),
            Plants::UNVERIFIED_WALK,
            "a substituted node: the sweep did not give up in the mark: Some(Done)",
        ),
        (
            "a_tampered_refs_object_gives_the_sweep_up",
            |p| Box::pin(a_tampered_refs_object_gives_the_sweep_up(p)),
            Plants::SKIP_BAD_ROOT,
            "a tampered refs object: the sweep did not give up in the mark: Some(Done)",
        ),
        (
            "a_tampered_base_gives_the_sweep_up",
            |p| Box::pin(a_tampered_base_gives_the_sweep_up(p)),
            Plants::SKIP_BAD_ROOT,
            "a base with a byte flipped: the sweep did not give up in the mark: Some(Done)",
        ),
        (
            "dead_slices_in_plaintext",
            |p| Box::pin(dead_slices_in_plaintext(p)),
            Plants::STORED_SIZES,
            "encrypted: L 5120 and D 1072 (0 unsized), not 5120 and 1024",
        ),
    ]
}

#[tokio::test]
async fn history_is_pruned_to_the_roots_and_heads_parent_kept() {
    pruned_to_the_roots(0).await.unwrap();
}

#[tokio::test]
async fn a_sweep_killed_in_any_phase_leaves_every_commit_whole() {
    killed_in_each_phase(0).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn the_limit_reached_in_a_phase_gives_the_rest_up() {
    limit_reached_in_a_phase(0).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_delete_with_no_answer_is_given_up() {
    a_delete_never_answered(0).await.unwrap();
}

#[tokio::test]
async fn young_garbage_is_kept_by_the_stores_clock() {
    young_garbage_kept(0).await.unwrap();
}

#[tokio::test]
async fn a_young_commit_is_a_root() {
    young_commit_rooted(0).await.unwrap();
}

#[tokio::test]
async fn a_young_commit_that_cannot_be_walked_gives_the_sweep_up() {
    young_commit_unwalkable(0).await.unwrap();
}

#[tokio::test]
async fn a_dirty_engine_is_not_swept() {
    a_dirty_engine_refuses(0).await.unwrap();
}

#[tokio::test]
async fn rows_read_in_pieces_refuse_the_sweep() {
    rows_in_pieces_refused(0).await.unwrap();
}

#[tokio::test]
async fn a_rowless_pin_of_a_clone_roots_its_base_or_refuses() {
    a_rowless_clone_pin(0).await.unwrap();
}

#[tokio::test]
async fn the_mark_remembers_nodes_across_roots() {
    the_mark_fetches_each_node_once(0).await.unwrap();
}

#[tokio::test]
async fn manifests_are_kept_by_rule_and_extras_collected() {
    manifests_and_extras(0).await.unwrap();
}

/// Each defect planted is caught by the scenario that names it; the
/// two with paused time are caught in their own tests below.
#[tokio::test]
async fn the_tests_notice_each_defect_of_the_sweep() {
    for (name, scenario, plant) in scenarios() {
        assert!(
            scenario(plant).await.is_err(),
            "{name} does not notice the plant {plant:#x}"
        );
    }
}

#[tokio::test]
async fn an_encrypted_volume_is_swept_to_its_closure() {
    an_encrypted_volume_swept_to_its_closure(0)
        .await
        .expect("test 14");
}

#[tokio::test]
async fn an_encrypted_volume_is_pruned_to_its_roots() {
    sealed_pruned_to_the_roots(0).await.expect("test 14");
}

#[tokio::test]
async fn an_encrypted_sweep_killed_in_any_phase_leaves_every_commit_whole() {
    sealed_killed_in_each_phase(0).await.expect("test 14");
}

#[tokio::test]
async fn a_substituted_node_gives_an_encrypted_sweep_up() {
    a_substituted_node_gives_the_sweep_up(0)
        .await
        .expect("test 14");
}

#[tokio::test]
async fn a_tampered_refs_object_gives_an_encrypted_sweep_up() {
    a_tampered_refs_object_gives_the_sweep_up(0)
        .await
        .expect("test 14");
}

#[tokio::test]
async fn a_tampered_clone_base_gives_an_encrypted_sweep_up() {
    a_tampered_base_gives_the_sweep_up(0)
        .await
        .expect("test 14");
}

#[tokio::test]
async fn the_dead_slices_of_an_encrypted_volume_are_in_plaintext() {
    dead_slices_in_plaintext(0).await.expect("the dead slices");
}

/// P18, P19 and P-G2 (M4.5g), and M4.4's `ROWLESS_IGNORED` on a sealed
/// base: each caught by its scenario with the failure that pins it.
#[tokio::test]
async fn the_tests_notice_each_defect_of_an_encrypted_sweep() {
    for (name, scenario, plant, expect) in encrypted_scenarios() {
        match scenario(plant).await {
            Err(why) => assert!(
                why.contains(expect),
                "{name} notices the plant {plant:#x}, but not as pinned ({expect:?}): {why}"
            ),
            Ok(()) => panic!("{name} does not notice the plant {plant:#x}"),
        }
    }
}

#[tokio::test(start_paused = true)]
async fn the_limit_on_the_mark_only_is_noticed() {
    assert!(limit_reached_in_a_phase(Plants::LIMIT_MARK_ONLY)
        .await
        .is_err());
}

#[tokio::test(start_paused = true)]
async fn a_delete_with_no_limit_is_noticed() {
    assert!(a_delete_never_answered(Plants::NO_DELETE_LIMIT)
        .await
        .is_err());
}

/// A gate that says no sends no DELETE, and the sweep ends at the first
/// phase with something to delete; a gate told of each DELETE answered
/// counts them by phase (what `--kill-at-sweep` reads).
#[tokio::test]
async fn the_gate_is_asked_before_each_delete_and_told_after() {
    struct Counting(AtomicU64, bool);
    impl Gate for Counting {
        fn may_delete(&self, _: Phase) -> bool {
            self.1
        }
        fn answered(&self, phase: Phase, n: u64) {
            if phase == Phase::Commits {
                self.0.store(n, Ordering::SeqCst);
            }
        }
    }
    let mut w = World::new().await;
    w.history().await;
    w.meta("touch", vec![1]).await;
    let no = Counting(AtomicU64::new(0), false);
    let report = w.sweep_gated(&Policy::default(), &params(0), &no).await;
    assert_eq!(report.deleted(), 0);
    assert!(matches!(
        report.ended,
        Some(SweepEnd::GaveUp {
            at: Stage::Phase(Phase::Commits),
            ..
        })
    ));
    let yes = Counting(AtomicU64::new(0), true);
    let report = w.sweep_gated(&Policy::default(), &params(0), &yes).await;
    assert_eq!(report.ended, Some(SweepEnd::Done));
    assert_eq!(
        yes.0.load(Ordering::SeqCst),
        report.phase(Phase::Commits).deleted
    );
    assert!(report.phase(Phase::Commits).deleted >= 3);
}

/// *D* is the live segments' size less the bytes the roots reach: a
/// segment one quarter overwritten has a quarter dead.
#[tokio::test]
async fn the_dead_slices_are_reported() {
    let mut w = World::new().await;
    w.commit(0, 4 * KIB as usize, 1).await;
    w.commit(0, KIB as usize, 2).await;
    w.commit(0, KIB as usize, 3).await;
    w.meta("touch", vec![1]).await;
    let report = w.sweep(&Policy::default(), &params(0)).await;
    assert_eq!(report.ended, Some(SweepEnd::Done));
    let segs = w
        .store
        .list_sized(&format!("{}seg/", w.prefix()))
        .await
        .unwrap();
    let total: u64 = segs.iter().filter_map(|l| l.size).sum();
    assert_eq!(report.segment_bytes, total);
    // Head (3) and its parent (2) are roots: the 4 KiB segment is a
    // quarter overwritten by both; the two 1 KiB ones whole.
    assert_eq!(report.live_slice_bytes, 3 * KIB + KIB + KIB);
    assert_eq!(report.dead_slice_bytes, total - report.live_slice_bytes);
    assert_eq!(report.unsized_segments, 0);
}

/// What a deleted clone's namespace leaves after `delete_volume_top_down`
/// is nothing but its refs object; cut off at a commit DELETE, what is
/// left keeps every commit whole, and the call made again collects it.
#[tokio::test]
async fn a_volume_deleted_top_down() {
    let mut w = World::new().await;
    w.history().await;
    w.store.arm_after(FaultOp::Delete, "/commit/", 1).await;
    let p = params(0);
    assert!(
        skynbd_engine::sweep::delete_volume_top_down(&w.store, w.vol, &p, &Open)
            .await
            .is_err()
    );
    w.store.disarm().await;
    // Every commit left has its closure: nothing below commits went.
    let nodes = w.store.list(&format!("{}node/", w.prefix())).await.unwrap();
    assert!(!nodes.is_empty());
    skynbd_engine::sweep::delete_volume_top_down(&w.store, w.vol, &p, &Open)
        .await
        .unwrap();
    let left = w.store.list(&w.prefix()).await.unwrap();
    assert_eq!(left, vec![refs_key(w.vol)]);
}

/// A refs store that, right after the sweep has read its rows, lets a
/// reader renew its row and then lets the store's clock run on and the
/// refs object be written again (a heartbeat): what can land between the
/// rows' GET and anything the sweep reads after it.
struct RenewedAfterRows {
    refs: Refs,
    clocked: Clocked,
    renewal: Mutex<Option<(String, Vec<u8>)>>,
    /// How far the store's clock runs on before the heartbeat, ms.
    later_ms: u64,
}

#[async_trait::async_trait]
impl RefStore for RenewedAfterRows {
    fn expectation(&self) -> skynbd_refs::RefExpectation {
        self.refs.expectation()
    }

    async fn get(
        &self,
        v: VolumeId,
        n: &str,
    ) -> skynbd_refs::Result<Option<skynbd_refs::RefValue>> {
        self.refs.get(v, n).await
    }
    async fn compare_and_swap(
        &self,
        v: VolumeId,
        n: &str,
        e: Option<skynbd_refs::RefValue>,
        c: Option<CommitHash>,
    ) -> skynbd_refs::Result<skynbd_refs::CasOutcome> {
        self.refs.compare_and_swap(v, n, e, c).await
    }
    async fn list(&self, v: VolumeId) -> skynbd_refs::Result<Vec<(String, skynbd_refs::RefValue)>> {
        self.refs.list(v).await
    }
    fn watch(&self) -> tokio::sync::broadcast::Receiver<skynbd_refs::RefEvent> {
        self.refs.watch()
    }
    async fn transact(
        &self,
        v: VolumeId,
        o: Vec<RefOp>,
    ) -> skynbd_refs::Result<skynbd_refs::TxnOutcome> {
        self.refs.transact(v, o).await
    }
    async fn transact_as(
        &self,
        v: VolumeId,
        o: Vec<RefOp>,
        h: &str,
        e: u64,
    ) -> skynbd_refs::Result<skynbd_refs::TxnOutcome> {
        self.refs.transact_as(v, o, h, e).await
    }
    async fn pins(&self, v: VolumeId, n: &str) -> skynbd_refs::Result<Vec<String>> {
        self.refs.pins(v, n).await
    }
    async fn meta_get(&self, v: VolumeId, k: &str) -> skynbd_refs::Result<Option<Vec<u8>>> {
        self.refs.meta_get(v, k).await
    }
    async fn meta_list(&self, v: VolumeId, p: &str) -> skynbd_refs::Result<Vec<(String, Vec<u8>)>> {
        self.refs.meta_list(v, p).await
    }
    async fn rows(&self, v: VolumeId) -> skynbd_refs::Result<Rows> {
        let rows = self.refs.rows(v).await?;
        let renewal = self.renewal.lock().expect("lock").take();
        if let Some((key, value)) = renewal {
            self.refs
                .transact(v, vec![RefOp::MetaPut { key, value }])
                .await?;
            self.clocked.now.fetch_add(self.later_ms, Ordering::SeqCst);
            self.refs
                .transact(
                    v,
                    vec![RefOp::MetaPut {
                        key: "heartbeat".into(),
                        value: vec![1],
                    }],
                )
                .await?;
        }
        Ok(rows)
    }
    async fn lease_acquire(
        &self,
        v: VolumeId,
        h: &str,
        t: u64,
    ) -> skynbd_refs::Result<skynbd_refs::LeaseOutcome> {
        self.refs.lease_acquire(v, h, t).await
    }
    async fn lease_renew(
        &self,
        v: VolumeId,
        h: &str,
        e: u64,
        t: u64,
    ) -> skynbd_refs::Result<skynbd_refs::RenewOutcome> {
        self.refs.lease_renew(v, h, e, t).await
    }
    async fn lease_release(&self, v: VolumeId, h: &str) -> skynbd_refs::Result<()> {
        self.refs.lease_release(v, h).await
    }
    async fn lease_get(&self, v: VolumeId) -> skynbd_refs::Result<Option<skynbd_refs::Lease>> {
        self.refs.lease_get(v).await
    }
}

/// A reader whose row is valid throughout keeps its commit, also where
/// it renews between the sweep's read of the rows and the sweep's read of
/// the refs object's time, and a later write moves that time past the
/// old row's expiry and the margin: the expiry is judged at a time no
/// later than the rows' own version (finding 1 of Codex's review of
/// #313: the reference taken after the rows made the old row look
/// expired, and the sweep deleted the commit the renewed row holds).
#[tokio::test]
async fn a_reader_that_renews_while_the_sweep_reads_keeps_its_commit() {
    let mut w = World::new().await;
    w.history().await;
    let c = w.commits.clone();
    let now = w
        .clocked
        .mtime(&refs_key(w.vol))
        .expect("the refs object's time");
    // Valid at the rows' version: its expiry is past the refs object's
    // last write by far less than the margin.
    w.meta("reader/n", reader_row(&c[1], now + 10)).await;
    let refs = RenewedAfterRows {
        refs: w.refs.clone(),
        clocked: w.clocked.clone(),
        renewal: Mutex::new(Some((
            "reader/n".into(),
            reader_row(&c[1], now + 10 + 4 * READER_MARGIN_MS),
        ))),
        later_ms: 2 * READER_MARGIN_MS,
    };
    let report = sweep_volume(
        &w.store,
        &refs,
        w.vol,
        &skynbd_engine::Encryption::Plain,
        &Policy::default(),
        &params(0),
        &Open,
    )
    .await
    .expect("sweep");
    assert_eq!(report.ended, Some(SweepEnd::Done), "{report:?}");
    assert!(
        w.has(&w.commit_key(&c[1])).await,
        "the commit a valid reader holds was deleted"
    );
    let exact = w.exact(&Policy::default()).await;
    assert!(exact.exact(), "{exact:?}");
}

/// The parent of head is no root only where its commit object itself is
/// gone; a node below a parent that is there, missing, gives the sweep up
/// with nothing deleted (finding 2 of Codex's review of #313: any
/// NotFound under the parent was taken as the parent gone, and the sweep
/// deleted what it could not mark through the missing node).
#[tokio::test]
async fn a_node_missing_below_heads_parent_gives_the_sweep_up() {
    let mut w = World::new().await;
    w.history().await;
    let c = w.commits.clone();
    let index = |bytes: Bytes| Commit::decode(&bytes).expect("a commit").shard_index;
    let parent = index(
        w.clocked
            .inner
            .get(&w.commit_key(&c[4]), None)
            .await
            .expect("head's parent"),
    );
    let head = index(
        w.clocked
            .inner
            .get(&w.commit_key(&c[5]), None)
            .await
            .expect("head"),
    );
    assert_ne!(parent, head, "head and its parent share their shard index");
    w.clocked
        .inner
        .delete(&keys::node(w.vol, &parent))
        .await
        .expect("the parent's shard index deleted");
    w.meta("touch", vec![1]).await;
    let before = w.store.list(&w.prefix()).await.expect("list");
    let report = w.sweep(&Policy::default(), &params(0)).await;
    assert!(
        matches!(report.ended, Some(SweepEnd::GaveUp { .. })),
        "{:?}",
        report.ended
    );
    assert_eq!(report.deleted(), 0, "{report:?}");
    assert_eq!(w.store.list(&w.prefix()).await.expect("list"), before);
}

/// A head whose parent was pruned before (a snapshot kept the commit, a
/// sweep took its parent, then head was set to it) leaves `fsck --exact`
/// exact: the parent gone is no root and not missing, as for a base pin
/// whose commit is gone (finding 3 of Codex's review of #313: the probe
/// recorded the parent as missing).
#[tokio::test]
async fn a_heads_parent_pruned_before_is_not_missing() {
    let mut w = World::new().await;
    w.history().await;
    let c = w.commits.clone();
    w.set_ref("snap/a", c[2]).await;
    let report = w.sweep(&Policy::default(), &params(0)).await;
    assert_eq!(report.ended, Some(SweepEnd::Done), "{report:?}");
    assert!(!w.has(&w.commit_key(&c[1])).await, "commit 1 pruned");
    w.set_ref("head", c[2]).await;
    w.meta("touch", vec![1]).await;
    let report = w.sweep(&Policy::default(), &params(0)).await;
    assert_eq!(report.ended, Some(SweepEnd::Done), "{report:?}");
    assert!(w.has(&w.commit_key(&c[2])).await, "head kept");
    let exact = w.exact(&Policy::default()).await;
    assert!(exact.exact(), "{exact:?}");
}
