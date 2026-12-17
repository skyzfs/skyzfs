//! Sealed refs in `ObjectRefStore` (M4.5e step e1, the engine plan's
//! §1.7): E-T1 to E-T4. Each property a plant must break is a `check_*`
//! function that says what failed; its test calls it with no plant set
//! and `plants` calls it with one, where it must fail with the failure it
//! names. Each check runs on a current-thread runtime of its own, on the
//! calling thread, so that a plant (a thread-local) reaches every step
//! (Q15).
//!
//! The key and the ids are the crates' test constants (the formats
//! plan's §4.1): VK 00..1f, lineage 40..4f, key id 1, volume 60..6f,
//! another volume 70..7f.

use std::future::Future;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use skynbd_format::{crypt_id, Codec, FormatError, RefsObject, SealedRefs, FRAME_LEN};
use skynbd_store::{FaultOp, FaultStore, MemoryStore, ObjectStore, Precondition, StoreError};
use skynbd_types::VolumeId;
use skyzfs_crypt::{
    AuthKind, CryptError, FrameSize, KeyId, LineageKey, ObjectKind, Suite, VolumeKey,
};

use crate::{
    conformance, refs_key, ActingRefStore, CadencedRefStore, CasOutcome, Clock, LeaseOutcome,
    MemoryRefStore, ObjectRefStore, RedbRefStore, RefError, RefExpectation, RefOp, RefStore,
    RefsVersion, RenewOutcome, TxnOutcome,
};

/// Sixteen bytes counting up from `from`.
fn id(from: u8) -> [u8; 16] {
    core::array::from_fn(|i| from + i as u8)
}

/// The volume whose ULID's bytes count up from `from`.
fn vol(from: u8) -> VolumeId {
    VolumeId(ulid::Ulid::from_bytes(id(from)))
}

/// The test volume: 60..6f.
fn volume() -> VolumeId {
    vol(0x60)
}

/// Another volume of the same lineage: 70..7f.
fn other() -> VolumeId {
    vol(0x70)
}

/// A key of the test lineage (40..4f), suite 1, 64 KiB frames, whose VK
/// counts up from `vk_from`, under key id `key_id`.
fn key_of(vk_from: u8, key_id: u32) -> Arc<LineageKey> {
    Arc::new(LineageKey::new(
        VolumeKey::from_bytes(&core::array::from_fn(|i| vk_from.wrapping_add(i as u8))),
        id(0x40),
        KeyId(key_id),
        Suite::One,
        FrameSize::K64,
    ))
}

/// The test key: VK 00..1f, key id 1.
fn key() -> Arc<LineageKey> {
    key_of(0x00, 1)
}

/// `f` run to its end on a current-thread runtime on this thread.
fn run<F: Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a current-thread runtime")
        .block_on(f)
}

/// A clock the test moves.
fn test_clock() -> (Arc<AtomicU64>, Clock) {
    let now = Arc::new(AtomicU64::new(1_000_000));
    let clock: Clock = {
        let now = Arc::clone(&now);
        Arc::new(move || now.load(Ordering::SeqCst))
    };
    (now, clock)
}

/// What a [`Recording`] store saw.
#[derive(Default)]
struct Seen {
    /// The bytes of every conditional PUT that landed, by key, in order.
    landed: Vec<(String, Bytes)>,
    /// Every PUT asked (plain and conditional), landed or not.
    puts: u64,
    /// The conditional PUTs refused by their precondition.
    raced: u64,
}

/// A store in memory that records the writes it is asked for and, when
/// `yielding`, gives way once inside each versioned GET, so that two
/// writers on one runtime read the same version before either writes.
#[derive(Clone)]
struct Recording {
    inner: MemoryStore,
    seen: Arc<Mutex<Seen>>,
    yielding: bool,
}

impl Recording {
    fn new() -> Self {
        Self {
            inner: MemoryStore::new(),
            seen: Arc::new(Mutex::new(Seen::default())),
            yielding: false,
        }
    }

    /// The same bucket and record, yielding in each versioned GET.
    fn yielding(&self) -> Self {
        Self {
            yielding: true,
            ..self.clone()
        }
    }

    fn seen<T>(&self, f: impl FnOnce(&Seen) -> T) -> T {
        f(&self.seen.lock().expect("the record"))
    }

    /// The landed writes of `vol`'s refs object.
    fn landed(&self, vol: VolumeId) -> Vec<Bytes> {
        let key = refs_key(vol);
        self.seen(|s| {
            s.landed
                .iter()
                .filter(|(k, _)| *k == key)
                .map(|(_, b)| b.clone())
                .collect()
        })
    }

    fn puts(&self) -> u64 {
        self.seen(|s| s.puts)
    }
}

#[async_trait::async_trait]
impl ObjectStore for Recording {
    async fn put(&self, k: &str, d: Bytes) -> skynbd_store::Result<()> {
        self.seen.lock().expect("the record").puts += 1;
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
    async fn get_versioned(&self, k: &str) -> skynbd_store::Result<(Bytes, String)> {
        let got = self.inner.get_versioned(k).await;
        if self.yielding {
            tokio::task::yield_now().await;
        }
        got
    }
    async fn put_if(&self, k: &str, d: Bytes, pre: Precondition) -> skynbd_store::Result<String> {
        self.seen.lock().expect("the record").puts += 1;
        let out = self.inner.put_if(k, d.clone(), pre).await;
        let mut seen = self.seen.lock().expect("the record");
        match &out {
            Ok(_) => seen.landed.push((k.to_string(), d)),
            Err(StoreError::PreconditionFailed(_)) => seen.raced += 1,
            Err(_) => {}
        }
        out
    }
}

/// `bytes` opened as `vol`'s sealed refs object under `key`.
fn opened(bytes: &[u8], key: &LineageKey, vol: VolumeId) -> Result<SealedRefs, String> {
    SealedRefs::open(bytes, key, vol).map_err(|e| format!("{e:?}"))
}

// ------------------------------------------------------------- E-T1

/// E-T1: the sealed store, and the cadence tier over it, pass the
/// conformance every refs store passes, and what they leave in the
/// bucket is sealed.
#[test]
fn the_sealed_refs_store_passes_the_conformance() {
    run(async {
        let bucket = MemoryStore::new();
        conformance::exercise_ref_store(&ObjectRefStore::sealed(bucket.clone(), key())).await;
        // The conformance's two volumes: each refs object is SREF v2 of
        // its own volume.
        for n in [1u128, 2] {
            let v = VolumeId(ulid::Ulid::from_parts(0xC0, n));
            let bytes = bucket.get(&refs_key(v), None).await.expect("its refs");
            opened(&bytes, &key(), v).expect("sealed for its volume");
        }

        let (now, clock) = test_clock();
        let s = ObjectRefStore::sealed(MemoryStore::new(), key()).with_clock(clock);
        let advance = move |ms: u64| _ = now.fetch_add(ms, Ordering::SeqCst);
        conformance::exercise_lease(&s, &advance).await;
        conformance::exercise_lease_renew(&s, &advance).await;
        conformance::exercise_fenced_transact(&s, &advance).await;

        let cadenced = MemoryStore::new();
        let c = CadencedRefStore::new(ObjectRefStore::sealed(cadenced.clone(), key()));
        conformance::exercise_ref_store(&c).await;
        for n in [1u128, 2] {
            let v = VolumeId(ulid::Ulid::from_parts(0xC0, n));
            c.flush_volume(v).await.expect("export");
            let bytes = cadenced.get(&refs_key(v), None).await.expect("its refs");
            opened(&bytes, &key(), v).expect("sealed for its volume");
        }

        let (now, clock) = test_clock();
        let c = CadencedRefStore::new(
            ObjectRefStore::sealed(MemoryStore::new(), key()).with_clock(clock),
        );
        let advance = move |ms: u64| _ = now.fetch_add(ms, Ordering::SeqCst);
        conformance::exercise_lease(&c, &advance).await;
        conformance::exercise_lease_renew(&c, &advance).await;
        conformance::exercise_fenced_transact(&c, &advance).await;
    });
}

// ------------------------------------------------------------- E-T2

/// After the step `step`, `vol`'s refs object must have taken exactly
/// one more write, sealed at `want`, and `version` must say so.
async fn one_more_write(
    rec: &Recording,
    s: &ObjectRefStore<Recording>,
    key: &LineageKey,
    vol: VolumeId,
    step: &str,
    want: u64,
) -> Result<(), String> {
    let landed = rec.landed(vol);
    if landed.len() as u64 != want {
        return Err(format!(
            "{step}: {} writes of the refs object, want {want}",
            landed.len()
        ));
    }
    let last = landed.last().ok_or(format!("{step}: no write"))?;
    let got = opened(last, key, vol)
        .map_err(|e| format!("{step}: {e}"))?
        .seq;
    if got != want {
        return Err(format!("{step}: seq {got}, want {want}"));
    }
    match s.version(vol).await {
        Ok(Some(v)) if v.seq == want => Ok(()),
        other => Err(format!("{step}: version {other:?}, want seq {want}")),
    }
}

/// A step's result, its error named by the step.
fn named<T, E: std::fmt::Debug>(step: &str, r: Result<T, E>) -> Result<T, String> {
    r.map_err(|e| format!("{step}: {e:?}"))
}

/// E-T2 (Q7, the note's §6): the first object is `seq` 1, and every
/// write raises it by one, whichever operation and whichever writer:
/// CAS, `transact`, `transact_as`, the lease's acquire, renewal and
/// release, `replace_volume`, the cadence tier's export, a `MetaCas` of a
/// row onto itself (a reader's pin), and two writers racing on the
/// object's etag; no landed write repeats or skips one.
pub(super) fn check_seq_rises_at_every_write() -> Result<(), String> {
    run(async {
        let rec = Recording::new();
        let k = key();
        let (now, clock) = test_clock();
        let s = ObjectRefStore::sealed(rec.clone(), Arc::clone(&k)).with_clock(clock);
        let v = volume();
        let mut want = 0;

        let step = "create head";
        match named(
            step,
            s.compare_and_swap(v, "head", None, Some([1; 32])).await,
        )? {
            CasOutcome::Committed(_) => {}
            other => return Err(format!("{step}: {other:?}")),
        }
        want += 1;
        one_more_write(&rec, &s, &k, v, step, want).await?;

        let step = "advance head";
        let head = named(step, s.get(v, "head").await)?;
        match named(
            step,
            s.compare_and_swap(v, "head", head, Some([2; 32])).await,
        )? {
            CasOutcome::Committed(_) => {}
            other => return Err(format!("{step}: {other:?}")),
        }
        want += 1;
        one_more_write(&rec, &s, &k, v, step, want).await?;

        let step = "transact";
        let ops = vec![
            RefOp::Pin {
                name: "head".into(),
                holder: "reader".into(),
            },
            RefOp::MetaPut {
                key: "skyzfs/reader/r".into(),
                value: b"row".to_vec(),
            },
        ];
        match named(step, s.transact(v, ops).await)? {
            TxnOutcome::Committed => {}
            other => return Err(format!("{step}: {other:?}")),
        }
        want += 1;
        one_more_write(&rec, &s, &k, v, step, want).await?;

        let step = "a row onto itself";
        let ops = vec![RefOp::MetaCas {
            key: "skyzfs/reader/r".into(),
            expected: Some(b"row".to_vec()),
            value: b"row".to_vec(),
        }];
        match named(step, s.transact(v, ops).await)? {
            TxnOutcome::Committed => {}
            other => return Err(format!("{step}: {other:?}")),
        }
        want += 1;
        one_more_write(&rec, &s, &k, v, step, want).await?;

        let step = "lease acquire";
        let epoch = match named(step, s.lease_acquire(v, "node-a", 10_000).await)? {
            LeaseOutcome::Acquired(l) => l.epoch,
            other => return Err(format!("{step}: {other:?}")),
        };
        want += 1;
        one_more_write(&rec, &s, &k, v, step, want).await?;

        let step = "lease renew";
        now.fetch_add(1_000, Ordering::SeqCst);
        match named(step, s.lease_renew(v, "node-a", epoch, 10_000).await)? {
            RenewOutcome::Renewed(_) => {}
            other => return Err(format!("{step}: {other:?}")),
        }
        want += 1;
        one_more_write(&rec, &s, &k, v, step, want).await?;

        let step = "transact_as";
        let ops = vec![RefOp::MetaPut {
            key: "skyzfs/cut".into(),
            value: b"cut".to_vec(),
        }];
        match named(step, s.transact_as(v, ops, "node-a", epoch).await)? {
            TxnOutcome::Committed => {}
            other => return Err(format!("{step}: {other:?}")),
        }
        want += 1;
        one_more_write(&rec, &s, &k, v, step, want).await?;

        let step = "lease release";
        named(step, s.lease_release(v, "node-a").await)?;
        want += 1;
        one_more_write(&rec, &s, &k, v, step, want).await?;

        let step = "replace_volume";
        let rows = named(step, s.volume_rows(v).await)?;
        named(step, s.replace_volume(v, rows).await)?;
        want += 1;
        one_more_write(&rec, &s, &k, v, step, want).await?;

        // The cadence tier over a store sealed under the same key: a
        // snapshot ref exports at once, and a flush exports again.
        let step = "cadence export";
        let c = CadencedRefStore::new(ObjectRefStore::sealed(rec.clone(), Arc::clone(&k)));
        match named(
            step,
            c.compare_and_swap(v, "snap/a", None, Some([3; 32])).await,
        )? {
            CasOutcome::Committed(_) => {}
            other => return Err(format!("{step}: {other:?}")),
        }
        want += 1;
        one_more_write(&rec, &s, &k, v, step, want).await?;
        let step = "cadence flush";
        named(step, c.flush_volume(v).await)?;
        want += 1;
        one_more_write(&rec, &s, &k, v, step, want).await?;

        // Two writers, each its own store over the bucket, both read the
        // same version before either writes: one loses the etag, reads
        // again and seals the next `seq` of the version it lost to.
        let step = "two writers";
        let raced = rec.seen(|r| r.raced);
        let a = ObjectRefStore::sealed(rec.yielding(), Arc::clone(&k));
        let b = ObjectRefStore::sealed(rec.yielding(), Arc::clone(&k));
        let put = |key: &str| {
            vec![RefOp::MetaPut {
                key: key.into(),
                value: b"x".to_vec(),
            }]
        };
        let (ra, rb) = tokio::join!(a.transact(v, put("a")), b.transact(v, put("b")));
        for r in [ra, rb] {
            match named(step, r)? {
                TxnOutcome::Committed => {}
                other => return Err(format!("{step}: {other:?}")),
            }
        }
        if rec.seen(|r| r.raced) == raced {
            return Err(format!("{step}: no writer lost the etag"));
        }
        want += 2;
        one_more_write(&rec, &s, &k, v, step, want).await?;

        // Every landed write, in order: 1, 2, 3, ...
        for (i, bytes) in rec.landed(v).iter().enumerate() {
            let got = opened(bytes, &k, v)?.seq;
            if got != i as u64 + 1 {
                return Err(format!("landed write {i}: seq {got}, want {}", i + 1));
            }
        }
        Ok(())
    })
}

#[test]
fn seq_rises_at_every_write() {
    if let Err(why) = check_seq_rises_at_every_write() {
        panic!("{why}");
    }
}

// ------------------------------------------------------------- E-T3

/// Every read and write `s` is asked of `v` must be refused with the
/// format error `want`, and the bucket `rec` must take no write.
async fn refused_everywhere<R: RefStore>(
    what: &str,
    rec: &Recording,
    s: &R,
    v: VolumeId,
    want: &FormatError,
) -> Result<(), String> {
    let before = rec.puts();
    let is_want = |r: &Result<(), RefError>| matches!(r, Err(RefError::Format(e)) if e == want);
    let tries: Vec<(&str, Result<(), RefError>)> = vec![
        ("get", s.get(v, "head").await.map(drop)),
        ("list", s.list(v).await.map(drop)),
        ("rows", s.rows(v).await.map(drop)),
        ("lease_get", s.lease_get(v).await.map(drop)),
        (
            "compare_and_swap",
            s.compare_and_swap(v, "head", None, Some([9; 32]))
                .await
                .map(drop),
        ),
        (
            "transact",
            s.transact(
                v,
                vec![RefOp::MetaPut {
                    key: "k".into(),
                    value: vec![1],
                }],
            )
            .await
            .map(drop),
        ),
        (
            "lease_acquire",
            s.lease_acquire(v, "thief", 10_000).await.map(drop),
        ),
    ];
    for (op, r) in tries {
        if !is_want(&r) {
            return Err(format!("{what}: {op}: {r:?}, want Format({want:?})"));
        }
    }
    let after = rec.puts();
    if after != before {
        return Err(format!("{what}: {} writes", after - before));
    }
    Ok(())
}

/// E-T3 (the note's test 10, refs half, and 5): each store reads only
/// the refs objects of its expectation, refuses the others' and writes
/// nothing over them; a sealed object of one volume at another's key, or
/// under another VK, fails its tag; and each store and wrapper answers
/// its expectation.
pub(super) fn check_the_refs_store_reads_only_what_it_expects() -> Result<(), String> {
    run(async {
        let k = key();
        let v = volume();
        let sealed_want = RefExpectation::Sealed {
            lineage: vol(0x40),
            key_id: KeyId(1),
        };

        // An SREF v1 where a sealed store reads.
        let rec = Recording::new();
        let plain = ObjectRefStore::new(rec.clone());
        named(
            "plain write",
            plain.compare_and_swap(v, "head", None, Some([1; 32])).await,
        )?;
        let sealed = ObjectRefStore::sealed(rec.clone(), Arc::clone(&k));
        let v1 = FormatError::PlainWhereSealed {
            magic: *b"SREF",
            version: 1,
        };
        refused_everywhere("SREF v1 to the sealed store", &rec, &sealed, v, &v1).await?;
        let c = CadencedRefStore::new(ObjectRefStore::sealed(rec.clone(), Arc::clone(&k)));
        refused_everywhere("SREF v1 to the cadence tier", &rec, &c, v, &v1).await?;

        // An SREF v2 where a plain store reads.
        let rec = Recording::new();
        let sealed = ObjectRefStore::sealed(rec.clone(), Arc::clone(&k));
        named(
            "sealed write",
            sealed
                .compare_and_swap(v, "head", None, Some([1; 32]))
                .await,
        )?;
        let plain = ObjectRefStore::new(rec.clone());
        let v2 = FormatError::SealedWherePlain {
            magic: *b"SREF",
            version: 2,
        };
        refused_everywhere("SREF v2 to the plain store", &rec, &plain, v, &v2).await?;

        // X's SREF v2 at Y's key, and one under another VK of the
        // lineage's key id: each fails its tag.
        let auth = FormatError::Crypt(CryptError::Auth(AuthKind::Object));
        let xs = rec
            .get(&refs_key(v), None)
            .await
            .map_err(|e| format!("{e}"))?;
        rec.put(&refs_key(other()), xs)
            .await
            .map_err(|e| format!("{e}"))?;
        refused_everywhere("X's refs at Y", &rec, &sealed, other(), &auth).await?;
        let another_vk = ObjectRefStore::sealed(rec.clone(), key_of(0x20, 1));
        refused_everywhere("another VK", &rec, &another_vk, v, &auth).await?;

        // The expectations.
        let dir = tempfile::tempdir().map_err(|e| format!("{e}"))?;
        let redb = RedbRefStore::open(dir.path().join("refs.redb")).map_err(|e| format!("{e}"))?;
        let arc_sealed: Arc<ObjectRefStore<MemoryStore>> =
            Arc::new(ObjectRefStore::sealed(MemoryStore::new(), Arc::clone(&k)));
        let dyn_sealed: Arc<dyn RefStore> = arc_sealed.clone();
        let cases: Vec<(&str, RefExpectation, RefExpectation)> = vec![
            (
                "new",
                ObjectRefStore::new(MemoryStore::new()).expectation(),
                RefExpectation::Plain,
            ),
            (
                "expecting None",
                ObjectRefStore::expecting(MemoryStore::new(), None).expectation(),
                RefExpectation::Plain,
            ),
            (
                "MemoryRefStore",
                MemoryRefStore::new().expectation(),
                RefExpectation::Plain,
            ),
            ("RedbRefStore", redb.expectation(), RefExpectation::Plain),
            (
                "sealed",
                ObjectRefStore::sealed(MemoryStore::new(), Arc::clone(&k)).expectation(),
                sealed_want,
            ),
            (
                "expecting Some",
                ObjectRefStore::expecting(MemoryStore::new(), Some(Arc::clone(&k))).expectation(),
                sealed_want,
            ),
            (
                "of_key",
                RefExpectation::of_key(&key_of(0x20, 7)),
                RefExpectation::Sealed {
                    lineage: vol(0x40),
                    key_id: KeyId(7),
                },
            ),
            ("Arc", arc_sealed.expectation(), sealed_want),
            ("Arc<dyn>", dyn_sealed.expectation(), sealed_want),
            (
                "ActingRefStore",
                ActingRefStore::new(Arc::clone(&arc_sealed), "h", 1).expectation(),
                sealed_want,
            ),
            (
                "ActingRefStore over plain",
                ActingRefStore::new(MemoryRefStore::new(), "h", 1).expectation(),
                RefExpectation::Plain,
            ),
            (
                "the cadence tier",
                CadencedRefStore::new(ObjectRefStore::sealed(MemoryStore::new(), Arc::clone(&k)))
                    .expectation(),
                sealed_want,
            ),
            (
                "the cadence tier over plain",
                CadencedRefStore::new(ObjectRefStore::new(MemoryStore::new())).expectation(),
                RefExpectation::Plain,
            ),
        ];
        for (what, got, want) in cases {
            if got != want {
                return Err(format!("{what}: expectation {got:?}, want {want:?}"));
            }
        }
        Ok(())
    })
}

#[test]
fn the_refs_store_reads_only_what_it_expects() {
    if let Err(why) = check_the_refs_store_reads_only_what_it_expects() {
        panic!("{why}");
    }
}

// ------------------------------------------------------------- E-T4

/// E-T4 (the note's §6, item 1 of #318's closing ruling): a refs object
/// that fails its tag is `RefError::Format`, never the store's error,
/// and a store that fails is `RefError::Backend`; `version` gives the
/// object's `seq` and the BLAKE3 of its plaintext body, `None` where
/// there is none.
pub(super) fn check_a_refs_tag_failure_is_not_a_store_error() -> Result<(), String> {
    run(async {
        let k = key();
        let v = volume();
        let bucket = MemoryStore::new();
        let s = ObjectRefStore::sealed(bucket.clone(), Arc::clone(&k));
        let auth = FormatError::Crypt(CryptError::Auth(AuthKind::Object));

        let step = "no object";
        match s.version(v).await {
            Ok(None) => {}
            other => return Err(format!("{step}: version {other:?}, want None")),
        }

        for (i, commit) in [[1u8; 32], [2; 32], [3; 32]].into_iter().enumerate() {
            let head = named("write", s.get(v, "head").await)?;
            named(
                "write",
                s.compare_and_swap(v, "head", head, Some(commit)).await,
            )?;
            // `version`'s digest is of the plaintext the object holds,
            // opened here by hand.
            let bytes = bucket
                .get(&refs_key(v), None)
                .await
                .map_err(|e| format!("{e}"))?;
            let plain = k
                .open_object(
                    ObjectKind::Refs,
                    &crypt_id(v),
                    &bytes[..FRAME_LEN],
                    &bytes[FRAME_LEN..],
                )
                .map_err(|e| format!("write {i}: {e:?}"))?;
            let want = RefsVersion {
                seq: i as u64 + 1,
                digest: *blake3::hash(&plain).as_bytes(),
            };
            match s.version(v).await {
                Ok(Some(got)) if got == want => {}
                other => return Err(format!("write {i}: version {other:?}, want {want:?}")),
            }
        }

        // One flipped byte of the sealed body.
        let mut bytes = bucket
            .get(&refs_key(v), None)
            .await
            .map_err(|e| format!("{e}"))?
            .to_vec();
        bytes[FRAME_LEN + 20] ^= 0x01;
        bucket
            .put(&refs_key(v), bytes.into())
            .await
            .map_err(|e| format!("{e}"))?;
        let step = "flipped byte";
        match s.get(v, "head").await {
            Err(RefError::Format(e)) if e == auth => {}
            other => return Err(format!("{step}: {other:?}")),
        }
        match s.version(v).await {
            Err(RefError::Format(e)) if e == auth => {}
            other => return Err(format!("{step}: version {other:?}")),
        }
        match s.compare_and_swap(v, "head", None, Some([4; 32])).await {
            Err(RefError::Format(e)) if e == auth => {}
            other => return Err(format!("{step}: compare_and_swap {other:?}")),
        }

        // A store that fails: the store's error, not the object's.
        let faults = FaultStore::new(MemoryStore::new());
        let f = ObjectRefStore::sealed(faults.clone(), Arc::clone(&k));
        named(
            "before the fault",
            f.compare_and_swap(v, "head", None, Some([1; 32])).await,
        )?;
        faults.arm(FaultOp::Any, "refs", 0).await;
        let step = "a store that fails";
        match f.get(v, "head").await {
            Err(RefError::Backend(_)) => {}
            other => return Err(format!("{step}: {other:?}")),
        }
        match f.version(v).await {
            Err(RefError::Backend(_)) => {}
            other => return Err(format!("{step}: version {other:?}")),
        }
        faults.disarm().await;

        // A plain store's version: no `seq`, the digest of the body
        // after the frame.
        let plain_bucket = MemoryStore::new();
        let p = ObjectRefStore::new(plain_bucket.clone());
        named(
            "plain write",
            p.compare_and_swap(v, "head", None, Some([1; 32])).await,
        )?;
        let bytes = plain_bucket
            .get(&refs_key(v), None)
            .await
            .map_err(|e| format!("{e}"))?;
        RefsObject::decode(&bytes).map_err(|e| format!("plain: {e:?}"))?;
        let want = RefsVersion {
            seq: 0,
            digest: *blake3::hash(&bytes[FRAME_LEN..]).as_bytes(),
        };
        match p.version(v).await {
            Ok(Some(got)) if got == want => {}
            other => return Err(format!("plain: version {other:?}, want {want:?}")),
        }
        Ok(())
    })
}

#[test]
fn a_refs_tag_failure_is_not_a_store_error() {
    if let Err(why) = check_a_refs_tag_failure_is_not_a_store_error() {
        panic!("{why}");
    }
}

// -------------------------------------------- a write that cannot be made

/// A refs object that cannot be written is `RefError::Encode`, a local
/// failure, never `RefError::Format`, the refusal of stored bytes (the
/// review of #339): M4.5f records a sticky refusal of a refs version
/// only on a decode or a tag that fails, never on its own write. Made
/// here by an object at `seq` `u64::MAX`, which opens, but whose next
/// `seq` cannot be sealed: the read is taken, the write is refused as a
/// local failure, and nothing is PUT.
pub(super) fn check_a_write_failure_is_not_a_refused_object() -> Result<(), String> {
    run(async {
        let k = key();
        let v = volume();
        let bucket = Recording::new();
        let at_end = SealedRefs {
            rows: RefsObject {
                refs: vec![("head".into(), [1; 32], 0)],
                ..RefsObject::default()
            },
            seq: u64::MAX,
        }
        .seal(&k, v)
        .map_err(|e| format!("the object at the end: {e:?}"))?;
        bucket
            .inner
            .put(&refs_key(v), at_end.into())
            .await
            .map_err(|e| format!("{e}"))?;
        let s = ObjectRefStore::sealed(bucket.clone(), Arc::clone(&k));

        let head = match s.get(v, "head").await {
            Ok(Some(head)) if head.commit == [1; 32] => head,
            other => return Err(format!("the read: {other:?}, want the head")),
        };
        match s
            .compare_and_swap(v, "head", Some(head), Some([2; 32]))
            .await
        {
            Err(RefError::Encode(FormatError::Field { .. })) => {}
            other => return Err(format!("the write: {other:?}, want Encode(Field)")),
        }
        let ops = vec![RefOp::MetaPut {
            key: "k".into(),
            value: vec![1],
        }];
        match s.transact(v, ops).await {
            Err(RefError::Encode(FormatError::Field { .. })) => {}
            other => return Err(format!("the transaction: {other:?}, want Encode(Field)")),
        }
        match bucket.puts() {
            0 => Ok(()),
            n => Err(format!("{n} PUTs of an object that cannot be written")),
        }
    })
}

#[test]
fn a_write_failure_is_not_a_refused_object() {
    if let Err(why) = check_a_write_failure_is_not_a_refused_object() {
        panic!("{why}");
    }
}
