//! Step f7's tests of `clone` and `delete --clone` with the key (the
//! daemon plan's §1.8): D-T18 `clones_and_tools_take_the_key` (its clone
//! and delete halves: an encrypted clone made with a stand-in KDF slower
//! than the place's limit, its `sb.copy`, `remote` version 2 and mark, a
//! mark of another volume replaced; the sealed manifest held to its row;
//! `delete --clone` with the key), D-T16 `every_store_agrees_with_its_volume`
//! (the clone's pin and the delete's release given a store of the other
//! kind: refused before any request), and the plant P-D9 (`plants`).
//!
//! Object storage is a `MemoryStore`, the source an encrypted volume
//! made as `create` makes one, and the commands run as `skyzfsd` runs
//! them, but for the KDF (`crate::keyed::testing::Stub`) and the steps
//! (`crate::keyed::testing::Bucket`: `sb/0` read from the store).

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use skynbd_refs::{ObjectRefStore, RefOp, RefStore};
use skynbd_store::{MemoryStore, ObjectStore};
use skynbd_types::{SnapId, VolumeId};
use skyzfs_crypt::LineageKey;
use skyzfs_local::inplace::CommittedCut;
use skyzfs_upload::mark::{read_mark, Identity, MarkFile, MarkFiles as _};
use skyzfs_upload::publish::{manifest_key, snap_ref, snap_row_key, SnapRow};

use super::delete::{connected_keyed, delete_keyed, NotDeleted};
use super::tests::{clone_remote, source, source_remote, Mem, MANIFEST, SIZE};
use super::*;
use crate::cli::{Cloning, Deleting, Exit, KeyOptions};
use crate::encrypted::{DirFiles, SB_COPY};
use crate::keyed::testing::{self, Bucket, Counting, SealedVolume, Stub};
use crate::keyed::KeyRun;

/// The place's limit in these tests; the stand-in KDF of the clone
/// takes longer ([`SLOW`]).
const LIMIT: Duration = Duration::from_millis(1000);

/// The stand-in KDF's run in the clone: longer than [`LIMIT`].
const SLOW: Duration = Duration::from_millis(1500);

/// A bucket with the encrypted volume `pg-data`, written and published
/// as `snap/t` with its sealed ZFS manifest.
struct World {
    source: SealedVolume,
}

impl World {
    fn new() -> World {
        let store: Mem = Arc::new(MemoryStore::new());
        let source = SealedVolume::new(store, &source_remote().name, SIZE, 7);
        let world = World { source };
        let commit = world.source.write(7, 0x71);
        let sealed = world.sealed_manifest(MANIFEST);
        world.publish("t", commit, sealed, MANIFEST.len() as u32, MANIFEST);
        world
    }

    fn store(&self) -> Mem {
        Arc::clone(&self.source.store)
    }

    fn key(&self) -> Arc<LineageKey> {
        Arc::clone(&self.source.key)
    }

    fn refs(&self) -> Arc<ObjectRefStore<Mem>> {
        self.source.refs()
    }

    /// `manifest` sealed for the source, as the publish stores it.
    fn sealed_manifest(&self, manifest: &[u8]) -> Vec<u8> {
        skynbd_format::seal_zfs_manifest(manifest, &self.source.key, self.source.remote.id)
            .expect("sealed")
    }

    /// Publish `commit` as `snap/<name>`, the object `stored` its
    /// manifest, the row saying `len` and the hash of `hashed`.
    fn publish(&self, name: &str, commit: CommitHash, stored: Vec<u8>, len: u32, hashed: &[u8]) {
        let snap = SnapId(ulid::Ulid::new());
        let row = SnapRow {
            cut: CommittedCut {
                state: [1; 16],
                number: 3,
                group: 7,
            },
            commit,
            snap,
            manifest_len: len,
            manifest_hash: *blake3::hash(hashed).as_bytes(),
        };
        let vol = self.source.remote.id;
        self.source.block_on(async {
            self.source
                .store
                .put(&manifest_key(vol, snap), stored.into())
                .await
                .expect("the manifest");
            let outcome = self
                .refs()
                .transact(
                    vol,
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

    /// The clone `name`'s place, pinning the source's key.
    fn clone_remote(&self, name: &str) -> Remote {
        clone_remote(name).encrypted(crate::keyed::pinned(&self.source.key).expect("pinned"))
    }

    fn pins(&self, snapshot: &str) -> Vec<String> {
        self.source
            .block_on(self.refs().pins(self.source.remote.id, &snap_ref(snapshot)))
            .expect("the pins")
    }

    fn sb0(&self, vol: VolumeId) -> Option<Vec<u8>> {
        self.source
            .block_on(self.source.store.get(&keys::superblock(vol, 0), None))
            .ok()
            .map(|bytes| bytes.to_vec())
    }

    /// [`place_keyed`] in this bucket, through refs sealed under `key`
    /// (plain refs with none).
    fn place(
        &self,
        remote: &Remote,
        snapshot: &str,
        key: Option<&Arc<LineageKey>>,
    ) -> Result<Cloned, Unplaced> {
        let refs = match key {
            Some(key) => Arc::new(ObjectRefStore::sealed(self.store(), Arc::clone(key))),
            None => Arc::new(ObjectRefStore::new(self.store())),
        };
        self.source.block_on(place_keyed(
            self.store(),
            refs,
            remote,
            &source(snapshot),
            Placing::MakeOrFind,
            key,
        ))
    }
}

/// What `skyzfsd clone` calls (`place_within`), on `store` within
/// `limit`.
fn place_in(
    store: &Mem,
    limit: Duration,
    (remote, source, placing): (&Remote, &Source, Placing),
    key: Option<Arc<LineageKey>>,
) -> Result<PlacedClone, NotCloned> {
    let store = Arc::clone(store);
    within_placing(limit, &pin_holder(&remote.name), |placed| async move {
        let refs = Arc::new(match &key {
            Some(key) => ObjectRefStore::sealed(Arc::clone(&store), Arc::clone(key)),
            None => ObjectRefStore::new(Arc::clone(&store)),
        });
        let done = place_and_label_keyed(
            Arc::clone(&store),
            Arc::clone(&refs),
            (remote, source, placing),
            key.as_ref(),
            &placed,
        )
        .await;
        with_sealed(done, &store, &refs, remote, key.as_ref()).await
    })
    .and_then(|done| done.map_err(NotCloned::Bound))
}

/// `skyzfsd clone` of `snap/t` as the clone `name` into `dir`, with
/// `options`.
fn cloning(keep: &Path, dir: &Path, name: &str, options: KeyOptions) -> Cloning {
    Cloning {
        dir: dir.into(),
        run_dir: keep.join("run"),
        remote: clone_remote(name),
        source: source("t"),
        manifest_out: Some(keep.join(format!("{name}.manifest"))),
        kill_at: None,
        bound: None,
        dirty_data_max: keep.join("no-zfs-module-here"),
        key: options,
    }
}

/// `skyzfsd clone`, the KDF `kdf`, the steps `steps`.
fn clone_command(
    world: &World,
    cloning: &Cloning,
    steps: &mut Bucket<Mem>,
    kdf: &Stub,
) -> crate::commands::Output {
    let store = world.store();
    crate::commands::clone_keyed(
        cloning,
        [3; 16],
        None,
        &mut KeyRun { steps, kdf },
        |remote, source, placing, key| place_in(&store, LIMIT, (remote, source, placing), key),
    )
}

/// A mark of another volume of the same lineage and key.
fn foreign_mark(world: &World) -> MarkFile {
    let identity = crate::encrypted::identity_of(world.source.remote.id, &world.source.key)
        .expect("an identity");
    MarkFile {
        identity: Identity {
            volume: clone_remote("another-volume").id,
            ..identity
        },
        seq: 9,
        body: [1; 32],
        head: [2; 32],
        rows: [3; 32],
        inflight: None,
        refused: None,
        snaps: BTreeMap::new(),
    }
}

/// D-T18, the clone: the KDF slower than the place's limit runs outside
/// it, once, after the source's `sb/0` is read; the directory's mark of
/// another volume is replaced; `sb.copy` is the clone's `sb/0`, `remote`
/// version 2 pins the source's key, and `refs.mark` is the clone's at its
/// head. Run again, the same command finds it all and keeps its mark.
#[test]
fn clones_and_tools_take_the_key() {
    let world = World::new();
    let keep = tempfile::tempdir().expect("a directory");
    let dir = keep.path().join("clone");
    std::fs::create_dir(&dir).expect("the directory");
    DirFiles(dir.clone())
        .write(&foreign_mark(&world).encode())
        .expect("a mark of another volume");
    let options = testing::options(keep.path());
    let asked = cloning(keep.path(), &dir, "pg-sealed", options);
    let kdf = Stub::slow(SLOW);
    let mut steps = Bucket::new(world.store());
    let output = clone_command(&world, &asked, &mut steps, &kdf);
    assert_eq!(output.exit, Exit::Done, "{output:?}");
    assert!(
        output.err.contains("refs.mark was not this volume's"),
        "{}",
        output.err
    );
    assert_eq!(kdf.ran(), 1, "one KDF run, for slot 0");
    assert!(steps.not_dumpable, "made not dumpable");
    assert_eq!(
        steps.asked,
        vec!["pg-data".to_string()],
        "the source's sb/0"
    );
    let remote = world.clone_remote("pg-sealed");
    let sb0 = world.sb0(remote.id).expect("the clone's sb/0");
    assert_eq!(std::fs::read(dir.join(SB_COPY)).expect("sb.copy"), sb0);
    assert_eq!(
        crate::remote::read(&dir).expect("read"),
        Some(remote.clone()),
        "remote version 2, pinning the source's key"
    );
    let mark = read_mark(&DirFiles(dir.clone()))
        .expect("read")
        .expect("a mark");
    assert_eq!(
        mark.identity,
        crate::encrypted::identity_of(remote.id, &world.source.key).expect("an identity")
    );
    assert_eq!(Some(mark.head), world.source.head(remote.id));
    assert_eq!(
        std::fs::read(keep.path().join("pg-sealed.manifest")).expect("the manifest"),
        MANIFEST
    );
    // Run again: found, its own mark kept.
    let again = clone_command(&world, &asked, &mut steps, &kdf);
    assert_eq!(again.exit, Exit::Done, "{again:?}");
    assert!(!again.err.contains("refs.mark"), "{}", again.err);
    assert_eq!(read_mark(&DirFiles(dir.clone())).expect("read"), Some(mark));
    assert_eq!(std::fs::read(dir.join(SB_COPY)).expect("sb.copy"), sb0);
}

/// D-T18: a directory that holds another volume (its volume file and
/// its mark) is refused, and its mark is left as it was: a clone replaces
/// a mark only in a directory it has accepted (one with no volume, or
/// this clone's own).
#[test]
fn a_refused_directory_keeps_its_mark() {
    let world = World::new();
    let keep = tempfile::tempdir().expect("a directory");
    let dir = keep.path().join("another");
    std::fs::create_dir(&dir).expect("the directory");
    std::fs::write(
        dir.join(skyzfs_local::volume::VOLUME_NAME),
        b"another volume's file",
    )
    .expect("a volume file");
    let theirs = foreign_mark(&world);
    DirFiles(dir.clone())
        .write(&theirs.encode())
        .expect("a mark of another volume");
    let options = testing::options(keep.path());
    let asked = cloning(keep.path(), &dir, "pg-sealed", options);
    let kdf = Stub::default();
    let mut steps = Bucket::new(world.store());
    let output = clone_command(&world, &asked, &mut steps, &kdf);
    assert_eq!(output.exit, Exit::Error, "{output:?}");
    assert!(
        output.err.contains("holds a volume with no clone's record"),
        "{}",
        output.err
    );
    assert!(!output.err.contains("refs.mark"), "{}", output.err);
    assert_eq!(
        read_mark(&DirFiles(dir.clone())).expect("read"),
        Some(theirs),
        "the other volume's mark is left as it was"
    );
    assert!(world.pins("t").is_empty(), "nothing pinned");
}

/// D-T18: a clone of an encrypted source given no passphrase is
/// refused, saying so, with nothing pinned or written; one given a
/// passphrase for a plain source is a usage error before anything is
/// placed.
#[test]
fn a_clone_needs_the_key_of_its_source() {
    let world = World::new();
    let keep = tempfile::tempdir().expect("a directory");
    let dir = keep.path().join("clone");
    let asked = cloning(keep.path(), &dir, "pg-keyless", KeyOptions::default());
    let kdf = Stub::default();
    let mut steps = Bucket::new(world.store());
    let output = clone_command(&world, &asked, &mut steps, &kdf);
    assert_eq!(output.exit, Exit::Error, "{output:?}");
    assert!(
        output
            .err
            .contains("the source is encrypted: give its passphrase"),
        "{}",
        output.err
    );
    assert!(
        !output.err.contains("looking up the snapshot"),
        "{}",
        output.err
    );
    assert!(world.pins("t").is_empty());
    assert!(!dir.exists(), "nothing written");
    assert!(
        world.sb0(clone_remote("pg-keyless").id).is_none(),
        "nothing made in object storage"
    );
    // A plain source, given a passphrase.
    let plain = super::tests::World::new();
    let options = testing::options(keep.path());
    let asked = cloning(keep.path(), &dir, "pg-plain", options);
    let mut steps = Bucket::new(Arc::clone(&plain.store));
    let output = crate::commands::clone_keyed(
        &asked,
        [3; 16],
        None,
        &mut KeyRun {
            steps: &mut steps,
            kdf: &kdf,
        },
        |_, _, _, _| panic!("placed"),
    );
    assert_eq!(output.exit, Exit::Usage, "{output:?}");
    assert!(output.err.contains("is plain"), "{}", output.err);
    assert_eq!(kdf.ran(), 0);
}

/// D-T18, the manifest: a sealed manifest opened for the source and held
/// to its row: one whose stored length is not the row's, or whose
/// plaintext does not have the row's hash, is refused with nothing
/// pinned or made; the one the publish wrote gives its plaintext.
fn check_manifest_held_to_its_row() -> Result<(), String> {
    let world = World::new();
    let commit = world.source.head(world.source.remote.id).ok_or("no head")?;
    let sealed = world.sealed_manifest(MANIFEST);
    world.publish(
        "longer",
        commit,
        sealed.clone(),
        MANIFEST.len() as u32 + 1,
        MANIFEST,
    );
    let other: Vec<u8> = MANIFEST.iter().map(|b| b ^ 1).collect();
    world.publish("other", commit, sealed, MANIFEST.len() as u32, &other);
    let key = world.key();
    for (snapshot, what, words) in [
        ("longer", "another length", "its row says"),
        (
            "other",
            "another hash",
            "does not have the hash its row records",
        ),
    ] {
        let remote = world.clone_remote(&format!("pg-{snapshot}"));
        match world.place(&remote, snapshot, Some(&key)) {
            Err(Unplaced::Refused(why)) if why.contains(words) => {}
            other => {
                return Err(format!(
                    "a manifest of {what}: not refused as expected: {other:?}"
                ))
            }
        }
        if !world.pins(snapshot).is_empty() || world.sb0(remote.id).is_some() {
            return Err(format!(
                "a manifest of {what}: something was pinned or made"
            ));
        }
    }
    let remote = world.clone_remote("pg-good");
    let cloned = world
        .place(&remote, "t", Some(&key))
        .map_err(|e| format!("the manifest the publish wrote: {e:?}"))?;
    if cloned.manifest != MANIFEST {
        return Err("the plaintext is not the manifest".into());
    }
    Ok(())
}

#[test]
fn a_sealed_manifest_is_held_to_its_row() {
    check_manifest_held_to_its_row().expect("D-T18, the manifest");
}

/// D-T16, the clone's pin and the delete's release: a refs store of the
/// other kind than the volume's `remote` names is refused before any
/// request, in both directions.
#[test]
fn every_store_agrees_with_its_volume() {
    let world = World::new();
    let key = world.key();
    let sealed = world.clone_remote("pg-agree");
    let plain = clone_remote("pg-agree");
    let snapshot = source("t");
    // Plain refs for an encrypted volume, and sealed ones for a plain.
    let counted = Counting::new(world.store());
    let refs = Arc::new(ObjectRefStore::new(counted.clone()));
    let placed = world.source.block_on(place_keyed(
        counted.clone(),
        refs,
        &sealed,
        &snapshot,
        Placing::MakeOrFind,
        Some(&key),
    ));
    assert!(
        matches!(&placed, Err(Unplaced::Refused(why)) if why.contains("no request made")),
        "{placed:?}"
    );
    let refs = Arc::new(ObjectRefStore::sealed(counted.clone(), Arc::clone(&key)));
    let placed = world.source.block_on(place_keyed(
        counted.clone(),
        refs,
        &plain,
        &snapshot,
        Placing::MakeOrFind,
        None,
    ));
    assert!(
        matches!(&placed, Err(Unplaced::Refused(why)) if why.contains("no request made")),
        "{placed:?}"
    );
    let refs = ObjectRefStore::new(counted.clone());
    let deleted = world.source.block_on(delete_keyed(
        &counted,
        &refs,
        &sealed,
        "pg-data",
        delete::now_ms(),
        &|_| {},
        Some(&key),
    ));
    assert!(
        matches!(&deleted, Err(NotDeleted::Refused(why)) if why.contains("no request made")),
        "{deleted:?}"
    );
    let refs = ObjectRefStore::sealed(counted.clone(), Arc::clone(&key));
    let deleted = world.source.block_on(delete_keyed(
        &counted,
        &refs,
        &plain,
        "pg-data",
        delete::now_ms(),
        &|_| {},
        None,
    ));
    assert!(
        matches!(&deleted, Err(NotDeleted::Refused(why)) if why.contains("no request made")),
        "{deleted:?}"
    );
    assert_eq!(counted.asked(), 0, "no request");
}

/// `skyzfsd delete --clone` in this bucket, with `options`.
fn delete_command(
    world: &World,
    deleting: &Deleting,
    steps: &mut Bucket<Mem>,
    kdf: &Stub,
) -> crate::commands::Output {
    let store = world.store();
    crate::commands::delete_clone_keyed(
        deleting,
        &mut KeyRun { steps, kdf },
        |remote, source, key| {
            let refs = match &key {
                Some(key) => ObjectRefStore::sealed(Arc::clone(&store), Arc::clone(key)),
                None => ObjectRefStore::new(Arc::clone(&store)),
            };
            connected_keyed(
                (remote, source),
                LIMIT,
                || async { (Arc::clone(&store), refs) },
                &|_| {},
                key.as_deref(),
            )
        },
    )
}

/// D-T18, `delete --clone`: an encrypted clone's directory with no
/// passphrase is refused (exit 2) with nothing deleted; with one, the key
/// is opened from `--dir`'s `sb.copy` (no `sb/0` read), and the clone
/// and its pin are deleted. Without `--dir`, the key is the clone's
/// `sb/0`'s.
#[test]
fn delete_clone_takes_the_key() {
    let world = World::new();
    let keep = tempfile::tempdir().expect("a directory");
    let dir = keep.path().join("clone");
    let options = testing::options(keep.path());
    let asked = cloning(keep.path(), &dir, "pg-sealed", options.clone());
    let kdf = Stub::default();
    let mut steps = Bucket::new(world.store());
    let made = clone_command(&world, &asked, &mut steps, &kdf);
    assert_eq!(made.exit, Exit::Done, "{made:?}");
    let remote = world.clone_remote("pg-sealed");
    assert!(world.source.head(remote.id).is_some());
    let deleting = |key: KeyOptions, dir: Option<&Path>, name: &str| Deleting {
        remote: clone_remote(name),
        source: "pg-data".into(),
        dir: dir.map(Path::to_path_buf),
        kill_at: None,
        key,
    };
    // No passphrase: refused before anything is asked.
    let mut steps = Bucket::new(world.store());
    let refused = delete_command(
        &world,
        &deleting(KeyOptions::default(), Some(&dir), "pg-sealed"),
        &mut steps,
        &kdf,
    );
    assert_eq!(refused.exit, Exit::Usage, "{refused:?}");
    assert!(world.source.head(remote.id).is_some());
    // With it, from sb.copy.
    let deleted = delete_command(
        &world,
        &deleting(options.clone(), Some(&dir), "pg-sealed"),
        &mut steps,
        &kdf,
    );
    assert_eq!(deleted.exit, Exit::Done, "{deleted:?}");
    assert!(deleted.out.contains("deleted the clone"), "{}", deleted.out);
    assert!(steps.asked.is_empty(), "no sb/0 read: {:?}", steps.asked);
    assert!(steps.not_dumpable);
    assert_eq!(world.source.head(remote.id), None);
    assert!(world.sb0(remote.id).is_none());
    assert!(world.pins("t").is_empty());
    // Without --dir: the clone's sb/0.
    let other = world.clone_remote("pg-other");
    world
        .place(&other, "t", Some(&world.key()))
        .expect("placed");
    let deleted = delete_command(
        &world,
        &deleting(options, None, "pg-other"),
        &mut steps,
        &kdf,
    );
    assert_eq!(deleted.exit, Exit::Done, "{deleted:?}");
    assert_eq!(steps.asked, vec!["pg-other".to_string()]);
    assert_eq!(world.source.head(other.id), None);
}

mod plants {
    use super::*;
    use crate::clone::plant::{plant, Plant};

    fn caught(which: Plant, check: fn() -> Result<(), String>, expect: &str) {
        let planted = plant(which);
        let got = check();
        drop(planted);
        match got {
            Err(why) => {
                assert!(
                    why.contains(expect),
                    "{which:?} failed, but not as expected ({expect:?}): {why}"
                );
                eprintln!("{which:?} caught: {why}");
            }
            Ok(()) => panic!("{which:?} was not caught"),
        }
    }

    /// P-D9 `manifest-unchecked`, caught by D-T18: `clone` takes an
    /// opened `SZMN` without its row's length and hash.
    #[test]
    fn p_d9_manifest_unchecked_is_caught_by_d_t18() {
        caught(
            Plant::ManifestUnchecked,
            check_manifest_held_to_its_row,
            "a manifest of another length: not refused as expected: Ok(",
        );
    }
}
