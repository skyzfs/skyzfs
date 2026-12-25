//! The cuts of a `cache` volume across its hydration and promotion
//! (M3.7), through the real uploader: a cut made while blocks were
//! absent leaves them to its base, and object storage holds the volume
//! as it was at the cut's instant, whatever is filled and written after
//! it and wherever the daemon dies; and a volume that a daemon from
//! before the promotion looked at the cuts promoted over such a cut never
//! uploads it.

mod common;

use std::time::{Duration, Instant};

use common::*;
use skyzfs_blk::BlockTarget;
use skyzfs_local::inplace::{HydrateState, InPlace, PRESENT_NAME};
use skyzfs_local::io::{Dir, File};
use skyzfs_local::sim::SimDisk;
use skyzfs_local::volume::VOLUME_NAME;
use skyzfs_upload::{Doing, Step};

/// A block no test writes before its first cut: absent at the cut's
/// instant, filled by the walk, and written after.
const FILLED: u64 = 130;

/// When the volume is hydrated to its end, beside the cut of group 7.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hydrated {
    /// With the cut held, and none of it uploaded.
    Held,
    /// With the cut's upload under way, a slice of it read.
    Uploading,
    /// With a commit of the cut whose reply was lost: head is the cut,
    /// and the store still holds it.
    Landed,
    /// Before the cut: the open epoch counts the whole volume, and the
    /// cut is frozen after the walk's end, by the same daemon.
    Open,
    /// With the cut held, by the start after the one that took it.
    LaterStart,
}

impl Hydrated {
    const ALL: [Hydrated; 5] = [
        Hydrated::Held,
        Hydrated::Uploading,
        Hydrated::Landed,
        Hydrated::Open,
        Hydrated::LaterStart,
    ];
}

/// Hydrate `store` until every block is local, and fifty turns more, in
/// which a promotion that need not wait comes.
fn hydrated(store: &mut InPlace<SimDisk>, case: &str) {
    if !store.hydrating() {
        store.hydrate(0).expect("the walk is begun");
    }
    let mut at = Instant::now();
    let mut more = 50;
    for _ in 0..4000 {
        if more == 0 {
            return;
        }
        store.hydrate_turn(at);
        store.poll(&mut Vec::new());
        at += Duration::from_millis(10);
        let f = store.hydrate_figures();
        more -= u32::from(f.hydrated == f.total);
    }
    panic!(
        "{case}: not every block local: {:?}",
        store.hydrate_figures()
    );
}

/// The first cut of a `cache` volume's state counts the whole volume,
/// and holds the blocks that were present: the others are its base's.
/// The volume is hydrated to its end while that cut is not committed; a
/// block that was absent at its instant and filled since is written;
/// the daemon dies and another takes over in the same boot. What the
/// uploader then commits is the volume at the cut's instant, without
/// the later write. After it the volume is promoted, and the promoted
/// volume's next cut is right too.
///
/// Before the promotion waited for such a cut, the start after it took
/// the state up as a `complete` volume's, the cut counted every block,
/// and the uploader read [`FILLED`] from the image: the later write, in
/// the commit of group 7.
#[tokio::test]
async fn a_whole_cut_not_committed_when_hydration_ends_is_uploaded_as_it_was() {
    let mut wrong = Vec::new();
    for (i, when) in Hydrated::ALL.into_iter().enumerate() {
        if let Err(e) = across_the_promotion(61 + i as u64, when).await {
            wrong.push(format!("{when:?}: {e}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The fixture, and its driver with the cut of group 7 held, the volume
/// hydrated to its end as `when` says.
async fn held_across(seed: u64, when: Hydrated) -> (Fixture, Up) {
    let case = format!("{when:?}");
    let mut fx = Fixture::cache(seed).await;
    let mut store = fx.start();
    fx.write(&mut store, 10, 0x10);
    if when == Hydrated::Open {
        hydrated(&mut store, &case);
    }
    fx.group(&mut store, 7);
    let mut up = fx.driver(store, 8);
    match when {
        Hydrated::Held => hydrated(up.local(), &case),
        Hydrated::Open => {}
        Hydrated::Uploading => {
            while !matches!(up.step().await.expect("a step"), Step::Read { .. }) {}
            hydrated(up.local(), &case);
        }
        Hydrated::Landed => {
            while up.doing() != Doing::Committing {
                up.step().await.expect("a step");
            }
            fx.store
                .arm_when(
                    skynbd_store::FaultOp::Put,
                    "refs",
                    0,
                    skynbd_store::FaultWhen::After,
                )
                .await;
            assert!(up.step().await.is_err(), "{case}: the reply is lost");
            fx.store.disarm().await;
            hydrated(up.local(), &case);
        }
        Hydrated::LaterStart => {
            fx.died(up);
            let mut store = fx.start();
            hydrated(&mut store, &case);
            up = fx.driver(store, 8);
        }
    }
    let held: Vec<u64> = up.local().held_cuts().iter().map(|c| c.number).collect();
    assert_eq!(held, [1], "{case}: the cut is held");
    (fx, up)
}

async fn across_the_promotion(seed: u64, when: Hydrated) -> Result<(), String> {
    let case = format!("{when:?}");
    let (mut fx, mut up) = held_across(seed, when).await;
    fx.write(up.local(), FILLED, 0xE1);
    let promoted = up.local().hydrate_figures().state == HydrateState::Promoted;
    fx.died(up);

    let mut up = fx.driver(fx.start(), 8);
    up.run().await.map_err(|e| format!("the upload: {e}"))?;
    let uploaded = fx.uploaded().await;
    if uploaded.group != Some(7) || uploaded.content != fx.at[&7] {
        return Err(format!(
            "group {:?} committed, not as the volume was at the instant of group 7{}; promoted \
             before the daemon died: {promoted}",
            uploaded.group,
            differing(&uploaded.content, &fx.at[&7])
        ));
    }
    fx.assert_uploaded(7, &case).await;

    // The cut is committed: nothing holds the promotion now.
    hydrated(up.local(), &case);
    if up.local().hydrate_figures().state != HydrateState::Promoted {
        return Err(format!(
            "not promoted with the cut committed: {:?}",
            up.local().hydrate_figures()
        ));
    }
    fx.write(up.local(), FILLED + 1, 0xE2);
    fx.group(up.local(), 8);
    fx.write(up.local(), FILLED + 2, 0xE3);
    fx.died(up);
    let store = fx.start();
    assert!(store.cache_figures().is_none(), "{case}: complete");
    let mut up = fx.driver(store, 8);
    up.run()
        .await
        .map_err(|e| format!("the next upload: {e}"))?;
    fx.assert_uploaded(8, &case).await;
    let now = fx.read_all(up.local());
    assert!(now == fx.now, "{case}{}", differing(&now, &fx.now));
    Ok(())
}

/// Leave the directory of a `cache` volume with every block present as
/// an older daemon's promotion did whatever cut was held: the volume file
/// rewritten as version 1, which says `complete`, and the present map
/// gone.
fn promoted_by_an_older_daemon(disk: &SimDisk) {
    let mut file = disk.open(VOLUME_NAME).expect("the volume file");
    let len = file.len().expect("its length") as usize;
    let mut bytes = vec![0; len];
    file.read_at(0, &mut bytes).expect("read");
    assert_eq!(&bytes[..8], b"SKYZVOL2", "an unbounded cache volume");
    bytes[..8].copy_from_slice(b"SKYZVOL1");
    bytes.truncate(56);
    let sum = crc32c::crc32c(&bytes);
    bytes.extend(sum.to_le_bytes());
    disk.remove(VOLUME_NAME).expect("removed");
    file = disk.create(VOLUME_NAME).expect("created");
    file.write_at(0, &bytes).expect("written");
    disk.remove(PRESENT_NAME).expect("the present map removed");
}

/// Installing this daemon over an older one is a start in the same boot:
/// a volume the older one promoted while it held the cut of group 7 is
/// taken up `complete` with the cut held. That cut can no longer be read
/// right, so the start lets it go, and the next cut, of group 8, holds
/// the whole volume and is committed as it was at its instant, the later
/// writes left out. Head never holds a cut of group 7 but where its
/// commit had landed, and landed right, before the older daemon died.
#[tokio::test]
async fn a_volume_an_older_daemon_promoted_over_a_whole_cut_uploads_the_next_one() {
    for (i, when) in Hydrated::ALL.into_iter().enumerate() {
        if when == Hydrated::Open {
            // No cut is held at the promotion: the store's own test
            // (`inplace/tests/hydrate.rs`) makes this one.
            continue;
        }
        let case = format!("{when:?}");
        let (mut fx, mut up) = held_across(71 + i as u64, when).await;
        fx.write(up.local(), FILLED, 0xE1);
        fx.died(up);
        promoted_by_an_older_daemon(&fx.disk);
        let before = fx.uploaded().await;

        let mut store = fx.start();
        assert!(store.cache_figures().is_none(), "{case}: complete");
        assert!(store.held_cuts().is_empty(), "{case}: the cut is let go");
        let said = store.take_hold_said().expect("a line");
        assert!(said.contains("Cuts [1] are abandoned"), "{case}: {said}");
        assert_eq!(store.cut_figures().abandoned, 1, "{case}");
        let mut up = fx.driver(store, 8);
        up.run().await.expect("nothing to upload");
        assert_eq!(fx.uploaded().await.head, before.head, "{case}: no commit");
        if when == Hydrated::Landed {
            assert!(before.content == fx.at[&7], "{case}: it landed right");
        }

        fx.group(up.local(), 8);
        fx.write(up.local(), FILLED, 0xE2);
        // The state is vouched for now: the next start keeps the cut.
        fx.died(up);
        let store = fx.start();
        assert_eq!(store.held_cuts().len(), 1, "{case}: cut 2 is kept");
        let mut up = fx.driver(store, 8);
        up.run().await.expect("the upload");
        assert_eq!(up.figures().uploaded_whole, 1, "{case}");
        fx.assert_uploaded(8, &case).await;
    }
}
