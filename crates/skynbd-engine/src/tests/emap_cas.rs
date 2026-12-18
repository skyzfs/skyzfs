//! E-T17 and E-T18 (the engine plan's §5.1, the note's test 11): an
//! encrypted volume has no emap and no CAS object, whatever a caller asks
//! or a bucket writer puts there (§1.8).

use skynbd_format::CommitKind;
use skynbd_refs::{MemoryRefStore, ObjectRefStore, RefStore};
use skynbd_store::{MemoryStore, ObjectStore};
use skynbd_types::{SnapId, VolumeId};

use super::segments::{create_sealed, reopen};
use super::*;
use crate::prepared::PreparedSession;
use crate::{fsck, Engine, EngineError};

type Result<T> = std::result::Result<T, String>;

const KIB: u64 = 1024;

/// The prefix of `v`'s emaps.
fn emap_prefix(v: VolumeId) -> String {
    format!("{}emap/", keys::volume_prefix(v))
}

/// The requests of `log` that name an emap.
fn emap_requests(log: &[String]) -> Vec<String> {
    log.iter()
        .filter(|r| r.contains("/emap/"))
        .cloned()
        .collect()
}

/// A plain config of the tests' geometry.
fn plain_cfg(use_emap: bool) -> EngineConfig {
    EngineConfig {
        use_emap,
        shard_bytes: SHARD,
        ..EngineConfig::default()
    }
}

/// The bytes of an emap of another commit: a plain volume's, written by
/// its engine in a store of its own.
async fn another_commits_emap() -> Result<Vec<u8>> {
    let store = MemoryStore::new();
    let p = vol(0x58);
    let mut e = named(
        "another volume's create",
        Engine::create_volume(
            store.clone(),
            MemoryRefStore::new(),
            p,
            SIZE,
            plain_cfg(true),
        )
        .await,
    )?;
    named("another volume's write", e.write(0, &[9; 8192]))?;
    let head = named("another volume's commit", e.commit(CommitKind::Flush).await)?;
    named("another volume's emap", e.write_emap().await)?;
    let bytes = named(
        "another volume's emap read",
        store.get(&keys::emap(p, &head), None).await,
    )?;
    Ok(bytes.to_vec())
}

/// E-T17 (the note's test 11; plant P13): no emap on an encrypted volume.
/// `write_emap` is refused before any request; `snapshot_create` writes
/// no `emap/` object and asks for none; an emap of another commit planted
/// at the head is never asked for by an open, `open_at_commit` included,
/// with `use_emap` true or false (Q8); `fsck` skips the emap check and
/// asks for none. The control: a plain volume's open with `use_emap`
/// asks for its emap, and its `fsck` reads one planted there and finds
/// it unreadable.
pub(super) fn check_no_emap_on_an_encrypted_volume() -> Result<()> {
    run(async {
        let k = key();
        let rec = Recording::new();
        let v = vol(0x60);
        let cfg = EngineConfig {
            use_emap: true,
            ..sealed_cfg(&k)
        };
        let mut e = create_sealed(&rec, v, &k, cfg.clone()).await?;
        let data: Vec<u8> = (0..16 * KIB).map(|i| (i % 253) as u8).collect();
        named("a write", e.write(0, &data))?;
        named("a flush", e.commit(CommitKind::Flush).await)?;

        rec.clear();
        let got = e.write_emap().await;
        if !matches!(got, Err(EngineError::Encrypted(_))) || !rec.log().is_empty() {
            return Err(format!("write_emap: {got:?}; requests {:?}", rec.log()));
        }

        rec.clear();
        let (_, head) = named("snapshot_create", e.snapshot_create("a").await)?;
        let emaps = named("a list of emaps", rec.inner.list(&emap_prefix(v)).await)?;
        let asked = emap_requests(&rec.log());
        if !emaps.is_empty() || !asked.is_empty() {
            return Err(format!(
                "snapshot_create: emaps {emaps:?}; requests of an emap {asked:?}"
            ));
        }

        // An emap of another commit, planted at the head by a bucket
        // writer.
        let planted = another_commits_emap().await?;
        put(&rec.inner, &keys::emap(v, &head), planted).await?;
        for use_emap in [true, false] {
            let cfg = EngineConfig {
                use_emap,
                ..sealed_cfg(&k)
            };
            rec.clear();
            let opened = reopen(&rec, v, &k, cfg.clone()).await?;
            let read = named("a read", opened.read(0, 16 * KIB).await)?;
            let refs = ObjectRefStore::sealed(rec.clone(), Arc::clone(&k));
            let at = named(
                "open_at_commit",
                Engine::open_at_commit(rec.clone(), refs, v, head, cfg).await,
            )?;
            let read_at = named("a read at the commit", at.read(0, 16 * KIB).await)?;
            let asked = emap_requests(&rec.log());
            if !asked.is_empty() {
                return Err(format!(
                    "a sealed open with use_emap {use_emap} asked for an emap: {asked:?}"
                ));
            }
            if read != data || read_at != data {
                return Err(format!("a sealed open with use_emap {use_emap}: a read"));
            }
        }

        rec.clear();
        let refs = ObjectRefStore::sealed(rec.clone(), Arc::clone(&k));
        let report = named(
            "fsck",
            fsck(&rec, &refs, v, &Encryption::Sealed(Arc::clone(&k))).await,
        )?;
        let asked = emap_requests(&rec.log());
        if !report.ok() || !asked.is_empty() {
            return Err(format!(
                "fsck of an encrypted volume: {report:?}; requests of an emap {asked:?}"
            ));
        }

        // The control: a plain volume's open and fsck read its emap.
        let p = vol(0x50);
        let mut pe = named(
            "a plain create",
            Engine::create_volume(
                rec.clone(),
                ObjectRefStore::new(rec.clone()),
                p,
                SIZE,
                plain_cfg(true),
            )
            .await,
        )?;
        named("a plain write", pe.write(0, &data))?;
        let p_head = named("a plain flush", pe.commit(CommitKind::Flush).await)?;
        put(&rec.inner, &keys::emap(p, &p_head), b"not an emap".to_vec()).await?;
        rec.clear();
        named(
            "a plain open",
            Engine::open(
                rec.clone(),
                ObjectRefStore::new(rec.clone()),
                p,
                plain_cfg(true),
            )
            .await,
        )?;
        if emap_requests(&rec.log()).is_empty() {
            return Err(format!("the control's open: requests {:?}", rec.log()));
        }
        rec.clear();
        let report = named(
            "a plain fsck",
            fsck(
                &rec,
                &ObjectRefStore::new(rec.clone()),
                p,
                &Encryption::Plain,
            )
            .await,
        )?;
        if report.ok() || emap_requests(&rec.log()).is_empty() {
            return Err(format!("the control's fsck: {report:?}"));
        }
        Ok(())
    })
}

#[test]
fn no_emap_on_an_encrypted_volume() {
    check_no_emap_on_an_encrypted_volume().unwrap();
}

/// The CAS object the tests' leaves name.
const CAS_HASH: [u8; 32] = [0xca; 32];

/// `r` said in words, a read's bytes by their count.
fn said(r: &crate::Result<Vec<u8>>) -> String {
    match r {
        Ok(b) => format!("Ok({} bytes)", b.len()),
        Err(e) => format!("Err({e:?})"),
    }
}

/// E-T18 (the note's test 11; plant P14): no CAS on an encrypted volume.
/// `attach_cas` is refused before any request and leaves the engine
/// clean; a leaf naming `DataRef::Cas` (made by a plain engine of the
/// same volume id in another store, its nodes and commits copied in, the
/// head moved onto its commit through the sealed refs store, and the CAS
/// object put at its key) fails the read with
/// `Encrypted("a CAS extent")`, with no request of `obj/`; the control,
/// the plain engine, reads it. Prepared sessions (ingestion is CAS
/// objects, Q9) are refused: with the volume's sealed refs store before
/// any request, and with no key (a plain refs store) at the volume's
/// refs object, with nothing written.
pub(super) fn check_no_cas_on_an_encrypted_volume() -> Result<()> {
    run(async {
        let k = key();
        let rec = Recording::new();
        let v = vol(0x60);
        let mut e = create_sealed(&rec, v, &k, sealed_cfg(&k)).await?;
        rec.clear();
        let got = e.attach_cas(0, 8 * KIB, CAS_HASH, 0);
        if !matches!(got, Err(EngineError::Encrypted(_))) || !rec.log().is_empty() || !e.is_clean()
        {
            return Err(format!("attach_cas: {got:?}; requests {:?}", rec.log()));
        }

        // The leaf, made plain elsewhere under the same volume id.
        let other = MemoryStore::new();
        let mut pe = named(
            "a plain engine",
            Engine::create_volume(
                other.clone(),
                MemoryRefStore::new(),
                v,
                SIZE,
                plain_cfg(false),
            )
            .await,
        )?;
        named("a plain attach_cas", pe.attach_cas(0, 8 * KIB, CAS_HASH, 0))?;
        let cas_head = named("a CAS commit", pe.commit(CommitKind::Flush).await)?;
        let object = vec![0x5a; 8 * KIB as usize];
        put(&other, &keys::cas_object(v, &CAS_HASH), object.clone()).await?;
        let control = said(&pe.read(0, 8 * KIB).await);
        if control != said(&Ok(object.clone())) {
            return Err(format!("the control: a plain read of the leaf: {control}"));
        }
        for sub in ["node/", "commit/"] {
            let prefix = format!("{}{sub}", keys::volume_prefix(v));
            for key in named("a list", other.list(&prefix).await)? {
                let bytes = named("a copy", other.get(&key, None).await)?;
                put(&rec.inner, &key, bytes.to_vec()).await?;
            }
        }
        put(&rec.inner, &keys::cas_object(v, &CAS_HASH), object).await?;
        let sealed = ObjectRefStore::sealed(rec.inner.clone(), Arc::clone(&k));
        let head = named("the head", sealed.get(v, "head").await)?;
        named(
            "the head moved onto the leaf",
            sealed
                .compare_and_swap(v, "head", head, Some(cas_head))
                .await,
        )?;
        rec.clear();
        let opened = reopen(&rec, v, &k, sealed_cfg(&k)).await?;
        let got = opened.read(0, 8 * KIB).await;
        let obj: Vec<String> = (rec.log().into_iter())
            .filter(|r| r.contains("/obj/"))
            .collect();
        if !matches!(got, Err(EngineError::Encrypted("a CAS extent"))) || !obj.is_empty() {
            return Err(format!(
                "a CAS leaf's read on an encrypted volume: {}; requests of obj/ {obj:?}",
                said(&got)
            ));
        }

        let snap = SnapId(ulid::Ulid::from_bytes(id(0x90)));
        let sealed = || Arc::new(ObjectRefStore::sealed(rec.clone(), Arc::clone(&k)));
        let plain = || Arc::new(ObjectRefStore::new(rec.clone()));
        for keyed in [true, false] {
            for open in [false, true] {
                rec.clear();
                let got = match (keyed, open) {
                    (true, false) => prepared_create(&rec, sealed(), v, snap).await,
                    (true, true) => prepared_open(&rec, sealed(), v, snap).await,
                    (false, false) => prepared_create(&rec, plain(), v, snap).await,
                    (false, true) => prepared_open(&rec, plain(), v, snap).await,
                };
                let what = match open {
                    false => "PreparedSession::create",
                    true => "PreparedSession::open_existing",
                };
                let refused = if keyed {
                    got.starts_with("Err(RefsExpectation") && rec.log().is_empty()
                } else {
                    got.starts_with("Err(") && rec.writes().is_empty()
                };
                if !refused {
                    return Err(format!(
                        "{what}, keyed {keyed}: {got}; requests {:?}",
                        rec.log()
                    ));
                }
            }
        }
        Ok(())
    })
}

/// `PreparedSession::create` of `v` with `refs`, in words.
async fn prepared_create<R: RefStore + Clone>(
    store: &Recording,
    refs: R,
    v: VolumeId,
    snap: SnapId,
) -> String {
    let got = PreparedSession::create(store.clone(), refs, v, snap, None).await;
    format!("{:?}", got.map(|_| "created"))
}

/// `PreparedSession::open_existing` of `v` with `refs`, in words.
async fn prepared_open<R: RefStore + Clone>(
    store: &Recording,
    refs: R,
    v: VolumeId,
    snap: SnapId,
) -> String {
    let got = PreparedSession::open_existing(store.clone(), refs, v, snap).await;
    format!("{:?}", got.map(|_| "opened"))
}

#[test]
fn no_cas_on_an_encrypted_volume() {
    check_no_cas_on_an_encrypted_volume().unwrap();
}
