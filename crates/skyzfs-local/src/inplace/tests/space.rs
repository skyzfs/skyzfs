//! The free-space and ENOSPC holds (M3 notes, "M3.8: design note",
//! item 1, points 4 to 6; build step 3) on a `complete` volume: a write
//! that meets a full file system is held and tried again, never failed,
//! and a write under the reserve is held until there is room; a release
//! and the timer each let them go; random programs with both holds keep
//! what the volatile-cache disk promises (R9). The `cache` volume's are
//! in `cache.rs`.

use super::*;

/// What `steps` takes of a `cache` volume's tests: poll the store for
/// `ms` milliseconds, gathering what completes.
fn settle_for(store: &mut InPlace<SimDisk>, done: &mut Vec<Completion>, ms: u64) {
    let began = std::time::Instant::now();
    while began.elapsed() < Duration::from_millis(ms) {
        store.wait(done, Duration::from_millis(5));
        std::thread::yield_now();
    }
}

/// Wait, for at most a second, until request `id` is among `done`: the
/// tests' requests end at once once nothing holds them, and a planted
/// defect that never answers one is told in a second, not ten.
fn answered(store: &mut InPlace<SimDisk>, done: &mut Vec<Completion>, id: u64) -> bool {
    let began = std::time::Instant::now();
    while !done.iter().any(|c| c.id.0 == id) {
        if began.elapsed() > Duration::from_secs(1) {
            return false;
        }
        store.wait(done, Duration::from_millis(5));
    }
    true
}

/// Wait, for at most 10 s, until `store` holds `n` writes.
fn until_held(store: &mut InPlace<SimDisk>, done: &mut Vec<Completion>, n: usize) {
    let began = std::time::Instant::now();
    while store.writes_held() < n {
        assert!(
            began.elapsed() < Duration::from_secs(10),
            "{} writes held, not {n}",
            store.writes_held()
        );
        store.wait(done, Duration::from_millis(5));
    }
}

fn write_op(block: u64, byte: u8) -> Op {
    Op::Write {
        offset: block * BLOCK,
        data: Buf::filled(1, byte),
    }
}

fn submit(store: &mut InPlace<SimDisk>, id: u64, op: Op) {
    store
        .submit(Request {
            id: RequestId(id),
            op,
        })
        .expect("submitted");
}

/// The I/O modes these tests run on: the daemon's, and each of the
/// others.
fn each_io() -> impl Iterator<Item = IoMode> {
    [IoMode::default()].into_iter().chain(OTHER_IO)
}

/// A write that returns ENOSPC from the image is held, not failed: the
/// requests that do not overlap it go on (a write that allocates
/// nothing, a read, a flush, which does not wait for it), the status
/// says the ENOSPC hold with the line for the first held write, and
/// the timer tries it again, while the file system is still full and
/// once it has room, when it is written and answered.
fn enospc_held(mutants: u128, io: IoMode) -> Result<(), String> {
    let disk = created(81, 0);
    let mut store = start_io(&disk, mutants, false, io).map_err(|e| e.to_string())?;
    let mut done = Vec::new();
    disk.fill_up(HOME_NAME);
    submit(&mut store, 1, write_op(5, 0x55));
    settle_for(&mut store, &mut done, 50);
    if let Some(c) = done.iter().find(|c| c.id.0 == 1) {
        return Err(format!("the write was answered while held: {:?}", c.result));
    }
    let f = store.space_figures();
    if (f.hold, f.writes_held, f.writes_held_max) != (Some(Hold::Enospc), 1, 1) {
        return Err(format!("not held for ENOSPC: {f:?}"));
    }
    let said = store
        .take_hold_said()
        .ok_or("no line at the first held write")?;
    if !said.contains("ENOSPC") || store.take_hold_said().is_some() {
        return Err(format!("the line, once: {said}"));
    }
    // Block 3 was written at the creation: its write allocates nothing.
    if run(&mut store, 2, write_op(3, 0x34)).result.is_err() {
        return Err("a write that allocates nothing did not go on".into());
    }
    if read(&mut store, 7).map_err(|e| e.to_string())? != vec![0; BLOCK_USIZE] {
        return Err("a read beside the held write".into());
    }
    if run(&mut store, 3, Op::Flush).result.is_err() {
        return Err("a flush did not pass the held write".into());
    }
    // Still full: tried again and held again, with its age kept.
    std::thread::sleep(Duration::from_millis(20));
    store.space_timer();
    settle_for(&mut store, &mut done, 20);
    let f = store.space_figures();
    if f.writes_held != 1 || f.held_oldest_ms < 20 {
        return Err(format!("held again: {f:?}"));
    }
    disk.make_room();
    store.space_timer();
    if !answered(&mut store, &mut done, 1) {
        return Err("the write was not answered once there was room".into());
    }
    let c = done.iter().find(|c| c.id.0 == 1).ok_or("gone")?;
    if c.result.is_err() {
        return Err(format!("the held write failed: {:?}", c.result));
    }
    if read(&mut store, 5).map_err(|e| e.to_string())? != vec![0x55; BLOCK_USIZE] {
        return Err("the held write did not reach the image".into());
    }
    let f = store.space_figures();
    if (f.hold, f.writes_held, f.writes_held_max) != (None, 0, 1) || store.is_failed() {
        return Err(format!("after the hold: {f:?}"));
    }
    Ok(())
}

#[test]
fn a_write_that_meets_enospc_is_held_and_tried_again_on_the_timer() {
    for io in each_io() {
        enospc_held(0, io).unwrap_or_else(|e| panic!("{io:?}: {e}"));
    }
}

/// Each defect of the ENOSPC hold fails its test: ENOSPC that fails
/// the volume as before M3.8; a held write lost, or answered before it
/// is written; a timer that does not try the held writes again.
#[test]
fn the_enospc_test_notices_each_defect_of_the_hold() {
    for mutant in [
        Mutants::ENOSPC_FAILS,
        Mutants::HELD_LOST,
        Mutants::HELD_ACKED,
        Mutants::TIMER_NOT_RETRYING,
    ] {
        for io in each_io() {
            assert!(
                enospc_held(mutant, io).is_err(),
                "mutant {mutant:#x} not noticed on {io:?}"
            );
        }
    }
}

/// `zfs_dirty_data_max` as these tests tell the store: 1 MiB, so the
/// reserve is the floor of 3 MiB in whole regions, 4 MiB.
const DIRTY: u64 = 1 << 20;
const RESERVE: u64 = 4 << 20;

/// A write that allocates is held while the free space the timer read
/// is under the reserve, the floor *F*; one that allocates nothing goes
/// on; with no value of `zfs_dirty_data_max` known a `complete` volume
/// has no reserve and holds nothing (Q6). The timer that finds room
/// lets it go.
fn reserve_held(mutants: u128, io: IoMode) -> Result<(), String> {
    let disk = created(82, 0);
    let mut store = start_io(&disk, mutants, false, io).map_err(|e| e.to_string())?;
    let mut done = Vec::new();
    // No reserve: nothing held whatever the free space.
    disk.set_free(Some(0));
    store.space_timer();
    if store.space_figures().reserve != 0 || run(&mut store, 1, write_op(9, 0x99)).result.is_err() {
        return Err("held with no reserve".into());
    }
    store.set_dirty_data_max(Some(DIRTY));
    disk.set_free(Some(RESERVE - 1));
    store.space_timer();
    submit(&mut store, 2, write_op(5, 0x55));
    settle_for(&mut store, &mut done, 50);
    if done.iter().any(|c| c.id.0 == 2) {
        return Err("a write under the reserve was not held".into());
    }
    let f = store.space_figures();
    let want = (Some(Hold::FreeSpace), 1, RESERVE - 1, RESERVE);
    if (f.hold, f.writes_held, f.fs_free, f.reserve) != want {
        return Err(format!("not held for free space: {f:?}"));
    }
    if !store
        .take_hold_said()
        .is_some_and(|said| said.contains("free-space hold"))
    {
        return Err("no line at the first held write".into());
    }
    if run(&mut store, 3, write_op(9, 0x9a)).result.is_err() {
        return Err("a write that allocates nothing did not go on".into());
    }
    // A write behind it, on its block, waits for it.
    submit(&mut store, 4, write_op(5, 0x56));
    settle_for(&mut store, &mut done, 20);
    if done.iter().any(|c| c.id.0 == 4) {
        return Err("a write passed the held write on its block".into());
    }
    disk.set_free(Some(RESERVE));
    store.space_timer();
    for id in [2, 4] {
        if !answered(&mut store, &mut done, id) {
            return Err(format!("write {id} not answered once there was room"));
        }
    }
    if done.iter().any(|c| c.result.is_err()) {
        return Err(format!("a write failed: {done:?}"));
    }
    if read(&mut store, 5).map_err(|e| e.to_string())? != vec![0x56; BLOCK_USIZE] {
        return Err("the two writes of block 5 out of order".into());
    }
    Ok(())
}

#[test]
fn a_write_under_the_reserve_is_held_until_there_is_room() {
    for io in each_io() {
        reserve_held(0, io).unwrap_or_else(|e| panic!("{io:?}: {e}"));
    }
}

/// A write under the reserve that is not held is noticed, as are a
/// held write lost or answered early.
#[test]
fn the_reserve_test_notices_each_defect_of_the_hold() {
    for mutant in [
        Mutants::RESERVE_IGNORED,
        Mutants::HELD_LOST,
        Mutants::HELD_ACKED,
        Mutants::TIMER_NOT_RETRYING,
    ] {
        for io in each_io() {
            assert!(
                reserve_held(mutant, io).is_err(),
                "mutant {mutant:#x} not noticed on {io:?}"
            );
        }
    }
}

/// A release of a cut runs the held writes again at once, without the
/// timer (item 1, point 6: a release never waits on ZFS, nor on the
/// timer).
fn released(mutants: u128, io: IoMode) -> Result<(), String> {
    let disk = created(83, 0);
    let region = super::cuts::region();
    let mut store = super::cuts::start_on(&disk, mutants, &region, io);
    write(&mut store, 5, 0x55).map_err(|e| e.to_string())?;
    super::cuts::group(&mut store, 100, 7, 70);
    let mut done = Vec::new();
    disk.fill_up(HOME_NAME);
    submit(&mut store, 1, write_op(9, 0x99));
    until_held(&mut store, &mut done, 1);
    disk.make_room();
    if !store.release_cut(1) {
        return Err("cut 1 not released".into());
    }
    settle_for(&mut store, &mut done, 50);
    match done.iter().find(|c| c.id.0 == 1) {
        Some(c) if c.result.is_ok() => Ok(()),
        Some(c) => Err(format!("the held write failed: {:?}", c.result)),
        None => Err("the release did not run the held write again".into()),
    }
}

#[test]
fn a_release_runs_the_held_writes_again() {
    for io in each_io() {
        released(0, io).unwrap_or_else(|e| panic!("{io:?}: {e}"));
    }
    for io in each_io() {
        assert!(
            released(Mutants::RELEASE_NOT_RETRYING, io).is_err(),
            "a release that waits for the timer is not noticed on {io:?}"
        );
    }
}

/// A failed volume fails its held writes with it, and a drop with
/// writes held, and a write waiting behind one, ends: both are left
/// undone, as a kill leaves them, for the kernel to hand to the next
/// server.
#[test]
fn held_writes_fail_with_the_volume_and_a_drop_leaves_them() {
    let disk = created(84, 0);
    let mut store = start_io(&disk, 0, false, IoMode::default()).expect("starts");
    let mut done = Vec::new();
    disk.fill_up(HOME_NAME);
    submit(&mut store, 1, write_op(5, 0x55));
    until_held(&mut store, &mut done, 1);
    store.fail_now();
    assert!(until_done(&mut store, &mut done, 1));
    assert_eq!(done[0].result, Err(BlkError::Failed));
    assert_eq!(store.writes_held(), 0);
    drop(store);

    let disk = created(85, 0);
    let mut store = start_io(&disk, 0, false, IoMode::default()).expect("starts");
    disk.fill_up(HOME_NAME);
    submit(&mut store, 1, write_op(5, 0x55));
    until_held(&mut store, &mut done, 1);
    submit(&mut store, 2, write_op(5, 0x56));
    submit(&mut store, 3, read_op(5));
    let began = std::time::Instant::now();
    drop(store);
    assert!(began.elapsed() < Duration::from_secs(5));
}

fn read_op(block: u64) -> Op {
    Op::Read {
        offset: block * BLOCK,
        buf: Buf::filled(1, 0xEE),
    }
}

/// A step of a program with the space faults.
#[derive(Debug, Clone, Copy)]
enum SpaceStep {
    Write {
        block: u64,
        count: u64,
        byte: u8,
    },
    Zeroes {
        block: u64,
        count: u64,
    },
    Flush,
    Wait,
    /// The image's file system fills ([`SimDisk::fill_up`]).
    Fill,
    /// It has room again.
    Room,
    /// Its free space falls under the reserve.
    Short,
    /// Its free space is above the reserve.
    Plenty,
    /// The free-space timer.
    Timer,
}

/// The blocks a space program works in: more than [`WINDOW`], so that
/// more of its writes allocate.
const SPACE_WINDOW: u64 = 48;

fn space_steps(seed: u64, n: usize) -> Vec<SpaceStep> {
    let mut rng = seed | 1;
    let mut next = move || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    (0..n)
        .map(|_| {
            let z = next();
            let count = 1 + (z >> 8) % 3;
            let block = (z >> 16) % (SPACE_WINDOW - count + 1);
            match z % 20 {
                0..=6 => SpaceStep::Write {
                    block,
                    count,
                    byte: (z >> 24) as u8 | 1,
                },
                7 => SpaceStep::Zeroes { block, count },
                8..=10 => SpaceStep::Flush,
                11 | 12 => SpaceStep::Wait,
                13 => SpaceStep::Fill,
                14 => SpaceStep::Room,
                15 => SpaceStep::Short,
                16 => SpaceStep::Plenty,
                _ => SpaceStep::Timer,
            }
        })
        .collect()
}

/// A block's versions, oldest first, with the newest acknowledged and
/// the one a completed flush covers.
struct Versions {
    all: Vec<Vec<u8>>,
    acked: usize,
    floor: usize,
}

/// A random program of writes, write-zeroes and flushes with the image's
/// file system filling and emptying and its free space falling under
/// the reserve and rising, the timer between, then room, the timer
/// until everything held is answered, and the simulated disk's power
/// cut. No request may fail, and every block must be explained by the
/// volatile-cache disk (R9): a flush covers what was acknowledged when
/// it was received, which a held write is not, so a flush that passes
/// one does not promise it.
fn space_program(seed: u64, mutants: u128, io: IoMode) -> Result<[bool; 2], String> {
    let disk = created(seed, 3);
    let mut store = start_io(&disk, mutants, false, io).map_err(|e| e.to_string())?;
    store.set_dirty_data_max(Some(DIRTY));
    let mut blocks: Vec<Versions> = (0..SPACE_WINDOW)
        .map(|b| Versions {
            all: vec![vec![if b == 3 { 0x33 } else { 0 }; BLOCK_USIZE]],
            acked: 0,
            floor: 0,
        })
        .collect();
    let mut writes: BTreeMap<RequestId, Vec<(usize, usize)>> = BTreeMap::new();
    let mut flushes: BTreeMap<RequestId, Vec<usize>> = BTreeMap::new();
    let mut done = Vec::new();
    // Whether the program held a write for ENOSPC, and for free space.
    let mut seen = [false; 2];
    let settle = |done: &mut Vec<Completion>,
                  blocks: &mut Vec<Versions>,
                  writes: &mut BTreeMap<RequestId, Vec<(usize, usize)>>,
                  flushes: &mut BTreeMap<RequestId, Vec<usize>>|
     -> Result<(), String> {
        for c in done.drain(..) {
            if let Err(e) = c.result {
                return Err(format!("seed {seed}: request {} failed: {e}", c.id.0));
            }
            for (b, version) in writes.remove(&c.id).unwrap_or_default() {
                blocks[b].acked = blocks[b].acked.max(version);
            }
            for (b, mark) in flushes
                .remove(&c.id)
                .unwrap_or_default()
                .into_iter()
                .enumerate()
            {
                blocks[b].floor = blocks[b].floor.max(mark);
            }
        }
        Ok(())
    };
    for (id, step) in (1u64..).zip(space_steps(seed, 60)) {
        let request = |op| Request {
            id: RequestId(id),
            op,
        };
        let mut version = |blocks: &mut Vec<Versions>, block: u64, count: u64, byte: u8| {
            let mut mine = Vec::new();
            for b in block..block + count {
                let versions = &mut blocks[b as usize].all;
                versions.push(vec![byte; BLOCK_USIZE]);
                mine.push((b as usize, versions.len() - 1));
            }
            writes.insert(RequestId(id), mine);
        };
        match step {
            SpaceStep::Write { block, count, byte } => {
                version(&mut blocks, block, count, byte);
                store
                    .submit(request(Op::Write {
                        offset: block * BLOCK,
                        data: Buf::filled(count as usize, byte),
                    }))
                    .map_err(|e| e.to_string())?;
            }
            SpaceStep::Zeroes { block, count } => {
                version(&mut blocks, block, count, 0);
                store
                    .submit(request(Op::WriteZeroes {
                        offset: block * BLOCK,
                        len: count * BLOCK,
                    }))
                    .map_err(|e| e.to_string())?;
            }
            SpaceStep::Flush => {
                flushes.insert(RequestId(id), blocks.iter().map(|b| b.acked).collect());
                store
                    .submit(request(Op::Flush))
                    .map_err(|e| e.to_string())?;
            }
            SpaceStep::Wait => {
                store.wait(&mut done, Duration::from_millis(5));
            }
            SpaceStep::Fill => disk.fill_up(HOME_NAME),
            SpaceStep::Room => disk.make_room(),
            SpaceStep::Short => disk.set_free(Some(RESERVE / 2)),
            SpaceStep::Plenty => disk.set_free(Some(RESERVE * 4)),
            SpaceStep::Timer => store.space_timer(),
        }
        store.poll(&mut done);
        settle(&mut done, &mut blocks, &mut writes, &mut flushes)?;
        match store.space_figures().hold {
            Some(Hold::Enospc) => seen[0] = true,
            Some(Hold::FreeSpace) => seen[1] = true,
            None => {}
        }
    }
    disk.make_room();
    disk.set_free(Some(RESERVE * 4));
    let began = std::time::Instant::now();
    while store.in_flight() > 0 {
        if began.elapsed() > Duration::from_secs(10) {
            let left = (store.in_flight(), store.writes_held());
            std::mem::forget(store);
            return Err(format!(
                "seed {seed}: (in flight, held) {left:?} after room"
            ));
        }
        store.space_timer();
        store.wait(&mut done, Duration::from_millis(5));
        settle(&mut done, &mut blocks, &mut writes, &mut flushes)?;
    }
    if store.is_failed() {
        return Err(format!("seed {seed}: the volume failed"));
    }
    drop(store);
    disk.power_cut(SeededCut::new(seed));
    let mut store = start_io(&disk, 0, false, io).map_err(|e| e.to_string())?;
    for (b, block) in blocks.iter().enumerate() {
        let got = read(&mut store, b as u64).map_err(|e| e.to_string())?;
        let durable = &block.all[block.floor];
        let since = &block.all[block.floor + 1..];
        if let Err(sector) = volatile_cache_explains(&got, durable, since, false) {
            return Err(format!(
                "seed {seed}: block {b}, sector {sector}: {:#04x}, none of {:?}",
                got[sector * 512],
                block.all[block.floor..]
                    .iter()
                    .map(|v| v[sector * 512])
                    .collect::<Vec<_>>()
            ));
        }
    }
    Ok(seen)
}

/// Acceptance (R9 against the model): programs with both holds fail no
/// request and keep what was promised, with each I/O; among them,
/// programs that held writes for ENOSPC and for free space.
#[test]
fn held_writes_keep_what_the_volatile_cache_disk_promises() {
    for io in each_io() {
        let mut seen = [0; 2];
        for seed in 1..=60 {
            let held = space_program(seed, 0, io).unwrap_or_else(|e| panic!("{io:?}: {e}"));
            for (count, held) in seen.iter_mut().zip(held) {
                *count += u32::from(held);
            }
        }
        assert!(seen.iter().all(|&n| n >= 10), "{io:?}: holds seen {seen:?}");
    }
}

/// The programs notice each defect of the holds.
#[test]
fn the_space_programs_notice_each_defect_of_the_holds() {
    for mutant in [
        Mutants::ENOSPC_FAILS,
        Mutants::HELD_LOST,
        Mutants::HELD_ACKED,
        Mutants::TIMER_NOT_RETRYING,
    ] {
        let noticed = (1..=60).any(|seed| space_program(seed, mutant, IoMode::default()).is_err());
        assert!(noticed, "mutant {mutant:#x} not noticed");
    }
}
