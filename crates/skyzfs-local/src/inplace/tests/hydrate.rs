//! Hydration and promotion of a `cache` volume (M3.7; the module docs
//! of `inplace/hydrate.rs`): the walk fills every absent block with the
//! base's bytes, against a base none of whose blocks is zeros, and the
//! map ends all ones; the volume file then says `complete` and the map
//! is gone, and nothing is fetched after; the foreground goes first, a
//! hold stops the walk, and the walk takes none of the free space a
//! foreground write needs (`cache_writes_held_max`); a write during the
//! walk keeps its data; object storage out of reach leaves the volume
//! up, the status `waiting`, and the walk goes on once it is back; the
//! promotion cut short anywhere, at each kill point, then a power cut,
//! leaves a volume that starts and reads every block as it was, and a
//! start removes a stale map; and a cut that counts the whole volume,
//! made while blocks were absent, reads after the promotion as it did
//! before. Each rule has a planted defect that fails
//! its test ([`HydrateMutants`]).
//!
//! The tests' volume is 2 MiB, two chunks, 512 blocks.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::*;
use skyzfs_blk::SubmitErrorKind;

use crate::fetch::{BaseContent, FakeControl, FakeFetch};
use crate::inplace::hydrate::HydrateMutants;
use crate::inplace::space::Hold;
use crate::sim::{Cut, Fate, KeepAll, LoseAll, SeededCut};
use crate::volume::{Policy, Volume, VOLUME_NEW_NAME};

/// The base's commit, as the tests' volumes name it.
const COMMIT: [u8; 32] = [0xc0; 32];
/// The tests' boots.
const BOOT: [u8; 16] = *b"hydration boot..";
const LATER: [u8; 16] = *b"a boot after it.";
/// The volume's blocks.
const BLOCKS: u64 = 512;
/// The turns a test gives the walk, at most.
const TURNS: u64 = 4000;
/// A turn's time: the walk's clock moves this much at each.
const TICK: Duration = Duration::from_millis(10);
/// The I/O on the caller's thread, and on the threads.
const ON_CALLER: IoMode = OTHER_IO[1];
const THREADS: [IoMode; 2] = [ON_CALLER, OTHER_IO[0]];

/// The base: no block of it is zeros, so a block read from a hole, or
/// one marked present and never written, is told from it.
fn base_block(block: u64, into: &mut [u8]) {
    for (i, byte) in into.iter_mut().enumerate() {
        *byte = (block as u8).wrapping_mul(37) ^ (i as u8) ^ 0x3c | 0x01;
    }
}

fn base() -> BaseContent {
    Arc::new(base_block)
}

/// A test's volume: its disk, the blocks written (one byte each), the
/// I/O its starts take, and the held cuts' region where they hold cuts.
struct Rig {
    disk: SimDisk,
    model: BTreeMap<u64, u8>,
    io: IoMode,
    cuts: Option<state::MemRegion>,
    /// The file its held cuts' region is mapped from, in the place of the
    /// memory of `cuts`.
    named: Option<std::path::PathBuf>,
    /// The defects of [`MoreMutants`] its starts have.
    more: u32,
}

impl Rig {
    /// A new `cache` volume of [`BLOCKS`] blocks, nothing present.
    fn new(seed: u64, io: IoMode) -> Self {
        let disk = SimDisk::new(seed);
        disk.set_write_unit(4096);
        disk.set_page_size(4096);
        disk.set_block_size(Some(4096));
        let config = VolumeConfig {
            volume: *b"a cache volume..",
            size_mib: BLOCKS / 256,
            base: Base::Empty,
            write_unit: 4096,
        };
        create_cache(&disk, &config, COMMIT).expect("a cache volume");
        Rig {
            disk,
            model: BTreeMap::new(),
            io,
            cuts: None,
            named: None,
            more: 0,
        }
    }

    /// [`Rig::new`], whose starts hold cuts, as a volume that uploads.
    fn with_cuts(seed: u64) -> Self {
        Rig {
            cuts: Some(state::MemRegion::new(state::words_for(
                BLOCKS,
                state::records_for(super::cuts::TEST_BOUND),
            ))),
            ..Rig::new(seed, ON_CALLER)
        }
    }

    /// The daemon dies, and another takes the volume over in the same
    /// boot.
    fn taken_over(
        &self,
        store: InPlace<SimDisk>,
    ) -> Result<(InPlace<SimDisk>, FakeControl, bool), String> {
        drop(store);
        self.disk.kill();
        self.disk.clear_faults();
        if let Some(region) = &self.cuts {
            region.revive();
        }
        self.start_once(BOOT, 0, false)
    }

    /// Start on the rig's disk in `boot`, with `mutants`; acknowledging
    /// a failure where the start without refuses. Whether the open
    /// removed a stale map comes with the store.
    fn start(
        &self,
        boot: [u8; 16],
        mutants: u128,
    ) -> Result<(InPlace<SimDisk>, FakeControl, bool), String> {
        self.start_once(boot, mutants, false)
            .or_else(|_| self.start_once(boot, mutants, true))
    }

    fn start_once(
        &self,
        boot: [u8; 16],
        mutants: u128,
        acknowledge: bool,
    ) -> Result<(InPlace<SimDisk>, FakeControl, bool), String> {
        let options = OpenOptions {
            acknowledge_failure: acknowledge,
            io: self.io,
            read_ahead: Some(BLOCK),
            hold_cuts: self.cuts.as_ref().map(|region| HoldCuts {
                region: match &self.named {
                    Some(path) => CutRegion::Named(path.clone()),
                    None => CutRegion::Memory(region.clone()),
                },
                boot,
                bound: Some(super::cuts::TEST_BOUND),
                intent_region: Some(super::cuts::TEST_INTENT_REGION),
                intent_header_sync: false,
            }),
            ..OpenOptions::default()
        };
        let lock = lock(&self.disk).map_err(|e| e.to_string())?;
        let mut opened = Opened::open_with(self.disk.clone(), lock, options, Mutants(mutants))
            .map_err(|(e, _)| e.to_string())?;
        let stale = opened.stale_map_removed();
        opened.plant_more(self.more);
        let (fetch, control) = FakeFetch::new(base());
        opened.serve_cache(Box::new(fetch), boot);
        let mut store = opened
            .start_with(None, Mutants(mutants))
            .map_err(|e| e.to_string())?;
        // Imported, and seen to go on (`tests/imports.rs`).
        store.as_if_imported();
        Ok((store, control, stale))
    }

    /// Write `count` blocks from `first` with `byte`, then flush, and
    /// note them.
    fn write(&mut self, store: &mut InPlace<SimDisk>, first: u64, count: u64, byte: u8) {
        let done = run(store, 7000 + first, write_op(first, count, byte));
        assert!(done.result.is_ok(), "write {first}: {:?}", done.result);
        let done = run(store, 8000 + first, Op::Flush);
        assert!(done.result.is_ok(), "flush {first}: {:?}", done.result);
        for block in first..first + count {
            self.model.insert(block, byte);
        }
    }

    /// Every block reads as the rig wrote it, or as the base holds it.
    fn check(&self, store: &mut InPlace<SimDisk>, what: &str) -> Result<(), String> {
        for first in (0..BLOCKS).step_by(64) {
            let done = run(store, 90_000 + first, read_op(first, 64));
            if let Err(e) = done.result {
                return Err(format!("{what}: the read of {first}: {e:?}"));
            }
            let got = done.buf.expect("a buffer").to_vec();
            for (i, block) in (first..first + 64).enumerate() {
                let mut want = vec![0; BLOCK_USIZE];
                match self.model.get(&block) {
                    Some(&byte) => want.fill(byte),
                    None => base_block(block, &mut want),
                }
                if got[i * BLOCK_USIZE..(i + 1) * BLOCK_USIZE] != want[..] {
                    return Err(format!("{what}: block {block} is not what it held"));
                }
            }
        }
        Ok(())
    }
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

/// The blocks the fetch was asked for, in all.
fn asked_blocks(control: &FakeControl) -> u64 {
    control.asked().iter().map(|&(_, count)| count).sum()
}

/// Turn the walk from `at`, a [`TICK`] a turn, taking what the store
/// did after each, until `until` holds or [`TURNS`] have gone; the time
/// reached, or why not.
fn turn_until(
    store: &mut InPlace<SimDisk>,
    at: &mut Instant,
    mut until: impl FnMut(&mut InPlace<SimDisk>) -> bool,
) -> Result<(), String> {
    let mut done = Vec::new();
    for _ in 0..TURNS {
        if until(store) {
            return Ok(());
        }
        store.hydrate_turn(*at);
        store.poll(&mut done);
        *at += TICK;
    }
    if until(store) {
        return Ok(());
    }
    Err(format!(
        "not within {TURNS} turns: {:?}",
        store.hydrate_figures()
    ))
}

/// Turn until hydration is over: promoted, stopped or failed.
fn hydrate_out(store: &mut InPlace<SimDisk>, at: &mut Instant) -> Result<(), String> {
    turn_until(store, at, |store| !store.hydrating())
}

fn promoted(store: &InPlace<SimDisk>) -> bool {
    store.hydrate_figures().state == HydrateState::Promoted
}

/// The walk fills every absent block with the base's bytes, the map
/// ends all ones, and the volume is promoted: its file says `complete`,
/// the map and the new file are gone, and from then on no block is
/// fetched and none evicted. The walk's last fetch is held a while, so
/// that the walk reaches the volume's end with it under way. A start
/// then serves a `complete` volume, every block as it was.
fn hydrated(seed: u64, mutants: u32, io: IoMode) -> Result<(), String> {
    let mut rig = Rig::new(seed, io);
    let (mut store, control, _) = rig.start(BOOT, 0)?;
    store.plant_hydration(mutants);
    rig.write(&mut store, 3, 3, 0x33);
    rig.write(&mut store, 300, 1, 0x44);
    let absent = BLOCKS - 4;
    assert_eq!(store.hydrate(0), Ok(Hydrating::Begun));
    control.hold_block(BLOCKS - 1, true);
    let mut at = Instant::now();
    turn_until(&mut store, &mut at, |store| {
        store.hydrate.walked && store.hydrate_figures().fetched >= absent
    })?;
    for _ in 0..20 {
        store.hydrate_turn(at);
        store.poll(&mut Vec::new());
        at += TICK;
    }
    if promoted(&store) {
        return Err("promoted with a fetch of the walk's under way".into());
    }
    control.hold_block(BLOCKS - 1, false);
    hydrate_out(&mut store, &mut at)?;
    if !promoted(&store) {
        return Err(format!("not promoted: {:?}", store.hydrate_figures()));
    }
    let f = store.hydrate_figures();
    let asked = asked_blocks(&control);
    if (f.fetched, f.filled, f.hydrated, f.total, asked) != (absent, absent, BLOCKS, BLOCKS, absent)
    {
        return Err(format!("{f:?}, asked {asked}, absent {absent}"));
    }
    let volume = Volume::read(&rig.disk).map_err(|e| e.to_string())?;
    if (volume.policy, volume.bound) != (Policy::Complete, None) {
        return Err(format!("the volume file says {volume:?}"));
    }
    let names = rig.disk.list().map_err(|e| e.to_string())?;
    if names
        .iter()
        .any(|name| name == PRESENT_NAME || name == VOLUME_NEW_NAME)
    {
        return Err(format!("left: {names:?}"));
    }
    rig.check(&mut store, "promoted")?;
    if asked_blocks(&control) != asked {
        return Err(format!(
            "fetched after the promotion: {:?}",
            control.asked()
        ));
    }
    store.allow_cache_eviction(true);
    store.space_timer();
    let e = store.evict_figures();
    if (e.evicted, e.passes) != (0, 0) {
        return Err(format!("evicted: {e:?}"));
    }
    drop(store);
    rig.disk.kill();
    let (mut store, _control, stale) = rig.start(BOOT, 0)?;
    if stale || store.cache_figures().is_some() {
        return Err("the start did not serve a complete volume".into());
    }
    rig.check(&mut store, "started again")
}

#[test]
fn hydration_fills_every_absent_block_and_promotes() {
    for (i, io) in THREADS.into_iter().enumerate() {
        hydrated(1 + i as u64, 0, io).unwrap_or_else(|e| panic!("{io:?}: {e}"));
    }
}

/// The test of a planted defect fails, and says why (`--nocapture`).
fn caught(what: &str, result: Result<(), String>) {
    match result {
        Err(e) => eprintln!("{what}: caught: {e}"),
        Ok(()) => panic!("{what} passed"),
    }
}

/// A walk that steps over a block never promotes; one that marks and
/// does not write serves wrong bytes; a promotion as soon as the walk
/// has been round comes with a fetch under way and a block absent.
#[test]
fn the_hydration_test_notices_its_defects() {
    for mutant in [
        HydrateMutants::SKIPS_A_BLOCK,
        HydrateMutants::MARKS_WITHOUT_WRITING,
        HydrateMutants::PROMOTES_EARLY,
    ] {
        caught(&format!("{mutant:#x}"), hydrated(3, mutant, ON_CALLER));
    }
}

/// The walk begins nothing while a read waits for a fetch; a read that
/// comes while the walk's fetches are under way begins its own at once
/// and is answered while they are still held.
fn foreground_first(mutants: u32) -> Result<(), String> {
    let rig = Rig::new(11, ON_CALLER);
    let (mut store, control, _) = rig.start(BOOT, 0)?;
    store.plant_hydration(mutants);
    // Two fetches' worth a second: the walk begins two at a turn, far
    // from block 400 (unlimited, its eight would cover the volume).
    store
        .hydrate(2 * HYDRATE_FETCH_BLOCKS * BLOCK)
        .map_err(|e| e.to_string())?;
    // A read of block 100 waits for its fetch, held.
    control.hold_block(100, true);
    store
        .submit(Request {
            id: RequestId(1),
            op: read_op(100, 1),
        })
        .map_err(|e| format!("{e:?}"))?;
    let asked = control.asked().len();
    let at = Instant::now();
    for k in 0..10 {
        store.hydrate_turn(at + TICK * k);
        store.poll(&mut Vec::new());
    }
    if control.asked().len() != asked {
        return Err(format!(
            "the walk fetched while a read waited: {:?}",
            control.asked()
        ));
    }
    control.hold_block(100, false);
    let mut done = Vec::new();
    if !until_done(&mut store, &mut done, 1) {
        return Err("the read did not end".into());
    }
    // The walk's fetches held, a read of block 400 is fetched at once.
    control.hold(true);
    store.hydrate_turn(at + TICK * 20);
    if store.hydrate.fetching.is_empty() {
        return Err("the walk began nothing".into());
    }
    control.hold(false);
    control.hold_block(0, true);
    control.hold_block(64, true);
    control.hold_block(128, true);
    let before = control.asked().len();
    let began = Instant::now();
    let got = read_within(&mut store, 400, Duration::from_secs(5))?;
    if got.map_err(|e| format!("{e:?}"))? != {
        let mut want = vec![0; BLOCK_USIZE];
        base_block(400, &mut want);
        want
    } {
        return Err("block 400 read wrong".into());
    }
    if control.asked()[before..].first() != Some(&(400, 1))
        || began.elapsed() > Duration::from_secs(5)
    {
        return Err(format!(
            "the read's fetch: {:?}",
            &control.asked()[before..]
        ));
    }
    Ok(())
}

/// A read of `count` blocks from `block`, answered within `limit`.
fn read_within(
    store: &mut InPlace<SimDisk>,
    block: u64,
    limit: Duration,
) -> Result<Result<Vec<u8>, BlkError>, String> {
    let id = 5000 + block;
    store
        .submit(Request {
            id: RequestId(id),
            op: read_op(block, 1),
        })
        .map_err(|e| format!("submit: {e:?}"))?;
    let began = Instant::now();
    let mut done = Vec::new();
    while !done.iter().any(|c: &Completion| c.id.0 == id) {
        if began.elapsed() > limit {
            return Err(format!("the read of block {block} was not answered"));
        }
        store.wait(&mut done, Duration::from_millis(5));
    }
    let done = done.into_iter().find(|c| c.id.0 == id).expect("answered");
    Ok(done.result.map(|()| done.buf.expect("a buffer").to_vec()))
}

#[test]
fn the_foreground_goes_before_the_walk() {
    foreground_first(0).unwrap_or_else(|e| panic!("{e}"));
    caught(
        "foreground_first(HydrateMutants::IGNORES_FOREGROUND)",
        foreground_first(HydrateMutants::IGNORES_FOREGROUND),
    );
}

/// A write held for free space holds the walk (`held`, the free-space
/// hold) and it begins nothing; so does the free space under the
/// reserve and the headroom with no write held; a fill that meets
/// ENOSPC holds it for [`HYDRATE_RETRY`], fails nothing, and the walk
/// goes on once there is room and promotes.
fn held_by(mutants: u32, case: u8) -> Result<(), String> {
    let mut rig = Rig::new(21, ON_CALLER);
    let (mut store, control, _) = rig.start(BOOT, 0)?;
    store.plant_hydration(mutants);
    store.set_dirty_data_max(Some(1 << 20));
    let reserve = store.reserve();
    let headroom = store.hydrate_headroom();
    store.hydrate(0).map_err(|e| e.to_string())?;
    let mut at = Instant::now();
    match case {
        0 => {
            // A write held for free space.
            rig.disk.set_free(Some(reserve / 2));
            store.space_timer();
            store
                .submit(Request {
                    id: RequestId(1),
                    op: write_op(200, 1, 0x20),
                })
                .map_err(|e| format!("{e:?}"))?;
            if store.writes_held() != 1 {
                return Err("the write was not held".into());
            }
        }
        1 => rig.disk.set_free(Some(reserve + headroom / 2)),
        _ => {
            rig.disk.set_free(Some(reserve + headroom * 2));
            rig.disk.fill_up(crate::store::HOME_NAME);
        }
    }
    for _ in 0..10 {
        store.hydrate_turn(at);
        store.poll(&mut Vec::new());
        at += TICK;
    }
    let want = match case {
        0 | 1 => Hold::FreeSpace,
        _ => Hold::Enospc,
    };
    let f = store.hydrate_figures();
    if f.state != HydrateState::Held(want) {
        return Err(format!("{f:?}"));
    }
    let fetched_while_held = if case == 2 {
        // The first fetch met ENOSPC; nothing after it.
        f.fetched > HYDRATE_FETCH_BLOCKS * HYDRATE_IN_FLIGHT as u64
    } else {
        f.fetched > 0
    };
    if fetched_while_held || store.is_failed() {
        return Err(format!(
            "held, it fetched {:?}: {:?}",
            control.asked(),
            store.hydrate_figures()
        ));
    }
    // Room again: the walk goes on and promotes.
    rig.disk.make_room();
    rig.disk.set_free(Some(reserve + headroom * 2));
    store.space_timer();
    at += HYDRATE_RETRY;
    hydrate_out(&mut store, &mut at)?;
    if !promoted(&store) {
        return Err(format!("not promoted: {:?}", store.hydrate_figures()));
    }
    if case == 0 {
        rig.model.insert(200, 0x20);
    }
    rig.check(&mut store, "held, then promoted")
}

#[test]
fn a_hold_or_the_free_space_holds_the_walk() {
    for case in 0..3 {
        held_by(0, case).unwrap_or_else(|e| panic!("case {case}: {e}"));
    }
    caught(
        "held_by(HydrateMutants::IGNORES_HOLDS, 0)",
        held_by(HydrateMutants::IGNORES_HOLDS, 0),
    );
    caught(
        "held_by(HydrateMutants::IGNORES_FREE_SPACE, 1)",
        held_by(HydrateMutants::IGNORES_FREE_SPACE, 1),
    );
}

/// The most writes held at once (`cache_writes_held_max`) is what the
/// foreground's writes make it without hydration: the walk leaves the
/// free space above the reserve and the headroom, so the writes find
/// what they would have found. The file system's free bytes fall with
/// each block made present, from the reserve and half the volume: a
/// walk to the end would take them under the reserve. The walk is slow
/// (a fetch a tenth of a second) and the foreground writes a block a
/// turn from the volume's end down, ahead of it.
fn held_max(hydrate: bool, mutants: u32) -> Result<u64, String> {
    let rig = Rig::new(31, ON_CALLER);
    let (mut store, _control, _) = rig.start(BOOT, 0)?;
    store.plant_hydration(mutants);
    store.set_dirty_data_max(Some(1 << 20));
    let reserve = store.reserve();
    let room = reserve + BLOCKS * BLOCK / 2;
    if hydrate {
        store
            .hydrate(HYDRATE_FETCH_BLOCKS * BLOCK * 10)
            .map_err(|e| e.to_string())?;
    }
    let mut at = Instant::now();
    let mut done = Vec::new();
    for turn in 0..200 {
        let present = store.cache_figures().map_or(0, |f| f.present_blocks);
        rig.disk
            .set_free(Some(room.saturating_sub(present * BLOCK)));
        store.space_timer();
        store.hydrate_turn(at);
        store.poll(&mut done);
        at += TICK;
        if turn < 120 {
            let submitted = store.submit(Request {
                id: RequestId(100 + turn),
                op: write_op(BLOCKS - 1 - turn, 1, 0x50),
            });
            if let Err(e) = submitted {
                if e.kind == SubmitErrorKind::Busy && store.writes_held() > 0 {
                    // The queue is full of held writes.
                    break;
                }
                return Err(format!(
                    "at {turn}: {e:?}, {:?}, {:?}",
                    store.space_figures(),
                    store.hydrate_figures()
                ));
            }
            store.poll(&mut done);
        }
    }
    Ok(store.space_figures().writes_held_max)
}

/// The walk of [`held_max`] is held for the free space at its end.
fn with_walk_held() -> bool {
    let rig = Rig::new(32, ON_CALLER);
    let Ok((mut store, _control, _)) = rig.start(BOOT, 0) else {
        return false;
    };
    let reserve = store.reserve();
    rig.disk.set_free(Some(reserve + BLOCKS * BLOCK / 2));
    store.space_timer();
    if store.hydrate(0).is_err() {
        return false;
    }
    store.hydrate_turn(Instant::now());
    store.hydrate_figures().state == HydrateState::Held(Hold::FreeSpace)
}

#[test]
fn hydration_holds_no_write_the_foreground_would_not() {
    let without = held_max(false, 0).unwrap_or_else(|e| panic!("without: {e}"));
    let with = held_max(true, 0).unwrap_or_else(|e| panic!("with: {e}"));
    assert_eq!(
        with, without,
        "held max with hydration {with}, without {without}"
    );
    assert_eq!(without, 0);
    assert!(with_walk_held(), "the walk was not held for the free space");
    let planted =
        held_max(true, HydrateMutants::IGNORES_FREE_SPACE).unwrap_or_else(|e| panic!("{e}"));
    assert!(planted > without, "a walk to the end held nothing");
}

/// The walk keeps to its rate: by each turn the blocks it asked for are
/// at most one fetch more than the rate allows since the first, and it
/// goes on.
fn rated(mutants: u32) -> Result<(), String> {
    let rig = Rig::new(41, ON_CALLER);
    let (mut store, _control, _) = rig.start(BOOT, 0)?;
    store.plant_hydration(mutants);
    let rate = 256 << 10;
    store.hydrate(rate).map_err(|e| e.to_string())?;
    let first = Instant::now();
    let fetch = HYDRATE_FETCH_BLOCKS * BLOCK;
    for k in 0..40u64 {
        let at = first + Duration::from_millis(100 * k);
        store.hydrate_turn(at);
        store.poll(&mut Vec::new());
        let asked = store.hydrate_figures().fetched * BLOCK;
        let allowed = fetch + rate * k / 10;
        if asked > allowed {
            return Err(format!("at {k}: asked {asked}, allowed {allowed}"));
        }
        if k >= 10 && asked + fetch < rate * k / 10 {
            return Err(format!("at {k}: asked {asked}, behind the rate"));
        }
    }
    Ok(())
}

#[test]
fn the_walk_keeps_to_its_rate() {
    rated(0).unwrap_or_else(|e| panic!("{e}"));
    caught(
        "rated(HydrateMutants::RATE_IGNORED)",
        rated(HydrateMutants::RATE_IGNORED),
    );
}

/// A write made while the walk's fetch of its block is under way keeps
/// its data: the fill leaves a block present (R5, N1).
fn write_kept(mutants: u32) -> Result<(), String> {
    let mut rig = Rig::new(51, ON_CALLER);
    let (mut store, control, _) = rig.start(BOOT, 0)?;
    store.plant_hydration(mutants);
    store.hydrate(0).map_err(|e| e.to_string())?;
    control.hold_block(70, true);
    let mut at = Instant::now();
    store.hydrate_turn(at);
    if !store.hydrate.fetching.contains_key(&64) {
        return Err(format!("the walk's fetches: {:?}", control.asked()));
    }
    rig.write(&mut store, 70, 1, 0x77);
    control.hold_block(70, false);
    hydrate_out(&mut store, &mut at)?;
    rig.check(&mut store, "the write during the walk")?;
    at += TICK;
    let _ = at;
    Ok(())
}

#[test]
fn a_write_during_the_walk_keeps_its_data() {
    write_kept(0).unwrap_or_else(|e| panic!("{e}"));
    caught(
        "write_kept(HydrateMutants::OVERWRITES)",
        write_kept(HydrateMutants::OVERWRITES),
    );
}

/// Object storage out of reach: the walk's fetches do not end, the
/// volume serves its present blocks and takes writes, and the status
/// says `waiting` once one is [`HYDRATE_WAITS`] old; a fetch that ends
/// with an error says `waiting` too, until the walk tries again. Once
/// object storage is back the walk goes on and promotes.
fn out_of_reach(mutants: u32) -> Result<(), String> {
    let mut rig = Rig::new(61, ON_CALLER);
    let (mut store, control, _) = rig.start(BOOT, 0)?;
    store.plant_hydration(mutants);
    rig.write(&mut store, 10, 1, 0x10);
    store.hydrate(0).map_err(|e| e.to_string())?;
    control.hold(true);
    let mut at = Instant::now();
    store.hydrate_turn(at);
    store.poll(&mut Vec::new());
    if store.hydrate_figures().state != HydrateState::Running {
        return Err(format!("{:?}", store.hydrate_figures()));
    }
    at += HYDRATE_WAITS;
    store.hydrate_turn(at);
    if store.hydrate_figures().state != HydrateState::Waiting {
        return Err(format!("not waiting: {:?}", store.hydrate_figures()));
    }
    // The volume is up: a write, a read of a present block.
    rig.write(&mut store, 450, 1, 0x45);
    if read(&mut store, 10).map_err(|e| format!("{e:?}"))? != vec![0x10; BLOCK_USIZE] {
        return Err("block 10 read wrong".into());
    }
    if !store.hydrating() || store.is_failed() {
        return Err("hydration ended".into());
    }
    // Back, but block 300's fetch fails once: `waiting` until the retry.
    control.fail(300, Some(io::ErrorKind::InvalidData));
    control.hold(false);
    turn_until(&mut store, &mut at, |store| {
        store.hydrate.retry_at.is_some()
    })?;
    store.hydrate_turn(at);
    if store.hydrate_figures().state != HydrateState::Waiting {
        return Err(format!("a failed fetch: {:?}", store.hydrate_figures()));
    }
    control.fail(300, None);
    at += HYDRATE_RETRY;
    hydrate_out(&mut store, &mut at)?;
    if !promoted(&store) {
        return Err(format!("not promoted: {:?}", store.hydrate_figures()));
    }
    rig.check(&mut store, "after object storage came back")
}

#[test]
fn object_storage_out_of_reach_leaves_the_volume_up_and_waiting() {
    out_of_reach(0).unwrap_or_else(|e| panic!("{e}"));
    caught(
        "out_of_reach(HydrateMutants::WAIT_UNSHOWN)",
        out_of_reach(HydrateMutants::WAIT_UNSHOWN),
    );
}

/// While a scrub is passed through, the walk's fetches are still filled:
/// it goes on and promotes.
fn through_a_scrub(mutants: u32) -> Result<(), String> {
    let rig = Rig::new(71, ON_CALLER);
    let (mut store, _control, _) = rig.start(BOOT, 0)?;
    store.plant_hydration(mutants);
    store.hydrate(0).map_err(|e| e.to_string())?;
    let mut at = Instant::now();
    store.pass_scrub_through_at(true, at);
    turn_until(&mut store, &mut at, |store| {
        store.pass_scrub_through_at(true, Instant::now());
        !store.hydrating()
    })?;
    if !promoted(&store) {
        return Err(format!("{:?}", store.hydrate_figures()));
    }
    Ok(())
}

#[test]
fn a_scrub_passed_through_does_not_stop_the_walk() {
    through_a_scrub(0).unwrap_or_else(|e| panic!("{e}"));
    caught(
        "through_a_scrub(HydrateMutants::SCRUB_PASSES)",
        through_a_scrub(HydrateMutants::SCRUB_PASSES),
    );
}

/// A `complete` volume has nothing to hydrate: `--hydrate` is taken,
/// begins nothing, and says `promoted`.
#[test]
fn a_complete_volume_has_nothing_to_hydrate() {
    let disk = SimDisk::new(81);
    disk.set_write_unit(4096);
    disk.set_page_size(4096);
    disk.set_block_size(Some(4096));
    let config = VolumeConfig {
        volume: *b"a whole volume..",
        size_mib: 2,
        base: Base::Empty,
        write_unit: 4096,
    };
    create(&disk, &config).expect("a volume");
    let mut store = start(&disk, 0, false).expect("started");
    assert_eq!(store.hydrate(1 << 20), Ok(Hydrating::Complete));
    assert!(!store.hydrating());
    assert!(!store.hydrate_turn(Instant::now()));
    let f = store.hydrate_figures();
    assert_eq!(
        (f.state, f.hydrated, f.total, f.fetched),
        (HydrateState::Promoted, BLOCKS, BLOCKS, 0)
    );
    // Without `--hydrate`, nothing is said.
    let store = start(&disk, 0, false);
    drop(store);
}

/// What a power cut leaves.
#[derive(Debug, Clone, Copy)]
enum Loss {
    All,
    Nothing,
    Seeded(u64),
    /// Nothing unsynced but the last change of a name since the
    /// directory's sync: a file system that keeps a later change of a
    /// name and loses an earlier one (the seeded cuts draw it at times).
    LastName,
}

/// [`Loss::LastName`].
struct LastName;

impl Cut for LastName {
    fn sector(&mut self, _: Option<&str>, _: u64, _: usize) -> Fate {
        Fate::Durable
    }
    fn name(&mut self, index: usize, pending: usize) -> bool {
        index + 1 == pending
    }
    fn length(&mut self, _: Option<&str>) -> bool {
        false
    }
}

fn power_cut(disk: &SimDisk, loss: Loss) {
    match loss {
        Loss::All => disk.power_cut(LoseAll),
        Loss::Nothing => disk.power_cut(KeepAll),
        Loss::Seeded(seed) => disk.power_cut(SeededCut::new(seed)),
        Loss::LastName => disk.power_cut(LastName),
    }
}

/// Hydrate the rig's volume until every block is present and none of
/// the walk's fetches is under way: the promotion comes at the next
/// turn.
fn up_to_the_promotion(
    rig: &mut Rig,
    mutants: u32,
) -> Result<(InPlace<SimDisk>, FakeControl, Instant), String> {
    let (mut store, control, _) = rig.start(BOOT, 0)?;
    store.plant_hydration(mutants);
    rig.write(&mut store, 5, 2, 0x55);
    store.hydrate(0).map_err(|e| e.to_string())?;
    let mut at = Instant::now();
    turn_until(&mut store, &mut at, |store| {
        store.cache_figures().map_or(0, |f| f.present_blocks) == BLOCKS
            && store.hydrate.fetching.is_empty()
    })?;
    Ok((store, control, at))
}

/// The losses each cut short is followed by.
fn losses(seed: u64) -> Vec<Loss> {
    let mut losses = vec![Loss::All, Loss::Nothing, Loss::LastName];
    losses.extend((0..6).map(|i| Loss::Seeded(seed * 16 + i)));
    losses
}

/// How the promotion is cut short: the machine halts after `n` writes
/// and syncs (its creations, renames and removals fail with them), or
/// the sync after the next `n` syncs fails, and every one after it,
/// which leaves the changes of names made before it unsynced.
#[derive(Debug, Clone, Copy)]
enum Short {
    Halt(u64),
    SyncFails(u64),
}

/// The promotion cut short anywhere: at each write and sync of it (the
/// image's sync, the map's, the new file's write and sync, the
/// directory's syncs), or not at all; then a power cut of each kind,
/// right away or after a death and a start in the same boot. Every
/// start serves, `cache` or `complete`, and every block reads as it
/// was; a `cache` one hydrated again promotes.
fn promotion_cut_short(mutants: u32) -> Result<(), String> {
    for n in 0..12 {
        let mut whole = false;
        for short in [Short::Halt(n), Short::SyncFails(n)] {
            for loss in losses(n) {
                for death_first in [false, true] {
                    let what = format!("{short:?}, {loss:?}, a death first: {death_first}");
                    let ended = cut_short(n, short, loss, death_first, mutants)
                        .map_err(|e| format!("{what}: {e}"))?;
                    if let Short::Halt(_) = short {
                        whole = ended;
                    }
                }
            }
        }
        if whole {
            return Ok(());
        }
    }
    Err("the promotion never ended".into())
}

/// One run of [`promotion_cut_short`]: whether the promotion ended.
fn cut_short(
    seed: u64,
    short: Short,
    loss: Loss,
    death_first: bool,
    mutants: u32,
) -> Result<bool, String> {
    let mut rig = Rig::new(100 + seed, ON_CALLER);
    let (mut store, _control, mut at) = up_to_the_promotion(&mut rig, mutants)?;
    match short {
        Short::Halt(n) => rig.disk.halt_after(n),
        Short::SyncFails(n) => rig.disk.fail_sync(n, true),
    }
    hydrate_out(&mut store, &mut at)?;
    let whole = promoted(&store);
    drop(store);
    rig.disk.clear_faults();
    if death_first {
        rig.disk.kill();
        let (mut store, _control, _) = rig.start(BOOT, 0)?;
        rig.check(&mut store, "the same boot")?;
    }
    power_cut(&rig.disk, loss);
    let (mut store, _control, _) = rig
        .start(LATER, 0)
        .map_err(|e| format!("after the cut: {e}"))?;
    rig.check(&mut store, "after the cut")?;
    if store.cache_figures().is_some() {
        store.hydrate(0).map_err(|e| e.to_string())?;
        let mut at = Instant::now();
        hydrate_out(&mut store, &mut at)?;
        if !promoted(&store) {
            return Err(format!("not promoted again: {:?}", store.hydrate_figures()));
        }
        rig.check(&mut store, "promoted again")?;
    }
    Ok(whole)
}

#[test]
fn a_promotion_cut_short_anywhere_keeps_every_block() {
    promotion_cut_short(0).unwrap_or_else(|e| panic!("{e}"));
}

/// The promotion's order broken fails the test: the map removed first,
/// or before the rename is durable, leaves a `cache` volume with no map,
/// which no start serves; no sync of the image's fills, or of the new
/// file, loses the fills or the file to a power cut.
#[test]
fn the_promotion_test_notices_its_order_broken() {
    for mutant in [
        HydrateMutants::RENAME_UNSYNCED,
        HydrateMutants::MAP_REMOVED_FIRST,
        HydrateMutants::NO_IMAGE_SYNC,
        HydrateMutants::POLICY_UNSYNCED,
    ] {
        caught(&format!("{mutant:#x}"), promotion_cut_short(mutant));
    }
}

/// `serve --kill-at-promote STEP`, on the store: the hook armed at
/// `point`, its kill a halt of the disk (nothing after it lands). It
/// fires once, at its step, and says so. Then a death and a start in the
/// same boot: `new` leaves a `cache` volume, every block present (no
/// fetch), which `--hydrate` promotes at once; `rename` and `sync` a
/// `complete` volume whose stale map the start removes; `remove` a
/// `complete` volume. Then a power cut of each kind and a start in a
/// later boot. Every start reads every block as it was.
fn killed_at(point: PromotePoint, mutants: u32, open_mutants: u128) -> Result<(), String> {
    for (i, loss) in [Loss::All, Loss::Nothing, Loss::Seeded(7)]
        .into_iter()
        .enumerate()
    {
        let what = format!("{}, {loss:?}", point.name());
        let mut rig = Rig::new(200 + i as u64, ON_CALLER);
        let (mut store, _control, mut at) = up_to_the_promotion(&mut rig, mutants)?;
        let fired: Arc<Mutex<Vec<String>>> = Arc::default();
        store.kill_at_promote(
            point,
            Box::new({
                let (disk, fired) = (rig.disk.clone(), fired.clone());
                move |said: &str| {
                    fired.lock().expect("the record").push(said.to_owned());
                    disk.halt_after(0);
                }
            }),
        );
        if store.kill_at_promote_armed() != Some(point) {
            return Err(format!("{what}: not armed"));
        }
        hydrate_out(&mut store, &mut at)?;
        let fired = fired.lock().expect("the record").clone();
        match &fired[..] {
            [said] if said.starts_with(&format!("{}: ", point.name())) => {}
            _ => return Err(format!("{what}: fired {fired:?}")),
        }
        drop(store);
        rig.disk.kill();
        rig.disk.clear_faults();
        let (mut store, control, stale) = rig.start(BOOT, open_mutants)?;
        let volume = Volume::read(&rig.disk).map_err(|e| e.to_string())?;
        let names = rig.disk.list().map_err(|e| e.to_string())?;
        let map_left = names.iter().any(|name| name == PRESENT_NAME);
        let want = match point {
            PromotePoint::New => (Policy::Cache, false, true),
            PromotePoint::Rename | PromotePoint::Sync => (Policy::Complete, true, false),
            PromotePoint::Remove => (Policy::Complete, false, false),
        };
        if (volume.policy, stale, map_left) != want {
            return Err(format!(
                "{what}: {:?}, stale map removed {stale}, map left {map_left}",
                volume.policy
            ));
        }
        rig.check(&mut store, &format!("{what}, the same boot"))?;
        if point == PromotePoint::New {
            if !control.asked().is_empty() {
                return Err(format!("{what}: fetched {:?}", control.asked()));
            }
            store.hydrate(0).map_err(|e| e.to_string())?;
            let mut at = Instant::now();
            hydrate_out(&mut store, &mut at)?;
            if !promoted(&store) || !control.asked().is_empty() {
                return Err(format!("{what}: {:?}", store.hydrate_figures()));
            }
        }
        drop(store);
        power_cut(&rig.disk, loss);
        let (mut store, _control, _) = rig.start(LATER, 0)?;
        rig.check(&mut store, &format!("{what}, after the cut"))?;
    }
    Ok(())
}

#[test]
fn a_kill_at_each_step_of_the_promotion_leaves_a_volume_that_starts() {
    for point in PromotePoint::ALL {
        killed_at(point, 0, 0).unwrap_or_else(|e| panic!("{e}"));
    }
}

/// The map removed first leaves a `cache` volume with no map at `new`,
/// which no start serves; a start that keeps a stale map is noticed.
#[test]
fn the_kill_test_notices_the_map_removed_first_and_a_stale_map_kept() {
    caught(
        "killed_at(PromotePoint::New, HydrateMutants::MAP_REMOVED_FIRST, 0)",
        killed_at(PromotePoint::New, HydrateMutants::MAP_REMOVED_FIRST, 0),
    );
    caught(
        "killed_at(PromotePoint::Sync, 0, Mutants::STALE_MAP_KEPT)",
        killed_at(PromotePoint::Sync, 0, Mutants::STALE_MAP_KEPT),
    );
}

/// When the cut of [`a_whole_cut_across`] is taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Taken {
    /// Before the walk: it is held when the last block is filled.
    Before,
    /// After the walk's end, by the daemon that walked: the open epoch
    /// counts the whole volume when the last block is filled.
    After,
}

/// The start as it was before it looked at who vouches for a whole cut:
/// the defects of the promotion then show in what the cut reads, and not
/// only in its being let go.
const TAKES_ALL: u32 = MoreMutants::UNVOUCHED_WHOLE_TAKEN;

/// The first block the tests of cuts write and read: past the labels of
/// a 1 MiB volume, where `cuts::group` puts its uberblocks.
const PAST_LABELS: u64 = 256;

/// What the uploader reads of held cut `number`, a slice at a time, is
/// the volume as `model` had it, laid over the base: a block the cut
/// leaves out is its base's.
fn cut_reads(
    store: &mut InPlace<SimDisk>,
    number: u64,
    model: &BTreeMap<u64, u8>,
    what: &str,
) -> Result<(), String> {
    let mut held = BTreeMap::new();
    let mut from = Some(0);
    while let Some(first) = from {
        let mut buf = Buf::filled(16, 0xEE);
        let slice = store
            .read_cut_from(number, first, &mut buf)
            .map_err(|e| format!("{what}: cut {number}: {e}"))?;
        for (i, &block) in slice.blocks.iter().enumerate() {
            held.insert(block, buf[i * BLOCK_USIZE..(i + 1) * BLOCK_USIZE].to_vec());
        }
        from = slice.next;
    }
    for block in PAST_LABELS..BLOCKS {
        let mut base = vec![0; BLOCK_USIZE];
        base_block(block, &mut base);
        let want = model
            .get(&block)
            .map_or(base.clone(), |&byte| vec![byte; BLOCK_USIZE]);
        let got = held.get(&block).unwrap_or(&base);
        if *got != want {
            return Err(format!(
                "{what}: cut {number} reads block {block} as {:#x}.., not {:#x}.. as at its \
                 instant",
                got[0], want[0]
            ));
        }
    }
    Ok(())
}

/// A cut that counts the whole volume, of a `cache` volume with blocks
/// absent when the whole was marked, across the hydration to the end and
/// the daemon's death in the same boot: what the uploader reads of it is
/// the volume at its instant. Of the blocks absent then, one is written
/// as soon as the walk has filled it, and one after the walk's end. With
/// `kill`, the daemon dies at that step of the promotion where it comes.
///
/// A held cut makes the promotion wait, which the store says once; once
/// it is let go (its commit), the promotion comes, and the next cut and
/// every block are right across one more death. A cut not yet taken does
/// not: the volume is promoted, and the cut then holds every block.
fn a_whole_cut_across(
    taken: Taken,
    kill: Option<PromotePoint>,
    mutants: u32,
    more: u32,
) -> Result<(), String> {
    const EARLY: u64 = 400;
    const LATE: u64 = 450;
    let what = format!("{taken:?}, killed at {kill:?}");
    let mut rig = Rig::with_cuts(300);
    rig.more = more;
    let (mut store, _control, _) = rig.start(BOOT, 0)?;
    store.plant_hydration(mutants);
    rig.write(&mut store, 300, 2, 0x30);
    let mut at_instant = BTreeMap::new();
    if taken == Taken::Before {
        super::cuts::group(&mut store, 100, 7, 70);
        at_instant = rig.model.clone();
    }
    let fired = Arc::new(Mutex::new(false));
    if let Some(point) = kill {
        let (disk, fired) = (rig.disk.clone(), fired.clone());
        store.kill_at_promote(
            point,
            Box::new(move |_| {
                *fired.lock().expect("the record") = true;
                disk.halt_after(0);
            }),
        );
    }
    store.hydrate(0).map_err(|e| e.to_string())?;
    let mut at = Instant::now();
    turn_until(&mut store, &mut at, |store| {
        !store.present_runs(EARLY, 1).is_empty()
    })?;
    if promoted(&store) {
        return Err(format!("{what}: promoted with the walk under way"));
    }
    rig.write(&mut store, EARLY, 1, 0xE1);
    turn_until(&mut store, &mut at, |store| {
        store.hydrate_figures().hydrated == BLOCKS && store.hydrate.fetching.is_empty()
    })?;
    for _ in 0..50 {
        store.hydrate_turn(at);
        store.poll(&mut Vec::new());
        at += TICK;
    }
    if *fired.lock().expect("the record") {
        (store, _, _) = rig.taken_over(store)?;
    } else {
        let f = store.hydrate_figures();
        let said: Vec<String> = std::iter::from_fn(|| store.take_hold_said()).collect();
        let waits = said
            .iter()
            .filter(|s| s.contains("the promotion to complete waits for held cut 1,"))
            .count();
        let want = match taken {
            Taken::Before => (HydrateState::Running, 1),
            Taken::After => (HydrateState::Promoted, 0),
        };
        if mutants == 0 && ((f.state, waits) != want || f.hydrated != f.total) {
            return Err(format!("{what}: {f:?}, said {said:?}"));
        }
    }
    if taken == Taken::After {
        super::cuts::group(&mut store, 100, 7, 70);
        at_instant = rig.model.clone();
    }
    rig.write(&mut store, LATE, 1, 0xE2);
    cut_reads(
        &mut store,
        1,
        &at_instant,
        &format!("{what}, before the death"),
    )?;
    let (mut store, _control, _) = rig.taken_over(store)?;
    cut_reads(&mut store, 1, &at_instant, &format!("{what}, taken over"))?;

    if !store.release_cut(1) {
        return Err(format!("{what}: cut 1 is not held"));
    }
    store.hydrate(0).map_err(|e| e.to_string())?;
    let mut at = Instant::now();
    hydrate_out(&mut store, &mut at)?;
    if !promoted(&store) {
        return Err(format!("{what}: {:?}", store.hydrate_figures()));
    }
    rig.write(&mut store, EARLY + 1, 1, 0xE3);
    super::cuts::group(&mut store, 200, 8, 80);
    let at_instant = rig.model.clone();
    rig.write(&mut store, EARLY + 2, 1, 0xE4);
    let (mut store, _control, _) = rig.taken_over(store)?;
    if store.cache_figures().is_some() {
        return Err(format!("{what}: not complete at the end"));
    }
    if store
        .held_cuts()
        .iter()
        .map(|c| c.number)
        .collect::<Vec<_>>()
        != [2]
    {
        return Err(format!("{what}: held {:?}", store.held_cuts()));
    }
    // Cut 2 is a delta onto cut 1.
    let mut buf = Buf::filled(1, 0xEE);
    for (block, byte) in [(LATE, 0xE2), (EARLY + 1, 0xE3)] {
        let read = store
            .read_cut(2, block, &mut buf)
            .map_err(|e| e.to_string())?;
        if !read || buf.to_vec() != vec![byte; BLOCK_USIZE] || at_instant[&block] != byte {
            return Err(format!(
                "{what}: cut 2 reads block {block}: {read}, {:#x}",
                buf[0]
            ));
        }
    }
    if store
        .read_cut(2, EARLY + 2, &mut buf)
        .map_err(|e| e.to_string())?
    {
        return Err(format!("{what}: cut 2 holds a block written after it"));
    }
    for block in PAST_LABELS..BLOCKS {
        let done = run(&mut store, 90_000 + block, read_op(block, 1));
        let mut want = vec![0; BLOCK_USIZE];
        match rig.model.get(&block) {
            Some(&byte) => want.fill(byte),
            None => base_block(block, &mut want),
        }
        if done.buf.map(|buf| buf.to_vec()) != Some(want) {
            return Err(format!("{what}: block {block} is not what it held"));
        }
    }
    Ok(())
}

/// Every step at which the promotion can be cut short, and none.
fn kills() -> Vec<Option<PromotePoint>> {
    std::iter::once(None)
        .chain(PromotePoint::ALL.into_iter().map(Some))
        .collect()
}

#[test]
fn a_whole_cut_made_with_blocks_absent_reads_the_same_across_the_promotion() {
    for taken in [Taken::Before, Taken::After] {
        for kill in kills() {
            a_whole_cut_across(taken, kill, 0, 0).unwrap_or_else(|e| panic!("{e}"));
        }
    }
}

/// A promotion over a held cut that counts the whole volume is caught
/// whether it ends or is cut short once the volume file says `complete`,
/// and so is one that leaves the open map as it was before a whole cut:
/// with a start that takes every cut up, by the bytes the cut reads, a
/// write from after its instant; with this one, by the cut let go. A
/// promotion that does not vouch for the whole cuts after it loses one.
#[test]
fn the_test_of_a_whole_cut_notices_a_promotion_that_does_not_look() {
    let wrong_bytes = |what: &str, result: Result<(), String>| match result {
        Err(e) if e.contains("as at its instant") => eprintln!("{what}: caught: {e}"),
        other => panic!("{what}: {other:?}"),
    };
    for kill in kills() {
        if kill != Some(PromotePoint::New) {
            wrong_bytes(
                &format!("PROMOTES_AS_BEFORE, {kill:?}"),
                a_whole_cut_across(
                    Taken::Before,
                    kill,
                    HydrateMutants::PROMOTES_AS_BEFORE,
                    TAKES_ALL,
                ),
            );
        }
    }
    wrong_bytes(
        "PROMOTES_OVER_WHOLE_CUT",
        a_whole_cut_across(
            Taken::Before,
            None,
            HydrateMutants::PROMOTES_OVER_WHOLE_CUT,
            0,
        ),
    );
    wrong_bytes(
        "OPEN_WHOLE_LEFT",
        a_whole_cut_across(Taken::After, None, HydrateMutants::OPEN_WHOLE_LEFT, 0),
    );
    caught(
        "UNVOUCHED",
        a_whole_cut_across(Taken::After, None, HydrateMutants::UNVOUCHED, 0),
    );
}

/// A volume promoted by a daemon from before it looked at the cuts, with
/// a whole cut held then or taken after, by that daemon or by the older
/// one that took over from it: this daemon's start, in the same boot,
/// lets the cut go, with a line, and the next cut holds every block as at
/// its instant. That one is kept across the next start.
#[test]
fn a_whole_cut_an_older_daemon_promoted_over_is_let_go_at_the_start() {
    for (taken, older_again) in [
        (Taken::Before, false),
        (Taken::Before, true),
        (Taken::After, false),
        (Taken::After, true),
    ] {
        let what = format!("{taken:?}, an older start between {older_again}");
        let mut rig = Rig::with_cuts(330);
        let (mut store, _control, _) = rig.start(BOOT, 0).expect("started");
        store.plant_hydration(HydrateMutants::PROMOTES_AS_BEFORE);
        rig.write(&mut store, 300, 1, 0x30);
        if taken == Taken::Before {
            super::cuts::group(&mut store, 100, 7, 70);
        }
        assert_eq!(store.hydrate(0), Ok(Hydrating::Begun));
        hydrate_out(&mut store, &mut Instant::now()).expect("no wait");
        assert!(promoted(&store), "{what}");
        if taken == Taken::After {
            super::cuts::group(&mut store, 100, 7, 70);
        }
        rig.write(&mut store, 400, 1, 0x40);
        if older_again {
            rig.more = TAKES_ALL;
            (store, _, _) = rig.taken_over(store).expect("the older start");
            assert_eq!(store.held_cuts().len(), 1, "{what}");
            // The older start stored no word.
            store.state.as_mut().expect("a state").unvouched_as_before();
            rig.more = 0;
        }
        let (mut store, _control, _) = rig.taken_over(store).expect("this start");
        assert!(store.cache_figures().is_none(), "{what}");
        assert!(store.held_cuts().is_empty(), "{what}");
        assert_eq!(store.cut_figures().abandoned, 1, "{what}");
        let said = store.take_hold_said().expect("a line");
        assert!(said.contains("Cuts [1] are abandoned"), "{what}: {said}");
        super::cuts::group(&mut store, 200, 8, 80);
        let at_instant = rig.model.clone();
        rig.write(&mut store, 401, 1, 0x41);
        let (mut store, _control, _) = rig.taken_over(store).expect("the next start");
        assert_eq!(store.take_hold_said(), None, "{what}");
        assert!(store.cut_is_whole(2), "{what}");
        cut_reads(&mut store, 2, &at_instant, &what).unwrap_or_else(|e| panic!("{e}"));
    }
}

/// The same where the cut state is of the region's version 2, which has
/// no word to vouch with: a start that kept the cut would read a write
/// from after its instant, and this one lets it go. The state stays of
/// version 2, and the next cut holds every block as at its instant.
///
/// Defect: a state of version 2 counts as vouched, and the cut is kept.
#[cfg(target_os = "linux")]
#[test]
fn a_whole_cut_in_a_state_of_version_2_is_let_go_at_the_start() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("cuts");
    let length = || std::fs::metadata(&path).expect("the region").len();
    let mut rig = Rig::with_cuts(340);
    rig.named = Some(path.clone());
    let (mut store, _control, _) = rig.start(BOOT, 0).expect("started");
    rig.write(&mut store, 300, 1, 0x30);
    super::cuts::group(&mut store, 100, 7, 70);
    let at_instant = rig.model.clone();
    drop(store);
    rig.disk.kill();
    state::tests::make_version_2(&path, BLOCKS, super::cuts::TEST_BOUND);
    let version_2 = length();

    // The older daemon, which promotes over the cut, and one like it
    // that takes over and keeps the cut.
    rig.more = TAKES_ALL;
    let (mut store, _control, _) = rig.start(BOOT, 0).expect("the older start");
    assert!(store.cut_is_whole(1), "taken up");
    store.plant_hydration(HydrateMutants::PROMOTES_AS_BEFORE);
    assert_eq!(store.hydrate(0), Ok(Hydrating::Begun));
    hydrate_out(&mut store, &mut Instant::now()).expect("no wait");
    assert!(promoted(&store));
    rig.write(&mut store, 400, 1, 0x40);
    let (mut store, _control, _) = rig.taken_over(store).expect("the older start");
    assert!(store.cache_figures().is_none());
    let read = cut_reads(&mut store, 1, &at_instant, "kept").expect_err("a later write");
    assert!(read.contains("reads block 400 as 0x40"), "{read}");

    rig.more = 0;
    let (mut store, _control, _) = rig.taken_over(store).expect("this start");
    assert!(store.held_cuts().is_empty(), "{:?}", store.held_cuts());
    assert_eq!(store.cut_figures().abandoned, 1);
    let said = store.take_hold_said().expect("a line");
    assert!(said.contains("Cuts [1] are abandoned"), "{said}");
    assert_eq!(length(), version_2, "still of version 2");
    super::cuts::group(&mut store, 200, 8, 80);
    let at_instant = rig.model.clone();
    rig.write(&mut store, 401, 1, 0x41);
    assert!(store.cut_is_whole(2));
    cut_reads(&mut store, 2, &at_instant, "the next cut").unwrap_or_else(|e| panic!("{e}"));
}

/// A volume promoted by an older daemon with two cuts held, the second
/// taken after the whole one: this daemon's start lets both go, and the
/// next cut holds every block as at its instant. Left, the second takes
/// the whole cut's map, counts the whole volume in its place, and reads a
/// write from after its instant.
///
/// CS372: only the cut being uploaded is let go.
#[test]
fn every_cut_an_older_daemon_promoted_over_is_let_go_at_the_start() {
    let mut rig = Rig::with_cuts(350);
    let (mut store, _control, _) = rig.start(BOOT, 0).expect("started");
    store.plant_hydration(HydrateMutants::PROMOTES_AS_BEFORE);
    rig.write(&mut store, 300, 1, 0x30);
    super::cuts::group(&mut store, 100, 7, 70);
    rig.write(&mut store, 301, 1, 0x31);
    super::cuts::group(&mut store, 200, 8, 80);
    assert_eq!(store.held_cuts().len(), 2);
    assert_eq!(store.hydrate(0), Ok(Hydrating::Begun));
    hydrate_out(&mut store, &mut Instant::now()).expect("no wait");
    assert!(promoted(&store));
    rig.write(&mut store, 400, 1, 0x40);
    let (mut store, _control, _) = rig.taken_over(store).expect("this start");
    assert!(store.held_cuts().is_empty(), "{:?}", store.held_cuts());
    assert_eq!(store.cut_figures().abandoned, 2);
    super::cuts::group(&mut store, 300, 9, 90);
    let at_instant = rig.model.clone();
    rig.write(&mut store, 401, 1, 0x41);
    assert!(store.cut_is_whole(3));
    cut_reads(&mut store, 3, &at_instant, "the next cut").unwrap_or_else(|e| panic!("{e}"));
}

/// A promotion killed after it has said in the cut state that its whole
/// cuts hold every block, and before the volume file says `complete`: the
/// next start finds a `cache` volume, whose whole cuts leave the absent
/// blocks to their base, and takes the word back.
///
/// CS371: the word stays, so a daemon from before it could promote over a
/// later whole cut, and this one would then keep that cut.
#[test]
fn a_start_that_finds_the_volume_still_cache_takes_the_word_back() {
    let vouched = |store: &InPlace<SimDisk>| {
        let state = store.state.as_ref().expect("a state");
        state.whole_cuts_vouched()
    };
    let rig = Rig::with_cuts(360);
    let (mut store, _control, _) = rig.start(BOOT, 0).expect("started");
    assert!(!vouched(&store), "as begun");
    let disk = rig.disk.clone();
    store.kill_at_promote(PromotePoint::New, Box::new(move |_| disk.halt_after(0)));
    assert_eq!(store.hydrate(0), Ok(Hydrating::Begun));
    hydrate_out(&mut store, &mut Instant::now()).expect("no wait");
    assert!(vouched(&store), "at the kill");
    let (store, _control, _) = rig.taken_over(store).expect("the next start");
    assert!(store.cache_figures().is_some(), "still a `cache` volume");
    assert!(!vouched(&store), "after the start");
}

/// Once a whole cut is let go the state still holds the epoch that
/// counted the whole volume. A cut taken after it holds only its
/// changes, so the promotion does not wait for that one, and it reads
/// the same across the promotion and a death.
#[test]
fn a_cut_after_the_whole_one_does_not_hold_the_promotion() {
    let mut rig = Rig::with_cuts(310);
    let (mut store, _control, _) = rig.start(BOOT, 0).expect("started");
    rig.write(&mut store, 300, 1, 0x30);
    super::cuts::group(&mut store, 100, 7, 70);
    assert!(store.release_cut(1));
    rig.write(&mut store, 301, 1, 0x31);
    super::cuts::group(&mut store, 200, 8, 80);
    assert_eq!(store.hydrate(0), Ok(Hydrating::Begun));
    let mut at = Instant::now();
    hydrate_out(&mut store, &mut at).expect("no wait");
    assert!(promoted(&store), "{:?}", store.hydrate_figures());
    rig.write(&mut store, 301, 1, 0x32);
    rig.write(&mut store, 400, 1, 0x40);
    let (mut store, _control, _) = rig.taken_over(store).expect("taken over");
    assert!(store.cache_figures().is_none());
    let mut buf = Buf::filled(1, 0xEE);
    assert!(store.read_cut(2, 301, &mut buf).expect("held"));
    assert_eq!(buf.to_vec(), vec![0x31; BLOCK_USIZE]);
    for outside in [300, 400] {
        assert!(!store.read_cut(2, outside, &mut buf).expect("held"));
    }
    assert_eq!(store.take_hold_said(), None);
}

/// A volume whose cuts are never committed (`--hold-cuts` with no
/// uploader) is not promoted while its whole cut is held. It is promoted
/// at the walk's first turns of a later serve that holds no cuts, or of
/// one in another boot, with no fetch.
#[test]
fn a_volume_that_commits_no_cut_is_promoted_by_a_later_serve() {
    for later_boot in [false, true] {
        let mut rig = Rig::with_cuts(320);
        let (mut store, _control, _) = rig.start(BOOT, 0).expect("started");
        rig.write(&mut store, 300, 1, 0x30);
        super::cuts::group(&mut store, 100, 7, 70);
        assert_eq!(store.hydrate(0), Ok(Hydrating::Begun));
        let mut at = Instant::now();
        hydrate_out(&mut store, &mut at).expect_err("waits");
        assert!(run(&mut store, 1, Op::Flush).result.is_ok());
        drop(store);
        rig.disk.kill();
        let boot = if later_boot {
            rig = Rig {
                cuts: Rig::with_cuts(0).cuts,
                ..rig
            };
            LATER
        } else {
            rig.cuts = None;
            BOOT
        };
        let (mut store, control, _) = rig.start(boot, 0).expect("started");
        assert_eq!(store.hydrate(0), Ok(Hydrating::Begun));
        hydrate_out(&mut store, &mut Instant::now()).expect("promoted");
        assert!(promoted(&store) && control.asked().is_empty());
    }
}

/// The kill point at each step fires once, and only there.
#[test]
fn the_promote_points_are_named() {
    for point in PromotePoint::ALL {
        assert_eq!(PromotePoint::named(point.name()), Some(point));
    }
    assert_eq!(PromotePoint::named("punch"), None);
}

/// `serve --plant` of hydration (M3.7, `plant.rs`): the three are named
/// apart from the others ([`Plant::HYDRATION`]), each plants only its
/// own defect of [`HydrateMutants`], which the tests above show their
/// checks catch, and they compose; on a `complete` volume none is
/// planted.
///
/// Mutants: a plant setting another defect, or none; a plant taken on a
/// `complete` volume; [`InPlace::planted`] blind to hydration's.
#[test]
fn the_plants_of_hydration_plant_their_defects() {
    use crate::inplace::Plant;
    let names: Vec<_> = Plant::HYDRATION.iter().map(|plant| plant.name()).collect();
    assert_eq!(
        names,
        ["promote-map-first", "hydrate-evicts", "hydrate-overwrites"]
    );
    for plant in Plant::HYDRATION {
        assert_eq!(Plant::named(plant.name()), Some(plant));
        assert!(plant.cache_only() && plant.hydration(), "{plant:?}");
        assert!(!Plant::ALL.contains(&plant), "{plant:?}");
    }
    assert!(Plant::ALL.iter().all(|plant| !plant.hydration()));
    let disk = SimDisk::new(91);
    disk.set_write_unit(4096);
    disk.set_page_size(4096);
    disk.set_block_size(Some(4096));
    let config = VolumeConfig {
        volume: *b"a whole volume..",
        size_mib: 2,
        base: Base::Empty,
        write_unit: 4096,
    };
    create(&disk, &config).expect("a volume");
    let mut complete = start(&disk, 0, false).expect("started");
    for plant in Plant::HYDRATION {
        assert!(!complete.plant(plant), "{plant:?}");
    }
    assert_eq!(complete.planted(), []);
    assert_eq!(complete.hydrate.mutants, HydrateMutants::default());
    for (plant, bit) in [
        (Plant::PromoteMapFirst, HydrateMutants::MAP_REMOVED_FIRST),
        (Plant::HydrateEvicts, HydrateMutants::EVICTS),
        (Plant::HydrateOverwrites, HydrateMutants::OVERWRITES),
    ] {
        let rig = Rig::new(92, ON_CALLER);
        let (mut store, _control, _) = rig.start(BOOT, 0).expect("started");
        assert!(store.plant(plant), "{plant:?}");
        assert_eq!(store.hydrate.mutants, HydrateMutants(bit), "{plant:?}");
        assert_eq!(store.planted(), [plant]);
    }
    let rig = Rig::new(93, ON_CALLER);
    let (mut store, _control, _) = rig.start(BOOT, 0).expect("started");
    assert!(store.plant(Plant::NoWake));
    assert!(store.plant(Plant::HydrateOverwrites));
    assert!(store.plant(Plant::PromoteMapFirst));
    assert_eq!(
        store.planted(),
        [
            Plant::NoWake,
            Plant::PromoteMapFirst,
            Plant::HydrateOverwrites
        ]
    );
    assert_eq!(
        store.hydrate.mutants,
        HydrateMutants(HydrateMutants::MAP_REMOVED_FIRST | HydrateMutants::OVERWRITES)
    );
}

/// The bytes of the fetches under way (`cache_fetching_bytes`, G2's
/// figure, M3.9's preparation) count the walk's fetches and a read's,
/// go back to 0 once they end, and the most at once
/// (`cache_fetching_bytes_max`) is kept.
fn fetching_counted(more: u32) -> Result<(), String> {
    let rig = Rig::new(13, ON_CALLER);
    let (mut store, control, _) = rig.start(BOOT, 0)?;
    store.plant_more(more);
    let figures = |store: &InPlace<SimDisk>| {
        store
            .cache_figures()
            .map(|f| (f.fetching_bytes, f.fetching_bytes_max))
    };
    if figures(&store) != Some((0, 0)) {
        return Err(format!("before a fetch: {:?}", figures(&store)));
    }
    store
        .hydrate(2 * HYDRATE_FETCH_BLOCKS * BLOCK)
        .map_err(|e| e.to_string())?;
    control.hold(true);
    let at = Instant::now();
    store.hydrate_turn(at);
    let walk: u64 = store
        .hydrate
        .fetching
        .values()
        .map(|&(count, _)| count)
        .sum();
    if walk == 0 {
        return Err("the walk began nothing".into());
    }
    if figures(&store) != Some((walk * BLOCK, walk * BLOCK)) {
        return Err(format!(
            "the walk's {walk} blocks under way: {:?}",
            figures(&store)
        ));
    }
    // A read past the walk's fetches begins one of its own, held too.
    store
        .submit(Request {
            id: RequestId(1),
            op: read_op(400, 1),
        })
        .map_err(|e| format!("{e:?}"))?;
    let Some((now, max)) = figures(&store) else {
        return Err("no figures".into());
    };
    if now <= walk * BLOCK || max != now {
        return Err(format!("with the read's fetch: {now} now, {max} at most"));
    }
    control.hold(false);
    let mut done = Vec::new();
    if !until_done(&mut store, &mut done, 1) {
        return Err("the read did not end".into());
    }
    let began = Instant::now();
    while !store.hydrate.fetching.is_empty() || figures(&store).map(|f| f.0) != Some(0) {
        if began.elapsed() > Duration::from_secs(5) {
            return Err(format!("the fetches did not end: {:?}", figures(&store)));
        }
        store.wait(&mut done, Duration::from_millis(5));
    }
    if figures(&store) != Some((0, max)) {
        return Err(format!("after the fetches: {:?}", figures(&store)));
    }
    Ok(())
}

#[test]
fn the_fetches_under_way_are_counted_in_bytes() {
    fetching_counted(0).unwrap_or_else(|e| panic!("{e}"));
    caught(
        "fetching_counted(MoreMutants::FETCHING_LEAVES_OUT_THE_WALK)",
        fetching_counted(MoreMutants::FETCHING_LEAVES_OUT_THE_WALK),
    );
}
