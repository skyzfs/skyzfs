//! The free-space and ENOSPC holds (M3 notes, "M3.8: design note",
//! item 1, points 4 to 6, and N3; build step 3), on both policies.
//!
//! # The check before a write that allocates
//!
//! A write allocates where its blocks have no space behind them in the
//! image: on a `cache` volume, a block not present; on a `complete`
//! one, a range [`File::data_from`] does not say is data. A write that
//! allocates nothing goes on whatever the free space. One that does is
//! checked, in the note's order (point 4):
//!
//! 1. The file system's free bytes, as `fstatfs` last gave them on the
//!    timer ([`InPlace::space_timer`]), at or above the reserve: it goes
//!    on. Not read per write: a read that cannot be made (the platform
//!    has no call) holds nothing, and ENOSPC alone holds then.
//! 2. **The fallback** (point 4.2): on a bounded `cache` volume, used
//!    plus the write's new chunks over the bound, and the since-cut
//!    regions (the write's own counted where not named yet) above the
//!    share. It goes on into the reserve (Q2), as the ruling's fallback
//!    goes past the bound; nothing of the fallback's own accounting
//!    (`cache_past_bound`, its line) is built in this step.
//! 3. **The bound's hold** (point 4.3) is not built in this step: with
//!    nothing to evict it would hold a write that no release lets go.
//!    A write it would hold goes on past the bound, as before this
//!    step, unless it is under the reserve, where the free-space hold
//!    takes it.
//! 4. Under the reserve: **the free-space hold**.
//! 5. A direct write of the image that returns ENOSPC: **the ENOSPC
//!    hold**, the write kept and tried again, never failed (N3: other
//!    users of the file system make the count racy). Every other error
//!    of a write, and every error of a sync, fails the volume as before.
//!
//! The reserve is the floor *F* for both policies (point 5): from
//! `zfs_dirty_data_max` now, or, where it cannot be read, the value a
//! `cache` volume's file recorded at its creation; a volume with neither
//! (a `complete` one while ZFS is not loaded) has none, and ENOSPC alone
//! holds (Q6).
//!
//! # The held lane
//!
//! A held write waits in a lane of its own (N1), not in `deferred`: a
//! request received after it goes on unless it overlaps it, which then
//! waits for it as for a write on the threads ([`InPlace::must_wait`]),
//! so that two writes of one block keep their order. What waits for a
//! held write holds up only what overlaps it in turn
//! ([`InPlace::waits_behind`]): reads of present blocks and writes
//! elsewhere go on during a hold. A flush does not wait for a held
//! write, nor for one that waits for it (N3: R7 covers acknowledged
//! writes, and neither is). A held write is answered only once it is
//! written; the kernel never times a ublk request out.
//!
//! # Going on by itself (point 6)
//!
//! The lane is run again at the timer ([`InPlace::space_timer`], which
//! reads `fstatfs` first) and at each release of a cut
//! ([`InPlace::release_cut`]), and later at each punch of eviction.
//! None of these needs a request from ZFS, so a half-written group
//! cannot hold its own release. A write tried again goes through the
//! check as if it had just come, and keeps the time it was first held.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::time::{Duration, Instant};

use skyzfs_blk::{BlkError, Op, Request, RequestId};

use super::{blocks_of, buffer_of, mutation_span, InPlace, Mutants};
use crate::io::{Dir, File};
use crate::store::Zeroes;

/// How long the status's word `enospc` is shown at least, from the
/// last ENOSPC met (skyzfs/skyzfs#246): see [`InPlace::space_figures`].
pub(crate) const ENOSPC_SHOWN: Duration = Duration::from_secs(1);

/// Which hold a write is in (the status's `cache_hold`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// The bound's hold (point 4.3, `evict.rs`): over the bound, the
    /// since-cut regions within the share; it goes on at the punch that
    /// makes room, or, while eviction is not allowed, once it is allowed
    /// or a release makes room, or no check of the uploader will come
    /// (a release leaves no cut held, or the upload driver says it has
    /// no check to come): it then goes past the bound.
    Bound,
    /// The free-space hold: the file system's free bytes under the
    /// reserve (point 4.4).
    FreeSpace,
    /// The ENOSPC hold: a direct write of the image returned ENOSPC
    /// (point 4.5).
    Enospc,
}

/// A write held, in the order the writes were held.
struct Held {
    request: Request,
    hold: Hold,
}

/// The held lane and what the timer read.
#[derive(Default)]
pub(super) struct Space {
    /// The writes held, oldest first.
    held: Vec<Held>,
    /// When each held write was first held: a write tried again and
    /// held again keeps it. Taken out when the request completes.
    since: BTreeMap<RequestId, Instant>,
    /// The most writes held at once since the start.
    held_max: u64,
    /// The file system's free bytes at the last `fstatfs`; `None` where
    /// it could not be read.
    fs_free: Option<u64>,
    /// The lines said, until `serve` takes them
    /// ([`InPlace::take_hold_said`]): at the first held write of a hold
    /// (a hold is while `since` is not empty), and at entering the
    /// fallback (`evict.rs`).
    said: VecDeque<String>,
    /// When a write of the image last met ENOSPC: the status's word
    /// `enospc` is latched from then ([`ENOSPC_SHOWN`]).
    enospc_at: Option<Instant>,
    /// The held writes that met ENOSPC, until each is answered: the word
    /// stays while one is held, in whichever hold it is now.
    met_enospc: BTreeSet<RequestId>,
    /// The longest a write answered since the start was held, from when
    /// it was first held to its answer (M3.9's preparation: G2's
    /// figures).
    longest: Duration,
}

/// The held lane's figures, for the status (M3 notes, "M3.8: design
/// note", item 2), on both policies.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SpaceFigures {
    /// The oldest held write's hold; `None` where none is held.
    pub hold: Option<Hold>,
    /// Writes held now.
    pub writes_held: u64,
    /// The most writes held at once since the start.
    pub writes_held_max: u64,
    /// The oldest held write's age, in milliseconds.
    pub held_oldest_ms: u64,
    /// The longest a write was held since the start, in milliseconds:
    /// from when it was first held to its answer, or the oldest held
    /// write's age now where that is longer (M3.9's preparation: G2's
    /// figures). Unlike `held_oldest_ms` it does not fall when the hold
    /// ends, so one read at the end of a run gives it.
    pub held_longest_ms: u64,
    /// The file system's free bytes at the last `fstatfs`; 0 where it
    /// could not be read.
    pub fs_free: u64,
    /// The reserve: the floor, for both policies; 0 where no value of
    /// `zfs_dirty_data_max` is known.
    pub reserve: u64,
    /// `zfs_dirty_data_max` as `serve` last told it
    /// ([`InPlace::set_dirty_data_max`]); 0 not readable, or not told.
    pub dirty_data_max: u64,
}

/// Whether `e` is ENOSPC.
pub(super) fn is_enospc(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::StorageFull
}

impl Space {
    /// The bytes of each held write, as a request on the threads is
    /// shown to [`InPlace::must_wait`]: all of them write.
    pub(super) fn ranges(&self) -> impl Iterator<Item = (u64, u64, bool)> + '_ {
        self.held.iter().filter_map(|held| {
            mutation_span(&held.request.op).map(|(offset, len)| (offset, offset + len, true))
        })
    }

    /// Whether a write is held in `hold`.
    pub(super) fn holds(&self, hold: Hold) -> bool {
        self.held.iter().any(|held| held.hold == hold)
    }

    /// The writes held in `hold`.
    pub(super) fn held_in(&self, hold: Hold) -> impl Iterator<Item = &Op> + '_ {
        self.held
            .iter()
            .filter(move |held| held.hold == hold)
            .map(|held| &held.request.op)
    }

    /// A line for `serve` to say.
    pub(super) fn say(&mut self, said: String) {
        self.said.push_back(said);
    }

    /// Request `id` has completed: it is held no more. Where it was
    /// held, how long is kept for the longest unless `keep_longest` is
    /// false (the defect [`super::MoreMutants::HELD_LONGEST_NOT_KEPT`]).
    pub(super) fn completed(&mut self, id: RequestId, keep_longest: bool) {
        if let Some(since) = self.since.remove(&id) {
            if keep_longest {
                self.longest = self.longest.max(since.elapsed());
            }
        }
        self.met_enospc.remove(&id);
    }
}

impl<D: Dir> InPlace<D> {
    /// The reserve (point 5): the floor *F* from `zfs_dirty_data_max`
    /// now, else from the value a bounded `cache` volume's file recorded
    /// (Q6); 0 where neither is known.
    pub(super) fn reserve(&self) -> u64 {
        let recorded = self
            .cache
            .as_ref()
            .and_then(|cache| cache.bound)
            .map(|bound| bound.dirty_data_max);
        self.dirty_data_max
            .or(recorded)
            .map_or(0, super::bound::floor)
    }

    /// Whether the file system's free bytes, as last read, are under the
    /// reserve. Never where they could not be read, or there is no
    /// reserve.
    fn short_of_space(&self) -> bool {
        if self.mutants.has(Mutants::RESERVE_IGNORED) {
            return false;
        }
        self.under_reserve().is_some()
    }

    /// Whether `op`, a write or a write-zeroes, allocates in the image:
    /// on a `cache` volume, where a block of it is not present; on a
    /// `complete` one, where [`File::data_from`] does not say its range
    /// is data (where it cannot say, it allocates). A write-zeroes that
    /// deallocates allocates nothing.
    pub(super) fn allocates(&self, op: &Op) -> bool {
        let Some((offset, len)) = mutation_span(op) else {
            return false;
        };
        if matches!(op, Op::WriteZeroes { .. }) && !self.io.direct && self.zeroes != Zeroes::Written
        {
            return false;
        }
        if let Some(cache) = &self.cache {
            let (first, count) = blocks_of(offset, len);
            return !cache.map.all_present(first, count);
        }
        let end = offset.saturating_add(len);
        !matches!(
            self.home.data_from(offset),
            Ok(Some((from, to))) if from <= offset && end <= to
        )
    }

    /// Whether `op`, a write or a write-zeroes come now or tried again,
    /// is to be held for free space (point 4.4): it allocates, the free
    /// space is under the reserve, and it is not a write of the fallback
    /// (`fallback`: point 4.2, Q1, as [`InPlace::bound_check`] found).
    pub(super) fn held_for_space(&self, op: &Op, fallback: bool) -> bool {
        if !self.short_of_space() || !self.allocates(op) {
            return false;
        }
        self.mutants.has(Mutants::FALLBACK_HELD) || !fallback
    }

    /// Hold `op` in the lane, in `hold`. The first held write of a hold
    /// leaves the line `serve` says: a hold lasts from the first held
    /// write until none is held, and a write tried again is held until
    /// it is answered, on a thread too, so the turns of the timer within
    /// one hold say nothing more.
    pub(super) fn hold(&mut self, id: RequestId, op: Op, hold: Hold) {
        if self.mutants.has(Mutants::HELD_ACKED) {
            // The defect: answered as written, and never written.
            let buf = buffer_of(op);
            return self.complete(id, Ok(()), buf);
        }
        if self.mutants.has(Mutants::HOLD_FAILS) {
            // The plant `hold-error`: the write fails with the volume,
            // as an ENOSPC did before M3.8's step 3.
            let result = self.mutated(Err(io::ErrorKind::StorageFull.into()));
            let buf = buffer_of(op);
            return self.complete(id, result, buf);
        }
        if self.space.since.is_empty() {
            let said = self.hold_said(hold);
            self.space.say(said);
        }
        self.space.since.entry(id).or_insert_with(Instant::now);
        self.space.held.push(Held {
            request: Request { id, op },
            hold,
        });
        self.space.held_max = self.space.held_max.max(self.space.held.len() as u64);
    }

    /// The line said at the first held write of a hold (item 2).
    fn hold_said(&self, hold: Hold) -> String {
        let policy = if self.cache.is_some() {
            "cache"
        } else {
            "complete"
        };
        match hold {
            Hold::Bound => format!(
                "writes are held on this {policy} volume: it is at its bound (the bound's \
                 hold, cache_hold bound), and the regions written since the last committed cut \
                 are within the image's share, so eviction can make room. They go on, and \
                 nothing fails, as a pass of eviction punches room, or, while eviction is not \
                 allowed, once it is allowed, a release makes room, or no check of the uploader \
                 is to come"
            ),
            Hold::FreeSpace => format!(
                "writes are held on this {policy} volume: its image's file system has {} \
                 bytes free, under the reserve of {} (the free-space hold, cache_hold \
                 free_space). They go on, and nothing fails, once it has room again: it is \
                 looked at each second and at each release of a cut",
                self.space.fs_free.unwrap_or(0),
                self.reserve(),
            ),
            Hold::Enospc => format!(
                "writes are held on this {policy} volume: a write of its image found the \
                 file system full (ENOSPC; the ENOSPC hold, cache_hold enospc). It is tried \
                 again each second and at each release of a cut, and nothing fails"
            ),
        }
    }

    /// Whether a write of the image that ended with `result` is held
    /// for ENOSPC (point 4.5), and not failed: under the defect, or the
    /// plant `hold-error`, it fails the volume as before.
    pub(super) fn holds_enospc(&self, result: &io::Result<()>) -> bool {
        matches!(result, Err(e) if is_enospc(e))
            && !self.mutants.has(Mutants::ENOSPC_FAILS)
            && !self.mutants.has(Mutants::HOLD_FAILS)
    }

    /// Hold a write or a write-zeroes whose write of the image returned
    /// ENOSPC, to be tried again (point 4.5).
    pub(super) fn hold_enospc(&mut self, id: RequestId, op: Op) {
        // What the write left of itself is a change all the same.
        self.unsynced = true;
        self.space.enospc_at = Some(Instant::now());
        self.space.met_enospc.insert(id);
        self.hold(id, op, Hold::Enospc);
    }

    /// Run the held lane again (point 6): the free space read first,
    /// then each held write, in order, through the check as if it had
    /// just come; one that is still to be held is held again, keeping
    /// the time it was first held. Then what waited behind them.
    pub(super) fn run_held(&mut self) {
        self.space.fs_free = self.home.free_space().ok();
        if self.space.held.is_empty() {
            return;
        }
        let mut held = std::mem::take(&mut self.space.held);
        if self.mutants.has(Mutants::HELD_LOST) && !held.is_empty() {
            // The defect: the oldest is dropped, never answered.
            held.remove(0);
        }
        for Held {
            request: Request { id, op },
            ..
        } in held
        {
            if self.failed {
                let buf = buffer_of(op);
                self.complete(id, Err(BlkError::Failed), buf);
            } else {
                self.execute_write(id, op);
            }
        }
        self.run_deferred();
    }

    /// The free-space timer (point 4, N3): `fstatfs` of the image's file
    /// system, then the held lane run again. `serve` calls it once a
    /// second, and the tests by hand.
    pub fn space_timer(&mut self) {
        if self.mutants.has(Mutants::TIMER_NOT_RETRYING) {
            self.space.fs_free = self.home.free_space().ok();
            return;
        }
        // While writes are held by the bound, the timer wakes the pass
        // (point 3: a request in flight ending, or the map's next sync,
        // can make a candidate with nothing else to wake it).
        self.wake_pass_if_bound_held();
        self.run_pass();
        #[cfg(any(test, feature = "test-hooks"))]
        if self.no_wake_waits(Instant::now()) {
            self.space.fs_free = self.home.free_space().ok();
            return;
        }
        self.run_held();
    }

    /// The file system's free bytes and the reserve, where the free
    /// bytes the timer last read are under the reserve; `None` where
    /// they are not, could not be read, or there is no reserve.
    pub fn under_reserve(&self) -> Option<(u64, u64)> {
        let reserve = self.reserve();
        let free = self.space.fs_free?;
        (reserve > 0 && free < reserve).then_some((free, reserve))
    }

    /// The file system's free bytes, read now (`fstatfs`) and kept as
    /// the timer keeps them; `None` where they cannot be read.
    pub(super) fn read_free_space(&mut self) -> Option<u64> {
        self.space.fs_free = self.home.free_space().ok();
        self.space.fs_free
    }

    /// Writes held now.
    pub fn writes_held(&self) -> usize {
        self.space.held.len()
    }

    /// The line to say at the first held write of a hold, once: `serve`
    /// puts it on its standard error.
    pub fn take_hold_said(&mut self) -> Option<String> {
        self.space.said.pop_front()
    }

    /// Whether the status's word `enospc` is latched (skyzfs/skyzfs#246,
    /// the lead's ruling): the timer's next turn, a second at most after
    /// an ENOSPC, finds the file system under the reserve and holds the
    /// write again for free space, and the status is written at most
    /// every 100 ms, so a word that followed the oldest held write would
    /// often never be posted. The word is shown from the last ENOSPC for
    /// at least [`ENOSPC_SHOWN`], and until every held write that met it
    /// is answered (its retry succeeded), whichever is later; it may so
    /// be shown a while with no write held. The status's layout (v24,
    /// then) did not change.
    fn enospc_latched(&self) -> bool {
        let Some(at) = self.space.enospc_at else {
            return false;
        };
        if self.mutants.has(Mutants::ENOSPC_UNLATCHED) {
            return false;
        }
        if self.mutants.has(Mutants::ENOSPC_LATCH_KEPT) {
            return true;
        }
        let shown = if self.mutants.has(Mutants::ENOSPC_LATCH_SHORT) {
            Duration::from_millis(300)
        } else {
            ENOSPC_SHOWN
        };
        at.elapsed() < shown || !self.space.met_enospc.is_empty()
    }

    /// Whether the status's hold is shown now: a write is held, or the
    /// word `enospc` is latched. `serve` keeps the queue's thread turning
    /// once a second while it is, so that the status is posted again
    /// when the latch ends on an idle device.
    pub fn hold_shown(&self) -> bool {
        !self.space.held.is_empty() || self.enospc_latched()
    }

    /// The held lane's figures (item 2), on both policies. The hold is
    /// the oldest held write's, except that `enospc` is latched
    /// for a second at least ([`InPlace::hold_shown`]).
    pub fn space_figures(&self) -> SpaceFigures {
        let oldest = self
            .space
            .held
            .iter()
            .filter_map(|held| Some((*self.space.since.get(&held.request.id)?, held.hold)))
            .min_by_key(|(since, _)| *since);
        let hold = if self.enospc_latched() {
            Some(Hold::Enospc)
        } else {
            oldest.map(|(_, hold)| hold)
        };
        let oldest_ms = oldest.map_or(0, |(since, _)| since.elapsed().as_millis() as u64);
        SpaceFigures {
            hold,
            writes_held: self.space.held.len() as u64,
            writes_held_max: self.space.held_max,
            held_oldest_ms: oldest_ms,
            held_longest_ms: (self.space.longest.as_millis() as u64).max(oldest_ms),
            fs_free: self.space.fs_free.unwrap_or(0),
            reserve: self.reserve(),
            dirty_data_max: self.dirty_data_max.unwrap_or(0),
        }
    }

    /// Every held write fails with the volume.
    pub(super) fn fail_held(&mut self) {
        for Held {
            request: Request { id, op },
            ..
        } in std::mem::take(&mut self.space.held)
        {
            let buf = buffer_of(op);
            self.complete(id, Err(BlkError::Failed), buf);
        }
    }

    /// For a kill in the tests: the held writes are dropped undone.
    #[cfg(test)]
    pub(super) fn drop_held(&mut self) {
        self.space.held.clear();
    }
}
