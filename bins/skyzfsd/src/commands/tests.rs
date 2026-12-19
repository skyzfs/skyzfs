//! `status` and `detach` against a kernel of the test's own, with the
//! real records, the real status file and a real store.

use std::collections::BTreeMap;
use std::path::PathBuf;

use skyzfs_blk::Base;
use skyzfs_local::fs::FsDir;
use skyzfs_local::inplace::{Cut, Opened, VolumeConfig};
use skyzfs_ublk::lifecycle::{
    AddError, Attachment, DeviceInfo, DeviceState, Failure, Held, Reason, Records, Shape,
};
use skyzfs_ublk::pump::Counters;
use skyzfs_ublk::status::{CutsShown, Status, StoreShown};

use super::*;
use crate::remote::Remote;
use crate::upload::Placed;

/// The first phase of a start on the volume in `dir`, as the daemon's
/// lifecycle takes it: the lock, then the open.
fn open(dir: &Path) -> Result<Opened<FsDir>, OpenError> {
    let dir = FsDir::new(dir).expect("the directory");
    let lock = inplace::lock(&dir)?;
    Opened::open(dir, lock, OpenOptions::default()).map_err(|(e, _)| e)
}

const BOOT: [u8; 16] = [7; 16];
const NONCE: [u8; 16] = [0xA5; 16];
const SHAPE: Shape = Shape {
    size: 8 << 20,
    queues: 1,
    depth: 64,
    flags: 0x18,
};

/// A kernel that keeps devices. A device in `held` keeps its number
/// when it is deleted.
#[derive(Default)]
struct Kernel {
    devices: BTreeMap<u32, DeviceInfo>,
    held: Vec<u32>,
    deleted: Vec<u32>,
    /// The kernel's release; 7.0.0 when `None`.
    release: Option<String>,
}

impl Control for Kernel {
    fn features(&mut self) -> io::Result<Option<u64>> {
        Ok(Some(u64::MAX))
    }
    fn release(&mut self) -> io::Result<String> {
        Ok(self.release.clone().unwrap_or_else(|| "7.0.0".to_string()))
    }
    fn info(&mut self, number: u32) -> io::Result<Option<DeviceInfo>> {
        Ok(self.devices.get(&number).copied())
    }
    fn add(&mut self, _number: u32, _shape: &Shape) -> Result<(), AddError> {
        Err(AddError::Other(io::Error::other("not in these tests")))
    }
    fn disown(&mut self, _number: u32) {}
    fn delete(&mut self, number: u32) -> io::Result<()> {
        self.deleted.push(number);
        if self.held.contains(&number) {
            if let Some(device) = self.devices.get_mut(&number) {
                device.state = DeviceState::Dead;
            }
        } else {
            self.devices.remove(&number);
        }
        Ok(())
    }
    fn begin_recovery(&mut self, _number: u32) -> io::Result<()> {
        Err(io::Error::other("not in these tests"))
    }
    fn client_holds(&mut self, _number: u32) -> Option<bool> {
        None
    }
}

struct Setup {
    _keep: tempfile::TempDir,
    volume: Volume,
    kernel: Kernel,
}

impl Setup {
    /// A volume, and nothing attached.
    fn new() -> Self {
        let keep = tempfile::tempdir().expect("a directory");
        let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
        std::fs::create_dir(&dir).expect("the volume's directory");
        std::fs::create_dir(&run_dir).expect("the run directory");
        let config = VolumeConfig {
            volume: *b"a volume on disk",
            size_mib: 8,
            base: Base::Empty,
            write_unit: system_write_unit(),
        };
        inplace::create(&FsDir::new(&dir).expect("the directory"), &config).expect("create");
        Self {
            _keep: keep,
            volume: Volume { dir, run_dir },
            kernel: Kernel::default(),
        }
    }

    fn records(&self) -> Files {
        Files::new(&self.volume.dir, &self.volume.run_dir, BOOT, Duration::ZERO).expect("records")
    }

    /// A daemon of this boot attached device 4, and the kernel has it
    /// in `state`.
    fn attached(mut self, state: DeviceState) -> Self {
        let mut records = self.records();
        records.create_run_dirs().expect("the run directories");
        records
            .write_attachment(&Attachment {
                number: 4,
                nonce: NONCE,
                boot: BOOT,
                shape: SHAPE,
            })
            .expect("the record");
        records.write_note(4, &NONCE).expect("the note");
        self.kernel.devices.insert(
            4,
            DeviceInfo {
                state,
                shape: SHAPE,
            },
        );
        self
    }

    /// A status file's content for this volume: [`sample`] with the
    /// store's identity.
    fn sample(&self) -> Status {
        let dir = FsDir::new(&self.volume.dir).expect("the directory");
        Status {
            identity: inplace::identity_of(&dir).expect("a volume file"),
            ..sample()
        }
    }

    fn status_path(&self) -> PathBuf {
        self.records().volume_run_dir().join(status::STATUS)
    }

    fn status(&mut self) -> Output {
        let now = Now {
            boot: BOOT,
            uptime_ms: 10_250,
        };
        status(&self.volume, &mut self.kernel, &now)
    }

    fn detach(&mut self) -> Output {
        detach(&self.volume, false, &mut self.kernel, BOOT)
    }
}

fn value<'a>(out: &'a str, key: &str) -> Option<&'a str> {
    out.lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix(' '))
}

fn sample() -> Status {
    Status {
        version: skyzfs_ublk::status::VERSION,
        pid: 4242,
        queues: 1,
        depth: 64,
        boot: BOOT,
        identity: [3; 16],
        written_ms: 10_000,
        counters: Counters {
            reads: 5,
            writes: 6,
            flushes: 7,
            discards: 8,
            write_zeroes: 9,
            refused: 0,
            in_flight: 2,
            in_flight_max: 2,
            commands_aborted: 0,
            commands_failed: 0,
            last_command_failure: 0,
            stop_left: 0,
        },
        failures: 0,
        first_write_copies: 0,
        start_ms: 0,
        shown: StoreShown {
            cuts: Some(CutsShown {
                count: 3,
                newest: Some(Cut {
                    number: 3,
                    group: 12,
                    itself: true,
                }),
            }),
            ..StoreShown::default()
        },
    }
}

#[test]
fn a_directory_that_is_no_volume_is_an_error_and_gets_no_lock_file() {
    let keep = tempfile::tempdir().expect("a directory");
    let volume = Volume {
        dir: keep.path().join("empty"),
        run_dir: keep.path().join("run"),
    };
    std::fs::create_dir(&volume.dir).expect("the directory");
    let mut kernel = Kernel::default();
    let now = Now {
        boot: BOOT,
        uptime_ms: 0,
    };
    for output in [
        status(&volume, &mut kernel, &now),
        detach(&volume, false, &mut kernel, BOOT),
    ] {
        assert_eq!(output.exit, Exit::Error);
        assert!(output.out.is_empty());
        assert!(output.err.contains("no volume in"), "{}", output.err);
    }
    let left = std::fs::read_dir(&volume.dir).expect("read").count();
    assert_eq!(
        left, 0,
        "something was made in a directory that is no volume"
    );
}

#[test]
fn status_prints_one_key_and_value_per_line_as_the_rig_reads_them() {
    // Nothing attached.
    let mut setup = Setup::new();
    let output = setup.status();
    assert_eq!((output.exit, output.err.as_str()), (Exit::Done, ""));
    assert_eq!(output.out, "state detached\n");

    // Served: the rig's keys, each a line of its own, with the value
    // behind one blank.
    let mut setup = Setup::new().attached(DeviceState::Live);
    status::write(&setup.status_path(), &setup.sample()).expect("the status file");
    let output = setup.status();
    assert_eq!((output.exit, output.err.as_str()), (Exit::Done, ""));
    for (key, wanted) in [
        ("state", "serving"),
        ("device", "/dev/ublkb4"),
        ("queues", "1"),
        ("depth", "64"),
        ("reads", "5"),
        ("writes", "6"),
        ("flushes", "7"),
        ("discards", "8"),
        ("write_zeroes", "9"),
        ("held", "2"),
        ("first_write_copies", "0"),
        ("cuts", "3"),
        ("cut_group", "12"),
        ("cut_opens", "itself"),
        ("pid", "4242"),
        ("age_ms", "250"),
    ] {
        assert_eq!(value(&output.out, key), Some(wanted), "{key}");
    }
    // None of the log store's keys (M2.1).
    for gone in [
        "unstored",
        "recovered_unacknowledged",
        "log_live",
        "checkpoint_steps",
        "checkpoint_syncs",
        "checkpoint_step",
        "replayed_bytes",
    ] {
        assert_eq!(value(&output.out, gone), None, "{gone}");
    }
    assert!(!output.out.contains("time_"), "{}", output.out);

    // The server is gone: no pid to kill, and the counters are said to
    // be left behind.
    let mut setup = Setup::new().attached(DeviceState::Waiting);
    status::write(&setup.status_path(), &setup.sample()).expect("the status file");
    let output = setup.status();
    assert_eq!(value(&output.out, "state"), Some("waiting for a server"));
    assert_eq!(value(&output.out, "pid"), None);
    assert_eq!(value(&output.out, "reads"), Some("5"));
}

#[test]
fn status_shows_a_failure_of_this_boot_and_says_when_its_file_cannot_be_read() {
    let mut setup = Setup::new().attached(DeviceState::Dead);
    setup
        .records()
        .write_failure(&Failure {
            held: Held::Yes,
            reason: Reason::LogFailed,
            identity: [3; 16],
        })
        .expect("the failure note");
    let output = setup.status();
    assert_eq!(output.exit, Exit::Done);
    assert_eq!(
        value(&output.out, "state"),
        Some("failed, held by a client: not served again in this boot")
    );
    assert_eq!(value(&output.out, "failure_held"), Some("yes"));

    // A status file that is not whole: said, exit 1, and the state is
    // printed all the same.
    std::fs::write(setup.status_path(), b"half").expect("write");
    let output = setup.status();
    assert_eq!(output.exit, Exit::Error);
    assert!(output.err.contains("the status file cannot be read"));
    assert!(value(&output.out, "state").is_some());
    assert_eq!(value(&output.out, "reads"), None);

    // A failure note that is not whole counts as held.
    std::fs::remove_file(setup.status_path()).expect("remove");
    std::fs::write(setup.records().failure_path(), b"half").expect("write");
    let output = setup.status();
    assert_eq!(
        value(&output.out, "state"),
        Some("failed, held by a client: not served again in this boot")
    );
}

/// On a kernel below 6.11 a detach refuses before it looks at anything,
/// with status 1 and a message that names the asynchronous delete and
/// the override; with the override it deletes.
#[test]
fn detach_on_a_kernel_without_the_asynchronous_delete_is_refused_unless_asserted() {
    let mut setup = Setup::new().attached(DeviceState::Waiting);
    setup.kernel.release = Some("6.8.0-45-generic".to_string());
    let output = setup.detach();
    assert_eq!(output.exit, Exit::Error);
    assert!(output.out.is_empty());
    for said in [
        "not detached",
        "UBLK_U_CMD_DEL_DEV_ASYNC",
        "Linux 6.11",
        "--kernel-has-async-delete",
        "Nothing was done",
    ] {
        assert!(output.err.contains(said), "{said}: {}", output.err);
    }
    assert!(setup.kernel.deleted.is_empty());
    assert!(setup.kernel.devices.contains_key(&4));
    assert!(setup.records().attachment().expect("read").is_some());

    let output = detach(&setup.volume, true, &mut setup.kernel, BOOT);
    assert_eq!(output.exit, Exit::Done, "{}", output.err);
    assert_eq!(output.out, "deleted /dev/ublkb4\n");
}

#[test]
fn detach_exits_and_speaks_as_the_rig_expects_for_each_thing_it_finds() {
    // Nothing: 0, on standard output.
    let mut setup = Setup::new();
    let output = setup.detach();
    assert_eq!(output.exit, Exit::Done);
    assert!(output.out.starts_with("nothing to detach") && output.err.is_empty());

    // A waiting device and one that was never started: deleted, 0.
    for state in [DeviceState::Waiting, DeviceState::Dead] {
        let mut setup = Setup::new().attached(state);
        let output = setup.detach();
        assert_eq!(output.exit, Exit::Done);
        assert_eq!(
            (output.out.as_str(), output.err.as_str()),
            ("deleted /dev/ublkb4\n", "")
        );
        assert!(setup.kernel.devices.is_empty());
        assert_eq!(setup.records().attachment().expect("read"), None);
        // And again: nothing is left to do.
        assert!(setup.detach().out.starts_with("nothing to detach"));
    }

    // Deleted and still held: 6, and said on standard error. A script
    // can tell it from "nothing of this volume is left attached".
    let mut setup = Setup::new().attached(DeviceState::Waiting);
    setup.kernel.held.push(4);
    let output = setup.detach();
    assert_eq!(output.exit, Exit::DeletedHeld);
    assert_eq!(output.exit.status(), 6);
    assert!(output.out.is_empty());
    assert!(output.err.contains("still holds it open"), "{}", output.err);
    assert_eq!(setup.kernel.deleted, [4]);

    // Deleted before and still held looks like never started: it is
    // deleted again, which does no harm, and said to be held.
    let mut setup = Setup::new().attached(DeviceState::Dead);
    setup.kernel.held.push(4);
    let output = setup.detach();
    assert_eq!(output.exit, Exit::DeletedHeld);
    assert!(output.err.contains("still holds it open"), "{}", output.err);
    assert_eq!(setup.kernel.deleted, [4]);

    // No server, no note, the recorded values: deleted before and
    // still held, or another's. Whose it is cannot be told: 1, said in
    // its own words, nothing done, the record stays.
    let mut setup = Setup::new().attached(DeviceState::Dead);
    setup.records().remove_note(4).expect("the note");
    let output = setup.detach();
    assert_eq!(output.exit, Exit::Error);
    assert!(output.out.is_empty());
    assert!(
        output.err.contains("has no server and no note"),
        "{}",
        output.err
    );
    assert!(setup.kernel.deleted.is_empty());
    assert!(setup.records().attachment().expect("read").is_some());

    // Not known to be this volume's: 1, nothing done.
    for (nonce, said) in [
        (Some([0x5A; 16]), "is not this volume's"),
        (None, "has this volume's values and no note"),
    ] {
        let mut setup = Setup::new().attached(DeviceState::Waiting);
        let mut records = setup.records();
        match nonce {
            Some(nonce) => records.write_note(4, &nonce).expect("the note"),
            None => records.remove_note(4).expect("the note"),
        }
        let output = setup.detach();
        assert_eq!(output.exit, Exit::Error);
        assert!(output.err.contains(said), "{}", output.err);
        assert!(output.err.contains("nothing was done"));
        assert!(setup.kernel.deleted.is_empty());
        assert!(setup.records().attachment().expect("read").is_some());
    }

    // Live under a server: 5, nothing done.
    let mut setup = Setup::new().attached(DeviceState::Live);
    let output = setup.detach();
    assert_eq!(output.exit, Exit::RefusedHeld);
    assert!(output.err.contains("a server is live on /dev/ublkb4"));
    assert!(setup.kernel.deleted.is_empty());
}

#[test]
fn detach_of_a_volume_a_daemon_holds_gives_up_after_two_seconds_and_touches_nothing() {
    assert_eq!(LOCK_PAUSE * LOCK_RETRIES, Duration::from_secs(2));
    let mut setup = Setup::new().attached(DeviceState::Waiting);
    let daemon = open(&setup.volume.dir).expect("open");
    let began = std::time::Instant::now();
    let output = setup.detach();
    assert!(began.elapsed() >= Duration::from_secs(2));
    assert_eq!(output.exit, Exit::RefusedHeld);
    assert!(output.err.contains("a daemon holds this volume"));
    assert!(setup.kernel.deleted.is_empty());
    assert!(setup.records().attachment().expect("read").is_some());
    drop(daemon);
    assert_eq!(setup.detach().out, "deleted /dev/ublkb4\n");
}

#[test]
fn detach_leaves_the_failure_note_and_create_warns_of_one_of_this_boot() {
    let mut setup = Setup::new().attached(DeviceState::Waiting);
    let (dir, run_dir) = (setup.volume.dir.clone(), setup.volume.run_dir.clone());
    assert_eq!(create_warning(&dir, &run_dir, &BOOT), None);

    for (held, said) in [
        (false, "--acknowledge-failure"),
        (true, "not served before a reboot"),
    ] {
        setup
            .records()
            .write_failure(&Failure {
                held: held.into(),
                reason: Reason::Short,
                identity: [0; 16],
            })
            .expect("the failure note");
        let warning = create_warning(&dir, &run_dir, &BOOT).expect("a warning");
        assert!(warning.contains(said), "{warning}");
        // Another boot: the note means nothing.
        assert_eq!(create_warning(&dir, &run_dir, &[8; 16]), None);
    }

    let output = setup.detach();
    assert_eq!(output.out, "deleted /dev/ublkb4\n");
    let note = setup.records().failure().expect("read");
    assert_eq!(
        note.map(|f| f.held),
        Some(Held::Yes),
        "detach touched the note"
    );

    // A note that is not whole warns as a held one does.
    std::fs::write(setup.records().failure_path(), b"half").expect("write");
    let warning = create_warning(&dir, &run_dir, &BOOT).expect("a warning");
    assert!(warning.contains("not served before a reboot"));
}

fn creating(dir: &Path, run_dir: &Path, size: u64, base_pattern: Option<u64>) -> Create {
    Create {
        dir: dir.into(),
        size,
        run_dir: run_dir.into(),
        base_pattern,
        zero_fill: false,
        remote: None,
        cache_of_head: false,
        bound: None,
        // No parameter file: a create with no bound reads none.
        dirty_data_max: run_dir.join("no-zfs-module-here"),
        key: Box::default(),
    }
}

/// `zfs_dirty_data_max` as the module gives it, in a file of `keep`: 1 GiB.
fn parameter(keep: &Path) -> PathBuf {
    let file = keep.join("zfs_dirty_data_max");
    std::fs::write(&file, b"1073741824\n").expect("the parameter");
    file
}

/// The least bound of a volume of 8 MiB on a node whose
/// `zfs_dirty_data_max` is 1 GiB, worked out by hand: the floor 3 GiB,
/// the copies' bound 256 MiB, the state 98 304 (the present map's two
/// pages, three copies each, the intent map's two, sixteen small files
/// of 4 KiB) and the labels 1 MiB.
const LEAST_8_MIB: u64 = 3_490_807_808;

/// The refusal of a bound under the least, as the M3.8 design note
/// words it (item 3), for `command` and a volume of 8 MiB on a node of
/// 1 GiB of `zfs_dirty_data_max`.
fn under_least(command: &str, bound: u64) -> String {
    format!(
        "skyzfsd {command}: --bound {bound} is under the least this node allows, 3490807808 \
         bytes:\nthe floor 3221225472 (3 x zfs_dirty_data_max 1073741824, in 4 MiB regions), the \
         copies' bound 268435456,\nthe state 98304 and the labels 1048576. Give --bound \
         3490807808 or more, or lower\nzfs_dirty_data_max on this node. Nothing was made.\n"
    )
}

fn placed_at(dir: &Path, run_dir: &Path) -> Create {
    Create {
        remote: Some(Remote::new("http://127.0.0.1:9000", "volumes", "pg-1").expect("a place")),
        ..creating(dir, run_dir, 8 << 20, None)
    }
}

/// `create --endpoint --bucket --volume`: the place is made first, with
/// the volume's size; then the volume, and its place in the file
/// `remote` beside it, which `serve` reads. The line names the place.
/// A create with no place asks nothing of object storage and writes no
/// file.
#[test]
fn create_with_a_place_makes_it_first_and_writes_it_beside_the_volume() {
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let asked = placed_at(&dir, &run_dir);
    let mut asked_for = None;
    let output = create_placed(&asked, *b"0123456789abcdef", Some(BOOT), |remote, size| {
        assert!(!dir.exists(), "the place comes first");
        asked_for = Some((remote.clone(), size));
        Ok(Placed::Made)
    });
    assert_eq!(
        (output.exit, output.err.as_str()),
        (Exit::Done, ""),
        "{output:?}"
    );
    let remote = asked.remote.clone().expect("a place");
    assert_eq!(asked_for, Some((remote.clone(), 8 << 20)));
    assert_eq!(crate::remote::read(&dir), Ok(Some(remote.clone())));
    assert!(!dir.join(crate::remote::REMOTE_NEW).exists());
    assert!(
        output
            .out
            .ends_with(&format!(", in object storage {remote} (made)\n")),
        "{}",
        output.out
    );
    open(&dir).expect("the store opens what create made");

    // Taken where a create left it: said so.
    let again = keep.path().join("again");
    let output = create_placed(
        &placed_at(&again, &run_dir),
        *b"0123456789abcdef",
        Some(BOOT),
        |_, _| Ok(Placed::Found),
    );
    assert_eq!(output.exit, Exit::Done);
    assert!(output.out.ends_with("(found empty)\n"), "{}", output.out);

    // No place: nothing asked, no file.
    let plain = keep.path().join("plain");
    let output = create_placed(
        &creating(&plain, &run_dir, 8 << 20, None),
        *b"0123456789abcdef",
        Some(BOOT),
        |_, _| panic!("asked of object storage"),
    );
    assert_eq!(output.exit, Exit::Done);
    assert_eq!(crate::remote::read(&plain), Ok(None));
}

/// The test hook `--cache-of-head`: the head the place answers is the
/// base of a `cache` volume, which its present map names; the line says
/// the head was taken. A plain create makes a `complete` volume.
#[test]
fn create_cache_of_head_makes_a_cache_volume_on_the_head() {
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let asked = Create {
        cache_of_head: true,
        ..placed_at(&dir, &run_dir)
    };
    let output = create_placed(&asked, *b"0123456789abcdef", Some(BOOT), |_, _| {
        Ok(Placed::Head([9; 32]))
    });
    assert_eq!(
        (output.exit, output.err.as_str()),
        (Exit::Done, ""),
        "{output:?}"
    );
    assert!(
        output
            .out
            .ends_with("(its head taken as the cache volume's base)\n"),
        "{}",
        output.out
    );
    let opened = open(&dir).expect("the store opens what create made");
    assert_eq!(opened.cache_base(), Some([9; 32]));

    let plain = keep.path().join("plain");
    let output = create_placed(
        &placed_at(&plain, &run_dir),
        *b"0123456789abcdef",
        Some(BOOT),
        |_, _| Ok(Placed::Made),
    );
    assert_eq!(output.exit, Exit::Done);
    assert_eq!(open(&plain).expect("opened").cache_base(), None);
}

/// `create --cache-of-head --bound` (M3.8, step 1): a bound under the
/// least this node allows is refused before anything is made, with
/// exit 2 and the design note's words: the place in object storage is
/// not asked for, and no directory is made. A bound of exactly the
/// least is taken, and the volume file records it with the parameter
/// read; a bound of nothing is under any least.
#[test]
fn create_cache_of_head_with_a_bound_under_the_least_makes_nothing_and_exits_2() {
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let file = parameter(keep.path());
    for bound in [LEAST_8_MIB - 1, 0, 1] {
        let asked = Create {
            cache_of_head: true,
            bound: Some(bound),
            dirty_data_max: file.clone(),
            ..placed_at(&dir, &run_dir)
        };
        let output = create_placed(&asked, *b"0123456789abcdef", Some(BOOT), |_, _| {
            panic!("asked of object storage before the bound was checked")
        });
        assert_eq!(output.exit, Exit::Usage, "{output:?}");
        assert_eq!(output.exit.status(), 2);
        assert_eq!(output.err, under_least("create", bound));
        assert!(output.out.is_empty());
        assert!(!dir.exists(), "{bound}: a directory was made");
    }
    let asked = Create {
        cache_of_head: true,
        bound: Some(LEAST_8_MIB),
        dirty_data_max: file,
        ..placed_at(&dir, &run_dir)
    };
    let output = create_placed(&asked, *b"0123456789abcdef", Some(BOOT), |_, _| {
        Ok(Placed::Head([9; 32]))
    });
    assert_eq!(
        (output.exit, output.err.as_str()),
        (Exit::Done, ""),
        "{output:?}"
    );
    let volume = skyzfs_local::volume::Volume::read(&FsDir::new(&dir).expect("the directory"))
        .expect("its file");
    assert_eq!(volume.policy, skyzfs_local::volume::Policy::Cache);
    assert_eq!(
        volume.bound,
        Some(skyzfs_local::volume::Bound {
            bytes: LEAST_8_MIB,
            dirty_data_max: 1 << 30,
        })
    );
    assert_eq!(open(&dir).expect("opens").cache_base(), Some([9; 32]));
}

/// With `--bound`, a `zfs_dirty_data_max` that cannot be read (the
/// module not loaded) or is not a number refuses the create with exit 1,
/// naming the file it read, before anything is made (Q6). Without
/// `--bound` the parameter is not read: the create is as before, and
/// its volume unbounded.
#[test]
fn create_with_a_bound_and_no_parameter_is_refused_with_exit_1_naming_the_file() {
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let garbled = keep.path().join("garbled");
    std::fs::write(&garbled, b"lots\n").expect("written");
    for file in [keep.path().join("absent"), garbled] {
        let asked = Create {
            cache_of_head: true,
            bound: Some(LEAST_8_MIB),
            dirty_data_max: file.clone(),
            ..placed_at(&dir, &run_dir)
        };
        let output = create_placed(&asked, *b"0123456789abcdef", Some(BOOT), |_, _| {
            panic!("asked of object storage with no parameter")
        });
        assert_eq!(output.exit, Exit::Error, "{output:?}");
        assert!(
            output.err.contains(&file.display().to_string())
                && output.err.contains("zfs_dirty_data_max")
                && output.err.contains("Nothing was made"),
            "{}",
            output.err
        );
        assert!(!dir.exists());
    }
    let asked = Create {
        cache_of_head: true,
        ..placed_at(&dir, &run_dir)
    };
    assert!(!asked.dirty_data_max.exists());
    let output = create_placed(&asked, *b"0123456789abcdef", Some(BOOT), |_, _| {
        Ok(Placed::Head([9; 32]))
    });
    assert_eq!(output.exit, Exit::Done, "{output:?}");
    let volume = skyzfs_local::volume::Volume::read(&FsDir::new(&dir).expect("the directory"))
        .expect("its file");
    assert_eq!(volume.bound, None);
    let len = std::fs::metadata(dir.join(VOLUME_NAME))
        .expect("its file")
        .len();
    assert_eq!(len, 64, "an unbounded cache volume is version 2");
}

/// A place refused (the name is another volume's, or object storage
/// cannot be reached) is exit 1, says why, and makes nothing local: not
/// the directory, nor a volume in one that exists.
#[test]
fn create_with_a_place_refused_makes_nothing() {
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let output = create_placed(
        &placed_at(&dir, &run_dir),
        *b"0123456789abcdef",
        Some(BOOT),
        |_, _| Err("it holds data".into()),
    );
    assert_eq!(output.exit, Exit::Error);
    assert!(output.err.contains("not created"), "{}", output.err);
    assert!(output.err.contains("it holds data"), "{}", output.err);
    assert!(output.out.is_empty());
    assert!(!dir.exists());

    std::fs::create_dir(&dir).expect("the directory");
    let output = create_placed(
        &placed_at(&dir, &run_dir),
        *b"0123456789abcdef",
        Some(BOOT),
        |_, _| Err("no answer".into()),
    );
    assert_eq!(output.exit, Exit::Error);
    assert_eq!(std::fs::read_dir(&dir).expect("listed").count(), 0);

    // `create` alone has no way to object storage: a place is refused.
    let output = create(&placed_at(&dir, &run_dir), *b"0123456789abcdef", Some(BOOT));
    assert_eq!(output.exit, Exit::Error);
    assert_eq!(std::fs::read_dir(&dir).expect("listed").count(), 0);
}

/// A local create refused after the place was made (the directory holds
/// a volume) writes no file `remote` and leaves the volume there as it
/// was. The place stays, empty, for the next create of the name.
#[test]
fn create_with_a_place_refused_locally_writes_no_place() {
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let first = create(
        &creating(&dir, &run_dir, 8 << 20, None),
        [1; 16],
        Some(BOOT),
    );
    assert_eq!(first.exit, Exit::Done);
    let output = create_placed(
        &placed_at(&dir, &run_dir),
        *b"0123456789abcdef",
        Some(BOOT),
        |_, _| Ok(Placed::Made),
    );
    assert_eq!(output.exit, Exit::Error, "{output:?}");
    assert_eq!(crate::remote::read(&dir), Ok(None));
    let volume = skyzfs_local::volume::Volume::read(&FsDir::new(&dir).expect("dir")).expect("read");
    assert_eq!(volume.id, [1; 16]);
}

/// A file `remote` that cannot be written fails the create, which says
/// that the volume was made with no place and what to do; the volume is
/// left, as after any create that fails once its volume file is made.
#[test]
fn create_whose_place_cannot_be_written_says_so() {
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let output = create_with(
        &placed_at(&dir, &run_dir),
        *b"0123456789abcdef",
        Some(BOOT),
        |_, _| Ok(Placed::Made),
        |_, _| Err(io::Error::other("no space")),
    );
    assert_eq!(output.exit, Exit::Error);
    assert!(
        output.err.contains("would be served with no upload") && output.err.contains("no space"),
        "{}",
        output.err
    );
    assert!(
        output.err.contains("could not be written in")
            && output.err.contains(" and create it again")
            && !output.err.contains("  "),
        "one line, its words one space apart (F4 of #118's review): {:?}",
        output.err
    );
    assert_eq!(crate::remote::read(&dir), Ok(None));
    open(&dir).expect("the volume is there");
}

/// `create` makes a volume of the size asked for that the store opens,
/// says its size, its id and its identity in one line, and records the
/// write unit in the volume file.
#[test]
fn create_makes_a_volume_the_store_opens_and_says_what_it_made() {
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    std::fs::create_dir(&dir).expect("the volume's directory");
    let id = *b"0123456789abcdef";

    let output = create(&creating(&dir, &run_dir, 8 << 20, None), id, Some(BOOT));
    assert_eq!((output.exit, output.err.as_str()), (Exit::Done, ""));

    let store = open(&dir).expect("the store opens what create made");
    let identity = store.identity();
    assert_eq!(store.geometry().size_bytes(), 8 << 20);
    drop(store);
    assert_eq!(
        output.out,
        format!(
            "created {}: 8388608 bytes, volume 30313233343536373839616263646566, identity {}\n",
            dir.display(),
            hex(&identity)
        )
    );
    // Nothing of the run directory was made.
    assert!(!run_dir.exists());
    // An empty base: the home image is a hole.
    let home = std::fs::read(dir.join(skyzfs_local::store::HOME_NAME)).expect("the home image");
    assert_eq!(home.len(), 8 << 20);
    assert!(home.iter().all(|b| *b == 0));
    // The volume file says what was made.
    let made = skyzfs_local::volume::Volume::read(&FsDir::new(&dir).expect("dir")).expect("read");
    assert_eq!((made.id, made.size, made.identity), (id, 8 << 20, identity));
    assert_eq!(made.write_unit, system_write_unit());

    // And status and detach take it for a volume.
    let volume = Volume {
        dir: dir.clone(),
        run_dir: run_dir.clone(),
    };
    let mut kernel = Kernel::default();
    let now = Now {
        boot: BOOT,
        uptime_ms: 1,
    };
    assert_eq!(status(&volume, &mut kernel, &now).exit, Exit::Done);
}

/// `create --zero-fill` makes a volume whose image is written whole,
/// with no hole left, which the store opens.
#[test]
fn create_with_zero_fill_writes_the_whole_image() {
    use std::os::unix::fs::MetadataExt;
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    std::fs::create_dir(&dir).expect("the volume's directory");
    let mut asked = creating(&dir, &run_dir, 8 << 20, None);
    asked.zero_fill = true;
    let output = create(&asked, *b"0123456789abcdef", Some(BOOT));
    assert_eq!(output.exit, Exit::Done, "{}", output.err);
    let home = std::fs::metadata(dir.join(skyzfs_local::store::HOME_NAME)).expect("the image");
    assert_eq!(home.len(), 8 << 20);
    assert!(home.blocks() * 512 >= 8 << 20, "{} blocks", home.blocks());
    drop(open(&dir).expect("the store opens what create made"));
}

/// `create` makes a missing directory (its last part, mode 0700), and
/// refuses a missing parent, a path that is not a directory, and a
/// directory that holds a volume: status 1, and nothing changes.
#[test]
fn create_makes_the_last_part_and_refuses_a_missing_parent_a_file_and_a_volume() {
    use std::os::unix::fs::PermissionsExt;
    let keep = tempfile::tempdir().expect("a directory");
    let run_dir = keep.path().join("run");

    let deep = keep.path().join("missing").join("volume");
    let output = create(
        &creating(&deep, &run_dir, 1 << 20, None),
        [1; 16],
        Some(BOOT),
    );
    assert_eq!((output.exit, output.out.as_str()), (Exit::Error, ""));
    assert!(output.err.contains("parent"), "{}", output.err);
    assert!(!keep.path().join("missing").exists());

    let made = keep.path().join("made");
    let output = create(
        &creating(&made, &run_dir, 1 << 20, None),
        [1; 16],
        Some(BOOT),
    );
    assert_eq!(output.exit, Exit::Done, "{}", output.err);
    let mode = std::fs::metadata(&made).expect("made").permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    assert!(open(&made).is_ok());

    let dir = keep.path().join("volume");

    // A file is no directory either.
    std::fs::write(&dir, b"a file").expect("write");
    let output = create(
        &creating(&dir, &run_dir, 1 << 20, None),
        [1; 16],
        Some(BOOT),
    );
    assert_eq!(output.exit, Exit::Error);
    assert_eq!(std::fs::read(&dir).expect("read"), b"a file");
    std::fs::remove_file(&dir).expect("remove");

    std::fs::create_dir(&dir).expect("the volume's directory");
    let first = create(
        &creating(&dir, &run_dir, 1 << 20, None),
        [1; 16],
        Some(BOOT),
    );
    assert_eq!(first.exit, Exit::Done);
    let before = open(&dir).expect("open").identity();
    let again = create(
        &creating(&dir, &run_dir, 2 << 20, None),
        [2; 16],
        Some(BOOT),
    );
    assert_eq!((again.exit, again.out.as_str()), (Exit::Error, ""));
    assert!(
        again.err.contains("holds a volume already"),
        "{}",
        again.err
    );
    let store = open(&dir).expect("open");
    assert_eq!(store.identity(), before);
    assert_eq!(store.geometry().size_bytes(), 1 << 20);
}

/// The test build's base: every block of the new volume is the
/// pattern's.
#[test]
fn create_with_a_base_pattern_makes_a_volume_that_holds_the_pattern() {
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    std::fs::create_dir(&dir).expect("the volume's directory");
    let output = create(
        &creating(&dir, &run_dir, 1 << 20, Some(47806)),
        [3; 16],
        None,
    );
    assert_eq!(output.exit, Exit::Done);
    let home = std::fs::read(dir.join(skyzfs_local::store::HOME_NAME)).expect("the home image");
    assert_eq!(home.len(), 1 << 20);
    let mut want = vec![0u8; 4096];
    for (block, got) in home.chunks(4096).enumerate() {
        Base::Pattern(47806).fill_block(block as u64, &mut want);
        assert_eq!(got, &want[..], "block {block}");
    }
}

/// A failure note of this boot under the run directory: `create` makes
/// the volume, warns on standard error, and leaves the note. Without
/// the boot id it cannot tell and says nothing.
#[test]
fn create_warns_of_a_failure_note_of_this_boot_and_leaves_it() {
    let setup = Setup::new();
    let (run_dir, old) = (setup.volume.run_dir.clone(), setup.volume.dir.clone());
    setup
        .records()
        .write_failure(&Failure {
            held: Held::No,
            reason: Reason::LogFailed,
            identity: [0; 16],
        })
        .expect("the failure note");
    let note = std::fs::read(setup.records().failure_path()).expect("the note");

    // The volume is made again in the same directory.
    for entry in std::fs::read_dir(&old).expect("list") {
        std::fs::remove_file(entry.expect("entry").path()).expect("remove");
    }
    let output = create(
        &creating(&old, &run_dir, 1 << 20, None),
        [4; 16],
        Some(BOOT),
    );
    assert_eq!(output.exit, Exit::Done);
    assert!(output.out.starts_with("created "), "{}", output.out);
    assert!(
        output.err.starts_with("skyzfsd: warning: "),
        "{}",
        output.err
    );
    assert!(
        output.err.contains("--acknowledge-failure"),
        "{}",
        output.err
    );
    assert_eq!(
        std::fs::read(setup.records().failure_path()).expect("the note"),
        note
    );

    for (boot, entry) in [(None, 5u8), (Some([8; 16]), 6)] {
        for entry in std::fs::read_dir(&old).expect("list") {
            std::fs::remove_file(entry.expect("entry").path()).expect("remove");
        }
        let output = create(&creating(&old, &run_dir, 1 << 20, None), [entry; 16], boot);
        assert_eq!((output.exit, output.err.as_str()), (Exit::Done, ""));
    }
}

/// A create that fails after it made the directory removes it again if
/// it is empty, and leaves one it did not make, or one that is not
/// empty: one that holds a file a create does not leave is left whole,
/// a create's own leftovers included (#221's review at 48d06c9, D1).
#[test]
fn a_failed_create_leaves_no_directory_it_made() {
    let keep = tempfile::tempdir().expect("a directory");
    let fail = |_dir: FsDir| -> Result<(), Output> { Err(Output::error("no")) };

    let made = keep.path().join("made");
    assert!(in_directory(&made, fail).is_err());
    assert!(!made.exists(), "the directory it made is gone");

    let there = keep.path().join("there");
    std::fs::create_dir(&there).expect("dir");
    assert!(in_directory(&there, fail).is_err());
    assert!(there.is_dir(), "a directory it did not make stays");

    let left = keep.path().join("left");
    let leftover = skyzfs_local::store::CREATE_LEFTOVERS[1];
    let put = |dir: FsDir| -> Result<(), Output> {
        std::fs::write(dir.path().join("x"), b"x").expect("write");
        std::fs::write(dir.path().join(leftover), b"").expect("write");
        Err(Output::error("no"))
    };
    assert!(in_directory(&left, put).is_err());
    assert!(
        left.join("x").exists() && left.join(leftover).exists(),
        "a directory with something in it stays, whole"
    );
    // Nor is its lock taken (`try_lock` makes the file): another run may
    // be about to take it (#227's review, S-a).
    assert!(
        !left.join(skyzfs_local::fs::LOCK_NAME).exists(),
        "the lock of a directory with something else in it is not taken"
    );

    let fine = keep.path().join("fine");
    assert_eq!(in_directory(&fine, |_| Ok::<_, Output>(7)).ok(), Some(7));
    assert!(fine.is_dir());
}

/// A real create that fails after it has made the directory, the lock
/// file and the home image's first file (a size the file system cannot
/// hold) leaves nothing: not the files, not the directory. In a
/// directory that was there before, the directory stays, and the next
/// create works in it.
#[test]
fn a_create_that_fails_half_way_removes_what_it_made() {
    let keep = tempfile::tempdir().expect("a directory");
    let run_dir = keep.path().join("run");
    // Beyond what ext4, XFS and btrfs hold in one file. A file system
    // that takes it (a sparse file on tmpfs) cannot show the failure.
    let too_large = 1u64 << 62;

    let made = keep.path().join("made");
    let output = create(
        &creating(&made, &run_dir, too_large, None),
        [1; 16],
        Some(BOOT),
    );
    if output.exit == Exit::Done {
        eprintln!(
            "{} holds a file of {too_large} bytes: not exercised",
            keep.path().display()
        );
        return;
    }
    assert_eq!((output.exit, output.out.as_str()), (Exit::Error, ""));
    assert!(output.err.contains("creating a volume"), "{}", output.err);
    assert!(!made.exists(), "the directory it made is gone");

    let there = keep.path().join("there");
    std::fs::create_dir(&there).expect("dir");
    let output = create(
        &creating(&there, &run_dir, too_large, None),
        [1; 16],
        Some(BOOT),
    );
    assert_eq!(output.exit, Exit::Error);
    assert!(there.is_dir(), "a directory it did not make stays");
    let output = create(
        &creating(&there, &run_dir, 1 << 20, None),
        [1; 16],
        Some(BOOT),
    );
    assert_eq!(output.exit, Exit::Done, "{}", output.err);
}

/// `create` in a directory that holds files of somebody else, also
/// ones whose names begin like the store's own: refused with status 1,
/// the file named, and the directory exactly as it was, with no lock
/// file added. Once they are gone the same command makes the volume.
#[test]
fn create_refuses_a_directory_with_files_that_are_not_its_own_and_touches_nothing() {
    let keep = tempfile::tempdir().expect("a directory");
    let run_dir = keep.path().join("run");
    let listing = |dir: &Path| {
        let mut names: Vec<(String, Vec<u8>)> = std::fs::read_dir(dir)
            .expect("list")
            .map(|entry| {
                let entry = entry.expect("entry");
                let name = entry.file_name().into_string().expect("a name");
                (name, std::fs::read(entry.path()).expect("read"))
            })
            .collect();
        names.sort();
        names
    };
    for strangers in [
        &["home.tar", "log.txt"][..],
        &["home.pre"],
        &["log.000001"],
        &["log.failed"],
        &["notes"],
        &["home.img.bak", "home.new", "log.000000"],
        &["volume.failed"],
    ] {
        let dir = keep.path().join("volume");
        std::fs::create_dir(&dir).expect("the directory");
        for name in strangers {
            std::fs::write(dir.join(name), name.as_bytes()).expect("write");
        }
        let before = listing(&dir);
        let output = create(
            &creating(&dir, &run_dir, 1 << 20, None),
            [1; 16],
            Some(BOOT),
        );
        assert_eq!(
            (output.exit, output.out.as_str()),
            (Exit::Error, ""),
            "{strangers:?}"
        );
        assert!(
            output.err.contains("Nothing was done"),
            "{strangers:?}: {}",
            output.err
        );
        assert!(
            strangers
                .iter()
                .any(|name| output.err.contains(&format!("`{name}`"))),
            "{strangers:?}: {}",
            output.err
        );
        assert_eq!(listing(&dir), before, "{strangers:?}");
        std::fs::remove_dir_all(&dir).expect("remove");
    }

    // What an interrupted create leaves, under its exact names, is
    // create's own: removed and made again.
    let dir = keep.path().join("volume");
    std::fs::create_dir(&dir).expect("the directory");
    for name in skyzfs_local::store::CREATE_LEFTOVERS {
        std::fs::write(dir.join(name), b"left").expect("write");
    }
    let output = create(
        &creating(&dir, &run_dir, 1 << 20, None),
        [1; 16],
        Some(BOOT),
    );
    assert_eq!(output.exit, Exit::Done, "{}", output.err);
    assert!(open(&dir).is_ok());

    // A volume of the log store (before M1.3t) is not replaced: refused,
    // said as such, and left as it was.
    let old = keep.path().join("old");
    std::fs::create_dir(&old).expect("the directory");
    std::fs::write(old.join("log.super"), b"a superblock").expect("write");
    let before = listing(&old);
    let output = create(
        &creating(&old, &run_dir, 1 << 20, None),
        [1; 16],
        Some(BOOT),
    );
    assert_eq!(output.exit, Exit::Error);
    assert!(
        output.err.contains("log store") && output.err.contains("Nothing was done"),
        "{}",
        output.err
    );
    assert_eq!(listing(&old), before);
}

/// `status` and `detach` open the driver only when they have something
/// to ask it. A volume with no record, or with a record of an earlier
/// boot, is detached whatever the driver is: after a reboot and before
/// the driver is loaded both answer, with status 0, and the driver was
/// not opened. With a record of this boot the driver is asked, and its
/// absence is the error it is.
#[test]
fn status_and_detach_do_not_open_the_driver_when_nothing_is_attached_in_this_boot() {
    use std::cell::Cell;
    let now = Now {
        boot: BOOT,
        uptime_ms: 10_250,
    };
    let earlier_boot = [0xEE; 16];
    for record_of_earlier_boot in [false, true] {
        let setup = Setup::new();
        if record_of_earlier_boot {
            let mut records = setup.records();
            records.create_run_dirs().expect("the run directories");
            records
                .write_attachment(&Attachment {
                    number: 4,
                    nonce: NONCE,
                    boot: earlier_boot,
                    shape: SHAPE,
                })
                .expect("the record");
        }
        let opened = Cell::new(0);
        let mut absent = Lazy::new(|| -> io::Result<Box<dyn Control>> {
            opened.set(opened.get() + 1);
            Err(io::Error::other("no ublk driver"))
        });
        let output = status(&setup.volume, &mut absent, &now);
        assert_eq!(output.exit, Exit::Done, "{}", output.err);
        assert_eq!(value(&output.out, "state"), Some("detached"));
        let output = detach(&setup.volume, false, &mut absent, BOOT);
        assert_eq!(output.exit, Exit::Done, "{}", output.err);
        assert!(
            output.out.starts_with("nothing to detach"),
            "{}",
            output.out
        );
        assert_eq!(opened.get(), 0, "the driver was opened");
    }

    let setup = Setup::new().attached(DeviceState::Waiting);
    let opened = Cell::new(0);
    let mut absent = Lazy::new(|| -> io::Result<Box<dyn Control>> {
        opened.set(opened.get() + 1);
        Err(io::Error::other("no ublk driver"))
    });
    let output = status(&setup.volume, &mut absent, &now);
    assert_eq!(output.exit, Exit::Error);
    assert!(output.err.contains("no ublk driver"), "{}", output.err);
    assert_eq!(opened.get(), 1);

    // And through it a driver that is there answers as itself.
    let mut setup = Setup::new().attached(DeviceState::Waiting);
    let devices = std::mem::take(&mut setup.kernel.devices);
    let mut there = Lazy::new(move || -> io::Result<Box<dyn Control>> {
        Ok(Box::new(Kernel {
            devices: devices.clone(),
            ..Kernel::default()
        }))
    });
    let output = status(&setup.volume, &mut there, &now);
    assert_eq!(output.exit, Exit::Done, "{}", output.err);
    assert_eq!(value(&output.out, "state"), Some("waiting for a server"));
}

/// A status file left in the run directory by a volume that was in the
/// same directory before (made again since) is not this volume's: its
/// counters are not shown, and nothing is wrong. The file of this
/// volume is shown.
#[test]
fn status_does_not_show_the_status_file_of_another_volume_in_the_same_directory() {
    let mut setup = Setup::new().attached(DeviceState::Waiting);
    let own = setup.sample();
    assert_ne!(own.identity, sample().identity);
    // The volume's identity is what an open volume says it is.
    let store = open(&setup.volume.dir).expect("open");
    assert_eq!(store.identity(), own.identity);
    drop(store);

    status::write(&setup.status_path(), &sample()).expect("the status file");
    let output = setup.status();
    assert_eq!((output.exit, output.err.as_str()), (Exit::Done, ""));
    assert_eq!(value(&output.out, "state"), Some("waiting for a server"));
    assert_eq!(value(&output.out, "reads"), None, "{}", output.out);
    assert_eq!(value(&output.out, "writes"), None);

    status::write(&setup.status_path(), &own).expect("the status file");
    let output = setup.status();
    assert_eq!(value(&output.out, "reads"), Some("5"));
}

/// `create` takes the write unit from the block size of the
/// directory's file system and refuses, in plain words, a size the
/// format does not carry and one that cannot be read.
#[test]
fn create_chooses_the_write_unit_by_the_file_systems_block_or_refuses() {
    let system = system_write_unit();
    assert_eq!(write_unit_on(Ok(4096)), Ok(system));
    assert_eq!(write_unit_on(Ok(65536)), Ok(65536));
    let large = write_unit_on(Ok(1 << 20)).expect_err("blocks of 1 MiB");
    assert!(
        large.contains("blocks of 1048576 bytes") && large.contains("at most 65536"),
        "{large}"
    );
    let odd = write_unit_on(Ok(12288)).expect_err("blocks of 12288");
    assert!(odd.contains("blocks of 12288 bytes"), "{odd}");
    let unread = write_unit_on(Err(io::ErrorKind::Unsupported.into())).expect_err("unreadable");
    assert!(unread.contains("could not be read"), "{unread}");
    // A unit that is not the page size is said; the usual one is not.
    assert_eq!(write_unit_note(4096, 4096), None);
    let note = write_unit_note(16384, 4096).expect("a note");
    assert!(
        note.contains("write unit is 16384 bytes") && note.contains("pages are 4096 bytes"),
        "{note}"
    );
}

mod channel {
    use std::cell::RefCell;

    use crate::cli::Ask;
    use crate::control::{Code, Publish, Reply, Request};
    use skyzfs_upload::publish::MANIFEST_MAX;

    use super::*;

    fn volume(dirs: &tempfile::TempDir) -> Volume {
        let dir = dirs.path().join("vol");
        std::fs::create_dir_all(&dir).expect("the volume's directory");
        Volume {
            dir,
            run_dir: dirs.path().join("run"),
        }
    }

    fn publish(volume: &Volume, manifest: Option<PathBuf>) -> Ask {
        Ask {
            volume: volume.clone(),
            request: Request::Publish(Publish {
                name: "t".into(),
                attachment: [1; 16],
                state: [2; 16],
                after: 3,
                group: 4,
                manifest: 0,
                expiry: None,
            }),
            manifest,
            out: None,
        }
    }

    /// Mutant: another socket than the volume's, the manifest not sent or
    /// its length not the file's, or a refusal that exits 0.
    #[test]
    fn ask_sends_the_request_to_the_volumes_socket_and_prints_the_answer() {
        let dirs = tempfile::tempdir().expect("a directory");
        let volume = volume(&dirs);
        let manifest = dirs.path().join("manifest");
        std::fs::write(&manifest, b"zfs").expect("the manifest");
        let asked = RefCell::new(None);
        let output = ask(&publish(&volume, Some(manifest)), |path, request, bytes| {
            *asked.borrow_mut() = Some((path.to_owned(), request.clone(), bytes.to_vec()));
            Ok(Reply::Accepted)
        });
        assert_eq!(output.exit, Exit::Done);
        assert_eq!(output.out, "accepted\n");
        let (path, request, bytes) = asked.into_inner().expect("asked");
        let run = records::volume_run_dir(&volume.run_dir, &volume.dir).expect("the run dir");
        assert_eq!(path, run.join(crate::control::SOCKET));
        let Request::Publish(sent) = request else {
            panic!("{request:?}");
        };
        assert_eq!(sent.manifest, 3);
        assert_eq!(bytes, b"zfs");

        let output = ask(&publish(&volume, None), |_, request, bytes| {
            assert!(matches!(request, Request::Publish(p) if p.manifest == 0));
            assert!(bytes.is_empty());
            Ok(Reply::Refused(
                Code::Taken,
                "snap/T exists and does not record this request".into(),
            ))
        });
        assert_eq!(output.exit, Exit::Error);
        assert_eq!(
            output.out,
            "refused taken snap/T exists and does not record this request\n"
        );

        let output = ask(&publish(&volume, None), |_, _, _| {
            Err(io::Error::from(io::ErrorKind::ConnectionRefused))
        });
        assert_eq!(output.exit, Exit::Error);
        assert!(
            output.err.contains("no answer from the daemon's channel"),
            "{}",
            output.err
        );
    }

    /// Mutant: a manifest over the limit sent (the daemon would refuse it
    /// only after the whole of it was written), or one that cannot be
    /// read sent empty.
    #[test]
    fn a_manifest_that_cannot_be_sent_is_not() {
        let dirs = tempfile::tempdir().expect("a directory");
        let volume = volume(&dirs);
        let over = dirs.path().join("over");
        std::fs::write(&over, vec![0u8; MANIFEST_MAX + 1]).expect("the manifest");
        let exactly = dirs.path().join("exactly");
        std::fs::write(&exactly, vec![0u8; MANIFEST_MAX]).expect("the manifest");
        for path in [over, dirs.path().join("missing")] {
            let output = ask(&publish(&volume, Some(path.clone())), |_, _, _| {
                panic!("sent {}", path.display())
            });
            assert_eq!(output.exit, Exit::Error);
            assert!(output.err.contains("the manifest"), "{}", output.err);
        }
        let output = ask(&publish(&volume, Some(exactly)), |_, _, bytes| {
            assert_eq!(bytes.len(), MANIFEST_MAX);
            Ok(Reply::Accepted)
        });
        assert_eq!(output.exit, Exit::Done);
    }

    /// The command and the daemon's channel, through a socket.
    #[cfg(target_os = "linux")]
    #[test]
    fn ask_reaches_a_channel_in_the_volumes_run_directory() {
        let dirs = tempfile::tempdir().expect("a directory");
        let volume = volume(&dirs);
        let run = records::volume_run_dir(&volume.run_dir, &volume.dir).expect("the run dir");
        std::fs::create_dir_all(&run).expect("made");
        let channel = crate::control::Channel::open(
            &run.join(crate::control::SOCKET),
            Box::new(|request: &Request, _: Vec<u8>| match request {
                Request::Progress(name) if name == "t" => Reply::Done([9; 32]),
                _ => Reply::Unknown,
            }),
        )
        .expect("open");
        let progress = Ask {
            volume: volume.clone(),
            request: Request::Progress("t".into()),
            manifest: None,
            out: None,
        };
        let output = ask(&progress, |path, request, bytes| {
            crate::control::ask(path, request, bytes, crate::control::IO_LIMIT)
        });
        assert_eq!(output.exit, Exit::Done, "{}", output.err);
        assert_eq!(output.out, format!("done commit={}\n", "09".repeat(32)));
        assert!(channel.close());
        let output = ask(&progress, |path, request, bytes| {
            crate::control::ask(path, request, bytes, crate::control::IO_LIMIT)
        });
        assert_eq!(output.exit, Exit::Error);
    }

    /// `read` writes the bytes to `--out` and prints the answer's line; a
    /// refusal writes no file.
    ///
    /// Mutants: the line printed with the bytes; the file written on a
    /// refusal.
    #[test]
    fn a_read_writes_its_bytes_to_its_file() {
        use crate::control::{Code, ReadRange};
        let dirs = tempfile::tempdir().expect("a directory");
        let volume = volume(&dirs);
        let out = dirs.path().join("bytes");
        let read = Ask {
            volume,
            request: Request::Read(ReadRange::new(4096, 8192).expect("a range")),
            manifest: None,
            out: Some(out.clone()),
        };
        let bytes: Vec<u8> = (0..8192u32).map(|i| (i % 251) as u8).collect();
        let output = ask(&read, |_, request, _| {
            assert_eq!(request, &read.request);
            Ok(Reply::Data(bytes.clone()))
        });
        assert_eq!(output.exit, Exit::Done, "{}", output.err);
        assert_eq!(output.out, "data len=8192\n");
        assert_eq!(std::fs::read(&out).expect("the file"), bytes);

        std::fs::remove_file(&out).expect("removed");
        let output = ask(&read, |_, _, _| {
            Ok(Reply::Refused(Code::Range, "past the end".into()))
        });
        assert_ne!(output.exit, Exit::Done);
        assert!(!out.exists());
    }

    /// An answer to `read` that is neither its bytes nor a refusal, as
    /// from a daemon that misbehaves, is an error: `read` never ends
    /// well without its file.
    ///
    /// Mutant: such an answer printed and taken as done.
    #[test]
    fn a_read_answered_with_no_bytes_is_an_error() {
        use crate::control::ReadRange;
        let dirs = tempfile::tempdir().expect("a directory");
        let volume = volume(&dirs);
        let out = dirs.path().join("bytes");
        let read = Ask {
            volume,
            request: Request::Read(ReadRange::new(0, 4096).expect("a range")),
            manifest: None,
            out: Some(out.clone()),
        };
        let output = ask(&read, |_, _, _| Ok(Reply::Pending));
        assert_eq!(output.exit, Exit::Error, "{}", output.out);
        assert!(output.err.contains("pending"), "{}", output.err);
        assert!(!out.exists());
    }
}

const CLONE_SIZE: u64 = 8 << 20;
const LABEL: u64 = 256 << 10;

fn cloning(dir: &Path, run_dir: &Path, manifest_out: Option<PathBuf>) -> Cloning {
    let from = "pg-data";
    Cloning {
        dir: dir.into(),
        run_dir: run_dir.into(),
        remote: Remote::new("http://127.0.0.1:9000", "volumes", "pg-clone").expect("a place"),
        source: Source {
            name: from.into(),
            id: crate::remote::volume_id(from),
            snapshot: "t".into(),
            without_manifest: false,
            bound: None,
        },
        manifest_out,
        kill_at: None,
        bound: None,
        // No parameter file: a clone with no bound reads none.
        dirty_data_max: run_dir.join("no-zfs-module-here"),
        key: crate::cli::KeyOptions::default(),
    }
}

/// What a clone in object storage gives: made or found, of `size`
/// bytes, its first commit `[9; 32]`, the snapshot's commit `[3; 32]`,
/// and the four labels, each of its own byte.
fn cloned(placed: Placed, size: u64) -> (Cloned, Labels) {
    let manifest = b"skyzfs-manifest 1\n".to_vec();
    let row = skyzfs_upload::publish::SnapRow {
        cut: skyzfs_local::inplace::CommittedCut {
            state: [1; 16],
            number: 3,
            group: 7,
        },
        commit: [3; 32],
        snap: skynbd_types::SnapId(ulid::Ulid::from(5u128)),
        manifest_len: manifest.len() as u32,
        manifest_hash: *blake3::hash(&manifest).as_bytes(),
    };
    let at = [0, LABEL, size - 2 * LABEL, size - LABEL];
    let labels = at
        .iter()
        .enumerate()
        .map(|(i, at)| (*at, vec![0x51 + i as u8; LABEL as usize]))
        .collect();
    (
        Cloned {
            placed,
            base: [9; 32],
            size,
            commit: [3; 32],
            row,
            manifest,
        },
        labels,
    )
}

/// The sentence that ends a refusal past the clone in object storage
/// that the same command into the directory meets again (#221's review,
/// F3).
const ELSEWHERE: &str =
    "is in object storage, pinned, and the same clone into another directory takes it";

/// A place in object storage that is not to be asked for: a refusal by
/// what the directory holds, or by its file system, comes before it
/// (the lead's ruling for M3.2f), so it leaves no pin and no clone in
/// object storage, as it leaves nothing in the directory.
fn not_placed(_: &Remote, _: &Source, _: Placing) -> Result<(Cloned, Labels), NotCloned> {
    panic!("the clone was placed in object storage after the directory refused it")
}

/// `clone`: the clone in object storage first, then the manifest, then
/// a `cache` volume of the clone's size whose base is the clone's first
/// commit and whose image holds the labels given, then its place in the
/// file `remote`. The line names the place, the snapshot and its commit.
#[test]
fn clone_makes_it_in_object_storage_first_then_a_cache_volume_with_its_labels() {
    use std::os::unix::fs::PermissionsExt;
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let manifest = keep.path().join("manifest");
    let asked = cloning(&dir, &run_dir, Some(manifest.clone()));
    let mut asked_for = None;
    let output = clone_placed(
        &asked,
        *b"0123456789abcdef",
        Some(BOOT),
        |remote, source, placing| {
            assert!(!dir.exists(), "the clone in object storage comes first");
            assert!(!manifest.exists(), "and the manifest after it");
            asked_for = Some((remote.clone(), source.clone(), placing));
            Ok(cloned(Placed::Made, CLONE_SIZE))
        },
    );
    assert_eq!(
        (output.exit, output.err.as_str()),
        (Exit::Done, ""),
        "{output:?}"
    );
    assert_eq!(
        asked_for,
        Some((
            asked.remote.clone(),
            asked.source.clone(),
            Placing::MakeOrFind
        ))
    );
    assert_eq!(crate::remote::read(&dir), Ok(Some(asked.remote.clone())));
    let (given, labels) = cloned(Placed::Made, CLONE_SIZE);
    assert_eq!(
        crate::clone::record::read(&dir),
        Ok(Some(crate::clone::record::Record::of(
            &asked.remote.name,
            &asked.source,
            &given,
            *b"0123456789abcdef"
        )))
    );
    assert_eq!(
        std::fs::read(&manifest).expect("the manifest"),
        given.manifest
    );
    let mode = std::fs::metadata(&manifest)
        .expect("its mode")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    assert!(!keep.path().join("manifest.new").exists());
    let opened = open(&dir).expect("the store opens what clone made");
    assert_eq!(
        opened.cache_base(),
        Some([9; 32]),
        "a cache volume of the clone's first commit"
    );
    let image = std::fs::read(dir.join(skyzfs_local::store::HOME_NAME)).expect("the image");
    assert_eq!(image.len() as u64, CLONE_SIZE);
    for (at, data) in &labels {
        let at = *at as usize;
        assert_eq!(image[at..at + data.len()], data[..], "the label at {at}");
    }
    let remote = &asked.remote;
    assert!(
        output.out.starts_with(&format!(
            "cloned {}: {CLONE_SIZE} bytes, volume 30313233343536373839616263646566, identity ",
            dir.display()
        )),
        "{}",
        output.out
    );
    assert!(
        output.out.ends_with(&format!(
            ", in object storage {remote} (made), a clone of the snapshot t of pg-data at commit \
             {}, the pool's transaction group 7\n",
            "03".repeat(32)
        )),
        "{}",
        output.out
    );

    // Found where a clone was cut off: said so. No manifest asked, none
    // written.
    let again = keep.path().join("again");
    let output = clone_placed(
        &cloning(&again, &run_dir, None),
        *b"0123456789abcdef",
        Some(BOOT),
        |_, _, _| Ok(cloned(Placed::Found, CLONE_SIZE)),
    );
    assert_eq!(output.exit, Exit::Done, "{output:?}");
    assert!(
        output.out.contains("(found as a clone left it)") && !output.out.contains("best effort"),
        "{}",
        output.out
    );

    // A snapshot with no manifest (cloned with --without-manifest): an
    // empty file, and the line says best effort.
    let bare = keep.path().join("bare");
    let empty = keep.path().join("empty-manifest");
    let output = clone_placed(
        &cloning(&bare, &run_dir, Some(empty.clone())),
        *b"0123456789abcdef",
        Some(BOOT),
        |_, _, _| {
            let (mut cloned, labels) = cloned(Placed::Made, CLONE_SIZE);
            cloned.manifest.clear();
            Ok((cloned, labels))
        },
    );
    assert_eq!(output.exit, Exit::Done, "{output:?}");
    assert!(
        output
            .out
            .ends_with(", with no manifest: best effort, and no restore can be made from it\n"),
        "{}",
        output.out
    );
    assert_eq!(std::fs::read(&empty).expect("the manifest"), b"");
    assert_eq!(open(&again).expect("opens").cache_base(), Some([9; 32]));
}

/// `clone --bound` (M3.8, step 1): the command reads the parameter and
/// gives the bound to the place with it, which checks it against the
/// least for the clone's size before anything is pinned or made
/// ([`crate::clone::fit`]). Under the least: exit 2, the design note's
/// words, and nothing made, no directory and no manifest. At exactly
/// the least: made, and the volume file records the bound and the
/// parameter. With no bound the place is given none, no parameter is
/// read, and the volume is unbounded, as before (Q8).
#[test]
fn clone_with_a_bound_under_the_least_makes_nothing_and_exits_2() {
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let manifest = keep.path().join("manifest");
    let file = parameter(keep.path());
    let bounded = |bound: u64| Cloning {
        bound: Some(bound),
        dirty_data_max: file.clone(),
        ..cloning(&dir, &run_dir, Some(manifest.clone()))
    };
    let fitting =
        |_: &Remote, source: &Source, _: Placing| -> Result<(Cloned, Labels), NotCloned> {
            crate::clone::fit(source, CLONE_SIZE).map_err(NotCloned::Bound)?;
            Ok(cloned(Placed::Made, CLONE_SIZE))
        };
    for bound in [LEAST_8_MIB - 1, 0] {
        let given = std::cell::Cell::new(None);
        let output = clone_placed(
            &bounded(bound),
            *b"0123456789abcdef",
            Some(BOOT),
            |remote, source, placing| {
                given.set(source.bound);
                fitting(remote, source, placing)
            },
        );
        assert_eq!(
            given.get(),
            Some(skyzfs_local::volume::Bound {
                bytes: bound,
                dirty_data_max: 1 << 30,
            })
        );
        assert_eq!(output.exit, Exit::Usage, "{output:?}");
        assert_eq!(output.err, under_least("clone", bound));
        assert!(output.out.is_empty());
        assert!(!dir.exists(), "{bound}: a directory was made");
        assert!(!manifest.exists());
    }
    let output = clone_placed(
        &bounded(LEAST_8_MIB),
        *b"0123456789abcdef",
        Some(BOOT),
        fitting,
    );
    assert_eq!(output.exit, Exit::Done, "{output:?}");
    let volume = skyzfs_local::volume::Volume::read(&FsDir::new(&dir).expect("the directory"))
        .expect("its file");
    assert_eq!(
        volume.bound,
        Some(skyzfs_local::volume::Bound {
            bytes: LEAST_8_MIB,
            dirty_data_max: 1 << 30,
        })
    );
    // No bound: none given, none recorded, no parameter read.
    let plain = keep.path().join("plain");
    let asked = cloning(&plain, &run_dir, None);
    assert!(!asked.dirty_data_max.exists());
    let output = clone_placed(&asked, *b"0123456789abcdef", Some(BOOT), |_, source, _| {
        assert_eq!(source.bound, None);
        Ok(cloned(Placed::Made, CLONE_SIZE))
    });
    assert_eq!(output.exit, Exit::Done, "{output:?}");
    let volume = skyzfs_local::volume::Volume::read(&FsDir::new(&plain).expect("the directory"))
        .expect("its file");
    assert_eq!(volume.bound, None);
}

/// With `--bound`, a parameter that cannot be read refuses the clone
/// with exit 1, naming the file it read, before the directory is looked
/// at or anything is asked of object storage (Q6).
#[test]
fn clone_with_a_bound_and_no_parameter_is_refused_with_exit_1_naming_the_file() {
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let manifest = keep.path().join("manifest");
    let absent = keep.path().join("absent");
    let asked = Cloning {
        bound: Some(LEAST_8_MIB),
        dirty_data_max: absent.clone(),
        ..cloning(&dir, &run_dir, Some(manifest.clone()))
    };
    let output = clone_placed(&asked, *b"0123456789abcdef", Some(BOOT), not_placed);
    assert_eq!(output.exit, Exit::Error, "{output:?}");
    assert!(
        output.err.contains(&absent.display().to_string())
            && output.err.contains("zfs_dirty_data_max")
            && output.err.contains("Nothing was made"),
        "{}",
        output.err
    );
    assert!(!dir.exists());
    assert!(!manifest.exists());
}

/// A clone refused in object storage is exit 1, says why, and makes
/// nothing: no directory, no manifest.
#[test]
fn clone_refused_in_object_storage_makes_nothing() {
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let manifest = keep.path().join("manifest");
    let output = clone_placed(
        &cloning(&dir, &run_dir, Some(manifest.clone())),
        *b"0123456789abcdef",
        Some(BOOT),
        |_, _, _| {
            Err(NotCloned::Refused(
                "the snapshot t of pg-data is not published".into(),
            ))
        },
    );
    assert_eq!(output.exit, Exit::Error);
    assert!(
        output.err.contains("not cloned")
            && output.err.contains("is not published")
            && !output.err.contains("the same command takes it again"),
        "{}",
        output.err
    );
    assert!(output.out.is_empty());
    assert!(!dir.exists());
    assert!(!manifest.exists());
}

/// A failure after the clone was placed in object storage (its labels
/// unread, or the limit run out) makes nothing in the directory and says
/// that the clone is kept for the same command (S2 of #210's review).
#[test]
fn clone_that_fails_after_its_place_says_the_clone_is_kept() {
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let manifest = keep.path().join("manifest");
    let output = clone_placed(
        &cloning(&dir, &run_dir, Some(manifest.clone())),
        *b"0123456789abcdef",
        Some(BOOT),
        |_, _, _| {
            Err(NotCloned::Placed(
                "reading the pool's label 0 at 0: the store is gone".into(),
            ))
        },
    );
    assert_eq!(output.exit, Exit::Error);
    assert!(
        output.err.contains("label 0")
            && output.err.contains("Nothing was made in")
            && output
                .err
                .contains("is in object storage, and the same command takes it again"),
        "{}",
        output.err
    );
    assert!(output.out.is_empty());
    assert!(!dir.exists());
    assert!(!manifest.exists());
}

/// Past the clone in object storage, a failure makes nothing in the
/// directory that it can avoid and says that the clone is kept for the
/// same command: a manifest that cannot be written (before the
/// directory), a size that is no whole number of MiB. A directory that
/// holds a volume with no clone's record is refused by name before the
/// clone in object storage (the lead's ruling for M3.2f), so with no pin
/// and no clone there, and no manifest; the volume is left as it was,
/// with no file `remote`.
#[test]
fn clone_refused_here_keeps_the_clone_in_object_storage_and_says_so() {
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let kept = "is in object storage, and the same command takes it again";

    let output = clone_placed(
        &cloning(&dir, &run_dir, Some(keep.path().join("none/manifest"))),
        *b"0123456789abcdef",
        Some(BOOT),
        |_, _, _| Ok(cloned(Placed::Made, CLONE_SIZE)),
    );
    assert_eq!(output.exit, Exit::Error);
    assert!(
        output.err.contains("writing the snapshot's manifest") && output.err.contains(kept),
        "{}",
        output.err
    );
    assert!(!dir.exists());

    let output = clone_placed(
        &cloning(&dir, &run_dir, None),
        *b"0123456789abcdef",
        Some(BOOT),
        |_, _, _| Ok(cloned(Placed::Made, CLONE_SIZE + 4096)),
    );
    assert_eq!(output.exit, Exit::Error);
    assert!(
        output.err.contains("not a whole number of MiB") && output.err.contains(kept),
        "{}",
        output.err
    );
    assert!(!dir.exists());

    let first = create(
        &creating(&dir, &run_dir, 8 << 20, None),
        [1; 16],
        Some(BOOT),
    );
    assert_eq!(first.exit, Exit::Done);
    let manifest = keep.path().join("manifest");
    let output = clone_placed(
        &cloning(&dir, &run_dir, Some(manifest.clone())),
        *b"0123456789abcdef",
        Some(BOOT),
        not_placed,
    );
    assert_eq!(output.exit, Exit::Error, "{output:?}");
    assert!(
        output.err.contains("holds a volume with no clone's record")
            && output.err.contains("Clone into another directory")
            && output.err.contains("would lose that volume's data")
            && output.err.contains("Nothing was done")
            && !output.err.contains(kept),
        "{}",
        output.err
    );
    assert!(!manifest.exists(), "the directory is looked at first");
    assert_eq!(crate::clone::record::read(&dir), Ok(None));
    assert_eq!(crate::remote::read(&dir), Ok(None));
    let volume = skyzfs_local::volume::Volume::read(&FsDir::new(&dir).expect("dir")).expect("read");
    assert_eq!(volume.id, [1; 16]);
}

/// A file `remote` that cannot be written fails the clone, which says
/// that the volume was made and could not be served, and what to do.
#[test]
fn clone_whose_place_cannot_be_written_says_so() {
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let output = clone_with(
        &cloning(&dir, &run_dir, None),
        *b"0123456789abcdef",
        Some(BOOT),
        |_, _, _| Ok(cloned(Placed::Made, CLONE_SIZE)),
        |_, _| Err(io::Error::other("no space")),
        |_| {},
    );
    assert_eq!(output.exit, Exit::Error);
    assert!(
        output.err.contains("could not be served")
            && output.err.contains("no space")
            && output.err.contains("The same command writes it")
            && output.err.contains("the same command takes it again")
            && !output.err.contains("  "),
        "{}",
        output.err
    );
    assert_eq!(crate::remote::read(&dir), Ok(None));
    assert!(
        matches!(crate::clone::record::read(&dir), Ok(Some(_))),
        "the record comes before the place"
    );
}

/// `clone --kill-at` (test hooks): `clone` tells of each step in the
/// directory right after it, in order: the manifest's (where one is
/// asked for), the record's, the volume's; then writes `remote`.
#[test]
fn clone_tells_of_each_step_in_the_directory_in_order() {
    use std::cell::RefCell;
    for manifest_out in [true, false] {
        let keep = tempfile::tempdir().expect("a directory");
        let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
        let manifest = manifest_out.then(|| keep.path().join("manifest"));
        let steps = RefCell::new(Vec::new());
        let output = clone_with(
            &cloning(&dir, &run_dir, manifest.clone()),
            *b"0123456789abcdef",
            Some(BOOT),
            |_, _, _| Ok(cloned(Placed::Made, CLONE_SIZE)),
            |dir, remote| {
                steps.borrow_mut().push("remote".to_owned());
                crate::remote::write(dir, remote)
            },
            |step| {
                // Each is told once its own work is there.
                let there = match step {
                    Step::Manifest => manifest.as_ref().is_some_and(|path| path.exists()),
                    Step::Volume => dir.join(skyzfs_local::volume::VOLUME_NAME).exists(),
                    // The record is there before the volume.
                    Step::Record => {
                        crate::clone::record::read(&dir).is_ok_and(|r| r.is_some())
                            && !dir.join(skyzfs_local::volume::VOLUME_NAME).exists()
                    }
                    _ => false,
                };
                assert!(there, "{step:?}");
                steps.borrow_mut().push(step.name().to_owned());
            },
        );
        assert_eq!(output.exit, Exit::Done, "{}", output.err);
        let mut expected = vec!["record", "volume", "remote"];
        if manifest_out {
            expected.insert(0, "manifest");
        }
        assert_eq!(
            steps.into_inner(),
            expected,
            "manifest asked: {manifest_out}"
        );
    }
}

/// Run `clone` and cut it off right at `at`, as `clone --kill-at` does
/// with a `kill -9` (here a panic, caught, that leaves what the step
/// left).
fn clone_cut_off_at(asked: &Cloning, id: [u8; 16], size: u64, at: Step) {
    let cut = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        clone_with(
            asked,
            id,
            Some(BOOT),
            |_, _, _| Ok(cloned(Placed::Made, size)),
            crate::remote::write,
            |step| {
                if step == at {
                    panic!("cut off at {step:?}");
                }
            },
        )
    }));
    assert!(cut.is_err(), "the clone reached {at:?}");
}

/// The lead's ruling on #210, after the testing session's kill course:
/// a clone cut off at each of its steps in the directory is finished by
/// the same command run again. Cut off at the manifest, the volume is
/// made then under the new run's id; cut off at its record, under the
/// id that record names, which is not written again (#210's review, N8:
/// no record is put over another); cut off at the volume, the volume is found
/// as it was left (the same id), its file `remote` written, and the line
/// says so. Either way the directory ends as a clone that was never cut
/// off: its record, its place, a cache volume of the clone's base.
#[test]
fn a_clone_cut_off_at_each_step_here_is_finished_by_the_same_command() {
    let first = *b"0123456789abcdef";
    let second = *b"fedcba9876543210";
    for at in [Step::Manifest, Step::Record, Step::Volume] {
        let keep = tempfile::tempdir().expect("a directory");
        let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
        let asked = cloning(&dir, &run_dir, Some(keep.path().join("manifest")));
        clone_cut_off_at(&asked, first, CLONE_SIZE, at);
        assert_eq!(crate::remote::read(&dir), Ok(None), "{at:?}");
        let volume_there = dir.join(skyzfs_local::volume::VOLUME_NAME).exists();
        assert_eq!(volume_there, at == Step::Volume, "{at:?}");

        let again = clone_with(
            &asked,
            second,
            Some(BOOT),
            |_, _, _| Ok(cloned(Placed::Found, CLONE_SIZE)),
            crate::remote::write,
            |_| {},
        );
        assert_eq!(again.exit, Exit::Done, "{at:?}: {}", again.err);
        assert_eq!(
            again.out.contains("found as the same command left it"),
            at == Step::Volume,
            "{at:?}: {}",
            again.out
        );
        assert_eq!(crate::remote::read(&dir), Ok(Some(asked.remote.clone())));
        let (given, _) = cloned(Placed::Found, CLONE_SIZE);
        let id = if at == Step::Manifest { second } else { first };
        assert_eq!(
            crate::clone::record::read(&dir),
            Ok(Some(Record::of(
                &asked.remote.name,
                &asked.source,
                &given,
                id
            )))
        );
        assert_eq!(staged(&dir), Vec::<String>::new());
        let volume =
            skyzfs_local::volume::Volume::read(&FsDir::new(&dir).expect("dir")).expect("read");
        assert_eq!(volume.id, id, "{at:?}");
        assert!(again.out.contains(&hex(&id)), "{}", again.out);
        assert_eq!(volume.size, CLONE_SIZE);
        assert_eq!(open(&dir).expect("opens").cache_base(), Some([9; 32]));
    }
}

/// A clone run again over one that was finished is done, with nothing
/// written: its place is there, so it takes no lock, and a volume being
/// served (its lock held) does not refuse it. A file `remote` that names
/// another place is refused, and left as it is.
#[test]
fn a_finished_clone_run_again_is_done_and_another_place_is_refused() {
    use std::cell::Cell;
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let asked = cloning(&dir, &run_dir, None);
    let made = clone_placed(&asked, *b"0123456789abcdef", Some(BOOT), |_, _, _| {
        Ok(cloned(Placed::Made, CLONE_SIZE))
    });
    assert_eq!(made.exit, Exit::Done, "{}", made.err);

    let served = FsDir::new(&dir).expect("dir");
    let lock = inplace::lock(&served).expect("the volume's lock");
    let wrote = Cell::new(false);
    let again = clone_with(
        &asked,
        *b"fedcba9876543210",
        Some(BOOT),
        |_, _, placing| {
            assert_eq!(placing, Placing::FindOnly, "its record is here");
            Ok(cloned(Placed::Found, CLONE_SIZE))
        },
        |_, _| {
            wrote.set(true);
            Ok(())
        },
        |_| {},
    );
    assert_eq!(again.exit, Exit::Done, "{}", again.err);
    assert!(!wrote.get(), "nothing is written");
    assert!(
        again.out.contains(&hex(b"0123456789abcdef"))
            && again.out.contains("found as the same command left it"),
        "{}",
        again.out
    );
    drop(lock);

    let elsewhere = Remote::new("http://127.0.0.1:9000", "volumes", "pg-other").expect("a place");
    crate::remote::write(&dir, &elsewhere).expect("written");
    let manifest = keep.path().join("manifest");
    let refused = clone_with(
        &Cloning {
            manifest_out: Some(manifest.clone()),
            ..asked.clone()
        },
        *b"fedcba9876543210",
        Some(BOOT),
        // Refused by what the directory holds, before anything is placed
        // (#221's review, F1).
        not_placed,
        crate::remote::write,
        |_| {},
    );
    assert_eq!(refused.exit, Exit::Error);
    assert!(
        refused.err.contains("names")
            && refused.err.contains("Nothing was done")
            && !refused.err.contains("is in object storage"),
        "{}",
        refused.err
    );
    assert!(!manifest.exists());
    assert_eq!(crate::remote::read(&dir), Ok(Some(elsewhere)));
}

/// Every file in `dir`, by name, with its bytes: what a refusal must
/// leave as it was.
fn files_in(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    std::fs::read_dir(dir)
        .expect("the directory")
        .map(|entry| {
            let entry = entry.expect("an entry");
            let name = entry.file_name().to_string_lossy().into_owned();
            (name, std::fs::read(entry.path()).expect("its bytes"))
        })
        .collect()
}

/// A clone in `dir` made with `bound` (`None`: unbounded), the
/// parameter read from `file`: done, its volume file as asked.
fn clone_made_with(dir: &Path, run_dir: &Path, file: &Path, bound: Option<u64>) -> Cloning {
    let asked = Cloning {
        bound,
        dirty_data_max: file.into(),
        ..cloning(dir, run_dir, None)
    };
    let made = clone_placed(&asked, *b"0123456789abcdef", Some(BOOT), |_, _, _| {
        Ok(cloned(Placed::Made, CLONE_SIZE))
    });
    assert_eq!(made.exit, Exit::Done, "{}", made.err);
    let volume = skyzfs_local::volume::Volume::read(&FsDir::new(dir).expect("the directory"))
        .expect("its file");
    assert_eq!(volume.bound.map(|bound| bound.bytes), bound);
    asked
}

/// The same clone run again with `bound` (`None`: no `--bound`) and
/// the parameter in `file`, into a directory that holds its volume. A
/// refusal must come before the place in object storage, before the
/// manifest and before anything is written.
fn clone_again_with(asked: &Cloning, file: &Path, bound: Option<u64>, manifest: &Path) -> Output {
    clone_with(
        &Cloning {
            bound,
            dirty_data_max: file.into(),
            manifest_out: Some(manifest.into()),
            ..asked.clone()
        },
        *b"fedcba9876543210",
        Some(BOOT),
        |_, _, placing| {
            assert_eq!(placing, Placing::FindOnly, "its record is here");
            Ok(cloned(Placed::Found, CLONE_SIZE))
        },
        |_, _| panic!("the file remote was written again"),
        |_| {},
    )
}

/// The refusal of a clone run again with a bound that is not the one
/// its volume was made with: exit 2, the two bounds, what to do, and
/// nothing done (the lead's ruling on #241). Asserted whole here.
fn other_bound(dir: &Path, recorded: &str, given: &str) -> String {
    let shown = dir.display();
    format!(
        "skyzfsd: {shown} holds this clone's volume, made with {recorded}, and this command \
         gives {given}: a clone's bound is set when its volume is made, and running the command \
         again does not change it. Run it with {recorded} to take the volume as it is, or delete \
         the clone (skyzfsd delete --clone ... --dir {shown}) and clone it again with {given}. \
         Nothing was done\n"
    )
}

/// A bounded clone run again with the bound its volume was made with is
/// done, as any clone run again (M3.8, step 1; the lead's ruling on
/// #241): its volume is found as the same command left it, and its
/// volume file is not changed. The bound is the bytes given: a node
/// whose `zfs_dirty_data_max` changed since keeps the parameter the
/// volume file recorded, and one whose parameter cannot be read now
/// (the module not loaded) needs none: the parameter is read only where
/// a new volume would be made (a new clone, or one cut off before its
/// volume, which still refuse with exit 1 without it). The place is not
/// the real one here: the run again with the parameter raised over the
/// bound's least, through the real place, is the clone module's
/// `a_bounded_clone_run_again_after_dirty_data_max_was_raised_is_done_as_it_was`.
#[test]
fn a_bounded_clone_run_again_with_its_bound_is_done_and_keeps_its_volume_file() {
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let file = parameter(keep.path());
    let asked = clone_made_with(&dir, &run_dir, &file, Some(LEAST_8_MIB));
    let before = files_in(&dir);
    let doubled = keep.path().join("doubled");
    std::fs::write(&doubled, b"2147483648\n").expect("written");
    let absent = keep.path().join("no-zfs-module-here");
    for file in [&file, &doubled, &absent] {
        let manifest = keep.path().join("manifest");
        let again = clone_again_with(&asked, file, Some(LEAST_8_MIB), &manifest);
        assert_eq!(again.exit, Exit::Done, "{}", again.err);
        assert!(
            again.out.contains(&hex(b"0123456789abcdef"))
                && again.out.contains("found as the same command left it"),
            "{}",
            again.out
        );
        assert_eq!(files_in(&dir), before, "the directory was changed");
        std::fs::remove_file(&manifest).expect("the manifest was written out");
    }
}

/// A bounded clone run again with another bound, larger or smaller, is
/// refused with exit 2 before anything is placed (the lead's ruling on
/// #241): the refusal names the bound recorded and the bound given, and
/// says what to do; the volume file and every other file in the
/// directory are as they were, the place in object storage is not asked
/// for (no pin), the manifest is not written out and `remote` is not
/// written again.
#[test]
fn a_bounded_clone_run_again_with_another_bound_is_refused_with_exit_2_and_nothing_done() {
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let file = parameter(keep.path());
    let asked = clone_made_with(&dir, &run_dir, &file, Some(LEAST_8_MIB));
    let before = files_in(&dir);
    let manifest = keep.path().join("manifest");
    for given in [LEAST_8_MIB + (4 << 20), LEAST_8_MIB - 1, 1] {
        let again = clone_with(
            &Cloning {
                bound: Some(given),
                dirty_data_max: file.clone(),
                manifest_out: Some(manifest.clone()),
                ..asked.clone()
            },
            *b"fedcba9876543210",
            Some(BOOT),
            not_placed,
            |_, _| panic!("the file remote was written again"),
            |_| {},
        );
        assert_eq!(again.exit, Exit::Usage, "{again:?}");
        assert_eq!(again.exit.status(), 2);
        assert_eq!(again.out, "");
        assert_eq!(
            again.err,
            other_bound(
                &dir,
                &format!("--bound {LEAST_8_MIB}"),
                &format!("--bound {given}")
            )
        );
        assert_eq!(files_in(&dir), before, "{given}: the directory was changed");
        assert!(!manifest.exists());
    }
}

/// A clone cut off at its record, before its volume, left no bound in
/// the directory: a record holds none. Run again with another bound, it
/// is not refused as one changed: the volume is made with the bound
/// given now (the place checks that one, as for a new clone).
#[test]
fn a_clone_cut_off_before_its_volume_takes_the_bound_given_again() {
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let file = parameter(keep.path());
    let asked = Cloning {
        bound: Some(LEAST_8_MIB),
        dirty_data_max: file.clone(),
        ..cloning(&dir, &run_dir, None)
    };
    clone_cut_off_at(&asked, *b"0123456789abcdef", CLONE_SIZE, Step::Record);
    assert!(!dir.join(skyzfs_local::volume::VOLUME_NAME).exists());
    // Its volume is still to be made, so the parameter is needed: one
    // that cannot be read refuses the run with exit 1, before the place.
    let absent = keep.path().join("no-zfs-module-here");
    let refused = clone_with(
        &Cloning {
            dirty_data_max: absent.clone(),
            ..asked.clone()
        },
        *b"fedcba9876543210",
        Some(BOOT),
        not_placed,
        |_, _| panic!("the file remote was written"),
        |_| {},
    );
    assert_eq!(refused.exit, Exit::Error, "{refused:?}");
    assert!(
        refused.err.contains(&absent.display().to_string()),
        "{}",
        refused.err
    );
    assert!(!dir.join(skyzfs_local::volume::VOLUME_NAME).exists());
    let given = LEAST_8_MIB + (4 << 20);
    let again = clone_with(
        &Cloning {
            bound: Some(given),
            ..asked.clone()
        },
        *b"fedcba9876543210",
        Some(BOOT),
        |_, source, placing| {
            assert_eq!(placing, Placing::FindOnly, "its record is here");
            assert_eq!(source.bound.map(|bound| bound.bytes), Some(given));
            Ok(cloned(Placed::Found, CLONE_SIZE))
        },
        crate::remote::write,
        |_| {},
    );
    assert_eq!(again.exit, Exit::Done, "{}", again.err);
    let volume = skyzfs_local::volume::Volume::read(&FsDir::new(&dir).expect("the directory"))
        .expect("its file");
    assert_eq!(
        volume.bound,
        Some(skyzfs_local::volume::Bound {
            bytes: given,
            dirty_data_max: 1 << 30
        })
    );
}

/// The two neighbours of a bound changed (the lead's ruling on #241): a
/// bounded clone run again with no `--bound`, which would serve a
/// bounded volume to a caller that thinks it unbounded, and an
/// unbounded clone (volume file version 2) run again with a `--bound`,
/// are refused the same way, exit 2 and nothing done.
#[test]
fn a_clone_run_again_with_a_bound_or_none_where_its_volume_has_none_or_one_is_refused() {
    let keep = tempfile::tempdir().expect("a directory");
    let run_dir = keep.path().join("run");
    let file = parameter(keep.path());
    let manifest = keep.path().join("manifest");
    let bounded = keep.path().join("bounded");
    let unbounded = keep.path().join("unbounded");
    let cases = [
        (&bounded, Some(LEAST_8_MIB), None),
        (&unbounded, None, Some(LEAST_8_MIB)),
    ];
    for (dir, made, given) in cases {
        let asked = clone_made_with(dir, &run_dir, &file, made);
        let before = files_in(dir);
        let again = clone_with(
            &Cloning {
                bound: given,
                dirty_data_max: file.clone(),
                manifest_out: Some(manifest.clone()),
                ..asked.clone()
            },
            *b"fedcba9876543210",
            Some(BOOT),
            not_placed,
            |_, _| panic!("the file remote was written again"),
            |_| {},
        );
        let said = |bound: Option<u64>| {
            bound.map_or_else(|| "no --bound".to_string(), |b| format!("--bound {b}"))
        };
        assert_eq!(again.exit, Exit::Usage, "{again:?}");
        assert_eq!(again.out, "");
        assert_eq!(again.err, other_bound(dir, &said(made), &said(given)));
        assert_eq!(files_in(dir), before, "the directory was changed");
        assert!(!manifest.exists());
    }
    // Each run again as it was made is done.
    for (dir, made) in [(&bounded, Some(LEAST_8_MIB)), (&unbounded, None)] {
        let asked = cloning(dir, &run_dir, None);
        let again = clone_again_with(&asked, &file, made, &manifest);
        assert_eq!(again.exit, Exit::Done, "{}", again.err);
        std::fs::remove_file(&manifest).expect("the manifest was written out");
    }
}

/// `create --cache-of-head --bound` has no run again that takes a
/// volume made: a directory that holds one is refused (exit 1, as any
/// create into it), and its volume file, bound and all, is left as it
/// was.
#[test]
fn create_cache_of_head_with_another_bound_into_its_volume_is_refused_and_keeps_its_bound() {
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let file = parameter(keep.path());
    let asked = |bound| Create {
        cache_of_head: true,
        bound,
        dirty_data_max: file.clone(),
        ..placed_at(&dir, &run_dir)
    };
    let made = create_placed(&asked(Some(LEAST_8_MIB)), [1; 16], Some(BOOT), |_, _| {
        Ok(Placed::Head([9; 32]))
    });
    assert_eq!(made.exit, Exit::Done, "{made:?}");
    let before = files_in(&dir);
    for bound in [Some(LEAST_8_MIB), Some(LEAST_8_MIB + (4 << 20)), None] {
        let again = create_placed(&asked(bound), [2; 16], Some(BOOT), |_, _| {
            Ok(Placed::Head([9; 32]))
        });
        assert_eq!(again.exit, Exit::Error, "{again:?}");
        assert!(
            again.err.contains("holds a volume already"),
            "{}",
            again.err
        );
        assert_eq!(
            files_in(&dir),
            before,
            "{bound:?}: the directory was changed"
        );
    }
}

/// What a directory holds that this clone did not leave is refused by
/// name, before the manifest, and left as it was: another clone's record
/// with no volume (it was cut off there), another clone's volume and
/// record, this clone's record beside a volume that is not a cache
/// volume, all before the clone in object storage (the lead's ruling
/// for M3.2f), so with no pin and no clone there; and this clone's
/// record beside a volume of another size than object storage says,
/// which is known only once the clone is placed: that one says the
/// clone is kept in object storage (where the command that wrote the
/// record had placed it).
#[test]
fn what_this_clone_did_not_leave_here_is_refused_and_left() {
    let kept = "is in object storage, and the same command takes it again";
    let (given, _) = cloned(Placed::Made, CLONE_SIZE);
    let other = |dir: &Path, run_dir: &Path| Cloning {
        remote: Remote::new("http://127.0.0.1:9000", "volumes", "pg-other").expect("a place"),
        ..cloning(dir, run_dir, None)
    };

    // Another clone's record, no volume.
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    clone_cut_off_at(&other(&dir, &run_dir), [1; 16], CLONE_SIZE, Step::Record);
    let manifest = keep.path().join("manifest");
    let output = clone_placed(
        &cloning(&dir, &run_dir, Some(manifest.clone())),
        [2; 16],
        Some(BOOT),
        not_placed,
    );
    assert_eq!(output.exit, Exit::Error);
    assert!(
        output
            .err
            .contains("holds the record of the clone pg-other")
            && output.err.contains("and no volume")
            && output
                .err
                .contains(&format!("remove {}", dir.join(CLONE).display()))
            && !output.err.contains(kept),
        "{}",
        output.err
    );
    assert!(!manifest.exists());
    assert!(!dir.join(skyzfs_local::volume::VOLUME_NAME).exists());
    assert_eq!(
        crate::clone::record::read(&dir),
        Ok(Some(Record::of(
            "pg-other",
            &cloning(&dir, &run_dir, None).source,
            &given,
            [1; 16]
        )))
    );

    // Another clone's volume and record.
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let made = clone_placed(&other(&dir, &run_dir), [1; 16], Some(BOOT), |_, _, _| {
        Ok(cloned(Placed::Made, CLONE_SIZE))
    });
    assert_eq!(made.exit, Exit::Done, "{}", made.err);
    let output = clone_placed(
        &cloning(&dir, &run_dir, None),
        [2; 16],
        Some(BOOT),
        not_placed,
    );
    assert_eq!(output.exit, Exit::Error);
    assert!(
        output.err.contains("holds the clone pg-other")
            && output.err.contains("not this clone")
            && !output.err.contains(kept),
        "{}",
        output.err
    );
    let volume = skyzfs_local::volume::Volume::read(&FsDir::new(&dir).expect("dir")).expect("read");
    assert_eq!(volume.id, [1; 16]);

    // This clone's record, beside a volume of another size.
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let asked = cloning(&dir, &run_dir, None);
    clone_cut_off_at(&asked, [1; 16], 2 * CLONE_SIZE, Step::Volume);
    let output = clone_placed(&asked, [2; 16], Some(BOOT), |_, _, _| {
        Ok(cloned(Placed::Found, CLONE_SIZE))
    });
    assert_eq!(output.exit, Exit::Error);
    assert!(
        output.err.contains("not the cache volume of")
            && output.err.contains(&format!("Remove {}", dir.display()))
            && output.err.contains(kept),
        "{}",
        output.err
    );
    assert!(
        output.err.starts_with("skyzfsd: ")
            && output.err.lines().count() == 1
            && output
                .err
                .contains("Nothing was done. The clone volume pg-clone ")
            && output.err.ends_with(&format!(" {kept}\n")),
        "one line, the kept sentence at its end (S9): {:?}",
        output.err
    );
    assert_eq!(crate::remote::read(&dir), Ok(None));
    let volume = skyzfs_local::volume::Volume::read(&FsDir::new(&dir).expect("dir")).expect("read");
    assert_eq!((volume.id, volume.size), ([1; 16], 2 * CLONE_SIZE));

    // This clone's record, beside the volume it names, of the clone's
    // size, but a complete volume, not a cache one (S13 of #210's
    // review: the size alone does not decide).
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    std::fs::create_dir(&dir).expect("made");
    let config = VolumeConfig {
        volume: [1; 16],
        size_mib: CLONE_SIZE >> 20,
        base: Base::Empty,
        write_unit: system_write_unit(),
    };
    inplace::create(&FsDir::new(&dir).expect("the directory"), &config).expect("create");
    let asked = cloning(&dir, &run_dir, None);
    crate::clone::record::write(
        &dir,
        &Record::of(&asked.remote.name, &asked.source, &given, [1; 16]),
    )
    .expect("written");
    let output = clone_placed(&asked, [2; 16], Some(BOOT), not_placed);
    assert_eq!(output.exit, Exit::Error, "{}", output.out);
    assert!(
        output.err.contains("beside a Complete volume of")
            && output.err.contains("not the cache volume a clone makes")
            && !output.err.contains(kept),
        "{}",
        output.err
    );
    assert_eq!(crate::remote::read(&dir), Ok(None));
}

/// A record of this clone's name, source and snapshot that is not of the
/// clone object storage holds (here another commit of the snapshot: it
/// was published again under its name since the record was written) is
/// refused once the clone is placed, which is the first that is known
/// of it: with no volume, and beside the volume it names. Nothing is
/// written, the manifest included; the record and the volume are left
/// as they were, and the refusal says the clone is kept in object
/// storage, where the command that wrote the record had placed it.
#[test]
fn a_record_of_this_clone_that_object_storage_does_not_hold_is_refused() {
    let kept = "is in object storage, and the same command takes it again";
    for at in [Step::Record, Step::Volume] {
        let keep = tempfile::tempdir().expect("a directory");
        let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
        let manifest = keep.path().join("manifest");
        let asked = cloning(&dir, &run_dir, Some(manifest.clone()));
        clone_cut_off_at(&asked, [1; 16], CLONE_SIZE, at);
        std::fs::remove_file(&manifest).expect("the first run's manifest");
        let (given, _) = cloned(Placed::Made, CLONE_SIZE);
        let earlier = Record::of(
            &asked.remote.name,
            &asked.source,
            &Cloned {
                commit: [4; 32],
                ..given
            },
            [1; 16],
        );
        std::fs::write(dir.join(CLONE), earlier.encode()).expect("written");
        let placed = std::cell::Cell::new(false);
        let output = clone_placed(&asked, [2; 16], Some(BOOT), |_, _, placing| {
            // This clone's record is here: the place only finds (#221's
            // review, F2).
            assert_eq!(placing, Placing::FindOnly, "{at:?}");
            placed.set(true);
            Ok(cloned(Placed::Found, CLONE_SIZE))
        });
        assert!(placed.get(), "{at:?}: only object storage knows the commit");
        assert_eq!(output.exit, Exit::Error, "{at:?}: {}", output.out);
        assert!(
            output
                .err
                .contains("that is not of the clone object storage holds now")
                && output
                    .err
                    .contains(&format!("it records commit {}", hex(&[4; 32])))
                && output
                    .err
                    .contains(&format!("object storage commit {}", hex(&[3; 32])))
                && output.err.ends_with(&format!(" {ELSEWHERE}\n"))
                && !output.err.contains(kept),
            "{at:?}: {}",
            output.err
        );
        assert!(!manifest.exists(), "{at:?}");
        assert_eq!(
            crate::clone::record::read(&dir),
            Ok(Some(earlier)),
            "{at:?}"
        );
        assert_eq!(crate::remote::read(&dir), Ok(None), "{at:?}");
        assert_eq!(
            dir.join(skyzfs_local::volume::VOLUME_NAME).exists(),
            at == Step::Volume,
            "{at:?}"
        );
    }
}

/// A record that lands over this clone's between its record and its
/// volume, which no clone's command writes since a clone puts its record
/// only where there is none (#210's review, N8), but something else
/// may: the volume is not taken as this clone's, `remote` is not
/// written, and the clone says what happened and what to do, which is
/// not to remove the directory. Nor is the volume taken by the clone the
/// record names, when that one's command is run (#210's review, N6),
/// however alike the two clones' volumes are (here the same size and
/// base): the record names the volume its own command made, and this
/// one is not it.
#[test]
fn a_record_written_over_as_the_volume_is_made_is_refused() {
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let asked = cloning(&dir, &run_dir, None);
    let (given, _) = cloned(Placed::Made, CLONE_SIZE);
    let theirs = Record::of("pg-other", &asked.source, &given, [2; 16]);
    let output = clone_with(
        &asked,
        [1; 16],
        Some(BOOT),
        |_, _, _| Ok(cloned(Placed::Made, CLONE_SIZE)),
        crate::remote::write,
        |step| {
            if step == Step::Record {
                std::fs::write(dir.join(CLONE), theirs.encode()).expect("written");
            }
        },
    );
    assert_eq!(output.exit, Exit::Error);
    assert!(
        output.err.contains("no longer this clone's")
            && output
                .err
                .contains("written over after this clone wrote it")
            && output.err.ends_with(&format!(" {ELSEWHERE}\n"))
            && !output.err.contains("same command takes it again")
            && !output.err.contains("Remove"),
        "{}",
        output.err
    );
    assert_eq!(crate::remote::read(&dir), Ok(None));

    // The other clone's command, run again.
    let other = Cloning {
        remote: Remote::new("http://127.0.0.1:9000", "volumes", "pg-other").expect("a place"),
        ..cloning(&dir, &run_dir, None)
    };
    let again = clone_placed(&other, [3; 16], Some(BOOT), |_, _, _| {
        Ok(cloned(Placed::Found, CLONE_SIZE))
    });
    assert_eq!(again.exit, Exit::Error, "{}", again.out);
    assert!(
        again.err.contains(&format!(
            "the volume beside it is {}, not {}, the one the record names",
            hex(&[1; 16]),
            hex(&[2; 16])
        )) && again.err.contains("so it is not taken as this clone's")
            && again.err.contains("Clone into another directory")
            && again
                .err
                .contains(&format!("removing {} would lose", dir.display()))
            && again.err.contains("Nothing was done"),
        "{}",
        again.err
    );
    assert_eq!(crate::remote::read(&dir), Ok(None));
    assert_eq!(crate::clone::record::read(&dir), Ok(Some(theirs)));
    let volume = skyzfs_local::volume::Volume::read(&FsDir::new(&dir).expect("dir")).expect("read");
    assert_eq!(volume.id, [1; 16]);

    // This clone's own record, but naming another volume on this node
    // (S14 of #210's review): the whole record is compared, not the
    // clone it names.
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let asked = cloning(&dir, &run_dir, None);
    let ours_elsewhere = Record::of(&asked.remote.name, &asked.source, &given, [2; 16]);
    let output = clone_with(
        &asked,
        [1; 16],
        Some(BOOT),
        |_, _, _| Ok(cloned(Placed::Made, CLONE_SIZE)),
        crate::remote::write,
        |step| {
            if step == Step::Record {
                std::fs::write(dir.join(CLONE), ours_elsewhere.encode()).expect("written");
            }
        },
    );
    assert_eq!(output.exit, Exit::Error, "{}", output.out);
    assert!(
        output.err.contains("no longer this clone's"),
        "{}",
        output.err
    );
    assert_eq!(crate::remote::read(&dir), Ok(None));
}

/// Two clones into one directory at the same time (#210's review, N8):
/// the second puts its record there after the first looked and before
/// the first's record. The first's record is not put over the second's;
/// the first is refused, says so and that the clone goes into another
/// directory, and leaves the second's record, volume and place in
/// object storage as they were, and no `clone.new`.
#[test]
fn a_second_clone_into_the_directory_keeps_its_record() {
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let asked = cloning(&dir, &run_dir, Some(keep.path().join("manifest")));
    let other = Cloning {
        remote: Remote::new("http://127.0.0.1:9000", "volumes", "pg-other").expect("a place"),
        ..cloning(&dir, &run_dir, None)
    };
    let theirs = std::cell::RefCell::new(None);
    let output = clone_with(
        &asked,
        [1; 16],
        Some(BOOT),
        |_, _, _| Ok(cloned(Placed::Made, CLONE_SIZE)),
        crate::remote::write,
        |step| {
            if step == Step::Manifest {
                let made = clone_placed(&other, [2; 16], Some(BOOT), |_, _, _| {
                    Ok(cloned(Placed::Made, CLONE_SIZE))
                });
                assert_eq!(made.exit, Exit::Done, "{}", made.err);
                *theirs.borrow_mut() = crate::clone::record::read(&dir).expect("read");
            }
        },
    );
    assert_eq!(output.exit, Exit::Error, "{}", output.out);
    assert!(
        output.err.contains("another clone's record is now in")
            && output.err.contains("Nothing was done in")
            && output
                .err
                .contains("this clone's pin on the snapshot is kept")
            && output.err.ends_with(&format!(" {ELSEWHERE}\n"))
            && !output.err.contains("same command takes it again")
            && !output.err.contains("Remove"),
        "{}",
        output.err
    );
    let theirs = theirs.into_inner().expect("the other clone's record");
    assert_eq!(theirs.volume, "pg-other");
    assert_eq!(theirs.local, [2; 16]);
    assert_eq!(crate::clone::record::read(&dir), Ok(Some(theirs)));
    assert_eq!(crate::remote::read(&dir), Ok(Some(other.remote.clone())));
    let volume = skyzfs_local::volume::Volume::read(&FsDir::new(&dir).expect("dir")).expect("read");
    assert_eq!(volume.id, [2; 16]);
    assert_eq!(staged(&dir), Vec::<String>::new());
}

/// Two runs of the same clone into one directory at the same time
/// (#221's review, F4): the second puts its record after the first
/// looked. The first is refused, says that the same command is running
/// into the directory and that running it again once that run has ended
/// takes the clone, which it does: the record and volume that run left
/// are taken as they are, and no second volume of the clone is made.
#[test]
fn the_same_clone_twice_into_one_directory_is_told_to_run_again() {
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let asked = cloning(&dir, &run_dir, Some(keep.path().join("manifest")));
    let plain = cloning(&dir, &run_dir, None);
    let output = clone_with(
        &asked,
        [1; 16],
        Some(BOOT),
        |_, _, _| Ok(cloned(Placed::Made, CLONE_SIZE)),
        crate::remote::write,
        |step| {
            if step == Step::Manifest {
                let made = clone_placed(&plain, [2; 16], Some(BOOT), |_, _, _| {
                    Ok(cloned(Placed::Found, CLONE_SIZE))
                });
                assert_eq!(made.exit, Exit::Done, "{}", made.err);
            }
        },
    );
    assert_eq!(output.exit, Exit::Error, "{}", output.out);
    assert!(
        output.err.contains("this clone's record is now in")
            && output.err.contains("the same command is running into")
            && output.err.contains("Run it again once that run has ended")
            && output
                .err
                .ends_with(" is in object storage, and the same command takes it again\n")
            && !output.err.contains("another clone")
            && !output.err.contains("another directory"),
        "{}",
        output.err
    );
    let again = clone_placed(&plain, [3; 16], Some(BOOT), |_, _, placing| {
        assert_eq!(placing, Placing::FindOnly);
        Ok(cloned(Placed::Found, CLONE_SIZE))
    });
    assert_eq!(again.exit, Exit::Done, "{}", again.err);
    assert!(
        again.out.contains(&hex(&[2; 16]))
            && again.out.contains("found as the same command left it"),
        "{}",
        again.out
    );
    let volume = skyzfs_local::volume::Volume::read(&FsDir::new(&dir).expect("dir")).expect("read");
    assert_eq!(volume.id, [2; 16]);
    assert_eq!(staged(&dir), Vec::<String>::new());
}

/// Two different clones into one directory whose runs overlap from their
/// looks on (#221's review, F6), many times over: each writes its record
/// under a name of its own, so the directory never ends holding a volume
/// its record does not name. Exactly one is done, the one whose record
/// was put (the other's staging file, there while the store lists the
/// directory, does not make it refuse the winner; #221's review at
/// 48d06c9, D1), and what is in the directory is that one's: its record,
/// the volume the record names and its place; no staging file is left.
/// The second run starts up to about 3 ms after the first, as in the
/// review's probe. Plants: one staging name shared by both runs; the
/// caller's names listed once, before the store lists the directory.
#[test]
fn two_clones_into_one_directory_at_once_leave_a_record_and_its_volume() {
    for round in 0..64u8 {
        let keep = tempfile::tempdir().expect("a directory");
        let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
        let ours = cloning(&dir, &run_dir, None);
        let theirs = Cloning {
            remote: Remote::new("http://127.0.0.1:9000", "volumes", "pg-other").expect("a place"),
            ..cloning(&dir, &run_dir, None)
        };
        let looked = std::sync::Barrier::new(2);
        let run = |asked: &Cloning, id: [u8; 16], after: std::time::Duration| {
            clone_placed(asked, id, Some(BOOT), |_, _, _| {
                // Both have looked before either writes anything.
                looked.wait();
                std::thread::sleep(after);
                Ok(cloned(Placed::Made, CLONE_SIZE))
            })
        };
        let after = std::time::Duration::from_micros(u64::from(round % 16) * 200);
        let (a, b) = std::thread::scope(|scope| {
            let a = scope.spawn(|| run(&ours, [1; 16], std::time::Duration::ZERO));
            let b = scope.spawn(|| run(&theirs, [2; 16], after));
            (
                a.join().expect("the first run"),
                b.join().expect("the second run"),
            )
        });
        let done: Vec<_> = [(&a, &ours, [1u8; 16]), (&b, &theirs, [2u8; 16])]
            .into_iter()
            .filter(|(output, _, _)| output.exit == Exit::Done)
            .collect();
        assert_eq!(done.len(), 1, "{round}: {a:?} {b:?}");
        for output in [&a, &b] {
            if output.exit != Exit::Done {
                assert!(
                    output.err.contains("another clone's record is now in"),
                    "{round}: the loser is told of the race: {output:?}"
                );
            }
        }
        assert_eq!(staged(&dir), Vec::<String>::new(), "{round}");
        let record = crate::clone::record::read(&dir).expect("read");
        let volume = FsDir::new(&dir)
            .ok()
            .and_then(|fs| skyzfs_local::volume::Volume::read(&fs).ok());
        if let Some(volume) = &volume {
            let record = record.as_ref().expect("a volume has its record");
            assert_eq!(record.local, volume.id, "{round}: {a:?} {b:?}");
        }
        if let [(_, asked, id)] = done.as_slice() {
            let record = record.expect("the done one's record");
            assert_eq!(record.volume, asked.remote.name, "{round}");
            assert_eq!(record.local, *id, "{round}");
            assert_eq!(volume.map(|volume| volume.id), Some(*id), "{round}");
            assert_eq!(
                crate::remote::read(&dir),
                Ok(Some(asked.remote.clone())),
                "{round}"
            );
        }
    }
}

/// A file of somebody else's that appears in the directory after this
/// clone's record was put there makes the store refuse the volume, and
/// the refusal does not say that nothing was done: it says the record
/// is there, names the file, and that once it is removed the same
/// command takes the clone (#221's review at 48d06c9, D1). It does.
#[test]
fn a_stranger_after_the_record_is_told_and_the_same_command_takes_the_clone() {
    let kept = "is in object storage, and the same command takes it again";
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let asked = cloning(&dir, &run_dir, None);
    let output = clone_with(
        &asked,
        [1; 16],
        Some(BOOT),
        |_, _, _| Ok(cloned(Placed::Made, CLONE_SIZE)),
        crate::remote::write,
        |step| {
            if step == Step::Record {
                std::fs::write(dir.join("notes"), b"theirs").expect("written");
            }
        },
    );
    assert_eq!(output.exit, Exit::Error, "{}", output.out);
    assert!(
        output
            .err
            .contains("this clone's record is in it, and it now holds `notes` too")
            && output
                .err
                .contains("Remove that, and the same command takes the clone")
            && output.err.contains(kept)
            && !output.err.contains("Nothing was done"),
        "{}",
        output.err
    );
    assert!(crate::clone::record::read(&dir).expect("read").is_some());
    std::fs::remove_file(dir.join("notes")).expect("removed");
    let again = clone_placed(&asked, [2; 16], Some(BOOT), |_, _, placing| {
        assert_eq!(placing, Placing::FindOnly);
        Ok(cloned(Placed::Found, CLONE_SIZE))
    });
    assert_eq!(again.exit, Exit::Done, "{}", again.err);
    let volume = skyzfs_local::volume::Volume::read(&FsDir::new(&dir).expect("dir")).expect("read");
    assert_eq!(volume.id, [1; 16], "the record's id, from the first run");
}

/// The two other refusals after the record (#227's review, S-b): another
/// instance holds the directory's lock, or made a volume beside the
/// record. Each says that the record is there and what takes the clone,
/// and not that nothing was done; once the lock is dropped, the same
/// command takes the clone.
#[test]
fn a_lock_or_a_volume_after_the_record_is_told_and_the_clone_kept() {
    let kept = "is in object storage, and the same command takes it again";
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let asked = cloning(&dir, &run_dir, None);
    let held = std::cell::RefCell::new(None);
    let output = clone_with(
        &asked,
        [1; 16],
        Some(BOOT),
        |_, _, _| Ok(cloned(Placed::Made, CLONE_SIZE)),
        crate::remote::write,
        |step| {
            if step == Step::Record {
                let lock = inplace::lock(&FsDir::new(&dir).expect("dir")).expect("locked");
                *held.borrow_mut() = Some(lock);
            }
        },
    );
    assert_eq!(output.exit, Exit::RefusedHeld, "{}", output.out);
    assert!(
        output
            .err
            .contains("this clone's record is in it, and another instance holds its lock")
            && output
                .err
                .contains("Run it again once that run has ended, and it takes the clone")
            && output.err.contains(kept)
            && !output.err.contains("Nothing was done"),
        "{}",
        output.err
    );
    assert!(crate::clone::record::read(&dir).expect("read").is_some());
    drop(held.borrow_mut().take());
    let again = clone_placed(&asked, [2; 16], Some(BOOT), |_, _, placing| {
        assert_eq!(placing, Placing::FindOnly);
        Ok(cloned(Placed::Found, CLONE_SIZE))
    });
    assert_eq!(again.exit, Exit::Done, "{}", again.err);

    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let output = clone_with(
        &cloning(&dir, &run_dir, None),
        [1; 16],
        Some(BOOT),
        |_, _, _| Ok(cloned(Placed::Made, CLONE_SIZE)),
        crate::remote::write,
        |step| {
            if step == Step::Record {
                std::fs::write(dir.join(VOLUME_NAME), b"theirs").expect("written");
            }
        },
    );
    assert_eq!(output.exit, Exit::Error, "{}", output.out);
    assert!(
        output.err.contains(
            "this clone's record is in it, and another run made a volume beside it at the same \
             time"
        ) && output
            .err
            .contains("Run it again once that run has ended, and it takes the clone")
            && output.err.contains(kept)
            && !output.err.contains("Nothing was done"),
        "{}",
        output.err
    );
    assert!(crate::clone::record::read(&dir).expect("read").is_some());
    assert_eq!(
        std::fs::read(dir.join(VOLUME_NAME)).expect("theirs"),
        b"theirs",
        "the other run's volume is left as it is"
    );
}

/// A directory whose file system no volume is made on (#210's review,
/// N9): the clone is refused before the clone in object storage and its
/// record (the lead's ruling for M3.2f), and leaves nothing anywhere: no
/// pin and no clone in object storage, no directory where there was
/// none, nothing in one that was there; so that the same command, on a
/// file system a volume is made on, is not refused as another clone's.
/// Where the directory is not there yet, its parent's file system is
/// the one asked.
#[test]
fn a_write_unit_refusal_leaves_no_record() {
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let asked = cloning(&dir, &run_dir, None);
    let steps = std::cell::RefCell::new(Vec::new());
    let asked_of = std::cell::RefCell::new(None);
    let output = clone_with_blocks(
        &asked,
        [1; 16],
        Some(BOOT),
        not_placed,
        crate::remote::write,
        |step| steps.borrow_mut().push(step),
        |dir| {
            *asked_of.borrow_mut() = Some(dir.path().to_path_buf());
            Ok(1 << 20)
        },
    );
    assert_eq!(output.exit, Exit::Error, "{}", output.out);
    assert!(
        output.err.contains("blocks of 1048576 bytes") && output.err.contains("Nothing was done"),
        "{}",
        output.err
    );
    assert_eq!(steps.into_inner(), Vec::<Step>::new());
    assert!(!dir.exists(), "no directory is made");
    assert_eq!(asked_of.into_inner().as_deref(), Some(keep.path()));

    // In a directory that was there: left empty.
    std::fs::create_dir(&dir).expect("made");
    let output = clone_with_blocks(
        &asked,
        [1; 16],
        Some(BOOT),
        not_placed,
        crate::remote::write,
        |_| {},
        |dir| {
            assert_eq!(
                dir.path(),
                asked.dir.as_path(),
                "the directory, which is there"
            );
            Err(io::ErrorKind::Unsupported.into())
        },
    );
    assert_eq!(output.exit, Exit::Error, "{}", output.out);
    assert!(
        output.err.contains("block size could not be read"),
        "{}",
        output.err
    );
    assert_eq!(std::fs::read_dir(&dir).expect("read").count(), 0);

    let output = clone_placed(&asked, [1; 16], Some(BOOT), |_, _, _| {
        Ok(cloned(Placed::Made, CLONE_SIZE))
    });
    assert_eq!(output.exit, Exit::Done, "{}", output.err);

    // This clone's record, left by a run cut off before its volume: the
    // write unit is checked before anything is placed all the same
    // (#221's review, M14), and the record is left as it was.
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    let asked = cloning(&dir, &run_dir, None);
    clone_cut_off_at(&asked, [1; 16], CLONE_SIZE, Step::Record);
    let before = crate::clone::record::read(&dir).expect("read");
    assert!(before.is_some());
    let output = clone_with_blocks(
        &asked,
        [2; 16],
        Some(BOOT),
        not_placed,
        crate::remote::write,
        |_| {},
        |_| Ok(1 << 20),
    );
    assert_eq!(output.exit, Exit::Error, "{}", output.out);
    assert!(
        output.err.contains("blocks of 1048576 bytes") && output.err.contains("Nothing was done"),
        "{}",
        output.err
    );
    assert_eq!(crate::clone::record::read(&dir), Ok(before));
    assert!(!dir.join(skyzfs_local::volume::VOLUME_NAME).exists());

    // A directory whose parent is not there: said so, before anything is
    // placed (#221's review, probe D).
    let missing = keep.path().join("missing").join("volume");
    let output = clone_placed(
        &cloning(&missing, &run_dir, None),
        [1; 16],
        Some(BOOT),
        not_placed,
    );
    assert_eq!(output.exit, Exit::Error, "{}", output.out);
    assert!(
        output.err.contains("its parent directory does not exist")
            && output.err.ends_with("Nothing was done\n"),
        "{}",
        output.err
    );
    assert!(!keep.path().join("missing").exists());
}

/// A directory with no volume that holds a file neither a clone nor a
/// create leaves, or a volume of the log store, is refused before the
/// clone in object storage (the lead's ruling for M3.2f), the manifest
/// and the clone's record, and left exactly as it was (#210's review,
/// N5): the refusal, one line, says nothing was done, and nothing was. A
/// directory that holds only a record's staging file that a clone's
/// command killed as it wrote left, of this version or the one before
/// (`clone.new`), is not refused, and the file is left as it is.
#[test]
fn a_directory_of_somebody_else_is_refused_before_the_record() {
    let listing = |dir: &Path| {
        let mut names: Vec<(String, Vec<u8>)> = std::fs::read_dir(dir)
            .expect("listed")
            .map(|entry| {
                let entry = entry.expect("an entry");
                let name = entry.file_name().to_string_lossy().into_owned();
                (name, std::fs::read(entry.path()).expect("read"))
            })
            .collect();
        names.sort();
        names
    };
    for (name, says) in [
        (
            "notes",
            "holds notes, which neither a clone nor a create leaves",
        ),
        (
            skyzfs_local::volume::LEGACY_NAME,
            "a volume created by a daemon with a log store",
        ),
    ] {
        let keep = tempfile::tempdir().expect("a directory");
        let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
        std::fs::create_dir(&dir).expect("made");
        std::fs::write(dir.join(name), b"theirs").expect("written");
        let before = listing(&dir);
        let manifest = keep.path().join("manifest");
        let output = clone_placed(
            &cloning(&dir, &run_dir, Some(manifest.clone())),
            [1; 16],
            Some(BOOT),
            not_placed,
        );
        assert_eq!(output.exit, Exit::Error, "{name}: {}", output.out);
        assert!(
            output.err.starts_with("skyzfsd: ")
                && output.err.contains(says)
                && output.err.lines().count() == 1
                && output.err.ends_with("Nothing was done\n"),
            "{name}: {:?}",
            output.err
        );
        assert_eq!(listing(&dir), before, "{name}");
        assert!(!manifest.exists(), "{name}");
    }

    // This version's staging name, and the one name of the version
    // before (#221's review at 48d06c9), which a run of it killed as it
    // wrote leaves.
    for left in [
        crate::clone::record::staging(&[7; 16]),
        crate::clone::record::LEGACY_STAGING.to_owned(),
    ] {
        let keep = tempfile::tempdir().expect("a directory");
        let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
        std::fs::create_dir(&dir).expect("made");
        std::fs::write(dir.join(&left), b"cut").expect("written");
        let output = clone_placed(
            &cloning(&dir, &run_dir, None),
            [1; 16],
            Some(BOOT),
            |_, _, _| Ok(cloned(Placed::Made, CLONE_SIZE)),
        );
        assert_eq!(output.exit, Exit::Done, "{left}: {}", output.err);
        // Advice, not a refusal (the lead's ruling on D2 of #221's review
        // at 48d06c9): the file is named, and may be removed.
        assert!(
            output
                .err
                .contains(&format!("{left} was left by a clone's command cut off"))
                && output
                    .err
                    .contains("may be removed once no clone's command runs"),
            "{left}: {}",
            output.err
        );
        // Left as it is: it may be another run's, being written.
        assert_eq!(
            std::fs::read(dir.join(&left)).expect("left"),
            b"cut",
            "{left}"
        );
        assert!(
            crate::clone::record::read(&dir).expect("read").is_some(),
            "{left}"
        );
    }

    // Several are counted (#227's review, N3), and a directory of one of
    // these names is not one (the review's r4797406592): no clone's
    // command leaves a directory, and the advice to remove it would be
    // somebody else's directory.
    let keep = tempfile::tempdir().expect("a directory");
    let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
    std::fs::create_dir(&dir).expect("made");
    let (one, two) = (
        crate::clone::record::staging(&[7; 16]),
        crate::clone::record::staging(&[8; 16]),
    );
    std::fs::write(dir.join(&one), b"cut").expect("written");
    std::fs::write(dir.join(&two), b"cut").expect("written");
    std::fs::create_dir(dir.join(crate::clone::record::LEGACY_STAGING)).expect("made");
    let output = clone_placed(
        &cloning(&dir, &run_dir, None),
        [1; 16],
        Some(BOOT),
        |_, _, _| Ok(cloned(Placed::Made, CLONE_SIZE)),
    );
    assert_eq!(output.exit, Exit::Done, "{}", output.err);
    let first = one.clone().min(two.clone());
    assert!(
        output.err.contains(&format!(
            "{first} and 1 more were left by a clone's command cut off"
        )),
        "{}",
        output.err
    );
    assert!(dir.join(crate::clone::record::LEGACY_STAGING).is_dir());
}

/// The staging names of clones' records in the directory `dir`
/// ([`crate::clone::record::is_staging`]), sorted.
fn staged(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("listed")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| crate::clone::record::is_staging(name))
        .collect();
    names.sort();
    names
}

fn deleting(dir: Option<PathBuf>) -> Deleting {
    Deleting {
        remote: Remote::new("http://127.0.0.1:9000", "volumes", "pg-clone").expect("a place"),
        source: "pg-data".into(),
        dir,
        kill_at: None,
        key: crate::cli::KeyOptions::default(),
    }
}

/// `delete --clone` prints what was deleted, or that nothing was left,
/// and exits 0; the delete's refusals are exit 5 for a clone in use and
/// exit 1 otherwise, said on standard error. A `--dir` that is not
/// there is not looked at.
#[test]
fn delete_clone_says_what_it_deleted_and_exits_as_the_delete_answers() {
    let keep = tempfile::tempdir().expect("a directory");
    let gone = keep.path().join("gone");
    let all = Deleted {
        fenced: None,
        head: true,
        row: false,
        base_pin: false,
        clone_base: true,
        superblock: true,
        objects: 12,
        pins: vec!["t".into(), "u".into()],
        stray: Vec::new(),
        ..Deleted::default()
    };
    for (dir, answer, exit, out, err) in [
        (
            None,
            Ok(all),
            Exit::Done,
            "deleted the clone volume pg-clone (",
            "",
        ),
        (
            Some(gone.clone()),
            Ok(Deleted::default()),
            Exit::Done,
            "nothing to delete: no head, row, superblock, clone base or pin of the clone \
             volume pg-clone (",
            "",
        ),
        (
            Some(gone.clone()),
            Err(NotDeleted::InUse("in use".into())),
            Exit::RefusedHeld,
            "",
            "skyzfsd: in use\n",
        ),
        (
            None,
            Err(NotDeleted::Refused("not a clone".into())),
            Exit::Error,
            "",
            "skyzfsd: not a clone\n",
        ),
        (
            None,
            Err(NotDeleted::Failed("no answer".into())),
            Exit::Error,
            "",
            "skyzfsd: no answer\n",
        ),
    ] {
        let mut asked = None;
        let output = delete_clone(&deleting(dir), |remote, source| {
            asked = Some((remote.name.clone(), source.to_owned()));
            answer
        });
        assert_eq!(asked, Some(("pg-clone".into(), "pg-data".into())));
        assert_eq!(output.exit, exit, "{output:?}");
        assert!(output.out.starts_with(out), "{output:?}");
        assert_eq!(output.err, err, "{output:?}");
    }
    let output = delete_clone(&deleting(None), |_, _| {
        Ok(Deleted {
            fenced: Some(3),
            head: true,
            row: true,
            base_pin: true,
            clone_base: true,
            superblock: true,
            objects: 12,
            pins: vec!["t".into(), "u".into()],
            stray: vec!["node-b".into()],
            ..Deleted::default()
        })
    });
    assert!(
        output.out.ends_with(
            ", of pg-data: its lease, taken over at epoch 3, its head, the row of its last \
             upload, its base pin, its superblock, its clone base, 12 more objects and its pins \
             on the snapshots t, u of pg-data; the base pin row of another instance, node-b, is \
             left: stray\n"
        ),
        "{}",
        output.out
    );
    // Only other instances' base pin rows left (B2 of the review of
    // #313): nothing deleted, and the rows said as stray.
    let output = delete_clone(&deleting(None), |_, _| {
        Ok(Deleted {
            stray: vec!["a".into(), "b".into()],
            ..Deleted::default()
        })
    });
    assert_eq!(output.exit, Exit::Done, "{output:?}");
    assert!(
        output.out.starts_with("nothing to delete")
            && output
                .out
                .ends_with("; the base pin rows of other instances, a, b, are left: stray\n"),
        "{}",
        output.out
    );
    assert!(!gone.exists(), "a missing --dir is not made");
}

/// With `--dir`, the volume there is locked for the whole delete: while
/// another instance holds the lock, the delete is refused with exit 5
/// and not asked; a directory with the record of another clone, or that
/// is not a directory, is refused with exit 1; a directory with this
/// clone's record, or with none, is locked while the delete runs.
#[test]
fn delete_clone_locks_the_directory_and_refuses_one_in_use_or_of_another_clone() {
    let keep = tempfile::tempdir().expect("a directory");
    let dir = keep.path().join("volume");
    std::fs::create_dir(&dir).expect("made");

    // No volume lock in it (D4 of #233's review): no daemon has served
    // from it, so it is not locked and no lock file is made in it.
    let output = delete_clone(&deleting(Some(dir.clone())), |_, _| Ok(Deleted::default()));
    assert_eq!(output.exit, Exit::Done, "{output:?}");
    assert!(
        !dir.join(skyzfs_local::fs::LOCK_NAME).exists(),
        "a lock file made in a directory with none"
    );

    // Held: refused, not asked.
    let fs = FsDir::new(&dir).expect("the directory");
    let held = inplace::lock(&fs).expect("locked");
    let output = delete_clone(&deleting(Some(dir.clone())), |_, _| {
        panic!("asked while the volume is held")
    });
    assert_eq!(output.exit, Exit::RefusedHeld, "{output:?}");
    assert!(
        output.err.contains("a daemon serves the volume in it")
            && output.err.ends_with("Nothing was deleted\n"),
        "{}",
        output.err
    );
    drop(held);

    // Free: locked while the delete runs, and let go after.
    let output = delete_clone(&deleting(Some(dir.clone())), |_, _| {
        let fs = FsDir::new(&dir).expect("the directory");
        assert!(
            matches!(inplace::lock(&fs), Err(OpenError::Locked)),
            "the delete holds the lock"
        );
        Ok(Deleted::default())
    });
    assert_eq!(output.exit, Exit::Done, "{output:?}");
    inplace::lock(&FsDir::new(&dir).expect("the directory")).expect("let go");

    // The record of this clone: deleted; of another clone or source:
    // refused, not asked.
    let asked = cloning(&dir, keep.path(), None);
    let (given, _) = cloned(Placed::Made, CLONE_SIZE);
    crate::clone::record::write(
        &dir,
        &Record::of(&asked.remote.name, &asked.source, &given, [1; 16]),
    )
    .expect("written");
    let output = delete_clone(&deleting(Some(dir.clone())), |_, _| Ok(Deleted::default()));
    assert_eq!(output.exit, Exit::Done, "{output:?}");
    for (name, source) in [("other", "pg-data"), ("pg-clone", "elsewhere")] {
        let mut other = deleting(Some(dir.clone()));
        other.remote = Remote::new("http://127.0.0.1:9000", "volumes", name).expect("a place");
        other.source = source.into();
        let output = delete_clone(&other, |_, _| panic!("asked for another clone's directory"));
        assert_eq!(output.exit, Exit::Error, "{output:?}");
        assert!(
            output
                .err
                .contains("it holds the record of the clone pg-clone of pg-data, not of"),
            "{}",
            output.err
        );
    }

    // Not a directory.
    let file = keep.path().join("file");
    std::fs::write(&file, b"x").expect("written");
    let output = delete_clone(&deleting(Some(file)), |_, _| panic!("asked for a file"));
    assert_eq!(output.exit, Exit::Error, "{output:?}");
    assert!(
        output.err.contains("not a directory. Nothing was deleted"),
        "{}",
        output.err
    );
}
