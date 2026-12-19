//! The clone in object storage, on a store in memory.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use skynbd_engine::{keys, Engine};
use skynbd_format::{Commit, CommitKind};
use skynbd_refs::{LeaseOutcome, ObjectRefStore, RefOp, RefStore};
use skynbd_store::{MemoryStore, ObjectStore};
use skynbd_types::{SnapId, VolumeId};
use skyzfs_local::inplace::CommittedCut;
use skyzfs_upload::publish::{
    encode_pin_row, manifest_key, pin_row_key, snap_ref, snap_row_key, SnapRow,
};

use super::*;
use crate::remote::Remote;
use crate::upload::{place as create, runtime, Placed};

pub(super) const SIZE: u64 = 64 << 20;
pub(super) const BLOCK: usize = 4096;
pub(super) const MANIFEST: &[u8] = b"skyzfs-manifest 1\nthe members\n";

pub(super) type Mem = Arc<MemoryStore>;

pub(super) fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    runtime()
        .expect("a runtime")
        .block_on(future)
        .expect("the runtime runs")
}

pub(super) fn source_remote() -> Remote {
    Remote::new("http://127.0.0.1:9000", "volumes", "pg-data").expect("a place")
}

pub(super) fn clone_remote(name: &str) -> Remote {
    Remote::new("http://127.0.0.1:9000", "volumes", name).expect("a place")
}

pub(super) fn source(snapshot: &str) -> Source {
    let remote = source_remote();
    Source {
        name: remote.name,
        id: remote.id,
        snapshot: snapshot.into(),
        without_manifest: false,
        bound: None,
    }
}

/// A bucket in memory with the volume `pg-data`, written and published
/// as `snap/t`.
pub(super) struct World {
    pub(super) store: Mem,
    /// The snapshot's commit.
    pub(super) commit: skynbd_types::CommitHash,
    /// The source's content at the snapshot.
    pub(super) at_snapshot: Vec<u8>,
}

impl World {
    pub(super) fn new() -> Self {
        let store: Mem = Arc::new(MemoryStore::new());
        let world = Self {
            store,
            commit: [0; 32],
            at_snapshot: Vec::new(),
        };
        let source = source_remote();
        assert_eq!(
            block_on(create(world.store.clone(), world.refs(), &source, SIZE)),
            Ok(Placed::Made)
        );
        let mut world = world;
        world.commit = world.write_source(7, 0x71);
        world.at_snapshot = world.read(source.id);
        world.publish("t", world.commit, MANIFEST);
        world
    }

    pub(super) fn refs(&self) -> Arc<ObjectRefStore<Mem>> {
        Arc::new(ObjectRefStore::new(Arc::clone(&self.store)))
    }

    /// Write two blocks of `byte` to the source, commit them with group
    /// `group`, and give the commit.
    pub(super) fn write_source(&self, group: u64, byte: u8) -> skynbd_types::CommitHash {
        block_on(async {
            let mut engine = Engine::open(
                self.store.clone(),
                self.refs(),
                source_remote().id,
                engine_config(0, skynbd_engine::Encryption::Plain),
            )
            .await
            .expect("the source");
            engine.write(0, &[byte; BLOCK]).expect("a write");
            engine.write(SIZE / 2, &[byte; 2 * BLOCK]).expect("a write");
            engine.set_group(Some(group));
            engine.commit(CommitKind::Flush).await.expect("a commit");
            engine.head_commit_hash()
        })
    }

    pub(super) fn read(&self, vol: VolumeId) -> Vec<u8> {
        block_on(async {
            let engine = Engine::open(
                self.store.clone(),
                self.refs(),
                vol,
                engine_config(0, skynbd_engine::Encryption::Plain),
            )
            .await
            .expect("opened");
            engine.read(0, SIZE).await.expect("read")
        })
    }

    /// Publish `commit` of the source as `snap/<name>`, with `manifest`.
    pub(super) fn publish(&self, name: &str, commit: skynbd_types::CommitHash, manifest: &[u8]) {
        let snap = SnapId(ulid::Ulid::new());
        let row = SnapRow {
            cut: CommittedCut {
                state: [1; 16],
                number: 3,
                group: 7,
            },
            commit,
            snap,
            manifest_len: manifest.len() as u32,
            manifest_hash: *blake3::hash(manifest).as_bytes(),
        };
        block_on(async {
            let source = source_remote().id;
            self.store
                .put(&manifest_key(source, snap), manifest.to_vec().into())
                .await
                .expect("the manifest");
            let outcome = self
                .refs()
                .transact(
                    source,
                    vec![
                        RefOp::CasRef {
                            name: snap_ref(name),
                            expected: None,
                            new_commit: Some(commit),
                        },
                        RefOp::MetaPut {
                            key: snap_row_key(name),
                            value: row.encode(),
                        },
                    ],
                )
                .await
                .expect("published");
            assert!(matches!(outcome, TxnOutcome::Committed));
        });
    }

    pub(super) fn clone(&self, name: &str, snapshot: &str) -> Result<Cloned, String> {
        block_on(place(
            self.store.clone(),
            self.refs(),
            &clone_remote(name),
            &source(snapshot),
        ))
    }

    pub(super) fn pins(&self, snapshot: &str) -> Vec<String> {
        block_on(self.refs().pins(source_remote().id, &snap_ref(snapshot))).expect("the pins")
    }

    /// The row of the pin of the clone `name` on `snap/<snapshot>`.
    pub(super) fn pin_row(&self, snapshot: &str, name: &str) -> Option<Vec<u8>> {
        block_on(self.refs().meta_get(
            source_remote().id,
            &pin_row_key(snapshot, &pin_holder(name)),
        ))
        .expect("the pin's row")
    }

    pub(super) fn head(&self, vol: VolumeId) -> Option<skynbd_types::CommitHash> {
        block_on(self.refs().get(vol, "head"))
            .expect("read")
            .map(|head| head.commit)
    }

    pub(super) fn objects(&self, vol: VolumeId) -> Vec<(String, Vec<u8>)> {
        block_on(async {
            let mut keys = self
                .store
                .list(&keys::volume_prefix(vol))
                .await
                .expect("listed");
            keys.sort();
            let mut objects = Vec::new();
            for key in keys {
                let bytes = self.store.get(&key, None).await.expect("read");
                objects.push((key, bytes.to_vec()));
            }
            objects
        })
    }
}

/// A clone of a published snapshot: its manifest checked and given, the
/// snapshot pinned for it, and the volume made with its first commit an
/// import of the snapshot's index, of no group and with no row: the
/// base of the volume on this node. It reads the snapshot's content, not
/// the source's head moved since. Made again, it is found as it was.
#[test]
fn a_clone_of_a_published_snapshot_pins_it_and_is_found_again() {
    let world = World::new();
    world.write_source(8, 0x72);
    let cloned = world.clone("pg-clone", "t").expect("cloned");
    let vol = clone_remote("pg-clone").id;
    assert_eq!(cloned.placed, Placed::Made);
    assert_eq!(cloned.size, SIZE);
    assert_eq!(cloned.commit, world.commit);
    assert_eq!(cloned.manifest, MANIFEST);
    assert_eq!(world.head(vol), Some(cloned.base));
    assert_eq!(world.pins("t"), [pin_holder("pg-clone")]);
    assert_eq!(
        world.pin_row("t", "pg-clone"),
        Some(encode_pin_row(&world.commit)),
        "the pin records the snapshot's commit"
    );
    let first = block_on(world.store.get(&keys::commit(vol, &cloned.base), None)).expect("read");
    let first = Commit::decode(&first).expect("decoded");
    assert_eq!(first.kind, CommitKind::Import);
    assert_eq!((first.parent, first.group), (None, None));
    assert!(
        world.read(vol) == world.at_snapshot,
        "the snapshot's content"
    );
    assert!(
        world.read(source_remote().id) != world.at_snapshot,
        "the source moved on"
    );
    let row = block_on(world.refs().meta_get(vol, skyzfs_upload::ROW_KEY)).expect("read");
    assert_eq!(row, None, "no row");

    let again = world.clone("pg-clone", "t").expect("found");
    assert_eq!(again.placed, Placed::Found);
    assert_eq!(again.base, cloned.base);
    assert_eq!(world.pins("t"), [pin_holder("pg-clone")]);
}

/// A snapshot that is not published, whose row is not its own, or whose
/// manifest is not the one its row records, is refused, with nothing
/// pinned or made; so is a clone named as its source.
#[test]
fn a_clone_of_a_snapshot_that_cannot_be_trusted_is_refused_with_nothing_made() {
    let world = World::new();
    // A ref with no row.
    block_on(world.refs().transact(
        source_remote().id,
        vec![RefOp::CasRef {
            name: snap_ref("bare"),
            expected: None,
            new_commit: Some(world.commit),
        }],
    ))
    .expect("a bare ref");
    // A manifest of another length, and one of the length and another
    // hash.
    world.publish("short", world.commit, MANIFEST);
    world.publish("forged", world.commit, MANIFEST);
    for (name, manifest) in [("short", &MANIFEST[1..]), ("forged", b"x" as &[u8])] {
        let found = block_on(skyzfs_upload::look::look(
            world.refs().as_ref(),
            source_remote().id,
            name,
        ))
        .expect("looked");
        let Seen::Snap { row, .. } = found else {
            panic!("{name}: {found:?}");
        };
        let mut bytes = manifest.to_vec();
        if name == "forged" {
            bytes = MANIFEST.to_vec();
            bytes[0] ^= 1;
        }
        block_on(
            world
                .store
                .put(&manifest_key(source_remote().id, row.snap), bytes.into()),
        )
        .expect("put");
    }
    for (snapshot, says) in [
        ("none", "not published"),
        ("bare", "no row"),
        ("short", "holds 29 bytes"),
        ("forged", "hash"),
    ] {
        let refused = world.clone("pg-clone", snapshot).expect_err(snapshot);
        assert!(refused.contains(says), "{snapshot}: {refused}");
        assert!(world.pins(snapshot).is_empty(), "{snapshot}");
        assert!(
            world.objects(clone_remote("pg-clone").id).is_empty(),
            "{snapshot}: nothing made"
        );
    }
    let refused = world.clone("pg-data", "t").expect_err("its own name");
    assert!(refused.contains("a name of its own"), "{refused}");
    assert!(world.pins("t").is_empty());
}

/// The pin is one transaction with the compare of the snapshot's row: a
/// snapshot published again since it was read is not pinned, and its
/// clone is refused.
#[test]
fn a_snapshot_published_again_since_it_was_read_is_not_pinned() {
    let world = World::new();
    let seen = block_on(skyzfs_upload::look::look(
        world.refs().as_ref(),
        source_remote().id,
        "t",
    ))
    .expect("looked");
    let Seen::Snap { row, .. } = seen else {
        panic!("{seen:?}");
    };
    let mut stale = row;
    stale.snap = SnapId(ulid::Ulid::new());
    let refused = block_on(pin(
        world.refs().as_ref(),
        &source("t"),
        &stale,
        ("pg-clone", true),
        "the snapshot",
    ))
    .expect_err("refused");
    assert!(refused.contains("published again"), "{refused}");
    assert!(world.pins("t").is_empty());
    block_on(pin(
        world.refs().as_ref(),
        &source("t"),
        &row,
        ("pg-clone", true),
        "the snapshot",
    ))
    .expect("pinned");
    assert_eq!(world.pins("t"), [pin_holder("pg-clone")]);
}

/// A clone cut off before its head (its superblock and clone base
/// written) is made by the same command again; one cut off after its
/// head is found.
#[test]
fn a_clone_cut_off_part_way_is_made_by_the_same_command() {
    let world = World::new();
    let vol = clone_remote("pg-clone").id;
    // Cut off before the head: the objects are there, the head is not
    // (made under refs of their own, which are dropped).
    let other_refs = Arc::new(ObjectRefStore::new(Arc::new(MemoryStore::new())));
    block_on(Engine::clone_volume_new(
        world.store.clone(),
        other_refs,
        vol,
        SIZE,
        source_remote().id,
        world.commit,
        engine_config(0, skynbd_engine::Encryption::Plain),
    ))
    .expect("the objects");
    assert_eq!(world.head(vol), None);
    let cloned = world.clone("pg-clone", "t").expect("made");
    assert_eq!(cloned.placed, Placed::Made);
    assert!(world.read(vol) == world.at_snapshot);
}

/// A name that is another volume's is refused with nothing written: one
/// that was served, a volume that `create` made, a clone of another
/// snapshot, and a clone written since it was made.
#[test]
fn a_clone_refuses_a_name_that_is_another_volumes() {
    let world = World::new();
    let other = world.write_source(9, 0x73);
    world.publish("u", other, MANIFEST);

    // Served: it has a lease.
    let served = clone_remote("served");
    world.clone("served", "t").expect("made");
    let taken = block_on(world.refs().lease_acquire(served.id, "node-a", 30_000)).expect("taken");
    assert!(matches!(taken, LeaseOutcome::Acquired(_)), "{taken:?}");
    // Made by create.
    let created = clone_remote("created");
    block_on(create(world.store.clone(), world.refs(), &created, SIZE)).expect("made");
    // A clone of `u`, asked as one of `t`.
    world.clone("of-u", "u").expect("made");
    // A clone written since.
    let written = clone_remote("written");
    world.clone("written", "t").expect("made");
    block_on(async {
        let mut engine = Engine::open(
            world.store.clone(),
            world.refs(),
            written.id,
            engine_config(0, skynbd_engine::Encryption::Plain),
        )
        .await
        .expect("opened");
        engine.write(0, &[0x99; BLOCK]).expect("a write");
        engine.commit(CommitKind::Flush).await.expect("a commit");
    });

    for (name, says) in [
        ("served", "has been served"),
        ("created", "not a clone"),
        ("of-u", "another volume or snapshot"),
        ("written", "holds data"),
    ] {
        let vol = clone_remote(name).id;
        let before = (world.objects(vol), world.head(vol));
        let refused = world.clone(name, "t").expect_err(name);
        assert!(refused.contains(says), "{name}: {refused}");
        assert!(refused.contains("another volume's"), "{name}: {refused}");
        assert_eq!((world.objects(vol), world.head(vol)), before, "{name}");
        if matches!(name, "created" | "of-u") {
            assert!(!world.pins("t").contains(&pin_holder(name)), "{name}");
        }
    }
}

/// The labels a clone gives the volume on this node are the snapshot's
/// four label areas, read at the clone's first commit: not the source's
/// head, which has moved since (label 0's first block was written
/// again).
#[test]
fn a_clones_labels_are_the_snapshots() {
    use skyzfs_uberblock::LABEL_SIZE;
    let world = World::new();
    world.write_source(8, 0x72);
    let cloned = world.clone("pg-clone", "t").expect("cloned");
    let vol = clone_remote("pg-clone").id;
    let labels =
        block_on(labels(world.store.clone(), world.refs(), vol, &cloned)).expect("the labels");
    let label = LABEL_SIZE;
    let at: Vec<u64> = labels.iter().map(|(at, _)| *at).collect();
    assert_eq!(at, [0, label, SIZE - 2 * label, SIZE - label]);
    for (at, data) in &labels {
        let at = *at as usize;
        assert_eq!(data.len(), label as usize);
        assert_eq!(
            data[..],
            world.at_snapshot[at..at + label as usize],
            "the label at {at}"
        );
    }
    assert_eq!(labels[0].1[0], 0x71, "the snapshot's byte, not the head's");
}

/// A snapshot published with no manifest (an empty one) is refused with
/// nothing pinned or made, unless the clone is asked for
/// `--without-manifest`: then it is made, as best effort, with the empty
/// manifest.
#[test]
fn a_snapshot_with_no_manifest_is_cloned_only_when_asked() {
    let world = World::new();
    world.publish("bare", world.commit, b"");
    let vol = clone_remote("pg-bare").id;
    let refused = world.clone("pg-bare", "bare").expect_err("refused");
    assert!(
        refused.contains("no ZFS manifest") && refused.contains("--without-manifest"),
        "{refused}"
    );
    assert!(world.pins("bare").is_empty());
    assert!(world.objects(vol).is_empty());

    let mut asked = source("bare");
    asked.without_manifest = true;
    let cloned = block_on(place(
        world.store.clone(),
        world.refs(),
        &clone_remote("pg-bare"),
        &asked,
    ))
    .expect("cloned as best effort");
    assert_eq!(cloned.placed, Placed::Made);
    assert!(cloned.manifest.is_empty());
    assert_eq!(world.pins("bare"), [pin_holder("pg-bare")]);
    assert_eq!(world.read(vol), world.at_snapshot);
}

/// Objects of a clone of `commit` under the name `name`, cut off before
/// its head: its superblock and clone base, with no head (made under
/// refs of their own, which are dropped).
fn begun(world: &World, name: &str, commit: skynbd_types::CommitHash, size: u64) {
    let vol = clone_remote(name).id;
    let throwaway = Arc::new(ObjectRefStore::new(Arc::new(MemoryStore::new())));
    block_on(Engine::clone_volume_new(
        world.store.clone(),
        throwaway,
        vol,
        size,
        source_remote().id,
        commit,
        engine_config(0, skynbd_engine::Encryption::Plain),
    ))
    .expect("the objects");
    assert_eq!(world.head(vol), None);
}

/// A name with no head under which another clone was begun (a clone of
/// another snapshot, or of another size) is refused before the pin, with
/// nothing written and no pin left (D2 of #210's review).
#[test]
fn a_name_begun_as_another_clone_is_refused_with_no_pin() {
    let world = World::new();
    let other = world.write_source(9, 0x73);
    world.publish("u", other, MANIFEST);
    begun(&world, "cut-u", other, SIZE);
    begun(&world, "cut-big", world.commit, 2 * SIZE);
    for (name, says) in [
        ("cut-u", "begun as a clone of another volume or snapshot"),
        ("cut-big", "a superblock of"),
    ] {
        let vol = clone_remote(name).id;
        let before = world.objects(vol);
        let refused = world.clone(name, "t").expect_err(name);
        assert!(refused.contains(says), "{name}: {refused}");
        assert!(refused.contains("another volume's"), "{name}: {refused}");
        assert_eq!(world.objects(vol), before, "{name}");
        assert_eq!(world.head(vol), None, "{name}");
        assert!(world.pins("t").is_empty(), "{name}: {:?}", world.pins("t"));
    }
}

/// An object store that answers that no key of `vol` exists, as a store
/// read before another command wrote them would: the objects are there
/// all the same for every other call. A read of the key `unread` fails,
/// as a store that stops answering would.
struct Blind {
    inner: Mem,
    vol: VolumeId,
    unread: Option<String>,
}

#[async_trait::async_trait]
impl ObjectStore for Blind {
    async fn put(&self, key: &str, data: bytes::Bytes) -> skynbd_store::Result<()> {
        self.inner.put(key, data).await
    }
    async fn get(
        &self,
        key: &str,
        range: Option<std::ops::Range<u64>>,
    ) -> skynbd_store::Result<bytes::Bytes> {
        if self.unread.as_deref() == Some(key) {
            return Err(skynbd_store::StoreError::Backend(format!(
                "{key}: the store stopped answering"
            )));
        }
        self.inner.get(key, range).await
    }
    async fn exists(&self, key: &str) -> skynbd_store::Result<bool> {
        if key.starts_with(&keys::volume_prefix(self.vol)) {
            return Ok(false);
        }
        self.inner.exists(key).await
    }
    async fn list(&self, prefix: &str) -> skynbd_store::Result<Vec<String>> {
        self.inner.list(prefix).await
    }
    async fn delete(&self, key: &str) -> skynbd_store::Result<()> {
        self.inner.delete(key).await
    }
    async fn get_versioned(&self, key: &str) -> skynbd_store::Result<(bytes::Bytes, String)> {
        self.inner.get_versioned(key).await
    }
    async fn put_if(
        &self,
        key: &str,
        data: bytes::Bytes,
        pre: skynbd_store::Precondition,
    ) -> skynbd_store::Result<String> {
        self.inner.put_if(key, data, pre).await
    }
}

/// Another clone begun under the name after `place` looked (its objects
/// unseen by the look): the engine refuses it past the pin, and the pin
/// is released, since the name is not a clone of this snapshot (D2 of
/// #210's review).
#[test]
fn a_clone_refused_past_its_pin_releases_it() {
    let world = World::new();
    let other = world.write_source(9, 0x73);
    world.publish("u", other, MANIFEST);
    begun(&world, "raced", other, SIZE);
    let vol = clone_remote("raced").id;
    let before = world.objects(vol);
    let blind = Arc::new(Blind {
        inner: world.store.clone(),
        vol,
        unread: None,
    });
    let refused = block_on(place(
        blind,
        world.refs(),
        &clone_remote("raced"),
        &source("t"),
    ))
    .expect_err("refused");
    assert!(refused.contains("another volume's"), "{refused}");
    assert!(!refused.contains("could not be released"), "{refused}");
    assert_eq!(world.objects(vol), before);
    assert!(world.pins("t").is_empty(), "{:?}", world.pins("t"));
    assert_eq!(
        world.pin_row("t", "raced"),
        None,
        "the pin's row goes with it"
    );
}

/// A failure once the clone is in object storage, pinned (its labels
/// unread), is told apart from one before it, which leaves nothing the
/// same command needs (N4 of #210's review): only the first says that
/// the clone is kept. A limit run out before the place is done says that
/// the pin may be kept (S6).
#[test]
fn a_failure_past_the_place_is_told_apart_from_one_before_it() {
    use std::sync::atomic::Ordering::Relaxed;
    let world = World::new();
    let remote = clone_remote("unread");
    let blind = Arc::new(Blind {
        inner: world.store.clone(),
        vol: clone_remote("nobody").id,
        unread: Some(keys::superblock(remote.id, 0)),
    });
    let reached = Reached::default();
    let failed = block_on(place_and_label(
        blind,
        world.refs(),
        (&remote, &source("t"), Placing::MakeOrFind),
        &reached.placed,
    ))
    .expect_err("the labels are not read");
    assert!(failed.contains("opening the clone"), "{failed}");
    assert!(world.head(remote.id).is_some(), "the clone is made");
    assert!(world.pins("t").contains(&pin_holder("unread")));
    reached.begun.store(true, Relaxed);
    reached.ended.store(true, Relaxed);
    assert_eq!(
        not_cloned(failed.clone(), &reached, "clone:unread"),
        NotCloned::Placed(failed)
    );

    let reached = Reached::default();
    let refused = block_on(place_and_label(
        world.store.clone(),
        world.refs(),
        (
            &clone_remote("none"),
            &source("no-such-snapshot"),
            Placing::MakeOrFind,
        ),
        &reached.placed,
    ))
    .expect_err("no such snapshot");
    reached.begun.store(true, Relaxed);
    reached.ended.store(true, Relaxed);
    assert_eq!(
        not_cloned(refused.clone(), &reached, "clone:none"),
        NotCloned::Refused(refused)
    );

    // The command's path to the place passes on what it asked: a place
    // that may only find, with no clone under the name, is refused with
    // nothing pinned or made (#221's review at 48d06c9, S1).
    let reached = Reached::default();
    let absent = clone_remote("absent");
    let refused = block_on(place_and_label(
        world.store.clone(),
        world.refs(),
        (&absent, &source("t"), Placing::FindOnly),
        &reached.placed,
    ))
    .expect_err("nothing to find");
    assert!(refused.contains("is not there"), "{refused}");
    assert!(!reached.placed.load(Relaxed));
    assert_eq!(world.head(absent.id), None);
    assert!(world.objects(absent.id).is_empty());
    assert!(!world.pins("t").contains(&pin_holder("absent")));

    let cut_off = Reached::default();
    cut_off.begun.store(true, Relaxed);
    let NotCloned::Refused(why) = not_cloned("no answer".into(), &cut_off, "clone:slow") else {
        panic!("refused before the place");
    };
    assert!(
        why.starts_with("no answer, before the clone was made or found there")
            && why.contains("the pin clone:slow on the snapshot may be kept"),
        "{why}"
    );
    cut_off.placed.store(true, Relaxed);
    assert_eq!(
        not_cloned("no answer".into(), &cut_off, "clone:slow"),
        NotCloned::Placed("no answer".into())
    );
    let never = Reached::default();
    assert_eq!(
        not_cloned("no runtime".into(), &never, "clone:slow"),
        NotCloned::Refused("no runtime".into())
    );
}

/// How far the work went is kept by [`within_placing`] itself, around the
/// work it is given (S13 of #210's review): a work that ends refused
/// before the place says only why; one cut off by the limit before the
/// place says that the pin may be kept; one cut off after the place
/// leaves the clone placed.
///
/// Plants: the work's end never marked; its beginning never marked.
#[test]
fn how_far_a_place_went_is_kept_around_the_work() {
    use std::sync::atomic::Ordering::Relaxed;
    use std::time::Duration;
    let short = Duration::from_millis(50);
    let long = Duration::from_secs(60);
    let refused = within_placing(long, "clone:none", |_placed| async {
        Err::<(), _>("no snapshot t".to_string())
    });
    assert_eq!(refused, Err(NotCloned::Refused("no snapshot t".into())));

    let cut_off = within_placing(short, "clone:slow", |_placed| async move {
        tokio::time::sleep(long).await;
        Ok(())
    });
    let Err(NotCloned::Refused(why)) = cut_off else {
        panic!("refused before the place: {cut_off:?}");
    };
    assert!(
        why.contains("did not answer within")
            && why.contains("the pin clone:slow on the snapshot may be kept"),
        "{why}"
    );

    let placed = within_placing(short, "clone:slow", |placed| async move {
        placed.store(true, Relaxed);
        tokio::time::sleep(long).await;
        Ok(())
    });
    assert!(matches!(placed, Err(NotCloned::Placed(_))), "{placed:?}");
}

/// Refs that answer that the volume `vol` has no head and no lease the
/// first time each is asked, as refs read before another clone of the
/// name swapped its head in (and was served) would. With `swap_in`,
/// another volume takes the name just before the clone's head swap: its
/// superblock is written over the clone's and its head swapped in first,
/// so that the clone's swap loses to it.
struct Headless {
    inner: Arc<ObjectRefStore<Mem>>,
    vol: VolumeId,
    asked: std::sync::atomic::AtomicBool,
    leased: std::sync::atomic::AtomicBool,
    swap_in: Option<(Mem, bytes::Bytes)>,
}

#[async_trait::async_trait]
impl RefStore for Headless {
    fn expectation(&self) -> skynbd_refs::RefExpectation {
        self.inner.expectation()
    }

    async fn get(
        &self,
        vol: VolumeId,
        name: &str,
    ) -> skynbd_refs::Result<Option<skynbd_refs::RefValue>> {
        if vol == self.vol
            && name == "head"
            && !self.asked.swap(true, std::sync::atomic::Ordering::Relaxed)
        {
            return Ok(None);
        }
        self.inner.get(vol, name).await
    }
    async fn compare_and_swap(
        &self,
        vol: VolumeId,
        name: &str,
        expected: Option<skynbd_refs::RefValue>,
        new_commit: Option<skynbd_types::CommitHash>,
    ) -> skynbd_refs::Result<skynbd_refs::CasOutcome> {
        if let Some((store, superblock)) = self
            .swap_in
            .as_ref()
            .filter(|_| vol == self.vol && name == "head" && expected.is_none())
        {
            store
                .put(&keys::superblock(vol, 0), superblock.clone())
                .await
                .expect("the other volume's superblock");
            let theirs = self
                .inner
                .compare_and_swap(vol, "head", None, Some([0xee; 32]))
                .await?;
            assert!(matches!(theirs, skynbd_refs::CasOutcome::Committed(_)));
        }
        self.inner
            .compare_and_swap(vol, name, expected, new_commit)
            .await
    }
    async fn list(
        &self,
        vol: VolumeId,
    ) -> skynbd_refs::Result<Vec<(String, skynbd_refs::RefValue)>> {
        self.inner.list(vol).await
    }
    fn watch(&self) -> tokio::sync::broadcast::Receiver<skynbd_refs::RefEvent> {
        self.inner.watch()
    }
    async fn transact(&self, vol: VolumeId, ops: Vec<RefOp>) -> skynbd_refs::Result<TxnOutcome> {
        self.inner.transact(vol, ops).await
    }
    async fn transact_as(
        &self,
        vol: VolumeId,
        ops: Vec<RefOp>,
        holder: &str,
        epoch: u64,
    ) -> skynbd_refs::Result<TxnOutcome> {
        self.inner.transact_as(vol, ops, holder, epoch).await
    }
    async fn pins(&self, vol: VolumeId, name: &str) -> skynbd_refs::Result<Vec<String>> {
        self.inner.pins(vol, name).await
    }
    async fn meta_get(&self, vol: VolumeId, key: &str) -> skynbd_refs::Result<Option<Vec<u8>>> {
        self.inner.meta_get(vol, key).await
    }
    async fn meta_list(
        &self,
        vol: VolumeId,
        prefix: &str,
    ) -> skynbd_refs::Result<Vec<(String, Vec<u8>)>> {
        self.inner.meta_list(vol, prefix).await
    }
    async fn lease_acquire(
        &self,
        vol: VolumeId,
        holder: &str,
        ttl_ms: u64,
    ) -> skynbd_refs::Result<LeaseOutcome> {
        self.inner.lease_acquire(vol, holder, ttl_ms).await
    }
    async fn lease_renew(
        &self,
        vol: VolumeId,
        holder: &str,
        epoch: u64,
        ttl_ms: u64,
    ) -> skynbd_refs::Result<skynbd_refs::RenewOutcome> {
        self.inner.lease_renew(vol, holder, epoch, ttl_ms).await
    }
    async fn lease_release(&self, vol: VolumeId, holder: &str) -> skynbd_refs::Result<()> {
        self.inner.lease_release(vol, holder).await
    }
    async fn lease_get(&self, vol: VolumeId) -> skynbd_refs::Result<Option<skynbd_refs::Lease>> {
        if vol == self.vol && !self.leased.swap(true, std::sync::atomic::Ordering::Relaxed) {
            return Ok(None);
        }
        self.inner.lease_get(vol).await
    }
}

/// Two clones of one name at once (S3 of #210's review): the one whose
/// head swap loses looks at the head the other swapped in, and takes it
/// as found where it is as a clone of the snapshot leaves it. Where the
/// other has been served or written since, it is refused, and the pin,
/// which may be the other's too, is kept.
#[test]
fn a_clone_that_loses_the_head_swap_takes_the_others() {
    let world = World::new();
    for (name, after) in [
        ("twin", None),
        ("twin-served", Some("has been served")),
        ("twin-written", Some("holds data")),
    ] {
        let remote = clone_remote(name);
        let made = world.clone(name, "t").expect("the other clone");
        let mut head = made.base;
        if name == "twin-served" {
            let taken =
                block_on(world.refs().lease_acquire(remote.id, "node-a", 30_000)).expect("taken");
            assert!(matches!(taken, LeaseOutcome::Acquired(_)), "{taken:?}");
        }
        if name == "twin-written" {
            head = block_on(async {
                let mut engine = Engine::open(
                    world.store.clone(),
                    world.refs(),
                    remote.id,
                    engine_config(0, skynbd_engine::Encryption::Plain),
                )
                .await
                .expect("opened");
                engine.write(0, &[0x99; BLOCK]).expect("a write");
                engine.commit(CommitKind::Flush).await.expect("a commit");
                engine.head_commit_hash()
            });
        }
        let racing = Arc::new(Headless {
            inner: world.refs(),
            vol: remote.id,
            asked: std::sync::atomic::AtomicBool::new(false),
            leased: std::sync::atomic::AtomicBool::new(false),
            swap_in: None,
        });
        let placed = block_on(place(world.store.clone(), racing, &remote, &source("t")));
        match after {
            Some(says) => {
                let refused = placed.expect_err(name);
                assert!(refused.contains(says), "{name}: {refused}");
            }
            None => {
                let found = placed.expect(name);
                assert_eq!(found.placed, Placed::Found, "{name}");
                assert_eq!(found.base, made.base, "{name}: the other's head");
            }
        }
        assert_eq!(world.head(remote.id), Some(head), "{name}");
        assert!(world.pins("t").contains(&pin_holder(name)), "{name}");
    }
}

/// A clone whose head swap loses to another volume, not a clone of this
/// snapshot (N3 of #210's review: a volume of another size, as one made
/// again under the name after a delete would be): refused as another
/// volume's, and the pin, this attempt's alone, is released with its row.
#[test]
fn a_clone_that_loses_the_head_swap_to_another_volume_releases_its_pin() {
    let world = World::new();
    let remote = clone_remote("lost");
    let superblock = block_on(
        world
            .store
            .get(&keys::superblock(source_remote().id, 0), None),
    )
    .expect("the source's superblock");
    let mut theirs = Superblock::decode(&superblock).expect("decoded");
    (theirs.vol_id, theirs.size) = (remote.id, 2 * SIZE);
    let racing = Arc::new(Headless {
        inner: world.refs(),
        vol: remote.id,
        asked: std::sync::atomic::AtomicBool::new(false),
        leased: std::sync::atomic::AtomicBool::new(false),
        swap_in: Some((
            world.store.clone(),
            theirs.encode().expect("encoded").into(),
        )),
    });
    let refused =
        block_on(place(world.store.clone(), racing, &remote, &source("t"))).expect_err("refused");
    assert!(
        refused.contains(&format!("holds {} bytes", 2 * SIZE)),
        "{refused}"
    );
    assert!(refused.contains("another volume's"), "{refused}");
    assert!(!refused.contains("could not be released"), "{refused}");
    assert_eq!(world.head(remote.id), Some([0xee; 32]), "the other's head");
    assert!(world.pins("t").is_empty(), "{:?}", world.pins("t"));
    assert_eq!(
        world.pin_row("t", "lost"),
        None,
        "the pin's row goes with it"
    );
}

/// A name with a head whose clone base names the snapshot but whose
/// superblock is of another size is another volume's (S3 of #210's
/// review): refused before the pin.
#[test]
fn a_clone_of_another_size_under_the_name_is_refused() {
    let world = World::new();
    world.clone("resized", "t").expect("made");
    let vol = clone_remote("resized").id;
    block_on(async {
        let key = keys::superblock(vol, 0);
        let mut superblock =
            Superblock::decode(&world.store.get(&key, None).await.expect("read")).expect("decoded");
        superblock.size = 2 * SIZE;
        world
            .store
            .put(&key, superblock.encode().expect("encoded").into())
            .await
            .expect("written");
    });
    block_on(world.refs().transact(
        source_remote().id,
        vec![RefOp::Unpin {
            name: snap_ref("t"),
            holder: pin_holder("resized"),
        }],
    ))
    .expect("unpinned");
    let before = world.objects(vol);
    let refused = world.clone("resized", "t").expect_err("refused");
    assert!(
        refused.contains(&format!("holds {} bytes", 2 * SIZE)),
        "{refused}"
    );
    assert_eq!(world.objects(vol), before);
    assert!(world.pins("t").is_empty());
}

/// A source whose size is not a whole number of MiB, which no volume on
/// this node is, is refused before anything is pinned or made (S1 of
/// #210's review).
#[test]
fn a_source_of_no_whole_number_of_mib_is_refused_with_nothing_made() {
    let world = World::new();
    block_on(async {
        let key = keys::superblock(source_remote().id, 0);
        let mut superblock =
            Superblock::decode(&world.store.get(&key, None).await.expect("read")).expect("decoded");
        superblock.size = SIZE + 4096;
        world
            .store
            .put(&key, superblock.encode().expect("encoded").into())
            .await
            .expect("written");
    });
    let vol = clone_remote("odd").id;
    let refused = world.clone("odd", "t").expect_err("refused");
    assert!(refused.contains("not a whole number of MiB"), "{refused}");
    assert!(world.pins("t").is_empty());
    assert!(world.objects(vol).is_empty());
}

/// A clone's bound under the least this node allows for the snapshot's
/// size (M3.8, step 1) is refused once the size is read and before
/// anything is pinned or made: no pin, nothing under the clone's name
/// in the bucket, and the refusal is the bound's own ([`Unplaced::Bound`],
/// exit 2 at the command), in the design note's words. A bound of
/// exactly the least is placed.
#[test]
fn a_clone_bound_under_the_least_is_refused_before_the_pin_with_nothing_made() {
    let world = World::new();
    let dirty_data_max = 64 << 20;
    let least = skyzfs_local::inplace::bound::least(SIZE, dirty_data_max);
    let bounded = |bytes: u64| Source {
        bound: Some(skyzfs_local::volume::Bound {
            bytes,
            dirty_data_max,
        }),
        ..source("t")
    };
    let remote = clone_remote("pg-bounded");
    let under = least.total() - 1;
    let words = crate::bound::under_least("clone", under, &least, dirty_data_max);
    assert!(words.starts_with(&format!(
        "skyzfsd clone: --bound {under} is under the least this node allows, {} bytes:",
        least.total()
    )));
    let refused = block_on(place_checked(
        world.store.clone(),
        world.refs(),
        &remote,
        &bounded(under),
        Placing::MakeOrFind,
    ))
    .expect_err("refused");
    assert_eq!(refused, Unplaced::Bound(words.clone()));
    assert!(world.pins("t").is_empty());
    assert!(world.objects(remote.id).is_empty());
    // `place` says it in the same words.
    let refused = block_on(place(
        world.store.clone(),
        world.refs(),
        &remote,
        &bounded(under),
    ))
    .expect_err("refused");
    assert_eq!(refused, words);
    assert!(world.pins("t").is_empty());
    assert!(world.objects(remote.id).is_empty());
    // The command's path keeps it apart: the inner refusal, with the
    // place not done.
    let reached = Reached::default();
    let refused = block_on(place_and_label(
        world.store.clone(),
        world.refs(),
        (&remote, &bounded(under), Placing::MakeOrFind),
        &reached.placed,
    ));
    assert_eq!(refused.map(|done| done.map(|_| ())), Ok(Err(words)));
    assert!(!reached.placed.load(Ordering::Relaxed));
    assert!(world.pins("t").is_empty());
    assert!(world.objects(remote.id).is_empty());
    // At exactly the least: made and pinned.
    let made = block_on(place(
        world.store.clone(),
        world.refs(),
        &remote,
        &bounded(least.total()),
    ))
    .expect("placed");
    assert_eq!(made.placed, Placed::Made);
    assert_eq!(world.pins("t"), [pin_holder("pg-bounded")]);
    assert!(!world.objects(remote.id).is_empty());
}

/// `create` refuses a name with no head under which a clone was begun,
/// with nothing written; the clone's own command then takes it (D3 of
/// #210's review).
#[test]
fn create_refuses_a_name_where_a_clone_was_begun() {
    let world = World::new();
    begun(&world, "begun", world.commit, SIZE);
    let remote = clone_remote("begun");
    let before = world.objects(remote.id);
    let refused =
        block_on(create(world.store.clone(), world.refs(), &remote, SIZE)).expect_err("refused");
    assert!(refused.contains("a clone was begun"), "{refused}");
    assert_eq!(world.objects(remote.id), before);
    assert_eq!(world.head(remote.id), None);
    let cloned = world.clone("begun", "t").expect("the clone's command");
    assert_eq!(cloned.placed, Placed::Made);
}

/// `clone --kill-at` (test hooks): each step in object storage is
/// reached once, as it lands, and in the order `place` takes them; a
/// clone taken again by the same command lands none of the engine's
/// writes, and is killed at no step of them. (The recorder stands in
/// for the kill, so the clone goes on to its end.)
#[cfg(all(target_os = "linux", feature = "test-hooks"))]
#[test]
fn every_kill_step_in_object_storage_is_reached_once_as_it_lands() {
    use std::sync::Mutex;
    let world = World::new();
    for step in &Step::ALL[..5] {
        let name = format!("kill-{}", step.name());
        let remote = clone_remote(&name);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let die: kill::Die = {
            let (seen, store, refs, vol) = (
                Arc::clone(&seen),
                world.store.clone(),
                world.refs(),
                remote.id,
            );
            Arc::new(move |at: &str| {
                // What the step names is there when it is reached (read on
                // a thread of its own: the call is inside the place's
                // runtime).
                let check = || {
                    block_on(async {
                        match at {
                            "pin" => refs
                                .pins(source_remote().id, &snap_ref("t"))
                                .await
                                .is_ok_and(|pins| pins.len() == 1),
                            "superblock" => store
                                .exists(&keys::superblock(vol, 0))
                                .await
                                .unwrap_or(false),
                            "clone-base" => {
                                store.exists(&keys::clone_base(vol)).await.unwrap_or(false)
                            }
                            "commit" => store
                                .list(&format!("{}commit/", keys::volume_prefix(vol)))
                                .await
                                .is_ok_and(|keys| keys.len() == 1),
                            "head" => refs.get(vol, "head").await.is_ok_and(|head| head.is_some()),
                            _ => false,
                        }
                    })
                };
                let landed =
                    std::thread::scope(|scope| scope.spawn(check).join()).expect("the check");
                seen.lock().expect("the list").push((at.to_owned(), landed));
            })
        };
        let killing = |step: Step| {
            (
                Arc::new(kill::StepStore::new(
                    world.store.clone(),
                    remote.id,
                    step,
                    die.clone(),
                )),
                Arc::new(kill::StepRefs::new(
                    world.refs(),
                    remote.id,
                    &name,
                    step,
                    die.clone(),
                )),
            )
        };
        let (objects, refs) = killing(*step);
        block_on(place(objects, refs, &remote, &source("t"))).expect("made");
        assert_eq!(
            *seen.lock().expect("the list"),
            [(step.name().to_owned(), true)],
            "{name}"
        );
        // Taken again: the pin lands again (a set insert), nothing else.
        seen.lock().expect("the list").clear();
        let (objects, refs) = killing(*step);
        let again = block_on(place(objects, refs, &remote, &source("t"))).expect("found");
        assert_eq!(again.placed, Placed::Found);
        let expected: Vec<(String, bool)> = match step {
            Step::Pin => vec![("pin".to_owned(), true)],
            _ => Vec::new(),
        };
        assert_eq!(*seen.lock().expect("the list"), expected, "{name} again");
    }
}

/// Refs that, right after a transaction that pins lands, make `then` on
/// the source's refs (a retire, or a publish again, landing between the
/// pin and the clone's read of the snapshot's ref), or fail that read
/// where `fail` is set.
struct AfterPin {
    inner: Arc<ObjectRefStore<Mem>>,
    then: std::sync::Mutex<Option<Vec<RefOp>>>,
    fail: bool,
    pinned: std::sync::atomic::AtomicBool,
}

impl AfterPin {
    fn new(world: &World, then: Option<Vec<RefOp>>, fail: bool) -> Arc<Self> {
        Arc::new(Self {
            inner: world.refs(),
            then: std::sync::Mutex::new(then),
            fail,
            pinned: std::sync::atomic::AtomicBool::new(false),
        })
    }
}

#[async_trait::async_trait]
impl RefStore for AfterPin {
    fn expectation(&self) -> skynbd_refs::RefExpectation {
        self.inner.expectation()
    }

    async fn get(
        &self,
        vol: VolumeId,
        name: &str,
    ) -> skynbd_refs::Result<Option<skynbd_refs::RefValue>> {
        if self.fail && name.starts_with("snap/") && self.pinned.load(Ordering::Relaxed) {
            return Err(skynbd_refs::RefError::Backend("the read failed".into()));
        }
        self.inner.get(vol, name).await
    }
    async fn compare_and_swap(
        &self,
        vol: VolumeId,
        name: &str,
        expected: Option<skynbd_refs::RefValue>,
        new_commit: Option<skynbd_types::CommitHash>,
    ) -> skynbd_refs::Result<skynbd_refs::CasOutcome> {
        self.inner
            .compare_and_swap(vol, name, expected, new_commit)
            .await
    }
    async fn list(
        &self,
        vol: VolumeId,
    ) -> skynbd_refs::Result<Vec<(String, skynbd_refs::RefValue)>> {
        self.inner.list(vol).await
    }
    fn watch(&self) -> tokio::sync::broadcast::Receiver<skynbd_refs::RefEvent> {
        self.inner.watch()
    }
    async fn transact(&self, vol: VolumeId, ops: Vec<RefOp>) -> skynbd_refs::Result<TxnOutcome> {
        let pins = ops.iter().any(|op| matches!(op, RefOp::Pin { .. }));
        let outcome = self.inner.transact(vol, ops).await?;
        if pins && outcome == TxnOutcome::Committed {
            self.pinned.store(true, Ordering::Relaxed);
            let then = self.then.lock().expect("then").take();
            if let Some(then) = then {
                let landed = self.inner.transact(vol, then).await?;
                assert_eq!(landed, TxnOutcome::Committed, "the move lands");
            }
        }
        Ok(outcome)
    }
    async fn transact_as(
        &self,
        vol: VolumeId,
        ops: Vec<RefOp>,
        holder: &str,
        epoch: u64,
    ) -> skynbd_refs::Result<TxnOutcome> {
        self.inner.transact_as(vol, ops, holder, epoch).await
    }
    async fn pins(&self, vol: VolumeId, name: &str) -> skynbd_refs::Result<Vec<String>> {
        self.inner.pins(vol, name).await
    }
    async fn meta_get(&self, vol: VolumeId, key: &str) -> skynbd_refs::Result<Option<Vec<u8>>> {
        self.inner.meta_get(vol, key).await
    }
    async fn meta_list(
        &self,
        vol: VolumeId,
        prefix: &str,
    ) -> skynbd_refs::Result<Vec<(String, Vec<u8>)>> {
        self.inner.meta_list(vol, prefix).await
    }
    async fn lease_acquire(
        &self,
        vol: VolumeId,
        holder: &str,
        ttl_ms: u64,
    ) -> skynbd_refs::Result<LeaseOutcome> {
        self.inner.lease_acquire(vol, holder, ttl_ms).await
    }
    async fn lease_renew(
        &self,
        vol: VolumeId,
        holder: &str,
        epoch: u64,
        ttl_ms: u64,
    ) -> skynbd_refs::Result<skynbd_refs::RenewOutcome> {
        self.inner.lease_renew(vol, holder, epoch, ttl_ms).await
    }
    async fn lease_release(&self, vol: VolumeId, holder: &str) -> skynbd_refs::Result<()> {
        self.inner.lease_release(vol, holder).await
    }
    async fn lease_get(&self, vol: VolumeId) -> skynbd_refs::Result<Option<skynbd_refs::Lease>> {
        self.inner.lease_get(vol).await
    }
}

/// `snap/t` retired (its ref and row deleted), or published again at
/// another commit, as the world's refs have it now.
fn moves(world: &World) -> [(&'static str, Vec<RefOp>); 2] {
    let now = block_on(world.refs().get(source_remote().id, &snap_ref("t")))
        .expect("read")
        .expect("snap/t");
    [
        (
            "retired as it was pinned",
            vec![
                RefOp::CasRef {
                    name: snap_ref("t"),
                    expected: Some(now),
                    new_commit: None,
                },
                RefOp::MetaDelete {
                    key: snap_row_key("t"),
                },
            ],
        ),
        (
            "published again at another commit",
            vec![RefOp::CasRef {
                name: snap_ref("t"),
                expected: Some(now),
                new_commit: Some([0x5a; 32]),
            }],
        ),
    ]
}

/// A retire, or a publish again, that lands between the clone's pin and
/// its read of the snapshot's ref after it (the window a retire's look
/// for pins leaves, D1 of #210's review): the clone is refused by name,
/// nothing is made, and the pin and its row are let go. Mutants: no read
/// after the pin; the read's commit not compared; the pin kept.
#[test]
fn a_snapshot_moved_as_it_is_pinned_is_not_cloned_and_the_pin_goes() {
    for index in 0..2 {
        let world = World::new();
        let (says, then) = moves(&world)[index].clone();
        let remote = clone_remote("pg-clone");
        let refused = block_on(place(
            world.store.clone(),
            AfterPin::new(&world, Some(then), false),
            &remote,
            &source("t"),
        ))
        .expect_err(says);
        assert!(refused.contains(says), "{says}: {refused}");
        assert!(refused.contains("nothing was made"), "{says}: {refused}");
        assert!(world.objects(remote.id).is_empty(), "{says}");
        assert!(world.pins("t").is_empty(), "{says}: {:?}", world.pins("t"));
        assert_eq!(world.pin_row("t", "pg-clone"), None, "{says}");
    }
}

/// The same where the clone was found under the name (made by an earlier
/// run, which pinned it): refused, and the pin, which may be that
/// clone's, is kept. And where the read after the pin fails: refused,
/// nothing made, the pin kept. Mutants: the found clone's pin let go; a
/// failed read taken as the ref unmoved, or the pin let go on it.
#[test]
fn a_found_clone_or_a_failed_read_keeps_the_pin() {
    for index in 0..2 {
        let world = World::new();
        let made = world.clone("pg-clone", "t").expect("made");
        let (says, then) = moves(&world)[index].clone();
        let remote = clone_remote("pg-clone");
        let refused = block_on(place(
            world.store.clone(),
            AfterPin::new(&world, Some(then), false),
            &remote,
            &source("t"),
        ))
        .expect_err(says);
        assert!(refused.contains(says), "{says}: {refused}");
        assert!(refused.contains("is kept"), "{says}: {refused}");
        assert_eq!(world.head(remote.id), Some(made.base), "{says}");
        assert_eq!(world.pins("t"), [pin_holder("pg-clone")], "{says}");
        assert_eq!(
            world.pin_row("t", "pg-clone"),
            Some(encode_pin_row(&world.commit)),
            "{says}"
        );
    }
    let world = World::new();
    let remote = clone_remote("pg-clone");
    let refused = block_on(place(
        world.store.clone(),
        AfterPin::new(&world, None, true),
        &remote,
        &source("t"),
    ))
    .expect_err("a failed read");
    assert!(refused.contains("again after its pin"), "{refused}");
    assert!(refused.contains("is kept"), "{refused}");
    assert!(world.objects(remote.id).is_empty());
    assert_eq!(world.pins("t"), [pin_holder("pg-clone")]);
}

/// A clone's pin holds the snapshot against a retire of its commit, and
/// not against a retire of the name published again since (D1 of #210's
/// review, through the uploader's own retire). Mutant: the pin's row not
/// written, or written with another commit.
#[test]
fn a_clones_pin_holds_its_commit_against_a_retire() {
    use skyzfs_upload::remote::{Remote as _, Retired};
    let world = World::new();
    world.clone("pg-clone", "t").expect("cloned");
    let mut remote = skyzfs_upload::EngineRemote::new(
        world.store.clone(),
        world.refs(),
        source_remote().id,
        engine_config(0, skynbd_engine::Encryption::Plain),
    );
    assert_eq!(
        block_on(remote.retire("t", world.commit)),
        Ok(Retired::Pinned(vec![pin_holder("pg-clone")]))
    );
    let again = world.write_source(10, 0x74);
    block_on(async {
        let now = world
            .refs()
            .get(source_remote().id, &snap_ref("t"))
            .await
            .expect("read")
            .expect("snap/t");
        let outcome = world
            .refs()
            .transact(
                source_remote().id,
                vec![RefOp::CasRef {
                    name: snap_ref("t"),
                    expected: Some(now),
                    new_commit: Some(again),
                }],
            )
            .await
            .expect("published again");
        assert_eq!(outcome, TxnOutcome::Committed);
    });
    assert_eq!(block_on(remote.retire("t", again)), Ok(Retired::Retired));
}

/// Where the directory holds this clone's record, the place only finds
/// (#221's review, F2, and the lead's ruling): with no volume under the
/// name it is refused with nothing pinned or made, where a place that
/// may make makes it; a clone found with its pin is taken, and the pin
/// is not taken again; a clone found whose pin is gone is refused, and
/// no pin is taken. Mutants: the find-only place made the clone; it
/// pinned the snapshot; it took a clone with no pin.
#[test]
fn a_place_that_only_finds_pins_and_makes_nothing() {
    let world = World::new();
    let remote = clone_remote("pg-clone");
    let refused = block_on(place_as(
        world.store.clone(),
        world.refs(),
        &remote,
        &source("t"),
        Placing::FindOnly,
    ))
    .expect_err("nothing to find");
    assert!(
        refused.contains("is not there")
            && refused.contains("Nothing was pinned or made")
            && refused.ends_with("or clone into another directory"),
        "{refused}"
    );
    assert_eq!(world.head(remote.id), None);
    assert!(world.objects(remote.id).is_empty());
    assert!(world.pins("t").is_empty());

    let made = world.clone("pg-clone", "t").expect("made");
    let found = block_on(place_as(
        world.store.clone(),
        world.refs(),
        &remote,
        &source("t"),
        Placing::FindOnly,
    ))
    .expect("found");
    assert_eq!(found.placed, Placed::Found);
    assert_eq!(found.base, made.base);
    assert_eq!(world.pins("t"), [pin_holder("pg-clone")]);

    // A pin whose row records another commit (the name as published
    // before) does not hold this one by the retire's rule, so it is
    // refused, and the pin and its row are left as they are (#221's
    // review at 48d06c9). A row that cannot be decoded holds it, as for
    // the retire.
    let set_row = |row: Vec<u8>| {
        let put = block_on(world.refs().transact(
            source_remote().id,
            vec![RefOp::MetaPut {
                key: pin_row_key("t", &pin_holder("pg-clone")),
                value: row,
            }],
        ))
        .expect("put");
        assert!(matches!(put, skynbd_refs::TxnOutcome::Committed));
    };
    let ours = world.pin_row("t", "pg-clone").expect("a row");
    assert_eq!(ours, encode_pin_row(&world.commit));
    let earlier = [0x5a; 32];
    set_row(encode_pin_row(&earlier));
    let refused = block_on(place_as(
        world.store.clone(),
        world.refs(),
        &remote,
        &source("t"),
        Placing::FindOnly,
    ))
    .expect_err("another commit");
    assert!(
        refused.contains("was taken on the commit 5a5a")
            && refused.contains("the pin does not hold it")
            && refused.contains("Nothing was pinned or made; the pin is kept")
            && refused.ends_with(AGAIN),
        "{refused}"
    );
    assert_eq!(world.pins("t"), [pin_holder("pg-clone")]);
    assert_eq!(
        world.pin_row("t", "pg-clone"),
        Some(encode_pin_row(&earlier))
    );
    assert_eq!(world.head(remote.id), Some(made.base));
    set_row(b"not a row".to_vec());
    let found = block_on(place_as(
        world.store.clone(),
        world.refs(),
        &remote,
        &source("t"),
        Placing::FindOnly,
    ))
    .expect("a row not decoded holds it");
    assert_eq!(found.placed, Placed::Found);
    assert_eq!(world.pin_row("t", "pg-clone"), Some(b"not a row".to_vec()));
    set_row(ours);

    let unpinned = block_on(world.refs().transact(
        source_remote().id,
        vec![RefOp::Unpin {
            name: snap_ref("t"),
            holder: pin_holder("pg-clone"),
        }],
    ))
    .expect("unpinned");
    assert!(matches!(unpinned, skynbd_refs::TxnOutcome::Committed));
    let refused = block_on(place_as(
        world.store.clone(),
        world.refs(),
        &remote,
        &source("t"),
        Placing::FindOnly,
    ))
    .expect_err("no pin");
    assert!(
        refused.contains("holds no pin clone:pg-clone")
            && refused.contains("Nothing was pinned or made")
            && refused.ends_with(AGAIN),
        "{refused}"
    );
    assert!(world.pins("t").is_empty(), "no pin is taken");
    assert_eq!(world.head(remote.id), Some(made.base));
}

/// `skyzfsd clone`'s own path with this bucket (M3.8, step 1, and the
/// review of #241): the command for `cloning`, with the place and the
/// labels as `skyzfsd clone` asks them ([`place_and_label`]), here.
fn clone_here(world: &World, cloning: &crate::cli::Cloning) -> crate::commands::Output {
    crate::commands::clone_placed(
        cloning,
        *b"0123456789abcdef",
        None,
        |remote, source, placing| {
            let reached = Reached::default();
            match block_on(place_and_label(
                world.store.clone(),
                world.refs(),
                (remote, source, placing),
                &reached.placed,
            )) {
                Ok(Ok(done)) => Ok(done),
                Ok(Err(words)) => Err(NotCloned::Bound(words)),
                Err(why) => Err(NotCloned::Refused(why)),
            }
        },
    )
}

/// Every file in `dir`, by name, with its bytes.
fn files_in(dir: &std::path::Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    std::fs::read_dir(dir)
        .expect("the directory")
        .map(|entry| {
            let entry = entry.expect("an entry");
            let name = entry.file_name().to_string_lossy().into_owned();
            (name, std::fs::read(entry.path()).expect("its bytes"))
        })
        .collect()
}

/// A bounded clone run again with its bound, through the real place,
/// after this node's `zfs_dirty_data_max` was raised so that the least
/// for the snapshot's size is now above that bound, is done (the lead's
/// ruling for M3.8's ruling (3) and the note's item 4: a volume that
/// ran before keeps running; the floor is checked where a clone is
/// made, not on a run again): exit 0, its volume found as the same
/// command left it, every file in its directory as it was (the volume
/// file keeps the parameter it recorded), no pin added and nothing
/// added under the clone's name in the bucket. A new clone with that
/// bound on that node is refused with exit 2 and nothing made. Mutants:
/// the bound checked on the find-only place; the find-only place given
/// the bound with the parameter read now.
#[test]
fn a_bounded_clone_run_again_after_dirty_data_max_was_raised_is_done_as_it_was() {
    use crate::cli::Exit;
    let world = World::new();
    let keep = tempfile::tempdir().expect("a directory");
    let parameter = keep.path().join("zfs_dirty_data_max");
    let gib: u64 = 1 << 30;
    std::fs::write(&parameter, format!("{gib}\n")).expect("the parameter");
    let bound = skyzfs_local::inplace::bound::least(SIZE, gib).total();
    let asked = |dir: &str, name: &str| crate::cli::Cloning {
        dir: keep.path().join(dir),
        run_dir: keep.path().join("run"),
        remote: clone_remote(name),
        source: source("t"),
        manifest_out: None,
        kill_at: None,
        bound: Some(bound),
        dirty_data_max: parameter.clone(),
        key: crate::cli::KeyOptions::default(),
    };
    let first = asked("volume", "pg-bounded");
    let made = clone_here(&world, &first);
    assert_eq!(made.exit, Exit::Done, "{}", made.err);
    assert!(made.out.contains("(made)"), "{}", made.out);
    let before = files_in(&first.dir);
    let objects = world.objects(first.remote.id);
    assert_eq!(world.pins("t"), [pin_holder("pg-bounded")]);

    // The parameter doubled: the bound is now under the least.
    std::fs::write(&parameter, format!("{}\n", 2 * gib)).expect("the parameter");
    let raised = skyzfs_local::inplace::bound::least(SIZE, 2 * gib).total();
    assert!(bound < raised, "{bound} {raised}");

    let again = clone_here(&world, &first);
    assert_eq!(again.exit, Exit::Done, "{}", again.err);
    assert!(
        again.out.contains("found as the same command left it"),
        "{}",
        again.out
    );
    assert_eq!(files_in(&first.dir), before, "the directory was changed");
    let volume = skyzfs_local::volume::Volume::read(
        &skyzfs_local::fs::FsDir::new(&first.dir).expect("the directory"),
    )
    .expect("its file");
    assert_eq!(
        volume.bound,
        Some(skyzfs_local::volume::Bound {
            bytes: bound,
            dirty_data_max: gib
        })
    );
    assert_eq!(world.pins("t"), [pin_holder("pg-bounded")]);
    assert_eq!(world.objects(first.remote.id), objects);

    // A new clone with that bound on this node: exit 2, nothing made.
    let other = asked("other", "pg-other");
    let refused = clone_here(&world, &other);
    assert_eq!(refused.exit, Exit::Usage, "{refused:?}");
    assert!(refused.err.contains("Nothing was made"), "{}", refused.err);
    assert_eq!(world.pins("t"), [pin_holder("pg-bounded")]);
    assert!(world.objects(other.remote.id).is_empty());
}

/// The emap of commit `from` of volume `from_vol` put under the name of
/// commit `onto` of `onto_vol`, as a writer of the bucket can (the
/// encryption design, §1: nothing ties an emap's columns to the tree).
pub(super) fn plant_emap(
    store: &Mem,
    (from_vol, from): (VolumeId, skynbd_types::CommitHash),
    (onto_vol, onto): (VolumeId, skynbd_types::CommitHash),
) {
    block_on(async {
        let raw = store
            .get(&keys::emap(from_vol, &from), None)
            .await
            .expect("the emap");
        let header = skynbd_format::decode_emap_header(&raw).expect("its header");
        let body = skynbd_format::emap_header_end(&raw).expect("its header");
        let shards = header
            .shards
            .iter()
            .map(|&(off, len)| {
                (len > 0).then(|| {
                    let at = body + off as usize;
                    skynbd_format::decode_emap_shard(&raw[at..at + len as usize]).expect("a shard")
                })
            })
            .collect();
        let planted = skynbd_format::encode_emap(onto, header.shard_bytes, header.objects, shards)
            .expect("encoded");
        store
            .put(&keys::emap(onto_vol, &onto), planted.into())
            .await
            .expect("planted");
    });
}

/// M4.5b: no open of the daemon takes an emap, so one planted in the
/// bucket under the clone's first commit, holding the source's head
/// (label 0 written again), changes nothing the clone reads. The
/// control: an open that takes emaps reads the planted map's bytes.
#[test]
fn a_clones_labels_never_come_from_an_emap() {
    use skyzfs_uberblock::LABEL_SIZE;
    let world = World::new();
    let moved = world.write_source(8, 0x72);
    let cloned = world.clone("pg-clone", "t").expect("cloned");
    let vol = clone_remote("pg-clone").id;
    block_on(async {
        let engine = Engine::open(
            world.store.clone(),
            world.refs(),
            source_remote().id,
            engine_config(0, skynbd_engine::Encryption::Plain),
        )
        .await
        .expect("the source");
        assert_eq!(engine.head_commit_hash(), moved);
        engine.write_emap().await.expect("the source's emap");
    });
    plant_emap(
        &world.store,
        (source_remote().id, moved),
        (vol, cloned.base),
    );

    let taking = block_on(Engine::open_at_commit(
        world.store.clone(),
        world.refs(),
        vol,
        cloned.base,
        skynbd_engine::EngineConfig {
            use_emap: true,
            ..engine_config(0, skynbd_engine::Encryption::Plain)
        },
    ))
    .expect("opened");
    let planted = block_on(taking.read(0, BLOCK as u64)).expect("read");
    assert_eq!(planted[0], 0x72, "the control: the planted map is taken");

    let labels =
        block_on(labels(world.store.clone(), world.refs(), vol, &cloned)).expect("the labels");
    assert_eq!(labels[0].0, 0);
    assert_eq!(labels[0].1.len(), LABEL_SIZE as usize);
    assert_eq!(labels[0].1[0], 0x71, "the snapshot's byte, not the emap's");
    assert_eq!(labels[0].1[..], world.at_snapshot[..LABEL_SIZE as usize]);
}
