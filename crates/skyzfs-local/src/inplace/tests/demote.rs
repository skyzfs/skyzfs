//! Demotion of a `complete` volume to `cache` (M3.7, its second part;
//! the module docs of `inplace/demote.rs`): a volume served with its
//! cuts, every cut committed and let go, is demoted onto head; it starts
//! as a `cache` volume with every block present, reads every block as
//! before with no fetch, takes up its intent map, every region named
//! (M4.2), and not its held cuts' state; with a bound, no pass evicts
//! until its first cut is committed and let go, across a restart, and
//! then a pass evicts and a read of an evicted block fetches it back
//! from object storage; stopped after each step, then a power cut, it
//! starts and reads every block, evicts nothing, and a demotion run
//! again is refused until a cut is committed, then ends it; a volume
//! that is not a committed cut's is refused, and the refusal changes
//! nothing; hydrated, it is promoted again with no fetch. Each rule has
//! a planted defect that fails its test ([`DemoteMutants`]).
//!
//! The tests' volume is 8 MiB, eight chunks: chunks 1 to 6 each have
//! their first 64 blocks written, then cut 1 is taken and let go.

use std::ops::ControlFlow;
use std::sync::Arc;
use std::time::Instant;

use super::*;
use crate::fetch::{BaseContent, FakeControl, FakeFetch};
use crate::inplace::demote::{
    demotable_with, demote_with, first_start, DemoteMutants, Demoted, Demotion, NotDemotable,
    Plant, Step,
};
use crate::sim::{KeepAll, LoseAll, SeededCut};
use crate::volume::{start_token, Bound, Policy, Volume, START_NAME};

/// Head: the commit of cut 1, which the demotion takes as its base.
const HEAD: [u8; 32] = [0xc1; 32];
/// The tests' boots.
const BOOT: [u8; 16] = *b"demotion's boot.";
const LATER: [u8; 16] = *b"a boot after it.";
const VOLUME_MIB: u64 = 8;
const VOLUME_BLOCKS: u64 = VOLUME_MIB * 256;
const CHUNK: u64 = 256;
const WRITTEN: std::ops::RangeInclusive<u64> = 1..=6;
const CUT_BOUND: u64 = 1024 * BLOCK;
const ON_CALLER: IoMode = OTHER_IO[1];

/// A test's volume: its disk, the held cuts' region, and every block as
/// the volume held it when it was demoted, which object storage holds
/// at head.
struct Rig {
    disk: SimDisk,
    region: state::MemRegion,
    image: Arc<Vec<u8>>,
}

impl Rig {
    /// A `complete` volume served with its cuts: chunks 1 to 6 written,
    /// cut 1 taken and let go (committed), then the daemon dies. With
    /// `after`, one more block is written after the release (a region
    /// named).
    fn uploaded(seed: u64, after: bool) -> Self {
        let disk = SimDisk::new(seed);
        disk.set_write_unit(4096);
        disk.set_page_size(4096);
        disk.set_block_size(Some(4096));
        let config = VolumeConfig {
            volume: *b"a whole volume..",
            size_mib: VOLUME_MIB,
            base: Base::Empty,
            write_unit: 4096,
        };
        create(&disk, &config).expect("a complete volume");
        let region = state::MemRegion::new(state::words_for(
            VOLUME_BLOCKS,
            state::records_for(CUT_BOUND),
        ));
        let mut rig = Rig {
            disk,
            region,
            image: Arc::default(),
        };
        let (mut store, _control, _) = rig.start(BOOT, true).expect("started");
        for chunk in WRITTEN {
            let done = run(
                &mut store,
                chunk,
                write_op(chunk * CHUNK, 64, 0x10 + chunk as u8),
            );
            assert!(done.result.is_ok());
        }
        super::cuts::group(&mut store, 100, 7, 70);
        assert!(store.release_cut(1), "cut 1 let go");
        if after {
            assert!(run(&mut store, 200, write_op(5 * CHUNK + 100, 1, 0x99))
                .result
                .is_ok());
            assert!(run(&mut store, 201, Op::Flush).result.is_ok());
        }
        rig.image = Arc::new(read_all(&mut store).expect("read"));
        drop(store);
        rig.disk.kill();
        rig
    }

    /// Object storage at head: the image as it was demoted.
    fn remote(&self) -> BaseContent {
        let image = self.image.clone();
        Arc::new(move |block, into: &mut [u8]| {
            let at = (block * BLOCK) as usize;
            into.copy_from_slice(&image[at..at + BLOCK_USIZE]);
        })
    }

    /// Start in `boot`, with the held cuts' region where `hold`, and the
    /// fetch from head; acknowledging a failure where the start without
    /// refuses. Whether the open removed a stale map.
    fn start(
        &self,
        boot: [u8; 16],
        hold: bool,
    ) -> Result<(InPlace<SimDisk>, FakeControl, bool), String> {
        self.start_once(boot, hold, false)
            .or_else(|_| self.start_once(boot, hold, true))
    }

    fn start_once(
        &self,
        boot: [u8; 16],
        hold: bool,
        acknowledge: bool,
    ) -> Result<(InPlace<SimDisk>, FakeControl, bool), String> {
        self.start_in(
            boot,
            hold,
            acknowledge,
            Some(super::cuts::TEST_INTENT_REGION),
        )
    }

    /// [`Rig::start_once`] with the intent map's region `intent_region`
    /// (`None`: the default, 4 MiB).
    fn start_in(
        &self,
        boot: [u8; 16],
        hold: bool,
        acknowledge: bool,
        intent_region: Option<u64>,
    ) -> Result<(InPlace<SimDisk>, FakeControl, bool), String> {
        let options = OpenOptions {
            acknowledge_failure: acknowledge,
            io: ON_CALLER,
            read_ahead: Some(BLOCK),
            hold_cuts: hold.then(|| HoldCuts {
                region: CutRegion::Memory(self.region.clone()),
                boot,
                bound: Some(CUT_BOUND),
                intent_region,
                intent_header_sync: false,
            }),
            ..OpenOptions::default()
        };
        let lock = lock(&self.disk).map_err(|e| e.to_string())?;
        let mut opened =
            Opened::open(self.disk.clone(), lock, options).map_err(|(e, _)| e.to_string())?;
        let stale = opened.stale_map_removed();
        let (fetch, control) = FakeFetch::new(self.remote());
        opened.serve_cache(Box::new(fetch), boot);
        let mut store = opened
            .start_with(None, Mutants(0))
            .map_err(|e| e.to_string())?;
        // Imported, and seen to go on (`tests/imports.rs`).
        store.as_if_imported();
        Ok((store, control, stale))
    }

    /// Every block reads as the volume held it when it was demoted.
    fn check(&self, store: &mut InPlace<SimDisk>, what: &str) -> Result<(), String> {
        let got = read_all(store).map_err(|e| format!("{what}: {e}"))?;
        match (0..VOLUME_BLOCKS).find(|&b| {
            let at = (b * BLOCK) as usize;
            got[at..at + BLOCK_USIZE] != self.image[at..at + BLOCK_USIZE]
        }) {
            Some(block) => Err(format!("{what}: block {block} is not what it held")),
            None => Ok(()),
        }
    }

    /// Demote, with `mutants`, `reached` told after each step.
    fn demote(
        &self,
        bound: Option<Bound>,
        mutants: u8,
        reached: &mut dyn FnMut(Step) -> ControlFlow<()>,
    ) -> Result<Demoted, String> {
        let m = DemoteMutants(mutants);
        let found = demotable_with(&self.disk, m).map_err(|e| e.to_string())?;
        let demotion = Demotion { base: HEAD, bound };
        demote_with(&self.disk, &found, &demotion, reached, m).map_err(|e| e.to_string())
    }
}

/// Every block of the volume, as read through `store`.
fn read_all(store: &mut InPlace<SimDisk>) -> Result<Vec<u8>, String> {
    let mut all = Vec::with_capacity((VOLUME_BLOCKS * BLOCK) as usize);
    for first in (0..VOLUME_BLOCKS).step_by(64) {
        let done = run(store, 90_000 + first, read_op(first, 64));
        if let Err(e) = done.result {
            return Err(format!("the read of {first}: {e:?}"));
        }
        all.extend_from_slice(&done.buf.expect("a buffer"));
    }
    Ok(all)
}

fn read_op(block: u64, count: u64) -> Op {
    Op::Read {
        offset: block * BLOCK,
        buf: Buf::filled(count as usize, 0xEE),
    }
}

fn write_op(block: u64, count: u64, byte: u8) -> Op {
    Op::Write {
        offset: block * BLOCK,
        data: Buf::filled(count as usize, byte),
    }
}

fn caught(what: &str, result: Result<(), String>) {
    match result {
        Err(e) => eprintln!("{what}: caught: {e}"),
        Ok(()) => panic!("{what} passed"),
    }
}

fn go_on(_: Step) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

/// Every block present, none fetched.
fn all_present(store: &InPlace<SimDisk>, control: &FakeControl, what: &str) -> Result<(), String> {
    let present = store.cache_figures().map(|f| f.present_blocks);
    if present != Some(VOLUME_BLOCKS) {
        return Err(format!("{what}: present {present:?} of {VOLUME_BLOCKS}"));
    }
    if !control.asked().is_empty() {
        return Err(format!("{what}: fetched {:?}", control.asked()));
    }
    Ok(())
}

/// The demotion, then a start in the same boot with the held cuts'
/// region: a `cache` volume, unbounded, its base head, every block
/// present and read as before with no fetch; the held cuts' state of
/// the `complete` volume begun anew (not taken up across the change of
/// policy), the intent map taken up naming every region (M4.2: the
/// first cut uploads every block).
fn demoted_starts(mutants: u8) -> Result<(), String> {
    let rig = Rig::uploaded(11, false);
    let ended = rig.demote(None, mutants, &mut go_on)?;
    if ended != Demoted::Done {
        return Err(format!("{ended:?}"));
    }
    let volume = Volume::read(&rig.disk).map_err(|e| e.to_string())?;
    if (volume.policy, volume.bound) != (Policy::Cache, None) {
        return Err(format!("the volume file: {volume:?}"));
    }
    let (mut store, control, stale) = rig.start(BOOT, true)?;
    if stale {
        return Err("the map was taken for a stale one".into());
    }
    match store.cuts_at_start() {
        Some(CutsTakenUp::Begun(_)) => {}
        other => return Err(format!("the held cuts' state: {other:?}")),
    }
    match store.intent_at_start() {
        Some(IntentAtStart::TakenUp { named, regions }) if named == regions && *named > 0 => {}
        other => return Err(format!("the intent map: {other:?}")),
    }
    rig.check(&mut store, "demoted")?;
    all_present(&store, &control, "demoted")?;
    if store.cache_base() != Some(HEAD) {
        return Err(format!("the base: {:?}", store.cache_base()));
    }
    Ok(())
}

#[test]
fn a_demoted_volume_starts_as_cache_with_every_block_present() {
    demoted_starts(0).unwrap_or_else(|e| panic!("{e}"));
}

/// A map made with a block absent fetches it; no new token takes the
/// held cuts' state of the `complete` volume up as a `cache` one's; a
/// map re-stamped unnamed names no region; a map not re-stamped is not
/// taken up.
#[test]
fn the_demotion_test_notices_a_block_absent_and_the_token_kept() {
    for mutant in [
        DemoteMutants::BLOCK_ABSENT,
        DemoteMutants::TOKEN_KEPT,
        DemoteMutants::UNNAMED,
        DemoteMutants::INTENT_NOT_STAMPED,
    ] {
        caught(&format!("{mutant:#x}"), demoted_starts(mutant));
    }
}

/// Eviction allowed (as a start check that passes allows it) and the
/// share set under the image: the chunks a pass evicted.
fn evict_now(store: &mut InPlace<SimDisk>) -> u64 {
    super::evict::set_share(store, 2 << 20);
    store.allow_cache_eviction(true);
    store.evict_figures().evicted
}

/// Eviction tried on a `cache` volume whose first cut since the
/// demotion has not committed: it evicts nothing (M4.2).
fn evicts_nothing(store: &mut InPlace<SimDisk>, what: &str) -> Result<(), String> {
    match evict_now(store) {
        0 => Ok(()),
        evicted => Err(format!(
            "{what}: {evicted} chunks evicted before the first cut since the demotion committed"
        )),
    }
}

/// Commit held cut `number` of group `group` as `commit`: the pending
/// cut, the advance, the release.
fn commit_as(
    store: &mut InPlace<SimDisk>,
    number: u64,
    group: u64,
    commit: [u8; 32],
) -> Result<(), String> {
    let pending = PendingCut {
        cut: CommittedCut {
            state: [0x5b; 16],
            number,
            group,
        },
        token: Some(*b"the next cut tok"),
    };
    for change in [BaseChange::Pending(pending), BaseChange::Advance(commit)] {
        store
            .change_cache_base(change)
            .map_err(|e| format!("{e:?}"))?;
        match store.cache_base_changed(true) {
            Some(Ok(_)) => {}
            other => return Err(format!("the base's change: {other:?}")),
        }
    }
    if !store.release_cut(number) {
        return Err(format!("cut {number} not let go"));
    }
    Ok(())
}

/// With a bound, eviction allowed and the share set under the image: no
/// pass evicts before the first cut since the demotion is committed and
/// let go (M4.2: head may hold holes of discards over blocks the image
/// still holds), at the first start and again after a restart in a
/// later boot. Once it is, a pass evicts chunks the intent map leaves
/// clear; every block reads as written, those evicted fetched from the
/// new head (the cut wrote only label blocks, in chunks the pass does
/// not evict: the test's fetch reads the image as demoted, so a fetch
/// of one would fail the check).
fn demoted_evicts(mutants: u8) -> Result<(), String> {
    const NEWER: [u8; 32] = [0xc2; 32];
    let mut rig = Rig::uploaded(21, false);
    let bound = Bound {
        bytes: 64 << 20,
        dirty_data_max: 1 << 20,
    };
    rig.demote(Some(bound), mutants, &mut go_on)?;
    let volume = Volume::read(&rig.disk).map_err(|e| e.to_string())?;
    if volume.bound != Some(bound) {
        return Err(format!("the volume file: {volume:?}"));
    }
    for (boot, what) in [(BOOT, "the first start"), (LATER, "a restart")] {
        if boot == LATER {
            rig.disk.power_cut(KeepAll);
        }
        let (mut store, _, _) = rig.start(boot, true)?;
        evicts_nothing(&mut store, what)?;
        rig.check(&mut store, what)?;
        drop(store);
        rig.disk.kill();
    }
    let (mut store, control, _) = rig.start(LATER, true)?;
    evicts_nothing(&mut store, "before the cut")?;
    super::cuts::group(&mut store, 300, 8, 80);
    let number = store
        .held_cuts()
        .last()
        .map(|cut| cut.number)
        .ok_or("no cut taken")?;
    // The cut's group wrote label blocks: what the store reads now.
    rig.image = Arc::new(read_all(&mut store)?);
    commit_as(&mut store, number, 8, NEWER)?;
    let evicted = evict_now(&mut store);
    if evicted == 0 {
        return Err(format!(
            "nothing evicted once the cut committed: {:?}",
            store.evict_figures()
        ));
    }
    rig.check(&mut store, "evicted")?;
    if control.asked().is_empty() {
        return Err("an evicted block was read with no fetch".into());
    }
    Ok(())
}

#[test]
fn a_demoted_volume_with_a_bound_evicts_and_reads_back_from_head() {
    demoted_evicts(0).unwrap_or_else(|e| panic!("{e}"));
}

/// The intent map re-stamped without naming every region: a pass
/// evicts before the first cut since the demotion commits.
#[test]
fn the_eviction_test_notices_the_regions_unnamed() {
    caught("UNNAMED", demoted_evicts(DemoteMutants::UNNAMED));
}

/// A demotion with a bound under the volume's size, then a start with
/// the intent map in its default region: the image, every block
/// present, and its share of the bound are what [`first_start`] says,
/// as the store counts them (the bound less the copies' bound and the
/// state, `evict.rs`), and the image is over its share by what it says.
fn first_start_counted(size_mib: u64, bound_bytes: Option<u64>) -> Result<(), String> {
    let rig = Rig::uploaded(91, false);
    let size = VOLUME_MIB << 20;
    let least = crate::inplace::bound::least(size, 0).total();
    let bound = Bound {
        bytes: bound_bytes.unwrap_or(least),
        dirty_data_max: 0,
    };
    rig.demote(Some(bound), 0, &mut go_on)?;
    let (store, _, _) = rig.start_in(BOOT, true, false, None)?;
    let (image, _, state) = store.used_by_kind().ok_or("not a cache volume")?;
    let share = bound
        .bytes
        .checked_sub(state::default_bound(size) + state)
        .ok_or("the bound is under the copies' bound and the state")?;
    let said = first_start(size_mib << 20, bound);
    if (said.image, said.share) != (image, share) {
        return Err(format!(
            "first_start says {said:?}, the store counts the image {image}, the share {share}"
        ));
    }
    if said.over() != image.saturating_sub(share) {
        return Err(format!("over: {}", said.over()));
    }
    Ok(())
}

#[test]
fn the_first_start_of_a_bounded_demotion_is_counted_as_the_store_counts_it() {
    // At the least with no dirty data: the share is the labels', 1 MiB,
    // and the 8 MiB image is 7 MiB over it.
    first_start_counted(VOLUME_MIB, None).unwrap_or_else(|e| panic!("{e}"));
    let said = first_start(
        VOLUME_MIB << 20,
        Bound {
            bytes: crate::inplace::bound::least(VOLUME_MIB << 20, 0).total(),
            dirty_data_max: 0,
        },
    );
    assert_eq!(
        (said.image, said.share, said.over()),
        (8 << 20, 1 << 20, 7 << 20)
    );
    // 16 MiB over the least: the share 17 MiB, within it.
    let over_least = crate::inplace::bound::least(VOLUME_MIB << 20, 0).total() + (16 << 20);
    first_start_counted(VOLUME_MIB, Some(over_least)).unwrap_or_else(|e| panic!("{e}"));
    let said = first_start(
        VOLUME_MIB << 20,
        Bound {
            bytes: over_least,
            dirty_data_max: 0,
        },
    );
    assert_eq!((said.share, said.over()), (17 << 20, 0));
    // A last chunk in part counts at least a quarter of a chunk.
    let part = first_start(
        (1 << 20) + 4096,
        Bound {
            bytes: 0,
            dirty_data_max: 0,
        },
    );
    assert_eq!(part.image, (1 << 20) + (256 << 10));
}

/// The size given another than the volume's: the test notices.
#[test]
fn the_first_start_test_notices_another_size() {
    caught("9 MiB", first_start_counted(VOLUME_MIB + 1, None));
}

/// What a loss of power does after a demotion is stopped.
#[derive(Debug, Clone, Copy)]
enum Loss {
    All,
    Nothing,
    Seeded(u64),
}

/// The demotion stopped after `step` (as a kill would), then a start
/// in the same boot where `death_first`, then a power cut of each kind
/// and a start in a later boot: the volume is `complete` until the
/// rename (a map left is removed by the start) and `cache` after it,
/// with every block present; every start reads every block as before,
/// and a `cache` one evicts nothing (its first cut not committed); a
/// `complete` one's demotion run again is refused (every region named,
/// M4.2) until a cut is taken and let go, then runs to the end.
fn stopped_at(step: Step, mutants: u8) -> Result<(), String> {
    for death_first in [false, true] {
        for (i, loss) in [Loss::All, Loss::Nothing, Loss::Seeded(5)]
            .into_iter()
            .enumerate()
        {
            let what = format!("{}, {loss:?}, a death first: {death_first}", step.name());
            let mut rig = Rig::uploaded(40 + i as u64, false);
            let ended = rig.demote(None, mutants, &mut |at| {
                if at == step {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            })?;
            if ended != Demoted::Stopped(step) {
                return Err(format!("{what}: {ended:?}"));
            }
            rig.disk.kill();
            if death_first {
                let (mut store, control, stale) = rig.start(BOOT, true)?;
                let volume = Volume::read(&rig.disk).map_err(|e| e.to_string())?;
                let switched = matches!(step, Step::Rename | Step::Sync);
                let want_stale = matches!(step, Step::Map | Step::Synced | Step::New);
                let want = if switched {
                    Policy::Cache
                } else {
                    Policy::Complete
                };
                if volume.policy != want || stale != want_stale {
                    return Err(format!(
                        "{what}: {:?}, stale map removed {stale}",
                        volume.policy
                    ));
                }
                rig.check(&mut store, &format!("{what}, the same boot"))?;
                if switched {
                    all_present(&store, &control, &what)?;
                    evicts_nothing(&mut store, &format!("{what}, the same boot"))?;
                }
                drop(store);
                rig.disk.kill();
            }
            match loss {
                Loss::All => rig.disk.power_cut(LoseAll),
                Loss::Nothing => rig.disk.power_cut(KeepAll),
                Loss::Seeded(seed) => rig.disk.power_cut(SeededCut::new(seed)),
            }
            let (mut store, control, _) = rig
                .start(LATER, true)
                .map_err(|e| format!("{what}: after the cut: {e}"))?;
            rig.check(&mut store, &format!("{what}, after the cut"))?;
            if store.cache_figures().is_some() {
                all_present(&store, &control, &what)?;
                evicts_nothing(&mut store, &format!("{what}, after the cut"))?;
                continue;
            }
            // Still `complete`: run again, the demotion is refused, every
            // region named; a cut taken and let go, it ends.
            drop(store);
            rig.disk.kill();
            match demotable_with(&rig.disk, DemoteMutants(mutants)) {
                Err(NotDemotable::NotUploaded(_)) => {}
                other => return Err(format!("{what}: run again before a cut: {other:?}")),
            }
            let (mut store, _, _) = rig.start(LATER, true)?;
            super::cuts::group(&mut store, 300, 8, 80);
            let Some(first) = store.held_cuts().last().map(|cut| cut.number) else {
                return Err(format!("{what}: no cut taken"));
            };
            if !store.release_cut(first) {
                return Err(format!("{what}: cut {first} not let go"));
            }
            rig.image = Arc::new(read_all(&mut store)?);
            drop(store);
            rig.disk.kill();
            let ended = rig.demote(None, mutants, &mut go_on)?;
            let (mut store, control, _) = rig.start(LATER, true)?;
            if ended != Demoted::Done || store.cache_figures().is_none() {
                return Err(format!("{what}: run again, {ended:?}"));
            }
            rig.check(&mut store, &format!("{what}, run again"))?;
            all_present(&store, &control, &what)?;
        }
    }
    Ok(())
}

#[test]
fn a_demotion_stopped_after_each_step_leaves_a_volume_that_starts() {
    for step in Step::ALL {
        stopped_at(step, 0).unwrap_or_else(|e| panic!("{e}"));
    }
}

/// The volume file switched before the map is synced: stopped after the
/// directory's sync, a power cut loses the map of a `cache` volume,
/// which no start serves.
#[test]
fn the_stop_test_notices_the_switch_before_the_map_is_synced() {
    caught(
        "SWITCH_FIRST at sync",
        stopped_at(Step::Sync, DemoteMutants::SWITCH_FIRST),
    );
}

/// Step 1 re-stamps without naming every region: stopped after the
/// switch, a pass evicts before the first cut commits; stopped before
/// it, the demotion run again is not refused.
#[test]
fn the_stop_test_notices_the_regions_unnamed() {
    for step in [Step::Token, Step::Sync] {
        caught(
            &format!("UNNAMED at {}", step.name()),
            stopped_at(step, DemoteMutants::UNNAMED),
        );
    }
}

/// A death inside step `token`, between its two writes: the intent map
/// re-stamped under the new token and synced, and the new token never
/// written to `volume.start` (here a write of `volume.start` that fails,
/// then the death). `volume.start` holds the old token, so:
///
/// - `demote` run again is refused, the intent map not kept by the last
///   start (`Distrust::Token`), and changes nothing;
/// - the next start serves the volume `complete`, every block as
///   before, distrusts the intent map (begun anew, no committed cut)
///   and, in the same boot, takes up the held cuts' state, which names
///   the old token: its first cut is a delta. In a later boot the state
///   is begun anew and the first cut is whole;
/// - `demote` is still refused after that start (the map names no
///   committed cut), and runs to the end once a cut taken since it is
///   committed and let go.
fn died_inside_token(mutants: u8) -> Result<(), String> {
    for later in [false, true] {
        let what = if later {
            "a later boot"
        } else {
            "the same boot"
        };
        let rig = Rig::uploaded(81 + u64::from(later), false);
        let old = start_token(&rig.disk);
        rig.disk.fail_write_of(START_NAME);
        if let Ok(ended) = rig.demote(None, mutants, &mut go_on) {
            return Err(format!(
                "{what}: volume.start failing, the demotion {ended:?}"
            ));
        }
        rig.disk.kill();
        rig.disk.clear_faults();
        if old.is_none() || start_token(&rig.disk) != old {
            return Err(format!("{what}: volume.start is not the old token"));
        }
        let before = rig.disk.image();
        match demotable_with(&rig.disk, DemoteMutants(mutants)) {
            Err(NotDemotable::NotUploaded(why)) if why == intent::Distrust::Token.to_string() => {}
            other => return Err(format!("{what}: run again: {other:?}")),
        }
        if rig.disk.image() != before {
            return Err(format!("{what}: the refusal changed the directory"));
        }
        if later {
            rig.disk.power_cut(KeepAll);
        }
        let boot = if later { LATER } else { BOOT };
        let (mut store, _, _) = rig.start(boot, true)?;
        if store.cache_figures().is_some() {
            return Err(format!("{what}: started as a cache volume"));
        }
        match (store.cuts_at_start(), later) {
            (Some(CutsTakenUp::TakenUp), false) | (Some(CutsTakenUp::Begun(_)), true) => {}
            (other, _) => return Err(format!("{what}: the held cuts' state: {other:?}")),
        }
        match store.intent_at_start() {
            Some(IntentAtStart::Begun(why)) if *why == intent::Distrust::Token.to_string() => {}
            other => return Err(format!("{what}: the intent map: {other:?}")),
        }
        rig.check(&mut store, what)?;
        super::cuts::group(&mut store, 300, 8, 80);
        let Some(first) = store.held_cuts().last().map(|cut| cut.number) else {
            return Err(format!("{what}: no cut taken"));
        };
        if store.cut_is_whole(first) != later {
            return Err(format!(
                "{what}: the first cut whole: {}",
                store.cut_is_whole(first)
            ));
        }
        drop(store);
        rig.disk.kill();
        match demotable_with(&rig.disk, DemoteMutants(mutants)) {
            Err(NotDemotable::NotUploaded(why)) if why == intent::Distrust::NoBase.to_string() => {}
            other => return Err(format!("{what}: a cut not committed: {other:?}")),
        }
        let (mut store, _, _) = rig.start(boot, true)?;
        if !store.release_cut(first) {
            return Err(format!("{what}: cut {first} not let go"));
        }
        drop(store);
        rig.disk.kill();
        let ended = rig.demote(None, mutants, &mut go_on)?;
        if ended != Demoted::Done {
            return Err(format!("{what}: after the cut committed: {ended:?}"));
        }
    }
    Ok(())
}

#[test]
fn a_death_inside_the_token_step_leaves_demote_refused_until_a_cut_commits() {
    died_inside_token(0).unwrap_or_else(|e| panic!("{e}"));
}

/// The intent map's token not checked: the rerun is not refused.
#[test]
fn the_token_death_test_notices_the_token_not_checked() {
    caught(
        "UNTRUSTED_TAKEN",
        died_inside_token(DemoteMutants::UNTRUSTED_TAKEN),
    );
}

/// The refusals: a `cache` volume, a volume marked failed, one with no
/// intent map (never served with its cuts), one whose intent map names
/// no committed cut, one served after the last start that kept the map,
/// one with a block written after the last cut. Each changes nothing.
fn refusals(mutants: u8) -> Result<(), String> {
    let refused = |rig: &Rig, case: &str, want: fn(&NotDemotable) -> bool| {
        let before = rig.disk.image();
        match demotable_with(&rig.disk, DemoteMutants(mutants)) {
            Err(e) if want(&e) => {}
            other => return Err(format!("{case}: {other:?}")),
        }
        if rig.disk.image() != before {
            return Err(format!("{case}: the refusal changed the directory"));
        }
        Ok(())
    };
    let not_uploaded = |e: &NotDemotable| matches!(e, NotDemotable::NotUploaded(_));
    // A block written after the last cut.
    refused(&Rig::uploaded(61, true), "a region named", not_uploaded)?;
    // A start without the cuts after the last that kept the map.
    let rig = Rig::uploaded(62, false);
    let (store, _, _) = rig.start(BOOT, false)?;
    drop(store);
    rig.disk.kill();
    refused(&rig, "a start that did not keep the map", not_uploaded)?;
    // No intent map, and an intent map with no committed cut.
    let rig = Rig::uploaded(63, false);
    rig.disk
        .remove(intent::INTENT_NAME)
        .map_err(|e| e.to_string())?;
    refused(&rig, "no intent map", not_uploaded)?;
    let fresh = SimDisk::new(65);
    fresh.set_write_unit(4096);
    fresh.set_page_size(4096);
    fresh.set_block_size(Some(4096));
    let config = VolumeConfig {
        volume: *b"a whole volume..",
        size_mib: VOLUME_MIB,
        base: Base::Empty,
        write_unit: 4096,
    };
    create(&fresh, &config).map_err(|e| e.to_string())?;
    let never = Rig {
        disk: fresh,
        region: state::MemRegion::new(state::words_for(
            VOLUME_BLOCKS,
            state::records_for(CUT_BOUND),
        )),
        image: Arc::default(),
    };
    let (mut store, _, _) = never.start(BOOT, true)?;
    let _ = run(&mut store, 1, write_op(300, 1, 0x42));
    drop(store);
    never.disk.kill();
    refused(&never, "no committed cut", not_uploaded)?;
    // Marked failed.
    let rig = Rig::uploaded(66, false);
    rig.disk
        .create(MARKER_NAME)
        .and_then(|mut file| file.sync())
        .map_err(|e| e.to_string())?;
    refused(&rig, "marked failed", |e| matches!(e, NotDemotable::Failed))?;
    // A `cache` volume.
    let rig = Rig::uploaded(67, false);
    rig.demote(None, 0, &mut go_on)?;
    refused(&rig, "a cache volume", |e| {
        matches!(e, NotDemotable::NotComplete)
    })?;
    Ok(())
}

#[test]
fn a_volume_not_known_to_be_a_committed_cut_is_refused_and_left_as_it_was() {
    refusals(0).unwrap_or_else(|e| panic!("{e}"));
}

/// Regions named taken, or an intent map kept by an older start taken:
/// the refusal is not made.
#[test]
fn the_refusal_test_notices_each_check_left_out() {
    for mutant in [DemoteMutants::NAMED_TAKEN, DemoteMutants::UNTRUSTED_TAKEN] {
        caught(&format!("{mutant:#x}"), refusals(mutant));
    }
}

/// Demoted, then served with hydration: every block is present, so the
/// walk fetches nothing and promotes it at once; the next start serves
/// it `complete`, every block as before.
fn round_trip(mutants: u8) -> Result<(), String> {
    let rig = Rig::uploaded(71, false);
    rig.demote(None, mutants, &mut go_on)?;
    let (mut store, control, _) = rig.start(BOOT, true)?;
    store.hydrate(0).map_err(|e| e.to_string())?;
    let mut at = Instant::now();
    let mut done = Vec::new();
    for _ in 0..1000 {
        if store.hydrate_figures().state == HydrateState::Promoted {
            break;
        }
        store.hydrate_turn(at);
        store.poll(&mut done);
        at += Duration::from_millis(10);
    }
    if store.hydrate_figures().state != HydrateState::Promoted {
        return Err(format!("not promoted: {:?}", store.hydrate_figures()));
    }
    if !control.asked().is_empty() {
        return Err(format!("fetched {:?}", control.asked()));
    }
    drop(store);
    rig.disk.kill();
    let (mut store, _, _) = rig.start(LATER, true)?;
    if store.cache_figures().is_some() {
        return Err("not complete after the promotion".into());
    }
    rig.check(&mut store, "promoted again")
}

#[test]
fn a_demoted_volume_is_promoted_again_by_hydration_with_no_fetch() {
    round_trip(0).unwrap_or_else(|e| panic!("{e}"));
    caught("BLOCK_ABSENT", round_trip(DemoteMutants::BLOCK_ABSENT));
}

/// The steps and the plants are named as the command line takes them,
/// and each plant plants its own defect, the one its test catches.
#[test]
fn the_steps_and_the_plants_are_named() {
    let steps: Vec<_> = Step::ALL.iter().map(|step| step.name()).collect();
    assert_eq!(steps, ["token", "map", "synced", "new", "rename", "sync"]);
    for step in Step::ALL {
        assert_eq!(Step::named(step.name()), Some(step));
    }
    assert_eq!(Step::named("remove"), None);
    let plants: Vec<_> = Plant::ALL.iter().map(|plant| plant.name()).collect();
    assert_eq!(
        plants,
        [
            "demote-switch-first",
            "demote-block-absent",
            "demote-named-taken",
            "demote-unnamed"
        ]
    );
    for (plant, bit) in Plant::ALL.into_iter().zip([
        DemoteMutants::SWITCH_FIRST,
        DemoteMutants::BLOCK_ABSENT,
        DemoteMutants::NAMED_TAKEN,
        DemoteMutants::UNNAMED,
    ]) {
        assert_eq!(Plant::named(plant.name()), Some(plant));
        assert_eq!(DemoteMutants::of(&[plant]), DemoteMutants(bit));
    }
    assert_eq!(
        DemoteMutants::of(&Plant::ALL),
        DemoteMutants(
            DemoteMutants::SWITCH_FIRST
                | DemoteMutants::BLOCK_ABSENT
                | DemoteMutants::NAMED_TAKEN
                | DemoteMutants::UNNAMED
        )
    );
}
