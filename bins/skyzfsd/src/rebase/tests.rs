//! `rebase` against a kernel of the test's own, a fake look at object
//! storage, and a real `cache` volume in a temporary directory: each
//! refusal leaves every file as it was, the discard leaves the volume a
//! cache volume of the approved head, a rebase cut off after any step is
//! ended by the same command run again, and a start in between is
//! refused (exit 13's refusal). Each check has a planted defect that
//! fails its test.

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use skyzfs_blk::{Base, BlockTarget, Buf, Op, Request, RequestId};
use skyzfs_local::fetch::{BaseContent, FakeFetch, Fetched, Wake};
use skyzfs_local::inplace::{BaseChange, CommittedCut, OpenOptions, Opened, VolumeConfig};
use skyzfs_local::sim::SimDisk;
use skyzfs_local::volume::system_write_unit;
use skyzfs_ublk::lifecycle::{
    AddError, Attachment, DeviceInfo, OpenError, Records, Shape, Volume as _,
};
use skyzfs_ublk::volume::StoreVolume;
use skyzfs_upload::row;

use super::*;

const BOOT: [u8; 16] = [7; 16];
/// The base the volume was made from.
const OLD: [u8; 32] = [0xc0; 32];
/// Head, which another writer moved away from the base.
const HEAD: [u8; 32] = [0x4e; 32];
const PENDING: PendingCut = PendingCut {
    cut: CommittedCut {
        state: [0x5a; 16],
        number: 4,
        group: 40,
    },
    token: Some(*b"the pending tokn"),
};
const SHAPE: Shape = Shape {
    size: 8 << 20,
    queues: 1,
    depth: 64,
    flags: 0x18,
};

/// A kernel with the devices of the test.
#[derive(Default)]
struct Kernel {
    devices: BTreeMap<u32, DeviceInfo>,
    /// Whether a delete is done: only for a `skyzfsd detach` before the
    /// rebase, which deletes nothing.
    deletes: bool,
    /// Devices that someone has open: deleted, they stay, dead, under
    /// their number.
    held: Vec<u32>,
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
    fn delete(&mut self, number: u32) -> io::Result<()> {
        if !self.deletes {
            return Err(io::Error::other("rebase deletes nothing"));
        }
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

/// A row that names `cut` and `commit`, with a token.
fn row_of(number: u64, commit: CommitHash) -> Vec<u8> {
    let cut = CommittedCut {
        state: [0x77; 16],
        number,
        group: number * 10,
    };
    row::encode_with(&cut, &commit, Some(b"another's token."))
}

/// The old base's blocks as the volume was made: what its serve's fake
/// fetch gave.
const OLD_BYTE: u8 = 0x80;
/// The approved head's blocks.
const HEAD_BYTE: u8 = 0xee;
/// The tests' batch of a keep: 1 MiB, eight in the volume.
const BATCH: u64 = 1 << 20;

/// A fetch of two bases, by the commit it was told: [`OLD`]'s blocks
/// [`OLD_BYTE`], any other's [`HEAD_BYTE`]. A fetch ends in its begin;
/// once `gone`, every fetch ends `NotFound` (the old base collected).
#[derive(Clone, Default)]
struct Bases(Arc<Mutex<Shared>>);

#[derive(Default)]
struct Shared {
    commit: Option<[u8; 32]>,
    wake: Option<Wake>,
    ended: Vec<Fetched>,
    gone: bool,
    asked: u64,
}

impl Bases {
    fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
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
            shared.asked += count;
            let data = if shared.gone {
                Err(io::ErrorKind::NotFound)
            } else {
                let byte = if shared.commit == Some(OLD) {
                    OLD_BYTE
                } else {
                    HEAD_BYTE
                };
                Ok(Buf::filled(count as usize, byte))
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

/// Object storage as the tests have it: the looks, the chain, the fetch.
struct Storing<'a> {
    looks: &'a mut VecDeque<Looked>,
    chain: Result<Option<Ancestor>, String>,
    bases: Bases,
    /// The key the rebase gave, where it unlocked one.
    keyed: Option<crate::keyed::Sealed>,
}

impl Storage for Storing<'_> {
    fn key(&mut self, sealed: crate::keyed::Sealed) {
        self.keyed = Some(sealed);
    }

    fn look(&mut self, _: &Remote) -> Result<Looked, crate::start::Refused> {
        let looked = if self.looks.len() > 1 {
            self.looks.pop_front()
        } else {
            self.looks.front().cloned()
        };
        looked.ok_or_else(|| "no answer".to_string().into())
    }

    fn chain(
        &mut self,
        _: &Remote,
        _: CommitHash,
        _: CommitHash,
    ) -> Result<Option<Ancestor>, String> {
        self.chain.clone()
    }

    fn fetch(&mut self, _: &Remote) -> Result<Box<dyn Fetch>, String> {
        Ok(Box::new(self.bases.clone()))
    }
}

struct Setup {
    keep: tempfile::TempDir,
    volume: Volume,
    kernel: Kernel,
    /// What object storage answers, the first look first; the last is
    /// answered again.
    looks: VecDeque<Looked>,
    /// The bases a keep fetches from.
    bases: Bases,
    /// `zfs_dirty_data_max` as the run reads it.
    dirty_data_max: Option<u64>,
    /// The lines said on standard error, as they were said.
    said: Vec<String>,
}

impl Setup {
    /// A `cache` volume made from [`OLD`], with three blocks written
    /// (present) and, if `pending`, [`PENDING`] recorded as pending; its
    /// place in object storage, where head is [`HEAD`] with the row of
    /// another cut. Stopped: nothing holds it.
    fn new(pending: bool) -> Self {
        let keep = tempfile::tempdir().expect("a directory");
        let (dir, run_dir) = (keep.path().join("volume"), keep.path().join("run"));
        std::fs::create_dir(&dir).expect("the volume's directory");
        std::fs::create_dir(&run_dir).expect("the run directory");
        let config = VolumeConfig {
            volume: *b"a rebased volume",
            size_mib: 8,
            base: Base::Empty,
            write_unit: system_write_unit(),
        };
        // The volume is made and served on the simulated disk (a start
        // on this machine's file system may be refused for its page
        // cache), then copied into the directory as its files.
        let disk = SimDisk::new(1);
        disk.set_write_unit(u64::from(system_write_unit()));
        disk.set_page_size(4096);
        disk.set_block_size(Some(4096));
        inplace::create_cache(&disk, &config, OLD).expect("a cache volume");
        {
            let lock = inplace::lock(&disk).expect("the lock");
            let mut opened = Opened::open(disk.clone(), lock, OpenOptions::default())
                .map_err(|(e, _)| e)
                .expect("opens");
            let base: BaseContent = Arc::new(|_, into: &mut [u8]| into.fill(OLD_BYTE));
            opened.serve_cache(Box::new(FakeFetch::new(base).0), BOOT);
            let mut store = opened.start(None).expect("starts");
            for (n, block) in [3u64, 300, 301].into_iter().enumerate() {
                let op = Op::Write {
                    offset: block * 4096,
                    data: Buf::filled(1, 0x33),
                };
                run(&mut store, n as u64 + 1, op);
            }
            run(&mut store, 10, Op::Flush);
            if pending {
                store
                    .change_cache_base(BaseChange::Pending(PENDING))
                    .expect("pending");
                store
                    .cache_base_changed(true)
                    .expect("ended")
                    .expect("synced");
            }
        }
        disk.kill();
        for (name, bytes) in disk.image() {
            // The lock file is this file system's own, made by its lock.
            if name != "lock" {
                std::fs::write(dir.join(name), bytes).expect("a file of the volume");
            }
        }
        drop(inplace::lock(&FsDir::new(&dir).expect("the directory")).expect("the lock"));
        let remote = Remote::new("http://store.invalid", "bucket", "a-volume").expect("a place");
        crate::remote::write(&dir, &remote).expect("the place");
        let looked = Looked {
            head: HEAD,
            head_parent: Some([0x51; 32]),
            row: Some(row_of(9, [0x99; 32])),
            lease: Some(Lease {
                holder: "node-a".into(),
                epoch: 3,
                expires_at_ms: 1_700_000_000_000,
            }),
        };
        Self {
            keep,
            volume: Volume { dir, run_dir },
            kernel: Kernel::default(),
            looks: VecDeque::from([looked]),
            bases: Bases::default(),
            dirty_data_max: None,
            said: Vec::new(),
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
        self
    }

    /// Head as object storage answers from now on.
    fn head(&mut self, looked: Looked) {
        self.looks = VecDeque::from([looked]);
    }

    fn looked(&self) -> Looked {
        self.looks.front().cloned().expect("a look")
    }

    fn rebasing(&self, onto: Option<CommitHash>, yes: bool) -> Rebasing {
        Rebasing {
            volume: self.volume.clone(),
            mode: Mode::Discard,
            stated: Stated::Operator,
            onto,
            yes,
            abort: false,
            kill_at: None,
            plants: Vec::new(),
            key: crate::cli::KeyOptions::default(),
        }
    }

    /// `rebase --keep-local`.
    fn keeping(&self, onto: Option<CommitHash>, yes: bool) -> Rebasing {
        Rebasing {
            mode: Mode::Keep,
            ..self.rebasing(onto, yes)
        }
    }

    /// `rebase --keep-local --abort --yes`.
    fn aborting(&self) -> Rebasing {
        Rebasing {
            abort: true,
            ..self.keeping(None, true)
        }
    }

    fn run_with(&mut self, rebasing: &Rebasing, at: Option<Step>, mutants: Mutants) -> Output {
        self.run_to(rebasing, at.map(Point::Step), mutants)
    }

    /// The rebase, broken off after point `at`.
    fn run_to(&mut self, rebasing: &Rebasing, at: Option<Point>, mutants: Mutants) -> Output {
        let mut storage = Storing {
            looks: &mut self.looks,
            chain: Ok(Some(Ancestor {
                commit: [0x51; 32],
                from_head: 1,
                from_base: 2,
            })),
            bases: self.bases.clone(),
            keyed: None,
        };
        let said = &mut self.said;
        let mut say = |line: &str| said.push(line.to_string());
        let mut reached = |point: Point| {
            if Some(point) == at {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        rebase_with(
            rebasing,
            Run {
                control: &mut self.kernel,
                boot: BOOT,
                storage: &mut storage,
                keys: crate::keyed::own_keys(),
                dirty_data_max: self.dirty_data_max,
                batch_bytes: BATCH,
                say: &mut say,
                reached: &mut reached,
            },
            mutants,
        )
    }

    /// `rebase --onto HEAD --yes`, every step run.
    fn approve(&mut self) -> Output {
        let rebasing = self.rebasing(Some(self.looked().head), true);
        self.run_with(&rebasing, None, Mutants::default())
    }

    fn dir(&self) -> FsDir {
        FsDir::new(&self.volume.dir).expect("the directory")
    }

    fn stored(&self) -> Stored {
        rebase::stored(&self.dir()).expect("stored")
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

fn run(store: &mut inplace::InPlace<SimDisk>, id: u64, op: Op) {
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

/// A refusal: its exit and words, and every file as it was.
fn refused(setup: &mut Setup, rebasing: &Rebasing, exit: Exit, says: &str) {
    let before = setup.files();
    let output = setup.run_with(rebasing, None, Mutants::default());
    assert_eq!(output.exit, exit, "{output:?}");
    assert!(output.err.contains(says), "{says}: {output:?}");
    assert!(output.out.is_empty(), "{output:?}");
    let after = setup.files();
    let changed: Vec<_> = after
        .iter()
        .filter(|(path, bytes)| before.get(*path) != Some(bytes))
        .map(|(path, _)| path.clone())
        .chain(
            before
                .keys()
                .filter(|path| !after.contains_key(*path))
                .cloned(),
        )
        .collect();
    assert!(changed.is_empty(), "{says}: changed {changed:?}");
}

/// What a complete discard leaves: base the approved head, no pending
/// cut, no present block, the mark "rebased" with the approved head and
/// row, no record and no copies.
fn assert_discarded(setup: &Setup, approved: Approved) {
    let stored = setup.stored();
    assert_eq!(stored.base, approved.head);
    assert_eq!(stored.pending, None);
    assert_eq!(stored.present_bytes, 0);
    assert_eq!(stored.copies_bytes, 0);
    assert_eq!(stored.mark, Some(RebaseMark::Rebased(approved)));
    assert_eq!(read_record(&setup.dir()), Ok(None));
}

fn approved_of(looked: &Looked) -> Approved {
    let row = Row::of(looked.row.as_deref());
    Approved {
        head: looked.head,
        row: match row {
            Row::Named(named) => Some(ApprovedRow {
                cut: named.cut,
                commit: named.commit,
                token: named.token,
            }),
            _ => None,
        },
    }
}

/// Without `--yes` the command reads and prints, and changes nothing:
/// head, its parent, the stored base and pending cut, the row, the
/// lease, the bytes dropped, and the command that approves; exit 2.
#[test]
fn a_dry_run_prints_what_it_read_and_changes_nothing() {
    let mut setup = Setup::new(true);
    let before = setup.files();
    let output = setup.run_with(&setup.rebasing(None, false), None, Mutants::default());
    assert_eq!(output.exit, Exit::Usage, "{output:?}");
    assert!(setup.files() == before, "a file changed");
    let value = |key: &str| {
        output
            .out
            .lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix(' '))
            .unwrap_or_else(|| panic!("{key}: {}", output.out))
            .to_string()
    };
    assert_eq!(value("head"), "4e".repeat(32));
    assert_eq!(value("head_parent"), "51".repeat(32));
    assert_eq!(value("base"), "c0".repeat(32));
    assert!(value("pending").contains("number=4 group=40"));
    assert!(value("row").contains(&format!("number=9 group=90 commit={}", "99".repeat(32))));
    assert_eq!(
        value("lease"),
        "holder=node-a epoch=3 expires_unix_ms=1700000000000"
    );
    assert_eq!(value("present_bytes"), (3 * 4096).to_string());
    assert_eq!(value("held_copies_bytes"), "0");
    assert!(value("approve").ends_with(&format!(
        "--discard-local --pool-exported --onto {} --yes",
        "4e".repeat(32)
    )));
    assert!(output.err.contains("a dry run: nothing was changed"));
}

/// `--yes --onto HEAD`: the volume becomes a cache volume of head; the
/// line says what was dropped. Run again, head is the base: 12.
#[test]
fn the_discard_leaves_a_cache_volume_of_the_approved_head_and_a_rerun_exits_12() {
    let mut setup = Setup::new(true);
    let output = setup.approve();
    assert_eq!(output.exit, Exit::Done, "{output:?}");
    assert_eq!(
        output.out,
        format!(
            "rebased onto {}: discarded 0 bytes of held cuts' copies and 12288 present bytes\n",
            "4e".repeat(32)
        )
    );
    let approved = approved_of(&setup.looked());
    assert_discarded(&setup, approved);
    // The record says the operator stated the pool exported; the agent's
    // form says the agent did (below, with the record kept).
    let mut looked = setup.looked();
    looked.head_parent = Some(OLD);
    setup.head(looked);
    for yes in [false, true] {
        let rebasing = setup.rebasing(Some(HEAD), yes);
        refused(&mut setup, &rebasing, Exit::NoStop, "nothing to rebase");
    }
}

/// The record says who stated the pool exported: the agent's form, or
/// the operator's bare flag; and it holds the approved head and row,
/// and the base and pending cut it replaced.
#[test]
fn the_record_says_who_stated_the_pool_exported() {
    for stated in [Stated::Agent, Stated::Operator] {
        let mut setup = Setup::new(true);
        let rebasing = Rebasing {
            stated,
            ..setup.rebasing(Some(HEAD), true)
        };
        let output = setup.run_with(&rebasing, Some(Step::Record), Mutants::default());
        assert_eq!(output.exit, Exit::Error, "{output:?}");
        let record = read_record(&setup.dir())
            .expect("readable")
            .expect("the record");
        assert_eq!(record.stated, stated);
        assert_eq!(record.approved, approved_of(&setup.looked()));
        assert_eq!(record.old_base, OLD);
        assert_eq!(record.old_pending, Some(PENDING));
        assert_eq!(record.mode, Mode::Discard);
    }
}

/// Head moved between the dry run and `--yes`: refused with 2, nothing
/// changed. The defect that does not compare discards onto a head
/// nobody saw.
#[test]
fn an_onto_that_is_not_head_is_refused_with_2() {
    let mut setup = Setup::new(false);
    let rebasing = setup.rebasing(Some([0x11; 32]), true);
    refused(&mut setup, &rebasing, Exit::Usage, "it moved since");
    let planted = Mutants(Mutants::ONTO_NOT_COMPARED);
    let output = setup.run_with(&rebasing, None, planted);
    assert_eq!(output.exit, Exit::Done, "the defect: {output:?}");
}

/// Head is the base, or the pending cut's commit onto the base: 12, and
/// nothing changed. The defect that does not judge the descent
/// discards a volume that was not stopped.
#[test]
fn a_head_that_descends_from_the_base_is_refused_with_12() {
    for pending in [false, true] {
        let mut setup = Setup::new(pending);
        let looked = if pending {
            Looked {
                head: HEAD,
                head_parent: Some(OLD),
                row: Some(row::encode_with(
                    &PENDING.cut,
                    &HEAD,
                    PENDING.token.as_ref(),
                )),
                lease: None,
            }
        } else {
            Looked {
                head: OLD,
                ..setup.looked()
            }
        };
        let head = looked.head;
        setup.head(looked);
        for yes in [false, true] {
            let rebasing = setup.rebasing(Some(head), yes);
            refused(&mut setup, &rebasing, Exit::NoStop, "nothing to rebase");
        }
        let planted = Mutants(Mutants::NO_DESCENT_CHECK);
        let output = setup.run_with(&setup.rebasing(Some(head), true), None, planted);
        assert_eq!(output.exit, Exit::Done, "pending {pending}: {output:?}");
    }
}

/// A row that cannot be read: 2, nothing changed, since no rule would
/// upload under it. The defect approves it as no row.
#[test]
fn an_unreadable_row_is_refused_with_2() {
    let mut setup = Setup::new(false);
    let looked = Looked {
        row: Some(vec![0xff; 7]),
        ..setup.looked()
    };
    setup.head(looked);
    for yes in [false, true] {
        let rebasing = setup.rebasing(Some(HEAD), yes);
        refused(
            &mut setup,
            &rebasing,
            Exit::Usage,
            "head's row cannot be read",
        );
    }
    let planted = Mutants(Mutants::UNREADABLE_ROW_TAKEN);
    let output = setup.run_with(&setup.rebasing(Some(HEAD), true), None, planted);
    assert_eq!(output.exit, Exit::Done, "the defect: {output:?}");
}

/// A device under this boot's recorded number, whatever its state (a
/// live server, one waiting for a server, one deleted and still held by
/// a pool that was not exported): 5, nothing changed. The defect that
/// does not look discards under a device.
#[test]
fn a_device_under_the_recorded_number_is_refused_with_5() {
    for (state, says) in [
        (DeviceState::Live, "a server is live on /dev/ublkb4"),
        (DeviceState::Waiting, "/dev/ublkb4 waits for a server"),
        (
            DeviceState::Dead,
            "device 4 is still under this boot's recorded number",
        ),
    ] {
        let mut setup = Setup::new(false).attached(state);
        for yes in [false, true] {
            let rebasing = setup.rebasing(Some(HEAD), yes);
            refused(&mut setup, &rebasing, Exit::RefusedHeld, says);
        }
        let planted = Mutants(Mutants::DEVICE_NOT_CHECKED);
        let output = setup.run_with(&setup.rebasing(Some(HEAD), true), None, planted);
        assert_eq!(output.exit, Exit::Done, "{state:?}: {output:?}");
    }
}

/// `skyzfsd detach` on the device, then nothing more deleted.
fn detach(setup: &mut Setup) -> Output {
    setup.kernel.deletes = true;
    let output = crate::commands::detach(&setup.volume, true, &mut setup.kernel, BOOT);
    setup.kernel.deletes = false;
    output
}

/// Q8: a detach that exits 6 (the device deleted, and held open by a
/// pool that was not exported) says what it said before, and leaves
/// the device under the recorded number, so a rebase then refuses with
/// 5 and changes nothing (the `b_deleted` pin of the kernel run). The
/// defect that does not look discards under the held device; the
/// record dropped at the detach, as before the fix, is caught by
/// `a_detach_that_says_held_keeps_the_record_until_the_device_is_gone`
/// in `skyzfs-ublk`.
#[test]
fn a_rebase_after_a_detach_that_exited_6_is_refused_with_5() {
    let mut setup = Setup::new(false).attached(DeviceState::Waiting);
    setup.kernel.held.push(4);
    let detached = detach(&mut setup);
    assert_eq!(detached.exit, Exit::DeletedHeld);
    assert_eq!(detached.exit.status(), 6);
    assert_eq!(detached.out, "");
    assert_eq!(
        detached.err,
        "skyzfsd: deleted /dev/ublkb4; something still holds it open, and it keeps its number \
         until that lets go (a pool that was not exported stays suspended)\n"
    );
    assert_eq!(
        setup.kernel.devices.get(&4).map(|d| d.state),
        Some(DeviceState::Dead)
    );
    for yes in [false, true] {
        let rebasing = setup.rebasing(Some(HEAD), yes);
        refused(
            &mut setup,
            &rebasing,
            Exit::RefusedHeld,
            "device 4 is still under this boot's recorded number (deleted, and held open by a \
             pool that was not exported?)",
        );
    }
    let planted = Mutants(Mutants::DEVICE_NOT_CHECKED);
    let output = setup.run_with(&setup.rebasing(Some(HEAD), true), None, planted);
    assert_eq!(output.exit, Exit::Done, "the defect: {output:?}");
}

/// A detach that exits 0 leaves no record, and a rebase then is not
/// refused for the device: the device nobody held, and the held one
/// once its holder let go and a detach found it gone.
#[test]
fn a_rebase_after_a_detach_that_exited_0_is_not_refused_for_the_device() {
    // Nobody held it.
    let mut setup = Setup::new(false).attached(DeviceState::Waiting);
    let detached = detach(&mut setup);
    assert_eq!(detached.exit, Exit::Done, "{detached:?}");
    assert_eq!(detached.out, "deleted /dev/ublkb4\n");
    assert_eq!(setup.records().attachment().expect("read"), None);
    assert_eq!(setup.approve().exit, Exit::Done);

    // Held at the first detach (6), then let go: the next detach finds
    // nothing under the number (0) and removes the record.
    let mut setup = Setup::new(false).attached(DeviceState::Waiting);
    setup.kernel.held.push(4);
    assert_eq!(detach(&mut setup).exit, Exit::DeletedHeld);
    setup.kernel.held.clear();
    setup.kernel.devices.remove(&4);
    let detached = detach(&mut setup);
    assert_eq!(detached.exit, Exit::Done, "{detached:?}");
    assert!(
        detached.out.starts_with("nothing to detach"),
        "{detached:?}"
    );
    assert_eq!(setup.records().attachment().expect("read"), None);
    assert_eq!(setup.approve().exit, Exit::Done);
}

/// A daemon holds the volume: 5 after 2 s, nothing changed.
#[test]
fn a_volume_a_daemon_holds_is_refused_with_5() {
    let mut setup = Setup::new(false);
    let fs = setup.dir();
    let lock = inplace::lock(&fs).expect("the lock");
    let daemon = Opened::open(fs, lock, OpenOptions::default())
        .map_err(|(e, _)| e)
        .expect("opens");
    let rebasing = setup.rebasing(Some(HEAD), true);
    refused(
        &mut setup,
        &rebasing,
        Exit::RefusedHeld,
        "a daemon holds this volume",
    );
    drop(daemon);
    assert_eq!(setup.approve().exit, Exit::Done);
}

/// A volume that is not a cache volume: 2.
#[test]
fn a_volume_that_is_not_a_cache_volume_is_refused_with_2() {
    let mut setup = Setup::new(false);
    let plain = setup.keep.path().join("plain");
    std::fs::create_dir(&plain).expect("a directory");
    let config = VolumeConfig {
        volume: *b"a plain volume..",
        size_mib: 8,
        base: Base::Empty,
        write_unit: system_write_unit(),
    };
    inplace::create(&FsDir::new(&plain).expect("the directory"), &config).expect("create");
    let rebasing = Rebasing {
        volume: Volume {
            dir: plain,
            run_dir: setup.volume.run_dir.clone(),
        },
        ..setup.rebasing(Some(HEAD), true)
    };
    refused(&mut setup, &rebasing, Exit::Usage, "not a cache volume");
}

/// A rebase cut off after each step: a start in between is refused as
/// a rebase begun (serve's exit 13), touching nothing; the same command
/// without `--yes`, or with another `--onto`, is refused with 2 and
/// changes nothing; with `--onto` the recorded head it ends the rebase,
/// whatever head object storage now shows, and the volume is as after
/// one that was not cut off. Cut off after the last step, a run again
/// finds head the base: 12. The defect that ends a begun rebase onto
/// another head is caught.
#[test]
fn a_rebase_cut_off_after_any_step_is_ended_by_running_it_again() {
    for step in Step::ALL {
        let mut setup = Setup::new(true);
        let approved = approved_of(&setup.looked());
        let rebasing = setup.rebasing(Some(HEAD), true);
        let output = setup.run_with(&rebasing, Some(step), Mutants::default());
        assert_eq!(output.exit, Exit::Error, "{step:?}: {output:?}");
        assert!(output
            .err
            .contains(&format!("stopped after step {}", step.name())));
        if step == Step::Removed {
            assert_discarded(&setup, approved);
            refused(&mut setup, &rebasing, Exit::NoStop, "nothing to rebase");
            continue;
        }
        // Head moves on meanwhile: the record's head is what is ended.
        setup.head(Looked {
            head: [0x62; 32],
            ..setup.looked()
        });
        let before = setup.files();
        let mut volume = StoreVolume::new(&setup.volume.dir, OpenOptions::default());
        let lock = volume.lock().expect("the lock");
        match volume.open(lock, false) {
            Err((OpenError::RebaseBegun(why), _)) => {
                assert!(why.contains("run skyzfsd rebase again"), "{why}")
            }
            Err((other, _)) => panic!("{step:?}: {other:?}"),
            Ok(_) => panic!("{step:?}: a start mid-rebase serves"),
        }
        assert!(setup.files() == before, "{step:?}: the start wrote");
        for again in [
            setup.rebasing(None, false),
            setup.rebasing(Some(HEAD), false),
            setup.rebasing(Some([0x62; 32]), true),
        ] {
            refused(&mut setup, &again, Exit::Usage, "has begun and not ended");
        }
        let output = setup.approve();
        assert_eq!(output.exit, Exit::Usage, "{step:?}: onto head as it is now");
        let output = setup.run_with(&rebasing, None, Mutants::default());
        assert_eq!(output.exit, Exit::Done, "{step:?}: {output:?}");
        assert_discarded(&setup, approved);
    }
    // The defect: a begun rebase ended onto whatever --onto says.
    let mut setup = Setup::new(true);
    let rebasing = setup.rebasing(Some(HEAD), true);
    setup.run_with(&rebasing, Some(Step::Begun), Mutants::default());
    let other = setup.rebasing(Some([0x62; 32]), true);
    let planted = Mutants(Mutants::RECORD_HEAD_NOT_COMPARED);
    let output = setup.run_with(&other, None, planted);
    assert_eq!(output.exit, Exit::Done, "the defect: {output:?}");
}

/// What a complete keep leaves: base the approved head, no pending cut,
/// every block present, the mark "rebased" with the approved head and
/// row, no record and no copies; the image the volume's content, the
/// old base's where nothing was written; the start token new.
fn assert_kept(setup: &Setup, approved: Approved, token: Option<[u8; 16]>) {
    let stored = setup.stored();
    assert_eq!(stored.base, approved.head);
    assert_eq!(stored.pending, None);
    assert_eq!(stored.present_bytes, stored.volume.size);
    assert_eq!(stored.copies_bytes, 0);
    assert_eq!(stored.mark, Some(RebaseMark::Rebased(approved)));
    assert_eq!(read_record(&setup.dir()), Ok(None));
    assert!(!setup.volume.dir.join("copies.img").exists());
    let token_now = start_token(&setup.dir());
    assert!(token_now.is_some() && token_now != token, "R3's new token");
    let image = std::fs::read(setup.volume.dir.join("home.img")).expect("the image");
    for (block, bytes) in image.chunks(4096).enumerate() {
        let want = if [3, 300, 301].contains(&block) {
            0x33
        } else {
            OLD_BYTE
        };
        assert!(bytes.iter().all(|&b| b == want), "block {block}");
    }
}

/// A `cache` volume with a held cut's copies, as a serve with held cuts
/// leaves one: `copies.img` there.
fn with_copies(setup: Setup) -> Setup {
    std::fs::write(setup.volume.dir.join("copies.img"), vec![0x5c; 8192]).expect("the copies");
    setup
}

/// The keep's dry run (M3.10, K0): the discard's lines, and the
/// absent bytes, the first cut's size, the free space needed and found,
/// the chain to the common ancestor, what history keeps, the liveness
/// warning and that the other writer must stop; exit 2, nothing changed,
/// and the old base read (one block).
#[test]
fn a_keeps_dry_run_prints_its_figures_and_changes_nothing() {
    let mut setup = with_copies(Setup::new(true));
    let before = setup.files();
    let output = setup.run_with(&setup.keeping(None, false), None, Mutants::default());
    assert_eq!(output.exit, Exit::Usage, "{output:?}");
    assert!(setup.files() == before, "a file changed");
    assert_eq!(setup.bases.lock().asked, 1, "the old base read, one block");
    let value = |key: &str| {
        output
            .out
            .lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix(' '))
            .unwrap_or_else(|| panic!("{key}: {}", output.out))
            .to_string()
    };
    let size = 8u64 << 20;
    assert_eq!(value("present_bytes"), (3 * 4096).to_string());
    assert_eq!(value("held_copies_bytes"), "8192");
    assert_eq!(value("absent_bytes"), (size - 3 * 4096).to_string());
    assert_eq!(value("first_cut_upload_bytes"), size.to_string());
    let needed: u64 = value("free_needed_bytes").parse().expect("a number");
    let space = keeping::keep_space(&setup.dir(), &setup.stored().volume, None).expect("space");
    assert_eq!(needed, space.needed);
    assert!(
        needed > size,
        "the whole volume and its copies' bound: {needed}"
    );
    assert!(value("free_found_bytes").parse::<u64>().is_ok());
    assert_eq!(
        value("chain_to_ancestor"),
        format!("ancestor={} from_head=1 from_base=2", "51".repeat(32))
    );
    assert!(value("history").contains("this volume's 2 commits after the fork leave head's"));
    assert!(value("liveness_warning").contains("abandoned at the copies' bound"));
    assert!(value("other_writer").contains("status 10"));
    assert!(value("approve").ends_with(&format!(
        "--keep-local --pool-exported --onto {} --yes",
        "4e".repeat(32)
    )));
    assert!(
        output.err.contains("keeps the volume's content"),
        "{output:?}"
    );
    // The discard's dry run has none of the keep's lines.
    let output = setup.run_with(&setup.rebasing(None, false), None, Mutants::default());
    assert!(!output.out.contains("absent_bytes"), "{output:?}");
}

/// `--keep-local --onto HEAD --yes`: every absent block fetched from the
/// old base, the volume onto head, a line per batch made firm and one
/// at the end; run again, head is the base: 12.
#[test]
fn the_keep_leaves_the_volumes_content_onto_the_approved_head() {
    let mut setup = with_copies(Setup::new(true));
    let token = start_token(&setup.dir());
    let approved = approved_of(&setup.looked());
    let output = setup.run_with(&setup.keeping(Some(HEAD), true), None, Mutants::default());
    assert_eq!(output.exit, Exit::Done, "{output:?}");
    assert!(
        output.out.starts_with(&format!(
            "kept the volume's content onto {}: fetched {} bytes of the old base {}",
            "4e".repeat(32),
            (8 << 20) - 3 * 4096,
            "c0".repeat(32)
        )),
        "{output:?}"
    );
    assert_kept(&setup, approved, token);
    // At least one batch and the last; how many more, the disk's syncs
    // say (fetches go on during each).
    assert!(setup.said.len() >= 2, "{:?}", setup.said);
    for (n, line) in setup.said.iter().enumerate() {
        assert_eq!(line, &format!("keep: batch {} firm", n + 1));
    }
    let mut looked = setup.looked();
    looked.head_parent = Some(OLD);
    setup.head(looked);
    for yes in [false, true] {
        let rebasing = setup.keeping(Some(HEAD), yes);
        refused(&mut setup, &rebasing, Exit::NoStop, "nothing to rebase");
    }
}

/// K0: an old base that cannot be read (collected) is refused with 17
/// and nothing changed, dry run or not. The defect that does not read it
/// begins the keep, which then stops at K2 with 17 and its record kept.
#[test]
fn an_old_base_that_cannot_be_read_is_refused_with_17() {
    let mut setup = Setup::new(false);
    setup.bases.lock().gone = true;
    for yes in [false, true] {
        let rebasing = setup.keeping(Some(HEAD), yes);
        refused(&mut setup, &rebasing, Exit::OldBase, "cannot be read");
    }
    let planted = Mutants(Mutants::OLD_BASE_NOT_CHECKED);
    let output = setup.run_with(&setup.keeping(Some(HEAD), true), None, planted);
    assert_eq!(output.exit, Exit::OldBase, "the defect: {output:?}");
    assert!(read_record(&setup.dir()).expect("readable").is_some());
}

/// K1: a file system with less free space than the keep needs (here a
/// reserve no disk has) is refused with 18 and nothing changed. The
/// defect (the plant `keep-no-refusal`) begins the keep.
#[test]
fn a_keep_short_of_free_space_is_refused_with_18() {
    let mut setup = Setup::new(false);
    setup.dirty_data_max = Some(1 << 56);
    let rebasing = setup.keeping(Some(HEAD), true);
    refused(
        &mut setup,
        &rebasing,
        Exit::NoSpace,
        "free bytes, and the keep needs",
    );
    let planted = Mutants(Mutants::NO_SPACE_CHECK);
    let output = setup.run_with(&rebasing, None, planted);
    assert_eq!(output.exit, Exit::Done, "the defect: {output:?}");
}

/// The plant `keep-no-refusal` is the defect of K1's check, through
/// `rebase` itself (the rig's control); a build without the hooks has
/// no plant.
#[cfg(feature = "test-hooks")]
#[test]
fn the_plant_keep_no_refusal_removes_the_free_space_refusal() {
    let mut setup = Setup::new(false);
    setup.dirty_data_max = Some(1 << 56);
    let rebasing = Rebasing {
        plants: vec![keeping::Plant::NoRefusal],
        ..setup.keeping(Some(HEAD), true)
    };
    let mut storage = Storing {
        looks: &mut setup.looks,
        chain: Ok(None),
        bases: setup.bases.clone(),
        keyed: None,
    };
    let said = &mut setup.said;
    let output = rebase(
        &rebasing,
        Run {
            control: &mut setup.kernel,
            boot: BOOT,
            storage: &mut storage,
            keys: crate::keyed::own_keys(),
            dirty_data_max: setup.dirty_data_max,
            batch_bytes: BATCH,
            say: &mut |line: &str| said.push(line.to_string()),
            reached: &mut |_| ControlFlow::Continue(()),
        },
    );
    assert_eq!(output.exit, Exit::Done, "{output:?}");
    assert_eq!(
        setup.said.first().map(String::as_str),
        Some(
            "skyzfsd: test hook --plant keep-no-refusal: planted, the keep breaks this rule on \
             purpose"
        )
    );
}

/// The plants of the store reach it from the command: with
/// `keep-base-early` the absent blocks are fetched from the approved
/// head, which the image then holds (the rig's mix check).
#[cfg(feature = "test-hooks")]
#[test]
fn the_keeps_plants_reach_the_store() {
    let mut setup = Setup::new(false);
    let rebasing = Rebasing {
        plants: vec![keeping::Plant::BaseEarly],
        ..setup.keeping(Some(HEAD), true)
    };
    let output = setup.run_with(&rebasing, None, Mutants::default());
    assert_eq!(output.exit, Exit::Done, "{output:?}");
    let image = std::fs::read(setup.volume.dir.join("home.img")).expect("the image");
    assert!(image[..4096].iter().all(|&b| b == HEAD_BYTE), "the defect");
}

/// A keep cut off after each of its points: a start in between is
/// refused (13), the command of the other mode, without `--yes` or with
/// another `--onto` is refused with 2 and changes nothing, and the same
/// command ends it as one not cut off. The defect that does not compare
/// the modes ends the keep under a discard's command line.
#[test]
fn a_keep_cut_off_after_any_point_is_ended_by_running_it_again() {
    let points = [
        Point::Step(Step::Record),
        Point::Step(Step::Begun),
        Point::Fetch(1),
        Point::Fetch(20),
        Point::Step(Step::Firm),
        Point::Batch(2),
        Point::Step(Step::Copies),
        Point::Step(Step::Token),
        Point::Step(Step::Rebased),
        Point::Step(Step::Removed),
    ];
    for point in points {
        let mut setup = with_copies(Setup::new(true));
        let token = start_token(&setup.dir());
        let approved = approved_of(&setup.looked());
        let rebasing = setup.keeping(Some(HEAD), true);
        let output = setup.run_to(&rebasing, Some(point), Mutants::default());
        assert_eq!(output.exit, Exit::Error, "{point:?}: {output:?}");
        assert!(output
            .err
            .contains(&format!("stopped after step {}", point.name())));
        if point == Point::Step(Step::Removed) {
            assert_kept(&setup, approved, token);
            continue;
        }
        setup.head(Looked {
            head: [0x62; 32],
            ..setup.looked()
        });
        let before = setup.files();
        let mut volume = StoreVolume::new(&setup.volume.dir, OpenOptions::default());
        let lock = volume.lock().expect("the lock");
        match volume.open(lock, false) {
            Err((OpenError::RebaseBegun(_), _)) => {}
            Err((other, _)) => panic!("{point:?}: {other:?}"),
            Ok(_) => panic!("{point:?}: a start mid-keep serves"),
        }
        assert!(setup.files() == before, "{point:?}: the start wrote");
        for again in [
            setup.keeping(None, false),
            setup.keeping(Some([0x62; 32]), true),
        ] {
            refused(&mut setup, &again, Exit::Usage, "has begun and not ended");
        }
        let discard = setup.rebasing(Some(HEAD), true);
        refused(
            &mut setup,
            &discard,
            Exit::Usage,
            "only --keep-local ends it",
        );
        let output = setup.run_with(&rebasing, None, Mutants::default());
        assert_eq!(output.exit, Exit::Done, "{point:?}: {output:?}");
        assert_kept(&setup, approved, token);
    }
    // The defect: a keep's record ended by a discard.
    let mut setup = Setup::new(true);
    let rebasing = setup.keeping(Some(HEAD), true);
    setup.run_with(&rebasing, Some(Step::Begun), Mutants::default());
    let discard = setup.rebasing(Some(HEAD), true);
    let output = setup.run_with(&discard, None, Mutants(Mutants::MODE_NOT_COMPARED));
    assert_eq!(output.exit, Exit::Done, "the defect: {output:?}");
}

/// A discard's record is ended by a discard only: a keep is refused
/// with 2 and changes nothing; so is an abort.
#[test]
fn a_discards_record_is_not_ended_by_a_keep_nor_aborted() {
    let mut setup = Setup::new(true);
    let rebasing = setup.rebasing(Some(HEAD), true);
    setup.run_with(&rebasing, Some(Step::Begun), Mutants::default());
    let keep = setup.keeping(Some(HEAD), true);
    refused(
        &mut setup,
        &keep,
        Exit::Usage,
        "only --discard-local ends it",
    );
    let abort = setup.aborting();
    refused(&mut setup, &abort, Exit::Usage, "which has no abort");
}

/// `--keep-local --abort --yes` before R3: the volume's base and pending
/// cut as they were, no mark, no record, the copies and the start token
/// untouched; it serves again. At or after R3 (or with no record) it is
/// refused with 2 and nothing changed.
#[test]
fn the_abort_rolls_a_keep_back_before_r3_only() {
    for point in [
        Point::Step(Step::Record),
        Point::Step(Step::Begun),
        Point::Fetch(3),
        Point::Batch(2),
    ] {
        let mut setup = with_copies(Setup::new(true));
        let token = start_token(&setup.dir());
        let rebasing = setup.keeping(Some(HEAD), true);
        setup.run_to(&rebasing, Some(point), Mutants::default());
        // The abort cut off after its header: run again, it ends.
        let output = setup.run_with(&setup.aborting(), Some(Step::Abort), Mutants::default());
        assert!(
            output.err.contains("stopped after step abort"),
            "{output:?}"
        );
        let output = setup.run_with(&setup.aborting(), None, Mutants::default());
        assert_eq!(output.exit, Exit::Done, "{point:?}: {output:?}");
        assert_eq!(
            output.out,
            format!(
                "aborted the keep onto {}: the base is {} again\n",
                "4e".repeat(32),
                "c0".repeat(32)
            )
        );
        let stored = setup.stored();
        assert_eq!(stored.base, OLD);
        assert_eq!(stored.pending, Some(PENDING));
        assert_eq!(stored.mark, None);
        assert_eq!(stored.copies_bytes, 8192);
        assert_eq!(read_record(&setup.dir()), Ok(None));
        assert_eq!(start_token(&setup.dir()), token);
        let mut volume = StoreVolume::new(&setup.volume.dir, OpenOptions::default());
        let lock = volume.lock().expect("the lock");
        assert!(
            volume.open(lock, false).is_ok(),
            "{point:?}: it serves again"
        );
    }
    for point in [Point::Step(Step::Copies), Point::Step(Step::Rebased)] {
        let mut setup = with_copies(Setup::new(true));
        let rebasing = setup.keeping(Some(HEAD), true);
        setup.run_to(&rebasing, Some(point), Mutants::default());
        let abort = setup.aborting();
        refused(&mut setup, &abort, Exit::Usage, "has passed step R3");
    }
    let mut setup = Setup::new(false);
    let abort = setup.aborting();
    refused(&mut setup, &abort, Exit::Usage, "nothing to abort");
}

/// The old base gone while the keep fetches: 17, the record and the
/// mark kept; the abort then rolls it back.
#[test]
fn an_old_base_gone_while_the_keep_fetches_exits_17_and_keeps_the_record() {
    let mut setup = Setup::new(false);
    let rebasing = setup.keeping(Some(HEAD), true);
    setup.run_to(&rebasing, Some(Point::Fetch(2)), Mutants::default());
    setup.bases.lock().gone = true;
    let output = setup.run_with(&rebasing, None, Mutants::default());
    assert_eq!(output.exit, Exit::OldBase, "{output:?}");
    assert!(output.err.contains("the record is kept"), "{output:?}");
    assert!(read_record(&setup.dir()).expect("readable").is_some());
    let output = setup.run_with(&setup.aborting(), None, Mutants::default());
    assert_eq!(output.exit, Exit::Done, "{output:?}");
    assert_eq!(setup.stored().base, OLD);
}

/// The common ancestor of two lines of commits: the first of the base's
/// line that head's holds, with the commits back to it from each.
#[test]
fn the_common_ancestor_is_the_first_of_the_bases_line_heads_holds() {
    let c = |n: u8| [n; 32];
    assert_eq!(
        ancestor_of(&[c(9), c(8), c(2), c(1)], &[c(5), c(4), c(2), c(1)]),
        Some(Ancestor {
            commit: c(2),
            from_head: 2,
            from_base: 2
        })
    );
    assert_eq!(
        ancestor_of(&[c(9), c(5), c(4)], &[c(5), c(4)]),
        Some(Ancestor {
            commit: c(5),
            from_head: 1,
            from_base: 0
        })
    );
    assert_eq!(ancestor_of(&[c(9), c(8)], &[c(5), c(4)]), None);
}

/// D-T18, `rebase` with the key (M4.5f step f7): an encrypted volume
/// given no passphrase is refused with 2 before object storage is read;
/// given one, it is unlocked from `sb.copy` (no `sb/0` read, the process
/// made not dumpable first), and every read of object storage after is
/// given its key and mark (the look the mark judges,
/// `crate::keyed::tests`), and the discard runs.
#[test]
fn rebase_takes_the_key() {
    use crate::keyed::testing::{self, Bucket, Stub};
    let mut setup = Setup::new(false);
    let dir = setup.volume.dir.clone();
    let plain = crate::remote::read(&dir).expect("read").expect("a place");
    let key = testing::key_of(9, plain.id);
    let remote = plain.encrypted(crate::keyed::pinned(&key).expect("pinned"));
    crate::remote::write(&dir, &remote).expect("the place");
    let superblock = testing::superblock(&key, remote.id, 8 << 20, crate::upload::SHARD_BYTES);
    std::fs::write(dir.join(crate::encrypted::SB_COPY), &superblock).expect("sb.copy");
    let options = testing::options(setup.keep.path());
    let kdf = Stub::default();
    let mut steps = Bucket::new(skynbd_store::MemoryStore::new());
    for (given, exit) in [(None, Exit::Usage), (Some(options), Exit::Done)] {
        let rebasing = Rebasing {
            key: given.clone().unwrap_or_default(),
            ..setup.rebasing(Some(HEAD), true)
        };
        let mut storage = Storing {
            looks: &mut setup.looks,
            chain: Ok(None),
            bases: setup.bases.clone(),
            keyed: None,
        };
        let output = rebase(
            &rebasing,
            Run {
                control: &mut setup.kernel,
                boot: BOOT,
                storage: &mut storage,
                keys: KeyRun {
                    steps: &mut steps,
                    kdf: &kdf,
                },
                dirty_data_max: setup.dirty_data_max,
                batch_bytes: BATCH,
                say: &mut |_| {},
                reached: &mut |_| ControlFlow::Continue(()),
            },
        );
        assert_eq!(output.exit, exit, "{output:?}");
        match given {
            None => {
                assert!(output.err.contains("give its passphrase"), "{}", output.err);
                assert!(storage.keyed.is_none());
            }
            Some(_) => {
                let sealed = storage.keyed.as_ref().expect("the key given");
                assert_eq!(sealed.key.kcv().expect("a KCV"), key.kcv().expect("a KCV"));
            }
        }
    }
    assert_eq!(kdf.ran(), 1);
    assert!(
        steps.asked.is_empty(),
        "sb.copy, no sb/0: {:?}",
        steps.asked
    );
    assert!(steps.not_dumpable);
}
