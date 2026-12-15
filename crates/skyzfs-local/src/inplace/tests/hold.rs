//! The test build's read held in the store (`hold.rs`).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::*;
use crate::store::Waker;

/// A store on a volume whose block 3 holds 0x33, with a waker that
/// counts its calls.
fn started_counting() -> (SimDisk, InPlace<SimDisk>, Arc<AtomicU64>) {
    let disk = created(1, 0);
    let woken = Arc::new(AtomicU64::new(0));
    let waker = Waker::new({
        let woken = woken.clone();
        move || {
            woken.fetch_add(1, Ordering::SeqCst);
        }
    });
    let store = opened(&disk, false, IoMode::default())
        .unwrap()
        .start_with(Some(waker), Mutants(0))
        .unwrap();
    (disk, store, woken)
}

fn submit_read(store: &mut InPlace<SimDisk>, id: u64, block: u64) {
    store
        .submit(Request {
            id: RequestId(id),
            op: Op::Read {
                offset: block * BLOCK,
                buf: Buf::filled(1, 0xEE),
            },
        })
        .unwrap();
}

/// Poll until request `id` is handed out or `limit` passes; every
/// other completion is kept in `others`.
fn polled_for(
    store: &mut InPlace<SimDisk>,
    id: u64,
    limit: Duration,
    others: &mut Vec<Completion>,
) -> Option<Completion> {
    let began = Instant::now();
    loop {
        let mut out = Vec::new();
        store.poll(&mut out);
        let mut found = None;
        for done in out {
            if done.id == RequestId(id) {
                found = Some(done);
            } else {
                others.push(done);
            }
        }
        if found.is_some() || began.elapsed() > limit {
            return found;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The read held is counted in flight and not answered for its time,
/// while another read goes on; when its time has passed the queue is
/// woken, and the next poll answers it with the volume's bytes.
#[test]
fn a_held_read_waits_its_time_while_the_others_go_on() {
    const TIME: Duration = Duration::from_millis(300);
    let (_disk, mut store, woken) = started_counting();
    let said = Arc::new(Mutex::new(Vec::new()));
    let told: OnHold = Box::new({
        let said = said.clone();
        move |offset, len| said.lock().unwrap().push((offset, len))
    });
    store.hold_one_read(3 * BLOCK + 10, TIME, Some(told));
    let began = Instant::now();
    submit_read(&mut store, 1, 3);
    assert!(store.holds_a_read());
    assert_eq!(*said.lock().unwrap(), vec![(3 * BLOCK, BLOCK)]);
    assert_eq!(store.in_flight(), 1);
    // Another read goes on.
    assert_eq!(read(&mut store, 2).unwrap(), vec![0u8; BLOCK_USIZE]);
    let mut others = Vec::new();
    let early = polled_for(&mut store, 1, TIME / 3, &mut others);
    assert!(early.is_none(), "answered after {:?}", began.elapsed());
    // The held read's thread wakes the queue at its time: nothing else
    // is under way that would.
    let woken_before = woken.load(Ordering::SeqCst);
    let limit = Instant::now() + Duration::from_secs(5);
    while woken.load(Ordering::SeqCst) == woken_before && Instant::now() < limit {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(woken.load(Ordering::SeqCst) > woken_before, "never woken");
    let done = polled_for(&mut store, 1, Duration::from_secs(5), &mut others)
        .expect("the held read is answered after its time");
    assert!(
        began.elapsed() >= TIME,
        "answered after {:?}",
        began.elapsed()
    );
    assert_eq!(done.result, Ok(()));
    assert_eq!(done.buf.unwrap().to_vec(), vec![0x33u8; BLOCK_USIZE]);
    assert!(!store.holds_a_read());
    assert!(others.is_empty(), "{others:?}");
}

/// Once the volume has failed, the held read is answered at once, with
/// the failure: a failed volume holds no request.
#[test]
fn a_held_read_is_answered_at_once_when_the_volume_fails() {
    let (_disk, mut store, _) = started_counting();
    store.hold_one_read(3 * BLOCK, Duration::from_secs(600), None);
    submit_read(&mut store, 1, 3);
    assert!(store.holds_a_read());
    store.fail_now();
    let done = polled_for(&mut store, 1, Duration::from_secs(5), &mut Vec::new())
        .expect("the held read is answered");
    assert_eq!(done.result, Err(BlkError::Failed));
    assert_eq!(store.in_flight(), 0);
}

/// Only the first read that covers the byte is held: not a write over
/// it, not a read elsewhere, not a second read of it. Each is waited
/// for 5 s at most, so that one held by mistake fails the test.
#[test]
fn only_the_first_read_that_covers_the_byte_is_held() {
    const LIMIT: Duration = Duration::from_secs(5);
    let (_disk, mut store, _) = started_counting();
    store.hold_one_read(3 * BLOCK, Duration::from_secs(600), None);
    let mut others = Vec::new();
    store
        .submit(Request {
            id: RequestId(10),
            op: Op::Write {
                offset: 3 * BLOCK,
                data: Buf::filled(1, 0x44),
            },
        })
        .unwrap();
    let written = polled_for(&mut store, 10, LIMIT, &mut others).expect("the write");
    assert_eq!(written.result, Ok(()));
    assert!(!store.holds_a_read());
    submit_read(&mut store, 11, 4);
    let elsewhere = polled_for(&mut store, 11, LIMIT, &mut others).expect("the read elsewhere");
    assert_eq!(elsewhere.buf.unwrap().to_vec(), vec![0u8; BLOCK_USIZE]);
    assert!(!store.holds_a_read());
    submit_read(&mut store, 1, 3);
    assert!(store.holds_a_read());
    submit_read(&mut store, 12, 3);
    let second = polled_for(&mut store, 12, LIMIT, &mut others).expect("the second read");
    assert_eq!(second.buf.unwrap().to_vec(), vec![0x44u8; BLOCK_USIZE]);
    assert_eq!(store.in_flight(), 1);
    assert!(others.is_empty(), "{others:?}");
}
