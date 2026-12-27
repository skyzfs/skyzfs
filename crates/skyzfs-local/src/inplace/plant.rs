//! The test build's plants (M3.8, step 4c): `skyzfsd serve --plant
//! NAME` changes one rule of the holds or of eviction, so that a rig
//! can show that its check catches the change. Each plant sets one or
//! more of the store's planted defects (`Mutants`, `EvictMutants`),
//! which the tests plant the same way; this module
//! only names them. In a default build it is absent: nothing can set
//! them, and the store's checks of them read bits that are always 0.
//!
//! - `hold-error`: a write that a hold would take (the bound's, free
//!   space's or ENOSPC's) fails instead, with the volume, as an ENOSPC
//!   did before step 3 (`Mutants::HOLD_FAILS`).
//! - `no-fallback`: no write goes past the bound: a write of the
//!   fallback (check 4.2, a volume that holds no cuts, and a write with
//!   eviction not allowed and no check of the uploader to come) is held
//!   by the bound instead, and `cache_past_bound` stays 0
//!   (`EvictMutants::NO_FALLBACK`). A `cache` volume only.
//! - `no-evict`: no pass of eviction ever starts
//!   (`EvictMutants::NO_PASS`). A `cache` volume only.
//! - `no-wake`: the held writes are run again by the free-space timer
//!   only, once a second while one is held: never by a release, an
//!   `allow_cache_eviction(true)`, an `uploader_check_pending(false)` or
//!   a pass's punch
//!   (`Mutants::HELD_WOKEN_BY_TIMER_ONLY`). A held write still wakes a
//!   pass, and the timer's turn still runs one. The timer's turn runs
//!   the held writes only once [`NO_WAKE_WAIT`] (600 ms) has passed
//!   since the last `allow_cache_eviction(true)`, so that a rig's check
//!   that the allow lets a held write go at once, which looks every
//!   100 to 200 ms for 200 ms from the first status showing `allowed`
//!   (written up to about 100 ms after the allow), never takes the timer's run for the allow's.
//! - `punch-first`: an eviction punches its chunks before the map's
//!   pages are written and synced (N1's order broken), so that a kill
//!   at `--kill-at-evict punch:N` leaves the chunk present in the map
//!   and punched in the image: a block reads as zeros
//!   (`EvictMutants::PUNCH_BEFORE_PAGES`). A `cache` volume only. With
//!   it the kill points come as `mark`, the punches, `page`, `sync`.
//!
//! `skyzfsd serve` also refuses the three of a `cache` volume on one
//! whose file records no bound: no pass runs there and no write is held
//! by a bound, so they would change nothing. `hold-error` and `no-wake`
//! are taken there: the free-space and ENOSPC holds, and a release's
//! run of the held writes, are there with no bound.
//!
//! Three more break a rule of hydration (M3.7, `hydrate.rs`), each on
//! a `cache` volume served with `--hydrate` only:
//!
//! - `promote-map-first`: the promotion removes `present.map` before it
//!   writes the volume file that says `complete`
//!   (`HydrateMutants::MAP_REMOVED_FIRST`), so that `--kill-at-promote
//!   new` leaves a `cache` volume with no map, which no start serves.
//! - `hydrate-evicts`: eviction runs while the volume hydrates and
//!   after its promotion (`HydrateMutants::EVICTS`); a bounded volume
//!   only.
//! - `hydrate-overwrites`: the fill of a fetch of the walk's goes over
//!   the blocks a write reached while it was under way
//!   (`HydrateMutants::OVERWRITES`): the write's data is lost (R5).
//!
//! They are in [`Plant::HYDRATION`], apart from [`Plant::ALL`].
//!
//! Seven more break a rule of discard tracking (M4.2,
//! `state/discard.rs`), each on a `complete` volume (a `cache` volume
//! notes no discard, and they would change nothing there):
//!
//! - `discard-keeps-on-write`: a write or a write-zeroes does not clear
//!   its blocks' discard bits: a cut carries zeros for data written
//!   after a discard (`MoreMutants::DISCARD_KEEPS_ON_WRITE`).
//! - `give-no-mask`: a heir takes a donor's discard bits whole, not
//!   masked by its own changed blocks (`MoreMutants::GIVE_NO_MASK`).
//! - `d-not-cleared-at-let-go`: a map let go keeps its discard bits,
//!   and the next freeze's open map carries them
//!   (`MoreMutants::D_NOT_CLEARED_AT_LET_GO`).
//! - `d-by-c-summary`: the plane's clearing and moving walk the changed
//!   blocks' summary (`MoreMutants::D_BY_C_SUMMARY`).
//! - `rewind-keeps-d`: a rewind keeps every discard bit
//!   (`MoreMutants::REWIND_KEEPS_D`).
//! - `rewind-not-whole`: a rewind clears the discard bits and marks
//!   nothing whole (`MoreMutants::REWIND_NOT_WHOLE`).
//! - `no-rewind-start-check`: the start does not check whether its
//!   newest cut follows a rewind (`MoreMutants::NO_REWIND_START_CHECK`).
//!   The start's: planted before it (`Opened::plant_at_start`),
//!   and refused by [`InPlace::plant`], which comes after.
//!
//! They are in [`Plant::DISCARD`].
//!
//! One turns off the check of the pool's imports by what they read
//! (`imports.rs`), on any volume that holds cuts:
//!
//! - `no-import-check`: a rewind is known by the groups' numbers alone, as
//!   before that check, so one of a single group is not seen
//!   (`ImportMutants::UNJUDGED`).
//!
//! It is [`Plant::IMPORTS`].
//!
//! Each plant sets bits of its own, so that plants compose: `serve
//! --plant` may be given more than once, and each plant then does what
//! it does alone (`tests/evict.rs`, `the_plants_*_compose`). `skyzfsd`
//! refuses the pairs where the second would change nothing: `hold-error`
//! with `no-wake` (no write is ever held) and `no-evict` with
//! `punch-first` (no eviction runs).

use std::time::{Duration, Instant};

use super::evict::EvictMutants;
use super::hydrate::HydrateMutants;
use super::imports::ImportMutants;
use super::{InPlace, MoreMutants, Mutants};
use crate::io::Dir;

/// How long the plant `no-wake`'s timer waits after an
/// `allow_cache_eviction(true)` before it runs the held writes again.
pub(super) const NO_WAKE_WAIT: Duration = Duration::from_millis(600);

/// A plant of `serve --plant NAME`: see the documentation of
/// `inplace/plant.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plant {
    /// `hold-error`: a hold replaced by a failure.
    HoldError,
    /// `no-fallback`: no write past the bound.
    NoFallback,
    /// `no-evict`: no pass.
    NoEvict,
    /// `no-wake`: the held writes run again by the timer only.
    NoWake,
    /// `punch-first`: the punches before the map's pages and sync.
    PunchFirst,
    /// `promote-map-first`: the map removed before the volume file
    /// says `complete`.
    PromoteMapFirst,
    /// `hydrate-evicts`: eviction runs while the volume hydrates.
    HydrateEvicts,
    /// `hydrate-overwrites`: the walk's fill goes over a newer write.
    HydrateOverwrites,
    /// `discard-keeps-on-write`: a write does not clear a discard.
    DiscardKeepsOnWrite,
    /// `give-no-mask`: a heir takes a donor's discards whole.
    GiveNoMask,
    /// `d-not-cleared-at-let-go`: a map let go keeps its discards.
    DNotClearedAtLetGo,
    /// `d-by-c-summary`: the discards walked by the changed blocks'
    /// summary.
    DByCSummary,
    /// `rewind-keeps-d`: a rewind keeps the discards.
    RewindKeepsD,
    /// `rewind-not-whole`: a rewind marks nothing whole.
    RewindNotWhole,
    /// `no-rewind-start-check`: no rewind check at the start.
    NoRewindStartCheck,
    /// `no-import-check`: no import is judged by what it reads.
    NoImportCheck,
}

impl Plant {
    /// Every plant, in the order `serve --plant` names them.
    pub const ALL: [Plant; 5] = [
        Plant::HoldError,
        Plant::NoFallback,
        Plant::NoEvict,
        Plant::NoWake,
        Plant::PunchFirst,
    ];

    /// The plants of hydration (M3.7), in the order `serve --plant`
    /// names them.
    pub const HYDRATION: [Plant; 3] = [
        Plant::PromoteMapFirst,
        Plant::HydrateEvicts,
        Plant::HydrateOverwrites,
    ];

    /// The plants of discard tracking (M4.2), in the order `serve
    /// --plant` names them.
    pub const DISCARD: [Plant; 7] = [
        Plant::DiscardKeepsOnWrite,
        Plant::GiveNoMask,
        Plant::DNotClearedAtLetGo,
        Plant::DByCSummary,
        Plant::RewindKeepsD,
        Plant::RewindNotWhole,
        Plant::NoRewindStartCheck,
    ];

    /// The plant of the check of the pool's imports.
    pub const IMPORTS: [Plant; 1] = [Plant::NoImportCheck];

    /// The plant's name, as `serve --plant` takes it.
    pub fn name(self) -> &'static str {
        match self {
            Plant::HoldError => "hold-error",
            Plant::NoFallback => "no-fallback",
            Plant::NoEvict => "no-evict",
            Plant::NoWake => "no-wake",
            Plant::PunchFirst => "punch-first",
            Plant::PromoteMapFirst => "promote-map-first",
            Plant::HydrateEvicts => "hydrate-evicts",
            Plant::HydrateOverwrites => "hydrate-overwrites",
            Plant::DiscardKeepsOnWrite => "discard-keeps-on-write",
            Plant::GiveNoMask => "give-no-mask",
            Plant::DNotClearedAtLetGo => "d-not-cleared-at-let-go",
            Plant::DByCSummary => "d-by-c-summary",
            Plant::RewindKeepsD => "rewind-keeps-d",
            Plant::RewindNotWhole => "rewind-not-whole",
            Plant::NoRewindStartCheck => "no-rewind-start-check",
            Plant::NoImportCheck => "no-import-check",
        }
    }

    /// The plant named `name`.
    pub fn named(name: &str) -> Option<Plant> {
        Plant::ALL
            .into_iter()
            .chain(Plant::HYDRATION)
            .chain(Plant::DISCARD)
            .chain(Plant::IMPORTS)
            .find(|plant| plant.name() == name)
    }

    /// Whether the plant changes only a `cache` volume: it has nothing
    /// to change on a `complete` one.
    pub fn cache_only(self) -> bool {
        !matches!(
            self,
            Plant::HoldError | Plant::NoWake | Plant::NoImportCheck
        ) && !self.discard()
    }

    /// Whether the plant is one of discard tracking's
    /// ([`Plant::DISCARD`]): it changes only a `complete` volume that
    /// holds cuts.
    pub fn discard(self) -> bool {
        Plant::DISCARD.contains(&self)
    }

    /// Whether the plant's rule is the start's: it is planted before the
    /// start (`Opened::plant_at_start`).
    pub fn at_start(self) -> bool {
        self == Plant::NoRewindStartCheck
    }

    /// Whether the plant is one of hydration's ([`Plant::HYDRATION`]):
    /// it changes only a volume served with `--hydrate`.
    pub fn hydration(self) -> bool {
        Plant::HYDRATION.contains(&self)
    }

    /// Its bits: the store's defects, eviction's, hydration's, and the
    /// more of [`MoreMutants`] (discard tracking's). `no-import-check` has
    /// none here: its bits are the import check's own.
    pub(crate) fn bits(self) -> (u128, u64, u32, u32) {
        match self {
            Plant::HoldError => (Mutants::HOLD_FAILS, 0, 0, 0),
            Plant::NoFallback => (0, EvictMutants::NO_FALLBACK, 0, 0),
            Plant::NoEvict => (0, EvictMutants::NO_PASS, 0, 0),
            Plant::NoWake => (Mutants::HELD_WOKEN_BY_TIMER_ONLY, 0, 0, 0),
            Plant::PunchFirst => (0, EvictMutants::PUNCH_BEFORE_PAGES, 0, 0),
            Plant::PromoteMapFirst => (0, 0, HydrateMutants::MAP_REMOVED_FIRST, 0),
            Plant::HydrateEvicts => (0, 0, HydrateMutants::EVICTS, 0),
            Plant::HydrateOverwrites => (0, 0, HydrateMutants::OVERWRITES, 0),
            Plant::DiscardKeepsOnWrite => (0, 0, 0, MoreMutants::DISCARD_KEEPS_ON_WRITE),
            Plant::GiveNoMask => (0, 0, 0, MoreMutants::GIVE_NO_MASK),
            Plant::DNotClearedAtLetGo => (0, 0, 0, MoreMutants::D_NOT_CLEARED_AT_LET_GO),
            Plant::DByCSummary => (0, 0, 0, MoreMutants::D_BY_C_SUMMARY),
            Plant::RewindKeepsD => (0, 0, 0, MoreMutants::REWIND_KEEPS_D),
            Plant::RewindNotWhole => (0, 0, 0, MoreMutants::REWIND_NOT_WHOLE),
            Plant::NoRewindStartCheck => (0, 0, 0, MoreMutants::NO_REWIND_START_CHECK),
            Plant::NoImportCheck => (0, 0, 0, 0),
        }
    }
}

impl<D: Dir> InPlace<D> {
    /// Plant `plant` (`serve --plant NAME`), from now on until the store
    /// is dropped: see the documentation of `inplace/plant.rs`. False, and nothing planted, where it would
    /// change nothing: a plant of a `cache` volume on a `complete` one,
    /// one of discard tracking's on a volume that notes no discard (a
    /// `cache` one, or one that holds no cuts), `no-import-check` on one
    /// that holds no cuts, and the start's
    /// (`no-rewind-start-check`), which comes too late here.
    pub fn plant(&mut self, plant: Plant) -> bool {
        let (store, eviction, hydration, more) = plant.bits();
        if plant.at_start() {
            return false;
        }
        if plant.discard() && (!self.discards_on || self.state.is_none()) {
            return false;
        }
        if plant == Plant::NoImportCheck {
            let on = self.state.is_some();
            if on {
                self.plant_imports(ImportMutants::UNJUDGED);
            }
            return on;
        }
        if eviction != 0 || hydration != 0 {
            let Some(cache) = &mut self.cache else {
                return false;
            };
            cache.clock.mutants.0 |= eviction;
        }
        self.hydrate.mutants.0 |= hydration;
        self.mutants.0 |= store;
        if more != 0 {
            self.more.0 |= more;
            if let Some(state) = &mut self.state {
                state.plant_more(self.more);
            }
        }
        true
    }

    /// An `allow_cache_eviction(true)` at `now`: recorded under the
    /// plant `no-wake`, for [`InPlace::no_wake_waits`]; nothing without
    /// it.
    pub(super) fn no_wake_allowed(&mut self, now: Instant) {
        if self.mutants.has(Mutants::HELD_WOKEN_BY_TIMER_ONLY) {
            self.no_wake_allowed_at = Some(now);
        }
    }

    /// Whether the timer's turn at `now` leaves the held writes as they
    /// are: under the plant `no-wake`, less than [`NO_WAKE_WAIT`] after
    /// the last `allow_cache_eviction(true)`. Never without the plant.
    pub(super) fn no_wake_waits(&self, now: Instant) -> bool {
        self.mutants.has(Mutants::HELD_WOKEN_BY_TIMER_ONLY)
            && self
                .no_wake_allowed_at
                .is_some_and(|at| now.saturating_duration_since(at) < NO_WAKE_WAIT)
    }

    /// The plants planted, in [`Plant::ALL`]'s order, then
    /// [`Plant::HYDRATION`]'s, [`Plant::DISCARD`]'s and
    /// [`Plant::IMPORTS`]'s.
    pub fn planted(&self) -> Vec<Plant> {
        let eviction = self
            .cache
            .as_ref()
            .map_or(EvictMutants::default(), |cache| cache.clock.mutants);
        let hydration = self.hydrate.mutants;
        Plant::ALL
            .into_iter()
            .chain(Plant::HYDRATION)
            .chain(Plant::DISCARD)
            .filter(|plant| {
                let (store, evict, hydrate, more) = plant.bits();
                (store != 0 && self.mutants.has(store))
                    || (evict != 0 && eviction.has(evict))
                    || (hydrate != 0 && hydration.has(hydrate))
                    || (more != 0 && self.more.has(more))
            })
            .chain(Plant::IMPORTS.into_iter().filter(|_| {
                let planted = self.cuts.imports.planted();
                planted.has(ImportMutants::UNJUDGED)
            }))
            .collect()
    }
}
