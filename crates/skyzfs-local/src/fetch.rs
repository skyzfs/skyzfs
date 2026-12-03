//! What a `cache` volume reads its absent blocks through (M3 notes N1;
//! work package M3.1a): the [`Fetch`] trait, under the store, and a
//! fake of it for the tests ([`FakeFetch`]). The fetch from object
//! storage itself is M3.1b's crate.
//!
//! The store never waits for a fetch on its own thread. It asks
//! ([`Fetch::begin`]) and goes on; the fetch calls the store's wake when
//! one has ended, and the store takes what ended ([`Fetch::ended`]) the
//! next time it collects its work. A fetch that cannot reach object
//! storage does not end: it tries again on its own, and the reads that
//! wait for it go on waiting, in a lane of their own (N1). A fetch ends
//! with an error only where trying again cannot help, and then the
//! reads that wait for its blocks fail with that error, not the volume.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use skyzfs_blk::{Buf, BLOCK_USIZE};

/// The store's wake: called when a fetch has ended.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// Blocks of the base, as one fetch brought them.
#[derive(Debug)]
pub struct Fetched {
    /// The first block.
    pub first: u64,
    /// How many blocks were asked for.
    pub count: u64,
    /// Their content, `count` blocks; or why there is none.
    pub data: Result<Buf, io::ErrorKind>,
}

/// The fetch of a `cache` volume's base: see the [module
/// documentation](self).
pub trait Fetch: Send {
    /// Be told the base: the commit the volume's present map names, whose
    /// blocks every fetch brings. At the start, before the first
    /// [`Fetch::begin`]. Told again, it applies to the fetches begun
    /// after it, and one under way ends against the base it began with.
    /// The map is the one authority on it (design D8: the fetch opens the
    /// base at that commit, never at the volume's head or its row), so
    /// the fetch takes it from the store and is not told it apart.
    fn set_base(&mut self, commit: [u8; 32]);

    /// Be told the store's wake, once, before the first
    /// [`Fetch::begin`].
    fn set_wake(&mut self, wake: Wake);

    /// Begin to fetch blocks `first..first + count` of the base. Returns
    /// at once. The store does not ask again for a block of a fetch that
    /// has not ended.
    fn begin(&mut self, first: u64, count: u64);

    /// The fetches that have ended since the last call, in any order.
    fn ended(&mut self) -> Vec<Fetched>;
}

/// The content of a fake base's block `block` into `into`, 4096 bytes.
pub type BaseContent = Arc<dyn Fn(u64, &mut [u8]) + Send + Sync>;

/// A fetch from a base in memory, whose answers the test holds back
/// or lets go ([`FakeControl`]).
pub struct FakeFetch {
    shared: Arc<Mutex<Shared>>,
}

/// How a test drives a [`FakeFetch`].
#[derive(Clone)]
pub struct FakeControl {
    shared: Arc<Mutex<Shared>>,
}

struct Shared {
    base: BaseContent,
    /// The commit [`Fetch::set_base`] named.
    commit: Option<[u8; 32]>,
    wake: Option<Wake>,
    /// While held, fetches begun wait here ("object storage out of
    /// reach").
    held: bool,
    pending: BTreeMap<u64, u64>,
    ended: Vec<Fetched>,
    /// Blocks whose fetch ends with this error.
    failing: BTreeMap<u64, io::ErrorKind>,
    /// Every fetch begun, in order.
    asked: Vec<(u64, u64)>,
    /// Blocks whose fetch brings a block fewer than it was asked for.
    short: BTreeSet<u64>,
    /// How long a fetch takes, on a thread of its own, as a GET to a
    /// distant store does; `None`: it ends in [`Fetch::begin`].
    delay: Option<Duration>,
    /// When each fetch ended, in order.
    ended_at: Vec<Instant>,
    /// Blocks whose fetch answers for a block fewer than it was asked
    /// for, with content of that length: a fetch that breaks its
    /// contract.
    miscount: BTreeSet<u64>,
    /// Blocks a fetch that covers one of waits for, as with
    /// [`FakeControl::hold`], while others end.
    held_blocks: BTreeSet<u64>,
}

impl FakeFetch {
    /// A fetch of the base `base` describes, and its control.
    pub fn new(base: BaseContent) -> (Self, FakeControl) {
        let shared = Arc::new(Mutex::new(Shared {
            base,
            commit: None,
            wake: None,
            held: false,
            pending: BTreeMap::new(),
            ended: Vec::new(),
            failing: BTreeMap::new(),
            asked: Vec::new(),
            short: BTreeSet::new(),
            delay: None,
            ended_at: Vec::new(),
            miscount: BTreeSet::new(),
            held_blocks: BTreeSet::new(),
        }));
        (
            Self {
                shared: shared.clone(),
            },
            FakeControl { shared },
        )
    }
}

fn lock(shared: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Shared {
    /// Whether a fetch of `first..first + count` is held back now.
    fn holds(&self, first: u64, count: u64) -> bool {
        self.held
            || self
                .held_blocks
                .range(first..first + count)
                .next()
                .is_some()
    }

    /// End the fetches held back that are held no longer.
    fn release(&mut self) {
        let pending = std::mem::take(&mut self.pending);
        for (first, count) in pending {
            if self.holds(first, count) {
                self.pending.insert(first, count);
            } else {
                self.end(first, count);
            }
        }
        self.wake();
    }

    fn end(&mut self, first: u64, asked: u64) {
        let miscount = self.miscount.range(first..first + asked).next().is_some();
        let count = asked - u64::from(miscount && asked > 1);
        let failed = self
            .failing
            .range(first..first + count)
            .next()
            .map(|(_, kind)| *kind);
        let data = match failed {
            Some(kind) => Err(kind),
            None => {
                let short = self.short.range(first..first + count).next().is_some();
                let mut buf = Buf::zeroed(count as usize - usize::from(short));
                for (i, block) in buf.chunks_mut(BLOCK_USIZE).enumerate() {
                    (self.base)(first + i as u64, block);
                }
                Ok(buf)
            }
        };
        self.ended.push(Fetched { first, count, data });
        self.ended_at.push(Instant::now());
    }

    fn wake(&self) {
        if let Some(wake) = &self.wake {
            wake();
        }
    }
}

impl Fetch for FakeFetch {
    fn set_base(&mut self, commit: [u8; 32]) {
        lock(&self.shared).commit = Some(commit);
    }

    fn set_wake(&mut self, wake: Wake) {
        lock(&self.shared).wake = Some(wake);
    }

    fn begin(&mut self, first: u64, count: u64) {
        let mut shared = lock(&self.shared);
        shared.asked.push((first, count));
        if let Some(delay) = shared.delay {
            let delayed = self.shared.clone();
            std::thread::spawn(move || {
                std::thread::sleep(delay);
                let mut shared = lock(&delayed);
                if shared.holds(first, count) {
                    shared.pending.insert(first, count);
                } else {
                    shared.end(first, count);
                    shared.wake();
                }
            });
            return;
        }
        if shared.holds(first, count) {
            shared.pending.insert(first, count);
            return;
        }
        shared.end(first, count);
        shared.wake();
    }

    fn ended(&mut self) -> Vec<Fetched> {
        std::mem::take(&mut lock(&self.shared).ended)
    }
}

impl FakeControl {
    /// Hold back the fetches begun from now on, or let them, and those
    /// held, end.
    pub fn hold(&self, held: bool) {
        let mut shared = lock(&self.shared);
        shared.held = held;
        if !held {
            shared.release();
        }
    }

    /// Hold back the fetches that cover block `block`, begun from now
    /// on, while others end; or, with `false`, let them end.
    pub fn hold_block(&self, block: u64, held: bool) {
        let mut shared = lock(&self.shared);
        if held {
            shared.held_blocks.insert(block);
        } else {
            shared.held_blocks.remove(&block);
            shared.release();
        }
    }

    /// Let block `block`'s fetch end with `kind`, or, with `None`, well.
    pub fn fail(&self, block: u64, kind: Option<io::ErrorKind>) {
        let mut shared = lock(&self.shared);
        match kind {
            Some(kind) => shared.failing.insert(block, kind),
            None => shared.failing.remove(&block),
        };
    }

    /// Let a fetch that covers block `block` bring a block fewer than it
    /// was asked for, or, with `false`, all.
    pub fn short(&self, block: u64, short: bool) {
        let mut shared = lock(&self.shared);
        if short {
            shared.short.insert(block);
        } else {
            shared.short.remove(&block);
        }
    }

    /// Let a fetch that covers block `block` answer for a block fewer
    /// than it was asked for, its content of that length, or, with
    /// `false`, for all.
    pub fn miscount(&self, block: u64, miscount: bool) {
        let mut shared = lock(&self.shared);
        if miscount {
            shared.miscount.insert(block);
        } else {
            shared.miscount.remove(&block);
        }
    }

    /// End a fetch that was never begun: an answer for `count` blocks
    /// from `first`, each filled with `byte`, as a fetch that breaks its
    /// contract might give.
    pub fn stray(&self, first: u64, count: u64, byte: u8) {
        let mut shared = lock(&self.shared);
        let mut buf = Buf::zeroed(count as usize);
        buf.fill(byte);
        shared.ended.push(Fetched {
            first,
            count,
            data: Ok(buf),
        });
        shared.wake();
    }

    /// The fetches begun so far, `(first, count)`, in order.
    pub fn asked(&self) -> Vec<(u64, u64)> {
        lock(&self.shared).asked.clone()
    }

    /// Let each fetch begun from now on take `delay` on a thread of its
    /// own before it ends, or, with `None`, end at once.
    pub fn delay(&self, delay: Option<Duration>) {
        lock(&self.shared).delay = delay;
    }

    /// When each fetch ended, in order.
    pub fn ended_at(&self) -> Vec<Instant> {
        lock(&self.shared).ended_at.clone()
    }

    /// The base commit the store named, if it has.
    pub fn base(&self) -> Option<[u8; 32]> {
        lock(&self.shared).commit
    }

    /// The fetches begun and held back.
    pub fn pending(&self) -> usize {
        lock(&self.shared).pending.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern() -> BaseContent {
        Arc::new(|block, into| into.fill(block as u8 ^ 0xa5))
    }

    #[test]
    fn a_fetch_ends_at_once_unless_held() {
        let (mut fetch, control) = FakeFetch::new(pattern());
        let woken = Arc::new(Mutex::new(0));
        let w = woken.clone();
        fetch.set_wake(Arc::new(move || *lock_count(&w) += 1));
        fetch.begin(3, 2);
        let ended = fetch.ended();
        assert_eq!(ended.len(), 1);
        let data = ended[0].data.as_ref().unwrap();
        assert_eq!(data[0], 3 ^ 0xa5);
        assert_eq!(data[BLOCK_USIZE], 4 ^ 0xa5);
        assert_eq!(*lock_count(&woken), 1);
        control.hold(true);
        fetch.begin(10, 1);
        assert!(fetch.ended().is_empty());
        assert_eq!(control.pending(), 1);
        control.fail(10, Some(io::ErrorKind::InvalidData));
        control.hold(false);
        let ended = fetch.ended();
        assert_eq!(
            ended[0].data.as_ref().unwrap_err(),
            &io::ErrorKind::InvalidData
        );
        assert_eq!(*lock_count(&woken), 2);
        assert_eq!(control.asked(), vec![(3, 2), (10, 1)]);
    }

    fn lock_count(m: &Mutex<u32>) -> std::sync::MutexGuard<'_, u32> {
        m.lock().unwrap()
    }
}
