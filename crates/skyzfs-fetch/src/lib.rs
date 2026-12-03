//! The fetch of a `cache` volume's absent blocks from object storage
//! (design §5.1, the `cache` policy; work package M3.1b): a
//! [`Fetcher`] is the [`Fetch`] the store reads its base through.
//!
//! **What it reads.** The base is the commit the volume's present map
//! names, which the store hands over at the start
//! ([`Fetch::set_base`]). The fetcher opens the volume at that commit
//! and never at its head or its row (design D8): a block it brings is
//! the block of that commit, whatever has been committed since.
//!
//! **How it reads.** Through [`Engine::read`] alone: the engine resolves
//! the commit, its shard index and the tree nodes to the segments that
//! hold the blocks, and reads ranges of those. Every commit and node it
//! reads is checked against its name (design D8: the read path checks
//! commit and node hashes), and nothing reads a segment by another
//! path, so that the frame layer of an encrypted volume will sit under
//! every read of one (D8's encryption package).
//!
//! **When it ends.** A fetch that cannot reach object storage does not
//! end: it tries again, waiting longer each time up to a bound
//! ([`FetchConfig::first_wait`], [`FetchConfig::last_wait`]), and the
//! reads that wait for it go on waiting (M3 notes N1). The open of the
//! base is tried again the same way. A fetch ends with an error only
//! where trying again cannot help. A try that storage has not answered
//! within [`FetchConfig::try_limit`] is given up and counted as one
//! that could not reach it, so that a GET that hangs holds neither its
//! fetch nor a place under the cap for ever (finding 5 of #203's
//! review). It ends with an error only
//! where trying again cannot help: an object that is not there
//! ([`io::ErrorKind::NotFound`]), one whose bytes are not the ones its
//! name says or do not decode, or content of a length other than the
//! one asked for ([`io::ErrorKind::InvalidData`]), and a range outside
//! the base's size ([`io::ErrorKind::InvalidInput`]). Which errors of
//! the store are "out of reach" is the conservative reading of N1: a
//! backend error (a refused connection, a timeout, a 5xx) is tried
//! again, and every answer that names what is wrong is final.
//!
//! **How many at once.** The fetches run on a runtime of the fetcher's
//! own, each as a task. Their data GETs share the engine's cap
//! ([`EngineConfig::max_read_gets`], [`READ_GETS`] by default); a
//! fetch that waits to try again holds none of it.

use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use skynbd_engine::{Engine, EngineConfig, EngineError};
use skynbd_refs::{RefError, RefStore};
use skynbd_store::{ObjectStore, StoreError};
use skynbd_types::{CommitHash, VolumeId};
use skyzfs_blk::{Buf, BLOCK_SIZE};
use skyzfs_local::fetch::{Fetch, Fetched, Wake};
use skyzfs_upload::backoff::Backoff;
use tokio::sync::OnceCell;

#[cfg(test)]
mod tests;

/// The data GETs the fetches keep in flight together, by default.
pub const READ_GETS: usize = 16;

/// The first wait before a fetch tries again, by default.
pub const FIRST_WAIT: Duration = Duration::from_millis(100);

/// The longest wait before a fetch tries again, by default.
pub const LAST_WAIT: Duration = Duration::from_secs(10);

/// How long one try, a read or the open of the base, may take before it
/// is given up and tried again, by default. A GET of the largest
/// read-ahead (1 MiB) takes well under a second from a store in reach;
/// thirty is the conservative reading of "out of reach", which the
/// design leaves open.
pub const TRY_LIMIT: Duration = Duration::from_secs(30);

/// How a [`Fetcher`] reads.
#[derive(Debug, Clone)]
pub struct FetchConfig {
    /// The engine's configuration. Its `max_read_gets` caps the data
    /// GETs of all fetches together; the shard size is the volume's,
    /// whatever this says.
    pub engine: EngineConfig,
    /// The first wait before a fetch, or the open, tries again.
    pub first_wait: Duration,
    /// The longest such wait; the waits double up to it.
    pub last_wait: Duration,
    /// How long one try may take before it is given up and tried
    /// again.
    pub try_limit: Duration,
    /// Worker threads of the fetcher's runtime.
    pub threads: usize,
}

impl Default for FetchConfig {
    fn default() -> Self {
        Self {
            engine: EngineConfig {
                max_read_gets: READ_GETS,
                ..EngineConfig::default()
            },
            first_wait: FIRST_WAIT,
            last_wait: LAST_WAIT,
            try_limit: TRY_LIMIT,
            threads: 2,
        }
    }
}

/// What the fetches have done, for the daemon's status.
#[derive(Debug, Default)]
pub struct FetchCounters {
    begun: AtomicU64,
    ended: AtomicU64,
    failed: AtomicU64,
    tries_failed: AtomicU64,
    blocks: AtomicU64,
}

/// A reading of [`FetchCounters`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FetchFigures {
    /// Fetches begun.
    pub begun: u64,
    /// Fetches ended, well or not.
    pub ended: u64,
    /// Of those, the ones ended with an error.
    pub failed: u64,
    /// Tries, of a read or of the open, that storage did not answer and
    /// that were tried again.
    pub tries_failed: u64,
    /// Blocks brought.
    pub blocks: u64,
}

impl FetchCounters {
    /// The figures now.
    pub fn now(&self) -> FetchFigures {
        FetchFigures {
            begun: self.begun.load(Ordering::Relaxed),
            ended: self.ended.load(Ordering::Relaxed),
            failed: self.failed.load(Ordering::Relaxed),
            tries_failed: self.tries_failed.load(Ordering::Relaxed),
            blocks: self.blocks.load(Ordering::Relaxed),
        }
    }
}

type Base = Engine<Arc<dyn ObjectStore>, Arc<dyn RefStore>>;

/// What every fetch shares.
struct Shared {
    store: Arc<dyn ObjectStore>,
    refs: Arc<dyn RefStore>,
    volume: VolumeId,
    config: FetchConfig,
    /// The commit [`Fetch::set_base`] named.
    commit: Mutex<Option<CommitHash>>,
    /// The base, opened at the first fetch; or why it cannot be.
    base: OnceCell<Result<Arc<Base>, io::ErrorKind>>,
    wake: Mutex<Option<Wake>>,
    ended: Mutex<Vec<Fetched>>,
    counters: Arc<FetchCounters>,
}

/// The fetch of a `cache` volume from object storage: see the [crate
/// documentation](crate).
pub struct Fetcher {
    shared: Arc<Shared>,
    /// `None` only once dropped.
    runtime: Option<tokio::runtime::Runtime>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Fetcher {
    /// A fetcher of `volume`'s blocks in `store`; `refs` is the volume's
    /// ref store, which a read does not touch. Fails only where the
    /// runtime cannot be made.
    pub fn new(
        store: Arc<dyn ObjectStore>,
        refs: Arc<dyn RefStore>,
        volume: VolumeId,
        config: FetchConfig,
    ) -> io::Result<Self> {
        let runtime = Self::runtime(&config)?;
        Ok(Self::on(runtime, store, refs, volume, config))
    }

    /// A fetcher whose store and ref store `connect` makes, in the
    /// fetcher's own runtime: what the clients spawn as they are made
    /// runs where their reads will run, and not on a runtime that may
    /// be gone by then. `connect` must ask nothing of
    /// object storage: nothing limits its time.
    pub fn connect<F>(connect: F, volume: VolumeId, config: FetchConfig) -> io::Result<Self>
    where
        F: std::future::Future<Output = (Arc<dyn ObjectStore>, Arc<dyn RefStore>)>,
    {
        let runtime = Self::runtime(&config)?;
        let (store, refs) = runtime.block_on(connect);
        Ok(Self::on(runtime, store, refs, volume, config))
    }

    fn runtime(config: &FetchConfig) -> io::Result<tokio::runtime::Runtime> {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(config.threads.max(1))
            .thread_name("skyzfs-fetch")
            .enable_all()
            .build()
    }

    fn on(
        runtime: tokio::runtime::Runtime,
        store: Arc<dyn ObjectStore>,
        refs: Arc<dyn RefStore>,
        volume: VolumeId,
        config: FetchConfig,
    ) -> Self {
        Self {
            shared: Arc::new(Shared {
                store,
                refs,
                volume,
                config,
                commit: Mutex::new(None),
                base: OnceCell::new(),
                wake: Mutex::new(None),
                ended: Mutex::new(Vec::new()),
                counters: Arc::new(FetchCounters::default()),
            }),
            runtime: Some(runtime),
        }
    }

    /// The counters, to read while the store owns the fetcher.
    pub fn counters(&self) -> Arc<FetchCounters> {
        self.shared.counters.clone()
    }
}

impl Drop for Fetcher {
    /// The fetches under way are dropped where they wait; nothing waits
    /// for them.
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

/// `None` where storage did not answer and trying again may help;
/// otherwise the error the fetch ends with.
fn final_kind(error: &EngineError) -> Option<io::ErrorKind> {
    Some(match error {
        EngineError::Store(StoreError::Backend(_)) => return None,
        EngineError::Refs(RefError::Backend(_)) => return None,
        EngineError::Store(StoreError::NotFound(_)) => io::ErrorKind::NotFound,
        EngineError::Store(StoreError::BadRange { .. })
        | EngineError::Format(_)
        | EngineError::Corrupt(_) => io::ErrorKind::InvalidData,
        EngineError::InvalidIo(_) => io::ErrorKind::InvalidInput,
        _ => io::ErrorKind::Other,
    })
}

impl Shared {
    /// The base, opened once; an open that storage does not answer is tried
    /// again until it does.
    async fn base(&self) -> Result<Arc<Base>, io::ErrorKind> {
        self.base
            .get_or_init(|| async {
                let Some(commit) = *lock(&self.commit) else {
                    // The store names the base before its first fetch;
                    // a fetcher not told one has nothing to read.
                    return Err(io::ErrorKind::InvalidInput);
                };
                self.tried(|| {
                    Engine::open_at_commit(
                        self.store.clone(),
                        self.refs.clone(),
                        self.volume,
                        commit,
                        EngineConfig {
                            // Every shard of the base is walked, so that
                            // each node's hash is checked, whatever the
                            // config says (`EngineConfig::use_emap`).
                            use_emap: false,
                            ..self.config.engine.clone()
                        },
                    )
                })
                .await
                .map(Arc::new)
            })
            .await
            .clone()
    }

    /// Blocks `first..first + count` of the base.
    async fn fetch(&self, first: u64, count: u64) -> Result<Buf, io::ErrorKind> {
        let base = self.base().await?;
        let (Some(offset), Some(len)) =
            (first.checked_mul(BLOCK_SIZE), count.checked_mul(BLOCK_SIZE))
        else {
            return Err(io::ErrorKind::InvalidInput);
        };
        let bytes = self.tried(|| base.read(offset, len)).await?;
        if bytes.len() as u64 != len {
            return Err(io::ErrorKind::InvalidData);
        }
        Buf::from_blocks(&bytes).ok_or(io::ErrorKind::InvalidData)
    }

    /// `attempt`, made until it succeeds or ends with an answer that
    /// trying again cannot change: a try that did not reach storage, or
    /// that took longer than [`FetchConfig::try_limit`], is made again
    /// after a wait that doubles up to [`FetchConfig::last_wait`].
    async fn tried<T, F, Fut>(&self, mut attempt: F) -> Result<T, io::ErrorKind>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Result<T, EngineError>>,
    {
        let mut backoff = Backoff::between(self.config.first_wait, self.config.last_wait);
        loop {
            match tokio::time::timeout(self.config.try_limit, attempt()).await {
                Ok(Ok(value)) => return Ok(value),
                Ok(Err(e)) => {
                    if let Some(kind) = final_kind(&e) {
                        return Err(kind);
                    }
                }
                // Given up: as a try that did not reach storage.
                Err(_) => {}
            }
            self.counters.tries_failed.fetch_add(1, Ordering::Relaxed);
            tokio::time::sleep(backoff.failed()).await;
        }
    }

    fn end(&self, first: u64, count: u64, data: Result<Buf, io::ErrorKind>) {
        let c = &self.counters;
        match &data {
            Ok(_) => c.blocks.fetch_add(count, Ordering::Relaxed),
            Err(_) => c.failed.fetch_add(1, Ordering::Relaxed),
        };
        c.ended.fetch_add(1, Ordering::Relaxed);
        lock(&self.ended).push(Fetched { first, count, data });
        let wake = lock(&self.wake).clone();
        if let Some(wake) = wake {
            wake();
        }
    }
}

impl Fetch for Fetcher {
    fn set_base(&mut self, commit: [u8; 32]) {
        *lock(&self.shared.commit) = Some(commit);
    }

    fn set_wake(&mut self, wake: Wake) {
        *lock(&self.shared.wake) = Some(wake);
    }

    fn begin(&mut self, first: u64, count: u64) {
        let Some(runtime) = &self.runtime else {
            return;
        };
        self.shared.counters.begun.fetch_add(1, Ordering::Relaxed);
        let shared = self.shared.clone();
        runtime.spawn(async move {
            let data = shared.fetch(first, count).await;
            shared.end(first, count, data);
        });
    }

    fn ended(&mut self) -> Vec<Fetched> {
        std::mem::take(&mut *lock(&self.shared.ended))
    }
}
