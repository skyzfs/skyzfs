//! Reviewer's probes (not part of the PR).

use super::*;

fn reads_ok(got: &[u8], block: u64, written: u8) -> bool {
    volatile_cache_explains(got, &base_of(block), &[vec![written; BLOCK_USIZE]], false).is_ok()
}

/// The previous instance's page writes are not synced when it dies.
/// A start (halted after k writes and syncs, or not at all) is followed
/// by a power cut and a start in another boot. Records each outcome
/// rather than stopping at the first.
#[test]
fn probe_f7_start_writes_over_the_durable_copy() {
    let mut refused = Vec::new();
    let mut wrong = Vec::new();
    let mut control_refused = Vec::new();
    let mut runs = 0;
    for first_boot in [BOOT, LATER] {
        for seed in 0..48u64 {
            // Control: the same death and power cut with no start between.
            {
                let disk = cache_disk(400 + seed, 0);
                let io = IoMode::default();
                let (mut store, _c) = start_cache(&disk, 0, io, BOOT, false).expect("starts");
                write(&mut store, 3, 0x33).expect("writes");
                write(&mut store, 300, 0x30).expect("writes");
                drop(store);
                disk.kill();
                disk.power_cut(SeededCut::new(seed));
                if let Err(e) = start_cache(&disk, 0, io, LATER, false) {
                    control_refused.push((seed, e));
                }
            }
            for k in 0..16u64 {
                let disk = cache_disk(400 + seed, 0);
                let io = IoMode::default();
                let (mut store, _c) = start_cache(&disk, 0, io, BOOT, false).expect("starts");
                write(&mut store, 3, 0x33).expect("writes");
                write(&mut store, 300, 0x30).expect("writes");
                drop(store);
                disk.kill();
                disk.halt_after(k);
                let first = start_cache(&disk, 0, io, first_boot, false);
                let first_ok = first.is_ok();
                let first_err = first.as_ref().err().cloned();
                drop(first);
                disk.power_cut(SeededCut::new(seed));
                runs += 1;
                match start_cache(&disk, 0, io, LATER, false) {
                    Err(e) => refused.push((first_boot == BOOT, seed, k, first_err.clone(), e)),
                    Ok((mut store, _c)) => {
                        for (b, byte) in [(3u64, 0x33u8), (300, 0x30)] {
                            let got = content(&mut store, b).expect("reads");
                            if !reads_ok(&got, b, byte) {
                                wrong.push((first_boot == BOOT, seed, k, b, got[0]));
                            }
                        }
                    }
                }
                if first_ok {
                    break;
                }
            }
        }
    }
    println!("F7 runs: {runs}");
    println!("F7 control (no start between) refused: {}", control_refused.len());
    println!("F7 refused restarts: {}", refused.len());
    let mut ks: Vec<(bool, u64)> = refused.iter().map(|r| (r.0, r.2)).collect();
    ks.sort();
    ks.dedup();
    println!("F7 (same boot, k) with a refusal: {ks:?}");
    for r in refused.iter().take(6) {
        println!("F7 refused: same_boot={} seed={} k={} first_err={:?} restart_err={:?}", r.0, r.1, r.2, r.3, r.4);
    }
    println!("F7 wrong blocks: {wrong:?}");
    assert!(
        refused.is_empty() && wrong.is_empty() && control_refused.is_empty(),
        "refused {} wrong {} control {}",
        refused.len(),
        wrong.len(),
        control_refused.len()
    );
}

/// The same with the first start's sync of the map failing (direct I/O,
/// the disk keeping unsynced data), then a power cut.
#[test]
fn probe_f7_start_map_sync_fails_then_power_cut() {
    let mut refused = Vec::new();
    for seed in 0..48u64 {
        let disk = cache_disk(500 + seed, 0);
        let io = IoMode::default();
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
        disk.power_cut(SeededCut::new(seed));
        if let Err(e) = start_cache(&disk, 0, io, LATER, false) {
            refused.push((seed, first_err, e));
        }
    }
    println!("F7b refused restarts: {} of 48", refused.len());
    for r in refused.iter().take(3) {
        println!("F7b refused: {r:?}");
    }
    assert!(refused.is_empty());
}
