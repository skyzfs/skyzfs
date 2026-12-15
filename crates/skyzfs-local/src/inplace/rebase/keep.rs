//! `skyzfsd rebase --keep-local` (M3.10; the M3 notes' "M3.10 plan:
//! rebase --keep-local"): what a keep does to the volume's directory,
//! offline. The volume's content wins, whole: every block the cache never
//! held is fetched from the old base and written into the image, and the
//! present map is then given the approved head as its base, so that the
//! next serve's first cut (whole, the new state's) goes up as a child of
//! that head whose tree is exactly what this volume's pool holds.
//!
//! # The steps
//!
//! Each is a kill point ([`Point`]) and idempotent. R1 is
//! [`super::begin`], with a version 2 record that holds the start token
//! as R1 found it ([`super::Record::start`]).
//!
//! - **R2**: the header marked begun with the approved head and row,
//!   synced. A start refuses the volume from here (exit 13).
//! - **T**, before anything is fetched: a run id of this run's own, 16
//!   random bytes drawn anew and never all zeros (the header's
//!   `NO_BOOT` is the zero id), and every
//!   tentative mark whose header names another id dropped
//!   (`PresentMap::take_up`, which takes any 16-byte id), the slots'
//!   pages synced, then the header naming the run id synced. Only the
//!   marks of the run that finishes are ever trusted: a re-run, in this
//!   boot or another, has another id, and so never makes firm what an
//!   earlier run only marked, whatever that run's syncs did.
//! - **K2**: the walker ([`KEEP_IN_FLIGHT`] fetches of at most
//!   [`KEEP_FETCH_BLOCKS`] blocks in flight, through the fetch on the
//!   map's header base, the old base): each absent block's bytes are
//!   written into the image at its own offset, **always**, zeros too
//!   (an absent block's bytes in the image may be stale), and only once
//!   the write has returned are its blocks marked present, tentative, in
//!   memory and in the slots' pages, which are written and not synced.
//! - **F**, after every batch of `batch_bytes` fetched (1 GiB unless
//!   told) and once more after the last fetch has ended: the tentative
//!   marks are taken as they are **before** the image's sync begins
//!   (`PresentMap::firm_begin`), the image is synced, only the marks of
//!   that set are made firm, and the map's pages are written and synced.
//!   Fetches go on during the image's sync; a block they mark is made
//!   firm by the next F. Each F says `keep: batch N firm`.
//! - **K3's check, early**: after the last F and before R3, every block
//!   present and no mark tentative, else the keep stops with nothing
//!   written ([`KeepError::NotFirm`], exit 1) and R3 not begun, so that
//!   [`abort`] can still roll it back (the review of #285).
//! - **R3**: a new start token (never all zeros), `copies.img` removed,
//!   the directory synced. The held cuts are given up here, after the
//!   last F. Nothing after it is rolled back.
//! - **K3**: checked again first: every block present and no mark
//!   tentative, after this run's T and F, else the keep stops with nothing
//!   written
//!   ([`KeepError::NotFirm`], exit 1). Then one synced header write: base
//!   := the approved head, no pending cut, the mark rebased with the
//!   approved head and row.
//! - **R6'**: the record removed, the directory synced. No punch.
//!
//! A failed write or sync of the image, the map or the header ends the
//! run at once, and nothing more is written: ENOSPC as
//! [`KeepError::NoSpace`] (exit 18), any other as [`KeepError::Error`]
//! (exit 1); a fetch whose base cannot be read as
//! [`KeepError::OldBase`] (exit 17). The record and the begun mark stay;
//! the re-run goes on.
//!
//! # The abort ([`abort`])
//!
//! Before R3 only: where `volume.start` still holds the token the record
//! holds, R3 has not begun. The header is written back as version 3 with
//! the record's old base and pending cut, naming no boot (every tentative
//! mark then counts absent at the next start), synced; then the record
//! is removed and the directory synced. Nothing done before R3 is
//! irreversible: the blocks fetched are the old base's.

use std::collections::BTreeMap;
use std::io;
use std::ops::ControlFlow;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use skyzfs_blk::{Buf, BLOCK_SIZE};

use super::{Mode, Point, Record, Step, REBASE_NAME};
use crate::fetch::Fetch;
use crate::inplace::present::{Firming, PresentMap, RebaseMark};
use crate::inplace::{Mutants, COPIES_NAME};
use crate::io::{Dir, File, NotBegun};
use crate::store::HOME_NAME;
use crate::volume::{Policy, Volume};

/// The walker's fetches in flight at most: eight, as hydration's.
pub const KEEP_IN_FLIGHT: usize = crate::inplace::HYDRATE_IN_FLIGHT;

/// The most blocks one of the walker's fetches asks for: 256 KiB, as
/// hydration's.
pub const KEEP_FETCH_BLOCKS: u64 = crate::inplace::HYDRATE_FETCH_BLOCKS;

/// The bytes fetched between two F's unless told: 1 GiB.
pub const KEEP_BATCH: u64 = 1 << 30;

/// What a keep is told at each point it reaches: [`ControlFlow::Break`]
/// stops it there, as a death would (the tests' kill; the daemon's kills
/// itself).
pub type KeepReached<'a> = &'a mut dyn FnMut(Point) -> ControlFlow<()>;

/// A plant of `skyzfsd rebase --keep-local --plant NAME` (test build):
/// one rule of the keep broken on purpose, for a rig to show its check
/// catches it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plant {
    /// `keep-base-early`: K3's header (base := the approved head) is
    /// written right after T, before K2, whose fetches then read the
    /// approved head; K3's check is off too.
    BaseEarly,
    /// `keep-evict-early`: R3 keeps the intent map under the new start
    /// token, so the next start takes it up, with only the regions it
    /// names, instead of beginning a new state with every region named:
    /// eviction may then evict before the first cut commits.
    EvictEarly,
    /// `keep-copies-first`: R3 (the new token, the copies removed) comes
    /// before K2.
    CopiesFirst,
    /// `keep-no-slot-check`: K3 does not check that every block is
    /// present and firm.
    NoSlotCheck,
    /// `keep-no-refusal`: the command's free-space refusal (K1, exit 18)
    /// is not made (the daemon's: nothing in the store).
    NoRefusal,
}

impl Plant {
    /// Every plant.
    pub const ALL: [Plant; 5] = [
        Plant::BaseEarly,
        Plant::EvictEarly,
        Plant::CopiesFirst,
        Plant::NoSlotCheck,
        Plant::NoRefusal,
    ];

    /// Its name.
    pub fn name(self) -> &'static str {
        match self {
            Plant::BaseEarly => "keep-base-early",
            Plant::EvictEarly => "keep-evict-early",
            Plant::CopiesFirst => "keep-copies-first",
            Plant::NoSlotCheck => "keep-no-slot-check",
            Plant::NoRefusal => "keep-no-refusal",
        }
    }

    /// The plant named `name`.
    pub fn named(name: &str) -> Option<Plant> {
        Plant::ALL.into_iter().find(|plant| plant.name() == name)
    }

    #[cfg(any(test, feature = "test-hooks"))]
    fn bit(self) -> u16 {
        match self {
            Plant::BaseEarly => KeepMutants::BASE_EARLY,
            Plant::EvictEarly => KeepMutants::EVICT_EARLY,
            Plant::CopiesFirst => KeepMutants::COPIES_FIRST,
            Plant::NoSlotCheck => KeepMutants::NO_SLOT_CHECK,
            Plant::NoRefusal => 0,
        }
    }
}

/// Defects of the keep, for the tests that show each rule is tested.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct KeepMutants(pub(crate) u16);

impl KeepMutants {
    /// K3's header right after T, before K2; K3's check off.
    pub(crate) const BASE_EARLY: u16 = 1 << 0;
    /// R3 keeps the intent map under the new token.
    #[cfg_attr(not(any(test, feature = "test-hooks")), allow(dead_code))]
    pub(crate) const EVICT_EARLY: u16 = 1 << 1;
    /// R3 before K2.
    pub(crate) const COPIES_FIRST: u16 = 1 << 2;
    /// K3 does not check the slots.
    pub(crate) const NO_SLOT_CHECK: u16 = 1 << 3;
    /// The slots are not checked before R3, only at K3 (after R3, when
    /// the abort is refused).
    pub(crate) const NO_EARLY_CHECK: u16 = 1 << 10;
    /// T is skipped: the marks an earlier run left tentative stand.
    pub(crate) const NO_TAKE_UP: u16 = 1 << 4;
    /// T names the boot, not a fresh run id.
    pub(crate) const REUSED_RUN: u16 = 1 << 5;
    /// F only once every fetch has ended, not every batch.
    pub(crate) const NO_BATCH: u16 = 1 << 6;
    /// F takes the set of tentative marks after the image's sync.
    pub(crate) const FIRM_AFTER_SYNC: u16 = 1 << 7;
    /// F never runs: the marks are left tentative.
    pub(crate) const TENTATIVE: u16 = 1 << 8;
    /// The offline free-space figure leaves the copies' bound out.
    pub(crate) const SPACE_LEAVES_COPIES: u16 = 1 << 9;

    pub(crate) fn has(self, bit: u16) -> bool {
        self.0 & bit != 0
    }

    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn of(plants: &[Plant]) -> Self {
        Self(plants.iter().fold(0, |bits, plant| bits | plant.bit()))
    }
}

/// The free space a keep needs and finds (step K1), read offline
/// ([`keep_space`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Space {
    /// N3's count of the volume with every block present
    /// ([`crate::inplace::bound::whole_volume_bytes`]).
    pub whole: u64,
    /// The image's allocated bytes now (0 where the system cannot say).
    pub allocated: u64,
    /// The reserve, the floor of `zfs_dirty_data_max` (0 where unknown).
    pub reserve: u64,
    /// The free bytes needed
    /// ([`crate::inplace::bound::keep_free_needed`]).
    pub needed: u64,
    /// The file system's free bytes, where they can be read.
    pub found: Option<u64>,
}

impl Space {
    /// Whether the file system is short of the free bytes needed: never
    /// where they cannot be read.
    pub fn short(&self) -> bool {
        self.found.is_some_and(|found| found < self.needed)
    }
}

/// The free space a keep of the `cache` volume in `dir` needs and finds
/// (step K1; the plan's "K1's figure is the store's own threshold"),
/// read without opening the store: the volume's size, the copies'
/// bound (`default_bound`, or `copies.img`'s
/// length where more), the state's files' lengths (`present.map`,
/// `intent.map`, and the small files), less the image's allocated bytes,
/// plus the reserve (the floor of `dirty_data_max` as `serve` reads it
/// now, else as the volume file recorded it, else 0) and hydration's
/// headroom above it. Nothing is written.
pub fn keep_space<D: Dir>(
    dir: &D,
    volume: &Volume,
    dirty_data_max: Option<u64>,
) -> Result<Space, String> {
    keep_space_with(dir, volume, dirty_data_max, KeepMutants::default())
}

pub(crate) fn keep_space_with<D: Dir>(
    dir: &D,
    volume: &Volume,
    dirty_data_max: Option<u64>,
    mutants: KeepMutants,
) -> Result<Space, String> {
    use crate::inplace::bound::{floor, keep_free_needed, whole_volume_bytes, SMALL_FILES};
    let len = |name: &str| -> Result<u64, String> {
        match dir.open(name) {
            Ok(file) => file.len().map_err(|e| format!("{name}: {e}")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(0),
            Err(e) => Err(format!("{name}: {e}")),
        }
    };
    let copies = len(COPIES_NAME)?;
    let state = len(crate::inplace::PRESENT_NAME)?
        .saturating_add(len(crate::inplace::intent::INTENT_NAME)?)
        .saturating_add(SMALL_FILES);
    let mut whole = whole_volume_bytes(volume.size, copies, state);
    if mutants.has(KeepMutants::SPACE_LEAVES_COPIES) {
        // The defect: the copies' bound is left out.
        whole = whole.saturating_sub(crate::inplace::state::default_bound(volume.size).max(copies));
    }
    let home = dir
        .open(HOME_NAME)
        .map_err(|e| format!("{HOME_NAME}: {e}"))?;
    let allocated = home.allocated().unwrap_or(0);
    let reserve = dirty_data_max
        .or(volume.bound.map(|bound| bound.dirty_data_max))
        .map_or(0, floor);
    Ok(Space {
        whole,
        allocated,
        reserve,
        needed: keep_free_needed(whole, allocated, reserve),
        found: home.free_space().ok(),
    })
}

/// Why the old base could not be shown readable (step K0).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BaseCheck {
    /// A fetch of it ended with this error: it cannot be read
    /// (collected, damaged, or of another length).
    Unreadable(io::ErrorKind),
    /// Object storage did not answer within the limit.
    NoAnswer,
}

/// Step K0's look at the old base `base`: one block of it fetched
/// through `fetch` within `limit`. Nothing is written.
pub fn check_old_base(
    fetch: &mut dyn Fetch,
    base: [u8; 32],
    limit: Duration,
) -> Result<(), BaseCheck> {
    let (tx, rx) = mpsc::channel::<()>();
    fetch.set_base(base);
    fetch.set_wake(std::sync::Arc::new(move || {
        let _ = tx.send(());
    }));
    fetch.begin(0, 1);
    let until = Instant::now() + limit;
    loop {
        if let Some(fetched) = fetch.ended().into_iter().find(|f| f.first == 0) {
            return match fetched.data {
                Ok(data) if data.len() as u64 == BLOCK_SIZE => Ok(()),
                Ok(_) => Err(BaseCheck::Unreadable(io::ErrorKind::InvalidData)),
                Err(kind) => Err(BaseCheck::Unreadable(kind)),
            };
        }
        let now = Instant::now();
        if now >= until {
            return Err(BaseCheck::NoAnswer);
        }
        let _ = rx.recv_timeout((until - now).min(Duration::from_millis(100)));
    }
}

/// Whether a fetch's error says the old base cannot be read (exit 17),
/// rather than anything else.
pub fn base_unreadable(kind: io::ErrorKind) -> bool {
    matches!(
        kind,
        io::ErrorKind::NotFound | io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput
    )
}

/// How a keep's run goes ([`keep`]).
pub struct KeepRun<'a> {
    /// The fetch of the old base: it is told the map's header base.
    pub fetch: &'a mut dyn Fetch,
    /// This boot's id: used only by a test's defect (`REUSED_RUN`).
    pub boot: [u8; 16],
    /// The bytes fetched between two F's ([`KEEP_BATCH`]).
    pub batch_bytes: u64,
    /// Told a line to say, on standard error (`keep: batch N firm`).
    pub say: &'a mut dyn FnMut(&str),
    /// Told each point reached.
    pub reached: KeepReached<'a>,
}

/// What a keep did ([`keep`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    /// Every step done.
    Done {
        /// The blocks fetched and written in this run.
        fetched: u64,
        /// The F's of this run.
        batches: u64,
    },
    /// `reached` broke off after this point.
    Stopped(Point),
}

/// Why a keep's run ended before its end. The record stays, and so does
/// what was done; the run again goes on.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeepError {
    /// Anything else (exit 1).
    #[error("{0}")]
    Error(String),
    /// The old base cannot be read (exit 17).
    #[error("{0}")]
    OldBase(String),
    /// ENOSPC (exit 18).
    #[error("{0}")]
    NoSpace(String),
    /// K3's check, before R3 or at K3: a block is absent or a mark
    /// tentative after this run's T and F (exit 1). Nothing was written
    /// for K3; refused before R3, the keep can still be aborted.
    #[error("{0}")]
    NotFirm(String),
}

fn failed(during: &str, e: &io::Error) -> KeepError {
    if e.kind() == io::ErrorKind::StorageFull {
        KeepError::NoSpace(format!("{during}: {e} (no space left)"))
    } else {
        KeepError::Error(format!("{during}: {e}"))
    }
}

/// Sixteen random bytes, never all zeros.
fn fresh_id() -> Result<[u8; 16], KeepError> {
    loop {
        let mut id = [0u8; 16];
        getrandom::fill(&mut id).map_err(|e| KeepError::Error(format!("no random bytes: {e}")))?;
        if id != [0; 16] {
            return Ok(id);
        }
    }
}

/// Write `pages` of the map and sync it, the map told what the sync
/// covers.
fn write_synced<F: File>(
    map: &mut PresentMap,
    file: &mut F,
    pages: Vec<(u64, Buf)>,
) -> io::Result<()> {
    for (at, page) in pages {
        file.write_at(at, &page)?;
    }
    map.sync_begin();
    let synced = file.sync();
    map.synced(synced.is_ok());
    synced
}

/// Steps R2 to R6' of `record`'s keep in `dir`, whose record R1 wrote
/// ([module docs](self)).
pub fn keep<D: Dir>(dir: &D, record: &Record, run: KeepRun<'_>) -> Result<Kept, KeepError> {
    keep_with(dir, record, run, KeepMutants::default())
}

/// [`keep`] with `plants` planted (`skyzfsd rebase --plant`).
#[cfg(any(test, feature = "test-hooks"))]
pub fn keep_planted<D: Dir>(
    dir: &D,
    record: &Record,
    run: KeepRun<'_>,
    plants: &[Plant],
) -> Result<Kept, KeepError> {
    keep_with(dir, record, run, KeepMutants::of(plants))
}

pub(crate) fn keep_with<D: Dir>(
    dir: &D,
    record: &Record,
    run: KeepRun<'_>,
    m: KeepMutants,
) -> Result<Kept, KeepError> {
    let KeepRun {
        fetch,
        boot,
        batch_bytes,
        say,
        reached,
    } = run;
    let error = |e: String| KeepError::Error(e);
    if record.mode != Mode::Keep {
        return Err(error(format!("{REBASE_NAME} is a discard's, not a keep's")));
    }
    let volume = Volume::read(dir).map_err(|e| error(e.to_string()))?;
    if volume.identity != record.identity {
        return Err(error(format!(
            "{REBASE_NAME} is another volume's, not this one's"
        )));
    }
    if volume.policy != Policy::Cache {
        return Err(error("the volume is not a cache volume".into()));
    }
    // R1's directory sync, again (as a discard's, M3.8 Q8's #268 review).
    dir.sync()
        .map_err(|e| error(format!("syncing the directory: {e}")))?;
    let (mut map, mut file) = crate::inplace::start::read_present(dir, &volume, Mutants::default())
        .map_err(|e| error(e.to_string()))?;
    let approved = record.approved;
    let k3_done = matches!(map.rebase_mark(), Some(RebaseMark::Rebased(a)) if a == approved)
        && map.base() == Some(approved.head);
    let mut done = Kept::Done {
        fetched: 0,
        batches: 0,
    };
    if !k3_done {
        // R2.
        map.set_rebase_mark(Some(RebaseMark::Begun(approved)));
        let header = map.write_begin_header();
        write_synced(&mut map, &mut file, header)
            .map_err(|e| failed("writing the present map's header", &e))?;
        if reached(Point::Step(Step::Begun)).is_break() {
            return Ok(Kept::Stopped(Point::Step(Step::Begun)));
        }
        // T.
        if !m.has(KeepMutants::NO_TAKE_UP) {
            let id = if m.has(KeepMutants::REUSED_RUN) {
                boot
            } else {
                fresh_id()?
            };
            map.take_up(id);
            let slots = map.write_begin_slots();
            write_synced(&mut map, &mut file, slots)
                .map_err(|e| failed("writing the present map's slots", &e))?;
            let header = map.write_begin_header();
            write_synced(&mut map, &mut file, header)
                .map_err(|e| failed("writing the present map's header", &e))?;
        }
        if m.has(KeepMutants::COPIES_FIRST) {
            // The defect: the held cuts are given up before K2.
            if let Some(point) = r3(dir, &mut *reached, m)? {
                return Ok(Kept::Stopped(point));
            }
        }
        if m.has(KeepMutants::BASE_EARLY) {
            // The defect: the base is the approved head before K2.
            k3_header(&mut map, &mut file, record)?;
        }
        // K2 and F.
        let base = map
            .base()
            .ok_or_else(|| error("the present map names no base commit".into()))?;
        if base != record.old_base && !m.has(KeepMutants::BASE_EARLY) {
            return Err(error(format!(
                "the present map's base is not the record's old base: {REBASE_NAME} is not \
                 this map's"
            )));
        }
        let mut home = dir
            .open(HOME_NAME)
            .map_err(|e| error(format!("{HOME_NAME}: {e}")))?;
        let mut walk = Walk::new(&mut map, &mut file, &mut home, fetch, base, batch_bytes, m);
        if let Some(point) = walk.run(&mut *say, &mut *reached)? {
            return Ok(Kept::Stopped(point));
        }
        done = Kept::Done {
            fetched: walk.fetched,
            batches: walk.batches,
        };
        drop(walk);
        // K3's check, early: before R3, so that a refusal leaves the held
        // cuts and the token, and the abort can still roll the keep back.
        let checked = !m.has(KeepMutants::NO_SLOT_CHECK) && !m.has(KeepMutants::BASE_EARLY);
        if checked && !m.has(KeepMutants::NO_EARLY_CHECK) {
            if let Some(e) = not_firm(&map, "the held cuts are still there") {
                return Err(e);
            }
        }
        // R3, after the last F.
        if !m.has(KeepMutants::COPIES_FIRST) {
            if let Some(point) = r3(dir, &mut *reached, m)? {
                return Ok(Kept::Stopped(point));
            }
        }
        // K3: checked again, then one synced header.
        if checked {
            if let Some(e) = not_firm(&map, "the held cuts were given up") {
                return Err(e);
            }
        }
        k3_header(&mut map, &mut file, record)?;
        if reached(Point::Step(Step::Rebased)).is_break() {
            return Ok(Kept::Stopped(Point::Step(Step::Rebased)));
        }
    }
    // R6'.
    match dir.remove(REBASE_NAME) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(failed(&format!("removing {REBASE_NAME}"), &e)),
    }
    dir.sync()
        .map_err(|e| failed("syncing the directory", &e))?;
    if reached(Point::Step(Step::Removed)).is_break() {
        return Ok(Kept::Stopped(Point::Step(Step::Removed)));
    }
    Ok(done)
}

/// K3's check: [`KeepError::NotFirm`] where a block of `map` is absent
/// or a mark tentative; `cuts` says where the held cuts stand.
fn not_firm(map: &PresentMap, cuts: &str) -> Option<KeepError> {
    if map.all_present_firm() {
        return None;
    }
    let (present, _) = map.figures();
    Some(KeepError::NotFirm(format!(
        "after this run's fetches {present} of {} blocks are present, and some may be \
         tentative: every block must be present and firm before the base is the approved \
         head. Nothing was written for it, and {cuts}; run the rebase again",
        map.shape().blocks
    )))
}

/// K3's header: base := the approved head, no pending cut, the mark
/// rebased; written and synced.
fn k3_header<F: File>(
    map: &mut PresentMap,
    file: &mut F,
    record: &Record,
) -> Result<(), KeepError> {
    map.set_base(record.approved.head);
    map.clear_pending();
    map.set_rebase_mark(Some(RebaseMark::Rebased(record.approved)));
    let header = map.write_begin_header();
    write_synced(map, file, header).map_err(|e| failed("writing the present map's header", &e))
}

/// R3: a new start token, never all zeros, then `copies.img` removed and
/// the directory synced. `Some` where `reached` broke off.
fn r3<D: Dir>(
    dir: &D,
    reached: KeepReached<'_>,
    m: KeepMutants,
) -> Result<Option<Point>, KeepError> {
    let token = fresh_id()?;
    crate::volume::write_start_token(dir, token)
        .map_err(|e| failed("writing the start token", &e))?;
    #[cfg(any(test, feature = "test-hooks"))]
    if m.has(KeepMutants::EVICT_EARLY) {
        // The defect: the intent map is kept under the new token.
        crate::inplace::intent::keep_under(dir, token)
            .map_err(|e| failed("keeping the intent map", &e))?;
    }
    #[cfg(not(any(test, feature = "test-hooks")))]
    let _ = m;
    if reached(Point::Step(Step::Copies)).is_break() {
        return Ok(Some(Point::Step(Step::Copies)));
    }
    match dir.remove(COPIES_NAME) {
        Ok(()) => dir
            .sync()
            .map_err(|e| failed("syncing the directory", &e))?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(failed(&format!("removing {COPIES_NAME}"), &e)),
    }
    if reached(Point::Step(Step::Token)).is_break() {
        return Ok(Some(Point::Step(Step::Token)));
    }
    Ok(None)
}

/// K2's walker and its F's ([module docs](self)).
struct Walk<'a, F: File> {
    map: &'a mut PresentMap,
    file: &'a mut F,
    home: &'a mut F,
    fetch: &'a mut dyn Fetch,
    rx: mpsc::Receiver<()>,
    tx: mpsc::Sender<()>,
    blocks: u64,
    /// The block the walk looks at next.
    cursor: u64,
    /// The fetches under way: first block → count.
    in_flight: BTreeMap<u64, u64>,
    /// Blocks marked since the last F began.
    since: u64,
    batch_blocks: u64,
    /// The fetches written and marked, and their blocks, in this run.
    fetches: u64,
    fetched: u64,
    /// The F's done in this run.
    batches: u64,
    /// The image's sync under way, with the set taken before it began
    /// (`None` in it under the defect that takes it after).
    syncing: Option<Option<Firming>>,
    /// Whether the kill point `firm` was passed.
    firm_passed: bool,
    m: KeepMutants,
}

impl<'a, F: File> Walk<'a, F> {
    fn new(
        map: &'a mut PresentMap,
        file: &'a mut F,
        home: &'a mut F,
        fetch: &'a mut dyn Fetch,
        base: [u8; 32],
        batch_bytes: u64,
        m: KeepMutants,
    ) -> Self {
        let (tx, rx) = mpsc::channel::<()>();
        fetch.set_base(base);
        let woken = tx.clone();
        fetch.set_wake(std::sync::Arc::new(move || {
            let _ = woken.send(());
        }));
        let blocks = map.shape().blocks;
        Self {
            map,
            file,
            home,
            fetch,
            rx,
            tx,
            blocks,
            cursor: 0,
            in_flight: BTreeMap::new(),
            since: 0,
            batch_blocks: (batch_bytes / BLOCK_SIZE).max(1),
            fetches: 0,
            fetched: 0,
            batches: 0,
            syncing: None,
            firm_passed: false,
            m,
        }
    }

    /// The walk, to its last F. `Some` where `reached` broke off.
    fn run(
        &mut self,
        say: &mut dyn FnMut(&str),
        reached: KeepReached<'_>,
    ) -> Result<Option<Point>, KeepError> {
        loop {
            let mut moved = false;
            for fetched in self.fetch.ended() {
                moved = true;
                if self.in_flight.remove(&fetched.first) != Some(fetched.count) {
                    return Err(KeepError::Error(format!(
                        "a fetch of {} blocks from block {} ended that was not begun",
                        fetched.count, fetched.first
                    )));
                }
                let data = fetched.data.map_err(|kind| {
                    let said = format!(
                        "fetching blocks {}..{} of the old base: {kind:?}",
                        fetched.first,
                        fetched.first + fetched.count
                    );
                    if base_unreadable(kind) {
                        KeepError::OldBase(said)
                    } else {
                        KeepError::Error(said)
                    }
                })?;
                if data.len() as u64 != fetched.count * BLOCK_SIZE {
                    return Err(KeepError::OldBase(format!(
                        "a fetch of {} blocks from block {} brought {} bytes",
                        fetched.count,
                        fetched.first,
                        data.len()
                    )));
                }
                // The write, always (zeros too), then the mark.
                self.home
                    .write_at(fetched.first * BLOCK_SIZE, &data)
                    .map_err(|e| failed("writing the image", &e))?;
                self.map
                    .mark(fetched.first, fetched.count)
                    .map_err(|e| KeepError::Error(e.to_string()))?;
                for (at, page) in self.map.write_begin() {
                    self.file
                        .write_at(at, &page)
                        .map_err(|e| failed("writing the present map", &e))?;
                }
                self.since += fetched.count;
                self.fetches += 1;
                self.fetched += fetched.count;
                if reached(Point::Fetch(self.fetches)).is_break() {
                    return Ok(Some(Point::Fetch(self.fetches)));
                }
            }
            if self.syncing.is_some() {
                if let Some(result) = self.home.sync_end(false) {
                    moved = true;
                    let set = self.syncing.take().flatten();
                    result.map_err(|e| failed("syncing the image", &e))?;
                    if let Some(point) = self.firmed(set, &mut *say, &mut *reached)? {
                        return Ok(Some(point));
                    }
                }
            }
            let over = self.cursor >= self.blocks && self.in_flight.is_empty();
            let due = !self.m.has(KeepMutants::NO_BATCH) && self.since >= self.batch_blocks;
            if self.syncing.is_none()
                && !self.m.has(KeepMutants::TENTATIVE)
                && self.map.has_tentative()
                && (due || over)
            {
                moved = true;
                self.since = 0;
                // The set before the sync begins (B2's rule, the flush's).
                let set =
                    (!self.m.has(KeepMutants::FIRM_AFTER_SYNC)).then(|| self.map.firm_begin());
                let woken = self.tx.clone();
                match self.home.sync_begin(Box::new(move || {
                    let _ = woken.send(());
                })) {
                    Ok(()) => self.syncing = Some(set),
                    Err(e) if NotBegun::is(&e) => {
                        self.home
                            .sync()
                            .map_err(|e| failed("syncing the image", &e))?;
                        if let Some(point) = self.firmed(set, &mut *say, &mut *reached)? {
                            return Ok(Some(point));
                        }
                    }
                    Err(e) => return Err(failed("syncing the image", &e)),
                }
            }
            while self.in_flight.len() < KEEP_IN_FLIGHT {
                let Some((first, count)) = self.next_absent() else {
                    break;
                };
                self.fetch.begin(first, count);
                self.in_flight.insert(first, count);
                moved = true;
            }
            let over = self.cursor >= self.blocks && self.in_flight.is_empty();
            if over
                && self.syncing.is_none()
                && (!self.map.has_tentative() || self.m.has(KeepMutants::TENTATIVE))
            {
                return Ok(None);
            }
            if !moved {
                if self.syncing.is_some() && self.in_flight.is_empty() {
                    let result = self.home.sync_end(true).unwrap_or_else(|| {
                        Err(io::Error::other("a sync that was waited for did not end"))
                    });
                    let set = self.syncing.take().flatten();
                    result.map_err(|e| failed("syncing the image", &e))?;
                    if let Some(point) = self.firmed(set, &mut *say, &mut *reached)? {
                        return Ok(Some(point));
                    }
                } else {
                    let _ = self.rx.recv_timeout(Duration::from_millis(10));
                }
            }
        }
    }

    /// The image's sync ended well: the marks of `set` made firm (under
    /// the defect, those tentative now), then the map written and synced.
    fn firmed(
        &mut self,
        set: Option<Firming>,
        say: &mut dyn FnMut(&str),
        reached: KeepReached<'_>,
    ) -> Result<Option<Point>, KeepError> {
        let set = set.unwrap_or_else(|| self.map.firm_begin());
        self.map.firm(set);
        if !self.firm_passed {
            self.firm_passed = true;
            if reached(Point::Step(Step::Firm)).is_break() {
                return Ok(Some(Point::Step(Step::Firm)));
            }
        }
        let pages = self.map.write_begin();
        write_synced(self.map, self.file, pages)
            .map_err(|e| failed("writing the present map", &e))?;
        self.batches += 1;
        say(&format!("keep: batch {} firm", self.batches));
        if reached(Point::Batch(self.batches)).is_break() {
            return Ok(Some(Point::Batch(self.batches)));
        }
        Ok(None)
    }

    /// The next absent run from the cursor, [`KEEP_FETCH_BLOCKS`] at
    /// most; the cursor moves past it.
    fn next_absent(&mut self) -> Option<(u64, u64)> {
        while self.cursor < self.blocks {
            let chunk = crate::inplace::present::CHUNK_BLOCKS;
            let chunk_end = (self.cursor / chunk + 1) * chunk;
            let to = chunk_end.min(self.blocks);
            let found = self
                .map
                .runs(self.cursor, to - self.cursor)
                .into_iter()
                .find(|&(_, _, present)| !present);
            match found {
                Some((first, count, _)) => {
                    let count = count.min(KEEP_FETCH_BLOCKS);
                    self.cursor = first + count;
                    return Some((first, count));
                }
                None => self.cursor = to,
            }
        }
        None
    }
}

/// What an abort did ([`abort`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aborted {
    /// The keep is rolled back and its record removed.
    Done,
    /// `reached` broke off after this step.
    Stopped(Step),
}

/// Why an abort was not made.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AbortError {
    /// Refused (exit 2): the record is a discard's, or R3 has begun.
    /// Nothing was written.
    #[error("{0}")]
    Refused(String),
    /// Anything else (exit 1): the record stays.
    #[error("{0}")]
    Error(String),
}

/// `rebase --keep-local --abort --yes`: `record`'s keep rolled back,
/// before its R3 only ([module docs](self)).
pub fn abort<D: Dir>(
    dir: &D,
    record: &Record,
    reached: &mut dyn FnMut(Step) -> ControlFlow<()>,
) -> Result<Aborted, AbortError> {
    let error = |e: String| AbortError::Error(e);
    if record.mode != Mode::Keep {
        return Err(AbortError::Refused(format!(
            "the rebase begun is a {}, which has no abort: run it again to end it",
            record.mode.name()
        )));
    }
    let volume = Volume::read(dir).map_err(|e| error(e.to_string()))?;
    if volume.identity != record.identity {
        return Err(error(format!(
            "{REBASE_NAME} is another volume's, not this one's"
        )));
    }
    if crate::volume::start_token(dir) != record.start {
        return Err(AbortError::Refused(
            "the keep has passed step R3 (a new start token, the held cuts given up): it \
             cannot be rolled back; run it again to end it"
                .into(),
        ));
    }
    dir.sync()
        .map_err(|e| error(format!("syncing the directory: {e}")))?;
    let (mut map, mut file) = crate::inplace::start::read_present(dir, &volume, Mutants::default())
        .map_err(|e| error(e.to_string()))?;
    map.set_rebase_mark(None);
    map.set_base(record.old_base);
    match record.old_pending {
        Some(pending) => map.set_pending(pending),
        None => map.clear_pending(),
    }
    map.distrust();
    let header = map.write_begin_header();
    write_synced(&mut map, &mut file, header)
        .map_err(|e| error(format!("writing the present map's header: {e}")))?;
    if reached(Step::Abort).is_break() {
        return Ok(Aborted::Stopped(Step::Abort));
    }
    match dir.remove(REBASE_NAME) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(error(format!("removing {REBASE_NAME}: {e}"))),
    }
    dir.sync()
        .map_err(|e| error(format!("syncing the directory: {e}")))?;
    if reached(Step::Removed).is_break() {
        return Ok(Aborted::Stopped(Step::Removed));
    }
    Ok(Aborted::Done)
}
