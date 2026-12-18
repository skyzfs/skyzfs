//! E-T19 (the engine plan's §5.1, the note's test 11 and B4):
//! `rebuild_refs` and `recover_head` take no key and serve plain volumes
//! only. They read `sb/0` first, before any listing and before the base
//! chain, and refuse an encrypted volume there (§1.8, Q13).

use skynbd_format::{Codec, CommitKind, FormatError, SnapKind, SnapshotManifest};
use skynbd_refs::{refs_key, ObjectRefStore, RefExpectation, RefStore};
use skynbd_types::{SnapId, VolumeId};

use super::segments::create_sealed;
use super::*;
use crate::{rebuild_refs, recover_head, recover_head_with, Engine, EngineError};

type Result<T> = std::result::Result<T, String>;

/// The two functions, and `recover_head`'s form with the walk chosen.
#[derive(Debug, Clone, Copy)]
enum Maint {
    RebuildRefs,
    RecoverHead,
    RecoverHeadWith,
}

const MAINT: [Maint; 3] = [
    Maint::RebuildRefs,
    Maint::RecoverHead,
    Maint::RecoverHeadWith,
];

/// `f` on `v` of `store` with `refs`, its result in words.
async fn call<R: RefStore>(f: Maint, store: &Recording, refs: &R, v: VolumeId) -> String {
    match f {
        Maint::RebuildRefs => format!("{:?}", rebuild_refs(store, refs, v).await),
        Maint::RecoverHead => format!("{:?}", recover_head(store, refs, v, 0).await),
        Maint::RecoverHeadWith => format!("{:?}", recover_head_with(store, refs, v, 0, 4).await),
    }
}

/// E-T19 (plant P12). On an encrypted volume, with no key given (a plain
/// refs store): with the refs object deleted (so that a stray writer
/// would fill it with an SREF v1, the formats plan's §3.3) and with it
/// there, each of the three asks for `sb/0` and nothing else, is refused
/// `Encrypted`, and writes nothing; no refs object comes back. With
/// `sb/0` absent, each is refused after that one request (Q13: plain
/// cannot be told from encrypted). With a sealed refs store, each is
/// refused before any request. On a plain volume (the control), each
/// runs as before, its first request `sb/0`'s GET: `rebuild_refs` with
/// the refs object deleted rebuilds the head. And on a plain volume a
/// sealed manifest that `rebuild_refs` cannot open is refused, not
/// skipped.
pub(super) fn check_rebuild_and_recover_refuse_an_encrypted_volume() -> Result<()> {
    run(async {
        let k = key();
        let rec = Recording::new();
        let v = vol(0x60);
        let mut e = create_sealed(&rec, v, &k, sealed_cfg(&k)).await?;
        named("a write", e.write(0, &[1; 4096]))?;
        named("a commit", e.commit(CommitKind::Flush).await)?;
        named("a write", e.write(4096, &[2; 4096]))?;
        named("a commit", e.commit(CommitKind::Flush).await)?;
        let sb_key = keys::superblock(v, 0);
        let first = vec![format!("GET {sb_key}")];
        let plain = Arc::new(ObjectRefStore::new(rec.clone()));

        let refs_object = named("the refs object", rec.inner.get(&refs_key(v), None).await)?;
        named(
            "the refs object deleted",
            rec.inner.delete(&refs_key(v)).await,
        )?;
        for f in MAINT {
            rec.clear();
            let got = call(f, &rec, &plain, v).await;
            if !got.starts_with("Err(Encrypted(") || rec.log() != first {
                return Err(format!(
                    "{f:?} with no refs object: {got}; writes {:?}; requests {:?}",
                    rec.writes(),
                    rec.log()
                ));
            }
        }
        if named("the refs object", rec.inner.exists(&refs_key(v)).await)? {
            return Err("a refs object was written".into());
        }
        put(&rec.inner, &refs_key(v), refs_object.to_vec()).await?;
        for f in MAINT {
            rec.clear();
            let got = call(f, &rec, &plain, v).await;
            if !got.starts_with("Err(Encrypted(") || rec.log() != first {
                return Err(format!(
                    "{f:?} with the sealed refs object: {got}; requests {:?}",
                    rec.log()
                ));
            }
        }

        let sealed = ObjectRefStore::sealed(rec.clone(), Arc::clone(&k));
        let want = format!(
            "Err({:?})",
            EngineError::RefsExpectation {
                engine: RefExpectation::Plain,
                refs: RefExpectation::of_key(&k),
            }
        );
        for f in MAINT {
            rec.clear();
            let got = call(f, &rec, &sealed, v).await;
            if got != want || !rec.log().is_empty() {
                return Err(format!(
                    "{f:?} with a sealed refs store: {got}; requests {:?}",
                    rec.log()
                ));
            }
        }

        let sb = named("sb/0", rec.inner.get(&sb_key, None).await)?;
        named("sb/0 deleted", rec.inner.delete(&sb_key).await)?;
        for f in MAINT {
            rec.clear();
            let got = call(f, &rec, &plain, v).await;
            if !got.starts_with("Err(") || rec.log() != first {
                return Err(format!(
                    "{f:?} with no sb/0: {got}; requests {:?}",
                    rec.log()
                ));
            }
        }
        put(&rec.inner, &sb_key, sb.to_vec()).await?;

        // The control: a plain volume, as before but for the first GET.
        let p = vol(0x50);
        let cfg = EngineConfig {
            shard_bytes: SHARD,
            ..EngineConfig::default()
        };
        let mut pe = named(
            "a plain create",
            Engine::create_volume(rec.clone(), plain.clone(), p, SIZE, cfg).await,
        )?;
        named("a plain write", pe.write(0, &[3; 4096]))?;
        let p_head = named("a plain commit", pe.commit(CommitKind::Flush).await)?;
        let p_first = format!("GET {}", keys::superblock(p, 0));
        for f in MAINT {
            rec.clear();
            let got = call(f, &rec, &plain, p).await;
            if got.starts_with("Err(") || rec.log().first() != Some(&p_first) {
                return Err(format!(
                    "the control: {f:?}: {got}; requests {:?}",
                    rec.log()
                ));
            }
        }
        named(
            "the plain refs object deleted",
            rec.inner.delete(&refs_key(p)).await,
        )?;
        rec.clear();
        let got = named("a plain rebuild", rebuild_refs(&rec, &plain, p).await)?;
        let head = named("the rebuilt head", plain.get(p, "head").await)?.map(|h| h.commit);
        if !got.head_rebuilt || head != Some(p_head) || rec.log().first() != Some(&p_first) {
            return Err(format!(
                "the control: a plain rebuild: {got:?}, head {head:?}; requests {:?}",
                rec.log()
            ));
        }

        // A plain volume with a sealed manifest a bucket writer put there:
        // refused, not skipped.
        let snap = SnapId(ulid::Ulid::from_bytes(id(0x90)));
        let manifest = SnapshotManifest {
            snap_id: snap,
            vol_id: p,
            ref_name: "snap/a".into(),
            commit: p_head,
            parent_snap: None,
            kind: SnapKind::Manual,
            created_at_ms: 1_753_000_000_000,
        };
        let sealed_manifest = named("a sealed manifest", manifest.seal(&k, p))?;
        put(&rec.inner, &keys::snapshot(p, snap), sealed_manifest).await?;
        let got = rebuild_refs(&rec, &plain, p).await;
        if !matches!(
            got,
            Err(EngineError::Format(FormatError::SealedWherePlain { .. }))
        ) {
            return Err(format!("a plain rebuild over a sealed manifest: {got:?}"));
        }
        // Its plain twin is rebuilt (the control).
        let plain_manifest = named("a plain manifest", manifest.encode())?;
        put(&rec.inner, &keys::snapshot(p, snap), plain_manifest).await?;
        let got = named(
            "a plain rebuild of a snapshot",
            rebuild_refs(&rec, &plain, p).await,
        )?;
        if got.refs_rebuilt != ["snap/a"] {
            return Err(format!("the control: a plain manifest: {got:?}"));
        }
        Ok(())
    })
}

#[test]
fn rebuild_and_recover_refuse_an_encrypted_volume() {
    check_rebuild_and_recover_refuse_an_encrypted_volume().unwrap();
}
