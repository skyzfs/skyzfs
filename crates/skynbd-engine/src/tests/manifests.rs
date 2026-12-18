//! E-T20 and E-T21 (the engine plan's §5.1): every snapshot manifest an
//! encrypted engine writes is sealed (§1.9), through the one function
//! every writer calls; and the old mark-and-sweep `Engine::gc`, which
//! would delete every sealed manifest, is refused on an encrypted engine
//! (§1.8, Q9).

use std::collections::BTreeSet;

use skynbd_format::{
    open_zfs_manifest, Codec, CommitKind, FormatError, SnapKind, SnapshotManifest,
};
use skynbd_refs::{MemoryRefStore, ObjectRefStore, RefStore};
use skynbd_store::{MemoryStore, ObjectStore};
use skynbd_types::{CommitHash, SnapId, VolumeId};

use super::segments::create_sealed;
use super::*;
use crate::{snapshot_manifest_bytes, zfs_manifest_bytes, Engine, EngineError};

type Result<T> = std::result::Result<T, String>;

/// The keys of `v`'s snapshot manifests.
async fn manifests<S: ObjectStore>(store: &S, v: VolumeId) -> Result<BTreeSet<String>> {
    let prefix = format!("{}snap/", keys::volume_prefix(v));
    Ok(named("a list of manifests", store.list(&prefix).await)?
        .into_iter()
        .collect())
}

/// The snapshot id a manifest's key names.
fn snap_of(key: &str) -> Result<SnapId> {
    let last = key.rsplit('/').next().unwrap_or_default();
    named(
        "a manifest's snapshot id",
        ulid::Ulid::from_string(last).map(SnapId),
    )
}

/// The three manifest writers of the engine, each as `op` runs on `e`:
/// its ref's name and its commit.
async fn write_one<S: ObjectStore + Clone, R: RefStore>(
    e: &mut Engine<S, R>,
    op: &str,
) -> Result<(&'static str, CommitHash)> {
    match op {
        "snapshot_create" => {
            let (_, c) = named(op, e.snapshot_create("a").await)?;
            Ok(("snap/a", c))
        }
        "snapshot_alias" => Ok(("snap/b", named(op, e.snapshot_alias("a", "b").await)?)),
        _ => {
            named("a write", e.write(8192, &[4; 4096]))?;
            match named(op, e.rpo_advance().await)? {
                Some(c) => Ok(("rpo", c)),
                None => Err(format!("{op}: no advance")),
            }
        }
    }
}

const WRITERS: [&str; 3] = ["snapshot_create", "snapshot_alias", "rpo_advance"];

/// E-T20 (B5; plant P-E11): `snapshot_create`, `snapshot_alias` and
/// `rpo_advance` on an encrypted engine each write one `snap/` object,
/// which opens with `open_sealed` for the snapshot id of its key and
/// names its ref and commit, and which a plain decoder refuses. The
/// control: the same calls on a plain engine write SSNP v1 that the plain
/// decoder reads, as before. And the one function each writer calls:
/// plain, `encode()`'s bytes (and a ZFS manifest's own bytes); sealed,
/// bytes that open for the manifest's volume (and a ZFS manifest that
/// opens against its plaintext's length and hash).
pub(super) fn check_every_manifest_an_encrypted_engine_writes_is_sealed() -> Result<()> {
    run(async {
        let k = key();
        let store = MemoryStore::new();
        let v = vol(0x60);
        let mut e = create_sealed(&store, v, &k, sealed_cfg(&k)).await?;
        named("a write", e.write(0, &[1; 4096]))?;
        for op in WRITERS {
            let before = manifests(&store, v).await?;
            let (ref_name, commit) = write_one(&mut e, op).await?;
            let new: Vec<String> = (manifests(&store, v).await?)
                .difference(&before)
                .cloned()
                .collect();
            let [key] = new.as_slice() else {
                return Err(format!("{op} wrote the manifests {new:?}"));
            };
            let snap = snap_of(key)?;
            let bytes = named("a manifest", store.get(key, None).await)?;
            let m = SnapshotManifest::open_sealed(&bytes, &k, v, snap)
                .map_err(|e| format!("{op}'s manifest: {e:?}"))?;
            if m.ref_name != ref_name || m.commit != commit || m.snap_id != snap {
                return Err(format!("{op}'s manifest names {m:?}"));
            }
            if !matches!(
                SnapshotManifest::decode(&bytes),
                Err(FormatError::SealedWherePlain { .. })
            ) {
                return Err(format!("{op}'s manifest is read by a plain decoder"));
            }
        }

        // The control: a plain engine's manifests, as before.
        let p = vol(0x50);
        let cfg = EngineConfig {
            shard_bytes: SHARD,
            ..EngineConfig::default()
        };
        let mut pe = named(
            "a plain create",
            Engine::create_volume(store.clone(), MemoryRefStore::new(), p, SIZE, cfg).await,
        )?;
        named("a plain write", pe.write(0, &[1; 4096]))?;
        for op in WRITERS {
            let before = manifests(&store, p).await?;
            let (ref_name, commit) = write_one(&mut pe, op).await?;
            let new: Vec<String> = (manifests(&store, p).await?)
                .difference(&before)
                .cloned()
                .collect();
            let [key] = new.as_slice() else {
                return Err(format!("the control: {op} wrote the manifests {new:?}"));
            };
            let bytes = named("a manifest", store.get(key, None).await)?;
            let m = named("a plain manifest", SnapshotManifest::decode(&bytes))?;
            if m.ref_name != ref_name || m.commit != commit || m.snap_id != snap_of(key)? {
                return Err(format!("the control: {op}'s manifest names {m:?}"));
            }
            if named("its encode", m.encode())? != bytes {
                return Err(format!("the control: {op}'s manifest is not encode()'s"));
            }
        }

        // The one function.
        let m = SnapshotManifest {
            snap_id: SnapId(ulid::Ulid::from_bytes(id(0x90))),
            vol_id: v,
            ref_name: "snap/t".into(),
            commit: [7; 32],
            parent_snap: None,
            kind: SnapKind::Manual,
            created_at_ms: 1_753_000_000_000,
        };
        let plain = named(
            "a plain manifest's bytes",
            snapshot_manifest_bytes(&Encryption::Plain, &m),
        )?;
        if plain != named("its encode", m.encode())? {
            return Err("a plain manifest's bytes are not encode()'s".into());
        }
        let sealed = named(
            "a sealed manifest's bytes",
            snapshot_manifest_bytes(&Encryption::Sealed(Arc::clone(&k)), &m),
        )?;
        let opened = named(
            "a sealed manifest opened",
            SnapshotManifest::open_sealed(&sealed, &k, v, m.snap_id),
        )?;
        if opened != m {
            return Err(format!("a sealed manifest opened as {opened:?}"));
        }
        let zfs = b"a pool's manifest, as the agent gave it".to_vec();
        let plain_zfs = named(
            "a plain ZFS manifest's bytes",
            zfs_manifest_bytes(&Encryption::Plain, &zfs, v),
        )?;
        if plain_zfs != zfs {
            return Err("a plain ZFS manifest's bytes are not its own".into());
        }
        let sealed_zfs = named(
            "a sealed ZFS manifest's bytes",
            zfs_manifest_bytes(&Encryption::Sealed(Arc::clone(&k)), &zfs, v),
        )?;
        let hash = *blake3::hash(&zfs).as_bytes();
        let opened = named(
            "a sealed ZFS manifest opened",
            open_zfs_manifest(&sealed_zfs, &k, v, zfs.len() as u32, &hash),
        )?;
        if opened != zfs {
            return Err("a sealed ZFS manifest opened as other bytes".into());
        }
        Ok(())
    })
}

#[test]
fn every_manifest_an_encrypted_engine_writes_is_sealed() {
    check_every_manifest_an_encrypted_engine_writes_is_sealed().unwrap();
}

/// Every object under `v`'s prefix.
async fn objects<S: ObjectStore>(store: &S, v: VolumeId) -> Result<BTreeSet<String>> {
    Ok(named("a list", store.list(&keys::volume_prefix(v)).await)?
        .into_iter()
        .collect())
}

/// E-T21 (Q9; plant P-E12): `Engine::gc` on an encrypted engine with a
/// live snapshot (its manifest sealed) and garbage (commits that no ref
/// reaches) is refused `Encrypted`, with no request, and every object is
/// still there. On a plain engine a sealed manifest a bucket writer put
/// there is refused, not skipped (and so not deleted as a manifest whose
/// ref is gone): nothing is deleted. The control: the same plain volume
/// without it is collected.
pub(super) fn check_the_old_gc_is_refused_on_an_encrypted_engine() -> Result<()> {
    run(async {
        let k = key();
        let rec = Recording::new();
        let v = vol(0x60);
        let mut e = create_sealed(&rec, v, &k, sealed_cfg(&k)).await?;
        for i in 0..3u8 {
            named("a write", e.write(0, &[i; 4096]))?;
            named("a commit", e.commit(CommitKind::Flush).await)?;
        }
        named("a snapshot", e.snapshot_create("a").await)?;
        let before = objects(&rec.inner, v).await?;
        rec.clear();
        let got = e.gc().await;
        let after = objects(&rec.inner, v).await?;
        if !matches!(got, Err(EngineError::Encrypted(_))) || !rec.log().is_empty() {
            return Err(format!(
                "Engine::gc on an encrypted engine: {got:?}; requests {}",
                rec.log().len()
            ));
        }
        if after != before {
            return Err(format!(
                "Engine::gc on an encrypted engine deleted {:?}",
                before.difference(&after).collect::<Vec<_>>()
            ));
        }

        // A plain engine, a sealed manifest among its own.
        let p = vol(0x50);
        let cfg = EngineConfig {
            shard_bytes: SHARD,
            ..EngineConfig::default()
        };
        let mut pe = named(
            "a plain create",
            Engine::create_volume(rec.clone(), ObjectRefStore::new(rec.clone()), p, SIZE, cfg)
                .await,
        )?;
        for i in 0..3u8 {
            named("a plain write", pe.write(0, &[i; 4096]))?;
            named("a plain commit", pe.commit(CommitKind::Flush).await)?;
        }
        let (_, p_head) = named("a plain snapshot", pe.snapshot_create("a").await)?;
        let stray = SnapshotManifest {
            snap_id: SnapId(ulid::Ulid::from_bytes(id(0x90))),
            vol_id: p,
            ref_name: "snap/gone".into(),
            commit: p_head,
            parent_snap: None,
            kind: SnapKind::Manual,
            created_at_ms: 1_753_000_000_000,
        };
        let stray_key = keys::snapshot(p, stray.snap_id);
        put(
            &rec.inner,
            &stray_key,
            named("a sealed manifest", stray.seal(&k, p))?,
        )
        .await?;
        let before = objects(&rec.inner, p).await?;
        rec.clear();
        let got = pe.gc().await;
        let after = objects(&rec.inner, p).await?;
        if !matches!(
            got,
            Err(EngineError::Format(FormatError::SealedWherePlain { .. }))
        ) || after != before
        {
            return Err(format!(
                "a plain gc over a sealed manifest: {got:?}; deleted {:?}",
                before.difference(&after).collect::<Vec<_>>()
            ));
        }
        // The control: without it, the garbage is collected.
        named("the stray removed", rec.inner.delete(&stray_key).await)?;
        let got = named("a plain gc", pe.gc().await)?;
        if got.swept_objects == 0 {
            return Err(format!("the control: a plain gc swept nothing: {got:?}"));
        }
        Ok(())
    })
}

#[test]
fn the_old_gc_is_refused_on_an_encrypted_engine() {
    check_the_old_gc_is_refused_on_an_encrypted_engine().unwrap();
}
