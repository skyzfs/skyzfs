
/// A flush over writes into absent blocks, the machine halted after
/// each of its k writes and syncs, then a power cut (many seeds) and a
/// start in another boot: a flush that completed keeps its writes, and
/// every block is the base or the write.
#[test]
fn probe_flush_halted_at_each_step_then_power_cut() {
    let mut bad = Vec::new();
    let mut completed_flushes = 0;
    for threads in [0usize, 4] {
        for k in 0..12u64 {
            for seed in 0..24u64 {
                let disk = cache_disk(100 + seed, 2);
                let io = IoMode::for_tests(true, threads);
                let (mut store, _c) = start_cache(&disk, 0, io, BOOT, false).expect("starts");
                let mut done = Vec::new();
                // Writes into absent blocks across both chunks and pages.
                for (i, b) in [3u64, 4, 255, 256, 300].into_iter().enumerate() {
                    submit(&mut store, 10 + i as u64, write_op(b, 1, 0x40 + i as u8));
                }
                for i in 0..5u64 {
                    let c = completed(&mut store, &mut done, 10 + i);
                    assert!(c.result.is_ok());
                }
                disk.halt_after(k);
                submit(&mut store, 50, Op::Flush);
                // A write during the flush, into an absent block.
                submit(&mut store, 51, write_op(5, 1, 0x55));
                let flush = completed(&mut store, &mut done, 50);
                let flushed = flush.result.is_ok();
                let _ = completed(&mut store, &mut done, 51);
                drop(store);
                disk.power_cut(SeededCut::new(seed));
                let (mut store, _c) = start_cache(&disk, 0, io, LATER, false).expect("restarts");
                if flushed {
                    completed_flushes += 1;
                }
                for (i, b) in [3u64, 4, 255, 256, 300].into_iter().enumerate() {
                    let got = content(&mut store, b).expect("reads");
                    let written = vec![0x40 + i as u8; BLOCK_USIZE];
                    let ok = if flushed {
                        got == written
                    } else {
                        volatile_cache_explains(&got, &base_of(b), &[written], false).is_ok()
                    };
                    if !ok {
                        bad.push((threads, k, seed, b, flushed, got[0]));
                    }
                }
                let got = content(&mut store, 5).expect("reads");
                if volatile_cache_explains(&got, &base_of(5), &[vec![0x55; BLOCK_USIZE]], false)
                    .is_err()
                {
                    bad.push((threads, k, seed, 5, flushed, got[0]));
                }
            }
        }
    }
    println!("completed flushes: {completed_flushes}");
    assert!(bad.is_empty(), "{bad:?}");
}

/// Another boot's start, in the buffered mode, whose sync of the map
/// fails: the next start in the same boot.
#[test]
fn probe_other_boot_start_map_sync_fails_buffered() {
    let mut bad = Vec::new();
    for seed in 0..40u64 {
        let disk = cache_disk(200 + seed, 0);
        let io = IoMode::for_tests(false, 0);
        let (mut store, _c) = start_cache(&disk, 0, io, BOOT, false).expect("starts");
        write(&mut store, 3, 0x33).expect("writes");
        write(&mut store, 300, 0x30).expect("writes");
        drop(store);
        disk.kill();
        disk.fail_sync_of(crate::inplace::PRESENT_NAME);
        let first = start_cache(&disk, 0, io, LATER, false);
        let first_err = first.as_ref().err().cloned();
        drop(first);
        disk.clear_faults();
        disk.kill();
        let (mut store, _c) = start_cache(&disk, 0, io, LATER, false).expect("restarts");
        let taken = store.cache_figures().expect("cache").taken_up;
        for (b, byte) in [(3u64, 0x33u8), (300, 0x30)] {
            let got = content(&mut store, b).expect("reads");
            if !reads_ok(&got, b, byte) {
                bad.push((seed, b, got[0], format!("{first_err:?} {taken:?}")));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

/// The cost of a mark on a large volume's map: every write of a `cache`
/// volume calls it, present or not.
#[test]
fn probe_mark_cost_on_a_large_map() {
    use crate::inplace::present::{PresentMap, Shape};
    for tib in [1u64, 4] {
        let blocks = tib << 28; // 4 KiB blocks in tib TiB
        let shape = Shape::for_volume([7; 16], blocks);
        let mut map = PresentMap::new(shape, BOOT, Mutants::default());
        let _ = map.write_begin();
        map.mark(1000, 1).expect("marks");
        let _ = map.write_begin();
        let n = 200u64;
        let began = std::time::Instant::now();
        for _ in 0..n {
            // Already present: changes nothing.
            map.mark(1000, 1).expect("marks");
        }
        let each = began.elapsed() / n as u32;
        println!("{tib} TiB: {} slots, a mark of a present block: {each:?}", shape.slots);
    }
}

/// A failed volume; an acknowledging open removes the marker, and the
/// daemon dies before the start; the next start is plain, as the
/// lifecycle makes it (lifecycle.rs: "the next start serves without
/// --acknowledge-failure").
#[test]
fn probe_acknowledging_open_then_death() {
    let disk = cache_disk(13, 0);
    let io = IoMode::default();
    let (mut store, _c) = start_cache(&disk, 0, io, BOOT, false).expect("starts");
    write(&mut store, 3, 0x33).expect("writes");
    disk.fail_sync(0, false);
    let flushed = run(&mut store, 90, Op::Flush);
    assert!(flushed.result.is_err(), "the flush fails");
    drop(store);
    disk.clear_faults();
    disk.kill();
    let first = opened(&disk, true, io)
        .map_err(|e| e.to_string())
        .expect("the acknowledging open");
    drop(first);
    disk.kill();
    let (mut store, _c) = start_cache(&disk, 0, io, BOOT, false).expect("a plain start serves");
    let got = content(&mut store, 3).expect("reads");
    let ok = reads_ok(&got, 3, 0x33);
    println!(
        "open, then a death: taken={:?} block 3: {:#04x} ok={ok}",
        store.cache_figures().expect("cache").taken_up,
        got[0]
    );
    assert!(ok, "block 3 is neither the base nor the write");
}

/// A start in the boot that wrote the marks, halted after k writes and
/// syncs, then a power cut and a start in another boot: every block is
/// the base or its write. (A candidate test for N1's "firm after the
/// start's sync".)
#[test]
fn probe_same_boot_start_halted_then_power_cut() {
    let mut bad = Vec::new();
    let mut runs = 0;
    for seed in 0..16u64 {
        for k in 0..12u64 {
            let disk = cache_disk(300 + seed, 0);
            let io = IoMode::default();
            let (mut store, _c) = start_cache(&disk, 0, io, BOOT, false).expect("starts");
            write(&mut store, 3, 0x33).expect("writes");
            write(&mut store, 300, 0x30).expect("writes");
            drop(store);
            disk.kill();
            disk.halt_after(k);
            let first = start_cache(&disk, 0, io, BOOT, false);
            let first_ok = first.is_ok();
            drop(first);
            disk.power_cut(SeededCut::new(seed));
            let (mut store, _c) = start_cache(&disk, 0, io, LATER, false).expect("restarts");
            runs += 1;
            for (b, byte) in [(3u64, 0x33u8), (300, 0x30)] {
                let got = content(&mut store, b).expect("reads");
                if !reads_ok(&got, b, byte) {
                    bad.push((seed, k, b, got[0]));
                }
            }
            if first_ok {
                break;
            }
        }
    }
    println!("same-boot start halted, then a power cut: {runs} runs, bad {bad:?}");
    assert!(bad.is_empty(), "{bad:?}");
}
