//! Hydration and promotion of a `cache` volume (work package M3.7; the
//! M3 notes' N2, "Promotion (M3.7)"; design §5.1's "A restore always
//! starts in cache and can be promoted to complete by hydrating in the
//! background").
//!
//! # The walk
//!
//! Asked for ([`InPlace::hydrate`], `skyzfsd serve --hydrate[=MIB]`),
//! the store walks the present map in block order, from block 0 to the
//! end and round again, and fetches each absent run it finds through the
//! fetch and the fill every read takes ([`crate::fetch`], the cache's
//! module docs): at most [`HYDRATE_FETCH_BLOCKS`] blocks a fetch, at
//! most [`HYDRATE_IN_FLIGHT`] fetches of its own under way. A fetch's
//! end fills its blocks where they are still absent and no write on the
//! threads is writing them, as a read's fill does: a write to an absent
//! block hides the base (R5), and a fill never goes over a newer write
//! (N1). The walk is driven by [`InPlace::hydrate_turn`], which `serve`
//! calls at each turn of the queue's thread (a fetch's end wakes it) and
//! once a second while hydration is on; it never waits.
//!
//! **A lane of its own, below the foreground.** A turn begins nothing
//! while a read waits for a fetch, while a request waits behind another
//! (`deferred`), or while a write is held. The fetcher has no priority
//! of its own: a foreground miss begun while the walk's fetches are under
//! way shares object storage's GETs with at most [`HYDRATE_IN_FLIGHT`]
//! of them. The walk is held to its rate, bytes a second of blocks asked
//! for ([`DEFAULT_HYDRATE_RATE`] unless given), by a budget that a turn
//! refills by the time since the last and that holds one second's worth
//! at most (or one fetch, where that is more).
//!
//! **What holds it** (the status's `cache_hydrate` 2, `held`, and
//! `cache_hydrate_hold`): a write held in the held lane, the bound's,
//! free space's or ENOSPC's (`space.rs`), and the word `enospc` while it
//! is latched; a fill of its own that met ENOSPC, for
//! [`HYDRATE_RETRY`]; and the file system's free bytes under the reserve
//! and a headroom above it ([`InPlace::hydrate_headroom`]): the walk
//! never takes the free space a foreground write needs, so that it holds
//! no write the foreground would not have held without it (the status's
//! `cache_writes_held_max`). A bounded volume whose bound cannot hold
//! every block is refused at the start ([`InPlace::hydrate`]): it could
//! never be promoted, and since eviction is off while it hydrates, a
//! walk up to the bound would leave the foreground's writes to the
//! bound's hold. **Eviction is off** while hydration is on, and after
//! the promotion (`evict.rs`, `run_pass`): a volume being promoted must
//! not lose blocks.
//!
//! **Object storage out of reach.** A fetch that cannot reach it does
//! not end (it tries again on its own); the walk then begins no more
//! than its [`HYDRATE_IN_FLIGHT`], and the status says `waiting`
//! (`cache_hydrate` 3) once one of them is older than [`HYDRATE_WAITS`].
//! A fetch that ends with an error is tried again after
//! [`HYDRATE_RETRY`], `waiting` meanwhile. The volume is served
//! throughout.
//!
//! # The promotion
//!
//! Once every block is present (the map all ones) and none of the
//! walk's fetches is under way, the image is synced where a mark is
//! still tentative (a sync begun as a flush's is, covering no flush), so
//! that every fill is durable; then the volume file is rewritten with
//! the policy `complete` (version 1, no bound) by the procedure the N2
//! additions name: a new file (`volume.new`), synced, renamed over
//! `volume`, the directory synced; and only then `present.map` is
//! removed and the directory synced again. A death between leaves the
//! file `complete` with a stale map, which a start removes (`start.rs`);
//! a death before the rename leaves the volume `cache` with every block
//! present. Either is whole. From the next start on, rows 1 to 11 of the
//! N2 table read their `complete` column.
//!
//! **The cuts across it.** The next start in the same boot takes the
//! held cuts' state up as a `complete` volume's, where a cut that counts
//! the whole volume holds every block. On a `cache` volume such a cut
//! (the first of a state begun with nothing known, or the first after a
//! mismatch) holds only the blocks of its map, those present when the
//! whole was marked and those written since: it leaves the others to its
//! base, and a write to one filled since makes no copy. Taken up so, it
//! would read that write, from after its instant, and the uploader would
//! commit it. So, at the turn that would promote, on the queue's thread,
//! where no cut can be frozen before the rename:
//!
//! - **while such a cut is held the promotion waits**
//!   ([`CutState::whole_held`](super::state::CutState::whole_held)): it
//!   comes at the first turn after the cut is committed and let go. The
//!   store says so in a line, once, and the status goes on saying
//!   `running`, with `cache_hydrated` at `cache_hydrate_total`.
//!   Meanwhile every block is local and none is evicted, so only the
//!   volume file's word waits. Where no cut is ever committed (another
//!   holder has the lease, the uploads stopped, `--hold-cuts` with no
//!   uploader) the volume stays `cache` with every block local, and a
//!   later serve with `--hydrate` promotes it;
//! - **with no cut held, and the next one to count the whole volume,
//!   every block is put in the open map** and the promotion goes on
//!   ([`CutState::hold_every_block_if_whole`](super::state::CutState::hold_every_block_if_whole)):
//!   the next cut then holds every block under either policy. It would
//!   be wrong to wait here, since a volume that nothing writes never
//!   takes that cut. The price is that this first cut uploads every
//!   block, as the first cut of any `complete` volume with nothing
//!   committed does.
//!
//! The promotion then says in the cut state that its whole cuts hold
//! every block
//! ([`CutState::vouch_whole_cuts`](super::state::CutState::vouch_whole_cuts)).
//! A daemon from before this rule did neither, and may have promoted a
//! volume with such a cut held: a start that takes up a `complete`
//! volume's state with a whole cut held that the state does not vouch
//! for lets every held cut go, with a line, and the next holds the whole
//! volume (`InPlace`'s `let_go_unvouched`).
//!
//! A whole marked after the promotion, by a mismatch or a rewind in the
//! same serve, counts every block as present, and so holds each.
//!
//! In the serve that promotes, the store keeps its map, all ones, to the
//! end: no read is absent, so no fetch is asked for, and no pass of
//! eviction runs; the uploader's changes of the base go on being written
//! to the removed map's open file, which nothing reads again. A failure
//! of the image's sync fails the volume, as any failed sync does; any
//! other failure of the procedure stops it, with a line, and the volume
//! is served on as `cache`.
//!
//! A `complete` volume served with `--hydrate` has nothing to hydrate:
//! the walk is not begun, and the status says `promoted` (the M3.7
//! decision, so that an agent that passes `--hydrate` to every serve of
//! a restore's volume still serves it once it is promoted).
//!
//! # The kill points
//!
//! The test build's `serve --kill-at-promote STEP`
//! ([`InPlace::kill_at_promote`], [`PromotePoint`]): `new` once the new
//! file is written and synced, before its rename; `rename` after the
//! rename, before the directory's sync; `sync` after that sync, before
//! the map's removal; `remove` after the map's removal and the
//! directory's sync.

use std::collections::BTreeMap;
use std::io;
use std::time::{Duration, Instant};

use skyzfs_blk::{Buf, BLOCK_SIZE};

use super::space::Hold;
use super::{InPlace, PRESENT_NAME};
use crate::io::{Dir, File};
use crate::volume::{Policy, Volume, VOLUME_NAME, VOLUME_NEW_NAME};

/// The rate unless one is given: 32 MiB of blocks asked for a second.
pub const DEFAULT_HYDRATE_RATE: u64 = 32 << 20;

/// The most blocks one of the walk's fetches asks for: 256 KiB, so that
/// its fill, written on the queue's thread, keeps the foreground's
/// requests waiting no longer than a read-ahead window's does.
pub const HYDRATE_FETCH_BLOCKS: u64 = 64;

/// The most fetches of the walk's own under way at once: eight, 2 MiB
/// of blocks asked for at a time. The walk moves at most
/// `HYDRATE_IN_FLIGHT` × [`HYDRATE_FETCH_BLOCKS`] blocks a round trip to
/// object storage, so this is what makes [`DEFAULT_HYDRATE_RATE`]
/// reachable: 2 MiB a round trip is 32 MiB a second up to a GET of
/// 62.5 ms (40 MiB a second at 50 ms), where two fetches (512 KiB)
/// reached it only up to 16 ms (10 MiB a second at 50 ms; the third
/// point of #271's review). Where each of its fetches is one GET, it
/// leaves at least half of the fetcher's data GETs (16 by default) to
/// the foreground's misses; and the walk's
/// fills under way, 2 MiB at most, are a small part of the headroom it
/// leaves above the reserve ([`HYDRATE_HEADROOM`], 64 MiB at least).
pub const HYDRATE_IN_FLIGHT: usize = 8;

/// A fetch of the walk's under way for this long shows `waiting`: object
/// storage is out of reach, or slow.
pub const HYDRATE_WAITS: Duration = Duration::from_secs(5);

/// How long the walk waits after one of its fetches ended with an error,
/// or one of its fills met ENOSPC, before it begins again.
pub const HYDRATE_RETRY: Duration = Duration::from_secs(5);

/// The least headroom the walk leaves above the reserve in the file
/// system's free bytes ([`InPlace::hydrate_headroom`]): 64 MiB.
pub const HYDRATE_HEADROOM: u64 = 64 << 20;

/// The chunks of the map a turn looks at, at most, for an absent block.
const SCAN_CHUNKS: u64 = 64;

/// Blocks a chunk of the map holds.
const CHUNK_BLOCKS: u64 = 256;

/// Defects of hydration and promotion, for the tests that show each
/// rule is tested (kept apart from [`super::Mutants`], whose bits are
/// all taken but one). Planted by [`InPlace::plant_hydration`] and by
/// `serve --plant` (`plant.rs`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct HydrateMutants(pub(crate) u32);

impl HydrateMutants {
    /// The walk steps over the first block of each absent run it finds.
    pub(crate) const SKIPS_A_BLOCK: u32 = 1 << 0;
    /// A fetch of the walk's marks its blocks present at its end and
    /// writes none of them.
    pub(crate) const MARKS_WITHOUT_WRITING: u32 = 1 << 1;
    /// The promotion comes once the walk has been round the volume,
    /// whatever is present and under way.
    pub(crate) const PROMOTES_EARLY: u32 = 1 << 2;
    /// The walk begins its fetches while the foreground's reads wait.
    pub(crate) const IGNORES_FOREGROUND: u32 = 1 << 3;
    /// The walk begins its fetches while writes are held.
    pub(crate) const IGNORES_HOLDS: u32 = 1 << 4;
    /// The walk leaves no headroom above the reserve: it fills the file
    /// system down to it.
    pub(crate) const IGNORES_FREE_SPACE: u32 = 1 << 5;
    /// The walk is not held to its rate.
    pub(crate) const RATE_IGNORED: u32 = 1 << 6;
    /// Eviction runs while hydrating, and after the promotion (`serve
    /// --plant hydrate-evicts`).
    pub(crate) const EVICTS: u32 = 1 << 7;
    /// A fill of the walk's writes every block its fetch brought,
    /// present ones too: it goes over a write made since its fetch
    /// began (`serve --plant hydrate-overwrites`).
    pub(crate) const OVERWRITES: u32 = 1 << 8;
    /// The promotion removes `present.map` first, before the volume
    /// file says `complete` (`serve --plant no-promote-sync`).
    pub(crate) const MAP_REMOVED_FIRST: u32 = 1 << 9;
    /// The promotion does not sync the image's tentative fills first.
    pub(crate) const NO_IMAGE_SYNC: u32 = 1 << 10;
    /// The new volume file is not synced before its rename.
    pub(crate) const POLICY_UNSYNCED: u32 = 1 << 11;
    /// The map is removed after the rename and before the directory's
    /// sync, which then covers both.
    pub(crate) const RENAME_UNSYNCED: u32 = 1 << 12;
    /// The status never says `waiting`.
    pub(crate) const WAIT_UNSHOWN: u32 = 1 << 13;
    /// A fetch of the walk's that ends while a scrub is passed through
    /// is passed through too, and not filled.
    pub(crate) const SCRUB_PASSES: u32 = 1 << 14;
    /// A bound too small for every block is taken, not refused.
    pub(crate) const BOUND_UNCHECKED: u32 = 1 << 15;
    /// The promotion does not wait for a held cut that counts the whole
    /// volume.
    pub(crate) const PROMOTES_OVER_WHOLE_CUT: u32 = 1 << 16;
    /// The promotion leaves the open map as it is where the next cut
    /// counts the whole volume.
    pub(crate) const OPEN_WHOLE_LEFT: u32 = 1 << 17;
    /// The promotion does not say in the cut state that its whole cuts
    /// hold every block.
    pub(crate) const UNVOUCHED: u32 = 1 << 18;
    /// The promotion as a daemon made it before it looked at the cuts.
    #[cfg(test)]
    pub(crate) const PROMOTES_AS_BEFORE: u32 =
        Self::PROMOTES_OVER_WHOLE_CUT | Self::OPEN_WHOLE_LEFT | Self::UNVOUCHED;

    pub(crate) fn has(self, flag: u32) -> bool {
        self.0 & flag != 0
    }
}

/// Where hydration stands (the status's `cache_hydrate`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HydrateState {
    /// Not asked for (`serve` without `--hydrate`).
    #[default]
    Idle,
    /// The walk goes on, or every block is local and the promotion waits
    /// for its sync or for a held cut that counts the whole volume ("The
    /// cuts across it" in the module docs).
    Running,
    /// The walk is held: by a held write's hold, ENOSPC, or the free
    /// space.
    Held(Hold),
    /// Object storage is out of reach: a fetch of the walk's is under
    /// way for [`HYDRATE_WAITS`] or more, or one ended with an error.
    Waiting,
    /// Every block is local and the volume file says `complete`:
    /// promoted in this serve, or a `complete` volume served with
    /// `--hydrate`.
    Promoted,
    /// The promotion failed (not the image's sync, which fails the
    /// volume): every block is local, the volume is served on as
    /// `cache`, and the next start with `--hydrate` promotes it.
    Stopped,
}

/// Hydration's figures, for the status.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HydrateFigures {
    /// Where it stands.
    pub state: HydrateState,
    /// The rate, in bytes a second; 0 while not asked for.
    pub rate: u64,
    /// Blocks present now; every block of a `complete` volume.
    pub hydrated: u64,
    /// The volume's blocks.
    pub total: u64,
    /// Blocks the walk's fetches asked for since the start.
    pub fetched: u64,
    /// Blocks the walk's fills wrote since the start.
    pub filled: u64,
}

/// What [`InPlace::hydrate`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hydrating {
    /// A `cache` volume: the walk is begun.
    Begun,
    /// A `complete` volume: nothing to hydrate.
    Complete,
}

/// A step of the promotion at which the test build's hook kills: see
/// "The kill points" in the documentation of `inplace/hydrate.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromotePoint {
    /// The new volume file written and synced, before its rename.
    New,
    /// The rename made, before the directory's sync.
    Rename,
    /// The directory synced: the policy is durable; before the map's
    /// removal.
    Sync,
    /// The map removed and the directory synced.
    Remove,
}

impl PromotePoint {
    /// Every point, in the promotion's order.
    pub const ALL: [PromotePoint; 4] = [
        PromotePoint::New,
        PromotePoint::Rename,
        PromotePoint::Sync,
        PromotePoint::Remove,
    ];

    /// The point's name, as `serve --kill-at-promote` takes it.
    pub fn name(self) -> &'static str {
        match self {
            PromotePoint::New => "new",
            PromotePoint::Rename => "rename",
            PromotePoint::Sync => "sync",
            PromotePoint::Remove => "remove",
        }
    }

    /// The point named `name`.
    pub fn named(name: &str) -> Option<PromotePoint> {
        PromotePoint::ALL
            .into_iter()
            .find(|point| point.name() == name)
    }

    /// What was reached, for the hook's line.
    #[cfg(any(test, feature = "test-hooks"))]
    fn said(self) -> &'static str {
        match self {
            PromotePoint::New => "the new volume file is written and synced, before its rename",
            PromotePoint::Rename => "the volume file is renamed, before the directory's sync",
            PromotePoint::Sync => "the directory is synced, before the present map's removal",
            PromotePoint::Remove => "the present map is removed and the directory synced",
        }
    }
}

/// What the kill point does once reached, given what was reached.
#[cfg(any(test, feature = "test-hooks"))]
pub type PromoteDie = Box<dyn FnOnce(&str) + Send>;

/// The test build's kill point of the promotion, armed or not. Empty in
/// a default build, where reaching a point does nothing.
#[derive(Default)]
struct KillPoint {
    #[cfg(any(test, feature = "test-hooks"))]
    armed: Option<(PromotePoint, Option<PromoteDie>)>,
}

impl KillPoint {
    #[cfg_attr(not(any(test, feature = "test-hooks")), allow(unused_variables))]
    fn reached(&mut self, point: PromotePoint) {
        #[cfg(any(test, feature = "test-hooks"))]
        if let Some((armed, die)) = &mut self.armed {
            if *armed == point {
                if let Some(die) = die.take() {
                    die(&format!("{}: {}", point.name(), point.said()));
                }
            }
        }
    }
}

/// Hydration's state in the store.
#[derive(Default)]
pub(super) struct Hydrate {
    /// Asked for.
    on: bool,
    /// Bytes a second.
    rate: u64,
    /// Bytes the walk may ask for now.
    budget: u64,
    /// The last turn's time: the budget's refill counts from it.
    last: Option<Instant>,
    /// The block the walk looks at next.
    cursor: u64,
    /// Whether the walk has reached the volume's end once.
    pub(super) walked: bool,
    /// The walk's fetches under way: first block → (count, begun).
    pub(super) fetching: BTreeMap<u64, (u64, Instant)>,
    /// A fetch of the walk's ended with an error: the walk begins again
    /// at this time, `waiting` until then.
    pub(super) retry_at: Option<Instant>,
    /// A fill of the walk's met ENOSPC at this time.
    no_room_at: Option<Instant>,
    /// Where it stands.
    state: HydrateState,
    /// The volume file says `complete`.
    promoted: bool,
    /// The promotion failed: the walk is over, the volume served as
    /// `cache`.
    stopped: bool,
    /// The line that the promotion waits for a held cut has been said.
    wait_said: bool,
    /// Blocks asked for and filled since the start.
    fetched: u64,
    filled: u64,
    pub(super) mutants: HydrateMutants,
    kill: KillPoint,
}

impl Hydrate {
    /// Whether eviction is off for hydration: asked for, and on a
    /// `cache` volume (after the promotion too), but under the defect.
    pub(super) fn holds_eviction(&self) -> bool {
        self.on && !self.mutants.has(HydrateMutants::EVICTS)
    }

    /// Whether the fill of the walk's fetch of `first` goes over present
    /// blocks too: under the defect only.
    pub(super) fn overwrites(&self) -> bool {
        self.mutants.has(HydrateMutants::OVERWRITES)
    }
}

impl<D: Dir> InPlace<D> {
    /// Begin hydrating at `rate` bytes a second (0: unlimited), from now
    /// on (`skyzfsd serve --hydrate[=MIB]`; the module docs of
    /// `inplace/hydrate.rs`). On a `complete` volume nothing is begun:
    /// [`Hydrating::Complete`].
    /// Refused on a `cache` volume whose file records a bound that
    /// cannot hold every block with the copies' bound and the state: it
    /// could never be promoted.
    pub fn hydrate(&mut self, rate: u64) -> Result<Hydrating, String> {
        let Some(cache) = &self.cache else {
            self.hydrate.on = true;
            self.hydrate.promoted = true;
            self.hydrate.rate = rate;
            self.hydrate.state = HydrateState::Promoted;
            return Ok(Hydrating::Complete);
        };
        if let Some(bound) = cache.bound {
            let needed = self.whole_volume_bytes();
            if bound.bytes < needed && !self.hydrate.mutants.has(HydrateMutants::BOUND_UNCHECKED) {
                return Err(format!(
                    "the bound {} cannot hold every block of the volume: hydrating it needs {} \
                     bytes (its {} blocks in whole chunks, the copies' bound and the state), so \
                     it could never be promoted to complete, and eviction is off while it \
                     hydrates",
                    bound.bytes,
                    needed,
                    self.geometry.size_bytes() / BLOCK_SIZE,
                ));
            }
        }
        self.hydrate.on = true;
        self.hydrate.rate = rate;
        self.hydrate.budget = HYDRATE_FETCH_BLOCKS * BLOCK_SIZE;
        self.hydrate.state = HydrateState::Running;
        Ok(Hydrating::Begun)
    }

    /// N3's count of the volume with every block present: its chunks
    /// whole, the copies' bound (or the copies' length, where more) and
    /// the state.
    pub(crate) fn whole_volume_bytes(&self) -> u64 {
        let state = self.used_by_kind().map_or(0, |(_, _, state)| state);
        super::bound::whole_volume_bytes(self.geometry.size_bytes(), self.copies_len, state)
    }

    /// The free bytes `rebase --keep-local` needs before it fetches every
    /// absent block (M3.10, K1), as this store counts them, with
    /// `allocated` the image's allocated bytes: the same figure the
    /// command computes offline ([`super::rebase::keep_space`]), which a
    /// test holds equal to this one.
    #[cfg(test)]
    pub(crate) fn keep_free_needed(&self, allocated: u64) -> u64 {
        super::bound::keep_free_needed(self.whole_volume_bytes(), allocated, self.reserve())
    }

    /// The free bytes the walk leaves the foreground above the reserve:
    /// the reserve again, and at least [`HYDRATE_HEADROOM`]. The walk is
    /// held while the file system's free bytes are under the reserve
    /// and this.
    pub fn hydrate_headroom(&self) -> u64 {
        self.reserve().max(HYDRATE_HEADROOM)
    }

    /// Whether hydration goes on: asked for, not promoted nor stopped,
    /// and the volume not failed. `serve` turns the queue's thread once
    /// a second while it does.
    pub fn hydrating(&self) -> bool {
        self.hydrate.on && !self.hydrate.promoted && !self.hydrate.stopped && !self.failed
    }

    /// A turn of hydration at `now`, on the queue's thread: the budget
    /// refilled, the state found, the promotion where every block is
    /// present, or the walk's next fetches begun. Nothing waits. Whether
    /// hydration goes on ([`InPlace::hydrating`]).
    pub fn hydrate_turn(&mut self, now: Instant) -> bool {
        if !self.hydrating() || self.cache.is_none() {
            return false;
        }
        self.refill(now);
        let state = self.hydrate_held(now).map_or_else(
            || {
                if self.hydrate_waits(now) {
                    HydrateState::Waiting
                } else {
                    HydrateState::Running
                }
            },
            HydrateState::Held,
        );
        self.hydrate.state = state;
        if self.hydrate.mutants.has(HydrateMutants::PROMOTES_EARLY) && self.hydrate.walked {
            // The defect: promoted once the walk has been round, with
            // its fetches under way and blocks absent.
            self.promote();
            return self.hydrating();
        }
        if self.ready_to_promote() {
            self.promote_when_synced();
            return self.hydrating();
        }
        let foreground = self
            .cache
            .as_ref()
            .is_some_and(|cache| !cache.reads.is_empty())
            || !self.deferred.is_empty();
        let blocked = matches!(state, HydrateState::Held(_))
            && !self.hydrate.mutants.has(HydrateMutants::IGNORES_HOLDS);
        let waits_retry = self.hydrate.retry_at.is_some_and(|at| now < at);
        if blocked
            || waits_retry
            || (foreground && !self.hydrate.mutants.has(HydrateMutants::IGNORES_FOREGROUND))
        {
            return true;
        }
        self.hydrate.retry_at = None;
        while self.hydrate.fetching.len() < HYDRATE_IN_FLIGHT {
            let Some((first, count)) = self.next_absent_run() else {
                break;
            };
            let bytes = count * BLOCK_SIZE;
            let unlimited =
                self.hydrate.rate == 0 || self.hydrate.mutants.has(HydrateMutants::RATE_IGNORED);
            if !unlimited && self.hydrate.budget < bytes {
                // Looked at again at the next turn, from the same block.
                self.hydrate.cursor = first;
                break;
            }
            self.hydrate.budget = self.hydrate.budget.saturating_sub(bytes);
            self.begin_hydration_fetch(first, count, now);
        }
        true
    }

    /// Refill the budget by the time since the last turn, up to a
    /// second's worth or one fetch, whichever is more.
    fn refill(&mut self, now: Instant) {
        let h = &mut self.hydrate;
        if let Some(last) = h.last {
            let elapsed = now.saturating_duration_since(last);
            let earned = (u128::from(h.rate) * elapsed.as_nanos() / 1_000_000_000) as u64;
            let cap = h.rate.max(HYDRATE_FETCH_BLOCKS * BLOCK_SIZE);
            h.budget = h.budget.saturating_add(earned).min(cap);
        }
        h.last = Some(now);
    }

    /// What holds the walk at `now`, if anything: a held write's hold
    /// (and the word `enospc` while latched), a fill of its own that met
    /// ENOSPC within [`HYDRATE_RETRY`], or the free space under the
    /// reserve and the headroom, read now.
    fn hydrate_held(&mut self, now: Instant) -> Option<Hold> {
        if let Some(hold) = self.space_figures().hold {
            return Some(hold);
        }
        if self
            .hydrate
            .no_room_at
            .is_some_and(|at| now.saturating_duration_since(at) < HYDRATE_RETRY)
        {
            return Some(Hold::Enospc);
        }
        let free = self.read_free_space()?;
        let floor = self.reserve().saturating_add(self.hydrate_headroom());
        (free < floor && !self.hydrate.mutants.has(HydrateMutants::IGNORES_FREE_SPACE))
            .then_some(Hold::FreeSpace)
    }

    /// Whether the walk waits for object storage at `now`: one of its
    /// fetches is under way for [`HYDRATE_WAITS`] or more, or one ended
    /// with an error and the walk has not begun again.
    fn hydrate_waits(&self, now: Instant) -> bool {
        if self.hydrate.mutants.has(HydrateMutants::WAIT_UNSHOWN) {
            return false;
        }
        self.hydrate.retry_at.is_some_and(|at| now < at)
            || self
                .hydrate
                .fetching
                .values()
                .any(|&(_, begun)| now.saturating_duration_since(begun) >= HYDRATE_WAITS)
    }

    /// The next absent run the walk fetches, from its cursor, round the
    /// volume once at most and [`SCAN_CHUNKS`] chunks at most a turn: a
    /// run of absent blocks no fetch covers and no write on the threads
    /// is writing, [`HYDRATE_FETCH_BLOCKS`] at most. The cursor moves
    /// past it.
    fn next_absent_run(&mut self) -> Option<(u64, u64)> {
        let total = self.geometry.size_bytes() / BLOCK_SIZE;
        let writing = self.writing_blocks();
        let skips = self.hydrate.mutants.has(HydrateMutants::SKIPS_A_BLOCK);
        let cache = self.cache.as_ref()?;
        let busy = |b: u64| writing.iter().any(|&(lo, hi)| lo <= b && b < hi);
        let free = |b: u64| !cache.fetched(b, 1) && !busy(b);
        let mut scanned = 0;
        while scanned < SCAN_CHUNKS * CHUNK_BLOCKS {
            if self.hydrate.cursor >= total {
                self.hydrate.cursor = 0;
                self.hydrate.walked = true;
            }
            let from = self.hydrate.cursor;
            let to = ((from / CHUNK_BLOCKS + 1) * CHUNK_BLOCKS).min(total);
            for (first, count, present) in cache.map.runs(from, to - from) {
                if present {
                    continue;
                }
                let end = first + count;
                let Some(start) = (first..end).find(|&b| free(b)) else {
                    continue;
                };
                let mut stop = start + 1;
                while stop < end && stop - start < HYDRATE_FETCH_BLOCKS && free(stop) {
                    stop += 1;
                }
                self.hydrate.cursor = stop;
                if skips {
                    // The defect: the run's first block is passed over.
                    if stop - start == 1 {
                        continue;
                    }
                    return Some((start + 1, stop - start - 1));
                }
                return Some((start, stop - start));
            }
            scanned += to - from;
            self.hydrate.cursor = to;
            if to >= total {
                self.hydrate.walked = true;
            }
        }
        None
    }

    /// Begin a fetch of the walk's of `count` blocks from `first`, at
    /// `now`: through the fetch every read takes, under way among its
    /// fetches (so that no read asks for its blocks again and eviction
    /// takes no chunk under it), and none of it read-ahead.
    fn begin_hydration_fetch(&mut self, first: u64, count: u64, now: Instant) {
        let counted = !self
            .more
            .has(super::MoreMutants::FETCHING_LEAVES_OUT_THE_WALK);
        let Some(cache) = &mut self.cache else {
            return;
        };
        cache.begin_own_fetch(first, count, counted);
        self.hydrate.fetching.insert(first, (count, now));
        self.hydrate.fetched += count;
    }

    /// Whether `first` begins a fetch of the walk's under way; it is
    /// taken off the walk's fetches, its end being taken now.
    pub(super) fn hydration_fetch_ended(&mut self, first: u64) -> bool {
        self.hydrate.fetching.remove(&first).is_some()
    }

    /// Whether the fetch of the walk's that ended now is passed through
    /// rather than filled: never, but under the defect while a scrub is.
    pub(super) fn hydration_passes(&self) -> bool {
        self.hydrate.mutants.has(HydrateMutants::SCRUB_PASSES)
            && self.scrub_passed_through() == Some(true)
    }

    /// The fetch of the walk's of `count` blocks from `first` has ended
    /// with `data`: its blocks filled where still absent, as a read's
    /// fetch is. A fill that meets ENOSPC holds the walk for
    /// [`HYDRATE_RETRY`] and passes the content through to any read
    /// that waits for it, as a read's fill does.
    pub(super) fn hydration_filled(&mut self, first: u64, count: u64, data: Buf) {
        let before = self.present_count();
        if self
            .hydrate
            .mutants
            .has(HydrateMutants::MARKS_WITHOUT_WRITING)
        {
            // The defect: marked, and nothing written.
            let _ = self.mark_present(first * BLOCK_SIZE, count * BLOCK_SIZE);
        } else if self
            .fill_from(first, count, &data, self.hydrate.overwrites())
            .is_err()
        {
            self.hydrate.no_room_at = Some(self.hydrate_now());
            let after = self.present_count();
            self.hydrate.filled += after.saturating_sub(before);
            return self.pass_at_enospc(first, count, data);
        }
        let after = self.present_count();
        self.hydrate.filled += after.saturating_sub(before);
    }

    /// The fetch of the walk's that ended with an error: the walk begins
    /// again after [`HYDRATE_RETRY`].
    pub(super) fn hydration_failed(&mut self) {
        self.hydrate.retry_at = Some(self.hydrate_now() + HYDRATE_RETRY);
    }

    /// Now, on the walk's clock: the last turn's time (the turns come at
    /// least once a second while the walk is under way).
    fn hydrate_now(&self) -> Instant {
        self.hydrate.last.unwrap_or_else(Instant::now)
    }

    /// Blocks present now.
    fn present_count(&self) -> u64 {
        self.cache.as_ref().map_or(0, |cache| cache.map.figures().0)
    }

    /// Whether the promotion may come: every block present and none of
    /// the walk's fetches under way.
    fn ready_to_promote(&self) -> bool {
        let total = self.geometry.size_bytes() / BLOCK_SIZE;
        self.present_count() == total && self.hydrate.fetching.is_empty()
    }

    /// The promotion's first step: nothing while a held cut counts the
    /// whole volume ("The cuts across it" in the module docs); where a
    /// mark is tentative, a sync of the image that covers it is begun (as
    /// a flush's, covering none), and the promotion waits for its end and
    /// the map's; once nothing is tentative and no sync of the image or
    /// the map is under way, the promotion itself ([`InPlace::promote`]).
    fn promote_when_synced(&mut self) {
        if self.waits_for_a_whole_cut() {
            return;
        }
        let Some(cache) = &self.cache else {
            return;
        };
        let tentative =
            cache.map.has_tentative() && !self.hydrate.mutants.has(HydrateMutants::NO_IMAGE_SYNC);
        let idle = self.syncing.is_none() && cache.file_idle();
        if !idle {
            return;
        }
        if tentative {
            self.begin_sync(Vec::new());
            return;
        }
        if let Some(state) = &mut self.state {
            if !self.hydrate.mutants.has(HydrateMutants::OPEN_WHOLE_LEFT) {
                state.hold_every_block_if_whole();
            }
            if !self.hydrate.mutants.has(HydrateMutants::UNVOUCHED) {
                state.vouch_whole_cuts(true);
            }
        }
        self.promote();
    }

    /// Whether the promotion waits for a held cut that counts the whole
    /// volume: said in a line at the first turn it does.
    fn waits_for_a_whole_cut(&mut self) -> bool {
        let Some(number) = self.state.as_ref().and_then(|state| state.whole_held()) else {
            return false;
        };
        if self
            .hydrate
            .mutants
            .has(HydrateMutants::PROMOTES_OVER_WHOLE_CUT)
        {
            return false;
        }
        if !self.hydrate.wait_said {
            self.hydrate.wait_said = true;
            self.space.say(format!(
                "every block is local; the promotion to complete waits for held cut {number}, \
                 which counts the whole volume and was begun while blocks were absent, to be \
                 committed in object storage. Until then the volume is served on as a cache \
                 volume, with no block fetched and none evicted"
            ));
        }
        true
    }

    /// Rewrite the volume file as `complete`, then remove the map: see
    /// "The promotion" in the module docs. A failure stops it,
    /// with a line, and the volume is served on as `cache`.
    fn promote(&mut self) {
        match self.promote_steps() {
            Ok(()) => {
                self.hydrate.promoted = true;
                self.hydrate.state = HydrateState::Promoted;
                self.space.say(
                    "the volume is promoted: every block is local, the volume file says complete \
                     and present.map is removed; from the next start it is served as a \
                     complete volume, and until then no block is fetched and none evicted"
                        .to_string(),
                );
            }
            Err(e) => {
                self.hydrate.stopped = true;
                self.hydrate.state = HydrateState::Stopped;
                self.space.say(format!(
                    "the promotion to complete stopped: {e}. Every block is local and the \
                     volume is served on as a cache volume; a start finds it cache or complete, \
                     whole either way, and --hydrate promotes it again"
                ));
            }
        }
    }

    /// The promotion's procedure, each step's kill point after it.
    fn promote_steps(&mut self) -> io::Result<()> {
        let m = self.hydrate.mutants;
        let volume = Volume::read(&self.dir).map_err(|e| io::Error::other(e.to_string()))?;
        if volume.policy != Policy::Cache || volume.identity != self.identity {
            return Err(io::Error::other(
                "the volume file no longer names this cache volume",
            ));
        }
        let promoted = Volume {
            policy: Policy::Complete,
            bound: None,
            ..volume
        };
        if m.has(HydrateMutants::MAP_REMOVED_FIRST) {
            // The defect: the map goes before the file says complete.
            self.dir.remove(PRESENT_NAME)?;
        }
        match self.dir.remove(VOLUME_NEW_NAME) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let mut file = self.dir.create(VOLUME_NEW_NAME)?;
        file.write_at(0, &promoted.encode())?;
        if !m.has(HydrateMutants::POLICY_UNSYNCED) {
            file.sync()?;
        }
        drop(file);
        self.hydrate.kill.reached(PromotePoint::New);
        self.dir.rename(VOLUME_NEW_NAME, VOLUME_NAME)?;
        self.hydrate.kill.reached(PromotePoint::Rename);
        if m.has(HydrateMutants::RENAME_UNSYNCED) {
            // The defect: the map goes before the policy is durable.
            self.dir.remove(PRESENT_NAME)?;
        }
        self.dir.sync()?;
        self.hydrate.kill.reached(PromotePoint::Sync);
        if !m.has(HydrateMutants::MAP_REMOVED_FIRST) && !m.has(HydrateMutants::RENAME_UNSYNCED) {
            self.dir.remove(PRESENT_NAME)?;
            self.dir.sync()?;
        }
        self.hydrate.kill.reached(PromotePoint::Remove);
        Ok(())
    }

    /// Hydration's figures, for the status.
    pub fn hydrate_figures(&self) -> HydrateFigures {
        let total = self.geometry.size_bytes() / BLOCK_SIZE;
        let hydrated = if self.cache.is_some() {
            self.present_count()
        } else if self.hydrate.on {
            total
        } else {
            0
        };
        HydrateFigures {
            state: self.hydrate.state,
            rate: self.hydrate.rate,
            hydrated,
            total: if self.hydrate.on { total } else { 0 },
            fetched: self.hydrate.fetched,
            filled: self.hydrate.filled,
        }
    }

    /// The test build's kill point of the promotion (`serve
    /// --kill-at-promote STEP`): `die` is called once `point` is reached.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn kill_at_promote(&mut self, point: PromotePoint, die: PromoteDie) {
        self.hydrate.kill.armed = Some((point, Some(die)));
    }

    /// The kill point armed.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn kill_at_promote_armed(&self) -> Option<PromotePoint> {
        self.hydrate.kill.armed.as_ref().map(|&(point, _)| point)
    }

    /// Plant `mutants` of hydration, for the tests.
    #[cfg(test)]
    pub(crate) fn plant_hydration(&mut self, mutants: u32) {
        self.hydrate.mutants = HydrateMutants(mutants);
    }
}
