//! The steps of a restore and of a browse (design §5.4), over [`Ops`]:
//! what the program runs on the machine ([`super`]'s adapter) and what
//! the tests run on a model of a pool.
//!
//! # Output
//!
//! One line per step, on [`Ops::emit`], as the restore rig reads them
//! (`tests/kernel/restore_check.py`; testing's step list of M3.5):
//!
//! ```text
//! step NAME START END      a step done, START and END in ns on CLOCK_MONOTONIC
//! fact KEY VALUE...        what a step found, one word a value
//! ```
//!
//! A restore's steps, in order: `resolve`, `clone`, `rewrite`, `import`,
//! `log`, `holds`, `members`, `aside`, `destroys`, `renames`,
//! `properties`, `rollback`, `mount`. A browse's: `resolve`, `clone`,
//! `rewrite`, `import`, `mount`. A step that fails writes no line.
//!
//! The `log` step's `zpool add` is barred while the clone's daemon holds
//! a write, or its status cannot be read (M3.8, step 6; [`Ops::status`],
//! [`crate::hold::bar`]): the restore ends with [`Error::Barred`] before
//! its record says log-add, so its undo clears no label.
//!
//! # Nothing is mounted before the mount step
//!
//! The ruling on design §5.4 (M3 notes, "§5.4 property changes and
//! mounting", and its correction): after the import every member that
//! is a file system gets `canmount=off` (the members step); the
//! properties are set with `zfs set -u`; after the rollback each
//! member's `canmount` is set to the manifest's value, or where the
//! manifest has none returned with `zfs inherit -S` (a received value,
//! else `on`), parents first, and each whose `canmount` in force is `on`
//! ([`plan::effective_canmount`], [`plan::mounted_by`]) and is not
//! mounted is mounted with `zfs mount`. The restore looks at the pool's mounts after each step from
//! the import to the rollback and after each `zfs set` and `zfs
//! inherit` ([`Ops::mounted`]); before the mount step it names what it
//! found mounted and where (`fact mounted_early N SOURCE=WHERE...`) and
//! unmounts it, so that the rest of the restore is as the snapshot
//! has it. At each of those points a build with test hooks can also
//! pause ([`Ops::pause`]), so that a rig looks from outside.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::plan::{self, Dataset, Found, MountItem, Snap};
use super::undo::State;
use super::{labels, tool};
use crate::hold;
use crate::manifest::{Kind, Manifest};

/// The received `mountpoint` and `canmount` in force, by manifest name
/// ([`Run::received_in_force`]).
type ReceivedInForce = (BTreeMap<String, String>, BTreeMap<String, String>);

/// The manifest's local `canmount` of each file system member, by name
/// (`None` where it has none).
fn local_canmount(m: &Manifest) -> Result<BTreeMap<String, Option<String>>, Error> {
    let mut local = BTreeMap::new();
    for member in &m.members {
        if member.kind == Kind::Filesystem {
            let cm = plan::text_local(member, plan::CANMOUNT).map_err(Error::Refused)?;
            local.insert(member.name.clone(), cm);
        }
    }
    Ok(local)
}
use crate::zfs::{Barred, HOLD_TAG};

/// Why a restore stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A premise of the restore does not hold (no such snapshot, a cut
    /// the restore does not take, a hold of another tag where it
    /// destroys, ...): nothing to retry as it is.
    Refused(String),
    /// A command or the system failed.
    Failed(String),
    /// A command barred during a hold ([`crate::hold`]): the clone's
    /// daemon holds a write, or its status cannot be read, so the
    /// command was not run (M3.8, step 6): why, in words for a person.
    Barred(String),
    /// A child that opens the clone or its source (`skyzfsd clone`,
    /// `serve` or `delete --clone`) ended with `skyzfsd`'s 19: the
    /// passphrase does not open the volume, or its header is damaged (the
    /// daemon plan's §1.2, M4.5f9). Its words, with the child's.
    DoesNotOpen(String),
    /// A child ended with `skyzfsd`'s 20: the volume's refs refused by its
    /// `refs.mark`, a replayed or forked head, until `skyzfsd
    /// accept-refs` clears it (M4.5f4, M4.5f7). Its words, with the
    /// child's.
    RefsRefused(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Refused(why) => write!(f, "refused: {why}"),
            Error::Failed(why) => write!(f, "error: {why}"),
            Error::Barred(why) => write!(f, "{why}"),
            Error::DoesNotOpen(why) | Error::RefsRefused(why) => write!(f, "error: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// A published snapshot, resolved: its manifest and the group of the
/// cut that holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    /// The manifest, checked against its row.
    pub manifest: Manifest,
    /// The cut's transaction group: the labels are read at it.
    pub group: u64,
    /// What the resolve found, for the report: `(KEY, VALUES)`.
    pub facts: Vec<(String, Vec<String>)>,
}

/// A device's four label areas: each one's offset, and its bytes.
pub type Areas = Vec<(u64, Vec<u8>)>;

/// The clone, served.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clone {
    /// Its device number, MAJOR and MINOR, as the daemon serving it
    /// gives it.
    pub device: (u32, u32),
    /// Its four label areas, each with its offset on the device.
    pub areas: Areas,
    /// What the clone step did, for the report.
    pub facts: Vec<(String, Vec<String>)>,
}

/// The test hook's points of a restore and a browse, besides each step's
/// own (`step:NAME`, reached after its line), in order: each record
/// written, synced, before the act it names ([`super::undo`]).
pub const POINTS: [&str; 4] = [
    "record:begun",
    "record:cloned",
    "record:log-add",
    "record:done",
];

/// What a restore runs on the machine. Every name of a dataset or
/// snapshot is a full name in the imported pool.
pub trait Ops {
    /// Now, in ns on CLOCK_MONOTONIC.
    fn now_ns(&mut self) -> u64;
    /// Write one line of the output.
    fn emit(&mut self, line: &str);
    /// The test hook: wait at the point `at` until let go. A build
    /// without test hooks does nothing.
    fn pause(&mut self, at: &str) -> Result<(), Error>;
    /// The test hook `--kill-at`: the point `at` is reached ([`POINTS`],
    /// [`super::undo::POINTS`]). A build without test hooks does nothing.
    fn reached(&mut self, at: &str);
    /// Write the cleanup record at `state`, with the pool's new GUID
    /// `guid` ([`super::undo`]): synced before the call returns.
    fn keep(&mut self, state: State, guid: u64) -> Result<(), Error>;
    /// The count of datasets the commands' time limits grow with: the
    /// larger of the manifest's members and the pool's datasets, as far
    /// as the run has read them (the lead's ruling on M3.5b's plan,
    /// point 3).
    fn scale(&mut self, datasets: u64);
    /// `skyzfsd clone` of `snap/T`: an error unless it ended 0, else
    /// what it printed. The clone is the run's own once this returns
    /// ([`State::Cloned`]).
    fn make_clone(&mut self, snapshot: &str) -> Result<String, Error>;
    /// `snap/T`'s row and manifest, from what `skyzfsd clone` printed
    /// (`said`) and the manifest it wrote.
    fn resolve(&mut self, snapshot: &str, said: &str) -> Result<Resolved, Error>;
    /// The clone of the snapshot, served.
    fn clone_volume(&mut self, snapshot: &str) -> Result<Clone, Error>;
    /// The device number of every leaf of every imported pool; `None`
    /// for a leaf whose number cannot be read. A leaf that is a regular
    /// file is not listed: it cannot be the clone's block device.
    fn imported_leaves(&mut self) -> Result<Vec<Option<(u32, u32)>>, Error>;
    /// A new pool GUID: random, not 0.
    fn new_guid(&mut self) -> Result<u64, Error>;
    /// Run the GUID tool through the launcher on `config`: its standard
    /// output and its exit status (`None` for a signal).
    fn run_tool(
        &mut self,
        config: &[u8],
        device: (u32, u32),
        expected: u64,
        new: u64,
        name: &str,
    ) -> Result<(String, Option<i32>), Error>;
    /// `zpool import -d DIR -o cachefile=none -N -R ALTROOT [-o
    /// readonly=on] GUID POOL`, where DIR holds the clone's device only.
    fn import(
        &mut self,
        guid: u64,
        pool: &str,
        altroot: &Path,
        readonly: bool,
    ) -> Result<(), Error>;
    /// The status of the clone's daemon ([`crate::hold`]): `None` where
    /// no daemon serves it, an error where it cannot be read.
    fn status(&mut self) -> std::io::Result<Option<crate::hold::Shown>>;
    /// `zpool add POOL log DEVICE`.
    fn add_log(&mut self, pool: &str, device: &str) -> Result<(), Error>;
    /// Every snapshot of the pool.
    fn snapshots(&mut self, pool: &str) -> Result<Vec<Snap>, Error>;
    /// The holds on these snapshots: `(snapshot, tag)`.
    fn holds(&mut self, snapshots: &[String]) -> Result<Vec<(String, String)>, Error>;
    /// `zfs release TAG SNAPSHOT`.
    fn release(&mut self, tag: &str, snapshot: &str) -> Result<(), Error>;
    /// Every file system and volume of the pool, with its GUID and
    /// origin.
    fn datasets(&mut self, pool: &str) -> Result<Vec<Dataset>, Error>;
    /// `zfs set [-u] PROP=VALUE DATASET`.
    fn set(&mut self, dataset: &str, prop: &str, value: &str, unmounted: bool)
        -> Result<(), Error>;
    /// `zfs inherit -S PROP DATASET`: back to the value received with a
    /// send, or, with none, inherited or the default (design §5.4).
    fn inherit(&mut self, dataset: &str, prop: &str) -> Result<(), Error>;
    /// The dataset's [`plan::LIMITS`], each with its source and its
    /// received value: `zfs get -H -p -o property,value,received,source`.
    fn limits(&mut self, dataset: &str) -> Result<BTreeMap<String, plan::Limit>, Error>;
    /// `zfs rename -u FROM TO`.
    fn rename(&mut self, from: &str, to: &str) -> Result<(), Error>;
    /// `zfs destroy -r DATASET`.
    fn destroy(&mut self, dataset: &str) -> Result<(), Error>;
    /// The dataset's locally set properties, each value's bytes, as `zfs
    /// get -s local` gives them: a mount point with the altroot before
    /// it (libzfs prints it so even with `-p`).
    fn local(&mut self, dataset: &str) -> Result<BTreeMap<String, Vec<u8>>, Error>;
    /// `zfs rollback -r SNAPSHOT`.
    fn rollback(&mut self, snapshot: &str) -> Result<(), Error>;
    /// `zpool wait -t free POOL` for a slice of time: `true` when the
    /// pool has freed what destroys and rollbacks released, which
    /// OpenZFS does over several transaction groups, `false` when the
    /// slice ended first. The rollback step calls it until `true`, with
    /// no total limit ([`FREE_STALL_NS`]).
    fn wait_free(&mut self, pool: &str) -> Result<bool, Error>;
    /// The pool's `freeing`, in bytes: `zpool get -H -p -o value freeing
    /// POOL`.
    fn freeing(&mut self, pool: &str) -> Result<u64, Error>;
    /// The dataset's `mountpoint`, as `zfs get` gives it.
    fn mountpoint(&mut self, dataset: &str) -> Result<String, Error>;
    /// The value a dataset's `prop` received with a send and the
    /// property's source: `zfs get -H -o received,source PROP DATASET`
    /// ([`plan::received_line`]; a path under the altroot). Whether the
    /// received value is in force is [`plan::Received::in_force`].
    fn received(&mut self, dataset: &str, prop: &str) -> Result<plan::Received, Error>;
    /// The state of the pool's feature `name`: `zpool get -H -o value
    /// feature@NAME POOL` (`disabled`, `enabled` or `active`).
    fn feature(&mut self, pool: &str, name: &str) -> Result<String, Error>;
    /// `zfs mount DATASET`.
    fn mount(&mut self, dataset: &str) -> Result<(), Error>;
    /// `zfs unmount DATASET`, or `umount PLACE` of a snapshot's mount.
    fn unmount(&mut self, source: &str, place: &str) -> Result<(), Error>;
    /// The pool's datasets and snapshots that are mounted: `(source,
    /// place)`, the deepest place first.
    fn mounted(&mut self, pool: &str) -> Result<Vec<(String, String)>, Error>;
    /// A browse's mount: `source`, a snapshot (or, for the control, a
    /// live dataset), read-only at `target`, made if it is not there.
    fn mount_read_only(&mut self, source: &str, target: &Path) -> Result<(), Error>;
    /// `path`, absolute, resolved as the kernel and `mkdir -p` walk it:
    /// one component at a time from the root, a symbolic link followed
    /// where it is met (a `..` after it applies to where it led), a `.`
    /// dropped, a `..` taking the last component off what is resolved,
    /// and a component that does not exist kept as a directory a mount
    /// would make. A link whose target does not exist (dangling) is an
    /// error, as is a loop of links and a component that exists and is
    /// not a directory.
    fn real_path(&mut self, path: &Path) -> Result<PathBuf, Error>;
    /// The private directory above `altroot` (design §5.4 at 1ad9eec):
    /// its parent, made by the agent with mode 0700 where it is not
    /// there, owned by the agent with no group or other bit, and every
    /// directory above it, read with `lstat` and no link followed,
    /// owned by root or the agent with no group or other write bit (nor
    /// an ACL that grants one), or sticky with the entry below it the
    /// agent's. Returned resolved; a refusal where the bar does not
    /// hold ([`super::system::private_dir`]).
    fn private_dir(&mut self, altroot: &Path) -> Result<PathBuf, Error>;
}

/// How long the pool's `freeing` may go without falling before the
/// rollback step gives the wait for the frees up: 300 s, measured from
/// the last read whose value was below the read before it, and not
/// from the wait's start (design §5.4). A wait whose value keeps
/// falling has no limit: the frees end, and nothing is mounted
/// meanwhile. A failure to read `freeing` is an error of its own, not a
/// stall.
pub const FREE_STALL_NS: u64 = 300_000_000_000;

/// The steps, by the names of their `step` lines (the test hook
/// `--kill-at step:NAME`).
pub const STEPS: [&str; 13] = [
    "resolve",
    "clone",
    "rewrite",
    "import",
    "log",
    "holds",
    "members",
    "aside",
    "destroys",
    "renames",
    "properties",
    "rollback",
    "mount",
];

/// A step a control of the rig may leave out (test hooks only).
pub const SKIPPABLE: [&str; 4] = ["destroys", "renames", "properties", "rollback"];

/// What to restore, and how.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    /// The snapshot `t`, as published (`snap/t`).
    pub snapshot: String,
    /// The pool's name here: the manifest's names map to it.
    pub pool: String,
    /// The altroot the pool is imported under.
    pub altroot: PathBuf,
    /// The local log device a restore adds.
    pub log: Option<String>,
    /// The rig's controls (a build with test hooks only).
    pub controls: Controls,
}

/// The rig's controls: each makes the restore leave out or add one
/// thing that the rig's check must catch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Controls {
    /// Steps left out, of [`SKIPPABLE`].
    pub skip: BTreeSet<String>,
    /// Mount the pool's root right after the import.
    pub mount_early: bool,
    /// No `canmount=off` at the members step and no `-u` on the sets.
    pub unguarded: bool,
    /// A browse mounts the live datasets, not their `@t`.
    pub head: bool,
}

fn refused(why: impl Into<String>) -> Error {
    Error::Refused(why.into())
}

/// One word of a fact: no white space inside, `-` for none.
fn word(s: &str) -> String {
    if s.is_empty() {
        "-".to_string()
    } else {
        s.split_whitespace().collect::<Vec<_>>().join("_")
    }
}

struct Run<'a, O: Ops> {
    ops: &'a mut O,
    o: &'a Options,
    /// What was seen mounted early, `SOURCE=WHERE`, each source once.
    early: Vec<String>,
    seen: BTreeSet<String>,
    /// The pool's `feature@filesystem_limits` as the premise read it
    /// before the log, for the members step (review of #230 at
    /// 898357b, S1).
    limits_feature: Option<String>,
    /// The altroot with its links followed, strictly below the private
    /// directory ([`Run::private`]); every mount's target is checked
    /// against it.
    alt_real: Option<PathBuf>,
    /// The most datasets seen ([`Run::count`]).
    datasets: u64,
}

impl<'a, O: Ops> Run<'a, O> {
    fn fact<S: AsRef<str>>(&mut self, key: &str, values: impl IntoIterator<Item = S>) {
        let mut line = format!("fact {key}");
        for v in values {
            line.push(' ');
            line.push_str(&word(v.as_ref()));
        }
        self.ops.emit(&line);
    }

    fn step<T>(
        &mut self,
        name: &str,
        f: impl FnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<Option<T>, Error> {
        if self.o.controls.skip.contains(name) {
            return Ok(None);
        }
        let t0 = self.ops.now_ns();
        let r = f(self)?;
        let t1 = self.ops.now_ns();
        self.ops.emit(&format!("step {name} {t0} {t1}"));
        self.ops.reached(&format!("step:{name}"));
        Ok(Some(r))
    }

    /// The look at a point before the mount step, and the hook's pause.
    fn look(&mut self, at: &str) -> Result<(), Error> {
        for (source, _) in self.ops.mounted(&self.o.pool)? {
            if self.seen.insert(source.clone()) {
                self.early.push(format!("{source}={at}"));
            }
        }
        self.ops.pause(at)
    }

    /// Design §5.4 (1ad9eec): before anything else, so before the first
    /// mount and before the log is added, the altroot's private
    /// directory D ([`Ops::private_dir`]), and the altroot with its links
    /// followed strictly below it: a mount at the altroot would hide any
    /// mode set on it, and every place is checked to be under the
    /// altroot ([`Run::through_links`]), so no place resolves to D.
    /// Other users then cannot reach a member's files while each mount's
    /// target is checked and mounted. The bar does not cover root or a
    /// holder of `CAP_DAC_OVERRIDE`, another process of the agent's own
    /// user, a user in another mount namespace, or a bind mount or copy
    /// of the altroot elsewhere; mounting through `openat2` with
    /// `RESOLVE_BENEATH` is the stronger form and not built in M3.
    fn private(&mut self) -> Result<(), Error> {
        let d = self.ops.private_dir(&self.o.altroot)?;
        let alt = self.ops.real_path(&self.o.altroot)?;
        // ZFS is given the altroot as typed (`zpool import -R`), and the
        // browse mounts under it: what is checked must be that path, so
        // it may hold no link (review of #230 at efbfe31, B-1).
        if alt != self.o.altroot {
            return Err(refused(format!(
                "the altroot {} is {} with its links followed: ZFS is given the altroot as \
                 typed, so its path must hold no link (design §5.4)",
                self.o.altroot.display(),
                alt.display()
            )));
        }
        if alt == d || !alt.starts_with(&d) {
            return Err(refused(format!(
                "the altroot {} is {} with its links followed, not below its private \
                 directory {} (design §5.4)",
                self.o.altroot.display(),
                alt.display(),
                d.display()
            )));
        }
        self.fact(
            "private_dir",
            [d.display().to_string(), alt.display().to_string()],
        );
        self.alt_real = Some(alt);
        Ok(())
    }

    /// `skyzfsd clone`, the record at [`State::Cloned`] as soon as it
    /// ended 0 (so that a manifest refused after it is undone with the
    /// clone), then the manifest.
    fn resolve(&mut self, new: u64) -> Result<Resolved, Error> {
        let said = self.ops.make_clone(&self.o.snapshot)?;
        self.keep(State::Cloned, new)?;
        let r = self.ops.resolve(&self.o.snapshot, &said)?;
        if r.manifest.snapshot != self.o.snapshot {
            return Err(refused(format!(
                "the manifest is of {:?}, not {:?}",
                r.manifest.snapshot, self.o.snapshot
            )));
        }
        for (k, v) in &r.facts {
            self.fact(k, v);
        }
        let m = &r.manifest;
        self.fact(
            "manifest",
            [
                m.pool.clone(),
                m.pool_guid.to_string(),
                m.createtxg.to_string(),
                m.members.len().to_string(),
            ],
        );
        Ok(r)
    }

    fn clone_volume(&mut self) -> Result<Clone, Error> {
        let c = self.ops.clone_volume(&self.o.snapshot)?;
        if c.areas.len() != 4 {
            return Err(Error::Failed(format!(
                "{} label areas read, not 4",
                c.areas.len()
            )));
        }
        for (k, v) in &c.facts {
            self.fact(k, v);
        }
        Ok(c)
    }

    /// The configuration from the labels, the clone's device checked
    /// against every imported pool's leaves, the tool run.
    fn rewrite(&mut self, r: &Resolved, c: &Clone, new: u64) -> Result<u64, Error> {
        let (major, minor) = c.device;
        for leaf in self.ops.imported_leaves()? {
            match leaf {
                None => {
                    return Err(refused(
                        "a leaf of an imported pool has a device number that cannot be read: \
                         the clone cannot be told apart from it",
                    ))
                }
                Some(d) if d == c.device => {
                    return Err(refused(format!(
                        "the clone's device {major}:{minor} is a leaf of an imported pool"
                    )))
                }
                Some(_) => {}
            }
        }
        let areas = [
            (c.areas[0].0, c.areas[0].1.as_slice()),
            (c.areas[1].0, c.areas[1].1.as_slice()),
            (c.areas[2].0, c.areas[2].1.as_slice()),
            (c.areas[3].0, c.areas[3].1.as_slice()),
        ];
        let (label, config) = labels::configuration(areas, r.group).map_err(Error::Refused)?;
        if label.pool_guid != r.manifest.pool_guid {
            return Err(refused(format!(
                "the clone's labels are of the pool {}, and the manifest of the pool {}",
                label.pool_guid, r.manifest.pool_guid
            )));
        }
        if new == label.pool_guid {
            return Err(Error::Failed(format!(
                "the new GUID {new} cannot be the pool's"
            )));
        }
        let (out, status) =
            self.ops
                .run_tool(&config, c.device, label.pool_guid, new, &self.o.pool)?;
        let report = tool::read(&out, status, new, &self.o.pool).map_err(Error::Failed)?;
        let logs: Vec<String> = report.logs_removed.iter().map(u64::to_string).collect();
        self.fact(
            "logs_removed",
            std::iter::once(logs.len().to_string()).chain(logs),
        );
        self.fact(
            "resolver_refused",
            std::iter::once(report.refused.len().to_string()).chain(report.refused.clone()),
        );
        self.fact("pool_guid", [label.pool_guid.to_string(), new.to_string()]);
        Ok(new)
    }

    /// The pool's new GUID, drawn before anything is made and written in
    /// the cleanup record at [`State::Begun`] before `skyzfsd clone`
    /// (M3 notes N5(b)): the record then names the pool the GUID tool
    /// makes, whatever point a kill cuts the restore at.
    fn begin(&mut self) -> Result<u64, Error> {
        let new = self.ops.new_guid()?;
        if new == 0 {
            return Err(Error::Failed("a new GUID of 0".into()));
        }
        self.keep(State::Begun, new)?;
        Ok(new)
    }

    /// The cleanup record at `state`, then the test hook's point.
    fn keep(&mut self, state: State, guid: u64) -> Result<(), Error> {
        self.ops.keep(state, guid)?;
        let word = super::undo::state_word(state);
        self.fact("record", [word.to_string(), guid.to_string()]);
        self.ops.reached(&format!("record:{word}"));
        Ok(())
    }

    /// Note `n` datasets for the commands' time limits: the most seen.
    fn count(&mut self, n: usize) {
        let n = u64::try_from(n).unwrap_or(u64::MAX);
        if n > self.datasets {
            self.datasets = n;
            self.ops.scale(n);
        }
    }

    fn common(&mut self, readonly: bool) -> Result<(Resolved, u64), Error> {
        let new = self.begin()?;
        let r = self
            .step("resolve", |s| s.resolve(new))?
            .ok_or_else(|| refused("no resolve"))?;
        self.count(r.manifest.members.len());
        let c = self
            .step("clone", |s| s.clone_volume())?
            .ok_or_else(|| refused("no clone"))?;
        let guid = self
            .step("rewrite", |s| s.rewrite(&r, &c, new))?
            .ok_or_else(|| refused("no rewrite"))?;
        let (pool, alt) = (self.o.pool.clone(), self.o.altroot.clone());
        self.step("import", |s| s.ops.import(guid, &pool, &alt, readonly))?;
        Ok((r, guid))
    }

    fn members(&mut self, m: &Manifest, restore: bool) -> Result<(Vec<Found>, Vec<Snap>), Error> {
        let snaps = self.ops.snapshots(&self.o.pool)?;
        let datasets = self.ops.datasets(&self.o.pool)?;
        self.count(datasets.len());
        let got = plan::find_members(m, &snaps, &datasets, &self.o.pool, restore)
            .map_err(Error::Refused)?;
        let mut moved = Vec::new();
        for f in &got.found {
            let want = plan::mapped(&f.name, &m.pool, &self.o.pool).map_err(Error::Refused)?;
            if want != f.dataset {
                moved.push(format!("{}:{}", f.name, f.dataset));
            }
        }
        self.fact(
            "members",
            [
                got.found.len().to_string(),
                "moved".into(),
                moved.len().to_string(),
            ]
            .into_iter()
            .chain(moved),
        );
        self.fact(
            "members_missing",
            std::iter::once(got.missing.len().to_string()).chain(got.missing.clone()),
        );
        Ok((got.found, snaps))
    }

    /// The refusals of the holds and members steps, read before the log
    /// is added (review of #230, D7): `zpool add` labels the log device
    /// as the clone's, and a device of an exported pool is refused by the
    /// next restore's `zpool add` without `-f`. Reads only: the members,
    /// a member that is a clone of what the restore destroys, and the
    /// holds of another tag on what it destroys. The steps read again,
    /// after the agent's own holds are released.
    fn premises(&mut self, m: &Manifest) -> Result<(), Error> {
        let snaps = self.ops.snapshots(&self.o.pool)?;
        let datasets = self.ops.datasets(&self.o.pool)?;
        self.count(datasets.len());
        let got =
            plan::find_members(m, &snaps, &datasets, &self.o.pool, true).map_err(Error::Refused)?;
        let names: Vec<String> = snaps.iter().map(|s| s.name.clone()).collect();
        let others: Vec<(String, String)> = self
            .ops
            .holds(&names)?
            .into_iter()
            .filter(|(_, tag)| tag != HOLD_TAG)
            .collect();
        let keep: BTreeSet<String> = got.found.iter().map(|f| f.dataset.clone()).collect();
        plan::kept_clones(&datasets, &keep).map_err(refused)?;
        // The destroys step's own refusal (trees whose clones depend on
        // each other), asked of the layout the aside step will leave
        // (review of #230 at 1fa2b28).
        let aside = self.aside_plan(m, &got.found, &datasets)?;
        let after = plan::renamed(&datasets, &aside);
        let kept: BTreeSet<String> = plan::renamed_names(&keep, &aside);
        plan::destroy_plan(&after, &kept).map_err(refused)?;
        let blocked = plan::blocking_holds(&others, &snaps, &got.found);
        if !blocked.is_empty() {
            return Err(refused(format!(
                "holds of another tag on what the restore destroys: {}",
                blocked.join(" ")
            )));
        }
        self.places_under_altroot(m, &got.found)?;
        self.count_limits_returnable(m, &got.found)
    }

    /// Before the log: a member found in the clone that the mount step
    /// would mount, at a place with a `.` or `..` component, is refused
    /// ([`plan::under`]; design §5.4; review of #230 at 898357b, B1, and
    /// the lead's ruling on its look at efbfe31, B-2). The places
    /// are the mount step's and the browse's, by the one rule
    /// ([`Run::mount_places`]): the manifest's local values and the
    /// received ones in force, read here before the log, a place
    /// inherited from a member that does not mount included, and a
    /// member that does not mount or is not in the clone left out
    /// (review of #230 at 5fe5cf4, S1). The mount step checks again,
    /// ZFS's own value as well, before any mount.
    fn places_under_altroot(&mut self, m: &Manifest, found: &[Found]) -> Result<(), Error> {
        let at: Vec<(String, String)> = found
            .iter()
            .map(|f| (f.name.clone(), f.dataset.clone()))
            .collect();
        let pool = self.o.pool.clone();
        let (places, _) = self.mount_places(m, &at, &pool)?;
        let mut bad = Vec::new();
        for (name, _) in &at {
            if let Some(Some(p)) = places.get(name) {
                if let Err(e) = plan::under(&self.o.altroot, p) {
                    bad.push(format!("{name}: {e}"));
                }
            }
        }
        if bad.is_empty() {
            return Ok(());
        }
        Err(refused(format!(
            "mount points refused before the log is added (design §5.4): {}",
            bad.join(", ")
        )))
    }

    /// Where the members of `at` (manifest name, dataset) are mounted,
    /// by manifest name, with the root's place `/ROOT_NAME`: the one rule
    /// of the premise, the mount step and the browse ([`plan::places`]:
    /// a place where the `canmount` in force is `on`, else `None`), and
    /// the received `mountpoint` and `canmount` in force that it rests
    /// on ([`Run::received_in_force`]).
    fn mount_places(
        &mut self,
        m: &Manifest,
        at: &[(String, String)],
        root_name: &str,
    ) -> Result<(BTreeMap<String, Option<String>>, ReceivedInForce), Error> {
        let local = local_canmount(m)?;
        let altroot = self.o.altroot.display().to_string();
        let (received, received_canmount) = self.received_in_force(at, &local, &altroot)?;
        let places =
            plan::places(m, root_name, &received, &received_canmount).map_err(Error::Refused)?;
        Ok((places, (received, received_canmount)))
    }

    /// Design §5.4: a member whose received count limit `zfs inherit -S`
    /// does not revert is refused before the log device is added.
    /// `inherit -S` of a count limit activates the pool's
    /// `feature@filesystem_limits` and fails (ENOTSUP) where it is
    /// disabled. There a received count limit of none is left as it is
    /// and not returned, since the value in force is none either way
    /// (the members step, which returns one only over a local value
    /// with the feature active; reviews of #230 at ffcbcae, P2, and at
    /// 898357b, B3), and by
    /// OpenZFS's source a pool with the feature disabled cannot hold
    /// another, so this refusal is for what the source rules out
    /// (review of #230 at a808d58, F5).
    fn count_limits_returnable(&mut self, m: &Manifest, found: &[Found]) -> Result<(), Error> {
        let state = self.limits_feature()?;
        if state != "disabled" {
            return Ok(());
        }
        let mut bad = Vec::new();
        for f in found {
            let Some(member) = m.members.iter().find(|x| x.name == f.name) else {
                continue;
            };
            let have = self.ops.limits(&f.dataset)?;
            for k in plan::COUNT_LIMITS {
                let received = have.get(k).and_then(plan::Limit::received_in_force);
                if let Some(v) = received {
                    if !plan::no_limit(k, v.as_bytes()) && !member.local.contains_key(k) {
                        bad.push(format!("{} {k}={v}", f.name));
                    }
                }
            }
        }
        if bad.is_empty() {
            return Ok(());
        }
        Err(refused(format!(
            "received count limits that zfs inherit -S cannot return while the pool's \
             feature@filesystem_limits is disabled: {}",
            bad.join(", ")
        )))
    }

    /// The pool's `feature@filesystem_limits`, read once: the premise
    /// reads it before the log, and the members step takes that value.
    fn limits_feature(&mut self) -> Result<String, Error> {
        if let Some(v) = &self.limits_feature {
            return Ok(v.clone());
        }
        let v = self.ops.feature(&self.o.pool, "filesystem_limits")?;
        self.limits_feature = Some(v.clone());
        Ok(v)
    }

    fn holds(&mut self) -> Result<Vec<(String, String)>, Error> {
        let names: Vec<String> = self
            .ops
            .snapshots(&self.o.pool)?
            .into_iter()
            .map(|s| s.name)
            .collect();
        let all = self.ops.holds(&names)?;
        let (mine, others): (Vec<_>, Vec<_>) =
            all.into_iter().partition(|(_, tag)| tag == HOLD_TAG);
        for (snap, _) in &mine {
            self.ops.release(HOLD_TAG, snap)?;
        }
        self.fact("holds_released", [mine.len().to_string()]);
        self.fact(
            "holds_other",
            std::iter::once(others.len().to_string())
                .chain(others.iter().map(|(s, t)| format!("{s}:{t}"))),
        );
        Ok(others)
    }

    /// The members step: the members found, and by manifest name the
    /// limits each had a received value for.
    #[allow(clippy::type_complexity)]
    fn restore_members(
        &mut self,
        m: &Manifest,
        others: &[(String, String)],
    ) -> Result<(Vec<Found>, BTreeMap<String, BTreeSet<String>>), Error> {
        let (found, snaps) = self.members(m, true)?;
        let blocked = plan::blocking_holds(others, &snaps, &found);
        if !blocked.is_empty() {
            return Err(refused(format!(
                "holds of another tag on what the restore destroys: {}",
                blocked.join(" ")
            )));
        }
        let off: Vec<String> = if self.o.controls.unguarded {
            Vec::new()
        } else {
            found
                .iter()
                .filter(|f| f.kind == Kind::Filesystem)
                .map(|f| f.dataset.clone())
                .collect()
        };
        for ds in &off {
            self.ops.set(ds, plan::CANMOUNT, "off", false)?;
        }
        self.fact("canmount_off", [off.len().to_string()]);
        // Every limit a member holds, `none` before any member moves
        // or changes size (design §5.4, and the review of #230 at
        // 1fa2b28): a quota or a count limit above a member's place of t
        // refuses the rename that takes the member back, and a thick
        // volume's refreservation grows with a `volsize` set before the
        // frees. Each is read with its source and its received value,
        // whether local or received; the rollback step sets the
        // manifest's values and returns the received ones.
        let unmounted = !self.o.controls.unguarded;
        let mut cleared = 0usize;
        let mut received: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for f in &found {
            let have = self.ops.limits(&f.dataset)?;
            for k in plan::LIMITS {
                let Some(l) = have.get(k) else {
                    continue;
                };
                // Only a received value in force, or hidden by a local
                // one alone, is returned (`plan::in_force`). A received
                // count limit of none is returned only where a local
                // value hides it and the pool's feature@filesystem_limits
                // is active, so that its source is `received` again as
                // at t and a later receive of a limit takes effect
                // (review of #230 at ffcbcae, P2). `inherit -S` of a
                // count limit activates the feature for good where it is
                // only enabled, and fails (ENOTSUP) where it is disabled
                // (review of #230 at a808d58, F5, and at 898357b, B3):
                // there the local value can only be none, the value in
                // force is none either way, and it is left as it is, not
                // refused. Where the source is already `received` there
                // is nothing to return.
                let returned = match l.received_in_force() {
                    None => false,
                    Some(v)
                        if plan::COUNT_LIMITS.contains(&k) && plan::no_limit(k, v.as_bytes()) =>
                    {
                        l.source == "local" && self.limits_feature()? == "active"
                    }
                    Some(_) => true,
                };
                if returned {
                    received
                        .entry(f.name.clone())
                        .or_default()
                        .insert(k.to_string());
                }
                if !plan::no_limit(k, l.value.as_bytes()) {
                    self.ops.set(&f.dataset, k, "none", unmounted)?;
                    self.look(&format!("set:{k}:{}", f.dataset))?;
                    cleared += 1;
                }
            }
        }
        self.fact("space_none", [cleared.to_string()]);
        self.fact(
            "limits_received",
            [received
                .values()
                .map(BTreeSet::len)
                .sum::<usize>()
                .to_string()],
        );
        Ok((found, received))
    }

    /// The aside step's renames for the members `found` among
    /// `datasets`.
    fn aside_plan(
        &self,
        m: &Manifest,
        found: &[Found],
        datasets: &[Dataset],
    ) -> Result<Vec<(String, String)>, Error> {
        let mut avoid: BTreeSet<String> = datasets.iter().map(|d| d.name.clone()).collect();
        for f in found {
            avoid.insert(plan::mapped(&f.name, &m.pool, &self.o.pool).map_err(Error::Refused)?);
        }
        let current: Vec<&str> = found.iter().map(|f| f.dataset.as_str()).collect();
        Ok(plan::aside_plan(&current, &self.o.pool, &avoid))
    }

    /// Every member but the root moved aside; returns each member's
    /// manifest name and dataset now.
    fn aside(&mut self, m: &Manifest, found: &[Found]) -> Result<Vec<(String, String)>, Error> {
        let datasets = self.ops.datasets(&self.o.pool)?;
        let plan = self.aside_plan(m, found, &datasets)?;
        for (from, to) in &plan {
            self.ops.rename(from, to)?;
        }
        self.fact("aside", [plan.len().to_string()]);
        let to: BTreeMap<&str, &str> = plan.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        Ok(found
            .iter()
            .map(|f| {
                let now = to
                    .get(f.dataset.as_str())
                    .map_or(f.dataset.clone(), |t| t.to_string());
                (f.name.clone(), now)
            })
            .collect())
    }

    fn destroys(&mut self, at: &[(String, String)]) -> Result<(), Error> {
        let keep: BTreeSet<String> = at.iter().map(|(_, d)| d.clone()).collect();
        let plan =
            plan::destroy_plan(&self.ops.datasets(&self.o.pool)?, &keep).map_err(Error::Refused)?;
        for d in &plan {
            self.ops.destroy(d)?;
        }
        self.fact(
            "destroyed",
            std::iter::once(plan.len().to_string()).chain(plan),
        );
        Ok(())
    }

    fn renames(
        &mut self,
        m: &Manifest,
        at: &[(String, String)],
    ) -> Result<Vec<(String, String)>, Error> {
        let plan = plan::rename_plan(at, &m.pool, &self.o.pool).map_err(Error::Refused)?;
        for (from, to) in &plan {
            self.ops.rename(from, to)?;
        }
        self.fact("renamed", [plan.len().to_string()]);
        at.iter()
            .map(|(name, _)| {
                Ok((
                    name.clone(),
                    plan::mapped(name, &m.pool, &self.o.pool).map_err(Error::Refused)?,
                ))
            })
            .collect()
    }

    fn properties(&mut self, m: &Manifest, at: &[(String, String)]) -> Result<(), Error> {
        let mut want = BTreeMap::new();
        for member in &m.members {
            want.insert(
                member.name.clone(),
                plan::text_locals(member).map_err(Error::Refused)?,
            );
        }
        let unmounted = !self.o.controls.unguarded;
        let (mut nset, mut ninh) = (0usize, 0usize);
        let altroot = self.o.altroot.display().to_string();
        for (name, ds) in at {
            let mut have = self.ops.local(ds)?;
            // As stored: a local mount point is read with the altroot
            // before it.
            if let Some(mp) = have.get_mut("mountpoint") {
                if let Ok(text) = std::str::from_utf8(mp) {
                    *mp = plan::strip_altroot(text, &altroot).into_bytes();
                }
            }
            let empty = BTreeMap::new();
            let (sets, inherits) = plan::property_plan(want.get(name).unwrap_or(&empty), &have);
            for (k, v) in &sets {
                self.ops.set(ds, k, v, unmounted)?;
                self.look(&format!("set:{k}:{ds}"))?;
            }
            for k in &inherits {
                self.ops.inherit(ds, k)?;
                self.look(&format!("inherit:{k}:{ds}"))?;
            }
            nset += sets.len();
            ninh += inherits.len();
        }
        self.fact(
            "properties",
            [
                "set".into(),
                nset.to_string(),
                "inherited".into(),
                ninh.to_string(),
            ],
        );
        Ok(())
    }

    /// Every member rolled back to `@t`; then, once the pool has freed
    /// what the destroys and rollbacks released ([`Run::wait_free`]),
    /// the limits the members step set to `none`: the manifest's
    /// values set, and a received value the manifest has no local value
    /// for returned with `zfs inherit -S` ([`plan::limit_plan`], design
    /// §5.4). Every one is tried; where any is refused (a received quota
    /// below what *t* uses), the step ends with an error that names
    /// each refused limit, its dataset and what was tried, all of them
    /// left at `none`. Nothing is mounted until the mount step.
    fn rollback(
        &mut self,
        m: &Manifest,
        at: &[(String, String)],
        snaps: &BTreeMap<String, String>,
        received: &BTreeMap<String, BTreeSet<String>>,
    ) -> Result<(), Error> {
        for (name, ds) in at {
            let t = snaps
                .get(name)
                .ok_or_else(|| Error::Failed(format!("no snapshot of {name}")))?;
            self.ops.rollback(&format!("{ds}@{t}"))?;
        }
        self.fact("rolled_back", [at.len().to_string()]);
        let mut by_name = BTreeMap::new();
        for member in &m.members {
            by_name.insert(member.name.as_str(), member);
        }
        let mut want = Vec::new();
        for (name, ds) in at {
            let local = match by_name.get(name.as_str()) {
                Some(member) => plan::text_locals(member).map_err(Error::Refused)?,
                None => BTreeMap::new(),
            };
            want.push((
                ds.clone(),
                local,
                received.get(name).cloned().unwrap_or_default(),
            ));
        }
        let puts = plan::limit_plan(&want);
        self.wait_free()?;
        let unmounted = !self.o.controls.unguarded;
        let (mut nset, mut nret) = (0usize, 0usize);
        let mut refused = Vec::new();
        for (ds, k, put) in &puts {
            let (r, what) = match put {
                plan::Put::Set(v) => (self.ops.set(ds, k, v, unmounted), format!("set {k}={v}")),
                plan::Put::Return => (self.ops.inherit(ds, k), format!("inherit -S {k}")),
            };
            match r {
                Ok(()) => {
                    match put {
                        plan::Put::Set(_) => nset += 1,
                        plan::Put::Return => nret += 1,
                    }
                    self.look(&format!("space:{k}:{ds}"))?;
                }
                Err(e) => refused.push(format!("{ds} {k} ({what}: {e})")),
            }
        }
        self.fact("space_set", [nset.to_string()]);
        self.fact("limits_returned", [nret.to_string()]);
        if !refused.is_empty() {
            return Err(Error::Failed(format!(
                "{} of the members' limits could not be put back after the rollback, \
                 each left at none: {}",
                refused.len(),
                refused.join("; ")
            )));
        }
        Ok(())
    }

    /// Until the pool has freed what the destroys and rollbacks
    /// released: `zpool wait -t free` slice by slice, with `freeing`
    /// read after each slice that ends first. It fails when `freeing`
    /// has not fallen for [`FREE_STALL_NS`]; a failed read fails it as
    /// itself. Ends with the fact `free_wait NS`.
    fn wait_free(&mut self) -> Result<(), Error> {
        let pool = self.o.pool.clone();
        let t0 = self.ops.now_ns();
        let mut last = self.ops.freeing(&pool)?;
        let mut fell = t0;
        while !self.ops.wait_free(&pool)? {
            let now = self.ops.freeing(&pool)?;
            let t = self.ops.now_ns();
            if now < last {
                fell = t;
            }
            last = now;
            if t.saturating_sub(fell) >= FREE_STALL_NS {
                return Err(Error::Failed(format!(
                    "the pool's freeing has not fallen for {} s (now {now} bytes): the frees \
                     do not end, and every member's limit is left at none",
                    t.saturating_sub(fell) / 1_000_000_000
                )));
            }
        }
        let t1 = self.ops.now_ns();
        self.fact("free_wait", [t1.saturating_sub(t0).to_string()]);
        Ok(())
    }

    /// What was mounted early named and unmounted.
    fn unmount_early(&mut self) -> Result<(), Error> {
        let up = self.ops.mounted(&self.o.pool)?;
        for (source, place) in &up {
            self.ops.unmount(source, place)?;
        }
        self.fact(
            "unmounted_early",
            std::iter::once(up.len().to_string()).chain(up.into_iter().map(|(s, _)| s)),
        );
        Ok(())
    }

    /// Design §5.4 (the lead's ruling on #230 at 5fe5cf4): a member's
    /// content is *t*'s data, and a symbolic link in a parent member
    /// that is mounted (an absolute `/mnt/data` is an ordinary one) is
    /// resolved from the node's root, so a child mounted through it
    /// would land on a path of the node's own. `target`, under the
    /// altroot as written, is resolved with its links followed and must
    /// be under the altroot as its own links resolve it (read once, into
    /// `alt_real`); otherwise the run ends here, before this mount and
    /// any after it. Its error names what was mounted before it; the
    /// run's undo then unmounts that and exports the pool
    /// ([`super::undo::after`]), unless the test hook
    /// `--keep-on-failure` keeps it (the lead's ruling on Q2 of M3.5b's
    /// plan: a failure in the mount step is undone too).
    ///
    /// `target` is ZFS's own value as written in the restore, as `zfs
    /// mount` will walk it (review of #230 at 1960f5b, B1); it holds no
    /// `.` or `..` component, which is refused before any mount. The
    /// browse passes its own target, which it then mounts.
    ///
    /// The check and the mount are two calls, and `zfs mount` resolves
    /// the path again (review of #230 at 1960f5b, D2). What keeps a link
    /// from being put on the path between them is the bar of
    /// [`Run::private`], checked before anything else: no other user can
    /// write in the altroot's private directory or above it (design
    /// §5.4). Root, the agent's own user, other mount namespaces and bind
    /// mounts are not covered, as the design says.
    ///
    /// Two effects of a link that stays inside the altroot, which is
    /// followed (the lead's ruling at 1960f5b): `zfs mount` makes the
    /// missing directories of the target, which can land inside another
    /// member's live data; and a later mount can cover an earlier one
    /// when a link reverses the nesting. Both stay inside the altroot.
    fn through_links(&mut self, who: &str, target: &Path) -> Result<(), Error> {
        let real = self.ops.real_path(target)?;
        self.inside(who, target, &real)
    }

    /// The half of [`Run::through_links`] that judges: `real`, `target`
    /// with its links followed, must be under the altroot. The
    /// directories `zfs mount` makes on the way are then on the way to
    /// `real` too, since no mount point with a `.` or `..` component
    /// reaches this check ([`plan::under`]; design §5.4).
    fn inside(&self, who: &str, target: &Path, real: &Path) -> Result<(), Error> {
        let alt = self
            .alt_real
            .as_ref()
            .ok_or_else(|| Error::Failed("the altroot was not checked before the mounts".into()))?;
        if !real.starts_with(alt) {
            return Err(Error::Failed(format!(
                "{who}: its mount point {} is {} with its links followed, not under the \
                 altroot {}; it was not mounted, nor anything after it in the order",
                target.display(),
                real.display(),
                alt.display()
            )));
        }
        Ok(())
    }

    fn mount(&mut self, m: &Manifest, at: &[(String, String)]) -> Result<(), Error> {
        let local = local_canmount(m)?;
        let altroot = self.o.altroot.display().to_string();
        // The one rule for a member's place, shared with the premise and
        // the browse; the restored pool's root is its own name.
        let pool = self.o.pool.clone();
        let (places, (received, received_canmount)) = self.mount_places(m, at, &pool)?;
        let mut items = Vec::new();
        let mut differ = Vec::new();
        let mut refused_places = Vec::new();
        for (name, ds) in at {
            let Some(cm_local) = local.get(name) else {
                continue;
            };
            let canmount = plan::effective_canmount(
                cm_local.as_deref(),
                received_canmount.get(name).map(String::as_str),
            );
            let at = self.ops.mountpoint(ds)?;
            let zfs = plan::strip_altroot(&at, &altroot);
            // Where ZFS would mount a member that mounts must be its
            // place, or nothing is mounted at all. One whose canmount in
            // force is not on is not mounted, and only passes its place
            // on (design §5.4).
            if plan::mounted_by(&canmount) {
                let place = places.get(name).cloned().flatten();
                let agree = match &place {
                    Some(p) => plan::same_place(p, &zfs),
                    None => !zfs.starts_with('/'),
                };
                // A place or ZFS's value with a `.` or `..` component is
                // refused (design §5.4; review of #230 at 898357b, B1, and
                // the lead's ruling on its look at efbfe31, B-2): checked
                // as the browse checks it, before anything is mounted.
                // Any member that mounts (design §5.4, as the lead ruled
                // after #230 at 0ce4c60): a member that does not is never
                // given to `zfs mount`, and what its children inherit is
                // checked as their own value.
                for p in place.iter().chain(std::iter::once(&zfs)) {
                    if p.starts_with('/') {
                        if let Err(e) = plan::under(&self.o.altroot, p) {
                            refused_places.push(format!("{name}: {e}"));
                        }
                    }
                }
                if !agree {
                    differ.push((
                        name.clone(),
                        place.unwrap_or_else(|| "none".into()),
                        zfs.clone(),
                    ));
                }
            }
            items.push(MountItem {
                dataset: ds.clone(),
                canmount,
                local: cm_local.is_some(),
                mountpoint: zfs,
                at,
            });
        }
        self.fact(
            "places_received",
            std::iter::once(received.len().to_string()).chain(received.keys().cloned()),
        );
        self.fact(
            "canmount_received",
            std::iter::once(received_canmount.len().to_string())
                .chain(received_canmount.iter().map(|(n, v)| format!("{n}:{v}"))),
        );
        if !refused_places.is_empty() {
            // Never passed by a control: no step skipped makes a refused
            // mount point something to look at.
            refused_places.dedup();
            return Err(Error::Failed(format!(
                "{} of the members' mount points, places or ZFS's values, are refused (design §5.4), and nothing was mounted: {}",
                refused_places.len(),
                refused_places.join(", ")
            )));
        }
        if !differ.is_empty() {
            // A control that skips a step leaves the pool unlike t on
            // purpose: the rig is to see where it then mounts.
            if self.o.controls.skip.is_empty() {
                let named: Vec<String> = differ
                    .iter()
                    .map(|(n, p, z)| format!("{n} (its place {p}, ZFS's {z})"))
                    .collect();
                return Err(Error::Failed(format!(
                    "{} of the members would mount elsewhere than their place, and nothing was mounted: {}",
                    differ.len(),
                    named.join(", ")
                )));
            }
            self.fact(
                "places_differ",
                std::iter::once(differ.len().to_string())
                    .chain(differ.iter().map(|(n, p, z)| format!("{n}:{p}:{z}"))),
            );
        }
        let (mut by_canmount, mut explicit) = (0usize, 0usize);
        let mut up_so_far: Vec<String> = Vec::new();
        for item in plan::mount_order(items) {
            match self.mount_one(&item) {
                Ok(None) => {}
                Ok(Some(by)) => {
                    if by {
                        by_canmount += 1;
                    } else {
                        explicit += 1;
                    }
                    up_so_far.push(item.dataset.clone());
                }
                Err(e) => {
                    // What stays mounted, and that the rest are not, for
                    // a refusal of the check and a failure of `zfs set`,
                    // `inherit` or `mount` alike (review of #230 at
                    // 1960f5b, S2, and at efbfe31, defect 4).
                    self.fact(
                        "mounted_before_refusal",
                        std::iter::once(up_so_far.len().to_string()).chain(up_so_far.clone()),
                    );
                    let Error::Failed(why) = e else {
                        return Err(e);
                    };
                    let kept = if up_so_far.is_empty() {
                        "none".to_string()
                    } else {
                        up_so_far.join(" ")
                    };
                    return Err(Error::Failed(format!(
                        "{why}; mounted before it: {kept}; the members after it in the \
                         order were not mounted (canmount=off)"
                    )));
                }
            }
        }
        self.fact(
            "mounted",
            [
                (by_canmount + explicit).to_string(),
                "by_canmount".into(),
                by_canmount.to_string(),
                "explicit".into(),
                explicit.to_string(),
            ],
        );
        Ok(())
    }

    /// One member of the mount step: checked, its `canmount` set or
    /// inherited, and mounted where it mounts. `Ok(None)` for one that
    /// does not mount, `Ok(Some(true))` for one its `canmount` mounted,
    /// `Ok(Some(false))` for one `zfs mount` mounted.
    fn mount_one(&mut self, item: &plan::MountItem) -> Result<Option<bool>, Error> {
        // Where the mount lands, links followed, now that its parents
        // are mounted, and before its canmount is touched, which can
        // mount it ([`Run::through_links`]). The path is ZFS's own, as
        // written (review of #230 at 1960f5b, B1), with no `.` or `..`.
        if item.mounts() {
            self.through_links(&item.dataset, &PathBuf::from(&item.at))?;
        }
        // The manifest's canmount is set; where it has none, the
        // members step's guard is cleared with `inherit -S`, which
        // returns a received value, else the default `on`: a replica's
        // `off` or `noauto` is carried as it is.
        if item.local {
            self.ops
                .set(&item.dataset, plan::CANMOUNT, &item.canmount, false)?;
        } else {
            self.ops.inherit(&item.dataset, plan::CANMOUNT)?;
        }
        if !item.mounts() {
            return Ok(None);
        }
        let up: BTreeSet<String> = self
            .ops
            .mounted(&self.o.pool)?
            .into_iter()
            .map(|(s, _)| s)
            .collect();
        if up.contains(&item.dataset) {
            return Ok(Some(true));
        }
        self.ops.mount(&item.dataset)?;
        Ok(Some(false))
    }

    /// For the members of `at` that `local` names (the file systems,
    /// each with the manifest's local `canmount`): the received
    /// `mountpoint` in force, the altroot taken off, and, where the
    /// manifest has no local `canmount`, the received `canmount` in
    /// force ([`plan::Received::in_force`]), both by manifest name.
    fn received_in_force(
        &mut self,
        at: &[(String, String)],
        local: &BTreeMap<String, Option<String>>,
        altroot: &str,
    ) -> Result<ReceivedInForce, Error> {
        let mut mountpoint = BTreeMap::new();
        let mut canmount = BTreeMap::new();
        for (name, ds) in at {
            let Some(cm_local) = local.get(name) else {
                continue;
            };
            let mp = self.ops.received(ds, "mountpoint")?;
            if let Some(v) = mp.in_force() {
                mountpoint.insert(name.clone(), plan::strip_altroot(v, altroot));
            }
            if cm_local.is_none() {
                let cm = self.ops.received(ds, plan::CANMOUNT)?;
                if let Some(v) = cm.in_force() {
                    canmount.insert(name.clone(), v.to_string());
                }
            }
        }
        Ok((mountpoint, canmount))
    }

    fn restore(&mut self) -> Result<(), Error> {
        let log = self
            .o
            .log
            .clone()
            .ok_or_else(|| Error::Failed("a restore needs its local log device".into()))?;
        self.private()?;
        let (r, guid) = self.common(false)?;
        let m = &r.manifest;
        let pool = self.o.pool.clone();
        if self.o.controls.mount_early {
            self.ops.mount(&pool)?;
        }
        self.look("import")?;
        self.premises(m)?;
        // Barred during a hold (M3.8, step 6), before the record says
        // log-add: the undo then clears no label.
        if let Some(why) = hold::bar(self.ops.status(), |held| {
            hold::why_barred(Barred::Add, &pool, held)
        }) {
            return Err(Error::Barred(why));
        }
        self.keep(State::LogAdd, guid)?;
        self.step("log", |s| {
            s.ops.add_log(&pool, &log)?;
            s.fact("log_added", [log.as_str()]);
            Ok(())
        })?;
        self.look("log")?;
        let others = self.step("holds", |s| s.holds())?.unwrap_or_default();
        self.look("holds")?;
        let (found, received) = self
            .step("members", |s| s.restore_members(m, &others))?
            .ok_or_else(|| refused("no members"))?;
        self.look("members")?;
        let snaps: BTreeMap<String, String> = found
            .iter()
            .map(|f| {
                let t = f.snapshot.split_once('@').map_or("", |(_, t)| t);
                (f.name.clone(), t.to_string())
            })
            .collect();
        let mut at: Vec<(String, String)> = found
            .iter()
            .map(|f| (f.name.clone(), f.dataset.clone()))
            .collect();
        if let Some(moved) = self.step("aside", |s| s.aside(m, &found))? {
            at = moved;
        }
        self.look("aside")?;
        self.step("destroys", |s| s.destroys(&at))?;
        self.look("destroys")?;
        if let Some(back) = self.step("renames", |s| s.renames(m, &at))? {
            at = back;
        }
        self.look("renames")?;
        self.step("properties", |s| s.properties(m, &at))?;
        self.look("properties")?;
        self.step("rollback", |s| s.rollback(m, &at, &snaps, &received))?;
        self.look("rollback")?;
        let early = std::mem::take(&mut self.early);
        self.fact(
            "mounted_early",
            std::iter::once(early.len().to_string()).chain(early),
        );
        self.unmount_early()?;
        self.keep(State::Done, guid)?;
        self.step("mount", |s| s.mount(m, &at))?;
        Ok(())
    }

    fn browse(&mut self) -> Result<(), Error> {
        self.private()?;
        let (r, guid) = self.common(true)?;
        let m = &r.manifest;
        let (found, _) = self.members(m, false)?;
        self.keep(State::Done, guid)?;
        let head = self.o.controls.head;
        self.step("mount", |s| {
            let at: Vec<(String, String)> = found
                .iter()
                .map(|f| (f.name.clone(), f.dataset.clone()))
                .collect();
            let (places, (received, received_canmount)) = s.mount_places(m, &at, &m.pool)?;
            s.fact(
                "places_received",
                std::iter::once(received.len().to_string()).chain(received.keys().cloned()),
            );
            s.fact(
                "canmount_received",
                std::iter::once(received_canmount.len().to_string())
                    .chain(received_canmount.iter().map(|(n, v)| format!("{n}:{v}"))),
            );
            let cur: BTreeMap<&str, &Found> = found.iter().map(|f| (f.name.as_str(), f)).collect();
            let mut todo: Vec<(&String, &String)> = places
                .iter()
                .filter_map(|(n, p)| p.as_ref().map(|p| (n, p)))
                .filter(|(n, _)| cur.contains_key(n.as_str()))
                .collect();
            todo.sort_by(|a, b| plan::place_order(a.1, b.1).then(a.0.cmp(b.0)));
            // Every place is checked before the first mount (review of
            // #230 at 898357b, B1).
            let todo = todo
                .into_iter()
                .map(|(name, place)| {
                    plan::under(&s.o.altroot, place)
                        .map(|t| (name, place, t))
                        .map_err(|e| Error::Refused(format!("{name}: {e}")))
                })
                .collect::<Result<Vec<_>, _>>()?;
            let mut n = 0usize;
            for (name, place, target) in todo {
                // The control: a directory of the snapshot can since have
                // become a file in the live parent, or a link there can
                // dangle; nothing can be mounted at that place, and the
                // member is skipped as one whose mount fails is (review
                // of #230). A place that leads out still ends the run.
                let real = match s.ops.real_path(&target) {
                    Ok(real) => real,
                    Err(e) if head => {
                        s.fact("browse_unplaced", [name.clone(), e.to_string()]);
                        continue;
                    }
                    Err(e) => return Err(e),
                };
                s.inside(name, &target, &real)?;
                let f = cur[name.as_str()];
                let source = if head { &f.dataset } else { &f.snapshot };
                match s.ops.mount_read_only(source, &target) {
                    Ok(()) => {}
                    // The control: the live parent, mounted read-only,
                    // need not hold the place it had at t.
                    Err(e) if head => {
                        s.fact("browse_unplaced", [name.clone(), e.to_string()]);
                        continue;
                    }
                    Err(e) => return Err(e),
                }
                s.fact(
                    "browse_mount",
                    [name.as_str(), source.as_str(), place.as_str()],
                );
                n += 1;
            }
            s.fact("mounted", [n.to_string()]);
            Ok(())
        })?;
        Ok(())
    }
}

/// Restore `o.snapshot` as the pool `o.pool` (design §5.4).
pub fn restore<O: Ops>(ops: &mut O, o: &Options) -> Result<(), Error> {
    Run {
        ops,
        o,
        early: Vec::new(),
        seen: BTreeSet::new(),
        limits_feature: None,
        alt_real: None,
        datasets: 0,
    }
    .restore()
}

/// Show `o.snapshot` read-only: each member's `@t` mounted at its place
/// at *t*, under the altroot (design §5.4).
pub fn browse<O: Ops>(ops: &mut O, o: &Options) -> Result<(), Error> {
    Run {
        ops,
        o,
        early: Vec::new(),
        seen: BTreeSet::new(),
        limits_feature: None,
        alt_real: None,
        datasets: 0,
    }
    .browse()
}
