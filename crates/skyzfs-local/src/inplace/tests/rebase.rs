//! A rebase's discard (M3.8 Q8, `skyzfsd rebase --discard-local`) on the
//! simulated disk: what it leaves, a kill at each step and a re-run, the
//! start that finds it begun, and the mark's life until the next advance
//! of the base, each rule with a planted defect that fails its test.

use std::io;
use std::ops::ControlFlow;
use std::sync::Arc;

use super::*;
use crate::fetch::{BaseContent, FakeControl, FakeFetch};
use crate::inplace::present::RebaseMutants;
use crate::inplace::rebase::{
    begin, finish, finish_with, read_record, stored, Discarded, Mode, Record, Stated, Step,
    REBASE_NAME,
};

/// The base the volume was made from.
const OLD: [u8; 32] = [0xc0; 32];
/// The head the operator approved.
const HEAD: [u8; 32] = [0x4e; 32];
const BOOT: [u8; 16] = *b"the tests' boot.";
const PENDING: PendingCut = PendingCut {
    cut: CommittedCut {
        state: [0x5a; 16],
        number: 4,
        group: 40,
    },
    token: Some(*b"the pending tokn"),
};
const ROW: ApprovedRow = ApprovedRow {
    cut: CommittedCut {
        state: [0x77; 16],
        number: 9,
        group: 90,
    },
    commit: Some([0x99; 32]),
    token: Some(*b"another's token."),
};

/// The content every block reads as, whatever base: the fake's.
fn base_block(block: u64, into: &mut [u8]) {
    into.fill(0x80 | (block % 0x7f) as u8);
}

fn base() -> BaseContent {
    Arc::new(base_block)
}

/// A `cache` volume of 2 MiB made from [`OLD`], with blocks 3, 300 and
/// 301 written and flushed, and [`PENDING`] recorded as pending: what a
/// volume stopped with no descent holds.
fn stopped_volume(seed: u64) -> SimDisk {
    let disk = SimDisk::new(seed);
    disk.set_write_unit(4096);
    disk.set_page_size(4096);
    disk.set_block_size(Some(4096));
    let config = VolumeConfig {
        volume: *b"a rebased volume",
        size_mib: 2,
        base: Base::Empty,
        write_unit: 4096,
    };
    create_cache(&disk, &config, OLD).expect("a cache volume");
    let (mut store, _) = start(&disk, RebaseMutants::default()).expect("starts");
    for block in [3, 300, 301] {
        write(&mut store, block, 0x33).expect("written");
    }
    assert!(run(&mut store, 9000, Op::Flush).result.is_ok());
    change_base(&mut store, BaseChange::Pending(PENDING)).expect("pending");
    drop(store);
    disk.kill();
    disk
}

/// Start the volume on `disk` with a fake fetch, with the rebase's
/// `mutants` planted at the open and in the map.
fn start(
    disk: &SimDisk,
    mutants: RebaseMutants,
) -> Result<(InPlace<SimDisk>, FakeControl), OpenError> {
    let lock = lock(disk)?;
    let mut opened = Opened::open_rebase_with(
        disk.clone(),
        lock,
        OpenOptions::default(),
        Mutants::default(),
        mutants,
    )
    .map_err(|(e, _)| e)?;
    let (fetch, control) = FakeFetch::new(base());
    opened.serve_cache(Box::new(fetch), BOOT);
    let mut store = opened.start(None).expect("the start");
    store.plant_rebase(mutants.0);
    Ok((store, control))
}

fn change_base(store: &mut InPlace<SimDisk>, change: BaseChange) -> io::Result<()> {
    store.change_cache_base(change)?;
    store
        .cache_base_changed(true)
        .unwrap_or_else(|| Err(io::Error::other("no change under way")))
}

fn record(disk: &SimDisk) -> Record {
    Record {
        identity: identity_of(disk).expect("an identity"),
        mode: Mode::Discard,
        old_base: OLD,
        old_pending: Some(PENDING),
        approved: Approved {
            head: HEAD,
            row: Some(ROW),
        },
        stated: Stated::Operator,
        start: None,
    }
}

/// Run every step, unless `at` breaks off after one.
fn rebase(disk: &SimDisk, at: Option<Step>, mutants: RebaseMutants) -> Discarded {
    let record = record(disk);
    let mut reached = |step: Step| {
        if Some(step) == at {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    if read_record(disk).expect("readable").is_none()
        && !begin(disk, &record, &mut reached).expect("R1")
    {
        return Discarded::Stopped(Step::Record);
    }
    finish_with(disk, &record, &mut reached, mutants).expect("R2 to R6")
}

fn file_of(disk: &SimDisk, name: &str) -> Option<Vec<u8>> {
    disk.image()
        .into_iter()
        .find(|(n, _)| n == name)
        .map(|(_, bytes)| bytes)
}

/// The state a complete discard leaves, read as the next open reads it.
fn assert_discarded(disk: &SimDisk, case: &str) {
    let found = stored(disk).expect("stored");
    assert_eq!(found.base, HEAD, "{case}: the base is the approved head");
    assert_eq!(found.pending, None, "{case}: no cut pending");
    assert_eq!(
        found.mark,
        Some(RebaseMark::Rebased(record(disk).approved)),
        "{case}: marked rebased with the approved head and row"
    );
    assert_eq!(found.present_bytes, 0, "{case}: nothing present");
    assert_eq!(found.copies_bytes, 0, "{case}: no copies");
    assert_eq!(read_record(disk), Ok(None), "{case}: the record removed");
    let home = file_of(disk, crate::store::HOME_NAME).expect("the image");
    assert!(home.iter().all(|&b| b == 0), "{case}: the image punched");
}

/// The discard leaves a map with the approved head as its base, no cut
/// pending and nothing present, the mark set, the image punched and no
/// record: a start then reads every block through the fetch, from the
/// approved head, and counts nothing of the image.
#[test]
fn a_discard_leaves_the_approved_head_as_the_base_and_nothing_present() {
    let disk = stopped_volume(1);
    let before = stored(&disk).expect("stored");
    assert_eq!(before.base, OLD);
    assert_eq!(before.pending, Some(PENDING));
    assert_eq!(before.present_bytes, 3 * BLOCK);
    let token = crate::volume::start_token(&disk);
    assert_eq!(
        rebase(&disk, None, RebaseMutants::default()),
        Discarded::Done { punched: true }
    );
    assert_discarded(&disk, "a run");
    assert_ne!(crate::volume::start_token(&disk), token, "a new token");
    let (mut store, control) = start(&disk, RebaseMutants::default()).expect("starts");
    assert_eq!(store.cache_base(), Some(HEAD));
    assert_eq!(
        control.base(),
        Some(HEAD),
        "the fetch reads the approved head"
    );
    assert_eq!(store.cache_pending(), None);
    assert_eq!(store.cache_rebased(), Some(record(&disk).approved));
    let figures = store.cache_figures().expect("a cache volume");
    assert_eq!(figures.present_blocks, 0);
    assert_eq!(figures.used_image, 0);
    for block in [3, 300, 301, 0, 511] {
        let done = run(
            &mut store,
            100 + block,
            Op::Read {
                offset: block * BLOCK,
                buf: Buf::filled(1, 0xEE),
            },
        );
        assert!(done.result.is_ok());
        let mut want = vec![0; BLOCK_USIZE];
        base_block(block, &mut want);
        assert_eq!(
            done.buf.expect("a buffer").to_vec(),
            want,
            "block {block} reads the approved head's"
        );
    }
}

/// A file system that cannot deallocate keeps the image's blocks, and
/// the discard says so; nothing else changes.
#[test]
fn a_discard_where_nothing_can_be_punched_says_so() {
    let disk = stopped_volume(2);
    disk.set_deallocation(false);
    assert_eq!(
        rebase(&disk, None, RebaseMutants::default()),
        Discarded::Done { punched: false }
    );
    let found = stored(&disk).expect("stored");
    assert_eq!((found.base, found.present_bytes), (HEAD, 0));
}

/// A kill after each step, then a start, which is refused until the
/// re-run (exit 13 in the daemon), and a re-run, which converges; a kill
/// after the last step leaves the volume to be served. The same after a
/// power cut, since every step syncs what it wrote.
#[test]
fn a_kill_at_any_step_then_a_rerun_converges_and_a_start_between_is_refused() {
    for (seed, step) in Step::ALL.into_iter().enumerate() {
        for power in [false, true] {
            let case = format!("killed at {} (power cut: {power})", step.name());
            let disk = stopped_volume(10 + seed as u64);
            assert_eq!(
                rebase(&disk, Some(step), RebaseMutants::default()),
                Discarded::Stopped(step),
                "{case}"
            );
            if power {
                disk.power_cut(crate::sim::LoseAll);
            } else {
                disk.kill();
            }
            if step == Step::Removed {
                assert_discarded(&disk, &case);
                start(&disk, RebaseMutants::default()).expect("served");
                continue;
            }
            match start(&disk, RebaseMutants::default()) {
                Err(OpenError::RebaseBegun(_)) => {}
                other => panic!("{case}: a start between is {:?}", other.map(|_| ())),
            }
            assert_eq!(
                rebase(&disk, None, RebaseMutants::default()),
                Discarded::Done { punched: true },
                "{case}"
            );
            assert_discarded(&disk, &case);
            start(&disk, RebaseMutants::default()).expect("served after the re-run");
        }
    }
}

/// The refusal at the start reads the record before anything is written:
/// the volume's files are as they were.
#[test]
fn a_start_refused_for_a_rebase_begun_writes_nothing() {
    let disk = stopped_volume(30);
    rebase(&disk, Some(Step::Begun), RebaseMutants::default());
    disk.kill();
    let before = disk.image();
    assert!(matches!(
        start(&disk, RebaseMutants::default()),
        Err(OpenError::RebaseBegun(_))
    ));
    disk.kill();
    assert!(disk.image() == before, "nothing written");
}

/// The defects of the start: the record, and the header marked begun,
/// each refuses it alone.
#[test]
fn a_start_refuses_the_record_alone_and_the_begun_mark_alone() {
    // The record alone: killed after R1.
    let disk = stopped_volume(31);
    rebase(&disk, Some(Step::Record), RebaseMutants::default());
    disk.kill();
    assert!(matches!(
        start(&disk, RebaseMutants::default()),
        Err(OpenError::RebaseBegun(_))
    ));
    let ignores = RebaseMutants(RebaseMutants::OPEN_IGNORES_RECORD);
    assert!(start(&disk, ignores).is_ok(), "the defect serves it");
    // The mark alone: killed after R2, the record taken away.
    let disk = stopped_volume(32);
    rebase(&disk, Some(Step::Begun), RebaseMutants::default());
    disk.kill();
    disk.remove(REBASE_NAME).expect("the record removed");
    assert!(matches!(
        start(&disk, RebaseMutants::default()),
        Err(OpenError::RebaseBegun(_))
    ));
    let ignores = RebaseMutants(RebaseMutants::OPEN_IGNORES_BEGUN);
    assert!(start(&disk, ignores).is_ok(), "the defect serves it");
}

/// R4 syncs the slots before the header: killed between, the header is
/// still marked begun and names the old base.
#[test]
fn the_slots_are_synced_before_the_header() {
    for (mutants, holds) in [
        (RebaseMutants::default(), true),
        (RebaseMutants(RebaseMutants::HEADER_BEFORE_SLOTS), false),
    ] {
        let disk = stopped_volume(40);
        rebase(&disk, Some(Step::Slots), mutants);
        disk.power_cut(crate::sim::LoseAll);
        let found = stored(&disk).expect("stored");
        let begun = matches!(found.mark, Some(RebaseMark::Begun(_))) && found.base == OLD;
        assert_eq!(begun, holds, "{mutants:?}: {found:?}");
    }
}

/// R5 punches only after R4: killed before R4's header, the image still
/// holds what was written.
#[test]
fn the_image_is_punched_only_after_the_map_is_synced() {
    for (mutants, holds) in [
        (RebaseMutants::default(), true),
        (RebaseMutants(RebaseMutants::PUNCH_BEFORE_MAP), false),
    ] {
        let disk = stopped_volume(41);
        rebase(&disk, Some(Step::Slots), mutants);
        disk.power_cut(crate::sim::LoseAll);
        let home = file_of(&disk, crate::store::HOME_NAME).expect("the image");
        let kept = home[3 * BLOCK_USIZE..4 * BLOCK_USIZE]
            .iter()
            .all(|&b| b == 0x33);
        assert_eq!(kept, holds, "{mutants:?}");
    }
}

/// A re-run writes every slot again, whatever the header's mark: a torn
/// R4 whose header is marked rebased before its slots were written (the
/// header-first defect, killed between) is mended by it.
#[test]
fn a_rerun_rewrites_every_slot_under_a_header_marked_rebased() {
    for (mutants, holds) in [
        (RebaseMutants::default(), true),
        (RebaseMutants(RebaseMutants::RERUN_SKIPS_SLOTS), false),
    ] {
        let disk = stopped_volume(42);
        let torn = RebaseMutants(RebaseMutants::HEADER_BEFORE_SLOTS);
        rebase(&disk, Some(Step::Slots), torn);
        disk.power_cut(crate::sim::LoseAll);
        let found = stored(&disk).expect("stored");
        assert!(matches!(found.mark, Some(RebaseMark::Rebased(_))));
        assert_eq!(found.present_bytes, 3 * BLOCK, "the slots as they were");
        rebase(&disk, None, mutants);
        let found = stored(&disk).expect("stored");
        assert_eq!(found.present_bytes == 0, holds, "{mutants:?}");
    }
}

/// R3 writes a new start token: the held cuts' state and the intent map
/// are not taken up by the next start.
#[test]
fn the_discard_writes_a_new_start_token() {
    for (mutants, holds) in [
        (RebaseMutants::default(), true),
        (RebaseMutants(RebaseMutants::NO_NEW_TOKEN), false),
    ] {
        let disk = stopped_volume(43);
        let token = crate::volume::start_token(&disk);
        rebase(&disk, None, mutants);
        assert_eq!(
            crate::volume::start_token(&disk) != token,
            holds,
            "{mutants:?}"
        );
    }
}

/// The mark lives until the next advance of the base: a pending cut
/// keeps it, and the advance clears it in the same header, which is
/// version 3 again.
#[test]
fn a_pending_cut_keeps_the_mark_and_the_advance_clears_it() {
    let version = |disk: &SimDisk| {
        let map = file_of(disk, PRESENT_NAME).expect("the map");
        let page = |c: usize| &map[c * 4096..(c + 1) * 4096];
        let newest = (0..3)
            .max_by_key(|&c| u64::from_le_bytes(page(c)[8..16].try_into().expect("8")))
            .expect("a copy");
        u32::from_le_bytes(page(newest)[24..28].try_into().expect("4"))
    };
    for (mutants, keeps, clears) in [
        (RebaseMutants::default(), true, true),
        (
            RebaseMutants(RebaseMutants::PENDING_CLEARS_MARK),
            false,
            true,
        ),
        (
            RebaseMutants(RebaseMutants::ADVANCE_KEEPS_MARK),
            true,
            false,
        ),
    ] {
        let disk = stopped_volume(44);
        rebase(&disk, None, RebaseMutants::default());
        assert_eq!(version(&disk), 4);
        let (mut store, _) = start(&disk, mutants).expect("starts");
        change_base(&mut store, BaseChange::Pending(PENDING)).expect("pending");
        assert_eq!(store.cache_rebased().is_some(), keeps, "{mutants:?}");
        change_base(&mut store, BaseChange::Advance([0xa1; 32])).expect("advanced");
        assert_eq!(store.cache_rebased().is_none(), clears, "{mutants:?}");
        drop(store);
        disk.kill();
        if clears {
            assert_eq!(version(&disk), 3, "{mutants:?}");
        }
    }
}

/// A record of another volume is refused, with nothing changed.
#[test]
fn a_record_of_another_volume_is_refused() {
    let disk = stopped_volume(45);
    let before = disk.image();
    let other = Record {
        identity: [0x01; 16],
        ..record(&disk)
    };
    let mut on = |_: Step| ControlFlow::Continue(());
    assert!(finish(&disk, &other, &mut on).is_err());
    assert!(disk.image() == before);
}

/// R1's directory sync failed (or the run died before it) after the
/// rename: the re-run finds the record and goes on from R2, which syncs
/// the directory first, so that a power cut after R2 still leaves the
/// record beside the header marked begun, and a re-run converges. The
/// defect leaves the mark with no record: a start refuses it, and no
/// re-run of the daemon's takes it (`skyzfsd rebase` exits 1).
#[test]
fn a_rerun_after_r1s_directory_sync_failed_makes_the_record_durable_first() {
    for (mutants, holds) in [
        (RebaseMutants::default(), true),
        (RebaseMutants(RebaseMutants::RERUN_SKIPS_DIR_SYNC), false),
    ] {
        let disk = stopped_volume(46);
        let record = record(&disk);
        let mut on = |_: Step| ControlFlow::Continue(());
        // The record's sync, then the directory's, which fails.
        disk.fail_sync(1, false);
        assert!(begin(&disk, &record, &mut on).is_err(), "{mutants:?}");
        disk.kill();
        assert_eq!(
            read_record(&disk),
            Ok(Some(record)),
            "{mutants:?}: the rename is seen"
        );
        let mut at_begun = |step: Step| {
            if step == Step::Begun {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        assert_eq!(
            finish_with(&disk, &record, &mut at_begun, mutants),
            Ok(Discarded::Stopped(Step::Begun)),
            "{mutants:?}"
        );
        disk.power_cut(crate::sim::LoseAll);
        let found = stored(&disk).expect("stored");
        assert!(
            matches!(found.mark, Some(RebaseMark::Begun(_))),
            "{mutants:?}: R2 was synced"
        );
        assert!(matches!(
            start(&disk, RebaseMutants::default()),
            Err(OpenError::RebaseBegun(_))
        ));
        let kept = read_record(&disk).expect("readable");
        assert_eq!(kept.is_some(), holds, "{mutants:?}: the record");
        if holds {
            assert_eq!(
                rebase(&disk, None, RebaseMutants::default()),
                Discarded::Done { punched: true }
            );
            assert_discarded(&disk, "a re-run after R1's sync failed");
            start(&disk, RebaseMutants::default()).expect("served after the re-run");
        }
    }
}

/// A volume whose home image the open refuses (here one block longer
/// than the volume) is not rebased: `stored` refuses it as the open
/// does, before the record, and the volume's files are as they were.
#[test]
fn a_home_image_the_open_refuses_is_refused_with_nothing_changed() {
    let disk = stopped_volume(47);
    let mut home = disk.open(crate::store::HOME_NAME).expect("the image");
    let len = home.len().expect("its length");
    home.extend(len + BLOCK).expect("one block more");
    home.sync().expect("synced");
    drop(home);
    disk.kill();
    let before = disk.image();
    assert!(matches!(
        start(&disk, RebaseMutants::default()),
        Err(OpenError::Damaged(_))
    ));
    disk.kill();
    match stored(&disk) {
        Err(crate::inplace::rebase::NotStored::Other(why)) => {
            assert!(why.contains("not of the volume's size"), "{why}")
        }
        other => panic!("stored is {other:?}"),
    }
    disk.kill();
    assert!(disk.image() == before, "nothing written");
    assert_eq!(read_record(&disk), Ok(None));
}
