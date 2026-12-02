//! The store's side of a `cache` volume (M3 notes N1 and N2; work
//! package M3.1a): the present map ([`super::present`]) kept beside the
//! image, and the fetch ([`crate::fetch`]) the absent blocks are read
//! through.
//!
//! # Reads
//!
//! A read of blocks that are all present is read from the image, as on
//! a `complete` volume. A read with a block absent waits in a lane of
//! its own (`Cache::reads`), not among the requests that wait behind one
//! on the threads (`deferred`), so that nothing received after it waits
//! for object storage. The store begins a fetch of each absent run no
//! fetch under way covers. When a fetch ends its blocks are **filled**:
//! written into the image where they are still absent, then marked
//! present as a write's are. A read whose blocks are all present then
//! runs as if received now, from the image. A write that comes while a
//! read waits does not wait for it: the read then sees the write, which
//! rule R3 allows of two requests in flight together.
//!
//! A fill tests the marks when it runs, not when the fetch was asked
//! (N1: a fill never overwrites a present block), and leaves out the
//! blocks a write on the threads is writing: that write marks them when
//! it ends. A fill is not a write of the client's: it goes through
//! neither the intent map nor the cut state, since it writes what the
//! base, the newest committed cut, holds (the amendments' "Fills"). It
//! is made on the store's own thread, by direct I/O, a fetch's blocks at
//! a time. (Coding's reading: N1 lets a fill be a job of the threads;
//! M3.1a makes it here, which is simpler and no less ordered, and leaves
//! the threads to M3.1b, when a fetch's size is known.)
//!
//! A fetch that ends with an error fails the reads that wait for its
//! blocks, with that error; the volume goes on.
//!
//! # Writes and flushes
//!
//! A write or a write-zeroes marks its absent blocks once its data
//! write has returned and before its completion leaves
//! ([`InPlace::mark_present`]); the pages of the map are written then,
//! by direct I/O, and not synced. A failed write of a page, or a table
//! with no free slot ([`super::present::Full`]; not reachable before
//! M3.8, since the table has a slot for each chunk), fails the volume.
//!
//! A flush's sync of the image takes the tentative bits as they are when
//! it begins. When it has ended, those bits are made firm, the pages
//! written, and the map's file synced on its helper; only when that sync
//! ends do the flushes complete. A flush with no tentative bit at its
//! sync's begin is one sync, as before.
//!
//! # The start
//!
//! The map is read at the open: one that cannot be read refuses the
//! start (the lead's ruling on M3.1a). Before the start's sync of the
//! image the marks are taken up in this boot
//! ([`super::present::PresentMap::take_up`]): in another boot than the
//! one that wrote them, the tentative ones are dropped and their blocks
//! deallocated where the file system can, which that sync then covers.
//! Once it has succeeded, in the boot that wrote them, the tentative
//! marks' blocks are durable and the marks are made firm. The map, whose
//! header names this boot since the take-up, is written and synced
//! before the store serves.
//!
//! A start that acknowledges a failure (`skyzfsd serve
//! --acknowledge-failure`) takes the marks up as in another boot, even
//! in the boot that wrote them: a failed sync may have dropped the data
//! of a tentative mark, so none is trusted (coding's conservative
//! reading, at [`Cache::take_up_marks`]).

use std::collections::{BTreeMap, VecDeque};
use std::io;

use skyzfs_blk::{BlkError, Buf, Op, Request, BLOCK_SIZE};

use super::present::{Firming, PresentMap, TakeUp};
use super::{InPlace, Mutants, NotBegun};
use crate::fetch::Fetch;
use crate::io::{Dir, File};

/// What a start hands the store of a `cache` volume: the map the open
/// read, its file, the fetch, and this boot's id.
pub(crate) struct CacheStart<F> {
    pub(crate) map: PresentMap,
    pub(crate) file: F,
    pub(crate) fetch: Box<dyn Fetch>,
    pub(crate) boot: [u8; 16],
    /// Whether the start acknowledges a failure: then the marks are
    /// taken up as in another boot.
    pub(crate) acknowledged: bool,
}

/// A `cache` volume's map and fetch, kept by the store.
pub(crate) struct Cache<F> {
    pub(crate) map: PresentMap,
    pub(crate) file: F,
    pub(crate) fetch: Box<dyn Fetch>,
    /// The fetches begun and not ended: first block → count.
    fetching: BTreeMap<u64, u64>,
    /// The reads that wait for blocks to be present, in the order they
    /// came.
    reads: VecDeque<Request>,
    /// The tentative bits the image's sync under way began with.
    firming: Option<Firming>,
    /// Whether the map's sync for a flush is under way.
    pub(crate) syncing: bool,
    pub(crate) figures: CacheFigures,
}

/// A `cache` volume's figures, for the status and the tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheFigures {
    /// Blocks present now.
    pub present_blocks: u64,
    /// Slots of the present map in use.
    pub slots_used: u64,
    /// Fetches begun since the start.
    pub fetches: u64,
    /// Blocks filled since the start.
    pub filled: u64,
    /// Reads that waited for a fetch since the start.
    pub reads_waited: u64,
    /// Reads waiting now.
    pub reads_waiting: u64,
    /// What the start did with the marks: tentative marks made firm in
    /// the same boot, or blocks dropped in another.
    pub taken_up: TakenUp,
}

/// What the start did with the marks it found.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TakenUp {
    /// Not taken up yet.
    #[default]
    None,
    /// The boot that wrote them: their tentative marks are firm now.
    SameBoot,
    /// Another boot, or a start that acknowledges a failure: this many
    /// blocks held only tentative marks and are absent now.
    OtherBoot(u64),
}

impl<F> Cache<F> {
    pub(crate) fn new(map: PresentMap, file: F, fetch: Box<dyn Fetch>) -> Self {
        Self {
            map,
            file,
            fetch,
            fetching: BTreeMap::new(),
            reads: VecDeque::new(),
            firming: None,
            syncing: false,
            figures: CacheFigures::default(),
        }
    }

    /// Whether blocks `first..first + count` all lie in a fetch under
    /// way.
    fn fetched(&self, first: u64, count: u64) -> bool {
        let end = first + count;
        let mut at = first;
        while at < end {
            let covering = self
                .fetching
                .range(..=at)
                .next_back()
                .filter(|(&from, &n)| from <= at && at < from + n);
            match covering {
                Some((&from, &n)) => at = from + n,
                None => return false,
            }
        }
        true
    }
}

/// The blocks a request's bytes touch.
fn blocks(offset: u64, len: u64) -> (u64, u64) {
    super::blocks_of(offset, len)
}

impl<D: Dir> InPlace<D> {
    /// Whether `len` bytes at `offset` have a block that is absent: a
    /// read of them waits for a fetch.
    pub(super) fn absent(&self, offset: u64, len: u64) -> bool {
        let Some(cache) = &self.cache else {
            return false;
        };
        if self.mutants.has(Mutants::CACHE_READ_ABSENT_FROM_IMAGE) {
            return false;
        }
        let (first, count) = blocks(offset, len);
        !cache.map.all_present(first, count)
    }

    /// A read with a block absent waits in the read lane; the fetches
    /// its absent blocks need begin.
    pub(super) fn wait_for_fetch(&mut self, request: Request) {
        let Some(cache) = &mut self.cache else {
            return;
        };
        cache.reads.push_back(request);
        cache.figures.reads_waited += 1;
        self.ask_fetches();
    }

    /// Begin a fetch of every absent run that a waiting read needs and
    /// no fetch under way covers.
    fn ask_fetches(&mut self) {
        let Some(cache) = &mut self.cache else {
            return;
        };
        let mut wanted = Vec::new();
        for request in &cache.reads {
            if let Op::Read { offset, buf } = &request.op {
                let (first, count) = blocks(*offset, buf.len() as u64);
                wanted.extend(
                    cache
                        .map
                        .runs(first, count)
                        .into_iter()
                        .filter(|&(_, _, present)| !present)
                        .map(|(first, count, _)| (first, count)),
                );
            }
        }
        for (first, count) in wanted {
            // The part of the run no fetch under way covers, a block at
            // a time where a fetch covers some of it.
            let mut at = first;
            while at < first + count {
                if cache.fetched(at, 1) {
                    at += 1;
                    continue;
                }
                let mut end = at + 1;
                while end < first + count && !cache.fetched(end, 1) {
                    end += 1;
                }
                cache.fetching.insert(at, end - at);
                cache.figures.fetches += 1;
                cache.fetch.begin(at, end - at);
                at = end;
            }
        }
    }

    /// Take the fetches that have ended: fill their blocks, fail the
    /// reads a failed one leaves without content, and run the reads
    /// whose blocks are all present now.
    pub(super) fn take_fetches(&mut self) {
        let Some(cache) = &mut self.cache else {
            return;
        };
        let ended = cache.fetch.ended();
        if ended.is_empty() && cache.reads.is_empty() {
            return;
        }
        for fetched in ended {
            if let Some(cache) = &mut self.cache {
                cache.fetching.remove(&fetched.first);
            }
            match fetched.data {
                Ok(data) => self.fill(fetched.first, fetched.count, &data),
                Err(kind) => self.fail_reads(fetched.first, fetched.count, kind),
            }
        }
        self.run_reads();
    }

    /// The reads that wait for a block of `first..first + count` that is
    /// still absent fail with `kind`.
    fn fail_reads(&mut self, first: u64, count: u64, kind: io::ErrorKind) {
        let Some(cache) = &mut self.cache else {
            return;
        };
        let mut failed = Vec::new();
        let mut kept = VecDeque::new();
        for request in std::mem::take(&mut cache.reads) {
            let hit = match &request.op {
                Op::Read { offset, buf } => {
                    let (from, n) = blocks(*offset, buf.len() as u64);
                    let lo = from.max(first);
                    let hi = (from + n).min(first + count);
                    lo < hi && !cache.map.all_present(lo, hi - lo)
                }
                _ => false,
            };
            if hit {
                failed.push(request);
            } else {
                kept.push_back(request);
            }
        }
        cache.reads = kept;
        for Request { id, op } in failed {
            let buf = super::buffer_of(op);
            self.complete(id, Err(BlkError::Io(kind)), buf);
        }
    }

    /// Write the base's blocks `first..first + count`, `data`, into the
    /// image where they are still absent and no write on the threads is
    /// writing them, and mark them present.
    fn fill(&mut self, first: u64, count: u64, data: &Buf) {
        if self.failed {
            return;
        }
        let Some(cache) = &self.cache else {
            return;
        };
        let runs: Vec<(u64, u64)> = if self.mutants.has(Mutants::CACHE_FILL_OVER_PRESENT) {
            vec![(first, count)]
        } else {
            cache
                .map
                .runs(first, count)
                .into_iter()
                .filter(|&(_, _, present)| !present)
                .map(|(first, count, _)| (first, count))
                .collect()
        };
        let writing: Vec<(u64, u64)> = self
            .busy
            .values()
            .filter(|&&(_, _, write)| write)
            .map(|&(from, to, _)| (from / BLOCK_SIZE, to.div_ceil(BLOCK_SIZE)))
            .collect();
        for (run_first, run_count) in runs {
            let mut at = run_first;
            let end = run_first + run_count;
            while at < end {
                let busy = |b: u64| writing.iter().any(|&(lo, hi)| lo <= b && b < hi);
                if busy(at) {
                    at += 1;
                    continue;
                }
                let mut to = at + 1;
                while to < end && !busy(to) {
                    to += 1;
                }
                let from = ((at - first) * BLOCK_SIZE) as usize;
                let len = ((to - at) * BLOCK_SIZE) as usize;
                let bytes = &data[from..from + len];
                let written = if self.io.direct {
                    self.home.write_direct_at(at * BLOCK_SIZE, bytes)
                } else {
                    self.home.write_at(at * BLOCK_SIZE, bytes)
                };
                if self.mutated(written).is_err() {
                    return;
                }
                if self
                    .mark_present(at * BLOCK_SIZE, (to - at) * BLOCK_SIZE)
                    .is_err()
                {
                    return;
                }
                if let Some(cache) = &mut self.cache {
                    cache.figures.filled += to - at;
                }
                at = to;
            }
        }
    }

    /// Run, in order, the waiting reads whose blocks are all present and
    /// that need not wait for a request on the threads; begin the
    /// fetches the others need. On a failed volume every waiting read
    /// fails.
    pub(super) fn run_reads(&mut self) {
        let Some(cache) = &mut self.cache else {
            return;
        };
        if cache.reads.is_empty() {
            return;
        }
        let waiting = std::mem::take(&mut cache.reads);
        if self.failed {
            for Request { id, op } in waiting {
                let buf = super::buffer_of(op);
                self.complete(id, Err(BlkError::Failed), buf);
            }
            return;
        }
        let mut kept = VecDeque::new();
        for request in waiting {
            let ready = match &request.op {
                Op::Read { offset, buf } => !self.absent(*offset, buf.len() as u64),
                _ => true,
            };
            if ready && !self.must_wait(&request.op) {
                self.execute(request.id, request.op);
            } else {
                kept.push_back(request);
            }
        }
        if let Some(cache) = &mut self.cache {
            kept.append(&mut cache.reads);
            cache.reads = kept;
        }
        self.ask_fetches();
    }

    /// Mark the blocks of `len` bytes at `offset` present, once their
    /// data write has returned, and write the map's pages that change,
    /// before the request's completion leaves. A failure of either
    /// fails the volume.
    pub(super) fn mark_present(&mut self, offset: u64, len: u64) -> Result<(), BlkError> {
        let direct = self.io.direct;
        let Some(cache) = &mut self.cache else {
            return Ok(());
        };
        let (first, count) = blocks(offset, len);
        let written = match cache.map.mark(first, count) {
            // Not reachable before M3.8: the table has a slot for each
            // chunk of the volume. N3's hold-and-retry is M3.8's.
            Err(full) => Err(io::Error::other(full.to_string())),
            Ok(_) => cache
                .map
                .write_begin()
                .into_iter()
                .try_for_each(|(at, page)| {
                    if direct {
                        cache.file.write_direct_at(at, &page)
                    } else {
                        cache.file.write_at(at, &page)
                    }
                }),
        };
        if written.is_err() {
            self.fail();
            self.settle_failed();
            return Err(BlkError::Failed);
        }
        Ok(())
    }

    /// A sync of the image begins: take the tentative bits it covers.
    pub(super) fn cache_sync_begins(&mut self) {
        let firm_now = self.mutants.has(Mutants::CACHE_FIRM_BEFORE_SYNC);
        let Some(cache) = &mut self.cache else {
            return;
        };
        let firming = cache.map.firm_begin();
        if firm_now {
            // The defect: firm before the image's sync has ended.
            cache.map.firm(firming);
            let _ = write_pages(cache, self.io.direct);
            return;
        }
        cache.firming = Some(firming);
    }

    /// The image's sync has ended well. Where it covered tentative bits,
    /// they are made firm, the pages written and the map's sync begun:
    /// the flushes complete when it ends (`true`). Otherwise `false`:
    /// they complete now.
    pub(super) fn cache_image_synced(&mut self) -> bool {
        let direct = self.io.direct;
        let wake = self.wake.clone();
        let Some(cache) = &mut self.cache else {
            return false;
        };
        let Some(firming) = cache.firming.take() else {
            return false;
        };
        if firming.is_empty() {
            return false;
        }
        cache.map.firm(firming);
        let begun = write_pages(cache, direct).and_then(|()| {
            cache.map.sync_begin();
            cache.file.sync_begin(Box::new(move || {
                if let Some(wake) = wake {
                    wake();
                }
            }))
        });
        cache.syncing = true;
        match begun {
            Ok(()) => {}
            Err(e) if NotBegun::is(&e) => {
                let synced = cache.file.sync();
                self.cache_map_synced(synced);
            }
            Err(e) => self.cache_map_synced(Err(e)),
        }
        true
    }

    /// See whether the map's sync for a flush has ended; with `wait`,
    /// wait for it. Whether one was under way.
    pub(super) fn settle_cache(&mut self, wait: bool) -> bool {
        let Some(cache) = &mut self.cache else {
            return false;
        };
        if !cache.syncing {
            return false;
        }
        if let Some(result) = cache.file.sync_end(wait) {
            self.cache_map_synced(result);
        }
        true
    }

    /// The map's sync for a flush has ended with `result`: the flushes
    /// complete, or the volume fails.
    fn cache_map_synced(&mut self, result: io::Result<()>) {
        if let Some(cache) = &mut self.cache {
            cache.syncing = false;
            cache.map.synced(result.is_ok());
        }
        match result {
            Ok(()) => self.flushes_synced(),
            Err(_) => {
                self.fail();
                self.settle_failed();
            }
        }
    }

    /// Take the marks up in this boot, before the start's sync of the
    /// image: in another boot the blocks that held only tentative marks
    /// are deallocated where the file system can, and that sync covers
    /// it. Only space is at stake: an absent block is never read from
    /// the image, and a fill or a write replaces it. A file system that
    /// cannot deallocate keeps them; another failure refuses the start
    /// (coding's conservative reading), with nothing of the map written.
    ///
    /// A start that acknowledges a failure takes the marks up as in
    /// another boot, whatever boot wrote them: the failure may have been
    /// a failed sync, which can drop the data of a tentative mark from
    /// the kernel's cache with no power cut, and a mark trusted then
    /// would serve the image's old content as the base's (as the cut
    /// state is not taken up after an acknowledged failure; N1's B1
    /// does not say, so this is coding's conservative reading).
    pub(super) fn take_up_marks(
        &mut self,
        boot: [u8; 16],
        acknowledged: bool,
    ) -> Result<(), String> {
        let wake = self.wake.clone();
        let trusted = !acknowledged || self.mutants.has(Mutants::CACHE_ACKNOWLEDGED_TRUSTED);
        let Some(cache) = &mut self.cache else {
            return Ok(());
        };
        cache
            .fetch
            .set_wake(wake.unwrap_or_else(|| std::sync::Arc::new(|| {})));
        match cache.map.take_up_as(boot, trusted) {
            // Firm once the start's sync has succeeded
            // ([`InPlace::write_present`]).
            TakeUp::SameBoot => cache.figures.taken_up = TakenUp::SameBoot,
            TakeUp::OtherBoot(runs) => {
                let mut dropped = 0;
                for (first, count) in runs {
                    dropped += count;
                    match self.home.deallocate(first * BLOCK_SIZE, count * BLOCK_SIZE) {
                        Ok(()) => {}
                        Err(e) if e.kind() == io::ErrorKind::Unsupported => {}
                        Err(e) => return Err(format!("deallocating dropped blocks: {e}")),
                    }
                }
                cache.figures.taken_up = TakenUp::OtherBoot(dropped);
            }
        }
        Ok(())
    }

    /// Once the start's sync of the image has succeeded: in the boot
    /// that wrote the marks, their blocks are durable now and the
    /// tentative ones are made firm. The map, which names this boot
    /// since the take-up, is written and synced before the store
    /// serves.
    pub(super) fn write_present(&mut self) -> Result<(), String> {
        let direct = self.io.direct;
        let Some(cache) = &mut self.cache else {
            return Ok(());
        };
        if cache.figures.taken_up == TakenUp::SameBoot {
            let firming = cache.map.firm_begin();
            cache.map.firm(firming);
        }
        write_pages(cache, direct)
            .and_then(|()| cache.file.sync())
            .map_err(|e| format!("writing the present map: {e}"))?;
        cache.map.sync_begin();
        cache.map.synced(true);
        Ok(())
    }

    /// The present blocks of `first..first + count`, as runs.
    pub(super) fn present_runs(&self, first: u64, count: u64) -> Vec<(u64, u64)> {
        self.cache.as_ref().map_or_else(Vec::new, |cache| {
            cache
                .map
                .runs(first, count)
                .into_iter()
                .filter(|&(_, _, present)| present)
                .map(|(first, count, _)| (first, count))
                .collect()
        })
    }

    /// A read of the volume for the channel (M3.3), on a `cache` volume:
    /// where a block is absent, the fetches it needs begin and the read
    /// is to be asked again (N2's twelfth place).
    pub(super) fn volume_read_waits(&mut self, first: u64, count: u64) -> bool {
        let Some(cache) = &mut self.cache else {
            return false;
        };
        let absent: Vec<(u64, u64)> = cache
            .map
            .runs(first, count)
            .into_iter()
            .filter(|&(_, _, present)| !present)
            .map(|(first, count, _)| (first, count))
            .collect();
        if absent.is_empty() {
            return false;
        }
        for (from, n) in absent {
            if !cache.fetched(from, n) {
                cache.fetching.insert(from, n);
                cache.figures.fetches += 1;
                cache.fetch.begin(from, n);
            }
        }
        true
    }

    /// The base commit a `cache` volume's map names: the committed cut
    /// its absent blocks are read from. `None` for a `complete` volume.
    pub fn cache_base(&self) -> Option<[u8; 32]> {
        self.cache.as_ref().and_then(|cache| cache.map.base())
    }

    /// The figures of a `cache` volume; `None` for a `complete` one.
    pub fn cache_figures(&self) -> Option<CacheFigures> {
        self.cache.as_ref().map(|cache| {
            let (present_blocks, slots_used) = cache.map.figures();
            CacheFigures {
                present_blocks,
                slots_used,
                reads_waiting: cache.reads.len() as u64,
                ..cache.figures
            }
        })
    }
}

/// Write the map's pages that are to be written.
fn write_pages<F: File>(cache: &mut Cache<F>, direct: bool) -> io::Result<()> {
    for (at, page) in cache.map.write_begin() {
        if direct {
            cache.file.write_direct_at(at, &page)?;
        } else {
            cache.file.write_at(at, &page)?;
        }
    }
    Ok(())
}
