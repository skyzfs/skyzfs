//! D-T14 (f) of the daemon's encryption plan (M4.5f step f4): the pool
//! served during a refusal of the refs by the mark, with no commit, no
//! renewal and no publish; a `cache` volume's store told that a check is
//! to come and that no eviction may go on (so that a write past its bound
//! is held, not put into the reserve), and not failed; and the uploads
//! completed after `accept-refs` on the channel and the next committed
//! cut.
//!
//! The volume here is the fixture's (plain refs, with the mark given to
//! the uploader as an encrypted volume's would be): what is pinned is the
//! uploader's answer to the mark's refusal. The guard's own rules are
//! `crate::mark::tests`'; the store's hold at its bound is M3.8's
//! (`skyzfs-local`), and the served daemon's is the rigs'.

use std::sync::Arc;
use std::time::Duration;

use skynbd_refs::{ActingRefStore, ObjectRefStore, RefValue, RefsRows, VersionView};
use skynbd_types::VolumeId;
use skyzfs_crypt::{FrameSize, KeyId, LineageKey, Suite, VolumeKey};

use super::common::*;
use crate::lease::Keeper;
use crate::mark::{Answer, Descent, Identity, Mark, MarkFile, MemoryFiles, Refusal, Rule};
use crate::uploader::{State, Uploader};
use crate::EngineRemote;

const HOLDER: &str = "node-a";
const TTL: u64 = 30_000;

fn rt() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .map_err(|e| e.to_string())
}

/// The mark of `vol` at `view`, with a refusal recorded.
fn refused_mark(vol: VolumeId, view: &VersionView) -> Result<(Arc<Mark>, Arc<LineageKey>), String> {
    let key = Arc::new(LineageKey::new(
        VolumeKey::from_bytes(&core::array::from_fn(|i| 3 + i as u8)),
        vol.0.to_bytes(),
        KeyId(1),
        Suite::One,
        FrameSize::K64,
    ));
    let identity = Identity {
        volume: vol,
        lineage: vol,
        kcv: key.kcv().map_err(|e| e.to_string())?,
    };
    let mut file = MarkFile::of(identity, view).ok_or("no head")?;
    file.refused = Some(Refusal {
        seq: view.seq,
        head: view.rows.head(),
        rule: Rule::Head,
    });
    let mark = Mark::new(
        identity,
        Some(file),
        Box::new(MemoryFiles::default()),
        Duration::from_secs(3600),
    )
    .map_err(|e| e.to_string())?;
    Ok((mark, key))
}

/// What the uploader of a `cache` volume with a cut does under a refused
/// mark, and then after `accept-refs` on the channel: `Err` with what
/// differs from (f).
async fn refused_then_accepted(seed: u64) -> Result<(), String> {
    let mut fx = Fixture::cache(seed).await;
    let base = fx.base.ok_or("no base")?;
    let mut store = fx.start();
    fx.write(&mut store, 10, 0x10);
    fx.group(&mut store, 7);
    let refs = Arc::new(ObjectRefStore::new(fx.store.clone()));
    let keeper = Keeper::new(Arc::clone(&refs), fx.vol, HOLDER, TTL);
    let make = {
        let (objects, vol, refs) = (fx.store.clone(), fx.vol, Arc::clone(&refs));
        move |epoch| {
            let acting = Arc::new(ActingRefStore::new(Arc::clone(&refs), HOLDER, epoch));
            EngineRemote::new(objects.clone(), acting, vol, cfg())
        }
    };
    let mut rows = RefsRows::default();
    rows.refs.insert(
        "head".into(),
        RefValue {
            commit: base,
            generation: 0,
        },
    );
    let view = VersionView {
        seq: 5,
        digest: [1; 32],
        rows,
    };
    let (mark, key) = refused_mark(fx.vol, &view)?;
    let mut up = Uploader::with_slices(store, keeper, make, 8).with_mark(Arc::clone(&mark));
    for _ in 0..30 {
        let wait = up.turn().await;
        tokio::time::advance(wait).await;
    }
    match up.shown().state {
        State::RefsRefused(why) if why.contains("rule 3") => {}
        other => return Err(format!("the uploads after the refusal: {other:?}")),
    }
    if up.lease().state().epoch().is_some() {
        return Err("the lease was taken during the refusal".into());
    }
    if fx.uploaded().await.head != base {
        return Err("a commit during the refusal".into());
    }
    {
        let local = up.local().ok_or("no store")?;
        if local.cache_check_pending() != Some(true) || local.cache_eviction_allowed() == Some(true)
        {
            return Err(format!(
                "the store was told no check is to come: a write past the bound was not held \
                 (cache_check_pending {:?}, eviction {:?})",
                local.cache_check_pending(),
                local.cache_eviction_allowed()
            ));
        }
        if local.is_failed() {
            return Err("the volume failed during the refusal".into());
        }
    }
    // accept-refs on the channel: the client proves the key.
    let now = std::time::Instant::now();
    let challenge = mark.begin_accept(now, view.clone(), Descent::By(0))?;
    let pending = mark
        .take_challenge(now, &challenge.challenge)
        .map_err(|e| e.to_string())?;
    let answer = Answer {
        challenge: challenge.challenge,
        seq: view.seq,
        digest: view.digest,
        mac: key
            .accept_refs_mac(
                &fx.vol.0.to_bytes(),
                &challenge.challenge,
                view.seq,
                &view.digest,
            )
            .map_err(|e| e.to_string())?,
    };
    mark.finish_accept(&pending, &answer, &key, &view)
        .map_err(|e| format!("accept-refs: {e}"))?;
    for _ in 0..200 {
        let wait = up.turn().await;
        if fx.uploaded().await.group == Some(7) {
            break;
        }
        tokio::time::advance(wait.min(Duration::from_secs(60))).await;
    }
    if fx.uploaded().await.group != Some(7) {
        return Err(format!(
            "no cut committed after accept-refs: {:?}",
            up.shown().state
        ));
    }
    let local = up.local().ok_or("no store")?;
    if local.cache_eviction_allowed() != Some(true) {
        return Err(format!(
            "eviction not allowed after the cut: {:?}",
            local.cache_eviction_allowed()
        ));
    }
    Ok(())
}

/// D-T14 (f): the uploads held, not stopped, by a refusal, and completed
/// after `accept-refs` and the next committed cut.
pub(crate) fn check_a_refusal_holds_the_uploads() -> Result<(), String> {
    rt()?.block_on(refused_then_accepted(161))
}

/// D-T14 (f): a `cache` volume's writes past its bound held during a
/// refusal (the store told a check is to come), not put into the reserve.
pub(crate) fn check_writes_held_at_the_bound() -> Result<(), String> {
    rt()?.block_on(refused_then_accepted(162))
}

#[test]
fn a_refusal_holds_the_uploads_until_accept_refs() {
    check_a_refusal_holds_the_uploads().expect("D-T14 (f)");
}
