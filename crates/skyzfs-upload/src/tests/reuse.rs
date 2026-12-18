//! D-T15 of the daemon's encryption plan (M4.5f step f3, decision Q10
//! (b)): a segment id found reused on an encrypted volume. A store
//! answers a segment's conditional PUT with another object at its key
//! (412, and other bytes read back): the driver drops its engine and
//! redoes the cut under new ids, which commits; a second in a row on the
//! same cut stops the uploads, with their words. A plain volume PUTs its
//! segments unconditionally, and is unchanged. The plant P-D6
//! `reused-id-retried` (the driver keeping its engine, as before) is
//! caught by the first. In the crate's tests since M4.5f step f4, so that
//! the plant is set on the test's thread and no build that serves can set
//! it (the daemon plan's §5.2).

use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;

use skynbd_engine::{keys, Encryption, Engine, EngineConfig};
use skynbd_format::{NewSuperblock, Superblock};
use skynbd_refs::{ActingRefStore, ObjectRefStore, RefExpectation};
use skynbd_store::{MemoryStore, ObjectStore, Precondition, StoreError};
use skynbd_types::VolumeId;
use skyzfs_crypt::{
    make_passphrase_slot, CryptError, FrameSize, Kdf, KeyId, LineageKey, Passphrase, Slot,
    SlotParams, SlotPosition, Suite, VolumeKey, KDF_OUT_LEN, SALT_LEN, SLOT_POSITIONS,
};
use skyzfs_upload::lease::Keeper;
use skyzfs_upload::uploader::{State, Uploader};
use skyzfs_upload::{Doing, Driver, EngineRemote, RemoteError, Step};

use super::common::*;
use crate::plant::{plant, Plant};

const HOLDER: &str = "node-a";
const TTL: u64 = 30_000;

/// Object storage that plants another object at the key of the next
/// `left` segments PUT conditionally, just before their PUT: what a
/// segment id drawn twice looks like to the engine. It records the
/// segments' keys so planted.
#[derive(Clone, Default)]
struct Colliding {
    inner: MemoryStore,
    left: Arc<Mutex<usize>>,
    planted: Arc<Mutex<Vec<String>>>,
    conditional: Arc<AtomicUsize>,
}

impl Colliding {
    fn collide(&self, count: usize) {
        *self.left.lock().expect("the count") = count;
    }

    fn planted(&self) -> Vec<String> {
        self.planted.lock().expect("the keys").clone()
    }
}

#[async_trait::async_trait]
impl ObjectStore for Colliding {
    async fn put(&self, key: &str, data: Bytes) -> Result<(), StoreError> {
        self.inner.put(key, data).await
    }
    async fn get(&self, key: &str, range: Option<Range<u64>>) -> Result<Bytes, StoreError> {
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
        self.inner.get_versioned(key).await
    }
    async fn put_if(
        &self,
        key: &str,
        data: Bytes,
        pre: Precondition,
    ) -> Result<String, StoreError> {
        if key.contains("/seg/") {
            self.conditional.fetch_add(1, Ordering::SeqCst);
            let take = {
                let mut left = self.left.lock().expect("the count");
                let take = *left > 0;
                *left = left.saturating_sub(1);
                take
            };
            if take {
                self.inner
                    .put(key, Bytes::from_static(b"another writer's object"))
                    .await?;
                self.planted.lock().expect("the keys").push(key.to_string());
            }
        }
        self.inner.put_if(key, data, pre).await
    }
}

type Refs = Arc<ObjectRefStore<Colliding>>;

/// A stand-in KDF (BLAKE3 of the passphrase and the salt): the slot of
/// the test volume's superblock is made with it, never opened.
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

/// The volume in object storage, encrypted or plain, on a [`Colliding`]
/// store.
struct Volume {
    store: Colliding,
    vol: VolumeId,
    key: Option<Arc<LineageKey>>,
}

impl Volume {
    fn encryption(&self) -> Encryption {
        match &self.key {
            Some(key) => Encryption::Sealed(Arc::clone(key)),
            None => Encryption::Plain,
        }
    }

    fn cfg(&self) -> EngineConfig {
        EngineConfig {
            encryption: self.encryption(),
            ..cfg()
        }
    }

    fn refs(&self) -> Refs {
        Arc::new(ObjectRefStore::expecting(
            self.store.clone(),
            self.key.clone(),
        ))
    }

    fn remote(&self) -> EngineRemote<Colliding, Refs> {
        EngineRemote::new(self.store.clone(), self.refs(), self.vol, self.cfg())
    }

    /// The volume at head, as a reader with the key reads it.
    async fn content(&self) -> Option<Vec<u8>> {
        let engine = Engine::open(self.store.clone(), self.refs(), self.vol, self.cfg())
            .await
            .ok()?;
        engine.head_group()?;
        engine.read(0, SIZE).await.ok()
    }
}

/// An encrypted volume of [`SIZE`] (or a plain one, `sealed` false) made
/// as `skyzfsd create` makes one: its superblock at `sb/0`, then the
/// volume.
async fn made(vol: VolumeId, sealed: bool) -> Volume {
    let store = Colliding::default();
    if !sealed {
        let refs = Arc::new(ObjectRefStore::new(store.clone()));
        Engine::create_volume(store.clone(), refs, vol, SIZE, cfg())
            .await
            .expect("the plain volume");
        return Volume {
            store,
            vol,
            key: None,
        };
    }
    let key = Arc::new(LineageKey::new(
        VolumeKey::from_bytes(&core::array::from_fn(|i| 7 + i as u8)),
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
            SlotPosition::new(0).expect("a position"),
            SlotParams::DEFAULT,
        )
        .expect("a slot"),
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
    .expect("the superblock");
    store
        .put(&keys::superblock(vol, 0), sb.clone().into())
        .await
        .expect("sb/0");
    let volume = Volume {
        store,
        vol,
        key: Some(key),
    };
    Engine::create_reserved(volume.store.clone(), volume.refs(), vol, &sb, volume.cfg())
        .await
        .expect("the encrypted volume");
    volume
}

/// The driver's steps until it is idle, stopped, or `limit` steps have
/// gone: each step's result.
async fn steps<L: skyzfs_upload::Local, R: skyzfs_upload::Remote>(
    up: &mut Driver<L, R>,
    limit: usize,
) -> Vec<Result<Step, RemoteError>> {
    let mut steps = Vec::new();
    for _ in 0..limit {
        let step = up.step().await;
        let done = step == Ok(Step::Idle) || up.doing() == Doing::Stopped;
        steps.push(step);
        if done {
            break;
        }
    }
    steps
}

fn reused(steps: &[Result<Step, RemoteError>]) -> usize {
    steps
        .iter()
        .filter(|s| matches!(s, Err(RemoteError::SegmentIdReused(_))))
        .count()
}

/// The first case: one segment id found reused. The cut is redone under
/// new ids and committed, with the content at its instant, and counted
/// once. With `planted`, the plant P-D6.
async fn check_one_reuse_is_redone(planted: bool) -> Result<(), String> {
    let mut fx = Fixture::new(151).await;
    let mut store = fx.start();
    for block in 10..20 {
        fx.write(&mut store, block, block as u8);
    }
    fx.group(&mut store, 7);
    let volume = made(fx.vol, true).await;
    volume.store.collide(1);
    let mut up = Driver::with_slices(store, volume.remote(), 8);
    let _planted = planted.then(|| plant(Plant::ReusedIdRetried));
    let steps = steps(&mut up, 200).await;
    let planted_keys = volume.store.planted();
    if reused(&steps) != 1 {
        return Err(format!(
            "{} reuses reported, not 1: {:?}",
            reused(&steps),
            steps.iter().rev().take(4).collect::<Vec<_>>()
        ));
    }
    let uploaded = steps
        .iter()
        .filter(|s| matches!(s, Ok(Step::Uploaded { number: 1, .. })))
        .count();
    if uploaded != 1 {
        return Err(format!(
            "the cut was not committed after its redo ({} steps, the last {:?})",
            steps.len(),
            steps.last()
        ));
    }
    let figures = up.figures();
    if figures.segment_id_reused != 1 || figures.uploaded != 1 {
        return Err(format!(
            "segment_id_reused {}, uploaded {}",
            figures.segment_id_reused, figures.uploaded
        ));
    }
    if up.doing() == Doing::Stopped {
        return Err("the driver stopped at one reuse".into());
    }
    match volume.content().await {
        Some(content) if Some(&content) == fx.at.get(&7) => {}
        Some(content) => {
            return Err(format!(
                "head is not the cut: {}",
                differing(&content, &fx.at[&7])
            ))
        }
        None => return Err("no head of a group".into()),
    }
    // The planted object is still at its key: the redo PUT its segments
    // under other ids.
    let [planted_key] = planted_keys.as_slice() else {
        return Err(format!("planted {planted_keys:?}"));
    };
    let held = volume
        .store
        .inner
        .get(planted_key, None)
        .await
        .map_err(|e| e.to_string())?;
    if held.as_ref() != b"another writer's object" {
        return Err("the object at the reused id was overwritten".into());
    }
    Ok(())
}

/// D-T15, (b) of Q10: one reuse redoes the cut, which commits.
#[tokio::test]
async fn a_reused_segment_id_redoes_the_cut() {
    check_one_reuse_is_redone(false).await.expect("redone");
}

/// D-T15: a reuse on the redo too, the second in a row on the same cut,
/// stops the driver, and nothing is committed; the uploader says why and
/// stops its publishes.
#[tokio::test(start_paused = true)]
async fn a_second_reuse_in_a_row_stops_the_uploads() {
    let mut fx = Fixture::new(152).await;
    let mut store = fx.start();
    fx.write(&mut store, 10, 0x10);
    fx.group(&mut store, 7);
    let volume = made(fx.vol, true).await;
    volume.store.collide(2);
    let mut up = Driver::with_slices(store, volume.remote(), 8);
    let steps = steps(&mut up, 200).await;
    assert_eq!(reused(&steps), 2, "{steps:?}");
    assert_eq!(up.doing(), Doing::Stopped);
    assert_eq!(up.figures().segment_id_reused, 2);
    assert_eq!(up.figures().uploaded, 0);
    assert_eq!(up.reused_on(), Some(1));
    assert_eq!(volume.content().await, None, "nothing committed");
    assert_eq!(up.step().await, Ok(Step::Idle), "stopped for good");
    assert_eq!(volume.store.planted().len(), 2);

    // The uploader over the same: its state says why.
    let mut fx = Fixture::new(153).await;
    let mut store = fx.start();
    fx.write(&mut store, 10, 0x10);
    fx.group(&mut store, 7);
    let shared = Arc::new(made(fx.vol, true).await);
    shared.store.collide(2);
    let refs = shared.refs();
    let keeper = Keeper::new(Arc::clone(&refs), fx.vol, HOLDER, TTL).expecting(
        RefExpectation::of_key(shared.key.as_deref().expect("a key")),
    );
    let make = {
        let shared = Arc::clone(&shared);
        move |epoch| {
            let acting = Arc::new(ActingRefStore::new(Arc::clone(&refs), HOLDER, epoch));
            EngineRemote::new(shared.store.clone(), acting, shared.vol, shared.cfg())
        }
    };
    let mut up = Uploader::with_slices(store, keeper, make, 8);
    let mut states = Vec::new();
    for _ in 0..200 {
        let wait = up.turn().await;
        let state = up.shown().state;
        states.push(state.clone());
        if matches!(state, State::Stopped(_) | State::Idle) {
            break;
        }
        tokio::time::advance(wait.min(Duration::from_secs(60))).await;
    }
    match states.last() {
        Some(State::Stopped(why)) => assert!(
            why.contains("reused") && why.contains("twice in a row on cut 1"),
            "{why}"
        ),
        other => panic!("not stopped: {other:?}"),
    }
    assert_eq!(up.shown().figures.segment_id_reused, 2);
    assert!(up.publishing().stopped(), "the publishes stop too");
}

/// D-T15: a plain volume PUTs its segments with no condition, so no
/// reuse is found, and the cut goes up as before.
#[tokio::test]
async fn a_plain_volume_finds_no_reuse() {
    let mut fx = Fixture::new(154).await;
    let mut store = fx.start();
    fx.write(&mut store, 10, 0x10);
    fx.group(&mut store, 7);
    let volume = made(fx.vol, false).await;
    volume.store.collide(1);
    let mut up = Driver::with_slices(store, volume.remote(), 8);
    let steps = steps(&mut up, 200).await;
    assert_eq!(reused(&steps), 0);
    assert_eq!(up.figures().segment_id_reused, 0);
    assert_eq!(up.figures().uploaded, 1);
    assert_eq!(volume.store.conditional.load(Ordering::SeqCst), 0);
    assert!(volume.store.planted().is_empty());
    assert_eq!(volume.content().await.as_ref(), fx.at.get(&7));
}

/// P-D6 `reused-id-retried`, caught by D-T15: a driver that keeps its
/// engine after a reused id PUTs the same id again and again, and the cut
/// is never committed.
#[tokio::test]
async fn p_d6_reused_id_retried_is_caught_by_d_t15() {
    match check_one_reuse_is_redone(true).await {
        Err(why) => assert!(why.contains("reuses reported, not 1"), "{why}"),
        Ok(()) => panic!("P-D6 was not caught"),
    }
}
