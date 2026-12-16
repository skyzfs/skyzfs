//! What the agent asks of ZFS (the plan of M2.6, §1 and §6), as a trait
//! so that the engine runs on a fake pool in its tests and on `zfs` and
//! `zpool` in the program (M2.6c), and the premise: whether a pool's
//! layout and state allow a publish.
//!
//! # The premise
//!
//! A cut is a complete pool only where the volume holds the whole pool
//! (design §5.2): the pool is one plain data device, this volume, with
//! its log device. So a publish is refused unless:
//!
//! - the data class is exactly one top-level vdev, a leaf disk whose
//!   device is the volume's (its device number, `st_rdev`, is the one
//!   of the daemon's `/dev/ublkbN`);
//! - there is no special or dedup vdev;
//! - no resilver or rebuild is under way, and `zpool status` shows no
//!   `remove:` line: no vdev is being removed or was ever removed (the
//!   lead's L4 on #147; `zpool status` never shows an indirect vdev);
//! - the pool and the leaf are the ones the agent enrolled, where it
//!   has enrolled one (the lead's Q4);
//! - `multihost=off`, there is no checkpoint, the pool is not read-only,
//!   and `zfs_nocacheflush` is 0;
//! - a write the volume's daemon holds for space cannot end the node
//!   ([`holds_safe`]; M3 notes, "M3.8: design note", item 1, point 7):
//!   `zfs_deadman_failmode` is `wait` and `kernel.hung_task_panic` is
//!   not set. The daemon holds such a write without limit (N3), so the
//!   agent works on no volume of a module that would panic or fail it.
//!
//! Log, cache and spare devices are allowed (the lead's Q3): the log is
//! not in a cut (design D2), and a cache or a spare not in use holds
//! none of the pool's blocks. A spare in use is a `spare` vdev in the
//! data class, and is refused. A change of the layout that breaks the
//! premise while a publish is under way gives it up (the planner's
//! `Premise`), withdrawing a request that pends.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::manifest::{self, Kind};
use crate::record::{Enrolled, Member};

/// The tag of the agent's hold on a snapshot it publishes (the lead's
/// Q7).
pub const HOLD_TAG: &str = "skyzfs-publish";

/// A pool's vdevs, as `zpool status -P` shows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    /// The top-level vdevs of the data class.
    pub data: Vec<Vdev>,
    /// The top-level vdevs of the special class.
    pub special: usize,
    /// The top-level vdevs of the dedup class.
    pub dedup: usize,
    /// The log, cache and spare devices: allowed, counted for reports.
    pub other: usize,
    /// A resilver, rebuild or removal under way, in words; `None` where
    /// there is none.
    pub busy: Option<String>,
    /// The `remove:` line of a vdev removal, under way or done; `None`
    /// where there is none.
    pub removed: Option<String>,
}

/// A vdev.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vdev {
    /// Its kind.
    pub kind: VdevKind,
    /// Its GUID.
    pub guid: u64,
    /// A leaf's device number (`st_rdev` of its path), where it could be
    /// read; `None` for an interior vdev.
    pub rdev: Option<u64>,
    /// An interior vdev's children.
    pub children: Vec<Vdev>,
}

/// The kinds of vdev the premise tells apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VdevKind {
    /// A leaf on a block device.
    Disk,
    /// A leaf on a file.
    File,
    /// A mirror.
    Mirror,
    /// A raidz group.
    Raidz,
    /// A dRAID group.
    Draid,
    /// A leaf being replaced, with its replacement.
    Replacing,
    /// A spare in use, with the leaf it stands in for.
    Spare,
    /// What a removed vdev leaves.
    Indirect,
    /// Another kind, by its name.
    Other(String),
}

/// A pool's properties that the premise and the planner read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Props {
    /// `guid`.
    pub guid: u64,
    /// `load_guid`: changes at each import (the plan's rule (L)).
    pub load_guid: u64,
    /// `multihost=on`.
    pub multihost: bool,
    /// Whether the pool has a checkpoint.
    pub checkpoint: bool,
    /// `readonly=on`.
    pub readonly: bool,
}

/// Why a pool is refused a publish ([module docs](self)).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The data class is not one leaf disk.
    Layout(String),
    /// The leaf is not the volume's device.
    Device {
        /// The leaf's device number, if read.
        leaf: Option<u64>,
        /// The volume's.
        volume: u64,
    },
    /// A special or dedup vdev.
    Class,
    /// A resilver, rebuild or removal under way.
    Busy(String),
    /// A vdev removed, or being removed (its `remove:` line).
    Removed(String),
    /// Another pool or leaf than the one enrolled.
    Enrolled,
    /// `multihost=on`.
    Multihost,
    /// A checkpoint.
    Checkpoint,
    /// Read-only.
    Readonly,
    /// `zfs_nocacheflush` is set.
    Nocacheflush,
    /// `zfs_deadman_failmode` is not `wait`: this value, `panic` and
    /// `continue` among them.
    Failmode(String),
    /// `kernel.hung_task_panic` is set.
    HungTaskPanic,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Layout(what) => write!(f, "the data class is not one leaf disk: {what}"),
            Refusal::Device { leaf, volume } => match leaf {
                Some(leaf) => write!(f, "the leaf is device {leaf:#x}, the volume {volume:#x}"),
                None => write!(f, "the leaf's device could not be read"),
            },
            Refusal::Class => write!(f, "the pool has a special or dedup vdev"),
            Refusal::Busy(what) => write!(f, "{what}"),
            Refusal::Removed(what) => write!(f, "a vdev was removed: {what}"),
            Refusal::Enrolled => write!(f, "not the pool and leaf the agent enrolled"),
            Refusal::Multihost => write!(f, "multihost is on"),
            Refusal::Checkpoint => write!(f, "the pool has a checkpoint"),
            Refusal::Readonly => write!(f, "the pool is read-only"),
            Refusal::Nocacheflush => write!(f, "zfs_nocacheflush is set"),
            Refusal::Failmode(mode) => {
                write!(
                f,
                "zfs_deadman_failmode is `{mode}`, not `wait`: a write the volume's daemon holds \
                 for space would {} the node's pool; set it to `wait`",
                if mode == "panic" { "panic the node with" } else { "fail" }
            )
            }
            Refusal::HungTaskPanic => write!(
                f,
                "kernel.hung_task_panic is set: a write the volume's daemon holds for space \
                 would panic the node after the kernel's hung-task time-out; set it to 0"
            ),
        }
    }
}

/// The premise ([module docs](self)) for `pool` on the volume whose
/// device number is `device`. The leaf's GUID where it holds, for the
/// enrolment.
pub fn premise(
    layout: &Layout,
    props: &Props,
    nocacheflush: bool,
    device: u64,
    pool: &str,
    enrolled: Option<&Enrolled>,
) -> Result<u64, Refusal> {
    let leaf = match layout.data.as_slice() {
        [leaf] => leaf,
        data => return Err(Refusal::Layout(format!("{} top-level vdevs", data.len()))),
    };
    if leaf.kind != VdevKind::Disk || !leaf.children.is_empty() {
        return Err(Refusal::Layout(format!("a {:?} vdev", leaf.kind)));
    }
    if leaf.rdev != Some(device) {
        return Err(Refusal::Device {
            leaf: leaf.rdev,
            volume: device,
        });
    }
    if layout.special > 0 || layout.dedup > 0 {
        return Err(Refusal::Class);
    }
    if let Some(what) = &layout.busy {
        return Err(Refusal::Busy(what.clone()));
    }
    if let Some(what) = &layout.removed {
        return Err(Refusal::Removed(what.clone()));
    }
    if let Some(enrolled) = enrolled {
        if enrolled.pool != pool
            || enrolled.pool_guid != props.guid
            || enrolled.leaf_guid != leaf.guid
        {
            return Err(Refusal::Enrolled);
        }
    }
    if props.multihost {
        return Err(Refusal::Multihost);
    }
    if props.checkpoint {
        return Err(Refusal::Checkpoint);
    }
    if props.readonly {
        return Err(Refusal::Readonly);
    }
    if nocacheflush {
        return Err(Refusal::Nocacheflush);
    }
    Ok(leaf.guid)
}

/// Whether a write the volume's daemon holds for space, without limit
/// (M3.8; N3), is safe on this node (M3 notes, "M3.8: design note",
/// item 1, point 7, as the ruling of M3.8a widened N3's item 3): ZFS's
/// `zfs_deadman_failmode` (`failmode`, as read, with its new line) is
/// `wait`, which only reports slow I/O, and not `panic`, which ends the
/// node, nor `continue`, which M3.8a saw fail writes and degrade the
/// pool; and the kernel's `hung_task_panic` is not set, which would end
/// the node at the hung-task time-out. The failmode is said first where
/// both refuse.
pub fn holds_safe(failmode: &str, hung_task_panic: bool) -> Result<(), Refusal> {
    let mode = failmode.trim();
    if mode != "wait" {
        return Err(Refusal::Failmode(mode.to_owned()));
    }
    if hung_task_panic {
        return Err(Refusal::HungTaskPanic);
    }
    Ok(())
}

/// A file system or volume of the pool, as the manifest's read gives it
/// ([`Zfs::datasets`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dataset {
    /// Its name.
    pub name: String,
    /// A file system or a volume.
    pub kind: Kind,
    /// Its GUID.
    pub guid: u64,
    /// Its `createtxg`.
    pub createtxg: u64,
    /// Its properties set locally, as they are when read: ZFS keeps on a
    /// snapshot only the properties set on the snapshot itself, and reads
    /// any other through its dataset (`dsl_prop_get_ds`).
    pub local: BTreeMap<String, Vec<u8>>,
    /// Its `@t`, where it exists.
    pub at: Option<Snap>,
}

/// A member's `@t`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Snap {
    /// Its GUID.
    pub guid: u64,
    /// Its `createtxg`.
    pub createtxg: u64,
}

/// A take's snapshots as read after it, whole: what the manifest holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    /// `createtxg` of `pool@t`.
    pub createtxg: u64,
    /// Each member: the pool's root, then its descendants.
    pub members: Vec<manifest::Member>,
}

/// What [`taken`] finds of `pool@t`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Taken {
    /// `pool@t` does not exist.
    Absent,
    /// `pool@t` exists, and its members are not one take of the pool:
    /// the names of the datasets that break it (an `@t` of another group,
    /// or none on a dataset created in the take's group or before), in
    /// the order read, or the pool's own name where its root was not read.
    NotWhole(Vec<String>),
    /// One take of the pool: its manifest's content.
    Whole(Program),
}

/// Whether `datasets` (the pool's, read after a take of `@t`) hold one
/// take of the pool (design §6.2; the lead's rule for an `EEXIST` at the
/// take, M2.6c-2b):
///
/// - every member's `@t` has the `createtxg` of `pool@t`;
/// - every dataset created in that group or before has an `@t`.
///
/// A dataset created after that group has none and is not a member. One
/// created in the take's own group after `zfs snapshot -r` listed the
/// pool's datasets, or before its group (a race of a few milliseconds),
/// has none either, and is read as not whole: the conservative reading
/// (the lead's, M2.6c-2b), which costs a take under another name. So is
/// a dataset that `zfs snapshot -r` skips (libzfs skips one that is
/// inconsistent, a full `zfs receive` into it under way or interrupted,
/// with its children; D1 of #153's review): it is not exempted, and a
/// pool that holds one fails visibly, given up as
/// [`crate::record::Why::NotWhole`] (the lead's ruling).
pub fn taken(datasets: &[Dataset], pool: &str) -> Taken {
    let Some(root) = datasets.iter().find(|d| d.name == pool) else {
        return Taken::NotWhole(vec![pool.to_string()]);
    };
    let Some(root_at) = root.at else {
        return Taken::Absent;
    };
    let group = root_at.createtxg;
    let mut members = Vec::new();
    let mut breaking = Vec::new();
    for dataset in datasets {
        match dataset.at {
            Some(at) if at.createtxg != group => breaking.push(dataset.name.clone()),
            Some(at) => members.push(manifest::Member {
                name: dataset.name.clone(),
                kind: dataset.kind,
                guid: dataset.guid,
                snapshot_guid: at.guid,
                local: dataset.local.clone(),
            }),
            None if dataset.createtxg <= group => breaking.push(dataset.name.clone()),
            None => {}
        }
    }
    if !breaking.is_empty() {
        return Taken::NotWhole(breaking);
    }
    members.sort_by(|a, b| (a.name != pool, &a.name).cmp(&(b.name != pool, &b.name)));
    Taken::Whole(Program {
        createtxg: group,
        members,
    })
}

/// Where the agent's hold is on a publish's snapshot ([`Zfs::held`]).
///
/// The planner holds again unless it is [`Held::All`], and releases
/// wherever it is not [`Held::No`]: a hold on some members only (a
/// person released the others, or a member's `@t` came after the hold)
/// is released when the publish ends, as a whole one is (TL-F1 of
/// #147's review).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// No member's `@t` has the tag.
    No,
    /// Some members' `@t` have it and others not, or `pool@t` does not
    /// exist and some descendant's `@t` has it (a person released
    /// `pool@t` and destroyed it alone: FL-F1 of #147's review).
    Part,
    /// Every member's `@t` has it.
    All,
}

/// Why ZFS did not do what was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZfsError {
    /// The pool is not imported: the command's words, which said so,
    /// where `zpool list` does not list the pool it acts on.
    NoPool(String),
    /// The snapshot does not exist.
    NoSnapshot,
    /// A member's `@t` exists already: `zfs snapshot -r` took nothing.
    Exists,
    /// A dataset or snapshot the command read was not there while its
    /// pool is (it said `no such pool` or `no such pool or dataset`,
    /// and `zpool list` lists the pool): one destroyed as it was read.
    /// The command's words and message.
    Vanished(String),
    /// The command did not run to its end, so what it did is not known:
    /// the host did not start it (it could not, or
    /// [`crate::host::STUCK_MAX`] commands left running past their
    /// limits held it back), or it was killed at its limit, or given up
    /// before it as [`Zfs::reopen`] gives up a reopen on a pool that
    /// reads SUSPENDED. The command's
    /// words and why. Not ZFS's answer: retention tries such a destroy
    /// again and does not take it for a failed one (the lead's ruling on
    /// decision 4 of #179's review).
    NotRun(String),
    /// Anything else, in words.
    Other(String),
}

impl fmt::Display for ZfsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ZfsError::NoPool(command) => write!(f, "{command}: no such pool"),
            ZfsError::Vanished(what) => write!(f, "{what}"),
            ZfsError::NoSnapshot => write!(f, "no such snapshot"),
            ZfsError::Exists => write!(f, "a snapshot of that name exists"),
            ZfsError::NotRun(what) | ZfsError::Other(what) => write!(f, "{what}"),
        }
    }
}

impl std::error::Error for ZfsError {}

/// What the agent asks of ZFS (the plan of M2.6, §1). Snapshots are
/// named by the pool and `t`: `pool@t` and each descendant's `@t`.
pub trait Zfs {
    /// The pool's vdevs, each leaf's device number read.
    fn layout(&mut self, pool: &str) -> Result<Layout, ZfsError>;
    /// The pool's properties.
    fn props(&mut self, pool: &str) -> Result<Props, ZfsError>;
    /// Whether the module parameter `zfs_nocacheflush` is set.
    fn nocacheflush(&mut self) -> Result<bool, ZfsError>;
    /// The module parameter `zfs_deadman_failmode`: `wait`, `continue`
    /// or `panic` ([`holds_safe`]).
    fn deadman_failmode(&mut self) -> Result<String, ZfsError>;
    /// Whether the kernel's `hung_task_panic` is set ([`holds_safe`]).
    fn hung_task_panic(&mut self) -> Result<bool, ZfsError>;
    /// How many file systems and volumes the pool has. The count sets
    /// the time limits of the calls that follow it, until the next count
    /// (the adapter's `Limits`; the lead's rule on M2.6c-2b). Where it
    /// fails, they are the bases (N2 of #153's review: the round's own
    /// calls then say what is wrong). The adapter counts the snapshots
    /// too, for the reads that walk every snapshot: the manifest's list,
    /// `zfs holds -r` and the sweep's list (R1 of #157's review and
    /// R1-reach of #160's), within the longest limit (the lead's ruling
    /// on M2.6c-5d); that count's failure is not returned, and the
    /// walks' errors then name it. The engine counts once at the
    /// start of each round, before the sweep.
    fn count(&mut self, pool: &str) -> Result<u64, ZfsError>;
    /// `zfs snapshot -r pool@t`: `@t` of the pool and every descendant
    /// in one group, or none. A member's `@t` that exists fails it as a
    /// whole ([`ZfsError::Exists`]).
    fn snapshot(&mut self, pool: &str, t: &str) -> Result<(), ZfsError>;
    /// Every file system and volume of the pool, with its `@t` where it
    /// exists: what [`taken`] reads.
    fn datasets(&mut self, pool: &str, t: &str) -> Result<Vec<Dataset>, ZfsError>;
    /// `zfs destroy -r pool@t`; no such snapshot is destroyed.
    fn destroy(&mut self, pool: &str, t: &str) -> Result<(), ZfsError>;
    /// `zfs destroy DATASET@t` of one snapshot of the pool, with no flag
    /// (no `-r`, `-R` or `-d`): retention's destroy of a member's `@t`
    /// once its GUID was read to match (the lead's ruling ?1 on M2.7b-2).
    /// One that does not exist is destroyed. A held snapshot, or one
    /// with a clone, is refused by ZFS, and that is the error.
    fn destroy_one(&mut self, pool: &str, dataset: &str, t: &str) -> Result<(), ZfsError>;
    /// Each member's `@t` that exists, with its GUID; `None` where
    /// `pool@t` does not.
    fn members(&mut self, pool: &str, t: &str) -> Result<Option<Vec<Member>>, ZfsError>;
    /// `zfs hold -r TAG pool@t`; a hold already there is held.
    fn hold(&mut self, pool: &str, t: &str, tag: &str) -> Result<(), ZfsError>;
    /// `zfs release -r TAG pool@t`; no such hold, or no such snapshot,
    /// is released.
    fn release(&mut self, pool: &str, t: &str, tag: &str) -> Result<(), ZfsError>;
    /// Where the hold `tag` is on the `@t` of the pool and its
    /// descendants, whether `pool@t` exists or not ([`Held`]). `members`
    /// are `@t`'s members as [`Zfs::members`] read them in the same round
    /// (`None` where `pool@t` did not exist), which this does not read
    /// again (TL-S2 of #147's review: at 10 000 file systems the read
    /// took 24 s). A member's `@t` made between the two reads is seen at
    /// the next round.
    fn held(
        &mut self,
        pool: &str,
        t: &str,
        tag: &str,
        members: Option<&[Member]>,
    ) -> Result<Held, ZfsError>;
    /// The names `t` of every snapshot in the pool, of any dataset, that
    /// has the hold `tag` and a name of the agent's: one that begins with
    /// [`crate::names::PREFIX`] (A4 of #165's review).
    fn tagged(&mut self, pool: &str, tag: &str) -> Result<BTreeSet<String>, ZfsError>;
    /// The agent's sync task: `zfs set skyzfs:assist=<value> pool`, then
    /// `zpool sync pool`. The property is a change of the pool's own: the
    /// set is a sync task and waits for its own group to be written. A
    /// plain `zpool sync` writes nothing on an idle pool: ZFS commits a
    /// group with no changes and writes no uberblock for it (M2.T1; N1 of
    /// #142's review). `value` differs at each call, so that no call
    /// sets the property to what it already is. The kernel probe of #145
    /// (ZFS 2.4.1, one run on each of Ubuntu 24.04 and 26.04) saw each
    /// call write two groups, the set's own, written before the set
    /// returns, and the next, which the sync writes with the set's
    /// history record (about 310 KiB each); a bare `zpool sync` write
    /// none; and, through the daemon, the second call's set carry a
    /// waiting publish about 11 s after it was accepted. A set to the
    /// value the property already holds wrote two groups as well, as for
    /// a new value, so a new value at each call is not needed on 2.4.1;
    /// it is kept, as it costs nothing.
    fn assist(&mut self, pool: &str, value: u64) -> Result<(), ZfsError>;
    /// `zpool reopen pool`, within its own limit: the step that makes a
    /// pool whose device is gone read, so that it suspends (M2.7c). A
    /// pool that only writes does not suspend: ZFS retries its failed
    /// writes without end. The daemon rig's check f saw the reopen
    /// return with status 0 in about a second and the pool suspend
    /// about 1.0 to 1.1 s later; where zed has suspended the pool
    /// already (Ubuntu 26.04), the reopen is refused with "pool I/O is
    /// currently suspended" (design notes, §10). So what this returns is
    /// not the signal: [`Zfs::pool_state`] is. Its error is not read
    /// further either, and no `zpool list` is asked after it, as the
    /// other commands' errors are: a command on a suspended pool may
    /// not return.
    ///
    /// It is given up once the pool reads SUSPENDED: the state is asked
    /// about every [`crate::host::STOP_EVERY`], and a reopen still
    /// running [`crate::host::STOP_GRACE`] after a look that saw
    /// SUSPENDED is killed and not waited for, as one past its limit is,
    /// with [`ZfsError::NotRun`] (the lead's follow-up to M2.7c: on
    /// Ubuntu 24.04 the reopen hung on the pool it had suspended in 2 of
    /// 4 runs, and the report waited for its limit). A reopen that ends
    /// within the grace is answered as it ended: on 24.04 one that ended
    /// by itself returned 0 about 55 ms after the pool suspended (F1 of
    /// #204's review). A pool name that cannot be a kstat directory
    /// ([`Zfs::pool_state`]) is refused before anything runs.
    ///
    /// It is asked without `-n`, so a scrub under way starts again (from
    /// reading OpenZFS's `zpool reopen`, not run; the review of #173).
    /// The design is silent; the reading taken: on a lost volume the
    /// pool suspends at once, so the restart costs nothing, while with
    /// `-n` a resilver can be left partial.
    fn reopen(&mut self, pool: &str) -> Result<(), ZfsError>;
    /// The pool's state as the kernel keeps it
    /// (`/proc/spl/kstat/zfs/POOL/state`), with no command: a file
    /// that answers while a command on the pool would wait. `None`
    /// where the pool is not imported (no such file).
    fn pool_state(&mut self, pool: &str) -> Result<Option<PoolState>, ZfsError>;
    /// `zpool COMMAND ARGS...` of a command barred during a hold
    /// ([`Barred`]), within its limit: the agent's own scrub, or a
    /// person's command through the agent (M3.8, step 6). Only
    /// [`crate::engine::admin`] asks it, once the volume's daemon shows
    /// no held write. An adapter that offers none refuses it.
    fn barred(&mut self, command: Barred, args: &[String]) -> Result<(), ZfsError> {
        let _ = args;
        Err(ZfsError::Other(format!(
            "zpool {}: not offered by this adapter",
            command.word()
        )))
    }
    /// Whether a scrub of the pool is under way: its `zpool status`
    /// shows `scrub in progress` on its `scan:` line (a scrub paused or
    /// cancelled, or a resilver, is not one; M3.8, step 6). What the
    /// agent tells the daemon at each round ([`skyzfs_control::Request::Scrub`]).
    fn scrubbing(&mut self, pool: &str) -> Result<bool, ZfsError> {
        Err(ZfsError::Other(format!(
            "zpool status {pool}: not offered by this adapter"
        )))
    }
    /// Whether the pool's `autotrim` is `on` (M4.2): a pool without it
    /// sends the volume no discard of what it frees, so the daemon
    /// uploads a freed block as it was until it is written again. Only
    /// the notice of `run`'s first round asks it
    /// ([`crate::program::schedule`]); an adapter that offers none says
    /// so, and no notice is printed.
    fn autotrim(&mut self, pool: &str) -> Result<bool, ZfsError> {
        Err(ZfsError::Other(format!(
            "zpool get autotrim {pool}: not offered by this adapter"
        )))
    }
    /// The value of the property `name` set locally on the pool's root
    /// dataset (`zfs get -s local`); `None` where it is not set there.
    /// For the user properties of the periodic scrub
    /// ([`PERIODIC_SCRUB`], [`PERIODIC_SCRUB_WAS`], [`SCRUBBED`]).
    fn local(&mut self, pool: &str, name: &str) -> Result<Option<String>, ZfsError> {
        Err(ZfsError::Other(format!(
            "zfs get {name} {pool}: not offered by this adapter"
        )))
    }
    /// `zfs set NAME=VALUE POOL`, or with `None` `zfs inherit NAME POOL`:
    /// a user property of the pool's root dataset, as [`Zfs::local`]
    /// reads it. A set is a sync task: it waits for its group, so the
    /// agent sets nothing while a write is held.
    fn set_local(&mut self, pool: &str, name: &str, value: Option<&str>) -> Result<(), ZfsError> {
        Err(ZfsError::Other(format!(
            "zfs set {name}={} {pool}: not offered by this adapter",
            value.unwrap_or("-")
        )))
    }
    /// Every pool imported on the node, with every vdev of its
    /// configuration: `zpool list -H -p -o name,guid`, then each pool's
    /// `zpool status -P` and `zpool status -P -g`, each within a read's
    /// limit. A pool listed and then not found (exported between the
    /// two reads) is left out. Only `rebase`'s check that the volume's
    /// pool is exported asks it (M3.8 Q8; [`crate::program::rebase`]).
    fn imported(&mut self) -> Result<Vec<Imported>, ZfsError> {
        Err(ZfsError::Other(
            "zpool list: not offered by this adapter".into(),
        ))
    }
}

/// A pool imported on the node ([`Zfs::imported`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    /// Its name.
    pub name: String,
    /// Its GUID.
    pub guid: u64,
    /// Every vdev of its configuration, of every class, interior ones
    /// included, in the order `zpool status` shows them.
    pub vdevs: Vec<VdevSeen>,
}

/// A vdev of an imported pool ([`Imported`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VdevSeen {
    /// Its name as `zpool status -P` shows it: a leaf's path, an
    /// interior vdev's name (`mirror-0`), or, for a leaf ZFS cannot
    /// open, its GUID.
    pub name: String,
    /// Its GUID, from `zpool status -g`.
    pub guid: u64,
}

/// The `zpool` commands the agent issues none of while the volume's
/// daemon holds a write (M3 notes, "M3.8: design note", item 1, point
/// 7, from the ruling of M3.8a): each takes the pool's config lock as a
/// writer, so that one waiting for the hold's release blocks every new
/// I/O of the pool, local reads included, until the release (M3.8a saw
/// it of a waiting `zpool scrub`; the others from reading the source).
/// zed's `vdev_fault` takes the same lock and is not the agent's to stop
/// (Q7). `zpool status`, `list` and `get` are not barred (`status` hangs
/// only once a scrub waits).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Barred {
    /// `zpool scrub`.
    Scrub,
    /// `zpool clear`.
    Clear,
    /// `zpool online`.
    Online,
    /// `zpool offline`.
    Offline,
    /// `zpool attach`.
    Attach,
    /// `zpool detach`.
    Detach,
    /// `zpool remove`.
    Remove,
    /// `zpool add`.
    Add,
    /// `zpool reopen`. The agent's own reopen of a lost volume's pool
    /// ([`Zfs::reopen`]) is not barred: the daemon that held is gone,
    /// and the reopen is how the pool learns it (the engine's `lost`).
    Reopen,
    /// `zpool split`.
    Split,
}

impl Barred {
    /// Every barred command, in the order of the ruling's list.
    pub const ALL: [Barred; 10] = [
        Barred::Scrub,
        Barred::Clear,
        Barred::Online,
        Barred::Offline,
        Barred::Attach,
        Barred::Detach,
        Barred::Remove,
        Barred::Add,
        Barred::Reopen,
        Barred::Split,
    ];

    /// The command's word, as `zpool` takes it.
    pub fn word(self) -> &'static str {
        match self {
            Barred::Scrub => "scrub",
            Barred::Clear => "clear",
            Barred::Online => "online",
            Barred::Offline => "offline",
            Barred::Attach => "attach",
            Barred::Detach => "detach",
            Barred::Remove => "remove",
            Barred::Add => "add",
            Barred::Reopen => "reopen",
            Barred::Split => "split",
        }
    }

    /// The command of `word`; `None` for one that is not barred.
    pub fn from_word(word: &str) -> Option<Barred> {
        Barred::ALL.into_iter().find(|c| c.word() == word)
    }
}

impl fmt::Display for Barred {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.word())
    }
}

/// The user property by which Debian's and Ubuntu's periodic scrub
/// (`/usr/lib/zfs-linux/scrub`, from the package's cron job) skips a
/// pool, set on its root dataset to [`PERIODIC_SCRUB_OFF`] (N3; the
/// M3 notes' "Unverified", item 6: from memory, for the agent rig to
/// pin). The agent turns it off for a pool on a `cache` volume, whose
/// scrub would read through the cache with no pass-through and could
/// wait during a hold ([`crate::engine::admin`]).
pub const PERIODIC_SCRUB: &str = "org.debian:periodic-scrub";

/// The value of [`PERIODIC_SCRUB`] that turns the periodic scrub off.
pub const PERIODIC_SCRUB_OFF: &str = "disable";

/// The agent's own user property, on the pool's root dataset, that says
/// it turned the periodic scrub off and what [`PERIODIC_SCRUB`] was set
/// to locally before: the value, or [`WAS_UNSET`] where it was not set.
/// Set before the change, inherited after it is undone, so that a
/// crash between leaves it to be found. The manifest carries it with
/// the property it restores, so that a pool restored onto a `complete`
/// volume gets its periodic scrub back.
pub const PERIODIC_SCRUB_WAS: &str = "skyzfs:periodic-scrub-was";

/// [`PERIODIC_SCRUB_WAS`]'s value where [`PERIODIC_SCRUB`] was not set
/// locally.
pub const WAS_UNSET: &str = "-";

/// The agent's own user property, on the pool's root dataset: when it
/// last began its own scrub of the pool (`run --scrub-every-s`), in
/// milliseconds since 1970, so that the period outlives a restart of
/// `run`. The manifest does not carry it ([`ASSIST_PROPERTY`]'s rule).
pub const SCRUBBED: &str = "skyzfs:scrubbed";

/// A pool's state as the kernel's kstat says it ([`Zfs::pool_state`]):
/// one word, such as `ONLINE`, `DEGRADED` or `SUSPENDED`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolState(pub String);

impl PoolState {
    /// Whether the pool is suspended: lost for this boot where its
    /// device is gone (M2.7c).
    pub fn suspended(&self) -> bool {
        self.0 == "SUSPENDED"
    }
}

impl fmt::Display for PoolState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The user property of the agent's sync task ([`Zfs::assist`]).
pub const ASSIST_PROPERTY: &str = "skyzfs:assist";

/// Properties that `zfs get -s local` lists but the manifest does not
/// carry. `filesystem_count` and `snapshot_count` are counters, not
/// settings: libzfs gives them the source `local` wherever ZFS keeps
/// them (`get_numeric_property` in `libzfs_dataset.c`: "not default,
/// must be local"), which it does once a limit is set on the dataset or
/// above it. `snapshot_count` grows with the take itself, so that the
/// reads before and after it would never agree (Codex on #157).
pub const COUNTERS: [&str; 2] = ["filesystem_count", "snapshot_count"];

pub mod cli;

#[cfg(test)]
mod tests;
