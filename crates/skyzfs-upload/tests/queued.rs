//! The store reached through a desk (M2.4c): the store on a thread of its
//! own, as the daemon's queue holds it, answering the uploader's calls
//! between its turns; and a desk closed under the uploader.

mod common;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use skynbd_refs::ObjectRefStore;
use skyzfs_blk::Buf;
use skyzfs_local::inplace::{BaseChange, Cut, CutSlice, InPlace, PRESENT_NAME};
use skyzfs_local::sim::SimDisk;
use skyzfs_upload::lease::Keeper;
use skyzfs_upload::uploader::{State, Uploader};
use skyzfs_upload::{CacheBase, CutsNow, Desk, Local, Queued, Released, Store, Uploadable};

use common::*;

/// The copies file's name in the volume's directory.
const COPIES: &str = "copies.img";

/// The queue's thread: after each wake (a turn), answer the call
/// waiting. It ends when the desk is closed and gives the store back.
fn queue_thread(
    desk: Arc<Desk>,
    mut store: InPlace<SimDisk>,
    woken: std::sync::mpsc::Receiver<()>,
) -> std::thread::JoinHandle<InPlace<SimDisk>> {
    std::thread::spawn(move || loop {
        // A turn comes on a wake or after a while, as the queue's do.
        let _ = woken.recv_timeout(Duration::from_millis(5));
        if desk.closed() {
            return store;
        }
        desk.answer(&mut store);
    })
}

/// The cut of group 7 goes up with every call answered on the store's own
/// thread; once the desk is closed nothing more is asked of the store.
#[tokio::test]
async fn a_cut_goes_up_through_the_desk_answered_on_the_stores_thread() {
    let mut fx = Fixture::new(51).await;
    let mut store = fx.start();
    fx.write(&mut store, 10, 0x10);
    fx.write(&mut store, 70, 0x30);
    fx.group(&mut store, 7);

    let (wake, woken) = std::sync::mpsc::channel();
    let desk = Desk::new(move || {
        let _ = wake.send(());
    });
    let queue = queue_thread(Arc::clone(&desk), store, woken);

    let refs = Arc::new(ObjectRefStore::new(fx.store.clone()));
    let lease = Keeper::new(refs, fx.vol, "node-a", 30_000);
    let mut remote = Some(fx.remote());
    let make = move |_epoch| remote.take().expect("made once");
    let mut up = Uploader::with_slices(Queued::new(Arc::clone(&desk)), lease, make, 16);

    let mut states = Vec::new();
    for _ in 0..200 {
        let wait = up.turn().await;
        let state = up.shown().state;
        states.push(state.clone());
        if state == State::Idle {
            break;
        }
        assert_eq!(wait, Duration::ZERO, "no wait while working: {states:?}");
    }
    assert_eq!(up.shown().state, State::Idle, "{states:?}");
    fx.assert_uploaded(7, "through the desk").await;
    assert_eq!(up.shown().figures.uploaded, 1);
    let answered = desk.answered();
    assert!(answered > 3, "each call went through the desk: {answered}");

    desk.close();
    let store = queue.join().expect("the queue's thread");
    assert!(store.held_cuts().is_empty(), "the cut was let go");

    // The desk closed: the uploader idles, and the store is asked nothing.
    up.turn().await;
    assert_eq!(up.shown().state, State::Idle);
    assert_eq!(desk.answered(), answered);
}

/// The start check (M3.8) through the desk: a `cache` volume started
/// with no cut held has its recorded base read on the store's thread,
/// and its eviction allowed at the uploader's first step, where head is
/// that base.
///
/// Plant: `Queued` that answers no recorded base (the trait's default),
/// so that eviction is never allowed.
#[tokio::test]
async fn the_start_check_goes_through_the_desk() {
    let fx = Fixture::cache(95).await;
    let store = fx.start();
    let base = fx.base.expect("a base");
    assert!(store.held_cuts().is_empty());
    assert_eq!(store.cache_eviction_allowed(), Some(false), "at the start");

    let (wake, woken) = std::sync::mpsc::channel();
    let desk = Desk::new(move || {
        let _ = wake.send(());
    });
    let queue = queue_thread(Arc::clone(&desk), store, woken);
    let mut queued = Queued::new(Arc::clone(&desk));
    let recorded = queued.base_recorded().await.expect("a recorded base");
    assert_eq!((recorded.base, recorded.pending), (base, None));

    let refs = Arc::new(ObjectRefStore::new(fx.store.clone()));
    let lease = Keeper::new(refs, fx.vol, "node-a", 30_000);
    let mut remote = Some(fx.remote());
    let make = move |_epoch| remote.take().expect("made once");
    let mut up = Uploader::with_slices(queued, lease, make, 16);
    for _ in 0..200 {
        up.turn().await;
        if up.shown().figures.eviction.is_some() {
            break;
        }
    }
    assert_eq!(up.shown().figures.eviction, Some(true));
    assert_eq!(up.shown().state, State::Idle);

    desk.close();
    let store = queue.join().expect("the queue's thread");
    assert_eq!(store.cache_eviction_allowed(), Some(true));
    assert_eq!(store.cache_check_pending(), Some(true));
}

/// The queue's thread, counting its turns and timing the longest answer.
fn timed_queue_thread(
    desk: Arc<Desk>,
    mut store: InPlace<SimDisk>,
    woken: std::sync::mpsc::Receiver<()>,
    turns: Arc<AtomicU64>,
    longest: Arc<Mutex<Duration>>,
) -> std::thread::JoinHandle<InPlace<SimDisk>> {
    std::thread::spawn(move || loop {
        let _ = woken.recv_timeout(Duration::from_millis(5));
        if desk.closed() {
            return store;
        }
        let began = Instant::now();
        desk.answer(&mut store);
        let took = began.elapsed();
        let mut longest = longest.lock().expect("the longest");
        *longest = (*longest).max(took);
        drop(longest);
        turns.fetch_add(1, Ordering::SeqCst);
    })
}

/// A sync of the copies through the desk is begun at one turn and
/// answered at a later one: while the disk holds it, the queue's thread
/// goes on turning, no answer waits for it, and nobody waits at the
/// sync's end. Once it ends the cut goes up (F1 of #117's review). The
/// count of cuts is given meanwhile (M2.5-2).
///
/// Mutant: the count given only once the sync's end is answered.
#[tokio::test]
async fn a_sync_of_the_copies_through_the_desk_leaves_the_queue_turning() {
    const HELD: Duration = Duration::from_millis(400);
    let mut fx = Fixture::new(52).await;
    let mut store = fx.start();
    for block in 20..30 {
        fx.write(&mut store, block, block as u8);
    }
    fx.group(&mut store, 7);
    // Overwritten after the cut's instant: the cut reads them from copies.
    for block in 20..30 {
        fx.write(&mut store, block, 0xEE);
    }
    let disk = fx.disk.clone();
    disk.hold_syncs_of(COPIES);
    let synced_before = disk.syncs_of(COPIES);

    let (wake, woken) = std::sync::mpsc::channel();
    let desk = Desk::new(move || {
        let _ = wake.send(());
    });
    let (turns, longest) = (Arc::new(AtomicU64::new(0)), Arc::default());
    let queue = timed_queue_thread(
        Arc::clone(&desk),
        store,
        woken,
        Arc::clone(&turns),
        Arc::clone(&longest),
    );
    let refs = Arc::new(ObjectRefStore::new(fx.store.clone()));
    let lease = Keeper::new(refs, fx.vol, "node-a", 30_000);
    let mut remote = Some(fx.remote());
    let make = move |_epoch| remote.take().expect("made once");
    let mut up = Uploader::with_slices(Queued::new(Arc::clone(&desk)), lease, make, 4);

    let uploading = async {
        for _ in 0..400 {
            up.turn().await;
            if up.shown().figures.uploaded == 1 {
                return;
            }
        }
        panic!("not uploaded: {:?}", up.shown());
    };
    let holding = async {
        while disk.syncs_of(COPIES) == synced_before {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        let at_begin = turns.load(Ordering::SeqCst);
        let count = tokio::time::timeout(HELD / 2, desk.cuts_now()).await;
        assert!(
            matches!(count, Ok(Some(now)) if now.count == 1),
            "the count while the sync is held: {count:?}"
        );
        tokio::time::sleep(HELD).await;
        let during = turns.load(Ordering::SeqCst) - at_begin;
        assert_eq!(disk.held_waiters(), 0, "nobody waits at the held sync");
        disk.release_syncs();
        during
    };
    let ((), during) = tokio::join!(uploading, holding);
    assert!(
        during >= 20,
        "the queue's thread turned {during} times in {HELD:?} of the held sync"
    );
    let longest = *longest.lock().expect("the longest");
    assert!(
        longest < HELD / 4,
        "no answer waited for the sync: the longest took {longest:?}"
    );
    fx.assert_uploaded(7, "copies synced through the desk")
        .await;
    desk.close();
    let store = queue.join().expect("the queue's thread");
    assert!(store.held_cuts().is_empty(), "the cut was let go");
}

/// A sync of the copies that fails, through the desk, is answered as
/// failed at the turn that finds its end: the cut is lost, and nothing
/// of it goes up.
#[tokio::test]
async fn a_failed_sync_of_the_copies_through_the_desk_loses_the_cut() {
    let mut fx = Fixture::new(53).await;
    let mut store = fx.start();
    for block in 20..30 {
        fx.write(&mut store, block, block as u8);
    }
    fx.group(&mut store, 7);
    for block in 20..30 {
        fx.write(&mut store, block, 0xEE);
    }
    fx.disk.fail_sync_of(COPIES);
    let (wake, woken) = std::sync::mpsc::channel();
    let desk = Desk::new(move || {
        let _ = wake.send(());
    });
    let queue = queue_thread(Arc::clone(&desk), store, woken);
    let refs = Arc::new(ObjectRefStore::new(fx.store.clone()));
    let lease = Keeper::new(refs, fx.vol, "node-a", 30_000);
    let mut remote = Some(fx.remote());
    let make = move |_epoch| remote.take().expect("made once");
    let mut up = Uploader::with_slices(Queued::new(Arc::clone(&desk)), lease, make, 4);
    for _ in 0..400 {
        up.turn().await;
        if up.shown().figures.lost == 1 {
            break;
        }
    }
    let figures = up.shown().figures;
    assert_eq!((figures.lost, figures.uploaded), (1, 0), "{figures:?}");
    desk.close();
    let store = queue.join().expect("the queue's thread");
    assert!(store.held_cuts().is_empty(), "the cut was abandoned");
    assert_eq!(fx.uploaded().await.group, None, "nothing of it went up");
}

/// A sync of the copies under way when the desk closes is not answered
/// by the store: the uploader's call ends at the close, as failed, and
/// the queue's thread ends with the sync still held.
#[tokio::test]
async fn a_sync_of_the_copies_under_way_at_the_close_ends_as_failed() {
    let mut fx = Fixture::new(54).await;
    let mut store = fx.start();
    fx.write(&mut store, 20, 0x20);
    fx.group(&mut store, 7);
    let number = store.held_cuts()[0].number;
    let disk = fx.disk.clone();
    disk.hold_syncs_of(COPIES);
    let synced_before = disk.syncs_of(COPIES);
    let (wake, woken) = std::sync::mpsc::channel();
    let desk = Desk::new(move || {
        let _ = wake.send(());
    });
    let queue = queue_thread(Arc::clone(&desk), store, woken);
    let mut up = Queued::new(Arc::clone(&desk));
    let syncing = async { up.sync_copies(number).await };
    let closing = async {
        while disk.syncs_of(COPIES) == synced_before {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        desk.close();
    };
    let (synced, ()) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(syncing, closing)
    })
    .await
    .expect("the call ends at the close");
    let e = synced.expect_err("not synced");
    assert!(e.to_string().contains("no longer served"), "{e}");
    let store = queue.join().expect("the queue's thread ends");
    disk.release_syncs();
    drop(store);
}

/// The base a change through the desk advances to, in the tests below.
const ADVANCED: [u8; 32] = [0xAB; 32];

/// Wait, for at most ten seconds, until the present map's file has
/// begun more than `before` syncs.
async fn present_sync_begun(disk: &SimDisk, before: u64) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while disk.syncs_of(PRESENT_NAME) == before {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    })
    .await
    .expect("the header's sync begins");
}

/// A change of a `cache` volume's base through the desk (M3.1c) is
/// begun at one turn and answered only at the turn that finds the
/// header's sync ended: while the disk holds that sync the reply waits,
/// the queue's thread goes on turning, and no answer waits for the
/// sync. Once it ends, the reply is `Ok` and the store holds the new
/// base with no cut pending (B1 of #207's review: the desk's two-turn
/// answer of the change is the path the daemon runs).
///
/// Plants: the desk answers the change as soon as it is begun; the desk
/// takes the change's end from the copies' sync.
#[tokio::test]
async fn a_change_of_the_base_through_the_desk_is_answered_at_the_end_of_its_sync() {
    const HELD: Duration = Duration::from_millis(400);
    let fx = Fixture::cache(55).await;
    let store = fx.start();
    let disk = fx.disk.clone();
    disk.hold_syncs_of(PRESENT_NAME);
    let before = disk.syncs_of(PRESENT_NAME);
    let (wake, woken) = std::sync::mpsc::channel();
    let desk = Desk::new(move || {
        let _ = wake.send(());
    });
    let (turns, longest) = (Arc::new(AtomicU64::new(0)), Arc::default());
    let queue = timed_queue_thread(
        Arc::clone(&desk),
        store,
        woken,
        Arc::clone(&turns),
        Arc::clone(&longest),
    );
    let mut up = Queued::new(Arc::clone(&desk));
    let call = tokio::spawn(async move { up.change_base(BaseChange::Advance(ADVANCED)).await });
    present_sync_begun(&disk, before).await;
    let at_begin = turns.load(Ordering::SeqCst);
    tokio::time::sleep(HELD).await;
    assert!(
        !call.is_finished(),
        "the change is not answered while its sync is held"
    );
    let during = turns.load(Ordering::SeqCst) - at_begin;
    assert!(
        during >= 20,
        "the queue's thread turned {during} times in {HELD:?} of the held sync"
    );
    assert_eq!(disk.held_waiters(), 0, "nobody waits at the held sync");
    disk.release_syncs();
    let changed = tokio::time::timeout(Duration::from_secs(10), call)
        .await
        .expect("the change is answered once its sync ends")
        .expect("the task");
    changed.expect("the header is durable");
    let longest = *longest.lock().expect("the longest");
    assert!(
        longest < HELD / 4,
        "no answer waited for the sync: the longest took {longest:?}"
    );
    desk.close();
    let store = queue.join().expect("the queue's thread");
    assert_eq!(store.cache_base(), Some(ADVANCED));
    assert_eq!(store.cache_pending(), None);
    assert!(!store.is_failed());
}

/// A change of the base whose header's sync fails, through the desk, is
/// answered as failed at the turn that finds the sync's end, and the
/// volume has failed (B1 of #207's review).
///
/// Plant: the desk takes the change's end from the copies' sync.
#[tokio::test]
async fn a_change_of_the_base_whose_sync_fails_through_the_desk_is_answered_as_failed() {
    let fx = Fixture::cache(56).await;
    let store = fx.start();
    fx.disk.fail_sync_of(PRESENT_NAME);
    let (wake, woken) = std::sync::mpsc::channel();
    let desk = Desk::new(move || {
        let _ = wake.send(());
    });
    let queue = queue_thread(Arc::clone(&desk), store, woken);
    let mut up = Queued::new(Arc::clone(&desk));
    let changed = tokio::time::timeout(
        Duration::from_secs(10),
        up.change_base(BaseChange::Advance(ADVANCED)),
    )
    .await
    .expect("the change is answered at the sync's end");
    changed.expect_err("the header's sync failed");
    desk.close();
    let store = queue.join().expect("the queue's thread");
    assert!(
        store.is_failed(),
        "a failed sync of the header fails the volume"
    );
}

/// A change of the base whose sync is under way when the desk closes is
/// not answered by the store: the uploader's call ends at the close, as
/// failed, and the queue's thread ends with the sync still held (B1 of
/// #207's review).
#[tokio::test]
async fn a_change_of_the_base_under_way_at_the_close_ends_as_failed() {
    let fx = Fixture::cache(57).await;
    let store = fx.start();
    let disk = fx.disk.clone();
    disk.hold_syncs_of(PRESENT_NAME);
    let before = disk.syncs_of(PRESENT_NAME);
    let (wake, woken) = std::sync::mpsc::channel();
    let desk = Desk::new(move || {
        let _ = wake.send(());
    });
    let queue = queue_thread(Arc::clone(&desk), store, woken);
    let mut up = Queued::new(Arc::clone(&desk));
    let changing = async { up.change_base(BaseChange::Advance(ADVANCED)).await };
    let closing = async {
        present_sync_begun(&disk, before).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        desk.close();
    };
    let (changed, ()) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(changing, closing)
    })
    .await
    .expect("the call ends at the close");
    let e = changed.expect_err("not changed");
    assert!(e.to_string().contains("no longer served"), "{e}");
    let store = queue.join().expect("the queue's thread ends");
    disk.release_syncs();
    drop(store);
}

/// A call waiting when the desk closes is dropped and answered as by a
/// store that holds nothing; so is every call after, and none of them
/// wakes the queue's thread. An ask of the count waiting at the close
/// ends at once, with no count, and so does every ask after (N3 of the
/// next look at #127: not after its asker's limit).
#[tokio::test]
async fn a_closed_desk_answers_as_a_store_that_holds_nothing() {
    let (wake, mut woken) = tokio::sync::mpsc::unbounded_channel();
    let desk = Desk::new(move || {
        let _ = wake.send(());
    });
    let mut waiting = Queued::new(Arc::clone(&desk));
    let call = tokio::spawn(async move { waiting.uploadable().await });
    // Each wake within a limit: a call or ask that does not wake the
    // queue's thread fails here, rather than hanging the suite.
    tokio::time::timeout(Duration::from_secs(10), woken.recv())
        .await
        .expect("the call wakes the queue's thread")
        .expect("the call woke the queue's thread");
    assert!(!call.is_finished(), "nobody has answered");
    let asking = Arc::clone(&desk);
    let count = tokio::spawn(async move { asking.cuts_now().await });
    tokio::time::timeout(Duration::from_secs(10), woken.recv())
        .await
        .expect("the ask of the count wakes the queue's thread")
        .expect("the ask of the count woke the queue's thread");
    assert!(!count.is_finished(), "nobody has given the count");
    let reading = Arc::clone(&desk);
    let read = tokio::spawn(async move { reading.read_now(0, 1).await.map(|r| r.is_ok()) });
    tokio::time::timeout(Duration::from_secs(10), woken.recv())
        .await
        .expect("the ask of a read wakes the queue's thread")
        .expect("the ask of a read woke the queue's thread");
    assert!(!read.is_finished(), "nobody has read");

    desk.close();
    let answer = tokio::time::timeout(Duration::from_secs(10), call)
        .await
        .expect("the call waiting ends at the close")
        .expect("the task");
    assert!(answer.is_none(), "{answer:?}");
    let counted = tokio::time::timeout(Duration::from_secs(5), count)
        .await
        .expect("the ask of the count waiting ends at the close")
        .expect("the task");
    assert_eq!(counted, None, "no count: the store is no longer served");
    let read = tokio::time::timeout(Duration::from_secs(5), read)
        .await
        .expect("the read waiting ends at the close")
        .expect("the task");
    assert_eq!(read, None, "no read: the store is no longer served");

    let mut after = Queued::new(Arc::clone(&desk));
    assert!(after.uploadable().await.is_none());
    let (buf, read) = after.read(1, 0, Buf::zeroed(4096)).await;
    assert!(read.is_err(), "a read fails");
    assert_eq!(buf.len(), 0);
    assert!(after.sync_copies(1).await.is_err(), "a sync fails");
    assert_eq!(after.release(1).await, Released::Gone);
    assert!(!after.name_committed(1, 7).await);
    assert!(after.abandon_all().await.is_empty());
    assert!(after.base_recorded().await.is_none(), "no base recorded");
    let count = tokio::time::timeout(Duration::from_secs(5), desk.cuts_now()).await;
    assert_eq!(
        count,
        Ok(None),
        "the count, at once: the store is no longer served"
    );
    assert!(woken.try_recv().is_err(), "no call after the close woke it");
    assert_eq!(desk.answered(), 0);
}

/// A store whose sync of the copies is under way once begun, and whose
/// begin closes the desk: the close comes between the take of the call
/// and the keeping of its reply, which no other way reaches in a test.
struct ClosingAtTheSync(Arc<Desk>);

impl Store for ClosingAtTheSync {
    fn uploadable(&mut self) -> Option<Uploadable> {
        None
    }

    fn read(&mut self, _: u64, _: u64, _: &mut Buf) -> std::io::Result<CutSlice> {
        Err(std::io::Error::other("no cut"))
    }

    fn begin_sync_copies(&mut self, _: u64) -> std::io::Result<()> {
        self.0.close();
        Ok(())
    }

    fn copies_synced(&mut self, _: bool) -> Option<std::io::Result<()>> {
        None
    }

    fn release(&mut self, _: u64) -> Released {
        Released::Gone
    }

    fn name_committed(&mut self, _: u64, _: u64) -> bool {
        false
    }

    fn abandon_all(&mut self) -> Vec<u64> {
        Vec::new()
    }

    fn cuts(&mut self) -> CutsNow {
        CutsNow::default()
    }

    fn read_volume(&mut self, _: u64, _: &mut skyzfs_blk::Buf) -> std::io::Result<bool> {
        Err(std::io::Error::other("this store reads no volume"))
    }

    fn forget_read(&mut self, _: u64, _: u64) {}
}

/// A store whose every read of the volume waits (a `cache` volume's
/// read of absent blocks, whose fetch has not ended), and which records
/// the reads it is told to forget.
#[derive(Default)]
struct Waiting {
    asked: Vec<(u64, u64)>,
    forgotten: Vec<(u64, u64)>,
}

impl Store for Waiting {
    fn uploadable(&mut self) -> Option<Uploadable> {
        None
    }

    fn read(&mut self, _: u64, _: u64, _: &mut Buf) -> std::io::Result<CutSlice> {
        Err(std::io::Error::other("no cut"))
    }

    fn begin_sync_copies(&mut self, _: u64) -> std::io::Result<()> {
        Err(std::io::Error::other("no cut"))
    }

    fn copies_synced(&mut self, _: bool) -> Option<std::io::Result<()>> {
        None
    }

    fn release(&mut self, _: u64) -> Released {
        Released::Gone
    }

    fn name_committed(&mut self, _: u64, _: u64) -> bool {
        false
    }

    fn abandon_all(&mut self) -> Vec<u64> {
        Vec::new()
    }

    fn cuts(&mut self) -> CutsNow {
        CutsNow::default()
    }

    fn read_volume(&mut self, first: u64, buf: &mut skyzfs_blk::Buf) -> std::io::Result<bool> {
        self.asked.push((first, buf.blocks() as u64));
        Ok(false)
    }

    fn forget_read(&mut self, first: u64, count: u64) {
        self.forgotten.push((first, count));
    }
}

/// A read through the desk whose asker stops waiting is dropped, and
/// the store is told to forget it (M3.1c: a `cache` volume keeps the
/// range of a read that waits for a fetch until it is asked again).
/// A range that another read still waits for is not forgotten: the
/// store knows a read by its range alone. A read dropped when the next
/// read is left at the desk is forgotten at the next turn too.
#[tokio::test]
async fn a_read_whose_asker_stopped_waiting_is_forgotten_by_the_store() {
    let desk = Desk::new(|| {});
    let mut store = Waiting::default();
    let ask = |first: u64, blocks: usize| {
        let desk = Arc::clone(&desk);
        tokio::spawn(async move { desk.read_now(first, blocks).await })
    };
    let stop = |read: tokio::task::JoinHandle<_>| async move {
        read.abort();
        let _ = read.await;
    };
    let (one, two) = (ask(9, 3), ask(9, 3));
    while store.asked.len() < 2 {
        tokio::task::yield_now().await;
        desk.answer(&mut store);
    }
    // One of the two stops waiting: the range is still wanted.
    stop(one).await;
    desk.answer(&mut store);
    assert!(store.forgotten.is_empty(), "{:?}", store.forgotten);
    // The other stops too: now it is forgotten, once.
    stop(two).await;
    desk.answer(&mut store);
    assert_eq!(store.forgotten, [(9, 3)]);
    desk.answer(&mut store);
    assert_eq!(store.forgotten, [(9, 3)]);
    // A read that stops waiting before a turn, while another is left at
    // the desk, which drops it then.
    let three = ask(20, 2);
    while !store.asked.contains(&(20, 2)) {
        tokio::task::yield_now().await;
        desk.answer(&mut store);
    }
    stop(three).await;
    let four = ask(40, 1);
    // The test's runtime has one thread: the ask runs at these yields,
    // before the turn.
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    desk.answer(&mut store);
    assert!(
        store.asked.contains(&(40, 1)),
        "the ask came before the turn"
    );
    assert_eq!(store.forgotten, [(9, 3), (20, 2)]);
    stop(four).await;
    desk.answer(&mut store);
    assert_eq!(store.forgotten, [(9, 3), (20, 2), (40, 1)]);
}

/// A desk closed while a sync of the copies begins does not keep the
/// sync's reply for a turn that will never come: the call ends as at a
/// close (Q13 of this pull request's plants).
#[tokio::test]
async fn a_sync_whose_desk_closes_as_it_begins_ends_as_at_a_close() {
    let (wake, mut woken) = tokio::sync::mpsc::unbounded_channel();
    let desk = Desk::new(move || {
        let _ = wake.send(());
    });
    let mut up = Queued::new(Arc::clone(&desk));
    let call = tokio::spawn(async move { up.sync_copies(7).await });
    tokio::time::timeout(Duration::from_secs(10), woken.recv())
        .await
        .expect("the call wakes the queue's thread")
        .expect("the call woke the queue's thread");
    desk.answer(&mut ClosingAtTheSync(Arc::clone(&desk)));
    assert!(desk.closed());
    let synced = tokio::time::timeout(Duration::from_secs(10), call)
        .await
        .expect("the call ends at the close")
        .expect("the task");
    let e = synced.expect_err("not synced");
    assert!(e.to_string().contains("no longer served"), "{e}");
}

/// A queue that turns only when woken and never looks on its own answers
/// every call: a call's wake comes after the call is left (G3 of #117's
/// review). Twenty thousand calls, each waited for at most ten seconds.
#[tokio::test]
async fn a_queue_that_turns_only_when_woken_answers_every_call() {
    let fx = Fixture::new(56).await;
    let mut store = fx.start();
    let (wake, woken) = std::sync::mpsc::channel();
    let last = wake.clone();
    let desk = Desk::new(move || {
        let _ = wake.send(());
    });
    let queue = {
        let desk = Arc::clone(&desk);
        std::thread::spawn(move || {
            while woken.recv().is_ok() && !desk.closed() {
                desk.answer(&mut store);
            }
        })
    };
    let mut local = Queued::new(Arc::clone(&desk));
    for call in 0..20_000 {
        let answered = tokio::time::timeout(Duration::from_secs(10), local.uploadable()).await;
        assert!(matches!(answered, Ok(None)), "call {call} was not answered");
    }
    assert_eq!(desk.answered(), 20_000);
    desk.close();
    let _ = last.send(());
    queue.join().expect("the queue's thread");
}

/// The count of cuts a request on the daemon's channel reads (M2.5-2) is
/// the store's, taken on the store's own thread when the call comes:
/// its cut state, the cuts counted in it, and the newest. Before the
/// first cut the count is 0 and there is no newest. The store's rewind
/// mark comes with it (M2.6a). The count is not a call:
/// [`Desk::answered`] leaves it out. Mutants: a count one short of the
/// store's; a count counted as a call; the mark left out.
#[tokio::test]
async fn the_count_of_cuts_is_read_through_the_desk_on_the_stores_thread() {
    let mut fx = Fixture::new(53).await;
    let mut store = fx.start();
    let state = store.cut_state_id();
    assert!(state.is_some(), "the store holds cuts");
    assert_eq!(
        Store::cuts(&mut store),
        CutsNow {
            state,
            count: 0,
            newest: None,
            rewound: 0,
        },
        "no cut yet"
    );
    fx.write(&mut store, 10, 0x10);
    fx.group(&mut store, 7);
    fx.write(&mut store, 11, 0x11);
    fx.group(&mut store, 8);
    // `zpool import -F` back to group 7: group 8 written anew, whose cut
    // marks the rewind (M2.6a).
    fx.write(&mut store, 12, 0x12);
    fx.group_anew(&mut store, 8);

    let (wake, woken) = std::sync::mpsc::channel();
    let desk = Desk::new(move || {
        let _ = wake.send(());
    });
    let queue = queue_thread(Arc::clone(&desk), store, woken);
    let now = tokio::time::timeout(Duration::from_secs(5), desk.cuts_now())
        .await
        .expect("the queue's thread gives the count at its next turn, with no call waiting");
    assert_eq!(
        now,
        Some(CutsNow {
            state,
            count: 3,
            newest: Some(Cut {
                number: 3,
                group: 8,
                itself: true
            }),
            rewound: 3,
        })
    );
    assert_eq!(
        desk.answered(),
        0,
        "a count is not a call (N4 of the next look at #127)"
    );
    desk.close();
    let _ = queue.join();
}

/// A read of the volume through the desk (the channel's `read`, M3.3)
/// is made on the store's thread at its next turn, with no call of the
/// uploader waiting, and sees what was written; it is not a call. A
/// range past the volume's end is the store's refusal, given as the
/// answer. Once the desk is closed a read is answered with nothing, at
/// once.
#[tokio::test]
async fn the_volume_is_read_through_the_desk_on_the_stores_thread() {
    let mut fx = Fixture::new(59).await;
    let mut store = fx.start();
    fx.write(&mut store, 10, 0x10);
    fx.write(&mut store, 255, 0xFF);

    let (wake, woken) = std::sync::mpsc::channel();
    let desk = Desk::new(move || {
        let _ = wake.send(());
    });
    let queue = queue_thread(Arc::clone(&desk), store, woken);
    let read = tokio::time::timeout(Duration::from_secs(5), desk.read_now(9, 3))
        .await
        .expect("the queue's thread reads at its next turn, with no call waiting")
        .expect("the desk is open")
        .expect("blocks 9 to 11 lie in the volume");
    let block = 4096;
    let mut want = vec![0u8; 3 * block];
    want[block..2 * block].fill(0x10);
    assert!(read.to_vec() == want, "blocks 9 to 11 read otherwise");
    let last = tokio::time::timeout(Duration::from_secs(5), desk.read_now(255, 1))
        .await
        .expect("read at the next turn")
        .expect("the desk is open")
        .expect("block 255 is the volume's last");
    assert!(last.to_vec() == vec![0xFF; block], "the last block");
    let past = tokio::time::timeout(Duration::from_secs(5), desk.read_now(255, 2))
        .await
        .expect("read at the next turn")
        .expect("the desk is open");
    assert_eq!(
        past.map(|_| ()).map_err(|e| e.kind()),
        Err(std::io::ErrorKind::InvalidInput),
        "a range past the end is refused"
    );
    assert_eq!(desk.answered(), 0, "a read is not a call");
    desk.close();
    let _ = queue.join();
    let after = tokio::time::timeout(Duration::from_secs(5), desk.read_now(0, 1)).await;
    assert!(
        matches!(after, Ok(None)),
        "nothing, at once: the store is no longer served"
    );
}

/// A read of the volume through the desk never sees a write in part
/// (M3.3): while a write on the disk overlaps it, it stays at the desk
/// turn after turn, and it is made at the turn after the write's
/// completion is taken back, with the write in it whole. The queue's
/// thread here takes completions and then answers the desk, as the
/// daemon's does.
#[tokio::test]
async fn a_read_through_the_desk_waits_for_an_overlapping_write_on_the_disk() {
    use skyzfs_blk::{BlockTarget, Op, Request, RequestId};

    let fx = Fixture::new(61).await;
    let mut store = fx.start();
    fx.disk.hold_direct_io(1);
    store
        .submit(Request {
            id: RequestId(1_000_000),
            op: Op::Write {
                offset: 10 * 4096,
                data: Buf::filled(1, 0x5A),
            },
        })
        .expect("the write is taken");
    let began = Instant::now();
    while fx.disk.held_waiters() == 0 {
        assert!(
            began.elapsed() < Duration::from_secs(60),
            "the write is held"
        );
        std::thread::yield_now();
    }

    let (wake, woken) = std::sync::mpsc::channel();
    let desk = Desk::new(move || {
        let _ = wake.send(());
    });
    let turns = Arc::new(AtomicU64::new(0));
    let queue = std::thread::spawn({
        let desk = Arc::clone(&desk);
        let turns = Arc::clone(&turns);
        move || {
            let mut done = Vec::new();
            loop {
                let _ = woken.recv_timeout(Duration::from_millis(5));
                if desk.closed() {
                    return (store, done);
                }
                store.poll(&mut done);
                desk.answer(&mut store);
                turns.fetch_add(1, Ordering::SeqCst);
            }
        }
    });
    let reading = Arc::clone(&desk);
    let read = tokio::spawn(async move { reading.read_now(9, 3).await });
    let waited = turns.load(Ordering::SeqCst);
    while turns.load(Ordering::SeqCst) < waited + 20 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let early = read.is_finished();
    fx.disk.release_direct_io();
    let read = tokio::time::timeout(Duration::from_secs(10), read)
        .await
        .expect("the read is made once the write is taken back")
        .expect("the task");
    desk.close();
    let (_store, done) = queue.join().expect("the queue's thread");
    assert!(!early, "the read was made while the write was on the disk");
    assert!(done.iter().all(|c| c.result.is_ok()) && done.len() == 1);
    let read = read.expect("the desk is open").expect("blocks 9 to 11");
    let block = 4096;
    let mut want = vec![0u8; 3 * block];
    want[block..2 * block].fill(0x5A);
    assert!(read.to_vec() == want, "the write is in the read whole");
}

/// The count of cuts is given while the uploader's step waits on object
/// storage: a PUT that stalls holds the uploader up, but not `cuts`,
/// which the desk answers at the queue's next turn (F1 and F4 of the
/// review of #127; its scenario stalled each PUT of the step).
///
/// Mutant: the count given only with one of the uploader's calls, which
/// waits for the uploader's step.
#[tokio::test]
async fn the_count_is_given_while_a_put_of_the_uploader_stalls() {
    let mut fx = Fixture::new(57).await;
    let mut store = fx.start();
    let state = store.cut_state_id();
    fx.write(&mut store, 10, 0x10);
    fx.group(&mut store, 7);
    fx.store.inner().stall(true);
    fx.store.inner().record(true);
    let (wake, woken) = std::sync::mpsc::channel();
    let desk = Desk::new(move || {
        let _ = wake.send(());
    });
    let queue = queue_thread(Arc::clone(&desk), store, woken);
    let refs = Arc::new(ObjectRefStore::new(fx.store.clone()));
    let lease = Keeper::new(refs, fx.vol, "node-a", 30_000);
    let mut remote = Some(fx.remote());
    let make = move |_epoch| remote.take().expect("made once");
    let mut up = Uploader::with_slices(Queued::new(Arc::clone(&desk)), lease, make, 4);
    let uploading = async {
        for _ in 0..1000 {
            up.turn().await;
        }
    };
    let asking = async {
        while !fx.store.inner().log().iter().any(|op| op == "put seg") {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        let asked = Instant::now();
        let now = tokio::time::timeout(Duration::from_secs(5), desk.cuts_now()).await;
        (asked.elapsed(), now)
    };
    let (took, now) = tokio::select! {
        biased;
        got = asking => got,
        () = uploading => panic!("the uploader's step went on: {:?}", up.shown()),
    };
    assert_eq!(
        now,
        Ok(Some(CutsNow {
            state,
            count: 1,
            newest: Some(Cut {
                number: 1,
                group: 7,
                itself: true
            }),
            rewound: 0,
        })),
        "answered while the PUT stalls"
    );
    assert!(took < Duration::from_secs(1), "the count took {took:?}");
    assert_eq!(up.shown().figures.uploaded, 0, "nothing went up");
    fx.store.inner().stall(false);
    desk.close();
    let _ = queue.join();
}

/// Ask `call` through `desk`, and answer it from `store` on the test's
/// own thread, a turn at each yield, until the caller has its answer
/// (at most ten seconds).
async fn asked<T>(
    desk: &Desk,
    store: &mut impl Store,
    call: impl std::future::Future<Output = T>,
) -> T {
    let mut call = std::pin::pin!(call);
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            tokio::select! {
                biased;
                answer = &mut call => return answer,
                () = tokio::task::yield_now() => {
                    desk.answer(store);
                }
            }
        }
    })
    .await
    .expect("the call is answered")
}

/// What a [`Recording`] store was asked, with what.
#[derive(Debug, PartialEq, Eq)]
enum Heard {
    Uploadable,
    Read {
        number: u64,
        from: u64,
        blocks: usize,
    },
    BeginSyncCopies(u64),
    CopiesSynced(bool),
    Release(u64),
    NameCommitted {
        number: u64,
        group: u64,
    },
    AbandonAll,
    RewindDrops,
    BeginChangeBase(BaseChange),
    BaseChanged(bool),
    BaseRecorded,
    AllowEviction(bool),
    CheckPending(bool),
    Cuts,
    ReadVolume,
    ForgetRead,
}

/// The cut a [`Recording`] store offers.
const OFFERED: Uploadable = Uploadable {
    state: [0x5A; 16],
    number: 6,
    group: 9,
    whole: true,
    itself: true,
    base: None,
    cache: None,
    rewound: 4,
    rewind_drops: 2,
};

/// The base a [`Recording`] store records.
const RECORDED: CacheBase = CacheBase {
    base: ADVANCED,
    pending: None,
    rebased: None,
};

/// A store that records each call it is asked, with what, and answers
/// each with what a closed desk would not: so that a call the desk
/// drops, or takes to another of the store's methods, or with another
/// word, shows.
#[derive(Default)]
struct Recording {
    heard: Vec<Heard>,
}

impl Recording {
    /// What it heard since the last look.
    fn heard(&mut self) -> Vec<Heard> {
        std::mem::take(&mut self.heard)
    }
}

impl Store for Recording {
    fn uploadable(&mut self) -> Option<Uploadable> {
        self.heard.push(Heard::Uploadable);
        Some(OFFERED)
    }

    fn read(&mut self, number: u64, from: u64, buf: &mut Buf) -> std::io::Result<CutSlice> {
        let blocks = buf.blocks();
        self.heard.push(Heard::Read {
            number,
            from,
            blocks,
        });
        Ok(CutSlice {
            blocks: vec![number, from, blocks as u64],
            zeroes: Vec::new(),
            next: Some(from + 1),
            copied: true,
            discards: vec![(from + 1, 2)],
            discard_saved: 1,
        })
    }

    fn begin_sync_copies(&mut self, number: u64) -> std::io::Result<()> {
        self.heard.push(Heard::BeginSyncCopies(number));
        Ok(())
    }

    fn copies_synced(&mut self, wait: bool) -> Option<std::io::Result<()>> {
        self.heard.push(Heard::CopiesSynced(wait));
        Some(Ok(()))
    }

    fn release(&mut self, number: u64) -> Released {
        self.heard.push(Heard::Release(number));
        Released::Kept
    }

    fn name_committed(&mut self, number: u64, group: u64) -> bool {
        self.heard.push(Heard::NameCommitted { number, group });
        true
    }

    fn abandon_all(&mut self) -> Vec<u64> {
        self.heard.push(Heard::AbandonAll);
        vec![3, 4]
    }

    fn cuts(&mut self) -> CutsNow {
        self.heard.push(Heard::Cuts);
        CutsNow::default()
    }

    fn read_volume(&mut self, _: u64, _: &mut Buf) -> std::io::Result<bool> {
        self.heard.push(Heard::ReadVolume);
        Err(std::io::Error::other("this store reads no volume"))
    }

    fn forget_read(&mut self, _: u64, _: u64) {
        self.heard.push(Heard::ForgetRead);
    }

    fn begin_change_base(&mut self, change: BaseChange) -> std::io::Result<()> {
        self.heard.push(Heard::BeginChangeBase(change));
        Ok(())
    }

    fn base_changed(&mut self, wait: bool) -> Option<std::io::Result<()>> {
        self.heard.push(Heard::BaseChanged(wait));
        Some(Ok(()))
    }

    fn rewind_drops(&mut self) -> u64 {
        self.heard.push(Heard::RewindDrops);
        5
    }

    fn base_recorded(&mut self) -> Option<CacheBase> {
        self.heard.push(Heard::BaseRecorded);
        Some(RECORDED)
    }

    fn allow_eviction(&mut self, allowed: bool) {
        self.heard.push(Heard::AllowEviction(allowed));
    }

    fn check_pending(&mut self, pending: bool) {
        self.heard.push(Heard::CheckPending(pending));
    }
}

/// Each of the uploader's calls through the desk reaches the store's
/// method for it, once, with the caller's words, and the store's answer
/// is what the caller gets back (the daemon's path, `Desk::answer` and
/// `answer_from`). The driver's word that a check is to come and the
/// eviction allowed are asked both ways, since each is a flag the store
/// keeps: a call dropped leaves the store at its default, and no
/// uploader's course through the desk shows that (non-blocking 1 of
/// #257's re-review).
///
/// Mutants: `answer_from`'s `CheckPending` or `AllowEviction` arm
/// drops the call, or takes it to the other's method, or with the other
/// word; `answer_from`'s `BaseRecorded` arm answers `None` without asking
/// the store, or `Queued::base_recorded` is the trait's default (M3.8,
/// the start check); any other call dropped, or taken to another method.
#[tokio::test]
async fn every_call_through_the_desk_reaches_its_method_of_the_store() {
    let desk = Desk::new(|| {});
    let mut store = Recording::default();
    let mut up = Queued::new(Arc::clone(&desk));

    assert_eq!(
        asked(&desk, &mut store, up.uploadable()).await,
        Some(OFFERED)
    );
    assert_eq!(store.heard(), [Heard::Uploadable]);

    let (buf, read) = asked(&desk, &mut store, up.read(6, 11, Buf::zeroed(3))).await;
    assert_eq!(buf.blocks(), 3, "the buffer comes back");
    assert_eq!(
        read.expect("read"),
        CutSlice {
            blocks: vec![6, 11, 3],
            zeroes: Vec::new(),
            next: Some(12),
            copied: true,
            discards: vec![(12, 2)],
            discard_saved: 1,
        }
    );
    assert_eq!(
        store.heard(),
        [Heard::Read {
            number: 6,
            from: 11,
            blocks: 3
        }]
    );

    asked(&desk, &mut store, up.sync_copies(6))
        .await
        .expect("synced");
    assert_eq!(
        store.heard(),
        [Heard::BeginSyncCopies(6), Heard::CopiesSynced(false)]
    );

    assert_eq!(
        asked(&desk, &mut store, up.release(6)).await,
        Released::Kept
    );
    assert_eq!(store.heard(), [Heard::Release(6)]);

    assert!(asked(&desk, &mut store, up.name_committed(6, 9)).await);
    assert_eq!(
        store.heard(),
        [Heard::NameCommitted {
            number: 6,
            group: 9
        }]
    );

    assert_eq!(asked(&desk, &mut store, up.abandon_all()).await, [3, 4]);
    assert_eq!(store.heard(), [Heard::AbandonAll]);

    assert_eq!(asked(&desk, &mut store, up.rewind_drops()).await, 5);
    assert_eq!(store.heard(), [Heard::RewindDrops]);

    let change = BaseChange::Advance(ADVANCED);
    asked(&desk, &mut store, up.change_base(change))
        .await
        .expect("changed");
    assert_eq!(
        store.heard(),
        [Heard::BeginChangeBase(change), Heard::BaseChanged(false)]
    );

    assert_eq!(
        asked(&desk, &mut store, up.base_recorded()).await,
        Some(RECORDED)
    );
    assert_eq!(store.heard(), [Heard::BaseRecorded]);

    for word in [true, false] {
        asked(&desk, &mut store, up.allow_eviction(word)).await;
        assert_eq!(
            store.heard(),
            [Heard::AllowEviction(word)],
            "allowed {word}"
        );
        asked(&desk, &mut store, up.check_pending(word)).await;
        assert_eq!(store.heard(), [Heard::CheckPending(word)], "pending {word}");
    }
    assert_eq!(desk.answered(), 13, "each call answered once");
}

/// The driver's word that a check is to come, and the eviction allowed,
/// reach a `cache` volume's store through the desk (M3.8, step 5): each
/// flag is the caller's last word, and neither call moves the other's
/// flag. A store at its start holds both false, so each is asked true
/// first (non-blocking 1 of #257's re-review: with the call dropped the
/// store stays at false, and a write goes past the bound wherever
/// eviction is not allowed).
///
/// Mutants: `answer_from`'s `CheckPending` or `AllowEviction` arm
/// drops the call, or takes it to the other's method, or with the other
/// word; `InPlace`'s `Store::check_pending` or `Store::allow_eviction`
/// does nothing.
#[tokio::test]
async fn the_drivers_word_and_the_eviction_reach_a_cache_store_through_the_desk() {
    let fx = Fixture::cache(58).await;
    let mut store = fx.start();
    let desk = Desk::new(|| {});
    let mut up = Queued::new(Arc::clone(&desk));
    let flags =
        |store: &InPlace<SimDisk>| (store.cache_check_pending(), store.cache_eviction_allowed());
    assert_eq!(flags(&store), (Some(false), Some(false)), "at the start");

    asked(&desk, &mut store, up.check_pending(true)).await;
    assert_eq!(flags(&store), (Some(true), Some(false)), "a check to come");
    asked(&desk, &mut store, up.allow_eviction(true)).await;
    assert_eq!(flags(&store), (Some(true), Some(true)), "eviction allowed");
    asked(&desk, &mut store, up.check_pending(false)).await;
    assert_eq!(flags(&store), (Some(false), Some(true)), "no check to come");
    asked(&desk, &mut store, up.allow_eviction(false)).await;
    assert_eq!(
        flags(&store),
        (Some(false), Some(false)),
        "eviction stopped"
    );
    assert_eq!(desk.answered(), 4);
}

/// `answer_from` asked at once for a sync (of the copies, or of a base
/// change) begins it and waits for its end, from the store's methods for
/// it: the desk takes these two in two turns instead, so no course
/// through the desk reaches these arms.
///
/// Mutants: either arm takes the other's methods, or does not wait.
#[test]
fn a_sync_answered_at_once_begins_it_and_waits_for_its_end() {
    let mut store = Recording::default();
    let synced =
        skyzfs_upload::queued::answer_from(&mut store, skyzfs_upload::queued::Call::SyncCopies(6));
    assert!(
        matches!(synced, skyzfs_upload::queued::Answer::SyncCopies(Ok(()))),
        "{synced:?}"
    );
    assert_eq!(
        store.heard(),
        [Heard::BeginSyncCopies(6), Heard::CopiesSynced(true)]
    );
    let change = BaseChange::Advance(ADVANCED);
    let changed = skyzfs_upload::queued::answer_from(
        &mut store,
        skyzfs_upload::queued::Call::ChangeBase(change),
    );
    assert!(
        matches!(changed, skyzfs_upload::queued::Answer::ChangeBase(Ok(()))),
        "{changed:?}"
    );
    assert_eq!(
        store.heard(),
        [Heard::BeginChangeBase(change), Heard::BaseChanged(true)]
    );
}
