//! From the review of #340 (step e2), carried into e3: what e2's three
//! untested refusals are once e3 is in, and the refs store's expectation
//! checked by the plain-only functions that take one.

use std::sync::Arc;

use skynbd_format::CommitKind;
use skynbd_refs::{ObjectRefStore, RefExpectation, RefStore};
use skynbd_types::{SnapId, VolumeId};
use skyzfs_crypt::FrameSize;

use super::segments::{create_sealed, reopen};
use super::*;
use crate::prepared::PreparedSession;
use crate::{rebuild_refs, recover_head, recover_head_with, Engine, EngineError};

type Result<T> = std::result::Result<T, String>;

const KIB: u64 = 1024;

/// What e2 refused on an encrypted volume and left untested, as e3
/// leaves it: a flush with segments to PUT now seals them and PUTs them
/// only where nothing is (no plaintext stored); a read that needs a
/// segment from the store now GETs its frames and opens them; and an
/// open never takes the commit's emap, whatever `use_emap` says (still a
/// refusal until e5's E-T17: one planted there is never asked for). The
/// control: a plain open with `use_emap` asks for the emap.
pub(super) fn check_what_e2_refused_is_as_e3_leaves_it() -> Result<()> {
    run(async {
        let k = key();
        let rec = Recording::new();
        let v = vol(0x60);
        let cfg = EngineConfig {
            use_emap: true,
            ..sealed_cfg(&k)
        };
        let mut e = create_sealed(&rec, v, &k, cfg.clone()).await?;
        let data: Vec<u8> = (0..8 * KIB).map(|i| (i % 251) as u8).collect();
        named("a write", e.write(0, &data))?;
        rec.clear();
        let head = named("a flush", e.commit(CommitKind::Flush).await)?;
        let puts: Vec<String> = (rec.log().into_iter())
            .filter(|r| r.contains("/seg/"))
            .collect();
        let [request] = puts.as_slice() else {
            return Err(format!("a flush's segment requests: {puts:?}"));
        };
        let Some(seg) = request.strip_prefix("PUTIF ") else {
            return Err(format!("a flush's segment request: {request}"));
        };
        let stored = named("the segment", rec.inner.get(seg, None).await)?;
        if stored.len() as u64 != FrameSize::K64.stored_len(data.len() as u64)
            || stored.windows(64).any(|w| w == &data[..64])
        {
            return Err(format!(
                "a flush stored {} bytes of its segment, the plaintext among them",
                stored.len()
            ));
        }

        // An emap of the head planted: a sealed open with `use_emap`
        // never asks for it.
        put(&rec.inner, &keys::emap(v, &head), b"an emap".to_vec()).await?;
        rec.clear();
        let e = reopen(&rec, v, &k, cfg).await?;
        let got = named("a cold read", e.read(0, 8 * KIB).await)?;
        let log = rec.log();
        if log.iter().any(|r| r.contains("/emap/")) {
            return Err(format!("a sealed open with use_emap: requests {log:?}"));
        }
        if got != data || !log.iter().any(|r| r.starts_with(&format!("GET {seg} "))) {
            return Err(format!("a cold read: requests {log:?}"));
        }

        // The control: a plain open with `use_emap` asks for one.
        let p = vol(0x50);
        let plain_cfg = EngineConfig {
            use_emap: true,
            shard_bytes: SHARD,
            ..EngineConfig::default()
        };
        named(
            "a plain create",
            Engine::create_volume(
                rec.clone(),
                ObjectRefStore::new(rec.clone()),
                p,
                SIZE,
                plain_cfg.clone(),
            )
            .await,
        )?;
        rec.clear();
        named(
            "a plain open",
            Engine::open(rec.clone(), ObjectRefStore::new(rec.clone()), p, plain_cfg).await,
        )?;
        if !rec.log().iter().any(|r| r.contains("/emap/")) {
            return Err(format!("the control: requests {:?}", rec.log()));
        }
        Ok(())
    })
}

#[test]
fn what_e2_refused_is_as_e3_leaves_it() {
    check_what_e2_refused_is_as_e3_leaves_it().unwrap();
}

/// The plain-only functions that take a refs store, by name.
#[derive(Debug, Clone, Copy)]
enum PlainOnly {
    RecoverHead,
    RecoverHeadWith,
    RebuildRefs,
    PreparedCreate,
    PreparedOpenExisting,
}

const PLAIN_ONLY: [PlainOnly; 5] = [
    PlainOnly::RecoverHead,
    PlainOnly::RecoverHeadWith,
    PlainOnly::RebuildRefs,
    PlainOnly::PreparedCreate,
    PlainOnly::PreparedOpenExisting,
];

/// `f` on `v` with `refs`, its result said in words.
async fn plain_only<R: RefStore + Clone>(
    f: PlainOnly,
    store: &Recording,
    refs: R,
    v: VolumeId,
) -> String {
    let snap = SnapId(ulid::Ulid::from_bytes(id(0x90)));
    match f {
        PlainOnly::RecoverHead => format!("{:?}", recover_head(store, &refs, v, 0).await),
        PlainOnly::RecoverHeadWith => {
            format!("{:?}", recover_head_with(store, &refs, v, 0, 4).await)
        }
        PlainOnly::RebuildRefs => format!("{:?}", rebuild_refs(store, &refs, v).await),
        PlainOnly::PreparedCreate => format!(
            "{:?}",
            PreparedSession::create(store.clone(), refs, v, snap, None)
                .await
                .map(|_| "created")
        ),
        PlainOnly::PreparedOpenExisting => format!(
            "{:?}",
            PreparedSession::open_existing(store.clone(), refs, v, snap)
                .await
                .map(|_| "opened")
        ),
    }
}

/// From the review of #340: `rebuild_refs`, `recover_head`,
/// `recover_head_with`, `PreparedSession::create` and `open_existing`
/// take no key and serve plain volumes only, so they refuse a refs store
/// whose expectation is not plain, before any request
/// (`EngineError::RefsExpectation`, as every open and create does): over
/// an encrypted volume's sealed refs store, `recover_head` would move the
/// head after reading only plaintext commits. The control: each runs
/// with a plain refs store on a plain volume.
pub(super) fn check_the_plain_only_functions_check_the_refs_store() -> Result<()> {
    run(async {
        let k = key();
        let rec = Recording::new();

        let p = vol(0x50);
        let cfg = EngineConfig {
            shard_bytes: SHARD,
            ..EngineConfig::default()
        };
        let mut e = named(
            "a plain create",
            Engine::create_volume(rec.clone(), ObjectRefStore::new(rec.clone()), p, SIZE, cfg)
                .await,
        )?;
        named("a plain write", e.write(0, &[7; 4096]))?;
        named("a plain commit", e.commit(CommitKind::Flush).await)?;
        for f in PLAIN_ONLY {
            let got = plain_only(f, &rec, Arc::new(ObjectRefStore::new(rec.clone())), p).await;
            if got.contains("RefsExpectation") || got.starts_with("Err(") {
                return Err(format!("the control: {f:?}: {got}"));
            }
        }

        // An encrypted volume whose head is one commit behind the commit
        // made after it: what `recover_head` rolls forward.
        let v = vol(0x60);
        let mut e = create_sealed(&rec, v, &k, sealed_cfg(&k)).await?;
        named("a write", e.write(0, &[1; 4096]))?;
        let first = named("a commit", e.commit(CommitKind::Flush).await)?;
        named("a write", e.write(4096, &[2; 4096]))?;
        let second = named("a commit", e.commit(CommitKind::Flush).await)?;
        let sealed = Arc::new(ObjectRefStore::sealed(rec.inner.clone(), Arc::clone(&k)));
        let head = named("the head", sealed.get(v, "head").await)?;
        named(
            "the head put back",
            sealed.compare_and_swap(v, "head", head, Some(first)).await,
        )?;
        let want = format!(
            "Err({:?})",
            EngineError::RefsExpectation {
                engine: RefExpectation::Plain,
                refs: RefExpectation::of_key(&k),
            }
        );
        for f in PLAIN_ONLY {
            rec.clear();
            let refs = Arc::new(ObjectRefStore::sealed(rec.clone(), Arc::clone(&k)));
            let got = plain_only(f, &rec, refs, v).await;
            let seen = rec.log();
            if got != want || !seen.is_empty() {
                return Err(format!(
                    "{f:?} with a sealed refs store: {got}; requests {seen:?}"
                ));
            }
        }
        let head = named("the head", sealed.get(v, "head").await)?.map(|h| h.commit);
        if head != Some(first) || head == Some(second) {
            return Err(format!("the head moved to {head:?}"));
        }
        Ok(())
    })
}

#[test]
fn the_plain_only_functions_check_the_refs_store() {
    check_the_plain_only_functions_check_the_refs_store().unwrap();
}
