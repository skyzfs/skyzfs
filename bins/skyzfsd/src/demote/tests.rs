//! `demote` against a kernel of the test's own, a fake look at object
//! storage, and a real `complete` volume in a temporary directory, made
//! and served with its cuts on the simulated disk (cut 1 taken and let
//! go): the demotion leaves a `cache` volume of head; each refusal
//! leaves every file as it was; a demotion cut off after any step is a
//! `complete` volume that the command demotes again, or a `cache` one.
//! Each check has a planted defect that fails its test.

use std::collections::BTreeMap;
use std::io;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::time::Duration;

use skynbd_refs::Lease;
use skyzfs_blk::{Base, BlockTarget, Buf, Op, Request, RequestId, BLOCK_SIZE};
use skyzfs_local::inplace::{
    CutRegion, HoldCuts, InPlace, MemRegion, OpenOptions, Opened, VolumeConfig,
};
use skyzfs_local::sim::SimDisk;
use skyzfs_local::volume::{Policy, Volume as VolumeFile, MARKER_NAME, START_NAME};
use skyzfs_uberblock::{seal, ByteOrder, Labels, MAGIC};
use skyzfs_ublk::lifecycle::{AddError, Attachment, DeviceInfo, DeviceState, Records, Shape};
use skyzfs_upload::row;

use super::*;

const BOOT: [u8; 16] = [7; 16];
/// Head: the commit of cut 1.
const HEAD: [u8; 32] = [0x4e; 32];
const SIZE_MIB: u64 = 2;
const SHAPE: Shape = Shape {
    size: SIZE_MIB << 20,
    queues: 1,
    depth: 64,
    flags: 0x18,
};

/// A kernel with the devices of the test.
#[derive(Default)]
struct Kernel {
    devices: BTreeMap<u32, DeviceInfo>,
}

impl Control for Kernel {
    fn features(&mut self) -> io::Result<Option<u64>> {
        Ok(Some(u64::MAX))
    }
    fn release(&mut self) -> io::Result<String> {
        Ok("7.0.0".into())
    }
    fn info(&mut self, number: u32) -> io::Result<Option<DeviceInfo>> {
        Ok(self.devices.get(&number).copied())
    }
    fn add(&mut self, _number: u32, _shape: &Shape) -> Result<(), AddError> {
        Err(AddError::Other(io::Error::other("not in these tests")))
    }
    fn disown(&mut self, _number: u32) {}
    fn delete(&mut self, _number: u32) -> io::Result<()> {
        Err(io::Error::other("demote deletes nothing"))
    }
    fn begin_recovery(&mut self, _number: u32) -> io::Result<()> {
        Err(io::Error::other("not in these tests"))
    }
    fn client_holds(&mut self, _number: u32) -> Option<bool> {
        None
    }
}

fn run(store: &mut InPlace<SimDisk>, id: u64, op: Op) {
    store
        .submit(Request {
            id: RequestId(id),
            op,
        })
        .expect("submitted");
    let mut done = Vec::new();
    while done.is_empty() {
        store.wait(&mut done, Duration::from_secs(10));
    }
    done.pop().expect("done").result.expect("the request");
}

/// Group `txg`'s uberblock in label 0, as a pool with `ashift` 12
/// writes it: with a flush after it, a cut.
fn uberblock(txg: u64) -> (u64, Buf) {
    let ring = Labels::for_size(SIZE_MIB << 20)
        .rings()
        .next()
        .expect("four labels")
        .start;
    let offset = ring + (txg % (skyzfs_uberblock::RING_SIZE / BLOCK_SIZE)) * BLOCK_SIZE;
    let mut slot = Buf::zeroed(1);
    let mut put = |at: usize, word: u64| slot[at..at + 8].copy_from_slice(&word.to_le_bytes());
    put(0, MAGIC);
    put(8, 5000);
    put(16, txg);
    for n in 0..16 {
        put(40 + 8 * n, txg.rotate_left(n as u32) ^ 0x5a5a);
    }
    seal(&mut slot, offset, ByteOrder::Little);
    (offset, slot)
}

struct Setup {
    keep: tempfile::TempDir,
    demoting: Demoting,
    kernel: Kernel,
    /// What object storage answers.
    looked: Looked,
}

impl Setup {
    /// A `complete` volume served with its cuts: blocks written, cut 1
    /// taken and let go; with `after`, a block written after it (a
    /// region of the intent map named). Stopped. Its place in object
    /// storage, where head is [`HEAD`] with the row of cut 1.
    fn new(after: bool) -> Self {
        let keep = tempfile::tempdir().expect("a directory");
        let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
        std::fs::create_dir(&dir).expect("the volume's directory");
        std::fs::create_dir(&run_dir).expect("the run directory");
        let disk = SimDisk::new(1);
        disk.set_write_unit(4096);
        disk.set_page_size(4096);
        disk.set_block_size(Some(4096));
        let config = VolumeConfig {
            volume: *b"a demoted volume",
            size_mib: SIZE_MIB,
            base: Base::Empty,
            write_unit: 4096,
        };
        inplace::create(&disk, &config).expect("a complete volume");
        let committed = {
            let lock = inplace::lock(&disk).expect("the lock");
            let options = OpenOptions {
                hold_cuts: Some(HoldCuts {
                    region: CutRegion::Memory(MemRegion::new(1)),
                    boot: BOOT,
                    bound: None,
                    intent_region: None,
                    intent_header_sync: false,
                }),
                ..OpenOptions::default()
            };
            let mut store = Opened::open(disk.clone(), lock, options)
                .map_err(|(e, _)| e)
                .expect("opens")
                .start(None)
                .expect("starts");
            for block in [3u64, 300, 301] {
                let op = Op::Write {
                    offset: block * 4096,
                    data: Buf::filled(1, 0x33),
                };
                run(&mut store, block, op);
            }
            let (offset, slot) = uberblock(7);
            run(&mut store, 10, Op::Write { offset, data: slot });
            run(&mut store, 11, Op::Flush);
            assert!(store.release_cut(1), "cut 1 let go");
            // The cut the row names: the intent map's, before any write
            // after it names a region.
            let committed = skyzfs_local::inplace::demote::demotable(&disk)
                .expect("demotable")
                .committed;
            if after {
                let op = Op::Write {
                    offset: 400 * 4096,
                    data: Buf::filled(1, 0x44),
                };
                run(&mut store, 12, op);
                run(&mut store, 13, Op::Flush);
            }
            committed
        };
        disk.kill();
        for (name, bytes) in disk.image() {
            if name != "lock" {
                std::fs::write(dir.join(name), bytes).expect("a file of the volume");
            }
        }
        drop(inplace::lock(&FsDir::new(&dir).expect("the directory")).expect("the lock"));
        let remote = Remote::new("http://store.invalid", "bucket", "a-volume").expect("a place");
        crate::remote::write(&dir, &remote).expect("the place");
        let dirty = keep.path().join("zfs_dirty_data_max");
        std::fs::write(&dirty, b"1048576\n").expect("the parameter");
        Self {
            demoting: Demoting {
                volume: Volume { dir, run_dir },
                bound: None,
                dirty_data_max: dirty,
                kill_at: None,
                plants: Vec::new(),
                dry_run: false,
                key: crate::cli::KeyOptions::default(),
            },
            keep,
            kernel: Kernel::default(),
            looked: Looked {
                head: HEAD,
                head_parent: Some([0x51; 32]),
                row: Some(row::encode_with(&committed, &HEAD, None)),
                lease: Some(Lease {
                    holder: "node-a".into(),
                    epoch: 3,
                    expires_at_ms: 1_700_000_000_000,
                }),
            },
        }
    }

    /// A daemon of this boot attached device 4, and the kernel has it
    /// in `state`.
    fn attached(&mut self, state: DeviceState) {
        let mut records = Files::new(
            &self.demoting.volume.dir,
            &self.demoting.volume.run_dir,
            BOOT,
            Duration::ZERO,
        )
        .expect("records");
        records.create_run_dirs().expect("the run directories");
        records
            .write_attachment(&Attachment {
                number: 4,
                nonce: [0xa5; 16],
                boot: BOOT,
                shape: SHAPE,
            })
            .expect("the record");
        records.write_note(4, &[0xa5; 16]).expect("the note");
        self.kernel.devices.insert(
            4,
            DeviceInfo {
                state,
                shape: SHAPE,
            },
        );
    }

    fn run_with(&mut self, demoting: &Demoting, at: Option<Step>, mutants: Mutants) -> Output {
        let looked = self.looked.clone();
        let look = |_: &Remote, _: Option<&crate::keyed::Sealed>| Ok(looked);
        let mut reached = |step: Step| {
            if Some(step) == at {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        demote_with(
            demoting,
            &mut self.kernel,
            (BOOT, &mut crate::keyed::own_keys()),
            look,
            &mut reached,
            mutants,
        )
    }

    fn run(&mut self) -> Output {
        let demoting = self.demoting.clone();
        self.run_with(&demoting, None, Mutants::default())
    }

    fn dir(&self) -> FsDir {
        FsDir::new(&self.demoting.volume.dir).expect("the directory")
    }

    fn volume_file(&self) -> VolumeFile {
        VolumeFile::read(&self.dir()).expect("the volume file")
    }

    /// Every file under the test's directory, by path, with its bytes.
    fn files(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut files = BTreeMap::new();
        walk(self.keep.path(), &mut files);
        files
    }
}

fn walk(path: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) {
    for entry in std::fs::read_dir(path).expect("the directory") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            walk(&path, files);
        } else {
            files.insert(path.clone(), std::fs::read(&path).expect("the file"));
        }
    }
}

/// A refusal: its exit and words, and every file as it was.
fn refused(setup: &mut Setup, demoting: &Demoting, exit: Exit, says: &str) {
    let before = setup.files();
    let output = setup.run_with(demoting, None, Mutants::default());
    assert_eq!(output.exit, exit, "{says}: {output:?}");
    assert!(output.err.contains(says), "{says}: {output:?}");
    assert!(output.out.is_empty(), "{output:?}");
    assert!(setup.files() == before, "{says}: a file changed");
}

/// The demotion: one line, exit 0; the volume file says `cache`,
/// unbounded, the present map is there, the start token is new. Run
/// again: a `cache` volume, refused with 2. With `--bound` at the least
/// for the volume's size, the volume file records it with the parameter
/// read.
#[test]
fn demote_makes_a_cache_volume_of_head() {
    let mut setup = Setup::new(false);
    let token = std::fs::read(setup.demoting.volume.dir.join(START_NAME)).expect("the token");
    let output = setup.run();
    assert_eq!(output.exit, Exit::Done, "{output:?}");
    assert_eq!(
        output.out,
        format!(
            "demoted to cache: base {}, 512 blocks present, unbounded\n",
            "4e".repeat(32)
        )
    );
    let volume = setup.volume_file();
    assert_eq!((volume.policy, volume.bound), (Policy::Cache, None));
    assert!(setup
        .demoting
        .volume
        .dir
        .join(inplace::PRESENT_NAME)
        .exists());
    assert_ne!(
        std::fs::read(setup.demoting.volume.dir.join(START_NAME)).expect("the token"),
        token
    );
    let demoting = setup.demoting.clone();
    refused(
        &mut setup,
        &demoting,
        Exit::Usage,
        "it is a cache volume already",
    );
    let mut setup = Setup::new(false);
    let least = skyzfs_local::inplace::bound::least(SIZE_MIB << 20, 1 << 20).total();
    let demoting = Demoting {
        bound: Some(least),
        ..setup.demoting.clone()
    };
    let output = setup.run_with(&demoting, None, Mutants::default());
    assert_eq!(output.exit, Exit::Done, "{output:?}");
    assert_eq!(
        output.out,
        format!(
            "demoted to cache: base {}, 512 blocks present, bound {least} bytes; the image \
             2097152 bytes against its share of the bound 5242880 bytes: within it\n",
            "4e".repeat(32)
        )
    );
    assert_eq!(
        setup.volume_file().bound,
        Some(Bound {
            bytes: least,
            dirty_data_max: 1 << 20
        })
    );
}

/// A bound under about the volume's size: the line says how far over
/// its share of the bound the image starts, every block present. With
/// `zfs_dirty_data_max` 0 the least bound has no floor, and the share
/// at the least is the labels' 1 MiB: the 2 MiB image is 1 MiB over it.
/// Exit 0 as for any demotion.
#[test]
fn the_line_says_how_far_over_its_share_the_volume_starts() {
    let mut setup = Setup::new(false);
    std::fs::write(&setup.demoting.dirty_data_max, b"0\n").expect("the parameter");
    let least = skyzfs_local::inplace::bound::least(SIZE_MIB << 20, 0).total();
    let demoting = Demoting {
        bound: Some(least),
        ..setup.demoting.clone()
    };
    let output = setup.run_with(&demoting, None, Mutants::default());
    assert_eq!(output.exit, Exit::Done, "{output:?}");
    assert_eq!(
        output.out,
        format!(
            "demoted to cache: base {}, 512 blocks present, bound {least} bytes; the image \
             2097152 bytes against its share of the bound 1048576 bytes: 1048576 bytes over its \
             share at the first start, until eviction, once allowed, brings it down\n",
            "4e".repeat(32)
        )
    );
    assert_eq!(
        setup.volume_file().bound,
        Some(Bound {
            bytes: least,
            dirty_data_max: 0
        })
    );
}

/// Offline only: a daemon's lock, or a device of this boot under the
/// recorded number in any state, refuses with 5. The defect that does
/// not look for the device demotes under a live server.
#[test]
fn a_volume_held_or_with_a_device_is_refused_with_5() {
    let mut setup = Setup::new(false);
    let lock = inplace::lock(&setup.dir()).expect("the lock");
    let demoting = setup.demoting.clone();
    refused(&mut setup, &demoting, Exit::RefusedHeld, "a daemon holds");
    drop(lock);
    for state in [DeviceState::Live, DeviceState::Waiting, DeviceState::Dead] {
        let mut setup = Setup::new(false);
        setup.attached(state);
        let demoting = setup.demoting.clone();
        refused(&mut setup, &demoting, Exit::RefusedHeld, "Nothing was done");
    }
    let mut setup = Setup::new(false);
    setup.attached(DeviceState::Live);
    let demoting = setup.demoting.clone();
    let output = setup.run_with(&demoting, None, Mutants(Mutants::DEVICE_NOT_CHECKED));
    assert_eq!(output.exit, Exit::Done, "the defect: {output:?}");
}

/// Head must be the cut the intent map names: a row of another cut, a
/// head that is not the row's commit, no row, a row that cannot be
/// read: 2, nothing changed. The defects that do not compare demote
/// onto a head whose content is not the image's.
#[test]
fn a_head_that_is_not_the_committed_cut_is_refused_with_2() {
    // Each setup has a state of its own: the rows are made of its cut.
    fn rows(setup: &Setup) -> [(Option<Vec<u8>>, &'static str, u8); 4] {
        let committed = skyzfs_local::inplace::demote::demotable(&setup.dir())
            .expect("demotable")
            .committed;
        let other = CommittedCut {
            number: committed.number + 1,
            ..committed
        };
        [
            (
                Some(row::encode_with(&other, &HEAD, None)),
                "head is not the image's content",
                Mutants::ROW_NOT_COMPARED,
            ),
            (
                Some(row::encode_with(&committed, &[0x99; 32], None)),
                "is not the commit its row names",
                Mutants::HEAD_NOT_COMPARED,
            ),
            (None, "head has no row", 0),
            (Some(b"not a row".to_vec()), "cannot be read", 0),
        ]
    }
    let mut setup = Setup::new(false);
    let demoting = setup.demoting.clone();
    for (i, (row, says, mutant)) in rows(&setup).into_iter().enumerate() {
        setup.looked.row = row;
        refused(&mut setup, &demoting, Exit::Usage, says);
        if mutant != 0 {
            let mut planted = Setup::new(false);
            let row = rows(&planted)[i].0.clone();
            planted.looked.row = row;
            let demoting = planted.demoting.clone();
            let output = planted.run_with(&demoting, None, Mutants(mutant));
            assert_eq!(
                output.exit,
                Exit::Done,
                "the defect {mutant:#x}: {output:?}"
            );
        }
    }
}

/// The volume's own refusals: a block written since the last cut (2), a
/// volume marked failed (4), no place in object storage (1), object
/// storage not answering (1), a bound under the least (2), the
/// parameter not readable (1). Nothing changed.
#[test]
fn a_volume_not_known_to_be_uploaded_or_with_no_place_is_refused() {
    let mut setup = Setup::new(true);
    let demoting = setup.demoting.clone();
    refused(&mut setup, &demoting, Exit::Usage, "regions written since");
    let mut setup = Setup::new(false);
    std::fs::write(setup.demoting.volume.dir.join(MARKER_NAME), b"").expect("marked");
    let demoting = setup.demoting.clone();
    refused(&mut setup, &demoting, Exit::RefusedFailed, "marked failed");
    let mut setup = Setup::new(false);
    std::fs::remove_file(setup.demoting.volume.dir.join("remote")).expect("removed");
    let demoting = setup.demoting.clone();
    refused(
        &mut setup,
        &demoting,
        Exit::Error,
        "no place in object storage",
    );
    let mut setup = Setup::new(false);
    let before = setup.files();
    let demoting = setup.demoting.clone();
    let output = demote_with(
        &demoting,
        &mut setup.kernel,
        (BOOT, &mut crate::keyed::own_keys()),
        |_: &Remote, _: Option<&crate::keyed::Sealed>| {
            Err("object storage did not answer".to_string().into())
        },
        &mut |_| ControlFlow::Continue(()),
        Mutants::default(),
    );
    assert_eq!(output.exit, Exit::Error, "{output:?}");
    assert!(output.err.contains("did not answer"), "{output:?}");
    assert!(setup.files() == before, "a file changed");
    let demoting = Demoting {
        bound: Some(1 << 20),
        ..setup.demoting.clone()
    };
    refused(&mut setup, &demoting, Exit::Usage, "is under the least");
    let demoting = Demoting {
        bound: Some(1 << 40),
        dirty_data_max: setup.keep.path().join("no such file"),
        ..setup.demoting.clone()
    };
    refused(&mut setup, &demoting, Exit::Error, "zfs_dirty_data_max");
}

/// `--dry-run` (M3.9's preparation): where the demotion would succeed,
/// unbounded and bounded, the line it would print with "would demote",
/// a line that nothing was changed, exit 0, and every file as it was;
/// the demotion run after it prints the same line with "demoted". A
/// refusal is said as the demotion says it and ends with 2 (5, 4 and 2
/// alike), nothing changed; where it cannot tell, 1.
///
/// Mutants: the dry run demotes all the same; a refusal's own status
/// passed on.
#[test]
fn a_dry_run_says_what_a_demotion_would_do_and_changes_nothing() {
    let dry = |setup: &Setup| Demoting {
        dry_run: true,
        ..setup.demoting.clone()
    };
    for bounded in [false, true] {
        let mut setup = Setup::new(false);
        let bound =
            bounded.then(|| skyzfs_local::inplace::bound::least(SIZE_MIB << 20, 1 << 20).total());
        let demoting = Demoting {
            bound,
            ..dry(&setup)
        };
        let before = setup.files();
        let output = setup.run_with(&demoting, None, Mutants::default());
        assert_eq!(output.exit, Exit::Done, "{output:?}");
        assert!(setup.files() == before, "the dry run changed a file");
        let (line, rest) = output.out.split_once('\n').expect("two lines");
        assert_eq!(
            rest,
            format!(
                "{}\ndry run: every check passed; nothing was changed\n",
                crate::demote::NAMES_EVERY_REGION
            )
        );
        let said = line.strip_prefix("would demote to cache: ").expect(line);
        assert_eq!(setup.volume_file().policy, Policy::Complete);
        let real = Demoting {
            dry_run: false,
            ..demoting.clone()
        };
        let demoted = setup.run_with(&real, None, Mutants::default());
        assert_eq!(demoted.exit, Exit::Done, "{demoted:?}");
        assert_eq!(demoted.out, format!("demoted to cache: {said}\n"));
        assert_eq!(said.contains(", bound "), bounded, "{said}");
        // The mutant demotes.
        let mut planted = Setup::new(false);
        let demoting = Demoting {
            bound,
            ..dry(&planted)
        };
        planted.run_with(&demoting, None, Mutants(Mutants::DRY_RUN_RUNS));
        assert_eq!(planted.volume_file().policy, Policy::Cache, "the mutant");
    }

    // Refusals: held (5), failed (4), not a committed cut's head (2).
    let mut held = Setup::new(false);
    held.attached(DeviceState::Live);
    let mut failed = Setup::new(false);
    std::fs::write(failed.demoting.volume.dir.join(MARKER_NAME), b"").expect("marked");
    let mut unnamed = Setup::new(false);
    unnamed.looked.row = None;
    for (setup, would, says) in [
        (&mut held, Exit::RefusedHeld, "a server is live"),
        (&mut failed, Exit::RefusedFailed, "marked failed"),
        (&mut unnamed, Exit::Usage, "head has no row"),
    ] {
        let demoting = dry(setup);
        let before = setup.files();
        let output = setup.run_with(&demoting, None, Mutants::default());
        assert_eq!(output.exit, Exit::Usage, "{says}: {output:?}");
        assert!(output.err.contains(says), "{says}: {output:?}");
        assert!(
            output.err.contains(&format!(
                "dry run: a demotion would be refused (it would exit {}); nothing was changed",
                would.status()
            )),
            "{output:?}"
        );
        assert!(output.out.is_empty(), "{output:?}");
        assert!(setup.files() == before, "{says}: a file changed");
        let planted = setup.run_with(&demoting, None, Mutants(Mutants::DRY_RUN_KEEPS_STATUS));
        assert_eq!(
            planted.exit == Exit::Usage,
            would == Exit::Usage,
            "the mutant: {planted:?}"
        );
    }

    // It cannot tell: no place in object storage.
    let mut setup = Setup::new(false);
    std::fs::remove_file(setup.demoting.volume.dir.join("remote")).expect("removed");
    let demoting = dry(&setup);
    let before = setup.files();
    let output = setup.run_with(&demoting, None, Mutants::default());
    assert_eq!(output.exit, Exit::Error, "{output:?}");
    assert!(
        output
            .err
            .contains("dry run: could not tell whether a demotion would succeed"),
        "{output:?}"
    );
    assert!(setup.files() == before, "a file changed");
}

/// Cut off after each step: exit 1 and the step named; before the
/// rename the volume is `complete` and the command run again is refused
/// with 2, nothing changed (M4.2: the first step named every region, so
/// a cut owes every block); after, it is `cache`.
#[test]
fn a_demotion_cut_off_after_any_step_is_whole_and_refused_again_while_complete() {
    for step in Step::ALL {
        let mut setup = Setup::new(false);
        let demoting = setup.demoting.clone();
        let output = setup.run_with(&demoting, Some(step), Mutants::default());
        assert_eq!(output.exit, Exit::Error, "{output:?}");
        assert!(
            output
                .err
                .contains(&format!("stopped after step {}", step.name())),
            "{output:?}"
        );
        let switched = matches!(step, Step::Rename | Step::Sync);
        let policy = setup.volume_file().policy;
        assert_eq!(
            policy,
            if switched {
                Policy::Cache
            } else {
                Policy::Complete
            },
            "{step:?}"
        );
        if !switched {
            let before = setup.files();
            let output = setup.run();
            assert_eq!(output.exit, Exit::Usage, "{step:?}: {output:?}");
            assert!(
                output.err.contains("regions written since"),
                "{step:?}: {output:?}"
            );
            assert!(
                setup.files() == before,
                "{step:?}: the refusal changed a file"
            );
            assert_eq!(setup.volume_file().policy, Policy::Complete, "{step:?}");
        }
    }
}

/// The plants of a test-hooks build are said on standard error and
/// planted: `demote-named-taken` demotes a volume with a region named.
#[cfg(feature = "test-hooks")]
#[test]
fn the_plants_are_said_and_planted() {
    use skyzfs_local::inplace::demote::Plant;
    let mut setup = Setup::new(true);
    let demoting = Demoting {
        plants: vec![Plant::NamedTaken, Plant::BlockAbsent],
        ..setup.demoting.clone()
    };
    let output = setup.run_with(&demoting, None, Mutants::default());
    assert_eq!(output.exit, Exit::Done, "{output:?}");
    for name in ["demote-named-taken", "demote-block-absent"] {
        assert!(
            output.err.contains(&format!(
                "skyzfsd: test hook --plant {name}: planted, the demotion breaks this rule on \
                 purpose"
            )),
            "{output:?}"
        );
    }
}

/// D-T18, `demote` with the key (M4.5f step f7): an encrypted volume
/// given no passphrase is refused with 2 before object storage is read,
/// every file as it was; given one, it is unlocked from `sb.copy` (no
/// `sb/0` read, the process made not dumpable), and the look is given
/// its key and mark; a look the mark refuses (a replayed head) is 20,
/// with nothing changed.
#[test]
fn demote_takes_the_key() {
    use crate::keyed::testing::{self, Bucket, Stub};
    use crate::keyed::{KeyRun, Sealed};
    let mut setup = Setup::new(false);
    let dir = setup.demoting.volume.dir.clone();
    let plain = crate::remote::read(&dir).expect("read").expect("a place");
    let key = testing::key_of(9, plain.id);
    let remote = plain.encrypted(crate::keyed::pinned(&key).expect("pinned"));
    crate::remote::write(&dir, &remote).expect("the place");
    let superblock =
        testing::superblock(&key, remote.id, SIZE_MIB << 20, crate::upload::SHARD_BYTES);
    std::fs::write(dir.join(crate::encrypted::SB_COPY), &superblock).expect("sb.copy");
    // The passphrase and the KDF lock outside the volume's files.
    let keys_dir = tempfile::tempdir().expect("a directory");
    let options = testing::options(keys_dir.path());
    let kdf = Stub::default();
    let mut steps = Bucket::new(skynbd_store::MemoryStore::new());
    let mut run =
        |setup: &mut Setup,
         demoting: &Demoting,
         look: &mut dyn FnMut(Option<&Sealed>) -> Result<Looked, Refused>| {
            demote_with(
                demoting,
                &mut setup.kernel,
                (
                    BOOT,
                    &mut KeyRun {
                        steps: &mut steps,
                        kdf: &kdf,
                    },
                ),
                |_: &Remote, sealed: Option<&Sealed>| look(sealed),
                &mut |_| ControlFlow::Continue(()),
                Mutants::default(),
            )
        };
    let before = setup.files();
    // No passphrase.
    let demoting = setup.demoting.clone();
    let output = run(&mut setup, &demoting, &mut |_| panic!("looked"));
    assert_eq!(output.exit, Exit::Usage, "{output:?}");
    assert!(output.err.contains("give its passphrase"), "{}", output.err);
    assert_eq!(setup.files(), before);
    // A replayed head, as the look says it.
    let demoting = Demoting {
        key: options,
        ..setup.demoting.clone()
    };
    let output = run(&mut setup, &demoting, &mut |sealed| {
        assert!(sealed.is_some(), "the look is given the key");
        Err(Refused {
            exit: Exit::RefusedByMark,
            why: "refs refused: rule 3 (head) at seq 2, head 4e4e: accept-refs".into(),
        })
    });
    assert_eq!(output.exit, Exit::RefusedByMark, "{output:?}");
    assert!(output.err.contains("refs refused"), "{}", output.err);
    assert_eq!(setup.files(), before);
    // The key's look.
    let looked = setup.looked.clone();
    let kcv = key.kcv().expect("a KCV");
    let output = run(&mut setup, &demoting, &mut |sealed| {
        let sealed = sealed.expect("the key");
        assert_eq!(sealed.key.kcv().expect("a KCV"), kcv);
        Ok(looked.clone())
    });
    assert_eq!(output.exit, Exit::Done, "{output:?}");
    assert_eq!(kdf.ran(), 2, "one KDF run a run");
    assert!(
        steps.asked.is_empty(),
        "sb.copy, no sb/0: {:?}",
        steps.asked
    );
    assert!(steps.not_dumpable);
    assert_eq!(setup.volume_file().policy, Policy::Cache);
}
