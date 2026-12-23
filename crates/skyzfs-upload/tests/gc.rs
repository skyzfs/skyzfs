//! Garbage collection in the uploader (M4.4c and M4.4d,
//! `docs/skyzfs-m4-gc-design.md`): the root set read from the rows, the
//! publishes' own roots, the sweep at rest, a `cache` volume's base pin,
//! a reader's pin, the lease's gate and the cadence. Each plant is a
//! defect put in on purpose; the test named beside it must catch it.

mod common;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use common::*;
use skynbd_engine::sweep::{
    fsck_exact, sweep_volume, ClonePin, Open, RootPolicy, RootSet, SweepEnd, SweepParams,
};
use skynbd_engine::{keys, Engine};
use skynbd_refs::{ActingRefStore, ObjectRefStore, RefOp, RefStore, RefValue, Rows};
use skynbd_store::{FaultOp, FaultWhen};
use skynbd_types::{CommitHash, SnapId, VolumeId};
use skyzfs_local::inplace::CommittedCut;
use skyzfs_upload::gc::{
    basepin_key, decode_basepin, encode_basepin, reader_key, volume_id, Cadence, CadenceConfig,
    GcPlants, InProcess, LeaseGate, PinError, ReaderPin, ReaderRow, Roots, BASEPIN_PREFIX,
};
use skyzfs_upload::lease::Keeper;
use skyzfs_upload::publish::{
    encode_pin_row, manifest_key, pin_row_key, snap_row_key, Publishing, SnapRow, EXPIRY_DEFAULT,
};
use skyzfs_upload::uploader::{Control, SweepAsked, Sweeps, Uploader};
use skyzfs_upload::{
    Answer, Doing, EngineRemote, Known, Progress, Request, Retired, Step, ROW_KEY,
};
use tokio::time::Instant;

const TTL: u64 = 30_000;
const HOLDER: &str = "node-a";
const ATTACHMENT: [u8; 16] = *b"the attachment..";
const MINUTE: Duration = Duration::from_secs(60);

fn c(n: u8) -> CommitHash {
    [n; 32]
}

fn snap_id(n: u128) -> SnapId {
    SnapId(ulid::Ulid::from(n))
}

fn plants(flag: u32) -> GcPlants {
    GcPlants(flag)
}

/// The parameters of a sweep in these tests: no age margin, since the
/// objects of a test are seconds old at most (the age rule is the
/// engine's, tested there), and the refs object touched after a pause
/// ([`touched`]) so that nothing before it is young.
fn params() -> SweepParams {
    SweepParams {
        age_margin_ms: 0,
        ..SweepParams::default()
    }
}

/// The refs object written again a few milliseconds of the store's clock
/// after every object a test made: a sweep's reference is then later than
/// all of them.
async fn touched(fx: &Fixture) {
    std::thread::sleep(Duration::from_millis(5));
    let refs = ObjectRefStore::new(fx.store.inner().clone());
    refs.transact(
        fx.vol,
        vec![RefOp::MetaPut {
            key: "test/touched".into(),
            value: vec![1],
        }],
    )
    .await
    .expect("the refs object touched");
}

// ------------------------------------------------------------- the roots

/// The rows of a volume in which each root of §3 appears once, and the
/// rows that must not root anything.
fn the_rows(vol: VolumeId) -> Rows {
    let refs = [("head", c(1)), ("snap/a", c(2)), ("snap/b", c(3))]
        .into_iter()
        .map(|(n, commit)| {
            (
                n.to_string(),
                RefValue {
                    commit,
                    generation: 1,
                },
            )
        })
        .collect();
    let snap_row = |commit, snap| {
        SnapRow {
            cut: CommittedCut {
                state: [7; 16],
                number: 1,
                group: 1,
            },
            commit,
            snap,
            manifest_len: 1,
            manifest_hash: [0; 32],
        }
        .encode()
    };
    let _ = vol;
    let meta = vec![
        // A clone's pin on snap/a, as its ref names it.
        (pin_row_key("a", "clone:x"), encode_pin_row(&c(2))),
        // A stray pin: snap/old is gone.
        (pin_row_key("old", "clone:y"), encode_pin_row(&c(4))),
        (
            format!("{BASEPIN_PREFIX}some-volume"),
            encode_basepin(&c(5)),
        ),
        (
            reader_key("live"),
            ReaderRow {
                expires_ms: 1_000,
                commits: vec![c(6)],
            }
            .encode(),
        ),
        (
            reader_key("expired"),
            ReaderRow {
                expires_ms: 100,
                commits: vec![c(7)],
            }
            .encode(),
        ),
        // snap/a's row names its ref's commit: its manifests live.
        (snap_row_key("a"), snap_row(c(2), snap_id(0xa))),
        // snap/b's row names another commit than its ref: a ref made
        // anew beside a row left behind; its manifests are garbage.
        (snap_row_key("b"), snap_row(c(9), snap_id(0xb))),
        (ROW_KEY.to_string(), vec![1, 2, 3]),
    ];
    let pins = vec![
        ("snap/a".to_string(), "clone:x".to_string()),
        // A rowless pin of a clone whose ref is gone.
        ("snap/gone".to_string(), "clone:z".to_string()),
    ];
    Rows {
        refs,
        pins,
        meta,
        one_version: true,
    }
}

fn the_roots(plant: u32) -> Roots {
    Roots {
        in_process: InProcess {
            commits: vec![c(10)],
            snaps: vec![snap_id(0xc)],
        },
        margin_ms: 50,
        instance: None,
        plants: plants(plant),
    }
}

/// What is wrong with `set`, the roots of [`the_rows`] at reference 1040
/// (the live reader's expiry and the margin are 1050; the expired one's
/// 150).
fn wrong(vol: VolumeId, set: &RootSet) -> Vec<String> {
    let mut wrong = Vec::new();
    if set.with_parent != vec![c(1)] {
        wrong.push(format!("head with its parent: {:?}", set.with_parent));
    }
    for (n, what) in [
        (2, "a snapshot's ref"),
        (3, "a snapshot's ref"),
        (4, "a stray pin's row"),
        (6, "a live reader's pin"),
        (10, "the uploader's own"),
    ] {
        if !set.commits.contains(&c(n)) {
            wrong.push(format!("{what} not rooted"));
        }
    }
    // A base pin roots its commit where the commit is still there; one
    // gone is stray (a row another instance left on a deleted clone).
    if !set.if_present.iter().any(|(h, _)| *h == c(5)) {
        wrong.push("a base pin not rooted".into());
    }
    if set.commits.contains(&c(7)) {
        wrong.push("an expired reader's pin rooted".into());
    }
    for snap in [0xa, 0xc] {
        for key in [
            manifest_key(vol, snap_id(snap)),
            keys::snapshot(vol, snap_id(snap)),
        ] {
            if !set.keys.contains(&key) {
                wrong.push(format!("{key} not kept"));
            }
        }
    }
    for key in [
        manifest_key(vol, snap_id(0xb)),
        keys::snapshot(vol, snap_id(0xb)),
    ] {
        if set.keys.contains(&key) {
            wrong.push(format!("{key}, of a row its ref does not name, kept"));
        }
    }
    let pins = vec![ClonePin {
        pin: "snap/gone by clone:z".into(),
        clone: volume_id("z"),
    }];
    if set.clone_pins != pins {
        wrong.push(format!("the rowless pins: {:?}", set.clone_pins));
    }
    if set.refused.is_some() {
        wrong.push(format!("refused: {:?}", set.refused));
    }
    if set.stray != vec!["pin old/clone:y".to_string()] {
        wrong.push(format!("the stray pins: {:?}", set.stray));
    }
    wrong
}

/// Each root of §3 from one version of the rows: refs and head's parent,
/// pin rows by commit (a stray one kept and reported), base pins, reader
/// pins until their expiry and the margin, the manifests of the snapshot
/// rows their refs name, a rowless pin of a clone resolved through the
/// clone, and the uploader's own.
#[test]
fn the_roots_come_from_the_rows() {
    let vol = VolumeId(ulid::Ulid::from(77u128));
    let set = the_roots(0).roots(vol, &the_rows(vol), 1_040);
    assert_eq!(wrong(vol, &set), Vec::<String>::new());
    // Past the live reader's expiry and the margin, it is not a root.
    let later = the_roots(0).roots(vol, &the_rows(vol), 1_051);
    assert!(!later.commits.contains(&c(6)), "{:?}", later.commits);
}

/// Each plant of the root policy is caught by
/// [`the_roots_come_from_the_rows`]'s judge.
#[test]
fn the_tests_notice_each_defect_of_the_roots() {
    let vol = VolumeId(ulid::Ulid::from(77u128));
    for plant in [
        GcPlants::PINS_NOT_ROOTED,
        GcPlants::BASEPIN_NOT_ROOTED,
        GcPlants::READER_NEVER_EXPIRES,
        GcPlants::READER_NOT_ROOTED,
        GcPlants::MANIFESTS_BY_NAME,
    ] {
        let set = the_roots(plant).roots(vol, &the_rows(vol), 1_040);
        assert!(!wrong(vol, &set).is_empty(), "plant {plant:#x} not caught");
    }
}

/// A row this build cannot read refuses the sweep, as does a pin with
/// no row whose ref is gone and whose holder is not a clone.
#[test]
fn a_row_that_cannot_be_read_refuses_the_sweep() {
    let vol = VolumeId(ulid::Ulid::from(77u128));
    for (key, value) in [
        (pin_row_key("a", "clone:x"), vec![9, 9]),
        (basepin_key("node-b"), vec![2, 0]),
        (reader_key("r"), vec![1, 0, 0]),
        (snap_row_key("a"), vec![1]),
    ] {
        let mut rows = the_rows(vol);
        rows.meta.retain(|(k, _)| *k != key);
        rows.meta.push((key.clone(), value));
        let set = the_roots(0).roots(vol, &rows, 1_040);
        assert!(set.refused.is_some(), "{key}: not refused");
    }
    let mut rows = the_rows(vol);
    rows.pins.push(("snap/gone".into(), "an-operator".into()));
    let set = the_roots(0).roots(vol, &rows, 1_040);
    assert!(
        set.refused.as_deref().is_some_and(|r| r.contains("no row")),
        "{:?}",
        set.refused
    );
}

/// The publishes' roots (§3, root 6): the known window, the commit of a
/// publish `Ready`, and the snapshot id of each publish pending.
#[test]
fn the_publishes_hand_in_their_own_roots() {
    let state = [3; 16];
    let mut publishing = Publishing::new(Some(ATTACHMENT), Some(state));
    let known = |n: u64| Known {
        cut: CommittedCut {
            state,
            number: n,
            group: 6 + n,
        },
        itself: true,
        commit: c(n as u8),
    };
    publishing.committed(known(1));
    assert_eq!(publishing.ask(request(state, "t", 1, 8)), Answer::Accepted);
    publishing.committed(known(2));
    let roots = publishing.in_process_roots(GcPlants::default());
    assert_eq!(roots.commits, vec![c(1), c(2)]);
    assert_eq!(roots.snaps.len(), 1, "the pending publish's manifests");
    for (plant, lost) in [
        (GcPlants::KNOWN_NOT_ROOTED, "the known window"),
        (GcPlants::PENDING_MANIFESTS_NOT_ROOTED, "the manifests"),
    ] {
        assert_ne!(
            publishing.in_process_roots(plants(plant)),
            roots,
            "plant: {lost} not rooted, not caught"
        );
    }
}

fn request(state: [u8; 16], name: &str, after: u64, group: u64) -> Request {
    Request {
        name: name.into(),
        attachment: ATTACHMENT,
        state,
        after,
        group,
        manifest: format!("the ZFS manifest of pool@{name}").into_bytes(),
        expiry: EXPIRY_DEFAULT,
    }
}

// -------------------------------------------------- the sweep at rest

/// Step `up`'s cuts only (no publish) until it is at rest.
async fn cuts_only(up: &mut Up) {
    for _ in 0..1000 {
        if up.step_cut().await.expect("a cut's step") == Step::Idle {
            return;
        }
    }
    panic!("not at rest after a thousand steps");
}

/// Write block `block` and make the cut of group `txg` through `up`.
fn cut(fx: &mut Fixture, up: &mut Up, block: u64, byte: u8, txg: u64) {
    fx.write(up.local(), block, byte);
    fx.group(up.local(), txg);
}

/// The keys under the volume's prefix.
async fn keys_of(fx: &Fixture) -> Vec<String> {
    use skynbd_store::ObjectStore;
    fx.store
        .inner()
        .list(&keys::volume_prefix(fx.vol))
        .await
        .expect("the listing")
}

/// `fsck --exact` of the fixture's volume under `roots`.
async fn exact(fx: &Fixture, roots: &Roots) -> skynbd_engine::sweep::ExactReport {
    let inner = fx.store.inner().clone();
    let refs = ObjectRefStore::new(inner.clone());
    fsck_exact(
        &inner,
        &refs,
        fx.vol,
        &skynbd_engine::Encryption::Plain,
        roots,
    )
    .await
    .expect("fsck --exact")
}

/// A sweep at rest (§4) deletes the commits no root holds and what only
/// they reached, and leaves exactly the closure of the roots, the
/// uploader's own included (the publishes' window of the last 64 cuts):
/// `fsck --exact` is clean, `fsck` is too, and head reads as the volume.
/// Seventy cuts, so that the first six have left the window.
#[tokio::test]
async fn a_sweep_at_rest_leaves_exactly_the_roots() {
    let mut fx = Fixture::new(401).await;
    let store = fx.start();
    let mut up = fx.driver(store, 8);
    for i in 0..70u64 {
        cut(&mut fx, &mut up, 10 + i % 4, i as u8, 7 + i);
        cuts_only(&mut up).await;
    }
    fx.assert_uploaded(76, "before the sweep").await;
    let window = Roots {
        in_process: up.publishes().in_process_roots(GcPlants::default()),
        ..Roots::default()
    };
    assert_eq!(window.in_process.commits.len(), 64);
    let before = keys_of(&fx).await;
    assert!(!exact(&fx, &window).await.exact(), "garbage before");
    touched(&fx).await;
    let report = up
        .sweep(&params(), &Open, 0, GcPlants::default())
        .await
        .expect("the sweep")
        .expect("at rest");
    assert_eq!(report.ended, Some(SweepEnd::Done), "{report:?}");
    assert!(
        report.phase(skynbd_engine::sweep::Phase::Commits).deleted >= 6,
        "{report:?}"
    );
    let after = keys_of(&fx).await;
    assert_eq!(before.len() - after.len(), report.deleted() as usize);
    let found = exact(&fx, &window).await;
    assert!(found.exact(), "{found:?}");
    assert!(
        !exact(&fx, &Roots::default()).await.exact(),
        "the window is kept"
    );
    fx.assert_uploaded(76, "after the sweep").await;
    // The next cut goes up onto what is left.
    cut(&mut fx, &mut up, 11, 0x20, 77);
    cuts_only(&mut up).await;
    fx.assert_uploaded(77, "the cut after the sweep").await;
}

/// No sweep with a cut under way: the driver is at rest only at its
/// check (§4, stop-the-world at rest).
#[tokio::test]
async fn no_sweep_with_a_cut_under_way() {
    let mut fx = Fixture::new(402).await;
    let store = fx.start();
    let mut up = fx.driver(store, 1);
    cut(&mut fx, &mut up, 10, 0x10, 7);
    cut(&mut fx, &mut up, 11, 0x11, 7);
    for _ in 0..100 {
        if up.doing() == Doing::Reading {
            break;
        }
        up.step_cut().await.expect("a step");
    }
    up.step_cut().await.expect("a slice read");
    assert_ne!(up.doing(), Doing::Checking, "a cut under way");
    assert!(!up.at_rest().await);
    assert_eq!(
        up.sweep(&params(), &Open, 0, GcPlants::default())
            .await
            .expect("no sweep"),
        None
    );
    cuts_only(&mut up).await;
    assert!(up.at_rest().await);
}

/// M4.5g: a sweep given up on what failed its authentication is counted
/// in the driver's `auth_failures` by its kind, as a cut's is: head's
/// commit with another commit's bytes at its key fails its hash, the sweep
/// gives up in the mark with nothing deleted, and `auth_failures_hash` is
/// one.
#[tokio::test]
async fn a_sweep_given_up_on_a_failed_hash_counts_it() {
    use skynbd_store::ObjectStore;
    let mut fx = Fixture::new(403).await;
    let store = fx.start();
    let mut up = fx.driver(store, 8);
    for i in 0..3u64 {
        cut(&mut fx, &mut up, 10, i as u8, 7 + i);
        cuts_only(&mut up).await;
    }
    let inner = fx.store.inner().clone();
    let head = ObjectRefStore::new(inner.clone())
        .get(fx.vol, "head")
        .await
        .expect("head")
        .expect("a head")
        .commit;
    let other = keys_of(&fx)
        .await
        .into_iter()
        .find(|k| k.contains("/commit/") && *k != keys::commit(fx.vol, &head))
        .expect("another commit");
    let bytes = inner.get(&other, None).await.expect("its bytes");
    inner
        .put(&keys::commit(fx.vol, &head), bytes)
        .await
        .expect("head's commit substituted");
    touched(&fx).await;
    let before = keys_of(&fx).await;
    let report = up
        .sweep(&params(), &Open, 0, GcPlants::default())
        .await
        .expect("the sweep")
        .expect("at rest");
    assert!(
        matches!(report.ended, Some(SweepEnd::GaveUp { .. })),
        "{report:?}"
    );
    assert_eq!(report.auth, Some(skynbd_engine::AuthFailed::Hash));
    assert_eq!(keys_of(&fx).await, before, "nothing deleted");
    let counted = up.figures().auth_failures;
    assert_eq!(
        (
            counted.hash,
            counted.object,
            counted.frame,
            counted.superblock
        ),
        (1, 0, 0, 0)
    );
}

/// Test 5 (B1): a publish waits while cuts land; a sweep runs; the
/// publish lands on the first cut that carries it, which no ref names
/// any more and only the known window holds: `snap/t` names a commit
/// whose closure is whole. Plant: the known window not rooted.
#[tokio::test]
async fn a_publish_waiting_through_a_sweep_lands_on_a_whole_commit() {
    for plant in [0, GcPlants::KNOWN_NOT_ROOTED] {
        let whole = publish_after_a_sweep(410, plant, false).await;
        assert_eq!(whole, plant == 0, "plant {plant:#x}");
    }
}

/// Test 5, a publish `Ready` on a cut that left the known window: 65
/// cuts land after it while it waits, a sweep runs, and it lands. Plant:
/// a `Ready` publish's commit not rooted.
#[tokio::test]
async fn a_ready_publish_past_the_window_lands_on_a_whole_commit() {
    for plant in [0, GcPlants::READY_NOT_ROOTED] {
        let whole = publish_after_a_sweep(411, plant, true).await;
        assert_eq!(whole, plant == 0, "plant {plant:#x}");
    }
}

/// Whether `snap/t` lands on a whole commit (`fsck` clean, and reads as
/// the volume at its cut) after a sweep with `plant` while it waited:
/// looked up before the next cuts where `ready`, else not.
async fn publish_after_a_sweep(seed: u64, plant: u32, ready: bool) -> bool {
    let mut fx = Fixture::new(seed).await;
    let store = fx.start();
    let mut up = fx.driver(store, 8);
    let state = up.local().cut_state_id().expect("a cut state");
    *up.publishing() = Publishing::new(Some(ATTACHMENT), Some(state));
    assert_eq!(
        up.publishing().ask(request(state, "t", 0, 7)),
        Answer::Accepted
    );
    cut(&mut fx, &mut up, 10, 0x10, 7);
    cuts_only(&mut up).await;
    let carried = fx.uploaded().await.head;
    if ready {
        // Looked up: absent, and `Ready` on the cut of group 7.
        up.step_publish().await.expect("the lookup");
    }
    let more = if ready { 65 } else { 3 };
    for i in 0..more {
        cut(&mut fx, &mut up, 11 + (i % 8), i as u8, 8 + i);
        cuts_only(&mut up).await;
    }
    touched(&fx).await;
    let report = up
        .sweep(&params(), &Open, 0, plants(plant))
        .await
        .expect("the sweep")
        .expect("at rest");
    assert_eq!(report.ended, Some(SweepEnd::Done), "{report:?}");
    let mut landed = false;
    for _ in 0..10 {
        match up.step_publish().await {
            Ok(Step::Idle) => break,
            Ok(Step::Published { commit, .. }) => {
                assert_eq!(commit, carried);
                landed = true;
            }
            Ok(_) => {}
            Err(_) => return false,
        }
    }
    if !landed {
        return false;
    }
    let inner = fx.store.inner().clone();
    let refs = ObjectRefStore::new(inner.clone());
    let fsck = skynbd_engine::fsck(&inner, &refs, fx.vol, &skynbd_engine::Encryption::Plain)
        .await
        .expect("fsck");
    if !fsck.ok() {
        return false;
    }
    match Engine::open_at_commit(inner.clone(), refs, fx.vol, carried, cfg()).await {
        Ok(engine) => engine.read(0, SIZE).await.ok().as_ref() == Some(&fx.at[&7]),
        Err(_) => false,
    }
}

// ------------------------------------------------------ the base pin

/// Test 3 (in process): a `cache` volume's commit lands and its reply is
/// lost, so its base does not advance; another writer moves head twice,
/// so the base is neither head nor head's parent; another holder's
/// sweep runs. The base pin row, written in the commit's transaction,
/// keeps the base whole: every block reads from it. Plant: base pins not
/// rooted.
#[tokio::test]
async fn a_cache_volumes_base_survives_another_holders_sweep() {
    for plant in [0, GcPlants::BASEPIN_NOT_ROOTED] {
        let whole = base_after_another_sweep(420, plant).await;
        assert_eq!(whole, plant == 0, "plant {plant:#x}");
    }
}

async fn base_after_another_sweep(seed: u64, plant: u32) -> bool {
    let mut fx = Fixture::cache(seed).await;
    let base = fx.base.expect("a base");
    let base_content = fx.now.clone();
    let mut store = fx.start();
    fx.write(&mut store, 10, 0x10);
    fx.group(&mut store, 7);
    let mut up: Up =
        skyzfs_upload::Driver::with_slices(store, fx.remote().with_base_pin(HOLDER), 8);
    for _ in 0..200 {
        if up.doing() == Doing::Committing {
            break;
        }
        up.step().await.expect("a step");
    }
    fx.store
        .arm_when(FaultOp::Put, "refs", 0, FaultWhen::After)
        .await;
    assert!(up.step().await.is_err(), "the reply to the swap is lost");
    fx.store.disarm().await;
    assert_eq!(up.local().cache_base(), Some(base), "not advanced");
    let row = ObjectRefStore::new(fx.store.inner().clone())
        .meta_get(fx.vol, &basepin_key(HOLDER))
        .await
        .expect("the base pin row");
    assert_eq!(
        row.as_deref().and_then(decode_basepin),
        Some(base),
        "written in the commit's transaction"
    );
    fx.died(up);
    fx.move_head().await;
    fx.move_head().await;
    touched(&fx).await;
    let inner = fx.store.inner().clone();
    let refs = ObjectRefStore::new(inner.clone());
    let roots = Roots {
        plants: plants(plant),
        ..Roots::default()
    };
    let report = sweep_volume(
        &inner,
        &refs,
        fx.vol,
        &skynbd_engine::Encryption::Plain,
        &roots,
        &params(),
        &Open,
    )
    .await
    .expect("another holder's sweep");
    assert_eq!(report.ended, Some(SweepEnd::Done), "{report:?}");
    match Engine::open_at_commit(inner, refs, fx.vol, base, cfg()).await {
        Ok(engine) => engine.read(0, SIZE).await.ok() == Some(base_content),
        Err(_) => false,
    }
}

/// The upgrade window (§5): a `cache` volume with no base pin row gets
/// one, naming its base, before its uploader's first sweep, in a
/// transaction of its own.
#[tokio::test]
async fn a_cache_volume_pins_its_base_before_its_first_sweep() {
    let fx = Fixture::cache(421).await;
    let base = fx.base.expect("a base");
    let store = fx.start();
    let mut up: Up =
        skyzfs_upload::Driver::with_slices(store, fx.remote().with_base_pin(HOLDER), 8);
    cuts_only(&mut up).await;
    let refs = ObjectRefStore::new(fx.store.inner().clone());
    assert_eq!(
        refs.meta_get(fx.vol, &basepin_key(HOLDER))
            .await
            .expect("the row"),
        None,
        "no commit yet, no row"
    );
    touched(&fx).await;
    up.sweep(&params(), &Open, 0, GcPlants::default())
        .await
        .expect("the sweep")
        .expect("at rest");
    let row = refs
        .meta_get(fx.vol, &basepin_key(HOLDER))
        .await
        .expect("the row");
    assert_eq!(row.as_deref().and_then(decode_basepin), Some(base));
}

/// §5: the base pin is removed once the volume is `complete` (after a
/// `serve --hydrate` promotion, or a rebase that leaves it complete): its
/// uploader, which pins no base, deletes a row it finds before its first
/// sweep, and the sweep then collects what only the old base kept.
/// Mutant: the row left (a stray pin for good, its base's closure never
/// collected); the row of a `cache` volume deleted.
#[tokio::test]
async fn a_complete_volume_lets_its_base_pin_go_before_its_first_sweep() {
    let fx = Fixture::new(422).await;
    let refs = ObjectRefStore::new(fx.store.inner().clone());
    refs.transact(
        fx.vol,
        vec![RefOp::MetaPut {
            key: basepin_key(HOLDER),
            value: encode_basepin(&c(9)),
        }],
    )
    .await
    .expect("a row left by the volume's days as `cache`");
    let store = fx.start();
    let mut up: Up =
        skyzfs_upload::Driver::with_slices(store, fx.remote().with_instance(HOLDER), 8);
    cuts_only(&mut up).await;
    touched(&fx).await;
    let report = up
        .sweep(&params(), &Open, 0, GcPlants::default())
        .await
        .expect("the sweep")
        .expect("at rest");
    assert_eq!(report.ended, Some(SweepEnd::Done), "{report:?}");
    assert_eq!(
        refs.meta_get(fx.vol, &basepin_key(HOLDER))
            .await
            .expect("the row"),
        None,
        "a complete volume pins no base"
    );
    // A `cache` volume's row is its own to keep.
    let fx = Fixture::cache(423).await;
    let base = fx.base.expect("a base");
    let store = fx.start();
    let mut up: Up =
        skyzfs_upload::Driver::with_slices(store, fx.remote().with_base_pin(HOLDER), 8);
    cuts_only(&mut up).await;
    touched(&fx).await;
    up.sweep(&params(), &Open, 0, GcPlants::default())
        .await
        .expect("the sweep")
        .expect("at rest");
    up.sweep(&params(), &Open, 0, GcPlants::default())
        .await
        .expect("the second sweep")
        .expect("at rest");
    let refs = ObjectRefStore::new(fx.store.inner().clone());
    let row = refs
        .meta_get(fx.vol, &basepin_key(HOLDER))
        .await
        .expect("the row");
    assert_eq!(row.as_deref().and_then(decode_basepin), Some(base));
}

/// B2 of the review of #313: the base pin row is keyed by the writer's
/// instance (its holder), so a `cache` writer's commits never overwrite
/// another instance's row.
#[tokio::test]
async fn a_cache_writer_writes_only_its_own_base_pin_row() {
    let mut fx = Fixture::cache(424).await;
    let base = fx.base.expect("a base");
    let refs = ObjectRefStore::new(fx.store.inner().clone());
    refs.transact(
        fx.vol,
        vec![RefOp::MetaPut {
            key: basepin_key("node-b"),
            value: encode_basepin(&c(8)),
        }],
    )
    .await
    .expect("another instance's row");
    let store = fx.start();
    let mut up: Up =
        skyzfs_upload::Driver::with_slices(store, fx.remote().with_base_pin(HOLDER), 8);
    cut(&mut fx, &mut up, 10, 0x10, 7);
    cuts_only(&mut up).await;
    assert_ne!(fx.uploaded().await.head, base, "a commit landed");
    let row = |key: String| {
        let refs = &refs;
        let vol = fx.vol;
        async move {
            refs.meta_get(vol, &key)
                .await
                .expect("the row")
                .as_deref()
                .and_then(decode_basepin)
        }
    };
    assert_eq!(row(basepin_key(HOLDER)).await, Some(base), "its own row");
    assert_eq!(
        row(basepin_key("node-b")).await,
        Some(c(8)),
        "another instance's row untouched"
    );
}

/// B2 of the review of #313: a `complete` writer's first sweep lets only
/// its own base pin row go; another instance's row stays, and the sweep
/// keeps the commit it names.
#[tokio::test]
async fn a_complete_writer_lets_only_its_own_base_pin_go() {
    let mut fx = Fixture::new(425).await;
    let refs = ObjectRefStore::new(fx.store.inner().clone());
    let first = refs
        .get(fx.vol, "head")
        .await
        .expect("head")
        .expect("a head")
        .commit;
    refs.transact(
        fx.vol,
        vec![
            RefOp::MetaPut {
                key: basepin_key(HOLDER),
                value: encode_basepin(&c(9)),
            },
            RefOp::MetaPut {
                key: basepin_key("node-b"),
                value: encode_basepin(&first),
            },
        ],
    )
    .await
    .expect("the rows");
    let store = fx.start();
    let mut up: Up =
        skyzfs_upload::Driver::with_slices(store, fx.remote().with_instance(HOLDER), 8);
    for (i, txg) in [7u64, 8, 9].into_iter().enumerate() {
        cut(&mut fx, &mut up, 10 + i as u64, 0x20 + i as u8, txg);
        cuts_only(&mut up).await;
    }
    touched(&fx).await;
    let report = up
        .sweep(&params(), &Open, 0, GcPlants::default())
        .await
        .expect("the sweep")
        .expect("at rest");
    assert_eq!(report.ended, Some(SweepEnd::Done), "{report:?}");
    assert_eq!(
        refs.meta_get(fx.vol, &basepin_key(HOLDER))
            .await
            .expect("the row"),
        None,
        "its own row let go"
    );
    let other = refs
        .meta_get(fx.vol, &basepin_key("node-b"))
        .await
        .expect("the row");
    assert_eq!(other.as_deref().and_then(decode_basepin), Some(first));
    use skynbd_store::ObjectStore;
    assert!(
        fx.store
            .inner()
            .exists(&keys::commit(fx.vol, &first))
            .await
            .expect("exists"),
        "the commit another instance's base pin names is kept"
    );
}

/// A base pin row whose commit is gone (left by another instance on a
/// clone that `delete --clone` deleted, and the name cloned again) keeps
/// nothing and is reported as stray: it does not give every sweep up.
#[tokio::test]
async fn a_base_pin_on_a_commit_gone_is_stray() {
    let fx = Fixture::new(426).await;
    ObjectRefStore::new(fx.store.inner().clone())
        .transact(
            fx.vol,
            vec![RefOp::MetaPut {
                key: basepin_key("node-gone"),
                value: encode_basepin(&c(9)),
            }],
        )
        .await
        .expect("the row");
    touched(&fx).await;
    let inner = fx.store.inner().clone();
    let refs = ObjectRefStore::new(inner.clone());
    let report = sweep_volume(
        &inner,
        &refs,
        fx.vol,
        &skynbd_engine::Encryption::Plain,
        &Roots::default(),
        &params(),
        &Open,
    )
    .await
    .expect("the sweep");
    assert_eq!(report.ended, Some(SweepEnd::Done), "{report:?}");
    assert!(
        report.stray.iter().any(|s| s.contains("node-gone")),
        "{:?}",
        report.stray
    );
}

/// §6: a base pin of an instance no longer served is stray, "reported by
/// name and age" (non-blocking 1 of the delta review of #313). The
/// policy hands every base pin row but the sweeping daemon's own to the
/// engine to report, and roots every row as before.
#[test]
fn the_base_pins_of_other_instances_are_handed_on_to_be_reported() {
    let vol = VolumeId(ulid::Ulid::from(78u128));
    let mut rows = the_rows(vol);
    rows.meta.push((basepin_key("own"), encode_basepin(&c(11))));
    let words = "base pin some-volume".to_string();
    for (instance, reported) in [
        (
            None,
            vec![(c(5), words.clone()), (c(11), "base pin own".into())],
        ),
        (Some("own"), vec![(c(5), words.clone())]),
        (Some("some-volume"), vec![(c(11), "base pin own".into())]),
    ] {
        let roots = Roots {
            instance: instance.map(str::to_owned),
            ..the_roots(0)
        };
        let set = roots.roots(vol, &rows, 1_040);
        let mut got = set.reported.clone();
        got.sort();
        assert_eq!(got, reported, "instance {instance:?}");
        for base in [c(5), c(11)] {
            assert!(
                set.if_present.iter().any(|(h, _)| *h == base),
                "every row still rooted, instance {instance:?}"
            );
        }
    }
}

/// §6 (non-blocking 1 of the delta review of #313): another instance's
/// base pin row is reported by its holder and the age of its commit even
/// where the commit is there and kept; the sweeping daemon's own row is
/// not reported. The age is the sweep's reference less the commit's
/// listed time, both of the store's clock.
#[tokio::test]
async fn another_instances_base_pin_is_reported_by_name_and_age_when_kept() {
    let mut fx = Fixture::cache(427).await;
    let base = fx.base.expect("a base");
    let refs = ObjectRefStore::new(fx.store.inner().clone());
    refs.transact(
        fx.vol,
        vec![RefOp::MetaPut {
            key: basepin_key("node-b"),
            value: encode_basepin(&base),
        }],
    )
    .await
    .expect("another instance's row");
    let store = fx.start();
    let mut up: Up =
        skyzfs_upload::Driver::with_slices(store, fx.remote().with_base_pin(HOLDER), 8);
    cut(&mut fx, &mut up, 10, 0x10, 7);
    cuts_only(&mut up).await;
    touched(&fx).await;
    let report = up
        .sweep(&params(), &Open, 0, GcPlants::default())
        .await
        .expect("the sweep")
        .expect("at rest");
    assert_eq!(report.ended, Some(SweepEnd::Done), "{report:?}");
    assert!(
        !report.stray.iter().any(|s| s.contains(HOLDER)),
        "its own row is not stray: {:?}",
        report.stray
    );
    let said: Vec<&String> = report
        .stray
        .iter()
        .filter(|s| s.contains("node-b"))
        .collect();
    assert_eq!(said.len(), 1, "{:?}", report.stray);
    use skynbd_store::ObjectStore;
    let listed = fx
        .store
        .inner()
        .list_with_mtime(&keys::commit(fx.vol, &base))
        .await
        .expect("the listing");
    let put = listed
        .iter()
        .find_map(|(_, m)| *m)
        .expect("the base is there, with a time");
    let reference = report.reference_ms.expect("a reference");
    let age = reference - put;
    assert!(age >= 5, "touched 5 ms after: {age}");
    assert_eq!(
        said[0].as_str(),
        format!("base pin node-b: kept; its commit put {age} ms before the sweep's reference"),
    );
}

// ---------------------------------------------------- a reader's pin

type PinRefs = Arc<ObjectRefStore<Store>>;

/// B3 of #308's review: a reader's pin compares the cut row onto itself
/// and leaves head's generation as it was, so the uploader's next commit
/// lands. Plant: the compare a `CasRef` of head onto itself, which bumps
/// the generation and fails the uploader's next commit.
#[tokio::test]
async fn a_readers_pin_leaves_the_uploaders_next_commit_alone() {
    for plant in [0, GcPlants::PIN_BY_SELF_SWAP] {
        let landed = next_commit_after_a_pin(430, plant).await;
        assert_eq!(landed, plant == 0, "plant {plant:#x}");
    }
}

async fn next_commit_after_a_pin(seed: u64, plant: u32) -> bool {
    let mut fx = Fixture::new(seed).await;
    let store = fx.start();
    let mut up = fx.driver(store, 8);
    cut(&mut fx, &mut up, 10, 0x10, 7);
    cuts_only(&mut up).await;
    let head = fx.uploaded().await.head;
    let seen = fx.row_bytes().await;
    let refs: PinRefs = Arc::new(ObjectRefStore::new(fx.store.clone()));
    let pin = ReaderPin::take(
        fx.store.clone(),
        Arc::clone(&refs),
        fx.vol,
        "reader-1",
        vec![head],
        (ROW_KEY, seen),
        Duration::from_secs(30),
        plants(plant),
    )
    .await
    .expect("the pin");
    let rows = refs.rows(fx.vol).await.expect("the rows");
    let set = Roots::default().roots(fx.vol, &rows, 0);
    assert!(set.commits.contains(&head), "the pin roots its commit");
    cut(&mut fx, &mut up, 11, 0x11, 8);
    let landed = up.run().await.is_ok() && fx.uploaded().await.group == Some(8);
    pin.release().await.expect("the release");
    landed
}

/// Root 5 (§5): a reader's valid pin keeps the commit it holds through a
/// sweep in which no other root keeps it (two cuts later, neither head
/// nor head's parent, and no uploader's own roots). Plant: reader rows
/// not rooted, so the commit is swept under the valid pin (the sweep
/// rig's S4, `serve --plant sweep-reader-not-rooted`).
#[tokio::test]
async fn a_readers_commit_is_kept_while_its_pin_is_valid() {
    for plant in [0, GcPlants::READER_NOT_ROOTED] {
        let kept = reader_commit_after_a_sweep(435, plant).await;
        assert_eq!(kept, plant == 0, "plant {plant:#x}");
    }
}

async fn reader_commit_after_a_sweep(seed: u64, plant: u32) -> bool {
    let mut fx = Fixture::new(seed).await;
    let store = fx.start();
    let mut up = fx.driver(store, 8);
    cut(&mut fx, &mut up, 10, 0x10, 7);
    cuts_only(&mut up).await;
    let held = fx.uploaded().await.head;
    let seen = fx.row_bytes().await;
    let refs: PinRefs = Arc::new(ObjectRefStore::new(fx.store.clone()));
    let pin = ReaderPin::take(
        fx.store.clone(),
        Arc::clone(&refs),
        fx.vol,
        "reader-1",
        vec![held],
        (ROW_KEY, seen),
        Duration::from_secs(30),
        GcPlants::default(),
    )
    .await
    .expect("the pin");
    for (block, byte, txg) in [(11, 0x11, 8), (12, 0x12, 9)] {
        cut(&mut fx, &mut up, block, byte, txg);
        cuts_only(&mut up).await;
    }
    assert_ne!(fx.uploaded().await.head, held, "head moved on");
    touched(&fx).await;
    let inner = fx.store.inner().clone();
    let swept = ObjectRefStore::new(inner.clone());
    let roots = Roots {
        plants: plants(plant),
        ..Roots::default()
    };
    let report = sweep_volume(
        &inner,
        &swept,
        fx.vol,
        &skynbd_engine::Encryption::Plain,
        &roots,
        &params(),
        &Open,
    )
    .await
    .expect("the sweep");
    assert_eq!(report.ended, Some(SweepEnd::Done), "{report:?}");
    assert!(pin.valid(), "the pin is valid through the sweep");
    let kept = Engine::open_at_commit(inner, swept, fx.vol, held, cfg())
        .await
        .is_ok();
    pin.release().await.expect("the release");
    kept
}

/// A pin whose row moved since the lookup is not taken (the compare
/// fails), and nothing is pinned.
#[tokio::test]
async fn a_pin_on_a_row_that_moved_is_not_taken() {
    let mut fx = Fixture::new(431).await;
    let store = fx.start();
    let mut up = fx.driver(store, 8);
    cut(&mut fx, &mut up, 10, 0x10, 7);
    cuts_only(&mut up).await;
    let head = fx.uploaded().await.head;
    let seen = fx.row_bytes().await;
    cut(&mut fx, &mut up, 11, 0x11, 8);
    cuts_only(&mut up).await;
    let refs: PinRefs = Arc::new(ObjectRefStore::new(fx.store.clone()));
    let taken = ReaderPin::take(
        fx.store.clone(),
        Arc::clone(&refs),
        fx.vol,
        "reader-1",
        vec![head],
        (ROW_KEY, seen),
        Duration::from_secs(30),
        GcPlants::default(),
    )
    .await;
    assert!(
        matches!(taken, Err(PinError::Moved(_))),
        "{:?}",
        taken.err()
    );
    assert_eq!(
        refs.meta_get(fx.vol, &reader_key("reader-1"))
            .await
            .expect("the row"),
        None
    );
}

/// Test 2, the reader's side: its expiry is the refs object's time plus
/// the time to live, and it reads only before its deadline on the
/// monotonic clock; once its row is gone, its renewal is refused and it
/// must stop. Plant: the expiry ignored by the reader.
#[tokio::test(start_paused = true)]
async fn a_reader_stops_at_its_deadline_and_when_its_pin_is_gone() {
    for plant in [0, GcPlants::READER_IGNORES_EXPIRY] {
        let stopped = reader_stops(432, plant).await;
        assert_eq!(stopped, plant == 0, "plant {plant:#x}");
    }
}

async fn reader_stops(seed: u64, plant: u32) -> bool {
    let mut fx = Fixture::new(seed).await;
    let store = fx.start();
    let mut up = fx.driver(store, 8);
    cut(&mut fx, &mut up, 10, 0x10, 7);
    cuts_only(&mut up).await;
    let head = fx.uploaded().await.head;
    let seen = fx.row_bytes().await;
    let refs: PinRefs = Arc::new(ObjectRefStore::new(fx.store.clone()));
    let ttl = Duration::from_secs(30);
    let mut pin = ReaderPin::take(
        fx.store.clone(),
        Arc::clone(&refs),
        fx.vol,
        "reader-1",
        vec![head],
        (ROW_KEY, seen),
        ttl,
        plants(plant),
    )
    .await
    .expect("the pin");
    let row = refs
        .meta_get(fx.vol, &reader_key("reader-1"))
        .await
        .expect("the row")
        .and_then(|bytes| ReaderRow::decode(&bytes))
        .expect("a reader's row");
    assert_eq!(row.commits, vec![head]);
    assert!(pin.valid() && !pin.renewal_due());
    assert!(pin.deadline() <= Instant::now() + ttl);
    tokio::time::advance(Duration::from_secs(21)).await;
    assert!(pin.renewal_due(), "a third or less left");
    pin.renew().await.expect("the renewal");
    assert!(pin.valid());
    tokio::time::advance(ttl).await;
    let past_deadline = !pin.valid();
    // Its row taken away (as an expired pin's may be): the renewal is
    // refused.
    refs.transact(
        fx.vol,
        vec![RefOp::MetaDelete {
            key: reader_key("reader-1"),
        }],
    )
    .await
    .expect("the row deleted");
    assert!(matches!(pin.renew().await, Err(PinError::Gone(_))));
    past_deadline
}

/// A renewal whose listing of the refs object fails returns the error
/// and writes no row: as first built it wrote an expiry counted from the
/// epoch (already past), so a sweep before the next renewal ignored a pin
/// whose reader still held a valid deadline (non-blocking 1 of the review
/// of #313).
#[tokio::test]
async fn a_renewal_whose_listing_fails_writes_no_expired_row() {
    let mut fx = Fixture::new(433).await;
    let store = fx.start();
    let mut up = fx.driver(store, 8);
    cut(&mut fx, &mut up, 10, 0x10, 7);
    cuts_only(&mut up).await;
    let head = fx.uploaded().await.head;
    let seen = fx.row_bytes().await;
    let refs: PinRefs = Arc::new(ObjectRefStore::new(fx.store.clone()));
    // The pin's own store, for its listings only, failed on purpose.
    let listing = skynbd_store::FaultStore::new(fx.store.clone());
    let mut pin = ReaderPin::take(
        listing.clone(),
        Arc::clone(&refs),
        fx.vol,
        "reader-1",
        vec![head],
        (ROW_KEY, seen),
        Duration::from_secs(30),
        GcPlants::default(),
    )
    .await
    .expect("the pin");
    let expiry = |refs: PinRefs, vol: VolumeId| async move {
        refs.meta_get(vol, &reader_key("reader-1"))
            .await
            .expect("the row")
            .and_then(|bytes| ReaderRow::decode(&bytes))
            .expect("a reader's row")
            .expires_ms
    };
    let before = expiry(Arc::clone(&refs), fx.vol).await;
    listing.arm(FaultOp::Any, "refs", 0).await;
    assert!(
        matches!(pin.renew().await, Err(PinError::Store(_))),
        "the listing's failure is the renewal's"
    );
    listing.disarm().await;
    assert!(
        expiry(Arc::clone(&refs), fx.vol).await >= before,
        "no expiry below the row's"
    );
}

/// The sweep's owner removes reader rows expired past the margin, so that
/// a reader killed mid-read does not leave its row for good (nor block
/// `delete --clone`); a row not expired, or within the margin, stays
/// (non-blocking 2 of the review of #313).
#[tokio::test]
async fn a_sweep_removes_reader_rows_expired_past_the_margin() {
    let mut fx = Fixture::new(434).await;
    let store = fx.start();
    let mut up = fx.driver(store, 8);
    cut(&mut fx, &mut up, 10, 0x10, 7);
    cuts_only(&mut up).await;
    let head = fx.uploaded().await.head;
    let refs = ObjectRefStore::new(fx.store.inner().clone());
    let row = |expires_ms| {
        ReaderRow {
            expires_ms,
            commits: vec![head],
        }
        .encode()
    };
    refs.transact(
        fx.vol,
        vec![
            RefOp::MetaPut {
                key: reader_key("dead"),
                value: row(1),
            },
            RefOp::MetaPut {
                key: reader_key("live"),
                value: row(u64::MAX / 2),
            },
        ],
    )
    .await
    .expect("the rows");
    touched(&fx).await;
    let report = up
        .sweep(&params(), &Open, 50, GcPlants::default())
        .await
        .expect("the sweep")
        .expect("at rest");
    assert_eq!(report.ended, Some(SweepEnd::Done), "{report:?}");
    assert_eq!(
        refs.meta_get(fx.vol, &reader_key("dead"))
            .await
            .expect("the row"),
        None,
        "an expired reader's row removed"
    );
    assert!(
        refs.meta_get(fx.vol, &reader_key("live"))
            .await
            .expect("the row")
            .is_some(),
        "a live reader's row kept"
    );
}

// ------------------------------------------------------- the lease

/// The refs object's clock, and the wall clock, apart from tokio's.
#[derive(Clone)]
struct Clock(Arc<AtomicU64>);

impl Clock {
    fn new() -> Self {
        Self(Arc::new(AtomicU64::new(1_000_000)))
    }

    fn now(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }

    fn set(&self, ms: u64) {
        self.0.store(ms, Ordering::SeqCst);
    }

    fn refs(&self, fx: &Fixture) -> Arc<ObjectRefStore<Store>> {
        let now = Arc::clone(&self.0);
        Arc::new(
            ObjectRefStore::new(fx.store.clone())
                .with_clock(Arc::new(move || now.load(Ordering::SeqCst))),
        )
    }
}

/// Whether the gate with `plant` allows a DELETE now.
fn allows(watch: &skyzfs_upload::LeaseWatch, clock: &Clock, plant: u32) -> bool {
    let wall = {
        let clock = clock.clone();
        move || clock.now()
    };
    LeaseGate {
        watch,
        margin: Duration::from_millis(TTL / 2),
        wall: &wall,
        answered: None,
        plants: plants(plant),
    }
    .lease_allows()
}

/// Test 4, the lease's side: a DELETE only while the lease left,
/// measured on the monotonic clock from the send of the last renewal
/// that succeeded, is more than the margin; none while a renewal has
/// failed (`Unsure`), none once lost. A wall clock stepped back changes
/// nothing. Plants: DELETEs while `Unsure`; DELETEs after the lease is
/// lost; the lease left measured on the wall clock.
#[tokio::test(start_paused = true)]
async fn the_lease_gate() {
    let fx = Fixture::new(440).await;
    let clock = Clock::new();
    let mut keeper = Keeper::new(clock.refs(&fx), fx.vol, HOLDER, TTL);
    let watch = keeper.watch();
    assert!(!allows(&watch, &clock, 0), "not taken yet");
    keeper.keep().await;
    assert!(allows(&watch, &clock, 0), "taken");
    tokio::time::advance(Duration::from_secs(14)).await;
    assert!(allows(&watch, &clock, 0), "16 s left");
    tokio::time::advance(Duration::from_secs(2)).await;
    assert!(!allows(&watch, &clock, 0), "14 s left: within the margin");

    // The wall clock stepped back 20 s: the expiry it reads looks far.
    clock.set(clock.now() - 20_000);
    assert!(!allows(&watch, &clock, 0), "the monotonic clock decides");
    assert!(
        allows(&watch, &clock, GcPlants::LEASE_BY_WALL_CLOCK),
        "plant: the lease left on the wall clock, not caught"
    );
    clock.set(clock.now() + 20_000 + 16_000);

    keeper.keep().await;
    assert!(allows(&watch, &clock, 0), "renewed");
    fx.store.arm(FaultOp::Any, "refs", 0).await;
    keeper.keep().await;
    fx.store.disarm().await;
    assert!(
        matches!(keeper.state(), skyzfs_upload::LeaseState::Unsure { .. }),
        "{:?}",
        keeper.state()
    );
    assert!(!allows(&watch, &clock, 0), "unsure");
    assert!(
        allows(&watch, &clock, GcPlants::UNSURE_IGNORED),
        "plant: DELETEs while unsure, not caught"
    );
    keeper.keep().await;
    assert!(allows(&watch, &clock, 0), "held again");
    keeper.fenced("node-b".into(), 9);
    assert!(!allows(&watch, &clock, 0), "lost");
    assert!(
        allows(&watch, &clock, GcPlants::LOST_IGNORED),
        "plant: DELETEs after the lease is lost, not caught"
    );
}

// ------------------------------------------------------- the cadence

/// Test 9's cadence: the first sweep ten minutes after the lease is
/// first held; then by growth (a quarter of the store, at least 1 GiB),
/// never sooner than ten minutes after the last began; a retire alone
/// makes one due only a day later; asked through the channel, at once
/// where forced, else past the floor.
#[test]
fn the_cadence() {
    const GIB: u64 = 1 << 30;
    let t0 = Instant::now();
    let at = |s: u64| t0 + Duration::from_secs(s);
    let mut cadence = Cadence::new(CadenceConfig::default());
    cadence.ask(true);
    assert_eq!(cadence.due(at(0), 0), None, "the lease not held");
    cadence = Cadence::new(CadenceConfig::default());
    cadence.held(at(0));
    cadence.held(at(100));
    assert_eq!(cadence.due(at(599), 10 * GIB), None);
    assert_eq!(cadence.due(at(600), 0), Some("first after the start"));
    cadence.began(at(600), 0);
    cadence.ended(Some(8 * GIB));
    // Growth: a quarter of 8 GiB.
    assert_eq!(cadence.due(at(1199), 3 * GIB), None, "the floor");
    assert_eq!(cadence.due(at(1200), 2 * GIB - 1), None);
    assert_eq!(cadence.due(at(1200), 2 * GIB), Some("growth"));
    cadence.began(at(1200), 2 * GIB);
    cadence.ended(None);
    assert_eq!(
        cadence.due(at(1800), 4 * GIB),
        Some("growth"),
        "a sweep given up keeps the store's last figure"
    );
    cadence.began(at(1800), 4 * GIB);
    cadence.ended(Some(GIB));
    // At least 1 GiB however small the store.
    assert_eq!(cadence.due(at(2400), 5 * GIB - 1), None);
    assert_eq!(cadence.due(at(2400), 5 * GIB), Some("growth"));
    // A retire alone: not due until a day after it.
    cadence.retired(at(2400));
    cadence.retired(at(3000));
    assert_eq!(cadence.due(at(2400 + 86_399), 4 * GIB), None);
    assert_eq!(
        cadence.due(at(2400 + 86_400), 4 * GIB),
        Some("after a retire")
    );
    cadence.began(at(90_000), 4 * GIB);
    assert_eq!(cadence.due(at(90_000 + 86_400), 4 * GIB), None, "swept");
    // Asked: past the floor; forced: at once.
    cadence.ask(false);
    assert!(cadence.asked());
    assert_eq!(cadence.due(at(90_001), 4 * GIB), None, "within the floor");
    assert_eq!(cadence.due(at(90_600), 4 * GIB), Some("asked"));
    cadence.ask(true);
    assert_eq!(cadence.due(at(90_001), 4 * GIB), Some("forced"));
    cadence.began(at(90_001), 4 * GIB);
    assert!(!cadence.asked());
    assert_eq!(cadence.last_began(), Some(at(90_001)));
}

// ------------------------------------------------------ the uploader

type LeaseRefs = Arc<ObjectRefStore<Store>>;
type Fenced = EngineRemote<Store, Arc<ActingRefStore<LeaseRefs>>>;

fn fenced(fx: &Fixture, clock: &Clock) -> impl FnMut(u64) -> Fenced {
    let (store, vol, refs) = (fx.store.clone(), fx.vol, clock.refs(fx));
    move |epoch| {
        let acting = Arc::new(ActingRefStore::new(Arc::clone(&refs), HOLDER, epoch));
        EngineRemote::new(store.clone(), acting, vol, cfg())
    }
}

type Swept = Uploader<
    skyzfs_local::inplace::InPlace<skyzfs_local::sim::SimDisk>,
    Fenced,
    LeaseRefs,
    Box<dyn FnMut(u64) -> Fenced>,
>;

/// An uploader of one cut of group 7 that sweeps with `plant`; `pool@t`
/// asked of it.
async fn sweeping(fx: &mut Fixture, clock: &Clock, plant: u32) -> Swept {
    let mut store = fx.start();
    fx.write(&mut store, 10, 0x10);
    fx.group(&mut store, 7);
    let state = store.cut_state_id().expect("the cut state");
    let make: Box<dyn FnMut(u64) -> Fenced> = Box::new(fenced(fx, clock));
    let keeper = Keeper::new(clock.refs(fx), fx.vol, HOLDER, TTL);
    let mut sweeps = Sweeps::new(CadenceConfig::default(), TTL);
    sweeps.params = params();
    sweeps.plants = plants(plant);
    let mut up = Uploader::with_slices(store, keeper, make, 16).with_sweeps(sweeps);
    *up.publishing() = Publishing::new(Some(ATTACHMENT), Some(state));
    assert_eq!(
        up.publishing().ask(request(state, "t", 0, 7)),
        Answer::Accepted
    );
    up
}

/// Turn `up` for `time`, moving tokio's clock by each wait; the sweeps
/// begun in it.
async fn turn_for(up: &mut Swept, time: Duration) -> u64 {
    let before = up.sweep_figures().sweeps;
    let end = Instant::now() + time;
    while Instant::now() < end {
        let wait = up.turn().await;
        tokio::time::advance(wait.min(end.saturating_duration_since(Instant::now()))).await;
        if wait.is_zero() {
            tokio::task::yield_now().await;
        }
    }
    up.sweep_figures().sweeps - before
}

/// The uploader's sweeps: none before ten minutes after the lease is
/// first held, then the first; none after a retire alone (plant: a sweep
/// per round); one at once when forced through the channel, and one
/// asked only once the floor has passed.
#[tokio::test(start_paused = true)]
async fn the_uploader_sweeps_on_its_cadence() {
    let mut fx = Fixture::new(450).await;
    let clock = Clock::new();
    let mut up = sweeping(&mut fx, &clock, 0).await;
    assert_eq!(turn_for(&mut up, 9 * MINUTE).await, 0, "within ten minutes");
    let head = {
        let refs = ObjectRefStore::new(fx.store.inner().clone());
        refs.get(fx.vol, "head")
            .await
            .expect("head")
            .expect("a head")
            .commit
    };
    assert_eq!(up.publishing().progress("t"), Progress::Done(head));
    assert_eq!(turn_for(&mut up, 2 * MINUTE).await, 1, "the first");
    let figures = up.shown().sweeps.expect("an uploader that sweeps");
    assert_eq!(figures.last_why, Some("first after the start"));
    assert_eq!((figures.done, figures.given_up, figures.failed), (1, 0, 0));
    assert_eq!(turn_for(&mut up, 11 * MINUTE).await, 0, "nothing grew");

    assert_eq!(retire(&mut up, "t", head).await, Retired::Retired);
    assert_eq!(turn_for(&mut up, 2 * MINUTE).await, 0, "a retire alone");
    assert_eq!(up.sweep_figures().retired_since, 1);

    assert_eq!(ask(&mut up, true), SweepAsked::Accepted);
    assert_eq!(turn_for(&mut up, Duration::from_secs(1)).await, 1, "forced");
    assert_eq!(up.sweep_figures().last_why, Some("forced"));
    assert_eq!(ask(&mut up, false), SweepAsked::Accepted);
    assert!(up.shown().sweeps.expect("sweeps").asked);
    assert_eq!(turn_for(&mut up, 9 * MINUTE).await, 0, "the floor");
    assert_eq!(turn_for(&mut up, 2 * MINUTE).await, 1, "asked");

    // Plant: a sweep after each retire round.
    let mut fx = Fixture::new(451).await;
    let clock = Clock::new();
    let mut up = sweeping(&mut fx, &clock, GcPlants::SWEEP_PER_ROUND).await;
    assert_eq!(turn_for(&mut up, 11 * MINUTE).await, 1);
    let head = {
        let refs = ObjectRefStore::new(fx.store.inner().clone());
        refs.get(fx.vol, "head")
            .await
            .expect("head")
            .expect("a head")
            .commit
    };
    assert_eq!(retire(&mut up, "t", head).await, Retired::Retired);
    assert_ne!(
        turn_for(&mut up, 2 * MINUTE).await,
        0,
        "plant: a sweep per round, not caught"
    );
}

/// An uploader given no sweeps answers that it does not sweep.
#[tokio::test(start_paused = true)]
async fn an_uploader_that_does_not_sweep_says_so() {
    let mut fx = Fixture::new(452).await;
    let clock = Clock::new();
    let store = {
        let mut store = fx.start();
        fx.write(&mut store, 10, 0x10);
        fx.group(&mut store, 7);
        store
    };
    let keeper = Keeper::new(clock.refs(&fx), fx.vol, HOLDER, TTL);
    let mut up = Uploader::with_slices(store, keeper, fenced(&fx, &clock), 16);
    let (reply, mut answer) = tokio::sync::oneshot::channel();
    assert!(!up.control(Control::Sweep { force: true, reply }));
    assert_eq!(answer.try_recv(), Ok(SweepAsked::NotSweeping));
    assert_eq!(up.shown().sweeps, None);
}

/// M4.5g: an uploader with a refs mark whose sweeps no check of that
/// mark reads the version for (the safer default): its sweep is refused
/// before it begins, with its words, and deletes nothing.
#[tokio::test(start_paused = true)]
async fn an_uploader_with_a_mark_and_no_check_sweeps_nothing() {
    use skyzfs_upload::mark::{Identity, Mark, MemoryFiles};
    use skyzfs_upload::uploader::SWEEP_NOT_CHECKED;
    let mut fx = Fixture::new(453).await;
    let clock = Clock::new();
    let mark = Mark::new(
        Identity {
            volume: fx.vol,
            lineage: fx.vol,
            kcv: [9; 16],
        },
        None,
        Box::new(MemoryFiles::default()),
        Duration::from_secs(3600),
    )
    .expect("a mark");
    let mut up = sweeping(&mut fx, &clock, 0).await.with_mark(mark);
    assert_eq!(turn_for(&mut up, 9 * MINUTE).await, 0, "within ten minutes");
    let before = keys_of(&fx).await;
    assert_eq!(turn_for(&mut up, 2 * MINUTE).await, 1, "the first");
    let figures = up.sweep_figures();
    assert_eq!((figures.done, figures.refused, figures.deleted), (0, 1, 0));
    assert_eq!(
        figures.last.as_ref().and_then(|r| r.ended.clone()),
        Some(SweepEnd::Refused(SWEEP_NOT_CHECKED.into()))
    );
    let after = keys_of(&fx).await;
    let gone: Vec<_> = before.iter().filter(|k| !after.contains(k)).collect();
    assert!(gone.is_empty(), "deleted: {gone:?}");
}

fn ask(up: &mut Swept, force: bool) -> SweepAsked {
    let (reply, mut answer) = tokio::sync::oneshot::channel();
    up.control(Control::Sweep { force, reply });
    answer.try_recv().expect("answered at once")
}

async fn retire(up: &mut Swept, name: &str, commit: CommitHash) -> Retired {
    let (reply, mut answer) = tokio::sync::oneshot::channel();
    up.control(Control::Retire {
        name: name.into(),
        commit,
        reply,
    });
    for _ in 0..20 {
        if let Ok(answer) = answer.try_recv() {
            return answer.expect("retired");
        }
        let wait = up.turn().await;
        tokio::time::advance(wait).await;
    }
    panic!("no answer to the retire");
}
