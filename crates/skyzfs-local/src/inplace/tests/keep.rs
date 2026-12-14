//! A rebase's keep (M3.10, `skyzfsd rebase --keep-local`) on the
//! simulated disk: what it leaves, a kill or a power cut at each point
//! and a re-run, the abort, the free-space figure, and the rules of the
//! run id, the batches and the firming, each with a planted defect that
//! fails its test.

use std::io;
use std::ops::ControlFlow;
use std::sync::{Arc, Mutex};

use super::*;
use crate::fetch::{Fetch, Fetched, Wake};
use crate::inplace::present::{PresentMap, NO_BOOT};
use crate::inplace::rebase::keep::{
    abort, keep_space, keep_space_with, keep_with, AbortError, Aborted, KeepError, KeepMutants,
    KeepRun, Kept,
};
use crate::inplace::rebase::{
    begin, read_record, stored, Mode, Point, Record, Stated, Step, REBASE_NAME,
};
use crate::sim::{BySector, Fate};

/// The base the volume was made from.
const OLD: [u8; 32] = [0xc0; 32];
/// The head the operator approved.
const HEAD: [u8; 32] = [0x4e; 32];
const BOOT: [u8; 16] = *b"the tests' boot.";
const OTHER_BOOT: [u8; 16] = *b"another boot....";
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
/// The volume's blocks: 8 MiB, four rounds of the walker's fetches.
const BLOCKS: u64 = 2048;
/// The blocks written here, with 0x33.
const WRITTEN: [u64; 3] = [3, 300, 301];
/// Blocks that are zeros in the old base and not in the approved head.
const ZEROS: std::ops::RangeInclusive<u64> = 10..=12;
/// The tests' batch: 64 blocks, so that a keep of the volume has several.
const BATCH: u64 = 64 * BLOCK;

/// The old base's block.
fn old_block(block: u64) -> u8 {
    if ZEROS.contains(&block) {
        0
    } else {
        0x40 | (block % 0x3f) as u8
    }
}

/// The approved head's block: another content everywhere.
fn head_block(block: u64) -> u8 {
    0xa0 | (block % 0x1f) as u8
}

/// What every block of the volume must read after a keep.
fn expected(block: u64) -> u8 {
    if WRITTEN.contains(&block) {
        0x33
    } else {
        old_block(block)
    }
}

/// A fetch of two bases, by the commit it was told: [`OLD`]'s and
/// [`HEAD`]'s blocks. A fetch ends in its begin. Blocks from `gone` on
/// end with `NotFound` (the old base collected).
#[derive(Clone, Default)]
struct Bases(Arc<Mutex<Shared>>);

#[derive(Default)]
struct Shared {
    commit: Option<[u8; 32]>,
    wake: Option<Wake>,
    ended: Vec<Fetched>,
    asked: Vec<(u64, u64)>,
    gone: Option<u64>,
}

impl Bases {
    fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn asked_blocks(&self) -> u64 {
        self.lock().asked.iter().map(|&(_, count)| count).sum()
    }
}

impl Fetch for Bases {
    fn set_base(&mut self, commit: [u8; 32]) {
        self.lock().commit = Some(commit);
    }

    fn set_wake(&mut self, wake: Wake) {
        self.lock().wake = Some(wake);
    }

    fn begin(&mut self, first: u64, count: u64) {
        let wake = {
            let mut shared = self.lock();
            shared.asked.push((first, count));
            let commit = shared.commit;
            let data = if shared.gone.is_some_and(|gone| first + count > gone) {
                Err(io::ErrorKind::NotFound)
            } else {
                let mut buf = Buf::zeroed(count as usize);
                for (i, block) in buf.chunks_mut(BLOCK_USIZE).enumerate() {
                    let b = first + i as u64;
                    block.fill(match commit {
                        Some(OLD) => old_block(b),
                        Some(HEAD) => head_block(b),
                        _ => 0xee,
                    });
                }
                Ok(buf)
            };
            shared.ended.push(Fetched { first, count, data });
            shared.wake.clone()
        };
        if let Some(wake) = wake {
            wake();
        }
    }

    fn ended(&mut self) -> Vec<Fetched> {
        std::mem::take(&mut self.lock().ended)
    }
}

fn cut_options() -> OpenOptions {
    OpenOptions {
        hold_cuts: Some(HoldCuts {
            region: CutRegion::Memory(state::MemRegion::new(state::words_for(
                BLOCKS,
                state::records_for(64 * BLOCK),
            ))),
            boot: BOOT,
            bound: Some(64 * BLOCK),
            intent_region: Some(64 * BLOCK),
            intent_header_sync: false,
        }),
        ..OpenOptions::default()
    }
}

/// A `cache` volume of 8 MiB made from [`OLD`] and served holding cuts
/// (so that it has an intent map), with [`WRITTEN`] written and flushed,
/// [`PENDING`] recorded as pending and a copies file: what a volume
/// stopped with no descent holds.
fn stopped_volume(seed: u64) -> SimDisk {
    let disk = SimDisk::new(seed);
    disk.set_write_unit(4096);
    disk.set_page_size(4096);
    disk.set_block_size(Some(4096));
    let config = VolumeConfig {
        volume: *b"a kept volume...",
        size_mib: 8,
        base: Base::Empty,
        write_unit: 4096,
    };
    create_cache(&disk, &config, OLD).expect("a cache volume");
    {
        let held = lock(&disk).expect("the lock");
        let mut opened = Opened::open(disk.clone(), held, cut_options())
            .map_err(|(e, _)| e)
            .expect("opens");
        opened.serve_cache(Box::new(Bases::default()), BOOT);
        let mut store = opened.start(None).expect("the start");
        for block in WRITTEN {
            write(&mut store, block, 0x33).expect("written");
        }
        assert!(run(&mut store, 9000, Op::Flush).result.is_ok());
        store
            .change_cache_base(BaseChange::Pending(PENDING))
            .expect("pending");
        store
            .cache_base_changed(true)
            .expect("ended")
            .expect("synced");
    }
    let mut copies = disk
        .create(crate::inplace::COPIES_NAME)
        .expect("a copies file");
    copies.write_at(0, &[0x5c; 8192]).expect("written");
    copies.sync().expect("synced");
    drop(copies);
    disk.sync().expect("the directory");
    disk.kill();
    disk
}

fn record(disk: &SimDisk) -> Record {
    Record {
        identity: identity_of(disk).expect("an identity"),
        mode: Mode::Keep,
        old_base: OLD,
        old_pending: Some(PENDING),
        approved: Approved {
            head: HEAD,
            row: Some(ROW),
        },
        stated: Stated::Operator,
        start: crate::volume::start_token(disk),
    }
}

/// What a run gave: its outcome, the lines it said, and the blocks it
/// asked the fetch for.
struct Ran {
    kept: Result<Kept, KeepError>,
    said: Vec<String>,
    asked: u64,
}

/// R1 where there is no record, then the keep, with `mutants`, broken
/// off at `at`; T names a fresh run id (or `boot` under the defect).
fn keep_run(disk: &SimDisk, at: Option<Point>, mutants: u16, boot: [u8; 16]) -> Ran {
    let found = read_record(disk).expect("readable");
    let record = found.unwrap_or_else(|| record(disk));
    let mut reached = |point: Point| {
        if Some(point) == at {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    if found.is_none() {
        let mut steps = |step: Step| reached(Point::Step(step));
        if !begin(disk, &record, &mut steps).expect("R1") {
            return Ran {
                kept: Ok(Kept::Stopped(Point::Step(Step::Record))),
                said: Vec::new(),
                asked: 0,
            };
        }
    }
    let mut bases = Bases::default();
    let mut said = Vec::new();
    let mut say = |line: &str| said.push(line.to_string());
    let kept = keep_with(
        disk,
        &record,
        KeepRun {
            fetch: &mut bases,
            boot,
            batch_bytes: BATCH,
            say: &mut say,
            reached: &mut reached,
        },
        KeepMutants(mutants),
    );
    Ran {
        kept,
        said,
        asked: bases.asked_blocks(),
    }
}

fn file_of(disk: &SimDisk, name: &str) -> Option<Vec<u8>> {
    disk.image()
        .into_iter()
        .find(|(n, _)| n == name)
        .map(|(_, bytes)| bytes)
}

fn map_of(disk: &SimDisk) -> PresentMap {
    let volume = crate::volume::Volume::read(disk).expect("the volume");
    crate::inplace::start::read_present(disk, &volume, Mutants::default())
        .expect("the map")
        .0
}

/// The blocks a start in `boot` reads otherwise than [`expected`].
fn wrong_blocks(disk: &SimDisk, boot: [u8; 16]) -> Vec<u64> {
    let held = lock(disk).expect("the lock");
    let mut opened = Opened::open(disk.clone(), held, OpenOptions::default())
        .map_err(|(e, _)| e)
        .expect("opens");
    opened.serve_cache(Box::new(Bases::default()), boot);
    let mut store = opened.start(None).expect("the start");
    let mut wrong = Vec::new();
    for first in (0..BLOCKS).step_by(256) {
        let done = run(
            &mut store,
            5000 + first,
            Op::Read {
                offset: first * BLOCK,
                buf: Buf::filled(256, 0xee),
            },
        );
        let data = done.buf.expect("read");
        for (i, block) in data.chunks(BLOCK_USIZE).enumerate() {
            let b = first + i as u64;
            if block.iter().any(|&byte| byte != expected(b)) {
                wrong.push(b);
            }
        }
    }
    drop(store);
    disk.kill();
    wrong
}

/// What a complete keep leaves: base the approved head, no cut pending,
/// the mark rebased, every block present and firm, no record and no
/// copies, every block of the image the volume's own, and a start that
/// reads them so.
fn assert_kept(disk: &SimDisk, case: &str) {
    let found = stored(disk).expect("stored");
    assert_eq!(found.base, HEAD, "{case}: the base is the approved head");
    assert_eq!(found.pending, None, "{case}: no cut pending");
    assert_eq!(
        found.mark,
        Some(RebaseMark::Rebased(record(disk).approved)),
        "{case}: marked rebased"
    );
    assert_eq!(found.present_bytes, BLOCKS * BLOCK, "{case}: every block");
    assert_eq!(found.copies_bytes, 0, "{case}: no copies");
    assert_eq!(read_record(disk), Ok(None), "{case}: the record removed");
    assert!(map_of(disk).all_present_firm(), "{case}: every mark firm");
    let home = file_of(disk, crate::store::HOME_NAME).expect("the image");
    for block in 0..BLOCKS {
        let at = (block * BLOCK) as usize;
        assert!(
            home[at..at + BLOCK_USIZE]
                .iter()
                .all(|&b| b == expected(block)),
            "{case}: block {block} of the image"
        );
    }
    disk.kill();
    assert_eq!(wrong_blocks(disk, OTHER_BOOT), Vec::<u64>::new(), "{case}");
}

/// The keep fetches every absent block from the old base, writes it
/// (zeros too: blocks 10 to 12 are zeros in the old base and not in the
/// approved head, and read zeros after), in batches each said, and
/// leaves the approved head as the base with every block present and
/// firm; the start token is new and the copies are gone.
#[test]
fn a_keep_makes_the_volumes_content_whole_onto_the_approved_head() {
    let disk = stopped_volume(1);
    let token = crate::volume::start_token(&disk);
    let ran = keep_run(&disk, None, 0, BOOT);
    let Ok(Kept::Done { fetched, batches }) = ran.kept else {
        panic!("{:?}", ran.kept);
    };
    assert_eq!(fetched, BLOCKS - WRITTEN.len() as u64, "every absent block");
    assert!(batches >= 4, "{batches} batches of 64 blocks");
    let lines: Vec<String> = (1..=batches)
        .map(|n| format!("keep: batch {n} firm"))
        .collect();
    assert_eq!(ran.said, lines);
    assert_ne!(crate::volume::start_token(&disk), token, "R3's new token");
    assert_kept(&disk, "a keep");
}

/// A kill, or a power cut, after any point (R2, fetches, inside F, a
/// batch, R3, K3, R6'), then a start (refused, 13) and a re-run:
/// converges to the same bytes. The re-run names another run id, and
/// refetches only what was not made firm.
#[test]
fn a_kill_or_a_power_cut_at_any_point_then_a_rerun_converges() {
    let points = [
        Point::Step(Step::Record),
        Point::Step(Step::Begun),
        Point::Fetch(1),
        Point::Fetch(9),
        Point::Step(Step::Firm),
        Point::Batch(1),
        Point::Batch(3),
        Point::Fetch(30),
        Point::Fetch(34),
        Point::Step(Step::Copies),
        Point::Step(Step::Token),
        Point::Step(Step::Rebased),
        Point::Step(Step::Removed),
    ];
    for (n, point) in points.into_iter().enumerate() {
        for power in [false, true] {
            let case = format!("{} {}", point.name(), if power { "power" } else { "kill" });
            let disk = stopped_volume(10 + n as u64);
            let ran = keep_run(&disk, Some(point), 0, BOOT);
            assert_eq!(ran.kept, Ok(Kept::Stopped(point)), "{case}");
            if power {
                disk.power_cut(crate::sim::SeededCut::new(100 + n as u64));
            } else {
                disk.kill();
            }
            if point == Point::Step(Step::Removed) {
                assert_kept(&disk, &case);
                continue;
            }
            if point != Point::Step(Step::Record) || read_record(&disk).expect("read").is_some() {
                let held = lock(&disk).expect("the lock");
                assert!(
                    matches!(
                        Opened::open(disk.clone(), held, OpenOptions::default()),
                        Err((OpenError::RebaseBegun(_), _))
                    ),
                    "{case}: a start mid-keep is refused"
                );
                disk.kill();
            }
            let again = keep_run(&disk, None, 0, BOOT);
            assert!(
                matches!(again.kept, Ok(Kept::Done { .. })),
                "{case}: {:?}",
                again.kept
            );
            assert_kept(&disk, &case);
        }
    }
}

/// T drops the marks an earlier run left tentative: a run broken off in
/// K2, a power cut that keeps the map's pages and loses the image's
/// unsynced bytes, and the re-run in another boot fetches those blocks
/// again. The defect that skips T makes them firm over lost bytes.
#[test]
fn t_drops_an_earlier_runs_tentative_marks() {
    for (mutants, whole) in [(0, true), (KeepMutants::NO_TAKE_UP, false)] {
        let disk = stopped_volume(21);
        // No F before the break: one batch is the whole volume.
        let ran = keep_run(&disk, Some(Point::Fetch(4)), KeepMutants::NO_BATCH, BOOT);
        assert_eq!(ran.kept, Ok(Kept::Stopped(Point::Fetch(4))));
        disk.power_cut(BySector(|name: Option<&str>, _| {
            if name == Some(crate::inplace::PRESENT_NAME) {
                Fate::Latest
            } else {
                Fate::Durable
            }
        }));
        assert!(map_of(&disk).has_tentative(), "the marks are on the disk");
        let again = keep_run(&disk, None, mutants, OTHER_BOOT);
        assert!(matches!(again.kept, Ok(Kept::Done { .. })), "{mutants}");
        disk.kill();
        let wrong = wrong_blocks(&disk, OTHER_BOOT);
        assert_eq!(wrong.is_empty(), whole, "{mutants}: wrong blocks {wrong:?}");
    }
}

/// The run id is fresh at every run: a run whose image sync failed (the
/// simulated disk drops what it held) leaves tentative marks under its
/// id, and the re-run in the same boot drops them. The defect that names
/// the boot makes the same-boot re-run trust them.
#[test]
fn the_run_id_is_fresh_so_a_same_boot_rerun_never_trusts_a_failed_runs_marks() {
    for (mutants, whole) in [(0, true), (KeepMutants::REUSED_RUN, false)] {
        let disk = stopped_volume(22);
        disk.fail_sync_of(crate::store::HOME_NAME);
        let ran = keep_run(&disk, None, mutants | KeepMutants::NO_BATCH, BOOT);
        assert!(
            matches!(ran.kept, Err(KeepError::Error(_))),
            "{mutants}: {:?}",
            ran.kept
        );
        disk.kill();
        disk.clear_faults();
        disk.drop_caches();
        let header = map_of(&disk);
        assert!(header.has_tentative(), "{mutants}: marks left tentative");
        assert_ne!(
            header.boot(),
            NO_BOOT,
            "{mutants}: nothing more was written"
        );
        let again = keep_run(&disk, None, mutants, BOOT);
        assert!(matches!(again.kept, Ok(Kept::Done { .. })), "{mutants}");
        disk.kill();
        let wrong = wrong_blocks(&disk, OTHER_BOOT);
        assert_eq!(wrong.is_empty(), whole, "{mutants}: wrong blocks {wrong:?}");
    }
}

/// F takes its set before the image's sync begins: fetches that end
/// during that sync stay tentative, and a power cut after the batch
/// loses only those, which the re-run fetches again. The defect that
/// takes the set after the sync makes them firm over unsynced bytes.
#[test]
fn f_firms_only_the_marks_taken_before_the_images_sync() {
    for (mutants, whole) in [(0, true), (KeepMutants::FIRM_AFTER_SYNC, false)] {
        let disk = stopped_volume(23);
        let ran = keep_run(&disk, Some(Point::Batch(1)), mutants, BOOT);
        assert_eq!(ran.kept, Ok(Kept::Stopped(Point::Batch(1))), "{mutants}");
        assert!(
            disk.writes_while_syncing(crate::store::HOME_NAME) > 0,
            "{mutants}: fetches were written during the sync"
        );
        disk.power_cut(crate::sim::LoseAll);
        let again = keep_run(&disk, None, mutants, OTHER_BOOT);
        assert!(matches!(again.kept, Ok(Kept::Done { .. })), "{mutants}");
        disk.kill();
        let wrong = wrong_blocks(&disk, OTHER_BOOT);
        assert_eq!(wrong.is_empty(), whole, "{mutants}: wrong blocks {wrong:?}");
    }
}

/// F runs at each batch, so that a re-run keeps what an earlier run made
/// firm: broken off late in K2, the re-run fetches less than the whole.
/// The defect with F only at the end refetches everything (a cost).
#[test]
fn f_runs_at_each_batch_so_a_rerun_keeps_what_was_made_firm() {
    let absent = BLOCKS - WRITTEN.len() as u64;
    for (mutants, kept_some) in [(0, true), (KeepMutants::NO_BATCH, false)] {
        let disk = stopped_volume(24);
        let ran = keep_run(&disk, Some(Point::Fetch(28)), mutants, BOOT);
        assert_eq!(ran.kept, Ok(Kept::Stopped(Point::Fetch(28))), "{mutants}");
        disk.kill();
        let again = keep_run(&disk, None, mutants, BOOT);
        assert!(matches!(again.kept, Ok(Kept::Done { .. })), "{mutants}");
        assert_eq!(
            again.asked < absent,
            kept_some,
            "{mutants}: {}",
            again.asked
        );
        assert_kept(&disk, &format!("{mutants}"));
    }
}

/// The walker's marks are tentative until F; K3 refuses a block that is
/// not firm (exit 1), with nothing written for it and the record kept.
/// The defect that leaves the marks tentative is refused so; with K3's
/// check off too, the keep ends and a power cut then a start in another
/// boot reads two bases.
#[test]
fn k3_refuses_a_mark_not_firm() {
    let disk = stopped_volume(25);
    let ran = keep_run(&disk, Some(Point::Fetch(2)), KeepMutants::NO_BATCH, BOOT);
    assert_eq!(ran.kept, Ok(Kept::Stopped(Point::Fetch(2))));
    let map = map_of(&disk);
    assert!(
        map.has_tentative() && !map.all_present_firm(),
        "tentative until F"
    );
    disk.kill();

    let disk = stopped_volume(26);
    let ran = keep_run(&disk, None, KeepMutants::TENTATIVE, BOOT);
    assert!(
        matches!(ran.kept, Err(KeepError::NotFirm(_))),
        "{:?}",
        ran.kept
    );
    disk.kill();
    let found = stored(&disk).expect("stored");
    assert_eq!(found.base, OLD, "no K3");
    assert!(matches!(found.mark, Some(RebaseMark::Begun(_))));
    assert!(read_record(&disk).expect("read").is_some());
    // A run again ends it.
    let again = keep_run(&disk, None, 0, BOOT);
    assert!(matches!(again.kept, Ok(Kept::Done { .. })));
    assert_kept(&disk, "after K3's refusal");

    // The defect: no check; two bases after a power cut.
    let disk = stopped_volume(27);
    let mutants = KeepMutants::TENTATIVE | KeepMutants::NO_SLOT_CHECK;
    let ran = keep_run(&disk, None, mutants, BOOT);
    assert!(
        matches!(ran.kept, Ok(Kept::Done { .. })),
        "the defect: {:?}",
        ran.kept
    );
    disk.power_cut(crate::sim::LoseAll);
    let wrong = wrong_blocks(&disk, OTHER_BOOT);
    assert!(
        !wrong.is_empty(),
        "the defect reads the approved head's blocks"
    );
}

/// K2 fetches from the old base, under the map's header as R2 left it:
/// no block reads as the approved head's. The defect that writes K3's
/// base first fetches the approved head's blocks.
#[test]
fn k2_fetches_the_old_base_and_k3_comes_after_it() {
    for (mutants, whole) in [(0, true), (KeepMutants::BASE_EARLY, false)] {
        let disk = stopped_volume(28);
        let ran = keep_run(&disk, None, mutants, BOOT);
        assert!(matches!(ran.kept, Ok(Kept::Done { .. })), "{mutants}");
        disk.kill();
        let wrong = wrong_blocks(&disk, OTHER_BOOT);
        assert_eq!(wrong.is_empty(), whole, "{mutants}: wrong blocks {wrong:?}");
    }
}

/// R3 never comes before the last F: an old base that cannot be read in
/// the middle of K2 ends the run with exit 17's error, the copies and
/// the start token as they were, and the keep can be rolled back. The
/// defect that gives the held cuts up first has lost them.
#[test]
fn r3_comes_after_k2_so_an_unreadable_old_base_loses_nothing() {
    for (mutants, intact) in [(0, true), (KeepMutants::COPIES_FIRST, false)] {
        let disk = stopped_volume(29);
        let token = crate::volume::start_token(&disk);
        let record = record(&disk);
        let mut on = |_: Step| ControlFlow::Continue(());
        assert!(begin(&disk, &record, &mut on).expect("R1"));
        let mut bases = Bases::default();
        bases.lock().gone = Some(400);
        let mut say = |_: &str| {};
        let mut go = |_: Point| ControlFlow::Continue(());
        let kept = keep_with(
            &disk,
            &record,
            KeepRun {
                fetch: &mut bases,
                boot: BOOT,
                batch_bytes: BATCH,
                say: &mut say,
                reached: &mut go,
            },
            KeepMutants(mutants),
        );
        assert!(
            matches!(kept, Err(KeepError::OldBase(_))),
            "{mutants}: {kept:?}"
        );
        disk.kill();
        let copies = file_of(&disk, crate::inplace::COPIES_NAME).is_some();
        let same = crate::volume::start_token(&disk) == token;
        assert_eq!(
            copies && same,
            intact,
            "{mutants}: copies {copies}, token {same}"
        );
        let mut on = |_: Step| ControlFlow::Continue(());
        let aborted = abort(&disk, &record, &mut on);
        assert_eq!(aborted.is_ok(), intact, "{mutants}: {aborted:?}");
    }
}

/// K3's check runs before R3 too (the review of #285): a block not firm
/// after the last F is refused (exit 1) with the start token and the
/// copies as they were and the record kept, so the abort then rolls the
/// keep back. The defect that checks at K3 only refuses after R3, the
/// held cuts given up, and the abort is refused.
#[test]
fn a_mark_not_firm_is_refused_before_r3_so_the_abort_still_rolls_back() {
    for (mutants, intact) in [
        (KeepMutants::TENTATIVE, true),
        (KeepMutants::TENTATIVE | KeepMutants::NO_EARLY_CHECK, false),
    ] {
        let disk = stopped_volume(31);
        let token = crate::volume::start_token(&disk);
        let ran = keep_run(&disk, None, mutants, BOOT);
        assert!(
            matches!(ran.kept, Err(KeepError::NotFirm(_))),
            "{mutants}: {:?}",
            ran.kept
        );
        disk.kill();
        let copies = file_of(&disk, crate::inplace::COPIES_NAME).is_some();
        let same = crate::volume::start_token(&disk) == token;
        assert_eq!(
            copies && same,
            intact,
            "{mutants}: copies {copies}, token {same}"
        );
        let found = stored(&disk).expect("stored");
        assert_eq!(found.base, OLD, "{mutants}: no K3");
        let record = read_record(&disk).expect("read").expect("the record kept");
        let mut on = |_: Step| ControlFlow::Continue(());
        let aborted = abort(&disk, &record, &mut on);
        assert_eq!(aborted.is_ok(), intact, "{mutants}: {aborted:?}");
        if intact {
            disk.kill();
            assert!(read_record(&disk).expect("read").is_none(), "removed");
            let found = stored(&disk).expect("stored");
            assert_eq!(found.base, OLD);
            assert_eq!(found.pending, Some(PENDING));
            assert_eq!(found.mark, None, "version 3");
            assert!(file_of(&disk, crate::inplace::COPIES_NAME).is_some());
            assert_eq!(crate::volume::start_token(&disk), token);
        }
    }
}

/// R3 renews the start token and leaves the intent map under the old
/// one, so that the next start begins a new state with every region
/// named, which keeps eviction off until the first cut commits. The
/// defect keeps the intent map under the new token.
#[test]
fn r3_leaves_the_intent_map_to_a_new_state() {
    for (mutants, new_state) in [(0, true), (KeepMutants::EVICT_EARLY, false)] {
        let disk = stopped_volume(30);
        assert!(file_of(&disk, crate::inplace::intent::INTENT_NAME).is_some());
        let ran = keep_run(&disk, None, mutants, BOOT);
        assert!(matches!(ran.kept, Ok(Kept::Done { .. })), "{mutants}");
        disk.kill();
        let intent = file_of(&disk, crate::inplace::intent::INTENT_NAME).expect("the map");
        let token = crate::volume::start_token(&disk).expect("a token");
        assert_eq!(intent[48..64] != token, new_state, "{mutants}");
    }
}

/// The abort, at any point before R3: the header back to version 3 with
/// the old base and pending cut, naming no boot, the record removed, the
/// copies and the token as they were; the volume serves again. At or
/// past R3 it is refused with nothing changed. Killed inside it, a start
/// is refused, and the abort run again ends it.
#[test]
fn the_abort_rolls_back_before_r3_only() {
    let before = [
        Point::Step(Step::Begun),
        Point::Fetch(3),
        Point::Step(Step::Firm),
        Point::Batch(2),
    ];
    for (n, point) in before.into_iter().enumerate() {
        let disk = stopped_volume(40 + n as u64);
        let token = crate::volume::start_token(&disk);
        assert_eq!(
            keep_run(&disk, Some(point), 0, BOOT).kept,
            Ok(Kept::Stopped(point))
        );
        disk.kill();
        let record = read_record(&disk).expect("read").expect("the record");
        let mut at_abort = |step: Step| {
            if step == Step::Abort {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        assert_eq!(
            abort(&disk, &record, &mut at_abort),
            Ok(Aborted::Stopped(Step::Abort))
        );
        disk.kill();
        let held = lock(&disk).expect("the lock");
        assert!(matches!(
            Opened::open(disk.clone(), held, OpenOptions::default()),
            Err((OpenError::RebaseBegun(_), _))
        ));
        disk.kill();
        let mut on = |_: Step| ControlFlow::Continue(());
        assert_eq!(
            abort(&disk, &record, &mut on),
            Ok(Aborted::Done),
            "{point:?}"
        );
        disk.kill();
        let found = stored(&disk).expect("stored");
        assert_eq!(found.base, OLD, "{point:?}");
        assert_eq!(found.pending, Some(PENDING), "{point:?}");
        assert_eq!(found.mark, None, "{point:?}: version 3");
        assert_eq!(map_of(&disk).boot(), NO_BOOT, "{point:?}");
        assert_eq!(read_record(&disk), Ok(None));
        assert!(file_of(&disk, crate::inplace::COPIES_NAME).is_some());
        assert_eq!(crate::volume::start_token(&disk), token);
        let held = lock(&disk).expect("the lock");
        let mut opened = Opened::open(disk.clone(), held, OpenOptions::default())
            .map_err(|(e, _)| e)
            .expect("serves again");
        opened.serve_cache(Box::new(Bases::default()), BOOT);
        let mut store = opened.start(None).expect("starts");
        assert_eq!(read(&mut store, 3).expect("read"), vec![0x33; BLOCK_USIZE]);
        assert_eq!(
            read(&mut store, 7).expect("read"),
            vec![old_block(7); BLOCK_USIZE]
        );
        drop(store);
        disk.kill();
    }
    for (n, point) in [
        Point::Step(Step::Copies),
        Point::Step(Step::Token),
        Point::Step(Step::Rebased),
    ]
    .into_iter()
    .enumerate()
    {
        let disk = stopped_volume(50 + n as u64);
        assert_eq!(
            keep_run(&disk, Some(point), 0, BOOT).kept,
            Ok(Kept::Stopped(point))
        );
        disk.kill();
        let record = read_record(&disk).expect("read").expect("the record");
        let image = disk.image();
        let mut on = |_: Step| ControlFlow::Continue(());
        assert!(
            matches!(abort(&disk, &record, &mut on), Err(AbortError::Refused(_))),
            "{point:?}"
        );
        disk.kill();
        assert!(disk.image() == image, "{point:?}: nothing changed");
        assert!(matches!(
            keep_run(&disk, None, 0, BOOT).kept,
            Ok(Kept::Done { .. })
        ));
        assert_kept(&disk, &format!("{point:?}"));
    }
}

/// A discard's record has no abort.
#[test]
fn a_discards_record_is_not_aborted() {
    let disk = stopped_volume(60);
    let mut record = record(&disk);
    record.mode = Mode::Discard;
    record.start = None;
    let mut on = |_: Step| ControlFlow::Continue(());
    assert!(begin(&disk, &record, &mut on).expect("R1"));
    let image = disk.image();
    assert!(matches!(
        abort(&disk, &record, &mut on),
        Err(AbortError::Refused(_))
    ));
    assert!(disk.image() == image);
    assert!(disk.open(REBASE_NAME).is_ok());
}

/// A keep's record is ended by a keep only: a discard's steps refuse it
/// and write nothing (they would drop what the keep was asked to keep).
#[test]
fn a_keeps_record_is_not_discarded() {
    let disk = stopped_volume(62);
    let record = record(&disk);
    let mut on = |_: Step| ControlFlow::Continue(());
    assert!(begin(&disk, &record, &mut on).expect("R1"));
    let image = disk.image();
    let refused = crate::inplace::rebase::finish(&disk, &record, &mut on);
    assert!(
        matches!(&refused, Err(why) if why.contains("not a discard's")),
        "{refused:?}"
    );
    assert!(disk.image() == image);
}

/// The free space K1 asks for, read offline, is the store's own figure:
/// the same volume opened (holding cuts, so with its intent map) counts
/// the same. The defect that leaves the copies' bound out is caught.
#[test]
fn the_offline_free_space_figure_is_the_stores() {
    let disk = stopped_volume(61);
    let volume = crate::volume::Volume::read(&disk).expect("the volume");
    let offline = keep_space(&disk, &volume, Some(64 << 20)).expect("the figure");
    let planted = keep_space_with(
        &disk,
        &volume,
        Some(64 << 20),
        KeepMutants(KeepMutants::SPACE_LEAVES_COPIES),
    )
    .expect("the figure");
    let held = lock(&disk).expect("the lock");
    let mut opened = Opened::open(disk.clone(), held, cut_options())
        .map_err(|(e, _)| e)
        .expect("opens");
    opened.serve_cache(Box::new(Bases::default()), BOOT);
    let mut store = opened.start(None).expect("the start");
    store.set_dirty_data_max(Some(64 << 20));
    let allocated = disk
        .open(crate::store::HOME_NAME)
        .and_then(|home| home.allocated())
        .expect("allocated");
    assert_eq!(offline.allocated, allocated);
    assert_eq!(offline.needed, store.keep_free_needed(allocated));
    assert_ne!(
        planted.needed,
        store.keep_free_needed(allocated),
        "the defect"
    );
    assert!(offline.needed > store.whole_volume_bytes() - allocated);
}
