//! Imports told by what they read (`imports.rs`; design §5.2): each rule
//! with a defect that this file's table of courses catches, and the note
//! in the cut state across starts.
//!
//! The volume is 8 MiB, so that a root block's address, which is past the
//! first 4 MiB, lies on it. A state's root block has a block of its own,
//! unless a course says otherwise.

use skyzfs_uberblock::{ByteOrder, Labels, RING_SIZE};

use super::cuts::{seal_slot, stamped, ON_CALLER, SLOT, TEST_BOUND, TEST_INTENT_REGION};
use super::*;
use crate::inplace::imports::{ImportFigures, ImportMutants};

const MIB: u64 = 1 << 20;
const SIZE: u64 = 8 * MIB;
/// The newest group before a course.
const NEWEST: u64 = 12;

/// A state of a pool: its group, and which history's state it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct At(u64, u64);

impl At {
    /// Where the state's root block lies: past 4 MiB, a block for each of
    /// groups 1 to 60 in four histories. Group 13 of history 3 has the
    /// block of group 8 of history 0, which ZFS used again.
    fn root(self) -> u64 {
        let At(txg, history) = match self {
            At(13, 3) => At(8, 0),
            other => other,
        };
        4 * MIB + (txg + history * 100) * BLOCK
    }

    /// The state's uberblock, a slot of 4 KiB, `checkpoint` in its field.
    fn uberblock(self, checkpoint: u64) -> Buf {
        let At(txg, history) = self;
        let mut slot = stamped(txg, 0, 1_000_000 * (history + 1) + txg);
        let mut root = [0u64; 16];
        root[0] = 8;
        root[1] = (self.root() - 4 * MIB) / 512;
        // Four KiB, less one sector; and words that tell the states apart
        // where the block is one.
        root[6] = 7 << 16;
        root[10] = txg;
        root[11] = history;
        for (i, word) in root.into_iter().enumerate() {
            slot[40 + 8 * i..48 + 8 * i].copy_from_slice(&word.to_le_bytes());
        }
        slot[200..208].copy_from_slice(&checkpoint.to_le_bytes());
        slot
    }
}

/// A step of a course.
#[derive(Debug, Clone, Copy)]
enum Act {
    /// Every block of the four rings read, 32 KiB at a time.
    Pass,
    /// Every one but the last.
    PassButOne,
    /// Label `.0`'s ring read.
    Ring(usize),
    /// The root block of a state read.
    Root(At),
    /// `.1` blocks read from the root block of state `.0`.
    From(At, u64),
    /// The first bytes of label 0 read, which hold no ring.
    Config,
    /// A block written, or written as zeros, or discarded, outside the
    /// labels.
    Write,
    Zeroes,
    Discard,
    /// A label's configuration written.
    WriteConfig,
    /// The state's uberblock to the four labels.
    Labels(At),
    /// The same with the checkpoint field set.
    Checkpoint(At),
    Flush,
    /// The daemon dies, and the next takes the device over.
    Died,
    /// It stops, and the next makes the device anew.
    Anew,
    /// It dies and the cut state is lost; the next takes the device over.
    StateLost,
    /// The same, and the next makes the device anew.
    Rebooted,
}
use Act::*;

/// The store under a course.
struct Rig {
    disk: SimDisk,
    region: state::MemRegion,
    mutants: u32,
    store: Option<InPlace<SimDisk>>,
    next_id: u64,
}

fn region_of_8_mib() -> state::MemRegion {
    state::MemRegion::new(state::words_for(
        SIZE / BLOCK,
        state::records_for(TEST_BOUND),
    ))
}

impl Rig {
    /// A new volume, and a store on a device it made, with `mutants` of
    /// the imports' check planted.
    fn new(mutants: u32) -> Self {
        let disk = SimDisk::new(400);
        disk.set_write_unit(BLOCK);
        disk.set_page_size(BLOCK);
        disk.set_block_size(Some(BLOCK));
        let config = VolumeConfig {
            volume: *b"imports' volume.",
            size_mib: SIZE / MIB,
            base: Base::Empty,
            write_unit: 4096,
        };
        create(&disk, &config).expect("the volume");
        let mut rig = Self {
            disk,
            region: region_of_8_mib(),
            mutants,
            store: None,
            next_id: 1,
        };
        rig.start(false);
        rig
    }

    fn start(&mut self, taken_over: bool) {
        let options = OpenOptions {
            io: ON_CALLER,
            hold_cuts: Some(HoldCuts {
                region: CutRegion::Memory(self.region.clone()),
                boot: state::tests::BOOT,
                bound: Some(TEST_BOUND),
                intent_region: Some(TEST_INTENT_REGION),
                intent_header_sync: false,
            }),
            ..OpenOptions::default()
        };
        let held = lock(&self.disk).expect("the lock");
        let mut opened = Opened::open(self.disk.clone(), held, options)
            .map_err(|(e, _)| e)
            .expect("opens");
        if taken_over {
            opened.device_taken_over();
        }
        let mut store = opened.start(None).expect("the in-place store");
        store.plant_imports(self.mutants);
        self.store = Some(store);
    }

    fn store(&mut self) -> &mut InPlace<SimDisk> {
        self.store.as_mut().expect("a store")
    }

    fn gone(&mut self) {
        self.store = None;
        self.disk.kill();
    }

    fn run(&mut self, op: Op) {
        self.next_id += 1;
        let id = self.next_id;
        let done = run(self.store(), id, op);
        assert!(done.result.is_ok(), "{:?}", done.result);
    }

    fn read(&mut self, offset: u64, len: u64) {
        let buf = Buf::zeroed((len / BLOCK) as usize);
        self.run(Op::Read { offset, buf });
    }

    fn labels(&mut self, state: At, checkpoint: u64) {
        for ring in Labels::for_size(SIZE).rings() {
            let offset = ring.start + state.0 % 32 * SLOT;
            let data = seal_slot(offset, state.uberblock(checkpoint));
            self.run(Op::Write { offset, data });
        }
    }

    /// The state's group: its uberblocks, its flush, and its cut uploaded.
    fn group(&mut self, state: At) {
        self.labels(state, 0);
        self.run(Op::Flush);
        self.release();
    }

    /// Every cut held is uploaded and let go.
    fn release(&mut self) {
        while let Some(cut) = self.store().held_cuts().first() {
            assert!(self.store().release_cut(cut.number));
        }
    }

    fn step(&mut self, step: Act) {
        let rings: Vec<u64> = Labels::for_size(SIZE).rings().map(|r| r.start).collect();
        const PART: u64 = RING_SIZE / 4;
        // A block that no state's root has.
        let elsewhere = 3 * MIB;
        match step {
            Pass | PassButOne => {
                let parts = rings
                    .into_iter()
                    .flat_map(|at| (0..4).map(move |i| at + i * PART));
                for (i, offset) in parts.enumerate() {
                    let short = matches!(step, PassButOne) && i == 15;
                    self.read(offset, if short { PART - BLOCK } else { PART });
                }
            }
            Ring(label) => self.read(rings[label], RING_SIZE),
            Root(state) => self.read(state.root(), BLOCK),
            From(state, blocks) => self.read(state.root(), blocks * BLOCK),
            Config => self.read(0, 4 * BLOCK),
            Write => self.run(Op::Write {
                offset: elsewhere,
                data: Buf::filled(1, 0x51),
            }),
            Zeroes => self.run(Op::WriteZeroes {
                offset: elsewhere,
                len: BLOCK,
            }),
            Discard => self.run(Op::Discard {
                offset: elsewhere,
                len: BLOCK,
            }),
            WriteConfig => self.run(Op::Write {
                offset: 4 * BLOCK,
                data: Buf::filled(1, 0x51),
            }),
            Labels(state) => self.labels(state, 0),
            Checkpoint(state) => self.labels(state, 5),
            Flush => self.run(Op::Flush),
            Died | Anew | StateLost | Rebooted => {
                self.gone();
                if matches!(step, StateLost | Rebooted) {
                    self.region = region_of_8_mib();
                }
                self.start(matches!(step, Died | StateLost));
            }
        }
    }
}

/// What the store made of a course.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Made {
    /// The imports that went back, as the last store counted them.
    figures: [u64; 4],
    /// The newest cut holds the whole volume.
    whole: bool,
    /// The publish mark is at the newest cut.
    marked: bool,
}

/// The pool on: nothing dropped, nothing marked.
const ON: Made = made([0; 4]);
/// Gone back, by each rule.
const OLDER: Made = made([1, 0, 0, 0]);
const OTHER: Made = made([0, 1, 0, 0]);
const UNSEEN: Made = made([0, 0, 1, 0]);
const CHECKPOINT: Made = made([0, 0, 0, 1]);

const fn made(figures: [u64; 4]) -> Made {
    let back = figures[0] + figures[1] + figures[2] + figures[3] > 0;
    Made {
        figures,
        whole: back,
        marked: back,
    }
}

/// Groups 7 to 12 of a new pool, each uploaded, then `steps`, then the
/// flush that cuts what they wrote last.
fn course(mutants: u32, steps: &[Act]) -> Made {
    let mut rig = Rig::new(mutants);
    for txg in 7..=NEWEST {
        rig.group(At(txg, 0));
    }
    for &step in steps {
        rig.step(step);
    }
    rig.step(Flush);
    let store = rig.store();
    let ImportFigures {
        older,
        other,
        unseen,
        checkpoint,
    } = store.import_figures();
    let newest = store.held_cuts().last().expect("a cut").number;
    Made {
        figures: [older, other, unseen, checkpoint],
        whole: store.cut_is_whole(newest),
        marked: store.cuts().rewound == newest,
    }
}

/// The newest state, the one before it, the state that an import of
/// either writes, and the state after that.
const TOP: At = At(NEWEST, 0);
const BEFORE: At = At(NEWEST - 1, 0);
const NEXT: Act = Labels(At(NEWEST + 1, 1));
const AFTER: Act = Labels(At(NEWEST + 2, 1));

/// Every course: its name, its steps, and what the store is to make of
/// it.
fn courses() -> Vec<(&'static str, Vec<Act>, Made)> {
    vec![
        ("no import", vec![NEXT], ON),
        ("an import that goes on", vec![Pass, Root(TOP), NEXT], ON),
        // R1 and R2.
        (
            "-T back by one group",
            vec![Pass, Root(BEFORE), NEXT],
            OLDER,
        ),
        (
            "to a state that is in no ring here",
            vec![Pass, Root(At(NEWEST + 1, 2)), NEXT],
            OTHER,
        ),
        ("a read elsewhere", vec![Pass, From(BEFORE, 3), NEXT], OTHER),
        // The root's copy is matched exactly.
        ("more than the root", vec![Pass, From(TOP, 2), NEXT], OTHER),
        // What a pass is: every block of the four rings, over any number
        // of reads and in any order, and other reads between them.
        (
            "one block of the rings not read",
            vec![PassButOne, Root(BEFORE), NEXT],
            ON,
        ),
        (
            "three rings",
            vec![Ring(3), Ring(1), Ring(0), Root(BEFORE), NEXT],
            ON,
        ),
        (
            "the fourth ring later",
            vec![
                Ring(3),
                Ring(1),
                Ring(0),
                Root(TOP),
                Ring(2),
                Root(BEFORE),
                NEXT,
            ],
            OLDER,
        ),
        // What judges it.
        (
            "a write first: a tool on a live pool",
            vec![Pass, Write, Root(BEFORE), NEXT],
            ON,
        ),
        (
            "a write-zeroes first",
            vec![Pass, Zeroes, Root(BEFORE), NEXT],
            ON,
        ),
        (
            "a discard first says nothing",
            vec![Pass, Discard, Root(BEFORE), NEXT],
            OLDER,
        ),
        (
            "requests inside the labels say nothing",
            vec![Pass, Config, WriteConfig, Root(BEFORE), NEXT],
            OLDER,
        ),
        ("a pass and nothing after it", vec![Pass, NEXT], ON),
        // Each pass by itself, and one that goes back is enough.
        (
            "passes with nothing between them, then on",
            vec![Pass, Pass, Root(TOP), NEXT],
            ON,
        ),
        (
            "a tool's pass on a live pool, then -T",
            vec![Pass, Write, Pass, Root(BEFORE), NEXT],
            OLDER,
        ),
        (
            "one that goes on, then -T",
            vec![Pass, Root(TOP), Pass, Root(BEFORE), NEXT],
            OLDER,
        ),
        (
            "-T that wrote no uberblock, then on",
            vec![Pass, Root(BEFORE), Pass, Root(TOP), NEXT],
            OLDER,
        ),
        (
            "both of R1 and R2",
            vec![Pass, Root(BEFORE), Pass, Root(At(40, 2)), NEXT],
            made([1, 1, 0, 0]),
        ),
        (
            "judged once: the state after is on its own",
            vec![Pass, Root(BEFORE), NEXT, Flush, AFTER],
            Made {
                whole: false,
                marked: false,
                ..OLDER
            },
        ),
        // The newest state is asked first, where ZFS used its block again.
        (
            "an older state's root block used again",
            vec![Labels(At(13, 3)), Flush, Pass, Root(At(13, 3)), AFTER],
            ON,
        ),
        // The note across starts.
        (
            "killed after the read",
            vec![Pass, Root(BEFORE), Died, NEXT],
            OLDER,
        ),
        (
            "killed between the pass and the read",
            vec![Pass, Died, Root(BEFORE), NEXT],
            OLDER,
        ),
        (
            "killed within the pass",
            vec![Ring(0), Ring(1), Died, Ring(2), Ring(3), Root(BEFORE), NEXT],
            OLDER,
        ),
        ("killed with no import", vec![Died, NEXT], ON),
        (
            "killed after the uberblock, before its cut",
            vec![Pass, Root(BEFORE), NEXT, Died],
            // What the last store saw is a cut state that says "whole".
            Made {
                figures: [0; 4],
                ..OLDER
            },
        ),
        // R3.
        ("a device made, no import seen", vec![Anew, NEXT], UNSEEN),
        (
            "a device made, imported",
            vec![Anew, Pass, Root(TOP), NEXT],
            ON,
        ),
        (
            "a device made, -T",
            vec![Anew, Pass, Root(BEFORE), NEXT],
            OLDER,
        ),
        (
            "-T that wrote no uberblock, then a device made",
            vec![Pass, Root(BEFORE), Anew, Pass, Root(TOP), NEXT],
            OLDER,
        ),
        (
            "made anew after a reboot, imported",
            vec![Rebooted, Pass, Root(TOP), NEXT],
            ON,
        ),
        (
            "made anew after a reboot, -T",
            vec![Rebooted, Pass, Root(BEFORE), NEXT],
            OLDER,
        ),
        ("taken over with no note", vec![StateLost, NEXT], UNSEEN),
        (
            "taken over with no note, then killed",
            vec![StateLost, Died, NEXT],
            UNSEEN,
        ),
        // R4: the newest root is read, and then the field is set.
        (
            "a rewind to a checkpoint",
            vec![Pass, Root(TOP), Checkpoint(At(NEWEST + 1, 1))],
            CHECKPOINT,
        ),
    ]
}

/// The courses whose result is not what it is to be, with `mutants`.
fn wrong(mutants: u32) -> Vec<(&'static str, Made)> {
    courses()
        .into_iter()
        .filter_map(|(name, steps, want)| {
            let got = course(mutants, &steps);
            (got != want).then_some((name, got))
        })
        .collect()
}

#[test]
fn an_import_that_goes_back_is_known_by_what_it_reads() {
    assert_eq!(wrong(0), []);
}

/// Each planted defect is caught by the course named.
#[test]
fn the_courses_notice_each_defect_of_the_import_check() {
    for (defect, caught) in [
        (ImportMutants::UNJUDGED, "-T back by one group"),
        (ImportMutants::OLDER_IGNORED, "-T back by one group"),
        (
            ImportMutants::OTHER_IGNORED,
            "to a state that is in no ring here",
        ),
        (ImportMutants::MADE_IGNORED, "a device made, no import seen"),
        (ImportMutants::UNNOTED_IGNORED, "taken over with no note"),
        (
            ImportMutants::CHECKPOINT_IGNORED,
            "a rewind to a checkpoint",
        ),
        (ImportMutants::NOTE_NOT_STORED, "killed after the read"),
        (
            ImportMutants::PASS_IN_PART,
            "one block of the rings not read",
        ),
        (ImportMutants::ROOT_BY_OVERLAP, "more than the root"),
        (
            ImportMutants::WRITE_PASSED_OVER,
            "a write first: a tool on a live pool",
        ),
        (
            ImportMutants::LATER_PASS_FORGIVES,
            "-T that wrote no uberblock, then on",
        ),
        (
            ImportMutants::OLDER_FIRST,
            "an older state's root block used again",
        ),
    ] {
        let wrong = wrong(defect);
        assert!(
            wrong.iter().any(|(name, _)| *name == caught),
            "{defect:#x} is not caught by {caught:?}: {wrong:?}"
        );
    }
}

/// The first uberblock of a pool made on a new volume is no import's, on a
/// device made or taken over; one whose rings held a pool is (R3).
#[test]
fn a_new_pool_is_no_import_that_went_back() {
    let unseen = |mutants: u32| {
        let mut rig = Rig::new(mutants);
        rig.step(Died);
        rig.group(At(7, 0));
        rig.store().import_figures().unseen
    };
    assert_eq!(unseen(0), 0);
    assert_eq!(unseen(ImportMutants::NEW_POOL_COUNTED), 1, "not noticed");
}

/// From the read that shows the pool going back, a cut does not open as
/// itself, so it carries no publish: one that a mark of before the import
/// makes. The mark's own state and the image's are as ever.
#[test]
fn a_cut_made_while_the_pool_goes_back_does_not_open_as_itself() {
    let itself = |mutants: u32, steps: &[Act]| {
        let mut rig = Rig::new(mutants);
        for txg in 7..NEWEST {
            rig.group(At(txg, 0));
        }
        for &step in steps {
            rig.step(step);
        }
        rig.store().cuts().newest.map(|cut| (cut.group, cut.itself))
    };
    let back = [Labels(TOP), Pass, Root(BEFORE), Flush];
    let on = [Labels(TOP), Pass, Root(TOP), Flush];
    let after = [Labels(TOP), Flush, Pass, Root(BEFORE), NEXT, Flush];
    assert_eq!(itself(0, &back), Some((NEWEST, false)));
    assert_eq!(itself(0, &on), Some((NEWEST, true)));
    assert_eq!(itself(0, &after), Some((NEWEST + 1, true)));
    assert_eq!(
        itself(ImportMutants::CUT_CARRIES, &back),
        Some((NEWEST, true)),
        "not noticed"
    );
}

/// The store says why, once for a state, and the note is stored before the
/// read that changed it is answered: a second store on the same region
/// reads it.
#[test]
fn the_store_says_why_a_pool_counts_as_gone_back() {
    let mut rig = Rig::new(0);
    for txg in 7..=NEWEST {
        rig.group(At(txg, 0));
    }
    rig.step(Pass);
    rig.step(Root(BEFORE));
    assert!(rig.store().take_hold_said().is_none());
    rig.step(NEXT);
    let said = rig.store().take_hold_said().expect("a line");
    assert!(
        said.contains("before group 13") && said.contains("root block of an older state"),
        "{said}"
    );
    assert!(rig.store().take_hold_said().is_none());
    rig.step(Flush);
    rig.release();
    rig.step(StateLost);
    rig.step(AFTER);
    let said = rig.store().take_hold_said().expect("a line");
    assert!(said.contains("took the device over with no note"), "{said}");
}

/// A daemon killed at any store of the cut state between the read of an
/// older root and the cut of the state that follows leaves a next one that
/// makes a whole cut and moves the mark, whatever the kernel hands it
/// again.
#[test]
fn a_death_at_any_store_of_the_import_loses_nothing_of_it() {
    state::tests::quiet_deaths();
    let mut deaths = 0;
    for death in 0.. {
        let mut rig = Rig::new(0);
        for txg in 7..=NEWEST {
            rig.group(At(txg, 0));
        }
        rig.step(Pass);
        rig.region.die_at(death);
        let mut steps = vec![Root(BEFORE), NEXT, Flush];
        let mut left = steps.clone();
        let lived = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for step in steps.drain(..) {
                rig.step(step);
                left.remove(0);
            }
        }));
        rig.region.revive();
        let died = match lived {
            Ok(()) => false,
            Err(payload) if payload.downcast_ref::<state::Lost>().is_some() => true,
            Err(payload) => std::panic::resume_unwind(payload),
        };
        let left = left;
        if died {
            deaths += 1;
            rig.step(Died);
            for step in left {
                rig.step(step);
            }
        }
        let store = rig.store();
        let newest = store.cuts().newest.expect("a cut");
        assert_eq!(newest.group, NEWEST + 1, "death {death}");
        let held = store.held_cuts();
        let cut = held.last().expect("held");
        assert_eq!(cut.number, newest.number, "death {death}");
        assert!(store.cut_is_whole(cut.number), "death {death}: whole");
        assert_eq!(store.cuts().rewound, cut.number, "death {death}: the mark");
        if !died {
            break;
        }
    }
    assert!(deaths > 20, "{deaths} stores");
}

/// A state of version 3 in a region with room for the note is taken up:
/// every held cut and its number stay, the state is one of version 4, and
/// with no note the pool's next state counts as unseen, once.
#[test]
fn a_state_from_before_the_note_is_taken_up() {
    let mut rig = Rig::new(0);
    for txg in 7..=NEWEST {
        rig.group(At(txg, 0));
    }
    rig.labels(At(NEWEST + 1, 0), 0);
    rig.step(Flush);
    let held = rig.store().held_cuts();
    rig.gone();
    // As a daemon from before the note left it, in a file since grown.
    let end = state::Region::words(&rig.region);
    for word in end - 3..end {
        state::Region::store(&mut rig.region, word, 0);
    }
    state::Region::store(&mut rig.region, state::at::VERSION, 3);
    rig.start(true);
    assert_eq!(rig.store().cuts_at_start(), Some(&CutsTakenUp::TakenUp));
    assert_eq!(rig.store().held_cuts(), held, "the cuts held stay");
    assert_eq!(state::Region::load(&rig.region, state::at::VERSION), 4);
    // Killed again before any uberblock: still with no import seen.
    rig.step(Died);
    rig.step(Labels(At(NEWEST + 2, 0)));
    assert_eq!(rig.store().import_figures().unseen, 1);
    rig.step(Flush);
    rig.release();
    rig.step(Died);
    rig.group(At(NEWEST + 3, 0));
    assert_eq!(rig.store().import_figures(), ImportFigures::default());
}

/// The tests' uberblocks are ones that ZFS would take, with a root block
/// that lies where the tests read it.
#[test]
fn the_slot_is_sealed_as_the_labels_want_it() {
    let labels = Labels::for_size(SIZE);
    let at = labels.rings().next().expect("a ring").start + 12 * SLOT;
    let slot = seal_slot(at, TOP.uberblock(5));
    let found = labels.uberblocks_in(at, &slot);
    assert!(found[0].verified() && found[0].order == ByteOrder::Little);
    assert_eq!(found[0].checkpoint, 5);
    let copies: Vec<_> = found[0].state.root_copies(BLOCK).collect();
    assert_eq!(copies, [(TOP.root(), BLOCK)]);
}
