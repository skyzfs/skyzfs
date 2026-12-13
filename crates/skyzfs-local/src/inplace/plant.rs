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
//! Each plant sets bits of its own, so that plants compose: `serve
//! --plant` may be given more than once, and each plant then does what
//! it does alone (`tests/evict.rs`, `the_plants_*_compose`). `skyzfsd`
//! refuses the pairs where the second would change nothing: `hold-error`
//! with `no-wake` (no write is ever held) and `no-evict` with
//! `punch-first` (no eviction runs).

use std::time::{Duration, Instant};

use super::evict::EvictMutants;
use super::hydrate::HydrateMutants;
use super::{InPlace, Mutants};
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
        }
    }

    /// The plant named `name`.
    pub fn named(name: &str) -> Option<Plant> {
        Plant::ALL
            .into_iter()
            .chain(Plant::HYDRATION)
            .find(|plant| plant.name() == name)
    }

    /// Whether the plant changes only a `cache` volume: it has nothing
    /// to change on a `complete` one.
    pub fn cache_only(self) -> bool {
        !matches!(self, Plant::HoldError | Plant::NoWake)
    }

    /// Whether the plant is one of hydration's ([`Plant::HYDRATION`]):
    /// it changes only a volume served with `--hydrate`.
    pub fn hydration(self) -> bool {
        Plant::HYDRATION.contains(&self)
    }

    /// Its bits: the store's defects, eviction's and hydration's.
    pub(crate) fn bits(self) -> (u128, u64, u32) {
        match self {
            Plant::HoldError => (Mutants::HOLD_FAILS, 0, 0),
            Plant::NoFallback => (0, EvictMutants::NO_FALLBACK, 0),
            Plant::NoEvict => (0, EvictMutants::NO_PASS, 0),
            Plant::NoWake => (Mutants::HELD_WOKEN_BY_TIMER_ONLY, 0, 0),
            Plant::PunchFirst => (0, EvictMutants::PUNCH_BEFORE_PAGES, 0),
            Plant::PromoteMapFirst => (0, 0, HydrateMutants::MAP_REMOVED_FIRST),
            Plant::HydrateEvicts => (0, 0, HydrateMutants::EVICTS),
            Plant::HydrateOverwrites => (0, 0, HydrateMutants::OVERWRITES),
        }
    }
}

impl<D: Dir> InPlace<D> {
    /// Plant `plant` (`serve --plant NAME`), from now on until the store
    /// is dropped: see the documentation of `inplace/plant.rs`. False, and nothing planted, where it would
    /// change nothing: a plant of a `cache` volume on a `complete` one.
    pub fn plant(&mut self, plant: Plant) -> bool {
        let (store, eviction, hydration) = plant.bits();
        if eviction != 0 || hydration != 0 {
            let Some(cache) = &mut self.cache else {
                return false;
            };
            cache.clock.mutants.0 |= eviction;
        }
        self.hydrate.mutants.0 |= hydration;
        self.mutants.0 |= store;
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
    /// [`Plant::HYDRATION`]'s.
    pub fn planted(&self) -> Vec<Plant> {
        let eviction = self
            .cache
            .as_ref()
            .map_or(EvictMutants::default(), |cache| cache.clock.mutants);
        let hydration = self.hydrate.mutants;
        Plant::ALL
            .into_iter()
            .chain(Plant::HYDRATION)
            .filter(|plant| {
                let (store, evict, hydrate) = plant.bits();
                (store != 0 && self.mutants.has(store))
                    || (evict != 0 && eviction.has(evict))
                    || (hydrate != 0 && hydration.has(hydrate))
            })
            .collect()
    }
}
