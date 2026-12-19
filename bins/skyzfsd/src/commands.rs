//! `create`, `status` and `detach`, and the requests to a serving
//! daemon's channel ([`ask`]). Each returns what it would print and its
//! exit status, and does no printing itself. `status` and
//! `detach` work over whatever stands for the kernel's control
//! interface ([`Control`]); `create` needs no kernel.
//!
//! `status` and `detach` do not open the store. `detach` takes the volume's lock, as the
//! lifecycle demands; `status` takes nothing and changes nothing.
//!
//! Both first ask whether the directory holds a volume at all (its
//! volume file is there, or the log store's superblock of a volume made
//! before M1.3t), so that a mistyped `--dir` is an error and no lock
//! file is made in a directory that is no volume. That check is this
//! module's own reading: the design does not say what a command does
//! with a directory that is no volume. A volume of the log store, which
//! `serve` refuses, is taken here: `detach` can then remove a device an
//! older daemon left for it, and `status` say its state (this module's
//! reading too, for M1.3t).
//!
//! # What `create` fixes
//!
//! A new volume has a write unit that is the larger of the system's
//! page size and the block size of the file system the directory is on
//! ([`write_unit_for`]): a file system writes back whole blocks, so
//! that is how far a write can reach. The volume file records it, and
//! every start holds the system to it. A directory whose file system has
//! blocks above 65536 bytes (a network file system that reports its
//! transfer size, for one), blocks that are no power of two, or a block
//! size that cannot be read is refused: the volume file carries no such
//! unit. It is not an option: a later version that wants others makes
//! new volumes with others. If the directory is missing, `create`
//! makes it (its last component only, mode 0700); a missing parent, a
//! path that is not a directory and a directory that holds a volume
//! are errors. `create` replaces nothing, and a `create` that fails
//! after it made the directory removes the directory again if it is
//! empty, so that it leaves nothing behind.
//!
//! # A place in object storage
//!
//! `create --endpoint --bucket --volume` makes the volume in object
//! storage first ([`create_placed`], with
//! [`place`](crate::upload::place)), then the local volume, then the
//! file [`REMOTE`](crate::remote::REMOTE) beside it. A place refused
//! makes nothing local. The file comes after the volume file, which the
//! store's create writes last: a create that fails between the two
//! (a write of the file that fails, or a kill) leaves a volume with no
//! place, which `serve` serves with no upload. The create says so where
//! it can; after a kill only the missing file shows it. That order is
//! this module's reading (the store's create removes, as an interrupted
//! create's leftovers, only files under its own names, and a place made
//! before it would be a stranger in the directory to it).
//!
//! # A clone
//!
//! `clone` (M3.2) first looks at what the directory holds (below) and,
//! where it would make the volume there, at the write unit its file
//! system allows (`look_here`); a refusal from either leaves nothing
//! anywhere, no pin and no clone in object storage (the lead's ruling
//! for M3.2f). It then makes the volume of `--endpoint --bucket
//! --volume` in object storage a clone of a published snapshot and
//! reads the pool's four labels from it ([`clone_placed`], with
//! [`crate::clone::place_within`]), writes the snapshot's checked
//! manifest to `--manifest-out` if given, and then, in the directory, in
//! this order (the lead's ruling on #210, after the testing session's
//! kill course): the file `clone` that says what it is made from
//! ([`crate::clone::record`]: written whole under another name, synced,
//! put in place only where there is none, the directory synced); the
//! local volume, as `create` makes one but beside that record, a `cache`
//! volume whose base is the clone's first commit, with the labels
//! present ([`inplace::create_cache_given`], which makes the labels
//! present and firm before it writes the volume file); and last the
//! file `remote`.
//!
//! So a clone cut off anywhere in the directory leaves a state the same
//! command knows: no volume and at most this clone's record, which is
//! taken as it is, and the volume is made; or the volume beside this
//! clone's record, which is found as it was left, a `cache` volume of
//! the clone's size, and only `remote` is written, under the volume's
//! lock, where it is missing. A volume with no record is not one a
//! clone made, since a clone writes its record first: it is refused by
//! name, with what to do, and so is another clone's record, with or
//! without a volume. Whether a record of this clone's name, source and
//! snapshot is this clone's in the rest it records (the commit, the
//! manifest, the first commit) only object storage says: that is
//! compared once the clone is placed, which for such a record finds it
//! as the record's command left it.
//!
//! Everything the directory holds, the file `remote` included, is read
//! before the place (#221's review, F1). Where it holds this clone's
//! record, the run that wrote the record had placed the clone and pinned
//! the snapshot, and the place only finds them
//! ([`Placing::FindOnly`](crate::clone::Placing)): with no clone under
//! the name where it is asked, or no pin of it, it is refused with
//! nothing pinned or made (#221's review, F2, and the lead's ruling).
//!
//! A refusal in object storage makes nothing local. A failure to write
//! after it (the manifest, the record, the volume, `remote`) leaves the
//! clone in object storage, pinned, and the same command takes it again
//! ([`Placed::Found`]); the message says so. Of the refusals that what
//! the directory holds decides, two come after the place (the lead's
//! ruling on #221): another clone's record put there after the look (a
//! race), which keeps the pin and the clone this run placed; and a
//! record of this clone that is not of the clone object storage holds
//! (`same_as_placed`), which adds no pin and no clone, since the place
//! only found them. Their message says that the same clone into another
//! directory takes the clone, since the same command into this one is
//! refused again (#221's review, F3). A record put there after the look
//! that is this clone's own is the same command running into the
//! directory: running it again once that run has ended takes the clone
//! (F4). No command of this version removes a kept pin and clone (the
//! clone's delete, M3.7, is to).
//! The manifest
//! comes before the local volume so that a volume on this node is never
//! there without the manifest asked for; a manifest written by a clone
//! whose local volume was then refused stays, and the next clone
//! replaces it. Where the volume's make fails in a directory the clone
//! made, the directory is kept with the record in it, and the same
//! command takes it again. The manifest's place in this order is this
//! module's reading: the design does not give one.
//!
//! # A bound
//!
//! `clone --bound` and `create --cache-of-head --bound` (M3.8, step 1)
//! read the node's `zfs_dirty_data_max` first of all
//! ([`crate::bound`]): where it cannot be read the command refuses with
//! exit 1, naming the file, and nothing is made. A create checks the
//! bound against the least for its size before its place in object
//! storage; a clone gives the bound to its place
//! ([`crate::clone::Source::bound`]), which checks it once it has read
//! the snapshot's size and before it pins or makes anything
//! ([`crate::clone::fit`]). Under the least: exit 2, the design note's
//! words, and nothing made, no directory, no pin and no object. The
//! volume file records the bound and the parameter (version 3); the
//! volume is served as an unbounded one until M3.8's eviction, its
//! status showing the bound beside what it holds. With no `--bound`
//! nothing is read, and the volume is unbounded, as before. A clone that
//! finds its volume made by an earlier run of the command takes it only
//! where that run's bound is the one given, `--bound` or none; another
//! bound, or a bound on a volume made with none, or none on a volume
//! made with one, is refused with exit 2 and nothing done, before the
//! place, naming both (the lead's ruling on #241). The same bound is
//! not checked against the least again: the volume keeps the parameter
//! its file recorded, and is taken whatever `zfs_dirty_data_max` is
//! now (M3.8's ruling (3) and the note's item 4); nor is the parameter
//! read for it, so a run again that finds its volume needs none (the
//! review of #241). A record with no volume holds no bound: the volume
//! is made with the one given, which the place checks as for a new
//! clone, with the parameter read as for one.
use std::fmt::Write as _;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use skyzfs_crypt::LineageKey;

use crate::remote::Remote;
use crate::upload::Placed;

use skyzfs_blk::Base;
use skyzfs_local::fs::FsDir;
use skyzfs_local::inplace::{self, OpenError, OpenOptions, VolumeConfig};
use skyzfs_local::volume::{
    system_write_unit, write_unit_for, Bound, VolumeError, LEGACY_NAME, VOLUME_NAME,
};
use skyzfs_ublk::lifecycle::{self, Control, Detached, Held, Whose};
use skyzfs_ublk::records::{self, Files};
use skyzfs_ublk::status::{self, Noted};
use skyzfs_ublk::volume::StoreVolume;

use crate::cli::{Ask, Cloning, Create, Deleting, Exit, Volume};
use crate::clone::delete::{Deleted, NotDeleted};
use crate::clone::record::{Record, CLONE};
use crate::clone::{Cloned, Labels, NotCloned, PlacedClone, Placing, Source, Step};
use crate::control::{Reply, Request};

/// How often a locked volume is tried again: 20 times.
pub const LOCK_RETRIES: u32 = 20;

/// How long between two tries: 100 ms. With [`LOCK_RETRIES`], 2 s.
pub const LOCK_PAUSE: Duration = Duration::from_millis(100);

/// How often a device that was deleted is looked at again before its
/// number is said to be held: with [`LOCK_PAUSE`] between, 5 s, the
/// time a start gives a device that is still live. The driver's delete
/// does not wait, and the binding's kernel tests measure how long the
/// number of a device nobody holds takes to come free
/// (`control_delete_frees_the_number_within`, with its detail line).
pub const GONE_RETRIES: u32 = 50;

/// What a command prints, and how it exits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    /// The exit status.
    pub exit: Exit,
    /// For standard output.
    pub out: String,
    /// For standard error.
    pub err: String,
}

impl Output {
    pub(crate) fn error(why: impl std::fmt::Display) -> Self {
        Self {
            exit: Exit::Error,
            out: String::new(),
            err: format!("skyzfsd: {why}\n"),
        }
    }

    fn said(exit: Exit, out: &str, err: &str) -> Self {
        let line = |text: &str, prefix: &str| {
            if text.is_empty() {
                String::new()
            } else {
                format!("{prefix}{text}\n")
            }
        };
        Self {
            exit,
            out: line(out, ""),
            err: line(err, "skyzfsd: "),
        }
    }
}

/// This boot and the time now, as `status` needs them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Now {
    /// The boot's id.
    pub boot: [u8; 16],
    /// Milliseconds since boot.
    pub uptime_ms: u64,
}

impl Now {
    /// Read both from the kernel.
    pub fn read() -> io::Result<Self> {
        Ok(Self {
            boot: records::boot_id()?,
            uptime_ms: status::uptime_ms()?,
        })
    }
}

/// A control interface that is opened when it is first asked
/// something, and not before. `status` and `detach` ask the driver
/// only when the volume has a record of this boot to ask about; after
/// a reboot, before the driver is loaded, there is none, the answer is
/// "detached", and the driver's absence must not turn it into an
/// error. If the opening fails, every question fails with its error
/// (it is tried again at the next question), and whether a client
/// holds a device cannot be told.
pub struct Lazy<F> {
    open: F,
    control: Option<Box<dyn Control>>,
}

impl<F: FnMut() -> io::Result<Box<dyn Control>>> Lazy<F> {
    /// A control interface that `open` makes at the first question.
    pub fn new(open: F) -> Self {
        Self {
            open,
            control: None,
        }
    }

    fn control(&mut self) -> io::Result<&mut Box<dyn Control>> {
        if self.control.is_none() {
            self.control = Some((self.open)()?);
        }
        self.control
            .as_mut()
            .ok_or_else(|| io::Error::other("no control interface"))
    }
}

impl<F: FnMut() -> io::Result<Box<dyn Control>>> Control for Lazy<F> {
    fn features(&mut self) -> io::Result<Option<u64>> {
        self.control()?.features()
    }
    fn release(&mut self) -> io::Result<String> {
        self.control()?.release()
    }
    fn info(&mut self, number: u32) -> io::Result<Option<lifecycle::DeviceInfo>> {
        self.control()?.info(number)
    }
    fn add(&mut self, number: u32, shape: &lifecycle::Shape) -> Result<(), lifecycle::AddError> {
        self.control()
            .map_err(lifecycle::AddError::Other)?
            .add(number, shape)
    }
    fn disown(&mut self, number: u32) {
        if let Ok(control) = self.control() {
            control.disown(number);
        }
    }
    fn delete(&mut self, number: u32) -> io::Result<()> {
        self.control()?.delete(number)
    }
    fn begin_recovery(&mut self, number: u32) -> io::Result<()> {
        self.control()?.begin_recovery(number)
    }
    fn client_holds(&mut self, number: u32) -> Option<bool> {
        self.control().ok()?.client_holds(number)
    }
}

/// The records of the volume in `dir`, if `dir` holds a volume.
pub(crate) fn files(volume: &Volume, boot: [u8; 16]) -> Result<Files, Output> {
    let dir: &Path = &volume.dir;
    let holds = |name: &str| dir.join(name).try_exists();
    match holds(VOLUME_NAME).and_then(|found| Ok(found || holds(LEGACY_NAME)?)) {
        Ok(true) => {}
        Ok(false) => return Err(Output::error(format!("no volume in {}", dir.display()))),
        Err(e) => return Err(Output::error(format!("{}: {e}", dir.display()))),
    }
    Files::new(dir, &volume.run_dir, boot, LOCK_PAUSE)
        .map_err(|e| Output::error(format!("{}: {e}", dir.display())))
}

/// `status`: the volume's state, its device, and the counters the
/// serving daemon left, one `key value` per line
/// ([`status::report`]).
///
/// A status file that cannot be read is said on standard error, and
/// the exit status is 1; the state is printed all the same. An error
/// in finding the volume's device (a record or a note that cannot be
/// read) prints nothing but the error.
pub fn status(volume: &Volume, control: &mut dyn Control, now: &Now) -> Output {
    let mut records = match files(volume, now.boot) {
        Ok(records) => records,
        Err(output) => return output,
    };
    let mut control = control;
    let located = match lifecycle::locate(&mut control, &mut records) {
        Ok(located) => located,
        Err(e) => return Output::error(format!("finding the volume's device: {e}")),
    };
    let mut err = String::new();
    let file = match status::read(&records.volume_run_dir().join(status::STATUS)) {
        Ok(file) => file,
        Err(e) => {
            err = format!("skyzfsd: the status file cannot be read: {e}\n");
            None
        }
    };
    // The run directory is named after the volume's directory, so a
    // volume that was in this directory before and was made again
    // leaves its status file where this one's would be. Counters are
    // shown only from a file that names this volume. The volume is not
    // opened for that: its identity is read from its volume file. A
    // volume of the log store has none, and its counters are not shown.
    let file = match file {
        None => None,
        Some(file) => match FsDir::new(&volume.dir)
            .map_err(|e| e.to_string())
            .and_then(|dir| match skyzfs_local::volume::Volume::read(&dir) {
                Ok(found) => Ok(Some(found.identity)),
                Err(VolumeError::Io(kind)) => Err(format!("{kind:?}")),
                Err(_) => Ok(None),
            }) {
            Ok(Some(identity)) if identity == file.identity => Some(file),
            Ok(_) => None,
            Err(e) => {
                err = format!(
                    "skyzfsd: the volume's identity cannot be read ({e}): the status file \
                     is not shown\n"
                );
                None
            }
        },
    };
    let noted = match records::read_failure(&records.failure_path()) {
        Ok(None) => Noted::Nothing,
        Ok(Some(stored)) => Noted::Whole(stored),
        Err(_) => Noted::Unreadable,
    };
    let lines = status::report(
        located.as_ref(),
        file.as_ref(),
        noted,
        &now.boot,
        now.uptime_ms,
    );
    let mut out = String::new();
    for (key, value) in lines {
        let _ = writeln!(out, "{key} {value}");
    }
    Output {
        exit: if err.is_empty() {
            Exit::Done
        } else {
            Exit::Error
        },
        out,
        err,
    }
}

/// `detach`: delete the volume's device if it is the volume's and no
/// server serves it ([`lifecycle::detach`]). It does not touch the
/// failure note.
///
/// | What was found | Exit status | Said on |
/// |---|---|---|
/// | no device of this boot is the volume's | 0 | standard output |
/// | the device was deleted, and its number is free | 0 | standard output |
/// | it was deleted and something still holds it open | 6 | standard error |
/// | a device with no server and no note, with the recorded values: deleted before and still held, or another's | 1 | standard error |
/// | the device under the recorded number is not known to be the volume's | 1 | standard error |
/// | a server is live on it | 5 | standard error |
/// | a daemon holds the volume's lock, after 2 s of trying | 5 | standard error |
/// | the kernel lacks what the daemon needs (`skyzfs_ublk::features`), with a record of this boot: nothing was done | 1 | standard error |
///
/// **Only 0 says that nothing of this volume is left attached on this
/// node**, so that the volume may be served elsewhere on it. With 6
/// the device is deleted and a client (a pool that was not exported)
/// still holds it under its number; with 1 the device was left as it
/// is because whose it is cannot be told; with 5 nothing was done.
///
/// After 6 the attachment record stays, naming the number the held
/// device keeps (Q8): `rebase` refuses with 5 while a device stands
/// under it, and a detach again while it is held says 1 (no server and
/// no note). The detach that finds no device under the number says 0
/// and removes the record.
///
/// The driver's delete does not wait, so "still held" is said only of
/// a device that is still there 5 s after the delete
/// ([`GONE_RETRIES`]): a detach of a held device takes that much
/// longer.
pub fn detach(
    volume: &Volume,
    async_delete_asserted: bool,
    control: &mut dyn Control,
    boot: [u8; 16],
) -> Output {
    let mut records = match files(volume, boot) {
        Ok(records) => records,
        Err(output) => return output,
    };
    let mut store = StoreVolume::new(&volume.dir, OpenOptions::default());
    let mut control = control;
    let detached = match lifecycle::detach(
        &mut control,
        &mut records,
        &mut store,
        LOCK_RETRIES,
        GONE_RETRIES,
        async_delete_asserted,
    ) {
        Ok(detached) => detached,
        Err(e) => return Output::error(format!("detach: {e}")),
    };
    match detached {
        Detached::Nothing => Output::said(
            Exit::Done,
            "nothing to detach: no device of this boot is this volume's",
            "",
        ),
        Detached::Deleted(n) => Output::said(Exit::Done, &format!("deleted /dev/ublkb{n}"), ""),
        Detached::DeletedHeld(n) => Output::said(
            Exit::DeletedHeld,
            "",
            &format!(
                "deleted /dev/ublkb{n}; something still holds it open, and it keeps its number \
                 until that lets go (a pool that was not exported stays suspended)"
            ),
        ),

        Detached::DeadNoNote(n) => Output::said(
            Exit::Error,
            "",
            &format!(
                "device {n} under the recorded number has no server and no note: it is this \
                 volume's that was deleted before and is still held open, or another's that \
                 was never started. Nothing was done"
            ),
        ),
        Detached::NotOurs(located) => {
            let why = match located.whose {
                Whose::Unsure => "has this volume's values and no note",
                _ => "is not this volume's",
            };
            Output::said(
                Exit::Error,
                "",
                &format!(
                    "device {} under the recorded number {why}: nothing was done",
                    located.number
                ),
            )
        }
        Detached::Live(n) => Output::said(
            Exit::RefusedHeld,
            "",
            &format!("a server is live on /dev/ublkb{n}: stop it first. Nothing was done"),
        ),
        Detached::Locked => Output::said(
            Exit::RefusedHeld,
            "",
            "a daemon holds this volume: stop it first. Nothing was done",
        ),
        Detached::Unsupported(why) => Output::said(
            Exit::Error,
            "",
            &format!("not detached: {why}. Nothing was done"),
        ),
    }
}

/// The bound `asked` of a command that would have `done` (`created`,
/// `cloned`) a volume in `dir`, with this node's `zfs_dirty_data_max`
/// read from `file` (M3.8, step 1). Nothing is read where no bound is
/// asked for: the volume is unbounded, as before (Q8). A parameter that
/// cannot be read refuses the command with exit 1, naming the file
/// (Q6), before anything is made.
pub(crate) fn asked_bound(
    asked: Option<u64>,
    file: &Path,
    done: &str,
    dir: &Path,
) -> Result<Option<Bound>, Output> {
    let Some(bytes) = asked else {
        return Ok(None);
    };
    let shown = dir.display();
    crate::bound::read_dirty_data_max(file)
        .map(|dirty_data_max| {
            Some(Bound {
                bytes,
                dirty_data_max,
            })
        })
        .map_err(|why| {
            Output::error(format_args!(
                "{shown}: not {done}: --bound needs this node's zfs_dirty_data_max: {why}. \
                 Nothing was made"
            ))
        })
}

/// The refusal of a bound under the least ([`crate::bound::under_least`]'s
/// `words`): exit 2, as a usage error, since nothing was done.
pub(crate) fn under_least(words: &str) -> Output {
    Output {
        exit: Exit::Usage,
        out: String::new(),
        err: format!("{words}\n"),
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// `create`: make a new volume with the id `id` in a directory that
/// exists and holds none. The directory may hold nothing but what an
/// interrupted create leaves
/// ([`CREATE_LEFTOVERS`](skyzfs_local::store::CREATE_LEFTOVERS)); any
/// other file makes create refuse it and touch nothing. A file under
/// exactly one of those names is removed as a leftover, also if it was
/// an operator's: create cannot tell them apart. `boot` is this boot, if it could be read:
/// with it, a failure note of this boot under the run directory is
/// warned of on standard error (the volume is made all the same, and
/// the note stays).
///
/// On success one line: `created DIR: N bytes, volume ID, identity
/// IDENTITY`, the two in hex. The identity is the volume file's
/// ([`skyzfs_local::volume::Volume::identity`], random at create): what
/// tells this volume from another made later in the same directory.
pub fn create(create: &Create, id: [u8; 16], boot: Option<[u8; 16]>) -> Output {
    create_placed(create, id, boot, |_, _| {
        Err("this create was given no way to object storage".into())
    })
}

/// [`create`], where `place` makes the volume in object storage, or takes
/// it as a create left it, or says why not (see the module's
/// documentation): called first, for a create with a place only. A
/// place refused is exit 1, and nothing local is made.
pub fn create_placed(
    create: &Create,
    id: [u8; 16],
    boot: Option<[u8; 16]>,
    place: impl FnOnce(&Remote, u64) -> Result<Placed, String>,
) -> Output {
    create_with(create, id, boot, place, crate::remote::write)
}

/// [`create_placed`], with the file `remote` written by `write`.
fn create_with(
    create: &Create,
    id: [u8; 16],
    boot: Option<[u8; 16]>,
    place: impl FnOnce(&Remote, u64) -> Result<Placed, String>,
    write: impl FnOnce(&Path, &Remote) -> io::Result<()>,
) -> Output {
    let shown = create.dir.display();
    // The bound before anything is made: no place, no directory (M3.8,
    // step 1).
    let bound = match asked_bound(create.bound, &create.dirty_data_max, "created", &create.dir) {
        Ok(bound) => bound,
        Err(output) => return output,
    };
    if let Some(bound) = bound {
        if let Err(words) = crate::bound::fit("create", create.size, bound) {
            return under_least(&words);
        }
    }
    let placed = match &create.remote {
        None => None,
        Some(remote) => match place(remote, create.size) {
            Ok(placed) => Some((remote, placed)),
            Err(why) => {
                return Output::error(format_args!(
                    "{shown}: not created: {remote}: {why}. Nothing was made in {shown}"
                ))
            }
        },
    };
    let cache = match placed {
        Some((_, Placed::Head(head))) => Some(head),
        _ => None,
    };
    let made = in_directory(&create.dir, |dir| {
        let made = make(create, dir, id, cache, bound, &|_| false)?;
        if let Some((remote, _)) = placed {
            write(&create.dir, remote).map_err(|e| {
                Output::error(format_args!(
                    "{shown}: the volume was made, but its place in object storage could not be \
                     written in {} ({e}): it would be served with no upload. Remove {shown} and \
                     create it again",
                    create.dir.join(crate::remote::REMOTE).display()
                ))
            })?;
        }
        Ok(made)
    });
    let (made, write_unit) = match made {
        Ok(made) => made,
        Err(output) => return output,
    };
    let mut warning = boot
        .and_then(|boot| create_warning(&create.dir, &create.run_dir, &boot))
        .map_or_else(String::new, |warning| format!("skyzfsd: {warning}\n"));
    if let Some(note) = write_unit_note(write_unit, system_write_unit()) {
        let _ = writeln!(warning, "skyzfsd: {shown}: {note}");
    }
    let in_storage = placed.map_or_else(String::new, |(remote, placed)| {
        format!(", in object storage {remote} ({})", placed.said())
    });
    Output {
        exit: Exit::Done,
        out: format!(
            "created {shown}: {} bytes, volume {}, identity {}{in_storage}\n",
            create.size,
            hex(&id),
            hex(&made)
        ),
        err: warning,
    }
}

/// `clone`: make the volume of `cloning.remote` in object storage a
/// clone of `cloning.source`'s snapshot, or take it where a clone of it
/// was cut off, through `place` ([`crate::clone::place_within`]), and
/// then a `cache` volume of it in `cloning.dir`, with the id `id`: see
/// the module's documentation. `boot` is as for [`create`].
///
/// On success one line: `cloned DIR: N bytes, volume ID, identity
/// IDENTITY, in object storage REMOTE (made|found as a clone left it), a
/// clone of the snapshot T of SOURCE at commit C, the pool's transaction
/// group G`. G is the group of the cut the snapshot was published from
/// (its row's): `skyzfs-agent restore` reads the clone's labels at it
/// (M3.5, the lead's ruling).
pub fn clone_placed(
    cloning: &Cloning,
    id: [u8; 16],
    boot: Option<[u8; 16]>,
    place: impl FnOnce(&Remote, &Source, Placing) -> Result<(Cloned, Labels), NotCloned>,
) -> Output {
    clone_with(cloning, id, boot, place, crate::remote::write, |step| {
        crate::clone::reached(cloning.kill_at, step)
    })
}

/// `clone` with the key (M4.5f step f7; the daemon plan's §1.8): with
/// no passphrase source, [`clone_placed`] as before (`place` given no
/// key). With one, the process is made not dumpable first; the source's
/// `sb/0` is read within the place's limit and unlocked outside it
/// (`crate::keyed::source_key`, exit 19 where the passphrase opens
/// nothing, 2 for a plain source); a `refs.mark` of another volume in
/// a directory that holds no volume is removed, saying so, before the
/// directory is looked at, and one beside a volume only once the
/// directory is accepted as this clone's (a directory of another volume
/// is refused with its mark as it was); the clone is placed with the
/// key, and its file
/// `remote` is version 2, pinning the source's lineage, key id and KCV,
/// written after `sb.copy` (the clone's own `sb/0`, read back) and
/// before `refs.mark` (its refs version's mark).
pub fn clone_keyed(
    cloning: &Cloning,
    id: [u8; 16],
    boot: Option<[u8; 16]>,
    keys: &mut crate::keyed::KeyRun<'_>,
    place: impl FnOnce(
        &Remote,
        &Source,
        Placing,
        Option<Arc<LineageKey>>,
    ) -> Result<PlacedClone, NotCloned>,
) -> Output {
    if cloning.key.source.is_none() {
        return clone_placed(cloning, id, boot, |remote, source, placing| {
            place(remote, source, placing, None).map(|(cloned, labels, _)| (cloned, labels))
        });
    }
    let refused = |r: crate::start::Refused| Output::said(r.exit, "", &r.why);
    if let Err(r) = crate::keyed::not_dumpable_if(keys, &cloning.key) {
        return refused(r);
    }
    let shown = cloning.dir.display();
    let source = match Remote::new(
        &cloning.remote.endpoint,
        &cloning.remote.bucket,
        &cloning.source.name,
    ) {
        Ok(source) => source,
        Err(why) => return Output::error(why),
    };
    let key = match crate::keyed::source_key(keys, &cloning.key, &source) {
        Ok(Some(key)) => key,
        Ok(None) => return Output::error("no passphrase source is given"),
        Err(r) => return refused(r),
    };
    let encryption = match crate::keyed::pinned(&key) {
        Ok(encryption) => encryption,
        Err(why) => return Output::error(why),
    };
    // A mark of another volume, lineage or key, in a directory that
    // holds no volume: removed now, so that the directory is looked at
    // without it, and replaced by this clone's once its refs land
    // (§1.11.8). Where a volume is there, its mark is not touched before
    // the directory is accepted as this clone's (`look_here`): a
    // directory of another volume is refused with its mark as it was.
    let mut replaced = String::new();
    let identity = match crate::encrypted::identity_of(cloning.remote.id, &key) {
        Ok(identity) => identity,
        Err(e) => return Output::error(format_args!("the key's identity: {e}")),
    };
    if holds_no_volume(&cloning.dir) {
        if let Err(e) = replace_mark(&cloning.dir, &identity, &mut replaced) {
            return Output::error(format_args!(
                "{shown}: its refs.mark could not be read or removed: {e}. Nothing was done"
            ));
        }
    }
    let cloning = &Cloning {
        remote: cloning.remote.clone().encrypted(encryption),
        ..cloning.clone()
    };
    let sealed = std::cell::RefCell::new(None);
    let place = |remote: &Remote, source: &Source, placing: Placing| {
        let (cloned, labels, made) = place(remote, source, placing, Some(Arc::clone(&key)))?;
        *sealed.borrow_mut() = made;
        Ok((cloned, labels))
    };
    let write = |dir: &Path, remote: &Remote| {
        let sealed = sealed.borrow();
        let Some(sealed) = sealed.as_ref() else {
            return Err(io::Error::other("the clone's superblock was not read back"));
        };
        skyzfs_keys::write_replacing(dir, crate::encrypted::SB_COPY, &sealed.superblock)?;
        crate::remote::write(dir, remote)?;
        skyzfs_upload::mark::MarkFiles::write(
            &crate::encrypted::DirFiles(dir.to_path_buf()),
            &sealed.mark.encode(),
        )
    };
    let mut output = clone_with(cloning, id, boot, place, write, |step| {
        crate::clone::reached(cloning.kill_at, step)
    });
    // The directory was accepted, and holds this clone's volume: a mark
    // of another volume there is replaced; and where an earlier run was
    // cut off after `remote` and before its mark, the mark of this run's
    // refs version is written.
    if output.exit == Exit::Done {
        if let Err(e) = replace_mark(&cloning.dir, &identity, &mut replaced) {
            let _ = writeln!(
                output.err,
                "skyzfsd: {shown}: its refs.mark could not be read or replaced: {e}"
            );
        }
        let files = crate::encrypted::DirFiles(cloning.dir.clone());
        let none = matches!(skyzfs_upload::mark::read_mark(&files), Ok(None));
        if let (true, Some(sealed)) = (none, sealed.borrow().as_ref()) {
            if let Err(e) = skyzfs_upload::mark::MarkFiles::write(&files, &sealed.mark.encode()) {
                let _ = writeln!(output.err, "skyzfsd: {shown}: refs.mark not written: {e}");
            }
        }
    }
    output.err.insert_str(0, &replaced);
    output
}

/// Whether `dir` holds no volume file, of today's name or the legacy
/// one (it may not exist): a mark there guards no volume. Where it
/// cannot be told, it holds one.
fn holds_no_volume(dir: &Path) -> bool {
    [VOLUME_NAME, LEGACY_NAME]
        .iter()
        .all(|name| matches!(dir.join(name).try_exists(), Ok(false)))
}

/// `dir`'s `refs.mark` kept where it is of `identity`, else removed and
/// said in `said`; the error where it cannot be read or removed.
fn replace_mark(
    dir: &Path,
    identity: &skyzfs_upload::mark::Identity,
    said: &mut String,
) -> Result<(), skyzfs_upload::mark::MarkError> {
    let shown = dir.display();
    match skyzfs_upload::mark::keep_or_replace(
        &crate::encrypted::DirFiles(dir.to_path_buf()),
        Some(identity),
    ) {
        Ok(skyzfs_upload::mark::Kept::Replaced(why)) => {
            let _ = writeln!(
                said,
                "skyzfsd: {shown}: refs.mark was not this volume's ({why}): removed"
            );
            Ok(())
        }
        Ok(_) => Ok(()),
        Err(e) => Err(e),
    }
}

/// [`clone_placed`], with the file `remote` written by `write`, and
/// `reached` told of each step in the directory (`--kill-at`).
fn clone_with(
    cloning: &Cloning,
    id: [u8; 16],
    boot: Option<[u8; 16]>,
    place: impl FnOnce(&Remote, &Source, Placing) -> Result<(Cloned, Labels), NotCloned>,
    write: impl FnOnce(&Path, &Remote) -> io::Result<()>,
    reached: impl Fn(Step),
) -> Output {
    use skyzfs_local::io::Dir as _;
    clone_with_blocks(cloning, id, boot, place, write, reached, |dir| {
        dir.block_size()
    })
}

/// [`clone_with`], with the block size of the directory's file system
/// read by `block_size` (the tests give one a volume cannot be made on).
///
/// Everything decided from what the directory holds (the file `remote`
/// included), and the write unit its file system allows, is decided
/// before `place` (the lead's ruling for M3.2f, and on #221's review,
/// F1): such a refusal leaves nothing anywhere, no pin, no clone in
/// object storage and nothing in the directory. What only object
/// storage answers (the snapshot's size and commit, its manifest, the
/// clone's first commit) is compared after `place`, and only where the
/// directory holds a record of this clone's name, source and snapshot:
/// the command that wrote that record had placed the clone already, so
/// `place` only finds it ([`Placing::FindOnly`]) and adds nothing, or is
/// refused (F2). Past `place`, a fresh clone is refused only by a record
/// found at the put (a race) or by a failure to write (the manifest, the
/// volume, `remote`); each says that the clone in object storage and its
/// pin are kept, and what takes them up again ([`Refusal`]).
fn clone_with_blocks(
    cloning: &Cloning,
    id: [u8; 16],
    boot: Option<[u8; 16]>,
    place: impl FnOnce(&Remote, &Source, Placing) -> Result<(Cloned, Labels), NotCloned>,
    write: impl FnOnce(&Path, &Remote) -> io::Result<()>,
    reached: impl Fn(Step),
    block_size: impl FnOnce(&FsDir) -> io::Result<u64>,
) -> Output {
    let shown = cloning.dir.display();
    let remote = &cloning.remote;
    let source = &cloning.source;
    // Once the clone is in object storage, pinned, a failure says so, and
    // what takes it up again ([`Refusal`]).
    let kept =
        format!("The clone {remote} is in object storage, and the same command takes it again");
    // The bound given is compared by its bytes with the one a volume
    // found here records: the parameter is not needed for that, and is
    // read only where a volume is to be made (below).
    let looked = match look_here(&cloning.dir, remote, source, cloning.bound) {
        Ok(looked) => looked,
        Err(output) => return output,
    };
    let done = match looked {
        // Where the directory holds this clone's record, the run that
        // wrote it placed the clone, pinned: the place only finds it, and
        // adds no pin and no clone (#221's review, F2, and the lead's
        // ruling). Its bound is the one its volume file records, the
        // same bytes as the one given (`look_here` refused another), and
        // was checked against the least when the volume was made: it is
        // not checked again, so that a volume that ran before keeps
        // running whatever `zfs_dirty_data_max` is now (M3.8's ruling
        // (3) and the note's item 4; the review of #241).
        // Nor is the parameter read: a run again that finds its volume
        // needs none (the review of #241, step 1's leftover).
        Looked::Volume { there, here, size } => {
            placed(place, (source, Placing::FindOnly), cloning, &kept).and_then(|(cloned, _)| {
                let (made, found) =
                    finish_volume(cloning, &cloned, &there, here, size, write, &reached)
                        .map_err(|refusal| refusal.said(remote))?;
                let id = found.unwrap_or(there.local);
                Ok((
                    cloned,
                    made,
                    id,
                    ", its volume on this node found as the same command left it",
                ))
            })
        }
        Looked::Nothing | Looked::Record(_) => (|| {
            // The bound's parameter before anything is placed (M3.8,
            // step 1): the place checks the bound against the least for
            // the snapshot's size, which only object storage gives,
            // before anything is pinned or made.
            let bound = asked_bound(
                cloning.bound,
                &cloning.dirty_data_max,
                "cloned",
                &cloning.dir,
            )?;
            let source = &Source {
                bound,
                ..source.clone()
            };
            // The write unit before anything is placed (#210's review,
            // N9, and the lead's ruling for M3.2f): a refusal of the
            // directory's file system leaves nothing anywhere.
            parent_there(&cloning.dir)?;
            let write_unit = write_unit_on(block_size_here(&cloning.dir, block_size))
                .map_err(|why| Output::error(format_args!("{shown} {why}. Nothing was done")))?;
            let (there, placing) = match &looked {
                // A record with no volume holds no bound: the volume is
                // made here with the bound given now, so the place checks
                // that bound, with the parameter read now, as for a new
                // clone (M3.8, step 1).
                Looked::Record(there) => (Some(there), Placing::FindOnly),
                Looked::Nothing | Looked::Volume { .. } => (None, Placing::MakeOrFind),
            };
            let (cloned, labels) = placed(place, (source, placing), cloning, &kept)?;
            let (made, record) = make_here(
                cloning,
                Making {
                    id,
                    there,
                    write_unit,
                    bound,
                },
                (&cloned, &labels),
                write,
                &reached,
            )
            .map_err(|refusal| refusal.said(remote))?;
            Ok((cloned, made, record.local, ""))
        })(),
    };
    let (cloned, (made, write_unit), id, found_here) = match done {
        Ok(done) => done,
        Err(output) => return output,
    };
    let mut warning = boot
        .and_then(|boot| create_warning(&cloning.dir, &cloning.run_dir, &boot))
        .map_or_else(String::new, |warning| format!("skyzfsd: {warning}\n"));
    // A refs mark of another volume in the directory (M4.5f step f4):
    // replaced. A plain clone has no mark of its own; an encrypted clone
    // (step f7, [`clone_keyed`]) replaces a mark of another volume
    // itself, before the look where no volume is there and after it
    // otherwise, and writes its own beside `remote`.
    let kept = match &cloning.remote.encryption {
        Some(_) => Ok(skyzfs_upload::mark::Kept::Own),
        None => skyzfs_upload::mark::keep_or_replace(
            &crate::encrypted::DirFiles(cloning.dir.clone()),
            None,
        ),
    };
    match kept {
        Ok(skyzfs_upload::mark::Kept::Replaced(why)) => {
            let _ = writeln!(
                warning,
                "skyzfsd: {shown}: refs.mark was not this volume's ({why}): removed"
            );
        }
        Ok(_) => {}
        Err(e) => {
            let _ = writeln!(warning, "skyzfsd: {shown}: {e}: left as it is");
        }
    }
    if let Some(note) = write_unit_note(write_unit, system_write_unit()) {
        let _ = writeln!(warning, "skyzfsd: {shown}: {note}");
    }
    if let Some(note) = staging_left(&cloning.dir) {
        let _ = writeln!(warning, "skyzfsd: {shown}: {note}");
    }
    let placed = match cloned.placed {
        Placed::Made => "made",
        // A clone's place is made or found, never a head taken (that is
        // `create --cache-of-head`'s alone).
        Placed::Found | Placed::Head(_) => "found as a clone left it",
    };
    let best_effort = if cloned.manifest.is_empty() {
        ", with no manifest: best effort, and no restore can be made from it"
    } else {
        ""
    };
    Output {
        exit: Exit::Done,
        out: format!(
            "cloned {shown}: {} bytes, volume {}, identity {}, in object storage {remote} \
             ({placed}), a clone of the snapshot {} of {} at commit {}, the pool's transaction \
             group {}{found_here}{best_effort}\n",
            cloned.size,
            hex(&id),
            hex(&made),
            source.snapshot,
            source.name,
            hex(&cloned.commit),
            cloned.row.cut.group,
        ),
        err: warning,
    }
}

/// `delete --clone`: delete the clone `deleting.remote` of
/// `deleting.source` in object storage through `delete`
/// ([`crate::clone::delete::delete_within`]), with the volume in
/// `deleting.dir`, where given and there, locked for the whole delete.
///
/// The directory is refused, with nothing deleted, while a daemon holds
/// its lock (exit 5) or where it holds the record of another clone
/// (exit 1); nothing in it is changed or removed, but its lock file is
/// made where it is missing (the lock is taken as a create or a clone
/// takes it, so that a serve started meanwhile is refused and not cut
/// off under the delete). A directory that is not there is not looked
/// at: the restore's undo removes its directory before it deletes the
/// clone (M3.5b). The delete's own refusals: a clone in use is exit 5,
/// anything else exit 1.
///
/// On success one line: `deleted the clone REMOTE, of SOURCE: WHAT`,
/// what including its commits, nodes and segments, deleted top-down
/// (M4.4, Q6), or, where nothing was left, `nothing to delete: ...`.
pub fn delete_clone(
    deleting: &Deleting,
    delete: impl FnOnce(&Remote, &str) -> Result<Deleted, NotDeleted>,
) -> Output {
    let remote = &deleting.remote;
    let source = deleting.source.as_str();
    let _lock = match &deleting.dir {
        None => None,
        Some(path) => match locked_for_delete(path, remote, source) {
            Ok(lock) => lock,
            Err(output) => return output,
        },
    };
    match delete(remote, source) {
        Ok(deleted) if deleted.nothing() => Output::said(
            Exit::Done,
            &format!(
                "nothing to delete: no head, row, superblock, clone base or pin of the clone \
                 {remote}, of {source}, is left in object storage{}",
                deleted
                    .stray_said()
                    .map_or_else(String::new, |stray| format!("; {stray}"))
            ),
            "",
        ),
        Ok(deleted) => Output::said(
            Exit::Done,
            &format!(
                "deleted the clone {remote}, of {source}: {}",
                deleted.said(source)
            ),
            "",
        ),
        Err(NotDeleted::InUse(why)) => Output::said(Exit::RefusedHeld, "", &why),
        Err(NotDeleted::Refused(why) | NotDeleted::Failed(why)) => {
            Output::said(Exit::Error, "", &why)
        }
    }
}

/// `delete --clone` with the key (M4.5f step f7): with no passphrase
/// source, [`delete_clone`] as before, but for a `--dir` whose `remote`
/// names encryption, which is refused with exit 2 before anything is
/// asked. With one, the process is made not dumpable first, the key is
/// unlocked from `--dir`'s `sb.copy`, else the clone's `sb/0`, else the
/// source's (`crate::keyed::clone_key`), and the clone is deleted
/// through stores sealed under it, its place pinning the key.
pub fn delete_clone_keyed(
    deleting: &Deleting,
    keys: &mut crate::keyed::KeyRun<'_>,
    delete: impl FnOnce(&Remote, &str, Option<Arc<LineageKey>>) -> Result<Deleted, NotDeleted>,
) -> Output {
    let refused = |r: crate::start::Refused| Output::said(r.exit, "", &r.why);
    if deleting.key.source.is_none() {
        if let Some(dir) = &deleting.dir {
            if let Ok(Some(Remote {
                encryption: Some(_),
                ..
            })) = crate::remote::read(dir)
            {
                return Output::said(
                    Exit::Usage,
                    "",
                    &format!(
                        "{}: the clone is encrypted (its file remote names encryption): give \
                         its passphrase (--passphrase-file, --passphrase-env, \
                         --passphrase-stdin or --recovery-key-file). Nothing was deleted",
                        dir.display()
                    ),
                );
            }
        }
        return delete_clone(deleting, |remote, source| delete(remote, source, None));
    }
    if let Err(r) = crate::keyed::not_dumpable_if(keys, &deleting.key) {
        return refused(r);
    }
    let remote = &deleting.remote;
    let source = match Remote::new(&remote.endpoint, &remote.bucket, &deleting.source) {
        Ok(source) => source,
        Err(why) => return Output::error(why),
    };
    let key = match crate::keyed::clone_key(
        keys,
        &deleting.key,
        deleting.dir.as_deref(),
        remote,
        &source,
    ) {
        Ok(Some(key)) => key,
        Ok(None) => return Output::error("no passphrase source is given"),
        Err(r) => return refused(r),
    };
    let encryption = match crate::keyed::pinned(&key) {
        Ok(encryption) => encryption,
        Err(why) => return Output::error(why),
    };
    let deleting = Deleting {
        remote: remote.clone().encrypted(encryption),
        ..deleting.clone()
    };
    delete_clone(&deleting, |remote, source| {
        delete(remote, source, Some(key))
    })
}

/// The lock of the volume in `path` for [`delete_clone`]: none where
/// `path` is not there or holds no lock file (no daemon has served or
/// made a volume there, and nothing is made in it: D4 of #233's
/// review); refused where a daemon holds it or the directory holds the
/// record of another clone than `remote` of `source`, read before the
/// lock and again under it. A link is refused as not a directory. The
/// record names no endpoint or bucket, which are not compared.
fn locked_for_delete(
    path: &Path,
    remote: &Remote,
    source: &str,
) -> Result<Option<<FsDir as skyzfs_local::io::Dir>::Lock>, Output> {
    let shown = path.display();
    let nothing = |why: &dyn std::fmt::Display| {
        Output::error(format_args!("{shown}: {why}. Nothing was deleted"))
    };
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(nothing(&e)),
        Ok(meta) if !meta.is_dir() => return Err(nothing(&"not a directory")),
        Ok(_) => {}
    }
    let of_this = || match crate::clone::record::read(path) {
        Err(why) => Err(nothing(&why)),
        Ok(Some(record)) if record.volume != remote.name || record.source != source => {
            Err(nothing(&format_args!(
                "it holds the record of the clone {} of {}, not of {} of {source}",
                record.volume, record.source, remote.name
            )))
        }
        Ok(_) => Ok(()),
    };
    of_this()?;
    match std::fs::symlink_metadata(path.join(skyzfs_local::fs::LOCK_NAME)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(nothing(&e)),
        Ok(_) => {}
    }
    let dir = FsDir::new(path).map_err(|e| nothing(&e))?;
    let lock = match inplace::lock(&dir) {
        Ok(lock) => lock,
        Err(OpenError::Locked) => {
            return Err(Output::said(
                Exit::RefusedHeld,
                "",
                &format!(
                    "{shown}: a daemon serves the volume in it (another instance holds its \
                     lock). Stop it first. Nothing was deleted"
                ),
            ))
        }
        Err(e) => return Err(nothing(&e)),
    };
    of_this()?;
    Ok(Some(lock))
}

/// `place`, the clone in object storage, for `cloning`; refused unless
/// its size is a whole number of MiB. A refusal in object storage
/// says that nothing was made; one past it adds `kept`.
fn placed(
    place: impl FnOnce(&Remote, &Source, Placing) -> Result<(Cloned, Labels), NotCloned>,
    (source, placing): (&Source, Placing),
    cloning: &Cloning,
    kept: &str,
) -> Result<(Cloned, Labels), Output> {
    let shown = cloning.dir.display();
    let remote = &cloning.remote;
    let (cloned, labels) = match place(remote, source, placing) {
        Ok(done) => done,
        // Under the least: refused before the pin, in the design note's
        // words, with exit 2 (M3.8, step 1).
        Err(NotCloned::Bound(words)) => return Err(under_least(&words)),
        Err(NotCloned::Refused(why)) => {
            return Err(Output::error(format_args!(
                "{shown}: not cloned: {remote}: {why}. Nothing was made in {shown}"
            )))
        }
        Err(NotCloned::Placed(why)) => {
            return Err(Output::error(format_args!(
                "{shown}: not cloned: {remote}: {why}. Nothing was made in {shown}. {kept}"
            )))
        }
    };
    if cloned.size == 0 || cloned.size % (1 << 20) != 0 {
        return Err(Output::error(format_args!(
            "{shown}: not cloned: the snapshot's volume is {} bytes, not a whole number of \
             MiB, and a volume on this node is. Nothing was made in {shown}. {kept}",
            cloned.size
        )));
    }
    Ok((cloned, labels))
}

/// `--manifest-out`: the snapshot's checked manifest, written where it
/// is asked for, before anything in the directory.
fn manifest_out(cloning: &Cloning, cloned: &Cloned, reached: &impl Fn(Step)) -> Result<(), Output> {
    let Some(path) = &cloning.manifest_out else {
        return Ok(());
    };
    let shown = cloning.dir.display();
    write_manifest(path, &cloned.manifest).map_err(|e| {
        Output::error(format_args!(
            "{shown}: not cloned: writing the snapshot's manifest to {}: {e}. Nothing was made \
             in {shown}",
            path.display()
        ))
    })?;
    reached(Step::Manifest);
    Ok(())
}

/// Refused unless the record `there`, of this clone's name, source and
/// snapshot, found in the directory, records what object storage holds
/// now of the clone `cloned`: the same commit, manifest and first
/// commit ([`Record::same_clone`]). It does unless the snapshot was
/// published again under its name, or the clone made again under its
/// name, since that record was written.
///
/// This refusal comes after `place`, and is the one besides the race
/// that the lead's ruling on #221 allows there: a late conflict that
/// adds no pin and no clone, since the record exists only because the
/// run that wrote it placed both, and `place` only finds them
/// ([`Placing::FindOnly`]; one not there is refused by `place` itself,
/// #221's review, F2). Its message ends with the sentence that the
/// same clone into another directory takes the clone (F3).
fn same_as_placed(cloning: &Cloning, cloned: &Cloned, there: &Record) -> Result<Record, Refusal> {
    let record = Record::of(&cloning.remote.name, &cloning.source, cloned, there.local);
    if there.same_clone(&record) {
        return Ok(record);
    }
    let shown = cloning.dir.display();
    Err(Refusal::elsewhere(Output::error(format_args!(
        "{shown} holds a record of the clone {} of the snapshot {} of {} ({}) that is not of \
         the clone object storage holds now: it records commit {}, first commit {} and a \
         manifest of {} bytes hashed {}, and object storage commit {}, first commit {} and a \
         manifest of {} bytes hashed {}. Nothing was done in {shown}",
        there.volume,
        there.snapshot,
        there.source,
        cloning.dir.join(CLONE).display(),
        hex(&there.commit),
        hex(&there.base),
        there.manifest_len,
        hex(&there.manifest_hash),
        hex(&cloned.commit),
        hex(&cloned.base),
        cloned.row.manifest_len,
        hex(&cloned.row.manifest_hash),
    ))))
}

/// The volume this clone made in the directory before it was cut off
/// ([`Looked::Volume`]), taken again: refused where its record or its
/// size is not of the clone object storage holds; else the manifest and
/// the steps left ([`finish_found`]).
fn finish_volume(
    cloning: &Cloning,
    cloned: &Cloned,
    there: &Record,
    here: Here,
    size: u64,
    write: impl FnOnce(&Path, &Remote) -> io::Result<()>,
    reached: &impl Fn(Step),
) -> Result<MadeHere, Refusal> {
    let shown = cloning.dir.display();
    same_as_placed(cloning, cloned, there)?;
    if size != cloned.size {
        // Removing the directory, which holds this clone's own volume,
        // lets the same command take the clone again.
        return Err(Output::error(format_args!(
            "{shown} holds this clone's record beside a cache volume of {size} bytes, not the \
             cache volume of {} bytes a clone of the snapshot makes. Remove {shown} and clone \
             it again. Nothing was done",
            cloned.size
        ))
        .into());
    }
    manifest_out(cloning, cloned, reached)?;
    finish_found(&cloning.dir, &cloning.remote, here, write)
}

/// What [`make_here`] makes: the volume's id `id`, unless the directory
/// holds this clone's record from a command cut off before its volume
/// (`there`), whose id is taken; the write unit already checked
/// ([`block_size_here`]); and the bound the place checked, if any.
struct Making<'a> {
    id: [u8; 16],
    there: Option<&'a Record>,
    write_unit: u32,
    bound: Option<Bound>,
}

/// Past the clone in object storage `cloned` and its `labels`: the
/// manifest, then, in the directory of `cloning`, the record (written
/// where there is none, or this clone's taken as it is), the volume, the
/// record read back, and `remote`. The volume's identity and write
/// unit, and the record beside it.
fn make_here(
    cloning: &Cloning,
    making: Making<'_>,
    (cloned, labels): (&Cloned, &Labels),
    write: impl FnOnce(&Path, &Remote) -> io::Result<()>,
    reached: &impl Fn(Step),
) -> Result<(([u8; 16], u32), Record), Refusal> {
    let shown = cloning.dir.display();
    let file = cloning.dir.join(CLONE);
    // This clone's own record, left by its command cut off before its
    // volume, is taken as it is, with the volume on this node it names,
    // and not written again: no record is put over another (#210's
    // review, N8), so that a second run of this command at the same
    // time is refused by the store's lock and not by a lost record.
    let record = match making.there {
        Some(there) => same_as_placed(cloning, cloned, there)?,
        None => Record::of(&cloning.remote.name, &cloning.source, cloned, making.id),
    };
    manifest_out(cloning, cloned, reached)?;
    in_directory(&cloning.dir, |dir| -> Result<_, Refusal> {
        let written = if making.there.is_some() {
            std::fs::File::open(&cloning.dir).and_then(|dir| dir.sync_all())
        } else {
            crate::clone::record::write(&cloning.dir, &record)
        };
        written.map_err(|e| {
            if e.kind() == io::ErrorKind::AlreadyExists {
                raced(cloning, &record)
            } else {
                Output::error(format_args!(
                    "{shown}: what the clone is made from could not be written in {} ({e}). No \
                     volume was made in {shown}",
                    file.display()
                ))
                .into()
            }
        })?;
        reached(Step::Record);
        let made = make_clone(
            &cloning.dir,
            dir,
            (record.local, making.write_unit, making.bound),
            cloned,
            labels,
        )?;
        reached(Step::Volume);
        // No clone's command puts a record over another (the put is
        // refused where one is there), so a record that is not this
        // one's here was changed by hand, or by a version that did:
        // the volume is then not known by its record, and is not taken.
        match crate::clone::record::read(&cloning.dir) {
            Ok(Some(there)) if there == record => {}
            // Advice (#210's review, N8): not to remove the directory,
            // which another clone may be using.
            Err(e) => {
                return Err(Refusal::elsewhere(Output::error(format_args!(
                    "{shown}: the volume was made, but the record beside it cannot be read \
                     back ({e})"
                ))))
            }
            _ => {
                return Err(Refusal::elsewhere(Output::error(format_args!(
                    "{shown}: the volume was made, but the record beside it is no longer this \
                     clone's ({}): it was written over after this clone wrote it (a clone's \
                     command puts its record only where there is none); {shown} holds a volume \
                     its record does not name",
                    file.display()
                ))))
            }
        }
        write(&cloning.dir, &cloning.remote).map_err(|e| {
            Output::error(format_args!(
                "{shown}: the volume was made, but its place in object storage could not be \
                 written in {} ({e}): it could not be served. The same command writes it",
                cloning.dir.join(crate::remote::REMOTE).display()
            ))
        })?;
        Ok(made)
    })
    .map(|made| (made, record))
}

/// The refusal of a clone whose record found a record at its place in
/// the directory (`AlreadyExists`), written after this clone looked: the
/// race the look before `place` could not see, one of the two refusals
/// past `place` that what the directory holds decides (the lead's
/// ruling on #221). Where that record is this clone's own (`record` but
/// for the volume on this node), the same command is running into the
/// directory, and running it again once that run has ended takes the
/// clone and its volume (#221's review, F4); else another clone is, and
/// this clone goes into another directory.
fn raced(cloning: &Cloning, record: &Record) -> Refusal {
    let shown = cloning.dir.display();
    let file = cloning.dir.join(CLONE);
    let kept = "this clone's pin on the snapshot is kept with the clone in object storage: no \
                command of this version removes either (the clone's delete, M3.7, is to)";
    match crate::clone::record::read(&cloning.dir) {
        Ok(Some(there)) if there.same_clone(record) => Output::error(format_args!(
            "{shown}: this clone's record is now in {}, written after this run looked: the same \
             command is running into {shown} at the same time. Run it again once that run has \
             ended, and it takes the clone and that run's volume. Nothing was done in {shown}, \
             and {kept}",
            file.display()
        ))
        .into(),
        _ => Refusal::elsewhere(Output::error(format_args!(
            "{shown}: another clone's record is now in {}, written after this clone looked: \
             another clone is being made into {shown} at the same time. Nothing was done in \
             {shown}, and {kept}",
            file.display()
        ))),
    }
}

/// Refused where the directory `path` is not there and its parent is
/// not either, before anything is placed (#221's review): the clone
/// makes only the last part of the path, as `create` does.
fn parent_there(path: &Path) -> Result<(), Output> {
    let shown = path.display();
    let failed = |e: io::Error| Output::error(format_args!("{shown}: {e}. Nothing was done"));
    if path.try_exists().map_err(failed)? {
        return Ok(());
    }
    match path.parent() {
        Some(parent)
            if !parent.as_os_str().is_empty() && !parent.try_exists().map_err(failed)? =>
        {
            Err(Output::error(format_args!(
                "{shown}: its parent directory does not exist: clone makes only the last part. \
                 Nothing was done"
            )))
        }
        _ => Ok(()),
    }
}

/// The block size of the file system that holds the directory `path`,
/// read by `block_size`, before anything is made: of the directory
/// where it is there, else of its parent, on whose file system the
/// directory is made (a directory not yet made is no mount point).
fn block_size_here(
    path: &Path,
    block_size: impl FnOnce(&FsDir) -> io::Result<u64>,
) -> io::Result<u64> {
    let there = match path.try_exists()? {
        true => path,
        false => match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        },
    };
    block_size(&FsDir::new(there)?)
}

/// `output`, a refusal of `clone` once the clone is in object storage,
/// with the sentence `kept` that says so at the end of its line, not
/// after it (S9 of #210's review).
fn with_kept(mut output: Output, kept: &str) -> Output {
    let line = output.err.trim_end_matches('\n');
    let stop = if line.ends_with('.') { "" } else { "." };
    output.err = format!("{line}{stop} {kept}\n");
    output
}

/// A refusal of `clone` past the clone in object storage, and what takes
/// that clone up again (#221's review, F3): the sentence [`with_kept`]
/// adds is chosen by it.
struct Refusal {
    output: Output,
    again: Again,
}

/// What takes a clone in object storage up again after a [`Refusal`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Again {
    /// The same command: a failure to write (the manifest, the record,
    /// the volume, `remote`), which the directory does not refuse again.
    SameCommand,
    /// The same clone into another directory: a refusal that the same
    /// command into this directory meets again (a record that is not of
    /// the clone object storage holds, another clone's record or volume,
    /// another place).
    Elsewhere,
}

impl Refusal {
    /// `output`, after which the same command into this directory is
    /// refused again.
    fn elsewhere(output: Output) -> Self {
        Self {
            output,
            again: Again::Elsewhere,
        }
    }

    /// The refusal's line, ending in the sentence that says what takes
    /// the clone `remote` up again.
    fn said(self, remote: &Remote) -> Output {
        let kept = match self.again {
            Again::SameCommand => {
                format!(
                    "The clone {remote} is in object storage, and the same command takes it again"
                )
            }
            Again::Elsewhere => format!(
                "The clone {remote} is in object storage, pinned, and the same clone into another \
                 directory takes it"
            ),
        };
        with_kept(self.output, &kept)
    }
}

impl From<Output> for Refusal {
    fn from(output: Output) -> Self {
        Self {
            output,
            again: Again::SameCommand,
        }
    }
}

/// What a clone's command finds in its directory before anything is
/// placed or written ([`look_here`]).
enum Looked {
    /// No record and no volume.
    Nothing,
    /// A record of this clone's name, source and snapshot, and no
    /// volume: its command was cut off after the record.
    Record(Record),
    /// Such a record, and the volume it names, a `cache` volume of
    /// `size` bytes.
    Volume {
        there: Record,
        here: Here,
        size: u64,
    },
}

/// A volume that the same clone made in a directory before it was cut
/// off: its id, its identity and its write unit.
struct Here {
    id: [u8; 16],
    identity: [u8; 16],
    write_unit: u32,
}

/// What a clone cut off in the directory `path` left there, for the
/// clone `name` of `source`'s snapshot, read before the snapshot is
/// pinned or anything placed in object storage (the lead's ruling for
/// M3.2f, after the ruling on #210 and the testing session's kill
/// course): [`Looked::Volume`] where it holds a record of this clone's
/// name, source and snapshot and the `cache` volume that record names;
/// [`Looked::Record`] where it holds such a record and no volume (a
/// clone cut off before its volume, made again as that record names
/// it); [`Looked::Nothing`] where it holds neither. Whether the record
/// is this clone's in all it records (the commit, the manifest, the
/// first commit) only object storage says, after `place`
/// ([`same_as_placed`]). Refused with nothing done anywhere: a volume
/// with no record (a clone writes its record first, so it is not one
/// this command made), with the record of another clone, that is not
/// the one the record names (#210's review, N6), or that is not a
/// `cache` volume; the record of another clone with no volume; and,
/// with no volume, a file that neither a clone nor a creation leaves,
/// or a volume of the log store. The last two are what the store
/// refuses as well, but by then the record would have been written into
/// a directory that the refusal says was left as it was (#210's review,
/// N5). This clone's volume made with another bound than `bound`, the
/// bytes given (`None`: no `--bound`), is refused too, with exit 2
/// ([`other_bound`]). Each refusal says
/// what to do, and none advises removing a directory that may hold
/// another clone's volume (#210's review, N8).
fn look_here(
    path: &Path,
    remote: &Remote,
    source: &Source,
    bound: Option<u64>,
) -> Result<Looked, Output> {
    let shown = path.display();
    let name = &remote.name;
    let file = path.join(CLONE);
    let what = |there: &Record| {
        format!(
            "the clone {} of the snapshot {} of {}",
            there.volume, there.snapshot, there.source
        )
    };
    let there = crate::clone::record::read(path).map_err(|e| {
        Output::error(format_args!(
            "{shown} holds a clone's record that cannot be read ({e}). Remove {} to clone into \
             {shown}, or clone into another directory. Nothing was done",
            file.display()
        ))
    })?;
    let volume = path
        .join(VOLUME_NAME)
        .try_exists()
        .map_err(|e| Output::error(format_args!("{shown}: {e}. Nothing was done")))?;
    if !volume {
        not_for_a_volume(path)?;
    }
    match (volume, there) {
        (false, None) => Ok(Looked::Nothing),
        (false, Some(there)) if there.names(name, source) => Ok(Looked::Record(there)),
        (false, Some(there)) => Err(Output::error(format_args!(
            "{shown} holds the record of {}, and no volume: that clone was cut off there, or is \
             being made. Run its own command again, or clone into another directory, or, once \
             no command is making that clone, remove {} to clone into {shown}. Nothing was done",
            what(&there),
            file.display()
        ))),
        (true, None) => Err(Output::error(format_args!(
            "{shown} holds a volume with no clone's record ({}), so it is not a clone this \
             command made: a clone writes its record before its volume. Clone into another \
             directory; removing {shown} would lose that volume's data. Nothing was done",
            file.display()
        ))),
        (true, Some(there)) if !there.names(name, source) => Err(Output::error(format_args!(
            "{shown} holds {}, not this clone. Nothing was done",
            what(&there)
        ))),
        (true, Some(there)) => {
            let read = FsDir::new(path).map_err(|e| e.to_string()).and_then(|dir| {
                skyzfs_local::volume::Volume::read(&dir).map_err(|e| e.to_string())
            });
            let volume = read.map_err(|e| {
                Output::error(format_args!(
                    "{shown} holds this clone's record and a volume that cannot be read ({e}). \
                     Remove {shown} and clone it again. Nothing was done"
                ))
            })?;
            if volume.id != there.local {
                return Err(Output::error(format_args!(
                    "{shown} holds this clone's record, but the volume beside it is {}, not \
                     {}, the one the record names, so it is not taken as this clone's. Clone \
                     into another directory; removing {shown} would lose that volume's \
                     data. Nothing was done",
                    hex(&volume.id),
                    hex(&there.local)
                )));
            }
            if volume.policy != skyzfs_local::volume::Policy::Cache {
                return Err(Output::error(format_args!(
                    "{shown} holds this clone's record beside a {:?} volume of {} bytes, not \
                     the cache volume a clone makes. Remove {shown} and clone it again. \
                     Nothing was done",
                    volume.policy, volume.size
                )));
            }
            // The place the volume was cloned from, where its command
            // wrote it, is read here too, before anything is placed
            // (#221's review, F1, and the lead's ruling): one that is not
            // the place asked is refused with nothing pinned or made. A
            // `remote` not written yet is the step a run cut off left,
            // which `finish_found` writes; it checks again one written
            // meanwhile.
            other_place(path, remote)?;
            other_bound(path, volume.bound.map(|recorded| recorded.bytes), bound)?;
            Ok(Looked::Volume {
                there,
                here: Here {
                    id: volume.id,
                    identity: volume.identity,
                    write_unit: volume.write_unit,
                },
                size: volume.size,
            })
        }
    }
}

/// Refuse to take the volume of this clone in `path`, made with the
/// bound of `recorded` bytes, where the command gives another, `given`
/// (`None`: no `--bound`, unbounded): a bound is set when the volume is made, and
/// a run again neither changes it nor serves the volume as the caller
/// did not ask (the lead's ruling on #241). The bound is its bytes: a
/// `zfs_dirty_data_max` read otherwise now is no other bound. Exit 2,
/// as a usage error, with nothing done: it comes before the place in
/// object storage, so no pin.
fn other_bound(path: &Path, recorded: Option<u64>, given: Option<u64>) -> Result<(), Output> {
    if recorded == given {
        return Ok(());
    }
    let said = |bytes: Option<u64>| {
        bytes.map_or_else(|| "no --bound".to_string(), |b| format!("--bound {b}"))
    };
    let (shown, recorded, given) = (path.display(), said(recorded), said(given));
    Err(Output::said(
        Exit::Usage,
        "",
        &format!(
            "{shown} holds this clone's volume, made with {recorded}, and this command gives \
             {given}: a clone's bound is set when its volume is made, and running the command \
             again does not change it. Run it with {recorded} to take the volume as it is, or \
             delete the clone (skyzfsd delete --clone ... --dir {shown}) and clone it again \
             with {given}. Nothing was done"
        ),
    ))
}

/// Refuse a directory `path` that holds no volume, where a clone's
/// creation would be refused by the store: a file that neither a clone
/// ([`beside`]) nor an interrupted creation leaves, or a volume of the
/// log store. A directory that does not exist is no refusal.
fn not_for_a_volume(path: &Path) -> Result<(), Output> {
    let shown = path.display();
    let failed = |e: io::Error| Output::error(format_args!("{shown}: {e}. Nothing was done"));
    let entries = match std::fs::read_dir(path) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(failed(e)),
    };
    let mut names = Vec::new();
    for entry in entries {
        let name = entry.map_err(failed)?.file_name();
        names.push(name.to_string_lossy().into_owned());
    }
    if names
        .iter()
        .any(|name| name == skyzfs_local::volume::LEGACY_NAME)
    {
        return Err(Output::error(format_args!(
            "{shown}: {}. Nothing was done",
            skyzfs_local::volume::VolumeError::Legacy
        )));
    }
    names.retain(|name| !beside(name));
    match skyzfs_local::store::stranger(&names) {
        None => Ok(()),
        Some(name) => Err(Output::error(format_args!(
            "{shown} holds {name}, which neither a clone nor a create leaves there. Clone into \
             an empty directory. Nothing was done"
        ))),
    }
}

/// Refused where the directory `path` holds a file `remote` that cannot
/// be read, or that names a place other than `remote`; whether it holds
/// one that names `remote`.
fn other_place(path: &Path, remote: &Remote) -> Result<bool, Output> {
    let shown = path.display();
    let file = path.join(crate::remote::REMOTE);
    match crate::remote::read(path) {
        Ok(Some(there)) if there == *remote => Ok(true),
        Ok(Some(there)) => Err(Output::error(format_args!(
            "{shown} holds this clone's volume, but its place in object storage ({}) names \
             {there}, not {remote}. Nothing was done",
            file.display(),
        ))),
        Ok(None) => Ok(false),
        Err(e) => Err(Output::error(format_args!(
            "{shown}: {e}. Remove {} to have the same command write it. Nothing was done",
            file.display()
        ))),
    }
}

/// What a clone's local steps give: the volume's identity and write
/// unit, and its id where the volume was found rather than made.
type MadeHere = (([u8; 16], u32), Option<[u8; 16]>);

/// The steps left for a volume this clone made before it was cut off
/// ([`look_here`]): the file `remote`, written by `write` where it is
/// missing, under the volume's lock; one there already is left as it is
/// where it names this clone's place, and refused otherwise. The labels
/// need no step: the store makes them present before the volume file
/// ([`inplace::create_cache_given`]), so a volume that is there has
/// them.
fn finish_found(
    path: &Path,
    remote: &Remote,
    here: Here,
    write: impl FnOnce(&Path, &Remote) -> io::Result<()>,
) -> Result<MadeHere, Refusal> {
    let shown = path.display();
    let file = path.join(crate::remote::REMOTE);
    let done = Ok(((here.identity, here.write_unit), Some(here.id)));
    match other_place(path, remote) {
        Ok(true) => return done,
        Ok(false) => {}
        // Written since the look: a race.
        Err(output) => return Err(Refusal::elsewhere(output)),
    }
    let dir = FsDir::new(path).map_err(|e| Output::error(format_args!("{shown}: {e}")))?;
    // Under the volume's lock, as a create writes it: a serve of DIR
    // started meanwhile holds the lock, and is refused here rather than
    // finding `remote` written under it. No test here holds the lock
    // across this step (S13 of #210's review).
    let _lock = inplace::lock(&dir).map_err(|e| refusal(e, path, &|_| false))?;
    write(path, remote).map_err(|e| {
        Output::error(format_args!(
            "{shown}: its place in object storage could not be written in {} ({e}): it could \
             not be served. The same command writes it",
            file.display()
        ))
    })?;
    done
}

/// Make the `cache` volume of `cloned` in `dir` (`path`), with `labels`
/// present and the id, write unit and bound given, beside the clone's
/// record written before it; its identity and the write unit it was
/// given.
fn make_clone(
    path: &Path,
    dir: FsDir,
    (id, write_unit, bound): ([u8; 16], u32, Option<Bound>),
    cloned: &Cloned,
    labels: &Labels,
) -> Result<([u8; 16], u32), Output> {
    let config = VolumeConfig {
        volume: id,
        size_mib: cloned.size >> 20,
        base: Base::Empty,
        write_unit,
    };
    let given: Vec<(u64, &[u8])> = labels
        .iter()
        .map(|(at, data)| (*at, data.as_slice()))
        .collect();
    inplace::create_cache_bounded(&dir, &config, cloned.base, &given, &beside, bound)
        .map(|made| (made.identity, write_unit))
        .map_err(|e| clone_refusal(e, path))
}

/// What `clone` says when the store did not make its volume in the
/// directory `path`, where this run's record was just put: unlike
/// [`refusal`]'s, these do not say that nothing was done, since the
/// record is there, and they say what takes the clone (#221's review at
/// 48d06c9, D1). The caller adds that the clone is in object storage.
fn clone_refusal(e: OpenError, path: &Path) -> Output {
    let shown = path.display();
    match e {
        OpenError::NotEmpty => Output::error(format_args!(
            "{shown}: this clone's record is in it, and it now holds {} too, which neither a \
             clone nor a create leaves, so no volume was made beside the record. Remove that, \
             and the same command takes the clone and makes its volume",
            stranger(path, &beside)
        )),
        OpenError::Exists => Output::error(format_args!(
            "{shown}: this clone's record is in it, and another run made a volume beside it at \
             the same time: the same command is running into {shown} too. Run it again once \
             that run has ended, and it takes the clone and that run's volume"
        )),
        OpenError::Locked => Output::said(
            Exit::RefusedHeld,
            "",
            &format!(
                "{shown}: this clone's record is in it, and another instance holds its lock: the \
                 same command is running into {shown} too. Run it again once that run has \
                 ended, and it takes the clone and that run's volume"
            ),
        ),
        e => refusal(e, path, &beside),
    }
}

/// Write `manifest` to `path` whole: into `PATH.new` (mode 0600), synced,
/// renamed over `path`, and the directory synced. A file at `path` is
/// replaced.
fn write_manifest(path: &Path, manifest: &[u8]) -> io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt;
    let mut new = path.as_os_str().to_owned();
    new.push(".new");
    let new = std::path::PathBuf::from(new);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&new)?;
    file.write_all(manifest)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&new, path)?;
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    std::fs::File::open(parent)?.sync_all()
}

/// Run `work` in the directory `path`, made first (its last component
/// only, mode 0700) if it is missing. If `work` fails and the directory
/// was made here, what a create leaves in it is removed, by its exact
/// names ([`CREATE_LEFTOVERS`](skyzfs_local::store::CREATE_LEFTOVERS)),
/// and then the directory, where it holds nothing else (`unmake`):
/// a create that fails leaves nothing of a directory it made and
/// nobody else put a file in. A directory that holds another file, a
/// clone's record above all, is left whole, and so is a directory that
/// was there before, with whatever the failed create left in it; the
/// next create or the same clone's command removes or takes that.
pub fn in_directory<T, E: From<Output>>(
    path: &Path,
    work: impl FnOnce(FsDir) -> Result<T, E>,
) -> Result<T, E> {
    use std::os::unix::fs::DirBuilderExt;
    let shown = path.display();
    let made = match std::fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => true,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => false,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(Output::error(format_args!(
                "{shown}: its parent directory does not exist: create makes only the last part"
            ))
            .into())
        }
        Err(e) => return Err(Output::error(format_args!("{shown}: {e}")).into()),
    };
    let result = match FsDir::new(path) {
        Ok(dir) => work(dir),
        Err(e) => Err(Output::error(format_args!("{shown}: {e}")).into()),
    };
    if result.is_err() && made {
        unmake(path);
    }
    result
}

/// Remove a directory this create made, and what a create leaves in
/// it. Under the volume's lock, and only if the directory holds no
/// volume: if another instance has the lock or made a volume here in
/// the meantime, everything is left. The directory itself goes only if
/// it is empty then, so a file of anybody else keeps it.
///
/// A directory that holds any other file is left as it is, and its
/// lock is not taken: its removal would fail anyway, and the run whose
/// file it is may be about to take the lock. A clone refused because
/// another clone's record landed in a directory it made is that case:
/// taking the lock here, however briefly, made the store refuse the
/// winner its volume (#221's review at 48d06c9, D1, seen under load).
/// So is a clone that put its own record in the directory and was then
/// refused: the record and what the create left are this run's, and
/// are left for the same command, which takes the clone and removes
/// them (#227's review, N1).
///
/// A second create that opened the lock file just before it is
/// unlinked here does not get its lock on the removed file: the lock
/// is on the file the name names, or it is not taken
/// (`FsDir::try_lock`). It opens the name again, which makes a new
/// lock file if the directory is still there, and then this
/// `remove_dir` fails and leaves the directory to it; or it finds the
/// directory gone and fails with "no such file".
fn unmake(path: &Path) {
    let Ok(dir) = FsDir::new(path) else {
        return;
    };
    let others = std::fs::read_dir(path).map(|entries| {
        entries.flatten().any(|entry| {
            !skyzfs_local::store::CREATE_LEFTOVERS
                .contains(&entry.file_name().to_string_lossy().as_ref())
        })
    });
    if !matches!(others, Ok(false)) {
        return;
    }
    if let Ok(lock) = inplace::lock(&dir) {
        if !path.join(VOLUME_NAME).exists() {
            let lock_name = skyzfs_local::fs::LOCK_NAME;
            for name in skyzfs_local::store::CREATE_LEFTOVERS {
                if name != lock_name {
                    let _ = std::fs::remove_file(path.join(name));
                }
            }
            // Last, and still held: whoever opens the lock file from
            // here on finds the directory gone or makes its own.
            let _ = std::fs::remove_file(path.join(lock_name));
        }
        drop(lock);
    }
    let _ = std::fs::remove_dir(path);
}

/// The write unit of a new volume in a directory whose file system
/// says `block` for its block size, or why no volume is made there
/// (words that follow the directory's path).
fn write_unit_on(block: io::Result<u64>) -> Result<u32, String> {
    match block {
        Ok(block) => write_unit_for(block).ok_or_else(|| {
            format!(
                "is on a file system with blocks of {block} bytes: a volume's write unit must \
                 be at least the file system's block, and it is a power of two of at most \
                 65536 bytes"
            )
        }),
        Err(e) => Err(format!(
            "is on a file system whose block size could not be read ({e}): whether a write \
             there stays within a volume's write unit cannot be checked"
        )),
    }
}

/// What `create` says, on standard error, about a write unit that is
/// not the system's page size: the volume records the larger unit, and
/// whoever made it should know why. Nothing for the usual
/// case, so that the line `created ...` stays all there is to read.
pub(crate) fn write_unit_note(unit: u32, page: u32) -> Option<String> {
    (unit != page).then(|| {
        format!(
            "the volume's write unit is {unit} bytes, the block size of the directory's file \
             system; this system's pages are {page} bytes"
        )
    })
}

/// Make the volume of `create` in `dir`; its identity and the write
/// unit it was given. With `cache`, a `cache` volume whose base is that
/// commit (test hook `--cache-of-head`), with `bound` where one was
/// asked for and checked. The files `beside` (an encrypted create's,
/// M4.5f step f5) are kept beside the volume, as
/// [`inplace::create_beside`] keeps them.
pub(crate) fn make(
    create: &Create,
    dir: FsDir,
    id: [u8; 16],
    cache: Option<[u8; 32]>,
    bound: Option<Bound>,
    beside: &dyn Fn(&str) -> bool,
) -> Result<([u8; 16], u32), Output> {
    use skyzfs_local::io::Dir as _;
    let shown = create.dir.display();
    let write_unit = write_unit_on(dir.block_size())
        .map_err(|why| Output::error(format_args!("{shown} {why}. Nothing was done")))?;
    let config = VolumeConfig {
        volume: id,
        size_mib: create.size >> 20,
        base: create.base_pattern.map_or(Base::Empty, Base::Pattern),
        write_unit,
    };
    // With --zero-fill the zeros are written inside the creation, under
    // the lock and before the volume file is made, so that no serve can
    // start on the volume while they are written.
    let zero_fill = create.zero_fill && create.base_pattern.is_none();
    let began = std::time::Instant::now();
    let made = if let Some(base) = cache {
        inplace::create_cache_bounded(&dir, &config, base, &[], beside, bound)
    } else {
        inplace::create_beside(&dir, &config, zero_fill, beside)
    };
    match made {
        Ok(made) => {
            if zero_fill {
                eprintln!(
                    "skyzfsd: {shown}: the image written with zeros in {:.1} s",
                    began.elapsed().as_secs_f64()
                );
            }
            Ok((made.identity, write_unit))
        }
        Err(e) => Err(refusal(e, &create.dir, beside)),
    }
}

/// What a clone done says of the staging files left in the directory
/// `path` ([`crate::clone::record::is_left_staging`]): a run of a clone's
/// command killed as it wrote its record leaves one, of this version or
/// the one before (`clone.new`), and nothing removes it, since it may be
/// another run's being written. It is never read. The note names them
/// and says they may be removed (#221's review at 48d06c9, D2 and S6,
/// and the lead's ruling on D2: advice, not a refusal). Only regular
/// files are named: no clone's command leaves anything else, and a
/// directory of such a name is somebody else's, not to be removed on
/// this advice (#227's review, r4797406592). `None` where there are
/// none.
fn staging_left(path: &Path) -> Option<String> {
    let mut left: Vec<String> = std::fs::read_dir(path)
        .ok()?
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| crate::clone::record::is_left_staging(name))
        .collect();
    left.sort_unstable();
    let named = match left.as_slice() {
        [] => return None,
        [one] => format!("{one} was"),
        [first, rest @ ..] => format!("{first} and {} more were", rest.len()),
    };
    Some(format!(
        "{named} left by a clone's command cut off as it wrote its record. It is not read, and \
         may be removed once no clone's command runs into this directory"
    ))
}

/// Whether `name` is one a clone keeps beside its volume, written before
/// it: its record, or a name a record is written under first, which a
/// run killed as it wrote leaves: this version's or the version's before
/// (`clone.new`, #221's review at 48d06c9;
/// [`crate::clone::record::is_left_staging`]). Those are left as they
/// are: one may be another run's, being written.
fn beside(name: &str) -> bool {
    name == CLONE || crate::clone::record::is_left_staging(name)
}

/// What `create` or `clone` says when the store did not make a volume in
/// the directory `path`, where the files `beside` are the caller's.
pub(crate) fn refusal(e: OpenError, path: &Path, beside: &dyn Fn(&str) -> bool) -> Output {
    let shown = path.display();
    match e {
        OpenError::Exists => Output::error(format_args!(
            "{shown} holds a volume already. Nothing was done"
        )),
        OpenError::Volume(VolumeError::Legacy) => Output::error(format_args!(
            "{shown}: {}. Nothing was done",
            VolumeError::Legacy
        )),
        OpenError::NotEmpty => Output::error(format_args!(
            "{shown} holds {}, which is not left by a create: create makes a volume only in a \
             directory that holds nothing else. Nothing was done",
            stranger(path, beside)
        )),
        OpenError::Locked => Output::said(
            Exit::RefusedHeld,
            "",
            &format!("{shown} is in use by another instance. Nothing was done"),
        ),
        e => Output::error(format_args!("creating a volume in {shown}: {e}")),
    }
}

/// The file in `dir` that made the create refuse it, for the message:
/// neither a creation's leftover nor one of the caller's files `beside`.
fn stranger(dir: &Path, beside: &dyn Fn(&str) -> bool) -> String {
    let names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    let mut strangers: Vec<&str> = names
        .iter()
        .map(String::as_str)
        .filter(|name| !skyzfs_local::store::CREATE_LEFTOVERS.contains(name))
        .filter(|name| !beside(name))
        .collect();
    strangers.sort_unstable();
    match strangers.as_slice() {
        [] => "a file".to_owned(),
        [one] => format!("`{one}`"),
        [first, rest @ ..] => format!("`{first}` and {} more", rest.len()),
    }
}

/// What `create` says when the directory it is given carries a failure
/// note of this boot: the note belongs to the directory, not to the
/// volume that was in it, and `create` does not remove it. `None` if
/// there is no such note.
pub fn create_warning(dir: &Path, run_dir: &Path, boot: &[u8; 16]) -> Option<String> {
    let path = records::volume_run_dir(run_dir, dir)
        .ok()?
        .join(records::FAILED);
    let held = match records::read_failure(&path) {
        Ok(None) => return None,
        Ok(Some(stored)) if stored.boot != *boot => return None,
        Ok(Some(stored)) => stored.failure.held,
        Err(_) => Held::Yes,
    };
    let what = match held {
        Held::Yes => "while a client held its device: the new volume is not served before a reboot",
        Held::No => "the new volume is served only with --acknowledge-failure",
        Held::Unknown => {
            "and it is not known whether a client holds its device: the next serve finds out, \
             and the new volume is served only with --acknowledge-failure, if at all"
        }
    };
    Some(format!(
        "warning: a volume in {} failed in this boot, {what} ({} is left as it is)",
        dir.display(),
        path.display()
    ))
}

/// `cuts`, `publish`, `publish-progress`, `withdraw` and `look`: send `ask`'s
/// request to the channel of the daemon that serves its volume, through
/// `asker` (`control::ask` with [`crate::control::ASK_LIMIT`]), and print
/// the answer's line. A publish's manifest is read from its file first,
/// and one over `MANIFEST_MAX` is not sent. Exit 0 for an answer, 1 for a
/// refusal or no answer: either way the request was not carried out (the
/// line printed says which refusal).
pub fn ask(ask: &Ask, asker: impl FnOnce(&Path, &Request, &[u8]) -> io::Result<Reply>) -> Output {
    use skyzfs_upload::publish::MANIFEST_MAX;
    let socket = match records::volume_run_dir(&ask.volume.run_dir, &ask.volume.dir) {
        Ok(dir) => dir.join(crate::control::SOCKET),
        Err(e) => return Output::error(format!("{}: {e}", ask.volume.dir.display())),
    };
    let mut request = ask.request.clone();
    let mut manifest = Vec::new();
    if let (Request::Publish(publish), Some(path)) = (&mut request, &ask.manifest) {
        let read = std::fs::File::open(path).and_then(|file| {
            let mut bytes = Vec::new();
            io::Read::read_to_end(
                &mut io::Read::take(file, MANIFEST_MAX as u64 + 1),
                &mut bytes,
            )
            .map(|_| bytes)
        });
        manifest = match read {
            Ok(bytes) if bytes.len() > MANIFEST_MAX => {
                return Output::error(format!(
                    "the manifest {} is over {MANIFEST_MAX} bytes",
                    path.display()
                ))
            }
            Ok(bytes) => bytes,
            Err(e) => return Output::error(format!("the manifest {}: {e}", path.display())),
        };
        publish.manifest = manifest.len();
    }
    match asker(&socket, &request, &manifest) {
        // `read`'s bytes go to its file, and its line is printed.
        Ok(reply @ Reply::Data(_)) => match &ask.out {
            Some(out) => match std::fs::write(out, reply.payload()) {
                Ok(()) => Output {
                    exit: Exit::Done,
                    out: format!("{}\n", reply.line()),
                    err: String::new(),
                },
                Err(e) => Output::error(format!("writing {}: {e}", out.display())),
            },
            None => Output::error("bytes were read and there is no file to write them to"),
        },
        // A `read` answered with neither its bytes nor a refusal (a
        // daemon that misbehaves) writes no file and does not end well.
        Ok(reply) if ask.out.is_some() && !reply.refused() => Output::error(format!(
            "the daemon answered `{}`, not the bytes asked for",
            reply.line()
        )),
        Ok(reply) => Output {
            exit: if reply.refused() {
                Exit::Error
            } else {
                Exit::Done
            },
            out: format!("{}\n", reply.line()),
            err: String::new(),
        },
        Err(e) => Output::error(format!(
            "no answer from the daemon's channel {}: {e} (is the volume served, by a daemon \
             of M2.5 or later?)",
            socket.display()
        )),
    }
}

#[cfg(test)]
mod tests;
