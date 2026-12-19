//! The cleanup record of a restore or a browse, and its undo (work
//! package M3.5b; M3 notes N5(b), and the lead's rulings on its plan).
//!
//! # The record
//!
//! One file, [`RECORD`] in the work directory. Its bytes are the magic
//! [`MAGIC`], the version [`VERSION`] (u16, little endian), flags (u16,
//! zero), the body's length (u32), the body (postcard, [`Record`]) and
//! the BLAKE3 hash of everything before it. It is written as a file
//! beside it, synced, renamed over it, and the directory synced, as the
//! agent's own record is ([`crate::record`]): a crash leaves the old
//! record or the new one.
//!
//! It names what the restore makes and nothing else: the snapshot, the
//! clone's name and its source, the object storage's endpoint and
//! bucket, the pool's name here, the pool's new GUID (drawn before
//! anything is made, so that the record holds it before the GUID tool
//! writes it) and the log device. Its state moves four times, each
//! written and synced before the act it names (the second, right after
//! the act whose end it records):
//!
//! 1. [`State::Begun`], before `skyzfsd clone`: from here something may
//!    be made, in the work directory or on the node.
//! 2. [`State::Cloned`], once `skyzfsd clone` has ended 0 and before
//!    anything else: from here the clone in object storage is the run's
//!    own. Before it the record does not say so, and the clone is never
//!    deleted by it: a clone of the record's name may be another's (a
//!    restore into another work directory whose serve has stopped,
//!    which `skyzfsd clone` refuses to take), and N5 has the agent never
//!    delete a volume someone has. So a kill between the end of `skyzfsd
//!    clone` and this record, or a `skyzfsd clone` that fails after it
//!    wrote something, leaves the clone in object storage: a clone
//!    leaked, never one deleted that was not the run's. A rerun into
//!    the same work directory makes a clone the kill left again
//!    (`skyzfsd clone` takes a name never served) and records it.
//! 3. [`State::LogAdd`], before `zpool add POOL log DEVICE` (a restore
//!    only): from here the log device may hold a label of the pool.
//! 4. [`State::Done`], before the mount step: what a kill leaves from
//!    here is never undone (the lead's ruling on Q2 of the plan).
//!
//! A restore that ends with an error, in any step and the mount step
//! too, is undone at once in the same process ([`undo`]), except under
//! the test hook `--keep-on-failure`. A restore or browse that starts
//! and finds a record of [`State::Begun`] or [`State::LogAdd`] (one that
//! was killed) undoes it first, then starts anew. One that finds a
//! record of [`State::Done`], or a record that does not read, is refused
//! and makes nothing: a person decides ([`super::system::cleanup`]).
//! Under the test hook `--undo-done`, one of [`State::Done`] is undone
//! as the others are: the kill rig's control for a run killed after
//! its `done` record.
//!
//! # The undo
//!
//! By the record and nothing else, in this order, each step a no-op
//! where there is nothing left to do, so that an undo cut off anywhere
//! (a kill) is finished by the next ([`undo`]):
//!
//! 1. The imported pool whose GUID is the record's, under any name: what
//!    of it is mounted is unmounted, the deepest first, then the pool is
//!    exported (`zpool export`, without `-f`). A pool of the record's
//!    name and another GUID is not touched.
//! 2. Where the record reached [`State::LogAdd`]: the log device's
//!    labels are cleared (`zpool labelclear -f`) only where one of them
//!    names the record's GUID, as the agent's own label reader reads
//!    them. So a kill between the add and the next record is covered,
//!    and no other pool's label is ever cleared.
//! 3. The `skyzfsd serve` of the work directory's volume is stopped
//!    (`SIGTERM`, which lets its lease go), and the volume's lock must
//!    then be free: a process that still holds it ends the undo with an
//!    error, and nothing in the work directory is removed.
//! 4. The work directory is emptied but for the record and its lock.
//! 5. Where the record reached [`State::Cloned`]: the clone is deleted
//!    in object storage (`skyzfsd delete --clone`, which releases its
//!    pins on the source). Before it, the clone is not touched.
//! 6. The record is removed.
//!
//! The record is kept until the clone is deleted: removed before, a kill
//! between the two would leave a clone that no record names (a reading
//! of the plan's "remove WORK contents, then delete --clone", which put
//! the record among the contents).
//!
//! # The lock
//!
//! The file [`LOCK`] in the work directory is locked for the whole of a
//! restore, a browse or an undo: a second agent given the same work
//! directory is refused, and does not undo a restore that is still
//! running.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::run::Error;
use crate::fs::Fs;

/// The record's file in the work directory.
pub const RECORD: &str = "restore";

/// The lock's file in the work directory.
pub const LOCK: &str = "restore.lock";

/// The record's magic.
pub const MAGIC: [u8; 4] = *b"SZRU";

/// The record's version: 2 since [`State::Cloned`], which moved the
/// later states' numbers in the body, so that a record of version 1
/// does not read (one of `done` would read as `log-add` and be undone).
pub const VERSION: u16 = 2;

const HEAD: usize = 4 + 2 + 2 + 4;
const SUM: usize = 32;

/// What the record is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    /// `skyzfs-agent restore`.
    Restore,
    /// `skyzfs-agent browse`.
    Browse,
}

/// How far the restore has come ([module docs](self)).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum State {
    /// Before `skyzfsd clone`.
    Begun,
    /// After `skyzfsd clone` ended 0: the clone is the run's own.
    Cloned,
    /// Before `zpool add POOL log DEVICE`.
    LogAdd,
    /// Before the mount step.
    Done,
}

/// The cleanup record ([module docs](self)).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// A restore or a browse.
    pub kind: Kind,
    /// How far it has come.
    pub state: State,
    /// The snapshot `t`, as published (`snap/t`).
    pub snapshot: String,
    /// The clone's name in object storage.
    pub clone: String,
    /// The volume that published the snapshot.
    pub source: String,
    /// The object storage's endpoint.
    pub endpoint: String,
    /// The bucket.
    pub bucket: String,
    /// The pool's name here.
    pub pool: String,
    /// The pool's new GUID.
    pub guid: u64,
    /// The log device a restore adds.
    pub log: Option<String>,
}

/// What `state` is called in the output and the text.
pub fn state_word(state: State) -> &'static str {
    match state {
        State::Begun => "begun",
        State::Cloned => "cloned",
        State::LogAdd => "log-add",
        State::Done => "done",
    }
}

impl Record {
    /// The record's bytes ([module docs](self)).
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let body = postcard::to_allocvec(self).map_err(|e| e.to_string())?;
        let len = u32::try_from(body.len()).map_err(|_| "a body over 4 GiB".to_string())?;
        let mut bytes = Vec::with_capacity(HEAD + body.len() + SUM);
        bytes.extend_from_slice(&MAGIC);
        bytes.extend_from_slice(&VERSION.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&len.to_le_bytes());
        bytes.extend_from_slice(&body);
        let sum = blake3::hash(&bytes);
        bytes.extend_from_slice(sum.as_bytes());
        Ok(bytes)
    }

    /// The record in `bytes`, or why it is not read.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < HEAD + SUM {
            return Err(format!("{} bytes, too short for a record", bytes.len()));
        }
        let (head, rest) = bytes.split_at(HEAD);
        if head[..4] != MAGIC {
            return Err("not a restore's record (its magic)".into());
        }
        let version = u16::from_le_bytes([head[4], head[5]]);
        if version != VERSION {
            return Err(format!("a record of version {version}, not {VERSION}"));
        }
        let flags = u16::from_le_bytes([head[6], head[7]]);
        if flags != 0 {
            return Err(format!("flags {flags:#x}, not 0"));
        }
        let said = u32::from_le_bytes([head[8], head[9], head[10], head[11]]);
        let is = rest.len() - SUM;
        if u64::from(said) != is as u64 {
            return Err(format!("a body of {is} bytes where the head says {said}"));
        }
        if blake3::hash(&bytes[..HEAD + is]).as_bytes() != &rest[is..] {
            return Err("its hash does not match".into());
        }
        let (record, left): (Record, &[u8]) =
            postcard::take_from_bytes(&rest[..is]).map_err(|e| e.to_string())?;
        if !left.is_empty() {
            return Err(format!("{} bytes after the body", left.len()));
        }
        if record.guid == 0 {
            return Err("a GUID of 0".into());
        }
        if record.kind == Kind::Browse && (record.log.is_some() || record.state == State::LogAdd) {
            return Err("a browse's record with a log".into());
        }
        Ok(record)
    }
}

/// What the work directory holds of a record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// No record.
    Absent,
    /// A record that reads.
    Present(Record),
    /// A file of the record's name that does not read as one, and why.
    Corrupt(String),
}

/// The record in `work`, as [`Found`].
pub fn load(fs: &impl Fs, work: &Path) -> io::Result<Found> {
    match fs.read(&work.join(RECORD)) {
        Ok(bytes) => Ok(match Record::decode(&bytes) {
            Ok(record) => Found::Present(record),
            Err(why) => Found::Corrupt(why),
        }),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Found::Absent),
        Err(e) => Err(e),
    }
}

/// Put `record` in `work` in one step: written beside it, synced,
/// renamed over it, and the directory synced.
pub fn save(fs: &impl Fs, work: &Path, record: &Record) -> io::Result<()> {
    let bytes = record.encode().map_err(io::Error::other)?;
    crate::record::replace(fs, work, RECORD, &bytes)
}

/// Remove the record from `work`, and sync the directory; none there
/// is no error.
pub fn remove(fs: &impl Fs, work: &Path) -> io::Result<()> {
    match fs.unlink(&work.join(RECORD)) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    fs.sync_dir(work)
}

/// What the undo runs on the machine ([module docs](self)).
pub trait Undo {
    /// Write one line of the output.
    fn emit(&mut self, line: &str);
    /// The test hook: a point of the undo is reached ([`POINTS`]).
    fn reached(&mut self, point: &str);
    /// Every imported pool: its name and its GUID.
    fn pools(&mut self) -> Result<Vec<(String, u64)>, Error>;
    /// The pool's datasets and snapshots that are mounted: `(source,
    /// place)`, the deepest place first.
    fn mounted(&mut self, pool: &str) -> Result<Vec<(String, String)>, Error>;
    /// `zfs unmount DATASET`, or `umount PLACE` of a snapshot's mount.
    fn unmount(&mut self, source: &str, place: &str) -> Result<(), Error>;
    /// `zpool export POOL`.
    fn export(&mut self, pool: &str) -> Result<(), Error>;
    /// Whether a label of `device` names the pool `guid`: `false` where
    /// the device is not there or holds no label that reads.
    fn labelled(&mut self, device: &str, guid: u64) -> Result<bool, Error>;
    /// `zpool labelclear -f DEVICE`.
    fn labelclear(&mut self, device: &str) -> Result<(), Error>;
    /// Stop the `skyzfsd serve` of the work directory's volume, if one
    /// runs, and check that nothing holds the volume's lock after it:
    /// the pids stopped.
    fn stop_serve(&mut self) -> Result<Vec<u32>, Error>;
    /// Remove every entry of the work directory but the record and the
    /// lock: their names.
    fn clear_work(&mut self) -> Result<Vec<String>, Error>;
    /// `skyzfsd delete --clone` of the record's clone: `true` where it
    /// deleted something, `false` where nothing was left.
    fn delete_clone(&mut self, record: &Record) -> Result<bool, Error>;
    /// Remove the record ([`remove`]).
    fn remove_record(&mut self) -> Result<(), Error>;
    /// The record in the work directory ([`load`]).
    fn load_record(&mut self) -> Result<Found, Error>;
}

/// The undo's points, in order, for the test hook `--kill-at`: each is
/// reached after its step, whether it had anything to do or not.
pub const POINTS: [&str; 7] = [
    "undo:unmount",
    "undo:export",
    "undo:labelclear",
    "undo:serve",
    "undo:work",
    "undo:delete",
    "undo:record",
];

/// One word of a line: no white space inside, `-` for none.
fn word(s: &str) -> String {
    if s.is_empty() {
        "-".to_string()
    } else {
        s.split_whitespace().collect::<Vec<_>>().join("_")
    }
}

fn line<U: Undo + ?Sized>(u: &mut U, key: &str, values: &[String]) {
    let mut out = format!("undo {key}");
    for v in values {
        out.push(' ');
        out.push_str(&word(v));
    }
    u.emit(&out);
}

/// Undo what `record` names ([module docs](self)). Each step is done
/// only where something is left of it, so the undo may run again after
/// it was cut off. The output, one line a step: `undo unmount SOURCE
/// PLACE` for each mount, `undo export POOL`, `undo labelclear DEVICE`,
/// `undo serve N PID...`, `undo work N NAME...`, `undo clone
/// deleted|gone` (where the record reached [`State::Cloned`]; none
/// before), `undo record`.
pub fn undo<U: Undo + ?Sized>(u: &mut U, record: &Record) -> Result<(), Error> {
    let ours: Vec<String> = u
        .pools()?
        .into_iter()
        .filter(|(_, guid)| *guid == record.guid)
        .map(|(name, _)| name)
        .collect();
    for pool in &ours {
        for (source, place) in u.mounted(pool)? {
            u.unmount(&source, &place)?;
            line(u, "unmount", &[source, place]);
        }
    }
    u.reached("undo:unmount");
    for pool in &ours {
        u.export(pool)?;
        line(u, "export", std::slice::from_ref(pool));
    }
    u.reached("undo:export");
    if record.state >= State::LogAdd {
        if let Some(log) = &record.log {
            if u.labelled(log, record.guid)? {
                u.labelclear(log)?;
                line(u, "labelclear", std::slice::from_ref(log));
            }
        }
    }
    u.reached("undo:labelclear");
    let pids = u.stop_serve()?;
    line(
        u,
        "serve",
        &std::iter::once(pids.len().to_string())
            .chain(pids.iter().map(u32::to_string))
            .collect::<Vec<_>>(),
    );
    u.reached("undo:serve");
    let removed = u.clear_work()?;
    line(
        u,
        "work",
        &std::iter::once(removed.len().to_string())
            .chain(removed)
            .collect::<Vec<_>>(),
    );
    u.reached("undo:work");
    if record.state >= State::Cloned {
        let deleted = u.delete_clone(record)?;
        let said = if deleted { "deleted" } else { "gone" };
        line(u, "clone", &[said.to_string()]);
    }
    u.reached("undo:delete");
    u.remove_record()?;
    line(u, "record", &[]);
    u.reached("undo:record");
    Ok(())
}

/// What a restore or browse does with the record it finds at its start
/// ([module docs](self)): none, nothing; one of [`State::Begun`],
/// [`State::Cloned`] or [`State::LogAdd`] is undone, and the run starts
/// anew once the undo has ended; one of [`State::Done`], or one that does not read, is a
/// refusal, with what a person does ([`cleanup_of`]). The line `undo
/// found KIND STATE` comes before the undo's.
///
/// `undo_done` is the test hook `--undo-done`: a record of
/// [`State::Done`] is undone as one of a run cut off before its mount
/// step is. It is the kill rig's control: a run killed after it wrote
/// `done`, then a run with the hook, must end as a first run does.
pub fn before<U: Undo + ?Sized>(
    u: &mut U,
    skyzfsd: &str,
    work: &Path,
    undo_done: bool,
) -> Result<(), Error> {
    match u.load_record()? {
        Found::Absent => Ok(()),
        Found::Present(r) if r.state < State::Done || undo_done => {
            line(
                u,
                "found",
                &[
                    kind_word(r.kind).to_string(),
                    state_word(r.state).to_string(),
                ],
            );
            undo(u, &r).map_err(|e| {
                let why = format!(
                    "the work directory held the record of a {} that was cut off ({}), and \
                     its undo failed: {e}. {}",
                    kind_word(r.kind),
                    state_word(r.state),
                    cleanup_of(&r, skyzfsd, work)
                );
                match e {
                    // `skyzfsd delete --clone`'s 19: this run's key does
                    // not open the earlier run's clone (M4.5f9; the
                    // review of #363). Passed through as 19, saying what
                    // is kept.
                    Error::DoesNotOpen(_) => Error::DoesNotOpen(format!(
                        "{why} The clone {} of the earlier {} is kept, and so is its record: \
                         its delete needs the passphrase it was made with",
                        r.clone,
                        kind_word(r.kind)
                    )),
                    _ => Error::Failed(why),
                }
            })
        }
        Found::Present(r) => Err(Error::Refused(format!(
            "the work directory holds the record of a {} of snap/{} into the pool {} that \
             reached its mount step: what it left is not undone by the agent. {}",
            kind_word(r.kind),
            r.snapshot,
            r.pool,
            cleanup_of(&r, skyzfsd, work)
        ))),
        Found::Corrupt(why) => Err(Error::Refused(format!(
            "the work directory holds a record ({}/{RECORD}) that does not read: {why}. \
             Nothing is undone; {}",
            work.display(),
            super::system::cleanup(work, None, None)
        ))),
    }
}

/// How a run that ended with an error ended for what it made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum After {
    /// It made nothing that a record names: nothing to undo.
    Nothing,
    /// What the record named is undone, and the record is removed.
    Undone,
    /// What it made is left, and why, with what a person does.
    Left(String),
}

/// After a run that ended with an error, in any step: undo what the
/// record names, unless `keep` (the test hook `--keep-on-failure`). The
/// lead's ruling on Q2 of the plan: a failure inside the mount step
/// is undone too; only a kill after the record reached [`State::Done`]
/// is not.
pub fn after<U: Undo + ?Sized>(u: &mut U, keep: bool, skyzfsd: &str, work: &Path) -> After {
    let record = match u.load_record() {
        Ok(Found::Absent) => return After::Nothing,
        Ok(Found::Present(r)) => r,
        Ok(Found::Corrupt(why)) => {
            return After::Left(format!(
                "its record ({}/{RECORD}) does not read: {why}. {}",
                work.display(),
                super::system::cleanup(work, None, None)
            ))
        }
        Err(e) => {
            return After::Left(format!(
                "its record could not be read: {e}. {}",
                super::system::cleanup(work, None, None)
            ))
        }
    };
    if keep {
        u.emit("undo kept");
        return After::Left(format!(
            "the test hook --keep-on-failure keeps what it made. {}",
            cleanup_of(&record, skyzfsd, work)
        ));
    }
    match undo(u, &record) {
        Ok(()) => After::Undone,
        Err(e) => After::Left(format!(
            "its undo failed: {e}. {}",
            cleanup_of(&record, skyzfsd, work)
        )),
    }
}

/// What `kind` is called in the output and the text.
pub fn kind_word(kind: Kind) -> &'static str {
    match kind {
        Kind::Restore => "restore",
        Kind::Browse => "browse",
    }
}

/// What a person does to undo what `record` names by hand, in the
/// undo's order ([module docs](self)), or to have the agent do it: a
/// record that is not [`State::Done`] is undone by the next restore or
/// browse given the work directory. The clone is named to be deleted
/// only where the record reached [`State::Cloned`]: before it, the
/// clone of the record's name may be another's.
pub fn cleanup_of(record: &Record, skyzfsd: &str, work: &Path) -> String {
    let w = work.display();
    let pool = &record.pool;
    let guid = record.guid;
    let labels = match (&record.log, record.state >= State::LogAdd) {
        (Some(l), true) => format!(
            " Then, only where a label of {l} names the pool GUID {guid} (zdb -l {l}), \
             clear its labels (zpool labelclear -f {l}), or a retry's zpool add refuses it."
        ),
        _ => String::new(),
    };
    let clone = if record.state >= State::Cloned {
        format!(
            " Then delete the clone in object storage, which lets its pins on {} go: {skyzfsd} \
             delete --clone --endpoint {} --bucket {} --volume {} --from {}.",
            record.source, record.endpoint, record.bucket, record.clone, record.source
        )
    } else {
        format!(
            " The record does not say that this {} made the clone {} in object storage: a \
             clone of that name may be another's, so it is not deleted from here.",
            kind_word(record.kind),
            record.clone
        )
    };
    format!(
        "To clean up by hand: unmount what is mounted of the pool whose GUID is {guid} (named \
         {pool} here; zpool list -H -o name,guid), the deepest first, and export it (zpool \
         export {pool}).{labels} Stop the clone's server, whose pid is in {w}/serve.pid \
         (kill PID, which lets its lease go), and remove everything in {w} but {LOCK} and \
         {RECORD}.{clone} Remove {w}/{RECORD} last"
    )
}
