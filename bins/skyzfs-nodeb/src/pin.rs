//! The reader's pin of `get` and `map` (M4.4,
//! `docs/skyzfs-m4-gc-design.md` §5, mechanism A): a row
//! `skyzfs/reader/<id>` in the volume's refs object, naming the commits
//! read and an expiry on the store's clock (`skyzfs_upload::gc`'s
//! `ReaderPin`), so that a sweep of the daemon that holds the lease
//! keeps them while node B reads.
//!
//! The pin is taken atomically with the lookup: its transaction puts
//! back the row the lookup read onto itself (a `MetaCas`), never a ref
//! onto itself (which would bump the ref's generation and make the
//! uploader's next commit fail). A reader of `snap/<t>` compares the
//! snapshot's row `skyzfs/snap/<t>`; a reader of head, of any other ref,
//! or of a commit by hash compares the cut row `skyzfs/cut`. Where the
//! row moved, nothing is pinned and the reader looks up again. Once the
//! pin has landed, the ref is read once more and must still name the
//! commit pinned (a ref that moves without its row, as the rig tools
//! move it, is caught there). Nothing is opened before the pin: the
//! commit is opened by its hash after it.
//!
//! While reading, the reader renews the pin when a third of its time to
//! live or less is left, and stops where the pin is no longer valid
//! (its deadline passed on the monotonic clock, or its renewal was
//! refused): what it would read past that point a sweep may have
//! deleted. The pin is let go at the read's end.
//!
//! A commit by hash is pinned only while it is head (with its parent,
//! for `map`): an older commit, named by no ref, cannot be pinned
//! atomically, and is read with no pin, as before, with a line on
//! stderr that says so. Such a read belongs between two sweeps (§5).

use std::sync::Arc;
use std::time::Duration;

use skynbd_refs::{ObjectRefStore, RefStore, RefValue};
use skynbd_store::ObjectStore;
use skynbd_types::{CommitHash, VolumeId};
use skyzfs_upload::gc::{GcPlants, PinError, ReaderPin};
use skyzfs_upload::publish::snap_row_key;
use skyzfs_upload::ROW_KEY;

/// A reader's pin's time to live.
pub(crate) const PIN_TTL: Duration = Duration::from_secs(120);

/// How many lookups a reader makes before it gives up on a pin whose
/// row keeps moving.
pub(crate) const PIN_ATTEMPTS: usize = 16;

/// How a read takes its pin.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Reading {
    /// The pin's time to live.
    pub(crate) ttl: Duration,
    /// Defects planted on purpose, for the tests that must catch each.
    pub(crate) plants: GcPlants,
}

impl Default for Reading {
    fn default() -> Self {
        Self {
            ttl: PIN_TTL,
            plants: GcPlants::default(),
        }
    }
}

/// Where a read stands, for a test that acts there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stage {
    /// The ref (or head) and its row were read, the pin not yet taken:
    /// the lookup's number from 0.
    LookedUp(usize),
    /// The pin step is over: a pin taken, or none for a commit that is
    /// not head.
    Pinned,
    /// Before the read of the chunk at this offset.
    Chunk(u64),
}

/// A pause at each stage of a read: nothing outside the tests.
pub(crate) trait Pause {
    async fn at(&mut self, stage: Stage);
}

/// No pause.
pub(crate) struct NoPause;

impl Pause for NoPause {
    async fn at(&mut self, _stage: Stage) {}
}

/// The meta row a reader of `reference` compares.
pub(crate) fn compare_row(reference: &str) -> String {
    match reference.strip_prefix("snap/") {
        Some(t) => snap_row_key(t),
        None => ROW_KEY.to_string(),
    }
}

/// The pin a read holds, if any.
pub(crate) struct Held<S: ObjectStore> {
    pin: Option<ReaderPin<S, Refs<S>>>,
}

impl<S: ObjectStore + Clone + 'static> Held<S> {
    /// No pin.
    pub(crate) fn none() -> Self {
        Self { pin: None }
    }

    /// Whether a pin is held.
    pub(crate) fn pinned(&self) -> bool {
        self.pin.is_some()
    }

    /// Before and after each read: Err where the pin is no longer
    /// valid, or its renewal, due, was refused. A pin past its deadline
    /// is never renewed: a sweep may already have ignored it.
    pub(crate) async fn check(&mut self) -> Result<(), String> {
        let Some(pin) = self.pin.as_mut() else {
            return Ok(());
        };
        if !pin.valid() {
            return Err("the reader's pin ran out before the read ended: stopped reading".into());
        }
        if pin.renewal_due() {
            pin.renew().await.map_err(|e| {
                format!("the reader's pin could not be renewed ({e}): stopped reading")
            })?;
        }
        Ok(())
    }

    /// Let the pin go. A pin that could not be let go runs out at its
    /// expiry; a line on stderr says so.
    pub(crate) async fn release(self) {
        if let Some(pin) = self.pin {
            if let Err(e) = pin.release().await {
                eprintln!(
                    "skyzfs-nodeb: the reader's pin was not let go ({e}): it runs out at its expiry"
                );
            }
        }
    }
}

/// A reader's id, new for each read: `nodeb-<ULID>`.
fn reader_id() -> String {
    format!("nodeb-{}", ulid::Ulid::new())
}

/// The refs store node B reads and pins through.
pub(crate) type Refs<S> = Arc<ObjectRefStore<S>>;

/// The lookup: what `reference` names, and the bytes of the row `row`
/// (`None` where it is not there).
pub(crate) async fn lookup<S: ObjectStore + Clone + 'static>(
    refs: &Refs<S>,
    vol: VolumeId,
    reference: &str,
    row: &str,
) -> Result<(Option<RefValue>, Option<Vec<u8>>), String> {
    let rv = refs
        .get(vol, reference)
        .await
        .map_err(|e| format!("refs: {e}"))?;
    let seen = refs
        .meta_get(vol, row)
        .await
        .map_err(|e| format!("refs: the row {row}: {e}"))?;
    Ok((rv, seen))
}

/// The commit `reference` names now.
pub(crate) async fn named<S: ObjectStore + Clone + 'static>(
    refs: &Refs<S>,
    vol: VolumeId,
    reference: &str,
) -> Result<Option<CommitHash>, String> {
    Ok(refs
        .get(vol, reference)
        .await
        .map_err(|e| format!("refs: {e}"))?
        .map(|v| v.commit))
}

/// A pin on `commits`, comparing the row `row` at `seen`: `None` where
/// the row moved since the lookup (nothing pinned: look up again).
pub(crate) async fn take<S: ObjectStore + Clone + 'static>(
    store: &S,
    refs: &Refs<S>,
    vol: VolumeId,
    commits: Vec<CommitHash>,
    row: &str,
    seen: Option<Vec<u8>>,
    rd: &Reading,
) -> Result<Option<Held<S>>, String> {
    match ReaderPin::take(
        store.clone(),
        Arc::clone(refs),
        vol,
        reader_id(),
        commits,
        (row, seen),
        rd.ttl,
        rd.plants,
    )
    .await
    {
        Ok(pin) => Ok(Some(Held { pin: Some(pin) })),
        Err(PinError::Moved(_)) => Ok(None),
        Err(e) => Err(format!("the reader's pin: {e}")),
    }
}

/// A pin on the commit `commit` read by its hash, with `parent` where
/// the read needs it too (`map`), taken only while `commit` is head:
/// no pin ([`Held::none`]) where it is not.
pub(crate) async fn pin_head<S: ObjectStore + Clone + 'static, P: Pause>(
    store: &S,
    refs: &Refs<S>,
    vol: VolumeId,
    commit: CommitHash,
    parent: Option<CommitHash>,
    rd: &Reading,
    pause: &mut P,
) -> Result<Held<S>, String> {
    let commits: Vec<CommitHash> = parent.into_iter().chain([commit]).collect();
    for attempt in 0..PIN_ATTEMPTS {
        let (head, seen) = lookup(refs, vol, "head", ROW_KEY).await?;
        if head.map(|h| h.commit) != Some(commit) {
            return Ok(Held::none());
        }
        pause.at(Stage::LookedUp(attempt)).await;
        let Some(held) = take(store, refs, vol, commits.clone(), ROW_KEY, seen, rd).await? else {
            continue;
        };
        // The pin landed: head must still be the commit it holds.
        match named(refs, vol, "head").await {
            Ok(Some(now)) if now == commit => return Ok(held),
            Ok(_) => held.release().await,
            Err(e) => {
                held.release().await;
                return Err(e);
            }
        }
    }
    Err(format!(
        "the cut row moved at each of {PIN_ATTEMPTS} lookups: no pin taken, nothing read"
    ))
}

/// The line on stderr of a read by hash that holds no pin.
pub(crate) fn unpinned_note(commit: &CommitHash) -> String {
    format!(
        "skyzfs-nodeb: commit {} is not head: read with no pin \
         (a sweep may take it; read it between two sweeps)",
        crate::hex(commit)
    )
}

#[cfg(test)]
mod tests {
    //! Design note §8, tests 1 and 2, on node B: a read paused across a
    //! retire (or a move of its ref) and two sweeps, then resumed; a
    //! pin that ran out; and the three plants of a reader: the expiry
    //! ignored, the commit opened before the pin, the compare a
    //! `CasRef` of head onto itself.

    use std::future::Future;
    use std::sync::Mutex;

    use super::*;
    use crate::keyed::Volume;
    use crate::map::{map_with, Kind, MapGot};
    use crate::{get_commit_with, get_ref_with, volume_id, Got, BLOCK, READ_CHUNK};
    use skynbd_engine::sweep::{sweep_volume, Open, SweepEnd, SweepParams};
    use skynbd_engine::{keys, Engine, EngineConfig};
    use skynbd_format::CommitKind;
    use skynbd_refs::{RefOp, TxnOutcome};
    use skynbd_store::MemoryStore;
    use skynbd_types::SnapId;
    use skyzfs_local::inplace::CommittedCut;
    use skyzfs_upload::gc::{ReaderRow, Roots, READER_PREFIX};
    use skyzfs_upload::publish::SnapRow;

    const SIZE: u64 = 1 << 20;

    /// A volume in a memory store, written by the engine as the uploader
    /// writes it.
    #[derive(Clone)]
    struct Vol {
        store: MemoryStore,
        refs: Refs<MemoryStore>,
        vol: VolumeId,
    }

    impl Vol {
        async fn new(name: &str, size: u64) -> Self {
            let store = MemoryStore::new();
            let refs = Arc::new(ObjectRefStore::new(store.clone()));
            let vol = volume_id(name);
            Engine::create_volume(
                store.clone(),
                Arc::clone(&refs),
                vol,
                size,
                EngineConfig::default(),
            )
            .await
            .expect("create");
            Self { store, refs, vol }
        }

        /// The writer: the engine opened at head, as the uploader holds
        /// it between commits.
        async fn writer(&self) -> Engine<MemoryStore, Refs<MemoryStore>> {
            Engine::open(
                self.store.clone(),
                Arc::clone(&self.refs),
                self.vol,
                EngineConfig::default(),
            )
            .await
            .expect("open at head")
        }

        /// Block 0 written with `byte` and committed: head's new commit.
        async fn commit(&self, byte: u8) -> CommitHash {
            let mut w = self.writer().await;
            w.write(0, &[byte; BLOCK]).expect("write");
            w.commit(CommitKind::Flush).await.expect("commit")
        }

        async fn transact(&self, ops: Vec<RefOp>) {
            let done = self.refs.transact(self.vol, ops).await.expect("transact");
            assert!(matches!(done, TxnOutcome::Committed), "{done:?}");
        }

        /// `snap/t` set to `commit` with its row, in one transaction, as
        /// the daemon's publish sets them.
        async fn publish(&self, commit: CommitHash) {
            let now = self.refs.get(self.vol, "snap/t").await.expect("get");
            let row = SnapRow {
                cut: CommittedCut {
                    state: [7; 16],
                    number: u64::from(commit[0]),
                    group: 1,
                },
                commit,
                snap: SnapId(ulid::Ulid::from(u128::from(commit[0]) + 1)),
                manifest_len: 1,
                manifest_hash: [0; 32],
            };
            self.transact(vec![
                RefOp::CasRef {
                    name: "snap/t".into(),
                    expected: now,
                    new_commit: Some(commit),
                },
                RefOp::MetaPut {
                    key: snap_row_key("t"),
                    value: row.encode(),
                },
            ])
            .await;
        }

        /// `snap/t` and its row gone with no look at its pins: the
        /// recorded window of a retire (M3 notes, L2).
        async fn retire(&self) {
            let now = self.refs.get(self.vol, "snap/t").await.expect("get");
            self.transact(vec![
                RefOp::CasRef {
                    name: "snap/t".into(),
                    expected: now,
                    new_commit: None,
                },
                RefOp::MetaDelete {
                    key: snap_row_key("t"),
                },
            ])
            .await;
        }

        /// A sweep with the daemon's roots, after the refs object was
        /// written again a few milliseconds later than every object, so
        /// that nothing is young.
        async fn sweep(&self) {
            std::thread::sleep(Duration::from_millis(5));
            self.transact(vec![RefOp::MetaPut {
                key: "test/touched".into(),
                value: vec![1],
            }])
            .await;
            let report = sweep_volume(
                &self.store,
                self.refs.as_ref(),
                self.vol,
                &skynbd_engine::Encryption::Plain,
                &Roots::default(),
                &SweepParams {
                    age_margin_ms: 0,
                    ..Default::default()
                },
                &Open,
            )
            .await
            .expect("the sweep");
            assert_eq!(report.ended, Some(SweepEnd::Done), "{report:?}");
        }

        /// Every reader's pin row.
        async fn readers(&self) -> Vec<ReaderRow> {
            let rows = self.refs.rows(self.vol).await.expect("the rows");
            rows.meta
                .iter()
                .filter(|(k, _)| k.starts_with(READER_PREFIX))
                .map(|(k, v)| ReaderRow::decode(v).unwrap_or_else(|| panic!("{k} reads")))
                .collect()
        }

        async fn has_commit(&self, c: &CommitHash) -> bool {
            self.store
                .exists(&keys::commit(self.vol, c))
                .await
                .expect("exists")
        }
    }

    type Fut = std::pin::Pin<Box<dyn Future<Output = ()>>>;

    /// A pause that runs `f` at each stage.
    struct Hook<F: FnMut(Stage) -> Fut>(F);

    impl<F: FnMut(Stage) -> Fut> Pause for Hook<F> {
        async fn at(&mut self, stage: Stage) {
            (self.0)(stage).await
        }
    }

    fn out_file(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "skyzfs-nodeb-pin-{name}-{}.img",
            std::process::id()
        ))
    }

    /// The image read: whether block 0 holds `byte` and the rest zeros.
    fn image_holds(out: &std::path::Path, byte: u8, size: u64) -> bool {
        let image = std::fs::read(out).unwrap_or_default();
        image.len() as u64 == size
            && image[..BLOCK].iter().all(|&b| b == byte)
            && image[BLOCK..].iter().all(|&b| b == 0)
    }

    fn plants(flag: u32) -> Reading {
        Reading {
            plants: GcPlants(flag),
            ..Reading::default()
        }
    }

    /// Test 2: `get --ref snap/t` pins the commit at its lookup, then is
    /// paused across a retire of `snap/t` (with no pin check), two moves
    /// of head and two sweeps; it resumes and reads every block. Its pin
    /// is the snapshot row's compare, its row names the commit, and it is
    /// let go at the end: the next sweep collects the commit.
    #[tokio::test]
    async fn a_paused_read_of_a_snapshot_reads_every_block_across_a_retire_and_two_sweeps() {
        let v = Vol::new("pin-paused", SIZE).await;
        let c1 = v.commit(1).await;
        v.publish(c1).await;
        v.commit(2).await;
        let seen = Arc::new(Mutex::new(None));
        let mut hook = Hook({
            let (v, seen) = (v.clone(), Arc::clone(&seen));
            move |stage| {
                let (v, seen) = (v.clone(), Arc::clone(&seen));
                Box::pin(async move {
                    if stage == Stage::Pinned {
                        let rows = v.readers().await;
                        *seen.lock().expect("lock") = Some(rows);
                        v.retire().await;
                        v.commit(3).await;
                        v.commit(4).await;
                        v.sweep().await;
                        v.sweep().await;
                    }
                }) as Fut
            }
        });
        let out = out_file("paused");
        let got = get_ref_with(
            v.store.clone(),
            Arc::clone(&v.refs),
            &Volume::plain(v.vol),
            "snap/t",
            out.to_str().expect("path"),
            &Reading::default(),
            &mut hook,
        )
        .await
        .expect("get");
        let whole = image_holds(&out, 1, SIZE);
        let _ = std::fs::remove_file(&out);
        assert_eq!(got, Got::Read(c1, SIZE));
        assert!(whole, "every block of snap/t as the pin found it");
        let rows = seen.lock().expect("lock").take().expect("paused");
        assert_eq!(
            rows.iter().map(|r| r.commits.clone()).collect::<Vec<_>>(),
            vec![vec![c1]],
            "one reader's pin, on the commit read"
        );
        assert!(v.readers().await.is_empty(), "the pin let go");
        assert!(v.has_commit(&c1).await);
        v.sweep().await;
        assert!(!v.has_commit(&c1).await, "only the pin kept it");
    }

    /// Test 2, the expiry: a pin that ran out while the reader was paused
    /// (a sweep past its expiry took the commit) makes the reader stop
    /// before it opens anything: an error of the rig's own (exit 2),
    /// never a read. Plant: the expiry ignored by the reader, which
    /// renews the row it still finds and reads on, into a false verdict
    /// of content not there.
    #[tokio::test]
    async fn a_reader_whose_pin_ran_out_stops_and_reads_nothing() {
        for plant in [0, GcPlants::READER_IGNORES_EXPIRY] {
            let stopped = reads_past_its_pin(plant).await;
            assert_eq!(stopped, plant == 0, "plant {plant:#x}");
        }
    }

    async fn reads_past_its_pin(plant: u32) -> bool {
        let v = Vol::new(&format!("pin-expired-{plant}"), SIZE).await;
        let c1 = v.commit(1).await;
        v.publish(c1).await;
        v.commit(2).await;
        let ttl = Duration::from_millis(300);
        let mut hook = Hook({
            let v = v.clone();
            move |stage| {
                let v = v.clone();
                Box::pin(async move {
                    if stage == Stage::Pinned {
                        v.retire().await;
                        v.commit(3).await;
                        v.commit(4).await;
                        tokio::time::sleep(ttl + Duration::from_millis(100)).await;
                        v.sweep().await;
                        assert!(!v.has_commit(&c1).await, "the expired pin keeps nothing");
                    }
                }) as Fut
            }
        });
        let out = out_file(&format!("expired-{plant}"));
        let _ = std::fs::remove_file(&out);
        let got = get_ref_with(
            v.store.clone(),
            Arc::clone(&v.refs),
            &Volume::plain(v.vol),
            "snap/t",
            out.to_str().expect("path"),
            &Reading {
                ttl,
                plants: GcPlants(plant),
            },
            &mut hook,
        )
        .await;
        let opened = out.exists();
        let _ = std::fs::remove_file(&out);
        assert!(v.readers().await.is_empty(), "the pin let go");
        matches!(&got, Err(e) if e.contains("pin")) && !opened
    }

    /// Test 2, the plant of a reader that opens before its pin: `snap/t`
    /// is published again on another commit while the reader is between
    /// its lookup and its pin, and two sweeps take the commit it looked
    /// up. The reader's compare fails, it looks up again, pins the new
    /// commit and reads it whole. Plant: the commit opened at the first
    /// lookup, before the pin, and read whatever the pin then holds.
    #[tokio::test]
    async fn a_reader_that_opens_before_its_pin_is_caught() {
        for plant in [0, GcPlants::READER_OPENS_BEFORE_PIN] {
            let whole = reads_after_a_move(plant).await;
            assert_eq!(whole, plant == 0, "plant {plant:#x}");
        }
    }

    async fn reads_after_a_move(plant: u32) -> bool {
        let v = Vol::new(&format!("pin-early-{plant}"), SIZE).await;
        let c1 = v.commit(1).await;
        v.publish(c1).await;
        v.commit(2).await;
        let moved = Arc::new(Mutex::new(None));
        let mut hook = Hook({
            let (v, moved) = (v.clone(), Arc::clone(&moved));
            move |stage| {
                let (v, moved) = (v.clone(), Arc::clone(&moved));
                Box::pin(async move {
                    if stage == Stage::LookedUp(0) {
                        let cx = v.commit(5).await;
                        v.publish(cx).await;
                        v.commit(6).await;
                        v.commit(7).await;
                        v.sweep().await;
                        v.sweep().await;
                        assert!(!v.has_commit(&c1).await, "no pin held it yet");
                        *moved.lock().expect("lock") = Some(cx);
                    }
                }) as Fut
            }
        });
        let out = out_file(&format!("early-{plant}"));
        let got = get_ref_with(
            v.store.clone(),
            Arc::clone(&v.refs),
            &Volume::plain(v.vol),
            "snap/t",
            out.to_str().expect("path"),
            &plants(plant),
            &mut hook,
        )
        .await;
        let cx = moved.lock().expect("lock").take().expect("moved");
        let whole = image_holds(&out, 5, SIZE);
        let _ = std::fs::remove_file(&out);
        matches!(got, Ok(Got::Read(c, SIZE)) if c == cx) && whole
    }

    /// B3 of the review of #308, on node B: a read of head pins it by
    /// the cut row's compare (here its absence: a volume with no row)
    /// and leaves head's generation alone, so the writer's next commit
    /// lands. Plant: the compare a `CasRef` of head onto itself, which
    /// bumps the generation and fails that commit.
    #[tokio::test]
    async fn a_read_of_head_leaves_the_writers_next_commit_alone() {
        for plant in [0, GcPlants::PIN_BY_SELF_SWAP] {
            let v = Vol::new(&format!("pin-swap-{plant}"), SIZE).await;
            let c1 = v.commit(1).await;
            let mut writer = v.writer().await;
            let out = out_file(&format!("swap-{plant}"));
            let got = get_ref_with(
                v.store.clone(),
                Arc::clone(&v.refs),
                &Volume::plain(v.vol),
                "head",
                out.to_str().expect("path"),
                &plants(plant),
                &mut NoPause,
            )
            .await
            .expect("get");
            let _ = std::fs::remove_file(&out);
            assert_eq!(got, Got::Read(c1, SIZE));
            writer.write(0, &[9; BLOCK]).expect("write");
            let landed = writer.commit(CommitKind::Flush).await.is_ok();
            assert_eq!(landed, plant == 0, "plant {plant:#x}");
        }
    }

    /// The renewal: a read longer than the time to live renews its pin
    /// when a third or less is left, and reads every chunk; each renewal
    /// writes the row with a later expiry.
    #[tokio::test(start_paused = true)]
    async fn a_long_read_renews_its_pin() {
        let v = Vol::new("pin-renew", 3 * READ_CHUNK).await;
        let c1 = v.commit(1).await;
        let ttl = Duration::from_secs(30);
        let expiries = Arc::new(Mutex::new(vec![]));
        let mut hook = Hook({
            let (v, expiries) = (v.clone(), Arc::clone(&expiries));
            move |stage| {
                let (v, expiries) = (v.clone(), Arc::clone(&expiries));
                Box::pin(async move {
                    if let Stage::Chunk(at) = stage {
                        let rows = v.readers().await;
                        expiries
                            .lock()
                            .expect("lock")
                            .extend(rows.iter().map(|r| r.expires_ms));
                        if at > 0 {
                            // Two thirds of the time to live and more,
                            // twice: past it, unless renewed.
                            std::thread::sleep(Duration::from_millis(5));
                            tokio::time::advance(ttl * 2 / 3 + Duration::from_secs(1)).await;
                        }
                    }
                }) as Fut
            }
        });
        let out = out_file("renew");
        let got = get_ref_with(
            v.store.clone(),
            Arc::clone(&v.refs),
            &Volume::plain(v.vol),
            "head",
            out.to_str().expect("path"),
            &Reading {
                ttl,
                ..Reading::default()
            },
            &mut hook,
        )
        .await;
        let whole = image_holds(&out, 1, 3 * READ_CHUNK);
        let _ = std::fs::remove_file(&out);
        assert_eq!(got, Ok(Got::Read(c1, 3 * READ_CHUNK)));
        assert!(whole);
        let e = expiries.lock().expect("lock").clone();
        assert_eq!(e.len(), 3, "one pin seen at each chunk: {e:?}");
        assert!(
            e[0] == e[1] && e[1] < e[2],
            "renewed once, after the first advance: {e:?}"
        );
    }

    /// `get --commit` of head pins it (the cut row's compare) and reads
    /// it whole across two moves of head and two sweeps; of a commit that
    /// is not head, it takes no pin and reads as before.
    #[tokio::test]
    async fn a_read_by_hash_pins_head_and_not_an_older_commit() {
        let v = Vol::new("pin-hash", SIZE).await;
        let c1 = v.commit(1).await;
        let c2 = v.commit(2).await;
        let seen = Arc::new(Mutex::new(vec![]));
        let mut hook = Hook({
            let (v, seen) = (v.clone(), Arc::clone(&seen));
            move |stage| {
                let (v, seen) = (v.clone(), Arc::clone(&seen));
                Box::pin(async move {
                    if stage == Stage::Pinned {
                        let rows = v.readers().await;
                        seen.lock()
                            .expect("lock")
                            .push(rows.into_iter().map(|r| r.commits).collect::<Vec<_>>());
                    }
                }) as Fut
            }
        });
        let out = out_file("hash");
        let path = out.to_str().expect("path");
        let older = get_commit_with(
            v.store.clone(),
            Arc::clone(&v.refs),
            &Volume::plain(v.vol),
            c1,
            path,
            &Reading::default(),
            &mut hook,
        )
        .await;
        assert_eq!(older, Ok(Got::Read(c1, SIZE)));
        assert!(image_holds(&out, 1, SIZE));
        let mut moves = Hook({
            let (v, seen) = (v.clone(), Arc::clone(&seen));
            move |stage| {
                let (v, seen) = (v.clone(), Arc::clone(&seen));
                Box::pin(async move {
                    if stage == Stage::Pinned {
                        let rows = v.readers().await;
                        seen.lock()
                            .expect("lock")
                            .push(rows.into_iter().map(|r| r.commits).collect::<Vec<_>>());
                        v.commit(3).await;
                        v.commit(4).await;
                        v.sweep().await;
                        v.sweep().await;
                    }
                }) as Fut
            }
        });
        let head = get_commit_with(
            v.store.clone(),
            Arc::clone(&v.refs),
            &Volume::plain(v.vol),
            c2,
            path,
            &Reading::default(),
            &mut moves,
        )
        .await;
        let whole = image_holds(&out, 2, SIZE);
        let _ = std::fs::remove_file(&out);
        assert_eq!(head, Ok(Got::Read(c2, SIZE)));
        assert!(whole);
        assert_eq!(
            seen.lock().expect("lock").clone(),
            vec![vec![], vec![vec![c2]]],
            "no pin on the older commit, one on head"
        );
        assert!(v.readers().await.is_empty(), "the pin let go");
        assert!(!v.has_commit(&c1).await, "the older commit was swept");
    }

    /// M4.T0's read-back: `map` of head pins N-1 and N (the cut row's
    /// compare), and is paused across two moves of head and two sweeps:
    /// both trees are still there and the map is whole. Its pin is let
    /// go at the end, and the next sweep collects both.
    #[tokio::test]
    async fn a_paused_map_of_head_pins_it_and_its_parent() {
        let v = Vol::new("pin-map", SIZE).await;
        let c1 = v.commit(1).await;
        let c2 = v.commit(2).await;
        let seen = Arc::new(Mutex::new(None));
        let mut hook = Hook({
            let (v, seen) = (v.clone(), Arc::clone(&seen));
            move |stage| {
                let (v, seen) = (v.clone(), Arc::clone(&seen));
                Box::pin(async move {
                    if stage == Stage::Pinned {
                        let rows = v.readers().await;
                        *seen.lock().expect("lock") =
                            Some(rows.into_iter().map(|r| r.commits).collect::<Vec<_>>());
                        v.commit(3).await;
                        v.commit(4).await;
                        v.sweep().await;
                        v.sweep().await;
                    }
                }) as Fut
            }
        });
        let got = map_with(
            &v.store,
            &v.refs,
            &Volume::plain(v.vol),
            c2,
            &Reading::default(),
            &mut hook,
        )
        .await
        .expect("map");
        let MapGot::Map(m) = got else {
            panic!("{got:?}");
        };
        assert_eq!(m.parent, Some(c1));
        assert_eq!(m.runs, vec![(0, BLOCK as u64, Kind::Data)]);
        assert_eq!(
            seen.lock().expect("lock").take(),
            Some(vec![vec![c1, c2]]),
            "one pin, on N-1 and N"
        );
        assert!(v.readers().await.is_empty(), "the pin let go");
        v.sweep().await;
        assert!(!v.has_commit(&c1).await && !v.has_commit(&c2).await);
    }

    /// `map` of a commit that is not head takes no pin and maps it as
    /// before; `map` of head with the plant of a `CasRef` of head onto
    /// itself fails the writer's next commit, and without it does not.
    #[tokio::test]
    async fn map_pins_only_head_and_leaves_the_writers_next_commit_alone() {
        for plant in [0, GcPlants::PIN_BY_SELF_SWAP] {
            let v = Vol::new(&format!("pin-map-swap-{plant}"), SIZE).await;
            let c1 = v.commit(1).await;
            let c2 = v.commit(2).await;
            let mut writer = v.writer().await;
            let pinned = Arc::new(Mutex::new(vec![]));
            let mut hook = Hook({
                let (v, pinned) = (v.clone(), Arc::clone(&pinned));
                move |stage| {
                    let (v, pinned) = (v.clone(), Arc::clone(&pinned));
                    Box::pin(async move {
                        if stage == Stage::Pinned {
                            let n = v.readers().await.len();
                            pinned.lock().expect("lock").push(n);
                        }
                    }) as Fut
                }
            });
            for c in [c1, c2] {
                let got = map_with(
                    &v.store,
                    &v.refs,
                    &Volume::plain(v.vol),
                    c,
                    &plants(plant),
                    &mut hook,
                )
                .await
                .expect("map");
                assert!(matches!(got, MapGot::Map(_)), "{got:?}");
            }
            assert_eq!(pinned.lock().expect("lock").clone(), vec![0, 1]);
            writer.write(0, &[9; BLOCK]).expect("write");
            let landed = writer.commit(CommitKind::Flush).await.is_ok();
            assert_eq!(landed, plant == 0, "plant {plant:#x}");
        }
    }
}
