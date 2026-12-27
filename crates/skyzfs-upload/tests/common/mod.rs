//! The fixture of the uploader's tests: a volume of 1 MiB on the
//! simulated disk, whose store holds cuts made as a pool makes them; the
//! volume's content at each cut's instant; and the volume in object
//! storage behind a store that can die at any operation.
//!
//! The simulated disk of [`Fixture::new`] cannot say where its files'
//! holes are, so a whole cut reads every block of the volume, as before
//! M2.4e; that of [`Fixture::sparse`] can, so a whole cut reads only what
//! was written since its state began, and its holes go up as zeros.
//!
//! The volume's four labels have their rings at 128, 384, 640 and
//! 896 KiB. A group's uberblock is written to the four, one 4 KiB slot
//! each with its label checksum, then a flush: the cut of that group
//! ([`Fixture::group`]).

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::io;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use bytes::Bytes;

use skynbd_engine::{fsck, Engine, EngineConfig};
use skynbd_refs::{ObjectRefStore, RefOp, RefStore};
use skynbd_store::{
    FaultOp, FaultStore, FaultWhen, MemoryStore, ObjectStore, Precondition, StoreError,
};
use skynbd_types::{CommitHash, VolumeId};
use skyzfs_blk::{Base, BlockTarget, Buf, Op, Request, RequestId};
use skyzfs_local::fetch::{BaseContent, FakeControl, FakeFetch};
use skyzfs_local::inplace::{
    create, create_cache, lock, records_for, words_for, BaseChange, CommittedCut, CutRegion,
    CutSlice, HoldCuts, InPlace, Lost, MemRegion, OpenOptions, Opened, VolumeConfig,
};
use skyzfs_local::io::Dir;
use skyzfs_local::sim::{Cut, Fate, LoseAll, SimDisk};
use skyzfs_uberblock::{seal, ByteOrder, Labels, View, LABEL_START_SIZE, MAGIC};
use skyzfs_upload::publish::{Found, Snapshot};
use skyzfs_upload::{
    row, CacheBase, Doing, Driver, EngineRemote, Landed, Local, Named, Observed, Released,
    RemoteError, Retired, Token, Uploadable, ROW_KEY,
};

pub const KIB: u64 = 1 << 10;
pub const BLOCK: u64 = 4 * KIB;
pub const SIZE: u64 = 1 << 20;
pub const BLOCKS: u64 = SIZE / BLOCK;
/// The bound on the copies: 64 blocks.
pub const BOUND: u64 = 64 * BLOCK;
const INTENT_REGION: u64 = 64 * BLOCK;
const BOOT: [u8; 16] = *b"the tests' boot.";
const WAIT: Duration = Duration::from_secs(60);
const SLOT: u64 = 4 * KIB;
const RING_SLOTS: u64 = skyzfs_uberblock::RING_SIZE / SLOT;

pub type Store = FaultStore<Recording>;
pub type Refs = Arc<ObjectRefStore<Store>>;
pub type Remote = EngineRemote<Store, Refs>;
pub type Up = Driver<InPlace<SimDisk>, Remote>;

/// Small segments, so that a cut seals several and PUTs them before its
/// commit, and shards of 256 KiB.
pub fn cfg() -> EngineConfig {
    EngineConfig {
        segment_max_bytes: 16 * KIB,
        shard_bytes: 256 * KIB,
        ..EngineConfig::default()
    }
}

/// A death at a store of the cut state's region is the daemon's: the
/// tests catch it, and its panic says nothing.
pub fn quiet_deaths() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if info.payload().downcast_ref::<Lost>().is_none() {
                default(info);
            }
        }));
    });
}

/// The volume, its store's cut state, and its object storage.
pub struct Fixture {
    pub disk: SimDisk,
    pub region: MemRegion,
    /// The volume as written so far.
    pub now: Vec<u8>,
    /// The volume at each cut's instant, by the cut's group.
    pub at: BTreeMap<u64, Vec<u8>>,
    next_id: u64,
    /// The volume's bytes: [`SIZE`], but for [`Fixture::sized`].
    pub size: u64,
    /// Object storage, as the uploader reaches it.
    pub store: Store,
    pub vol: VolumeId,
    /// A `cache` volume's base ([`Fixture::cache`]); `None` for a
    /// `complete` volume.
    pub base: Option<CommitHash>,
    /// A clone's source ([`Fixture::clone`]): its volume, and the commit
    /// the clone was made from.
    pub source: Option<(VolumeId, CommitHash)>,
}

/// What [`Fixture::on`] makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Complete,
    Cache,
    Clone,
}

impl Fixture {
    /// A volume of zeros, on a disk of `seed` that cannot say where a
    /// file's holes are, and its volume in object storage with no commit
    /// but the empty one.
    pub async fn new(seed: u64) -> Self {
        Self::on(seed, 1, false, Kind::Complete).await
    }

    /// [`Fixture::new`], of `mib` MiB: a volume of more than four regions
    /// of the intent map has some that hold no part of a label's ring.
    pub async fn sized(seed: u64, mib: u64) -> Self {
        Self::on(seed, mib, false, Kind::Complete).await
    }

    /// A `cache` volume (M3.1c) made from a commit in object storage
    /// that writes every block, block `b` full of [`old_byte`]`(b)`, and
    /// is head, with no group and no row: the volume's base. Nothing of
    /// it is present; its absent blocks are fetched from a base in
    /// memory with that content.
    pub async fn cache(seed: u64) -> Self {
        Self::on(seed, 1, false, Kind::Cache).await
    }

    /// A `cache` volume made as `skyzfsd clone` makes one (M3.2): a
    /// source volume whose head writes every block, block `b` full of
    /// [`old_byte`]`(b)`, and the volume in object storage a clone of
    /// that head ([`Engine::clone_volume`]), whose first and only commit
    /// (of no group, with no row) is the cache volume's base. The source
    /// is [`Fixture::source`]; nothing of the clone is present.
    pub async fn clone(seed: u64) -> Self {
        Self::on(seed, 1, false, Kind::Clone).await
    }

    /// [`Fixture::new`], on a disk that says where a file's holes are: the
    /// image, made sparse, is all holes when its first state begins
    /// (M2.4e).
    pub async fn sparse(seed: u64) -> Self {
        Self::on(seed, 1, true, Kind::Complete).await
    }

    async fn on(seed: u64, mib: u64, holes: bool, kind: Kind) -> Self {
        let size = mib * SIZE;
        let disk = SimDisk::new(seed);
        disk.set_seek_data(holes);
        disk.set_write_unit(BLOCK);
        disk.set_page_size(BLOCK);
        disk.set_block_size(Some(BLOCK));
        let config = VolumeConfig {
            volume: *b"upload's volume.",
            size_mib: mib,
            base: Base::Empty,
            write_unit: 4096,
        };
        let region = MemRegion::new(words_for(size / BLOCK, records_for(BOUND)));
        let store = FaultStore::new(Recording::default());
        let vol = VolumeId(ulid::Ulid::from(seed as u128 + 1));
        let refs = Arc::new(ObjectRefStore::new(store.clone()));
        Engine::create_volume(store.clone(), refs, vol, size, cfg())
            .await
            .expect("the volume in object storage");
        let mut fx = Self {
            disk,
            region,
            now: vec![0; size as usize],
            at: BTreeMap::new(),
            next_id: 1,
            size,
            store,
            vol,
            base: None,
            source: None,
        };
        if kind != Kind::Complete {
            fx.move_head_everywhere().await;
            let mut base = fx.uploaded().await.head;
            if kind == Kind::Clone {
                let clone = VolumeId(ulid::Ulid::from((seed as u128 + 1) | (1 << 64)));
                let refs = Arc::new(ObjectRefStore::new(fx.store.clone()));
                let engine =
                    Engine::clone_volume(fx.store.clone(), refs, clone, size, vol, base, cfg())
                        .await
                        .expect("the clone in object storage");
                base = engine.head_commit_hash();
                fx.source = Some((vol, fx.uploaded().await.head));
                fx.vol = clone;
            }
            create_cache(&fx.disk, &config, base).expect("the cache volume");
            fx.now = (0..BLOCKS)
                .flat_map(|block| vec![old_byte(block); BLOCK as usize])
                .collect();
            fx.base = Some(base);
        } else {
            create(&fx.disk, &config).expect("the volume");
        }
        fx
    }

    /// Start the store, taking the device over: a start after the
    /// daemon before it died takes up its cut state.
    pub fn start(&self) -> InPlace<SimDisk> {
        self.start_acknowledging(false)
    }

    /// [`Fixture::start`], where `acknowledge` is the operator's word
    /// that a failed volume is to be served again
    /// (`OpenOptions::acknowledge_failure`).
    pub fn start_acknowledging(&self, acknowledge: bool) -> InPlace<SimDisk> {
        let base: BaseContent = Arc::new(|block, into: &mut [u8]| into.fill(old_byte(block)));
        self.start_on(acknowledge, base, true).0
    }

    /// [`Fixture::start`], on a device created anew: the pool is imported
    /// again, and a mark the cut state held is dropped.
    pub fn start_created(&self) -> InPlace<SimDisk> {
        let base: BaseContent = Arc::new(|block, into: &mut [u8]| into.fill(old_byte(block)));
        self.start_on(false, base, false).0
    }

    /// The start after a loss of the cut state: on a device made anew,
    /// and the pool, if the rings hold one, imported by a plain import, which
    /// takes the highest uberblock there. The store sees that import go on,
    /// so whether the next cut must be whole is for its other rules to say.
    /// The volume is one of 8 MiB at least, which holds the root blocks.
    #[allow(dead_code)] // not in every test program
    pub fn start_imported(&mut self, acknowledge: bool) -> InPlace<SimDisk> {
        let base: BaseContent = Arc::new(|block, into: &mut [u8]| into.fill(old_byte(block)));
        let mut store = self.start_on(acknowledge, base, false).0;
        if let Some(state) = self.pass(&mut store).opens() {
            let copy = state.root_copies(BLOCK).next().expect("a root block");
            self.read_root(&mut store, copy.0);
        }
        store
    }

    /// What an import of the pool at group `txg` reads before it writes:
    /// every slot of the four rings, then the root block of that group, of
    /// its state written anew where `anew` ([`Fixture::group_anew`]). The
    /// volume is one of 8 MiB at least.
    #[allow(dead_code)] // not in every test program
    pub fn import(&mut self, store: &mut InPlace<SimDisk>, txg: u64, anew: bool) {
        self.pass(store);
        self.read_root(store, LABEL_START_SIZE + root_block(txg, anew) * BLOCK);
    }

    /// Read every slot of the four rings: what they hold.
    fn pass(&mut self, store: &mut InPlace<SimDisk>) -> View {
        let labels = Labels::for_size(self.size);
        let mut view = View::unknown(labels);
        for ring in labels.rings() {
            for offset in (ring.start..ring.end()).step_by(SLOT as usize) {
                let slot = self.read(store, offset);
                let found = labels.uberblocks_in(offset, &slot);
                view.changed(offset, SLOT, &found);
            }
        }
        view
    }

    fn read_root(&mut self, store: &mut InPlace<SimDisk>, offset: u64) {
        assert!(self.size >= 8 * SIZE, "no room for a root block");
        self.read(store, offset);
    }

    fn read(&mut self, store: &mut InPlace<SimDisk>, offset: u64) -> Buf {
        let id = RequestId(self.next_id);
        self.next_id += 1;
        let buf = Buf::zeroed(1);
        let op = Op::Read { offset, buf };
        store.submit(Request { id, op }).expect("submitted");
        let mut done = Vec::new();
        while done.is_empty() {
            store.wait(&mut done, WAIT);
        }
        let done = done.pop().expect("a completion");
        done.result.expect("the read");
        done.buf.expect("the read's buffer")
    }

    /// [`Fixture::start`], with a `cache` volume's absent blocks fetched
    /// from `content`, the whole volume (a base other than the first:
    /// what an operator's rebase approved, M3.8 Q8), and the fetch's
    /// control.
    pub fn start_serving(&self, content: Vec<u8>) -> (InPlace<SimDisk>, FakeControl) {
        let content = Arc::new(content);
        let base: BaseContent = Arc::new(move |block, into: &mut [u8]| {
            let at = (block * BLOCK) as usize;
            into.copy_from_slice(&content[at..at + into.len()]);
        });
        let (store, control) = self.start_on(false, base, true);
        (store, control.expect("a cache volume"))
    }

    fn start_on(
        &self,
        acknowledge: bool,
        base: BaseContent,
        taken_over: bool,
    ) -> (InPlace<SimDisk>, Option<FakeControl>) {
        let options = OpenOptions {
            acknowledge_failure: acknowledge,
            hold_cuts: Some(HoldCuts {
                region: CutRegion::Memory(self.region.clone()),
                boot: BOOT,
                bound: Some(BOUND),
                intent_region: Some(INTENT_REGION),
                // As the daemon starts a volume that uploads (Q7; N2 of
                // #133's review).
                intent_header_sync: true,
            }),
            ..OpenOptions::default()
        };
        let mut opened = Opened::open(
            self.disk.clone(),
            lock(&self.disk).expect("the lock"),
            options,
        )
        .map_err(|(e, _)| e)
        .expect("opens");
        let mut control = None;
        if self.base.is_some() {
            let (fetch, fake) = FakeFetch::new(base);
            opened.serve_cache(Box::new(fetch), BOOT);
            control = Some(fake);
        }
        if taken_over {
            opened.device_taken_over();
        }
        (opened.start(None).expect("the in-place store"), control)
    }

    /// The whole volume as `store` reads it, a request at a time.
    pub fn read_all(&mut self, store: &mut InPlace<SimDisk>) -> Vec<u8> {
        const AT_ONCE: u64 = 16;
        let mut volume = Vec::with_capacity(self.size as usize);
        for first in (0..self.size / BLOCK).step_by(AT_ONCE as usize) {
            let id = RequestId(self.next_id);
            self.next_id += 1;
            let op = Op::Read {
                offset: first * BLOCK,
                buf: Buf::zeroed(AT_ONCE as usize),
            };
            store.submit(Request { id, op }).expect("submitted");
            let mut done = Vec::new();
            while done.is_empty() {
                store.wait(&mut done, WAIT);
            }
            let done = done.pop().expect("a completion");
            done.result.expect("the read");
            volume.extend_from_slice(&done.buf.expect("the read's buffer"));
        }
        volume
    }

    /// Object storage, through a refs object of its own over the store.
    pub fn remote(&self) -> Remote {
        let refs = Arc::new(ObjectRefStore::new(self.store.clone()));
        EngineRemote::new(self.store.clone(), refs, self.vol, cfg())
    }

    /// A driver of `store`, slices of `blocks` blocks.
    pub fn driver(&self, store: InPlace<SimDisk>, blocks: usize) -> Up {
        Driver::with_slices(store, self.remote(), blocks)
    }

    /// The daemon died: its store and its driver are gone, and the next
    /// start takes the device over.
    pub fn died(&self, driver: Up) {
        drop(driver);
        self.disk.kill();
        self.region.revive();
    }

    /// The host lost power: the daemon is gone, every write not yet
    /// synced is lost ([`LoseAll`]), and the cut state's region on its
    /// memory file system is lost, so that the next start begins a state
    /// with a new state id. Only what was made durable is left of the
    /// volume's directory (B1 of #207's review: a death with
    /// [`Fixture::died`] loses nothing written, and shows no sync).
    pub fn power_cut(&mut self, driver: Up) {
        drop(driver);
        self.disk.power_cut(LoseAll);
        self.region = MemRegion::new(words_for(self.size / BLOCK, records_for(BOUND)));
    }

    /// The daemon died, everything it wrote reached the disk, and the cut
    /// state's region on its memory file system is lost: a reboot with
    /// nothing in flight. The intent map is what the daemon left, synced
    /// or not, so the next start begins a state from it.
    pub fn state_lost(&mut self, driver: Up) {
        drop(driver);
        self.disk.kill();
        self.region = MemRegion::new(words_for(self.size / BLOCK, records_for(BOUND)));
    }

    /// The daemon was stopped, and an operator moved the intent map out
    /// of the volume's directory; the cut state is as the daemon left it.
    pub fn map_moved_away(&mut self, driver: Up) {
        drop(driver);
        self.disk.kill();
        self.disk
            .remove("intent.map")
            .expect("the intent map removed");
    }

    /// The host lost power as the disk had taken every write but those
    /// to the intent map that no sync covered: the worst a power cut can
    /// leave for what the map is to say of the image.
    pub fn power_cut_of_the_map(&mut self, driver: Up) {
        struct MapLost;
        impl MapLost {
            fn is_map(name: Option<&str>) -> bool {
                name == Some("intent.map")
            }
        }
        impl Cut for MapLost {
            fn sector(&mut self, name: Option<&str>, _: u64, _: usize) -> Fate {
                if Self::is_map(name) {
                    return Fate::Durable;
                }
                Fate::Latest
            }
            fn name(&mut self, _: usize, _: usize) -> bool {
                true
            }
            fn length(&mut self, name: Option<&str>) -> bool {
                !Self::is_map(name)
            }
        }
        drop(driver);
        self.disk.power_cut(MapLost);
        self.region = MemRegion::new(words_for(self.size / BLOCK, records_for(BOUND)));
    }

    /// The host lost power as the disk had taken every write but those
    /// to the image that no sync covered: the worst it can leave where the
    /// map relies on a flush of the image that has not ended.
    #[allow(dead_code)] // not in every test program
    pub fn power_cut_of_the_image(&mut self, driver: Up) {
        struct ImageLost;
        impl Cut for ImageLost {
            fn sector(&mut self, name: Option<&str>, _: u64, _: usize) -> Fate {
                if name == Some("home.img") {
                    return Fate::Durable;
                }
                Fate::Latest
            }
            fn name(&mut self, _: usize, _: usize) -> bool {
                true
            }
            fn length(&mut self, _: Option<&str>) -> bool {
                true
            }
        }
        drop(driver);
        self.disk.power_cut(ImageLost);
        self.disk.release_syncs();
        self.region = MemRegion::new(words_for(self.size / BLOCK, records_for(BOUND)));
    }

    /// Group `txg` anew ([`Fixture::group_anew`]), its flush at its
    /// barrier, where the cut is counted, and its sync of the image not
    /// ended: the disk holds it until the power goes.
    #[allow(dead_code)] // not in every test program
    pub fn group_anew_not_synced(&mut self, store: &mut InPlace<SimDisk>, txg: u64) {
        self.labels_anew(store, txg);
        self.disk.hold_syncs_of("home.img");
        let before = store.cuts().count;
        let id = RequestId(self.next_id);
        self.next_id += 1;
        store
            .submit(Request { id, op: Op::Flush })
            .expect("submitted");
        let mut done = Vec::new();
        store.poll(&mut done);
        assert!(done.is_empty(), "the flush waits for its sync");
        assert_eq!(store.cuts().count, before + 1, "its cut is counted");
    }

    fn run(&mut self, store: &mut InPlace<SimDisk>, op: Op) {
        let id = RequestId(self.next_id);
        self.next_id += 1;
        run(store, id, op);
    }

    /// The host rebooted: the daemon died, the cut state's region on its
    /// memory file system is lost, and so is the intent map's file (as
    /// for a volume that had none): the next start begins a state with
    /// nothing known, whose first cut holds the whole volume.
    pub fn rebooted(&mut self, driver: Up) {
        drop(driver);
        self.disk.kill();
        self.region = MemRegion::new(words_for(self.size / BLOCK, records_for(BOUND)));
        // The intent map's file, as the store names it.
        self.disk
            .remove("intent.map")
            .expect("the intent map removed");
    }

    /// Write block `block` full of `byte`.
    pub fn write(&mut self, store: &mut InPlace<SimDisk>, block: u64, byte: u8) {
        self.wrote(block, byte);
        self.run(store, write_op(block, byte));
    }

    /// The disk refuses a write of block `block`, writing nothing, and
    /// the volume fails with it. The disk is well again after.
    pub fn fail_at(&mut self, store: &mut InPlace<SimDisk>, block: u64) {
        self.disk.fail_write_of("home.img");
        let id = RequestId(self.next_id);
        self.next_id += 1;
        let op = write_op(block, 0xEE);
        store.submit(Request { id, op }).expect("submitted");
        let mut done = Vec::new();
        while done.is_empty() {
            store.wait(&mut done, WAIT);
        }
        assert!(done.iter().all(|done| done.result.is_err()), "it fails");
        assert!(store.is_failed());
        self.disk.clear_faults();
    }

    /// Discard blocks `first` to `first + count` (M4.2): the next cut
    /// holds them as holes, and object storage reads zeros for them.
    pub fn discard(&mut self, store: &mut InPlace<SimDisk>, first: u64, count: u64) {
        let at = (first * BLOCK) as usize;
        self.now[at..at + (count * BLOCK) as usize].fill(0);
        self.run(
            store,
            Op::Discard {
                offset: first * BLOCK,
                len: count * BLOCK,
            },
        );
    }

    /// Block `block` was written full of `byte` elsewhere ([`Racing`]).
    pub fn wrote(&mut self, block: u64, byte: u8) {
        let at = (block * BLOCK) as usize;
        self.now[at..at + BLOCK as usize].fill(byte);
    }

    /// Group `txg`'s uberblock to the four labels, then the flush after
    /// it: the cut of group `txg`, whose instant is the volume now.
    pub fn group(&mut self, store: &mut InPlace<SimDisk>, txg: u64) {
        self.labels(store, txg);
        self.run(store, Op::Flush);
        self.at.insert(txg, self.now.clone());
    }

    /// Group `txg`'s uberblock to the four labels, and no flush: the
    /// flush after it takes the cut of group `txg`.
    pub fn labels(&mut self, store: &mut InPlace<SimDisk>, txg: u64) {
        self.labels_of(store, uberblock(txg), txg);
    }

    /// Group `txg` written anew, as the first group of an import by
    /// `zpool import -F` writes it (M2.6a): the abandoned best's group,
    /// another root block pointer and a later time, then the flush. Its
    /// cut opens as itself at once.
    pub fn group_anew(&mut self, store: &mut InPlace<SimDisk>, txg: u64) {
        self.labels_anew(store, txg);
        self.run(store, Op::Flush);
        self.at.insert(txg, self.now.clone());
    }

    /// A flush with no uberblock before it: it cuts the mark held, group
    /// `txg`'s.
    pub fn flush(&mut self, store: &mut InPlace<SimDisk>, txg: u64) {
        self.run_flush(store);
        self.at.insert(txg, self.now.clone());
    }

    /// A flush that is to cut nothing.
    pub fn run_flush(&mut self, store: &mut InPlace<SimDisk>) {
        self.run(store, Op::Flush);
    }

    /// [`Fixture::group_anew`]'s uberblocks, and no flush.
    pub fn labels_anew(&mut self, store: &mut InPlace<SimDisk>, txg: u64) {
        let mut slot = uberblock(txg);
        put_root(&mut slot, txg, true);
        slot[32..40].copy_from_slice(&1000u64.to_le_bytes());
        self.labels_of(store, slot, txg);
    }

    fn labels_of(&mut self, store: &mut InPlace<SimDisk>, uberblock: Buf, txg: u64) {
        let labels = Labels::for_size(self.size);
        let rings: Vec<u64> = labels.rings().map(|ring| ring.start).collect();
        for ring in rings {
            let offset = ring + (txg % RING_SLOTS) * SLOT;
            let mut slot = uberblock.clone();
            seal(&mut slot, offset, ByteOrder::Little);
            let at = offset as usize;
            self.now[at..at + SLOT as usize].copy_from_slice(&slot);
            self.run(store, Op::Write { offset, data: slot });
        }
    }

    /// The row's bytes as object storage holds them, if there is one.
    pub async fn row_bytes(&self) -> Option<Vec<u8>> {
        let refs = ObjectRefStore::new(self.store.inner().clone());
        refs.meta_get(self.vol, ROW_KEY)
            .await
            .expect("the row")
            .map(|bytes| bytes.to_vec())
    }

    /// The volume in object storage, read through an engine opened now
    /// on the store under the faults.
    pub async fn uploaded(&self) -> Uploaded {
        self.uploaded_of(self.vol).await
    }

    /// [`Fixture::uploaded`] of volume `vol` (a clone's source).
    pub async fn uploaded_of(&self, vol: VolumeId) -> Uploaded {
        let inner = self.store.inner().clone();
        let refs = ObjectRefStore::new(inner.clone());
        let row = refs
            .meta_get(vol, ROW_KEY)
            .await
            .expect("the row")
            .map(|bytes| row::decode(&bytes).expect("a row this uploader reads"));
        let engine = Engine::open(inner.clone(), refs, vol, cfg())
            .await
            .expect("the engine at head");
        let content = engine.read(0, self.size).await.expect("the volume");
        let fsck = {
            let refs = ObjectRefStore::new(inner.clone());
            fsck(&inner, &refs, vol, &skynbd_engine::Encryption::Plain)
                .await
                .expect("fsck")
                .ok()
        };
        Uploaded {
            content,
            group: engine.head_group(),
            head: engine.head_commit_hash(),
            parent: engine.head_parent(),
            row,
            fsck,
        }
    }

    /// Head's commit is the cut of group `txg`, named so by the row, which
    /// names head's commit as the cut's, and the volume passes fsck.
    pub async fn assert_uploaded(&self, txg: u64, case: &str) -> Uploaded {
        let uploaded = self.uploaded().await;
        assert_eq!(uploaded.group, Some(txg), "{case}: head's group");
        assert_eq!(
            uploaded.row.map(|row| row.cut.group),
            Some(txg),
            "{case}: the row's group"
        );
        assert_eq!(
            uploaded.row.and_then(|row| row.commit),
            Some(uploaded.head),
            "{case}: the row names head's commit"
        );
        assert!(
            uploaded.content == self.at[&txg],
            "{case}: head does not hold the volume at the instant of the cut of group {txg}{}",
            differing(&uploaded.content, &self.at[&txg])
        );
        assert!(uploaded.fsck, "{case}: fsck");
        uploaded
    }

    /// The bytes of the volume's segments in object storage.
    pub async fn segment_bytes(&self) -> u64 {
        let inner = self.store.inner().clone();
        let prefix = format!("{}seg/", skynbd_engine::keys::volume_prefix(self.vol));
        let mut bytes = 0;
        for key in inner.list(&prefix).await.expect("the segments") {
            bytes += inner.get(&key, None).await.expect("a segment").len() as u64;
        }
        bytes
    }

    /// Another writer swaps the row to one that names a cut of its own,
    /// `state`'s cut `number` of group `group`, and head's commit as that
    /// cut's: it leaves head as it is, and head is the row's. The bytes
    /// put.
    pub async fn put_row_on_head(&self, state: [u8; 16], number: u64, group: u64) -> Vec<u8> {
        let head = self.uploaded().await.head;
        let cut = CommittedCut {
            state,
            number,
            group,
        };
        let value = row::encode(&cut, &head);
        self.put_row(value.clone()).await;
        value
    }

    /// As [`Fixture::put_row_on_head`], for `cut` with `token`: the row
    /// of a `cache` volume's swap (version 3). The bytes put.
    pub async fn put_row_on_head_with(&self, cut: CommittedCut, token: Option<Token>) -> Vec<u8> {
        let head = self.uploaded().await.head;
        let value = row::encode_with(&cut, &head, token.as_ref());
        self.put_row(value.clone()).await;
        value
    }

    /// Another writer swaps the row to `value`, leaving head as it is.
    pub async fn put_row(&self, value: Vec<u8>) {
        let refs = ObjectRefStore::new(self.store.inner().clone());
        refs.transact(
            self.vol,
            vec![RefOp::MetaPut {
                key: ROW_KEY.into(),
                value,
            }],
        )
        .await
        .expect("the row put");
    }

    /// Another history's commit onto head, of group `group`, that writes
    /// block 0 full of 0xCD and leaves the row: what a pool imported with
    /// `zpool import -T` and written elsewhere leaves, its groups begun
    /// again from an older one (n1 and n2 of the review of #122).
    pub async fn move_head_with_group(&self, group: u64) {
        let inner = self.store.inner().clone();
        let refs = ObjectRefStore::new(inner.clone());
        let mut engine = Engine::open(inner, refs, self.vol, cfg())
            .await
            .expect("the engine");
        engine.write(0, &[0xCD; BLOCK as usize]).expect("a write");
        engine.set_group(Some(group));
        engine
            .commit(skynbd_format::CommitKind::Flush)
            .await
            .expect("another history's commit");
    }

    /// An operator rolls the volume back to `snap/<name>`
    /// (`Engine::rollback`): head becomes the snapshot's own commit, with
    /// that commit's group, and the row stays.
    pub async fn rollback(&self, name: &str) {
        let inner = self.store.inner().clone();
        let refs = ObjectRefStore::new(inner.clone());
        let mut engine = Engine::open(inner, refs, self.vol, cfg())
            .await
            .expect("the engine");
        engine.rollback(name).await.expect("the rollback");
    }

    /// Another writer commits a block onto head, with no group and no
    /// row: an operator's write, say.
    pub async fn move_head(&self) {
        let inner = self.store.inner().clone();
        let refs = ObjectRefStore::new(inner.clone());
        let mut engine = Engine::open(inner, refs, self.vol, cfg())
            .await
            .expect("the engine");
        engine.write(0, &[0xAB; BLOCK as usize]).expect("a write");
        engine
            .commit(skynbd_format::CommitKind::Flush)
            .await
            .expect("another writer's commit");
    }

    /// Another writer moves the volume's head with a commit that writes
    /// every block, block `b` full of [`old_byte`]`(b)`, none of them 0
    /// (the review of #125, G2).
    pub async fn move_head_everywhere(&self) {
        let inner = self.store.inner().clone();
        let refs = ObjectRefStore::new(inner.clone());
        let mut engine = Engine::open(inner, refs, self.vol, cfg())
            .await
            .expect("the engine");
        for block in 0..BLOCKS {
            engine
                .write(block * BLOCK, &[old_byte(block); BLOCK as usize])
                .expect("a write");
        }
        engine
            .commit(skynbd_format::CommitKind::Flush)
            .await
            .expect("another writer's commit");
    }
}

/// The row of version 1 that names `cut`, as a daemon from before the
/// row named its commit wrote it: 34 bytes, the version, the state, the
/// number and the group, little-endian.
pub fn row_v1(cut: &CommittedCut) -> Vec<u8> {
    let mut row = Vec::with_capacity(skyzfs_upload::row::ROW_V1_LEN);
    row.extend_from_slice(&1u16.to_le_bytes());
    row.extend_from_slice(&cut.state);
    row.extend_from_slice(&cut.number.to_le_bytes());
    row.extend_from_slice(&cut.group.to_le_bytes());
    row
}

/// The byte [`Fixture::move_head_everywhere`] fills block `block` with:
/// never 0.
pub fn old_byte(block: u64) -> u8 {
    0x80 | (block % 0x7f) as u8
}

/// Run `op` on `store` as request `id`, and wait for it.
fn run(store: &mut InPlace<SimDisk>, id: RequestId, op: Op) {
    store.submit(Request { id, op }).expect("submitted");
    let mut done = Vec::new();
    while done.is_empty() {
        store.wait(&mut done, WAIT);
    }
    let done = done.pop().expect("a completion");
    assert_eq!(done.id, id);
    done.result.expect("the request");
}

/// A write of block `block` full of `byte`.
fn write_op(block: u64, byte: u8) -> Op {
    Op::Write {
        offset: block * BLOCK,
        data: Buf::filled(1, byte),
    }
}

/// A remote whose commits land as `inner`'s do, and whose replies name
/// `parent` as the parent each went onto, whatever it was: the reply of
/// a commit made onto a head that another instance had moved (S2 of
/// #207's review), which the engine's own swap cannot be brought to
/// make in a test.
pub struct Reparented<R> {
    pub inner: R,
    pub parent: Option<CommitHash>,
}

impl<R: skyzfs_upload::Remote> skyzfs_upload::Remote for Reparented<R> {
    async fn observe(&mut self) -> Result<Observed, RemoteError> {
        self.inner.observe().await
    }

    fn write(&mut self, offset: u64, data: &[u8]) -> Result<(), RemoteError> {
        self.inner.write(offset, data)
    }

    fn write_zeroes(&mut self, offset: u64, len: u64) -> Result<(), RemoteError> {
        self.inner.write_zeroes(offset, len)
    }

    async fn put_sealed(&mut self) -> Result<(), RemoteError> {
        self.inner.put_sealed().await
    }

    async fn commit(
        &mut self,
        cut: CommittedCut,
        expected: Option<Vec<u8>>,
        token: Option<Token>,
    ) -> Result<Landed, RemoteError> {
        let landed = self.inner.commit(cut, expected, token).await?;
        Ok(Landed {
            parent: self.parent,
            ..landed
        })
    }

    async fn snapshot(&mut self, name: &str) -> Result<Option<Found>, RemoteError> {
        self.inner.snapshot(name).await
    }

    async fn publish(
        &mut self,
        commit: CommitHash,
        snapshot: &Snapshot<'_>,
    ) -> Result<(), RemoteError> {
        self.inner.publish(commit, snapshot).await
    }

    async fn retire(&mut self, name: &str, commit: CommitHash) -> Result<Retired, RemoteError> {
        self.inner.retire(name, commit).await
    }

    fn discard(&mut self) {
        self.inner.discard();
    }

    fn reset(&mut self) {
        self.inner.reset();
    }
}

/// The store as the daemon's queue's thread answers the driver (M2.4c):
/// between its answers it serves the pool, so the bound can take a cut
/// between the check that found it committed and its release. The
/// writes in `at_release` are made just before the next release is
/// answered; the test tells the fixture of them ([`Fixture::wrote`]).
/// `eviction_at_release` records, at each release, whether the store
/// let a `cache` volume's eviction go on as the release came (L2 of the
/// next look at #207).
pub struct Racing {
    pub store: InPlace<SimDisk>,
    pub at_release: Vec<(u64, u8)>,
    pub eviction_at_release: Vec<Option<bool>>,
}

impl Racing {
    /// `store` with no writes at its releases.
    pub fn new(store: InPlace<SimDisk>) -> Self {
        Self {
            store,
            at_release: Vec::new(),
            eviction_at_release: Vec::new(),
        }
    }
}

impl Local for Racing {
    async fn uploadable(&mut self) -> Option<Uploadable> {
        self.store.uploadable().await
    }

    async fn read(&mut self, number: u64, from: u64, buf: Buf) -> (Buf, io::Result<CutSlice>) {
        Local::read(&mut self.store, number, from, buf).await
    }

    async fn sync_copies(&mut self, number: u64) -> io::Result<()> {
        self.store.sync_copies(number).await
    }

    async fn release(&mut self, number: u64) -> Released {
        self.eviction_at_release
            .push(self.store.cache_eviction_allowed());
        for (i, (block, byte)) in std::mem::take(&mut self.at_release).into_iter().enumerate() {
            run(
                &mut self.store,
                RequestId((1 << 40) | i as u64),
                write_op(block, byte),
            );
        }
        self.store.release(number).await
    }

    async fn name_committed(&mut self, number: u64, group: u64) -> bool {
        self.store.name_committed(number, group).await
    }

    async fn abandon_all(&mut self) -> Vec<u64> {
        self.store.abandon_all().await
    }

    async fn rewind_drops(&mut self) -> u64 {
        Local::rewind_drops(&mut self.store).await
    }

    async fn change_base(&mut self, change: BaseChange) -> io::Result<()> {
        Local::change_base(&mut self.store, change).await
    }

    async fn base_recorded(&mut self) -> Option<CacheBase> {
        Local::base_recorded(&mut self.store).await
    }

    async fn allow_eviction(&mut self, allowed: bool) {
        Local::allow_eviction(&mut self.store, allowed).await
    }

    async fn check_pending(&mut self, pending: bool) {
        Local::check_pending(&mut self.store, pending).await
    }
}

/// The blocks of data cut 2 holds in [`committed_unheard`]: more than the
/// bound has room for, so that overwriting them all abandons it.
pub const OVER: u64 = BOUND / BLOCK + 8;

/// Cut 1 (group 7) goes up whole. Cut 2 (group 8) holds [`OVER`] blocks
/// from block 100; its head swap lands and its reply is lost, so that the
/// driver stays at the commit.
pub async fn committed_unheard(fx: &mut Fixture) -> Up {
    let mut store = fx.start();
    fx.group(&mut store, 7);
    let mut up = fx.driver(store, 64);
    up.run().await.expect("cut 1");
    for block in 0..OVER {
        fx.write(up.local(), 100 + block, 0x22);
    }
    fx.group(up.local(), 8);
    for _ in 0..100 {
        if up.doing() == Doing::Committing {
            break;
        }
        up.step().await.expect("a step of cut 2");
    }
    assert_eq!(up.doing(), Doing::Committing, "cut 2 read");
    // The refs object's PUT is the head swap.
    fx.store
        .arm_when(FaultOp::Put, "refs", 0, FaultWhen::After)
        .await;
    assert!(
        up.step().await.is_err(),
        "the reply to cut 2's swap is lost"
    );
    fx.store.disarm().await;
    assert_eq!(fx.uploaded().await.group, Some(8), "cut 2's swap landed");
    up
}

/// The bound takes a cut after its commit has landed and before it is
/// let go (P1 of the review of M2.4b-1): after [`committed_unheard`],
/// cut 2's blocks are overwritten, which abandons it at the bound and
/// hands its map on, and group 9 makes cut 3 with it. The driver's next
/// step reads the row and head again and finds cut 2 committed.
pub async fn committed_then_taken(fx: &mut Fixture) -> Up {
    let mut up = committed_unheard(fx).await;
    for block in 0..OVER {
        fx.write(up.local(), 100 + block, 0x33);
    }
    fx.group(up.local(), 9);
    let held: Vec<u64> = up
        .local()
        .held_cuts()
        .iter()
        .map(|cut| cut.number)
        .collect();
    assert_eq!(held, [3], "the bound took cut 2, and cut 3 took its map");
    up
}

/// What object storage holds.
#[derive(Debug)]
pub struct Uploaded {
    pub content: Vec<u8>,
    /// The group of head's commit.
    pub group: Option<u64>,
    /// Head's commit.
    pub head: CommitHash,
    /// Its parent.
    pub parent: Option<CommitHash>,
    /// The row as read.
    pub row: Option<Named>,
    pub fsck: bool,
}

/// The first block where two images differ, said for a message.
pub fn differing(a: &[u8], b: &[u8]) -> String {
    match a
        .chunks(BLOCK as usize)
        .zip(b.chunks(BLOCK as usize))
        .position(|(x, y)| x != y)
    {
        Some(block) => format!(" (block {block} differs first)"),
        None => String::new(),
    }
}

/// A 4 KiB slot holding an uberblock of group `txg`, little endian.
fn uberblock(txg: u64) -> Buf {
    let mut slot = Buf::filled(1, 0);
    let mut put = |at: usize, word: u64| slot[at..at + 8].copy_from_slice(&word.to_le_bytes());
    put(0, MAGIC);
    put(8, 5000);
    put(16, txg);
    put_root(&mut slot, txg, false);
    slot
}

/// The block of the pool, counted from where its blocks begin, that holds
/// the root block of group `txg`, or of its state written anew.
fn root_block(txg: u64, anew: bool) -> u64 {
    2 * (txg % 200) + u64::from(anew)
}

/// Put the root block pointer of group `txg` into the uberblock in `slot`:
/// one copy of 4 KiB at [`root_block`], and words that tell the group's two
/// states, and those of all other groups, apart.
fn put_root(slot: &mut [u8], txg: u64, anew: bool) {
    for n in 0..16 {
        let word = match n {
            0 => 8,
            1 => root_block(txg, anew) * (BLOCK / 512),
            2 | 4 => 0,
            6 => 7 << 16,
            _ => (txg * 31 + u64::from(anew)).rotate_left(n as u32) ^ 0x5a5a,
        };
        slot[40 + 8 * n..48 + 8 * n].copy_from_slice(&word.to_le_bytes());
    }
}

/// A store in memory that writes down each operation while recording:
/// its kind and the class of its key ("put seg", "put_if refs"), as the
/// engine's crash test does (M2.4a). While stalled, a PUT of a segment
/// waits, written down, until the stall ends.
#[derive(Clone, Default)]
pub struct Recording {
    inner: MemoryStore,
    log: Arc<Mutex<Vec<String>>>,
    on: Arc<AtomicBool>,
    stalled: Arc<AtomicBool>,
}

impl Recording {
    /// Stall each PUT of a segment from now on, or no more: object
    /// storage that does not answer (F4 of the review of #127).
    pub fn stall(&self, on: bool) {
        self.stalled.store(on, Ordering::SeqCst);
    }

    /// Record from now on, or no more.
    pub fn record(&self, on: bool) {
        self.on.store(on, Ordering::SeqCst);
    }

    /// The operations recorded.
    pub fn log(&self) -> Vec<String> {
        let log = self.log.lock().expect("the log");
        log.clone()
    }

    fn note(&self, op: &str, key: &str) {
        if !self.on.load(Ordering::SeqCst) {
            return;
        }
        let class = ["/seg/", "/node/", "/commit/", "/refs", "/sb", "/emap/"]
            .iter()
            .find(|class| key.contains(*class))
            .map_or("?", |class| class.trim_matches('/'));
        self.log
            .lock()
            .expect("the log")
            .push(format!("{op} {class}"));
    }
}

#[async_trait::async_trait]
impl ObjectStore for Recording {
    async fn put(&self, key: &str, data: Bytes) -> Result<(), StoreError> {
        self.note("put", key);
        while key.contains("/seg/") && self.stalled.load(Ordering::SeqCst) {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        self.inner.put(key, data).await
    }
    async fn get(&self, key: &str, range: Option<Range<u64>>) -> Result<Bytes, StoreError> {
        self.note("get", key);
        self.inner.get(key, range).await
    }
    async fn exists(&self, key: &str) -> Result<bool, StoreError> {
        self.note("exists", key);
        self.inner.exists(key).await
    }
    async fn list(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        self.note("list", prefix);
        self.inner.list(prefix).await
    }
    async fn delete(&self, key: &str) -> Result<(), StoreError> {
        self.note("delete", key);
        self.inner.delete(key).await
    }
    async fn list_with_mtime(
        &self,
        prefix: &str,
    ) -> Result<Vec<(String, Option<u64>)>, StoreError> {
        self.note("list", prefix);
        self.inner.list_with_mtime(prefix).await
    }
    async fn list_sized(&self, prefix: &str) -> Result<Vec<skynbd_store::Listed>, StoreError> {
        self.note("list", prefix);
        self.inner.list_sized(prefix).await
    }
    async fn get_versioned(&self, key: &str) -> Result<(Bytes, String), StoreError> {
        self.note("get_versioned", key);
        self.inner.get_versioned(key).await
    }
    async fn put_if(
        &self,
        key: &str,
        data: Bytes,
        pre: Precondition,
    ) -> Result<String, StoreError> {
        self.note("put_if", key);
        self.inner.put_if(key, data, pre).await
    }
}
