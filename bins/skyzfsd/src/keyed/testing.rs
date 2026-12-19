//! What the tests of step f7 share (D-T16's clone and delete halves,
//! D-T18): a stand-in KDF that can be slower than a limit, an encrypted
//! volume's superblock and passphrase file, the steps of a node whose
//! object storage is a store in memory, and a store that counts what it
//! is asked.

use std::ops::Range;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use skynbd_format::{NewSuperblock, Superblock};
use skynbd_store::{ObjectStore, Precondition};
use skynbd_types::VolumeId;
use skyzfs_crypt::{
    make_passphrase_slot, CryptError, FrameSize, Kdf, KeyId, LineageKey, Passphrase, Slot,
    SlotParams, SlotPosition, Suite, VolumeKey, KDF_OUT_LEN, SALT_LEN, SLOT_POSITIONS,
};

use crate::cli::KeyOptions;
use crate::remote::Remote;
use crate::start::{Step, Steps};

/// The passphrase of the tests' volumes.
pub(crate) const PASSPHRASE: &[u8] = b"skyzfs-f7-the-passphrase";

/// The stand-in KDF: BLAKE3 in XOF mode over the passphrase, the salt
/// and the parameters, after `delay`; its runs counted.
#[derive(Debug, Default)]
pub(crate) struct Stub {
    /// How long each run takes.
    pub(crate) delay: Duration,
    /// The runs.
    pub(crate) runs: AtomicU64,
}

impl Stub {
    /// A stand-in that takes `delay` a run.
    pub(crate) fn slow(delay: Duration) -> Self {
        Self {
            delay,
            runs: AtomicU64::new(0),
        }
    }

    /// Its runs so far.
    pub(crate) fn ran(&self) -> u64 {
        self.runs.load(Ordering::SeqCst)
    }
}

impl Kdf for Stub {
    fn derive(
        &self,
        passphrase: &Passphrase,
        salt: &[u8; SALT_LEN],
        params: SlotParams,
        out: &mut [u8; KDF_OUT_LEN],
    ) -> Result<(), CryptError> {
        std::thread::sleep(self.delay);
        self.runs.fetch_add(1, Ordering::SeqCst);
        let mut h = blake3::Hasher::new();
        h.update(passphrase.as_bytes());
        h.update(salt);
        h.update(&params.m_kib.to_be_bytes());
        h.update(&params.t.to_be_bytes());
        h.update(&params.p.to_be_bytes());
        h.finalize_xof().fill(out);
        Ok(())
    }
}

/// The key of the lineage `lineage` with volume key bytes `vk`.
pub(crate) fn key_of(vk: u8, lineage: VolumeId) -> LineageKey {
    LineageKey::new(
        VolumeKey::from_bytes(&[vk; 32]),
        lineage.0.to_bytes(),
        KeyId(1),
        Suite::One,
        FrameSize::K64,
    )
}

/// The superblock of `vol` (`size` bytes, shards of `shard_bytes`)
/// under `key`, with a slot for [`PASSPHRASE`] at position 0 made with
/// the stand-in KDF at the floor's parameters.
pub(crate) fn superblock(key: &LineageKey, vol: VolumeId, size: u64, shard_bytes: u64) -> Vec<u8> {
    let slot = make_passphrase_slot(
        &Stub::default(),
        &Passphrase::new(PASSPHRASE.to_vec()),
        key,
        SlotPosition::new(0).expect("a position"),
        SlotParams::FLOOR,
    )
    .expect("a slot");
    let mut slots: [Option<Slot>; SLOT_POSITIONS] = Default::default();
    slots[0] = Some(slot);
    NewSuperblock {
        plain: Superblock {
            vol_id: vol,
            size,
            format_major: 1,
            created_at_ms: 1_753_000_000_000,
            shard_bytes,
        },
        generation: 1,
        slots,
    }
    .encode(key, vol)
    .expect("a superblock")
}

/// The passphrase file `pass` in `dir` (mode 0600, [`PASSPHRASE`] and a
/// newline), and the key's options that read it, the KDF lock in
/// `dir/lock`.
pub(crate) fn options(dir: &Path) -> KeyOptions {
    use std::os::unix::fs::PermissionsExt;
    let pass = dir.join("pass");
    let mut bytes = PASSPHRASE.to_vec();
    bytes.push(b'\n');
    std::fs::write(&pass, bytes).expect("the passphrase file");
    std::fs::set_permissions(&pass, std::fs::Permissions::from_mode(0o600)).expect("its mode");
    KeyOptions {
        source: Some(skyzfs_keys::Source::File(pass)),
        slot: None,
        lock: skyzfs_keys::LockConfig::new(Some(dir.join("lock")), Some(5)).expect("a lock"),
    }
}

/// The steps of a node whose object storage is `store`: `sb/0` read from
/// it, each read counted; nothing made not dumpable, memory not locked.
pub(crate) struct Bucket<S> {
    /// The store.
    pub(crate) store: S,
    /// The `sb/0` read, by the volume's name.
    pub(crate) asked: Vec<String>,
    /// What was said.
    pub(crate) said: Vec<String>,
    /// Whether the process was made not dumpable (asked).
    pub(crate) not_dumpable: bool,
}

impl<S> Bucket<S> {
    /// The steps over `store`.
    pub(crate) fn new(store: S) -> Self {
        Self {
            store,
            asked: Vec::new(),
            said: Vec::new(),
            not_dumpable: false,
        }
    }
}

impl<S: ObjectStore> Steps for Bucket<S> {
    fn not_dumpable(&mut self) -> std::io::Result<()> {
        self.not_dumpable = true;
        Ok(())
    }

    fn superblock(&mut self, remote: &Remote) -> Result<Option<Vec<u8>>, String> {
        self.asked.push(remote.name.clone());
        let key = skynbd_engine::keys::superblock(remote.id, 0);
        let got = crate::upload::runtime()
            .map_err(|e| e.to_string())?
            .block_on(async { self.store.get(&key, None).await })
            .map_err(|e| e.to_string())?;
        match got {
            Ok(bytes) => Ok(Some(bytes.to_vec())),
            Err(skynbd_store::StoreError::NotFound(_)) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn lock_all_memory(&mut self) -> std::io::Result<()> {
        Ok(())
    }

    fn done(&mut self, _: Step) {}

    fn say(&mut self, line: &str) {
        self.said.push(line.to_owned());
    }
}

/// A store that counts every request made of it.
#[derive(Clone)]
pub(crate) struct Counting<S> {
    /// The store asked.
    pub(crate) inner: S,
    /// The requests.
    pub(crate) requests: Arc<AtomicU64>,
}

impl<S> Counting<S> {
    /// `inner`, counted from 0.
    pub(crate) fn new(inner: S) -> Self {
        Self {
            inner,
            requests: Arc::new(AtomicU64::new(0)),
        }
    }

    /// The requests so far.
    pub(crate) fn asked(&self) -> u64 {
        self.requests.load(Ordering::SeqCst)
    }

    fn count(&self) {
        self.requests.fetch_add(1, Ordering::SeqCst);
    }
}

#[async_trait::async_trait]
impl<S: ObjectStore> ObjectStore for Counting<S> {
    async fn put(&self, key: &str, data: Bytes) -> skynbd_store::Result<()> {
        self.count();
        self.inner.put(key, data).await
    }

    async fn get(&self, key: &str, range: Option<Range<u64>>) -> skynbd_store::Result<Bytes> {
        self.count();
        self.inner.get(key, range).await
    }

    async fn exists(&self, key: &str) -> skynbd_store::Result<bool> {
        self.count();
        self.inner.exists(key).await
    }

    async fn list(&self, prefix: &str) -> skynbd_store::Result<Vec<String>> {
        self.count();
        self.inner.list(prefix).await
    }

    async fn delete(&self, key: &str) -> skynbd_store::Result<()> {
        self.count();
        self.inner.delete(key).await
    }

    async fn get_versioned(&self, key: &str) -> skynbd_store::Result<(Bytes, String)> {
        self.count();
        self.inner.get_versioned(key).await
    }

    async fn put_if(
        &self,
        key: &str,
        data: Bytes,
        pre: Precondition,
    ) -> skynbd_store::Result<String> {
        self.count();
        self.inner.put_if(key, data, pre).await
    }
}

/// An encrypted volume in a store in memory, made as `create` makes one
/// (its `sb/0` reserved, then made under its key), of its own lineage.
pub(crate) struct SealedVolume {
    /// The bucket.
    pub(crate) store: Arc<skynbd_store::MemoryStore>,
    /// The volume's key.
    pub(crate) key: Arc<LineageKey>,
    /// Its place, version 2, pinning the key.
    pub(crate) remote: Remote,
    /// Its size in bytes.
    pub(crate) size: u64,
}

impl SealedVolume {
    /// The volume `name` of `size` bytes at the tests' endpoint, under the
    /// key with bytes `vk`, in `store`.
    pub(crate) fn new(
        store: Arc<skynbd_store::MemoryStore>,
        name: &str,
        size: u64,
        vk: u8,
    ) -> SealedVolume {
        let plain = Remote::new("http://127.0.0.1:9000", "volumes", name).expect("a place");
        let key = Arc::new(key_of(vk, plain.id));
        let remote = plain.encrypted(crate::keyed::pinned(&key).expect("pinned"));
        let made = SealedVolume {
            store,
            key,
            remote,
            size,
        };
        let sb = superblock(&made.key, made.remote.id, size, crate::upload::SHARD_BYTES);
        made.block_on(async {
            let there = crate::upload::reserve_sealed(&*made.store, made.remote.id, &sb, &made.key)
                .await
                .expect("reserved");
            crate::upload::make_sealed(
                Arc::clone(&made.store),
                made.refs(),
                &made.remote,
                &there,
                &made.key,
            )
            .await
            .expect("made");
        });
        made
    }

    /// `future` on a runtime of its own.
    pub(crate) fn block_on<T>(&self, future: impl std::future::Future<Output = T>) -> T {
        crate::upload::runtime()
            .expect("a runtime")
            .block_on(future)
            .expect("the runtime runs")
    }

    /// Its refs, sealed under its key.
    pub(crate) fn refs(&self) -> Arc<skynbd_refs::ObjectRefStore<Arc<skynbd_store::MemoryStore>>> {
        Arc::new(skynbd_refs::ObjectRefStore::sealed(
            Arc::clone(&self.store),
            Arc::clone(&self.key),
        ))
    }

    /// Write a block of `byte` at 0 and half the size, commit it with
    /// group `group`, and give the commit.
    pub(crate) fn write(&self, group: u64, byte: u8) -> skynbd_types::CommitHash {
        self.block_on(async {
            let mut engine = skynbd_engine::Engine::open(
                Arc::clone(&self.store),
                self.refs(),
                self.remote.id,
                crate::upload::engine_config(
                    0,
                    skynbd_engine::Encryption::Sealed(Arc::clone(&self.key)),
                ),
            )
            .await
            .expect("the volume");
            engine.write(0, &[byte; 4096]).expect("a write");
            engine.write(self.size / 2, &[byte; 8192]).expect("a write");
            engine.set_group(Some(group));
            engine
                .commit(skynbd_format::CommitKind::Flush)
                .await
                .expect("a commit");
            engine.head_commit_hash()
        })
    }

    /// Head as the refs hold it now.
    pub(crate) fn head(&self, vol: VolumeId) -> Option<skynbd_types::CommitHash> {
        use skynbd_refs::RefStore as _;
        self.block_on(self.refs().get(vol, "head"))
            .expect("read")
            .map(|head| head.commit)
    }
}
