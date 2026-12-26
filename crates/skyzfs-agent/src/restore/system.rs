//! [`Ops`] on the machine: `skyzfsd clone` and `skyzfsd serve` for the
//! clone (the lead's ruling on the plan of M3.5, point 1), the GUID tool
//! through `skyzfs-reguid-launch`, and the `zfs` and `zpool` commands,
//! each within a time limit, in the locale `C` ([`Host`]).
//!
//! # What each call runs
//!
//! - [`Ops::resolve`]: `skyzfsd clone --dir WORK/vol --endpoint URL
//!   --bucket B --volume CLONE --from SOURCE --snapshot T --manifest-out
//!   WORK/manifest --run-dir RUN`. The daemon reads the snapshot's row,
//!   checks the manifest against it, pins the snapshot for the clone,
//!   makes the clone in object storage and a cache volume of it in
//!   `WORK/vol` ([`clone_line`] reads its line, which names the cut's
//!   group). The agent has no reader of object storage of its own.
//! - [`Ops::clone_volume`]: `skyzfsd serve --dir WORK/vol --run-dir
//!   RUN`, with `--hydrate[=MIB]` where the restore was given it
//!   ([`serve_args`]), started in a process group of its own with its
//!   output in `WORK/serve.out` and `WORK/serve.err`, and left running: the
//!   restored pool's device is the one it serves. Its first line,
//!   `ready /dev/ublkbN` ([`ready_line`]), is waited for, at most
//!   [`Limits::serve`]; its pid is written to `WORK/serve.pid`. The
//!   four label areas are then read from the device.
//! - [`Ops::imported_leaves`]: `zpool status -P -L` of every pool; each
//!   word that begins a vdev's line with `/` is a leaf, and its device
//!   number is read by `stat` ([`status_leaves`]). A leaf that is a
//!   regular file is left out: it cannot be the clone's block device.
//! - [`Ops::run_tool`]: the configuration written to `WORK/config`
//!   (mode 0400), then `LAUNCHER UID:GID TOOL MAJOR:MINOR WORK/config
//!   EXPECTED NEW NAME`, UID:GID the tool's own ids ([`Setup::tool_ids`]).
//! - [`Ops::import`]: `zpool import -d WORK/dev -o cachefile=none -N -R
//!   ALTROOT [-o readonly=on] GUID POOL`, where `WORK/dev` holds one
//!   entry, a link to the clone's device, so that no other device is
//!   scanned. No `-f`: the tool exported the pool (this module's
//!   reading; the stand-in forced the read-only import).
//! - [`Ops::add_log`]: `zpool add POOL log DEVICE`, without `-f`: a
//!   device that holds a label or a file system is refused by ZFS, and
//!   a person decides.
//! - [`Ops::status`]: no command; the clone's
//!   daemon's status file ([`crate::hold::STATUS`]) in the volume's
//!   directory under the run directory
//!   ([`skyzfs_control::volume_run_dir`] of `WORK/vol`), read as the
//!   agent reads its own volume's ([`crate::hold::read`]), just before
//!   `zpool add`, which is barred while a write is held (M3.8, step 6).
//!   The undo's `zpool labelclear` is not barred: it is not among the
//!   commands of M3.8a, and it takes no imported pool's config lock.
//! - [`Ops::inherit`]: `zfs inherit -S PROP DATASET`, back to a value
//!   received with a send, or else inherited or the default (design
//!   §5.4). Plain `zfs inherit` would hide a received value, and it
//!   refuses the limits; with `-S`, libzfs, `zfs` and the kernel
//!   (`zfs_ioc_inherit_prop`) refuse only `volsize` and `version`
//!   (OpenZFS's source; no kernel run of this module has shown it yet).
//! - [`Ops::limits`]: `zfs get -H -p -o property,value,received,source
//!   LIMITS DATASET`, each of the six lines checked
//!   ([`plan::limit_lines`]).
//! - [`Ops::wait_free`]: `zpool wait -t free POOL` for at most
//!   [`FREE_SLICE`]. Past it the command is killed, as [`Host::run`]
//!   kills one past its limit, and the call answers `false`; the wait
//!   is in the kernel's interruptible sleep (`cv_wait_sig`), so it ends
//!   at once, and the host counts it among its children left running
//!   until it is reaped. [`Ops::freeing`]: `zpool get -H -p -o value
//!   freeing POOL`, one number and a newline, or the read fails.
//! - [`Ops::received`]: `zfs get -H -o received,source PROP DATASET`,
//!   one line of two fields read by [`plan::received_line`]; `-` is
//!   none. A received path reads under the altroot as a local one does
//!   (libzfs's `zfs_prop_get_recvd` goes through `zfs_prop_get`), and
//!   the run takes the altroot off ([`plan::strip_altroot`]).
//!   [`Ops::feature`]: `zpool get -H -o value feature@NAME POOL`,
//!   `disabled`, `enabled` or `active` and a newline.
//! - [`Ops::real_path`]: no command; [`real_path`], `lstat` up to the
//!   deepest part that exists, then `realpath(3)` of it.
//! - The rest are the commands their docs name, with `-H` and `-p`
//!   where they read.
//!
//! A command that does not end 0 is [`Error::Failed`], with its words.
//!
//! # The holds' lines
//!
//! `zfs holds -H` prints `SNAPSHOT\tTAG\tWHEN`, and a tag may hold a tab
//! or a newline. Here every line must be three fields and name a
//! snapshot asked for, or the read fails ([`hold_lines`]). A forged
//! line can still add a hold that is not there, which makes the restore
//! release a tag that is not held (an error) or refuse for a hold that
//! is not there: never one that hides a hold, since a forged line only
//! adds. The clone's pool is the restore's own; a person releases such
//! a tag by hand. The count against `userrefs` that the publish's reads
//! make ([`crate::zfs::cli`]) is not made here.
//!
//! # Local properties
//!
//! Read as the publisher reads them ([`crate::zfs::cli`], "The
//! manifest's read"; review of #230, D4), since a value may hold a
//! newline and a tab: `zfs get -H -p -s local -o name,property all DS`
//! lists the pairs (names hold neither), `zfs get -H -p -s local -o
//! name,property,value all DS` reads the values, taken only where its
//! lines name exactly those pairs in their order, and otherwise each
//! value is read alone, `zfs get -H -p -o value PROPERTY DS`, which
//! prints it and one newline. A value that still cannot be read fails
//! the read. So a value with a newline is read whole, and a forged line
//! sets nothing ([`local_values`]).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write as _};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use super::plan::{self, Dataset, Snap};
use super::run::{Areas, Clone, Error, Ops, Resolved};
use super::undo::{self, Found, Record, State, Undo};
use crate::host::{Host, Node, Output};
use crate::keys::Keyed;
use crate::manifest::Manifest;
use crate::zfs::cli::{holds_batches, match_values, parse_pairs, VALUE_MOST};

/// The time limits of the commands, provisional (no figure of a run
/// sets them yet). A command that reads or changes the pool has a limit
/// that grows with the count of datasets, as far as the run has read
/// it, up to a most (the lead's ruling on M3.5b's plan, point 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// `skyzfsd clone`: a place in object storage and four labels read.
    pub clone: Duration,
    /// From `skyzfsd serve`'s start to its `ready` line.
    pub serve: Duration,
    /// The GUID tool.
    pub tool: Duration,
    /// A command that reads.
    pub read: Duration,
    /// A command that changes the pool (import, destroy, rollback...).
    pub change: Duration,
    /// What `read` and `change` grow by for each dataset of the count
    /// ([`Ops::scale`]; the lead's ruling on M3.5b's plan, point 3).
    pub per_dataset: Duration,
    /// The most `read` grows to, and the limit of the list of the pool's
    /// snapshots, whose count nothing has read (`System::snapshots_limit`).
    pub read_most: Duration,
    /// The most `change` grows to.
    pub change_most: Duration,
    /// How long `skyzfsd delete --clone` is tried again while it says the
    /// clone is in use (exit 5): a lease that a killed serve left runs
    /// out after skyzfsd's lease time (30 s by default).
    pub delete_in_use: Duration,
    /// The pause between two tries of an in-use delete.
    pub delete_wait: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            clone: Duration::from_secs(600),
            serve: Duration::from_secs(120),
            tool: Duration::from_secs(300),
            read: Duration::from_secs(300),
            change: Duration::from_secs(900),
            per_dataset: Duration::from_millis(200),
            read_most: Duration::from_secs(35 * 60),
            change_most: Duration::from_secs(60 * 60),
            delete_in_use: Duration::from_secs(90),
            delete_wait: Duration::from_secs(5),
        }
    }
}

/// How long one `zpool wait -t free` runs before the rollback step reads
/// the pool's `freeing` ([`super::run::FREE_STALL_NS`]); the wait has no
/// total limit.
pub const FREE_SLICE: Duration = Duration::from_secs(10);

/// Where the restore's files are, and the programs it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setup {
    /// `skyzfsd`.
    pub skyzfsd: String,
    /// `skyzfs-reguid-launch`, an absolute path.
    pub launcher: PathBuf,
    /// The GUID tool, an absolute path.
    pub tool: PathBuf,
    /// The user and group ids the launcher runs the tool under.
    pub tool_ids: (u32, u32),
    /// The object storage's endpoint.
    pub endpoint: String,
    /// The bucket.
    pub bucket: String,
    /// The volume that published the snapshot.
    pub source: String,
    /// The clone's name in object storage.
    pub clone: String,
    /// The daemons' run directory.
    pub run_dir: PathBuf,
    /// The restore's own directory, missing or empty at the start.
    pub work: PathBuf,
    /// `--hydrate[=MIB]` (M3.7): passed to the daemon's `serve`, which
    /// hydrates the clone's volume in the background and promotes it;
    /// `Some(None)` bare (the daemon's rate), `Some(Some(MIB))` with a
    /// rate. `None`: not given.
    pub hydrate: Option<Option<u64>>,
}

/// The arguments of the `skyzfsd serve` of a restore
/// ([`Ops::clone_volume`]): `serve --dir VOL --run-dir RUN`, and
/// `--hydrate` or `--hydrate=MIB` where the restore was given it.
pub fn serve_args(s: &Setup) -> Vec<std::ffi::OsString> {
    let mut args: Vec<std::ffi::OsString> = vec![
        "serve".into(),
        "--dir".into(),
        s.volume().into(),
        "--run-dir".into(),
        s.run_dir.clone().into(),
    ];
    match s.hydrate {
        None => {}
        Some(None) => args.push("--hydrate".into()),
        Some(Some(mib)) => args.push(format!("--hydrate={mib}").into()),
    }
    args
}

impl Setup {
    /// The clone's volume.
    pub fn volume(&self) -> PathBuf {
        self.work.join("vol")
    }
}

/// The test hook's pause: at each of `points`, the line `paused POINT`,
/// then a wait until `file` is there, which is then removed, and the
/// line `resumed POINT`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pause {
    /// The points ([`super::run`]'s looks).
    pub points: BTreeSet<String>,
    /// The file that lets the restore go on.
    pub file: PathBuf,
}

/// [`Ops`] on the machine ([module docs](self)).
pub struct System<H: Host> {
    host: H,
    setup: Setup,
    limits: Limits,
    pause: Option<Pause>,
    out: Box<dyn FnMut(&str)>,
    /// The serve started, kept so that it is not reaped as a zombie by
    /// nothing; it is never waited for once ready, but by the undo.
    serve: Option<Child>,
    /// The count of datasets the limits grow with ([`Ops::scale`]).
    datasets: u64,
    /// The record's fields but its state and GUID ([`Ops::keep`]):
    /// `None` keeps no record (the tests of the commands alone).
    record: Option<Record>,
    /// The test hook `--kill-at`: the point, and what kills the agent.
    kill: Option<(String, Die)>,
    /// The mount table read (`/proc/self/mounts`; another in the tests).
    mount_table: PathBuf,
    /// What each `skyzfsd` that opens the clone or its source is handed
    /// ([`crate::keys`]): plain unless [`System::with_keys`].
    keyed: Keyed,
}

/// What the test hook `--kill-at` calls at its point with the line to
/// print: it kills the agent and does not return.
pub type Die = Box<dyn FnMut(&str)>;

impl<H: Host> System<H> {
    /// The adapter on `host`; each line of the output to `out`.
    pub fn new(
        host: H,
        setup: Setup,
        limits: Limits,
        pause: Option<Pause>,
        out: Box<dyn FnMut(&str)>,
    ) -> Self {
        System {
            host,
            setup,
            limits,
            pause,
            out,
            serve: None,
            datasets: 0,
            record: None,
            kill: None,
            mount_table: PathBuf::from("/proc/self/mounts"),
            keyed: Keyed::plain(),
        }
    }

    /// Each `skyzfsd clone`, `serve` and `delete --clone` handed `keyed`
    /// ([`crate::keys`]: its words after the command's own, the passphrase
    /// piped where the source is standard input or the environment, the
    /// environment source's variable removed).
    pub fn with_keys(mut self, keyed: Keyed) -> Self {
        self.keyed = keyed;
        self
    }

    /// The mounts read from `path` and not `/proc/self/mounts`.
    #[cfg(test)]
    fn with_mount_table(mut self, path: PathBuf) -> Self {
        self.mount_table = path;
        self
    }

    /// The mount table's text.
    fn mount_table(&self) -> Result<String, Error> {
        fs::read_to_string(&self.mount_table)
            .map_err(|e| Error::Failed(format!("{}: {e}", self.mount_table.display())))
    }

    /// Keep the cleanup record in the work directory ([`super::undo`]):
    /// `record`'s fields, with the state and GUID [`Ops::keep`] gives.
    pub fn with_record(mut self, record: Record) -> Self {
        self.record = Some(record);
        self
    }

    /// The test hook `--kill-at POINT`: `die` is called with the line
    /// [`kill_line`] when `point` is reached.
    pub fn with_kill(mut self, point: String, die: Die) -> Self {
        self.kill = Some((point, die));
        self
    }

    /// The limit of a command that reads, grown with the count.
    fn read_limit(&self) -> Duration {
        let l = &self.limits;
        crate::zfs::cli::grown(
            l.read,
            l.per_dataset,
            l.read_most.max(l.read),
            self.datasets,
        )
    }

    /// The limit of the list of the pool's snapshots ([`Ops::snapshots`]):
    /// the most of a command that reads. The list walks every snapshot,
    /// fetching from object storage on a cold cache, and nothing the run
    /// has read says how many there are; a count of them is the same walk.
    /// The publisher's count has its longest limit for the same reason
    /// (`Zfs::count` of [`crate::zfs::cli`]). With 11 011 snapshots at a
    /// 100 ms origin the list passed 302.2 s in 3 restores of 4 (#412).
    fn snapshots_limit(&self) -> Duration {
        self.limits.read_most.max(self.limits.read)
    }

    /// The limit of a command that changes the pool, grown with the count.
    fn change_limit(&self) -> Duration {
        let l = &self.limits;
        crate::zfs::cli::grown(
            l.change,
            l.per_dataset,
            l.change_most.max(l.change),
            self.datasets,
        )
    }

    /// The pid of the serve this restore started, if it did.
    pub fn serve_pid(&self) -> Option<u32> {
        self.serve.as_ref().map(Child::id)
    }

    /// `skyzfsd args`, the key's words after `args` ([`System::with_keys`]),
    /// the passphrase on its standard input where there is one to pipe,
    /// and the environment source's variable removed.
    fn run_keyed(&mut self, args: &[&str], limit: Duration) -> Result<Output, Error> {
        let program = self.setup.skyzfsd.clone();
        let mut words: Vec<&str> = args.to_vec();
        words.extend(self.keyed.words().iter().map(String::as_str));
        self.host
            .run_keyed(
                &program,
                &words,
                self.keyed.stdin(),
                self.keyed.withheld(),
                limit,
            )
            .map_err(|e| Error::Failed(format!("{program} {}: {e}", args.join(" "))))
    }

    fn run(&mut self, program: &str, args: &[&str], limit: Duration) -> Result<Output, Error> {
        self.host
            .run(program, args, &[], limit)
            .map_err(|e| Error::Failed(format!("{program} {}: {e}", args.join(" "))))
    }

    /// `program args`, which must end 0: its standard output.
    fn must(&mut self, program: &str, args: &[&str], limit: Duration) -> Result<String, Error> {
        let out = self.run(program, args, limit)?;
        if out.code != Some(0) {
            return Err(Error::Failed(said(program, args, &out)));
        }
        String::from_utf8(out.stdout).map_err(|_| {
            Error::Failed(format!(
                "{program} {}: its output is not UTF-8",
                args.join(" ")
            ))
        })
    }

    fn zfs(&mut self, args: &[&str]) -> Result<String, Error> {
        let limit = self.change_limit();
        self.must("zfs", args, limit)
    }

    fn read(&mut self, program: &str, args: &[&str]) -> Result<String, Error> {
        let limit = self.read_limit();
        self.must(program, args, limit)
    }

    /// `program args`, which must end 0: its standard output's bytes.
    fn read_bytes(&mut self, program: &str, args: &[&str]) -> Result<Vec<u8>, Error> {
        let limit = self.read_limit();
        let out = self.run(program, args, limit)?;
        if out.code != Some(0) {
            return Err(Error::Failed(said(program, args, &out)));
        }
        Ok(out.stdout)
    }
}

/// A failed command's words: the command, its status and the end of
/// its standard error (or output).
fn said(program: &str, args: &[&str], out: &Output) -> String {
    let words = if out.stderr.is_empty() {
        &out.stdout
    } else {
        &out.stderr
    };
    let text = String::from_utf8_lossy(words);
    let text = text.trim();
    let tail: String = {
        let n = text.chars().count();
        text.chars().skip(n.saturating_sub(600)).collect()
    };
    let status = out
        .code
        .map_or_else(|| "a signal".to_string(), |c| format!("status {c}"));
    format!("{program} {}: {status}: {tail}", args.join(" "))
}

/// The error of a `skyzfsd` child that ended with `code`, `why` in
/// words: its 19, the passphrase does not open the volume
/// ([`Error::DoesNotOpen`]); its 20, refs refused by `refs.mark`
/// ([`Error::RefsRefused`]); any other, a failure (the daemon plan's
/// §1.2, M4.5f9).
pub fn child_failed(code: Option<i32>, why: String) -> Error {
    match code {
        Some(19) => Error::DoesNotOpen(why),
        Some(20) => Error::RefsRefused(why),
        _ => Error::Failed(why),
    }
}

/// The group named on `skyzfsd clone`'s line (`cloned ...: ..., the
/// pool's transaction group G[...]`). Only the one line that starts
/// `cloned ` is read, and the phrase must be on it once: a `--dir` path
/// that holds the phrase is refused, not read first (review of #230,
/// N1).
pub fn clone_line(out: &str) -> Result<u64, String> {
    let at = "the pool's transaction group ";
    let lines: Vec<&str> = out.lines().filter(|l| l.starts_with("cloned ")).collect();
    let [line] = lines[..] else {
        return Err(format!(
            "skyzfsd clone printed {} lines that start `cloned `, not one: {}",
            lines.len(),
            out.trim()
        ));
    };
    let found: Vec<usize> = line.match_indices(at).map(|(i, _)| i).collect();
    let i = match found[..] {
        [i] => i,
        [] => {
            return Err(format!(
                "skyzfsd clone's line names no transaction group (a skyzfsd older than this \
                 agent?): {}",
                line.trim()
            ))
        }
        _ => {
            return Err(format!(
                "skyzfsd clone's line names a transaction group more than once: {}",
                line.trim()
            ))
        }
    };
    // The group runs to a comma, a space or the end of the line, and is
    // decimal digits only: `812x` or `+812` is not read as 812.
    let word = line[i + at.len()..]
        .split(|c: char| c == ',' || c.is_whitespace())
        .next()
        .unwrap_or_default();
    if word.is_empty() || !word.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "skyzfsd clone's group cannot be read: {}",
            line.trim()
        ));
    }
    word.parse()
        .map_err(|_| format!("skyzfsd clone's group cannot be read: {}", line.trim()))
}

/// The device of `skyzfsd serve`'s line `ready /dev/ublkbN`, where
/// `out` holds it as a whole line.
pub fn ready_line(out: &str) -> Option<&str> {
    // Only whole lines: the file may be read as the line is written.
    let whole = &out[..out.rfind('\n')?];
    whole
        .lines()
        .find_map(|l| l.strip_prefix("ready "))
        .filter(|d| d.starts_with("/dev/") && !d.contains(char::is_whitespace))
}

/// The leaves of `zpool status -P -L`: the first word of each line of
/// a pool's configuration that begins with `/`.
pub fn status_leaves(status: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in status.lines() {
        let s = line.trim();
        if s.starts_with("config:") {
            inside = true;
            continue;
        }
        if s.starts_with("errors:") || s.starts_with("pool:") {
            inside = false;
            continue;
        }
        if inside {
            if let Some(word) = s.split_whitespace().next() {
                if word.starts_with('/') {
                    out.push(word.to_string());
                }
            }
        }
    }
    out
}

/// Undo the mount table's escapes (`\040` and the like).
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\'
            && i + 3 < b.len()
            && b[i + 1..i + 4].iter().all(u8::is_ascii_digit)
            && b[i + 1..i + 4].iter().all(|c| *c <= b'7')
        {
            let v = u32::from(b[i + 1] - b'0') * 64
                + u32::from(b[i + 2] - b'0') * 8
                + u32::from(b[i + 3] - b'0');
            if let Ok(v) = u8::try_from(v) {
                out.push(v);
                i += 4;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `path`, absolute, resolved as the kernel and libzfs's `mkdirp`
/// walk it ([`Ops::real_path`]): one component at a time from the root,
/// each looked at with `lstat`. A symbolic link is replaced by its
/// target where it is met (from the root if absolute, else from the
/// directory that holds it), so a `..` after it applies to where it
/// led (review of #230 at 1960f5b, B1); `.` is dropped; `..` takes the
/// last component off what is resolved, which holds no link; a
/// component that does not exist is kept, as the directory a mount
/// would make. A component that a link named and that does not exist
/// is a dangling link: an error, as `mkdir -p` fails on one. More than
/// 40 links is a loop (ELOOP). A component that exists and is not a
/// directory, the last one too, is an error (ENOTDIR), so that a `..`
/// after a file is never taken off by text where the kernel would fail
/// (review of #230 at efbfe31, defect 1).
pub fn real_path(path: &Path) -> std::io::Result<PathBuf> {
    use std::collections::VecDeque;
    use std::path::Component;
    if !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not absolute", path.display()),
        ));
    }
    // (component, whether a link's target named it)
    let mut todo: VecDeque<(std::ffi::OsString, bool)> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some((n.to_os_string(), false)),
            Component::ParentDir => Some(("..".into(), false)),
            _ => None,
        })
        .collect();
    let mut done = PathBuf::from("/");
    let mut links = 0usize;
    while let Some((part, from_link)) = todo.pop_front() {
        if part == ".." {
            done.pop();
            continue;
        }
        let next = done.join(&part);
        match fs::symlink_metadata(&next) {
            Ok(m) if m.file_type().is_symlink() => {
                links += 1;
                if links > 40 {
                    return Err(io::Error::other(format!(
                        "{}: too many levels of symbolic links",
                        path.display()
                    )));
                }
                let to = fs::read_link(&next)?;
                if to.is_absolute() {
                    done = PathBuf::from("/");
                }
                let mut front: Vec<(std::ffi::OsString, bool)> = to
                    .components()
                    .filter_map(|c| match c {
                        Component::Normal(n) => Some((n.to_os_string(), true)),
                        Component::ParentDir => Some(("..".into(), true)),
                        _ => None,
                    })
                    .collect();
                while let Some(c) = front.pop() {
                    todo.push_front(c);
                }
            }
            Ok(m) if !m.is_dir() => {
                return Err(io::Error::new(
                    io::ErrorKind::NotADirectory,
                    format!("{}: not a directory", next.display()),
                ));
            }
            Ok(_) => done = next,
            Err(e) if e.kind() == io::ErrorKind::NotFound && !from_link => done = next,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("{}: a dangling symbolic link: {e}", next.display()),
                ));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(done)
}

/// The pool's datasets and snapshots in the mount table `mounts`
/// (`/proc/self/mounts`): `(source, place)`, the deepest place first.
pub fn mount_lines(mounts: &str, pool: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = mounts
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(' ').collect();
            if f.len() < 4 || f[2] != "zfs" {
                return None;
            }
            let source = unescape(f[0]);
            let ours = source == pool
                || source.starts_with(&format!("{pool}/"))
                || source.starts_with(&format!("{pool}@"));
            ours.then(|| (source, unescape(f[1])))
        })
        .collect();
    out.sort_by(|a, b| {
        let depth = |p: &str| p.trim_end_matches('/').matches('/').count();
        depth(&b.1).cmp(&depth(&a.1)).then_with(|| a.1.cmp(&b.1))
    });
    out
}

/// `zfs holds -H`'s lines for `asked`: `(snapshot, tag)`; a line that
/// is not three fields, or names a snapshot not asked, is an error
/// ([module docs](self)).
pub fn hold_lines(out: &str, asked: &BTreeSet<&str>) -> Result<Vec<(String, String)>, String> {
    let mut holds = Vec::new();
    for line in out.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() != 3 || !asked.contains(f[0]) {
            return Err(format!(
                "zfs holds gave a line that is not a hold of a snapshot asked: {line:?} (a \
                 tag with a tab or a newline: release it by hand)"
            ));
        }
        holds.push((f[0].to_string(), f[1].to_string()));
    }
    Ok(holds)
}

/// A dataset's local values from the two reads of [the module
/// docs](self) ("Local properties"): `pairs`, the output of `-o
/// name,property`, and `values`, that of `-o name,property,value`.
/// `Ok(Err(properties))` where the values cannot be trusted and each of
/// those properties must be read alone; an error where the pairs are
/// not those of `dataset`.
#[allow(clippy::type_complexity)]
pub fn local_values(
    dataset: &str,
    pairs: &[u8],
    values: &[u8],
) -> Result<Result<BTreeMap<String, Vec<u8>>, Vec<String>>, String> {
    let pairs = parse_pairs(pairs)?;
    if let Some((name, _)) = pairs.iter().find(|(name, _)| name != dataset) {
        return Err(format!("zfs get of {dataset} listed a property of {name}"));
    }
    let (mut read, again) = match_values(&pairs, values);
    if !again.is_empty() {
        return Ok(Err(pairs.into_iter().map(|(_, p)| p).collect()));
    }
    Ok(Ok(pairs
        .into_iter()
        .filter_map(|pair| {
            let value = read.remove(&pair)?;
            Some((pair.1, value))
        })
        .collect()))
}

/// `zfs get -H -p -o value PROPERTY DS`'s output: the value and one
/// newline, exactly, and no longer than a value can be.
pub fn one_value(out: &[u8]) -> Option<Vec<u8>> {
    match out.strip_suffix(b"\n") {
        Some(value) if value.len() <= VALUE_MOST => Some(value.to_vec()),
        _ => None,
    }
}

/// `zfs list -H -p -t filesystem,volume -o name,guid,origin`'s lines.
pub fn dataset_lines(out: &str) -> Result<Vec<Dataset>, String> {
    out.lines()
        .map(|line| match line.split('\t').collect::<Vec<_>>()[..] {
            [name, guid, origin] if !name.is_empty() => Ok(Dataset {
                name: name.to_string(),
                guid: decimal(guid).ok_or_else(|| format!("a GUID: {line:?}"))?,
                origin: match origin {
                    "-" => None,
                    o if o.contains('@') => Some(o.to_string()),
                    _ => return Err(format!("an origin: {line:?}")),
                },
            }),
            _ => Err(format!(
                "zfs list gave a line that is not a dataset: {line:?}"
            )),
        })
        .collect()
}

/// Decimal digits only, as a `u64`.
fn decimal(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// `zfs list -H -p -t snapshot -o name,guid,createtxg`'s lines.
pub fn snapshot_lines(out: &str) -> Result<Vec<Snap>, String> {
    out.lines()
        .map(|line| {
            let f: Vec<&str> = line.split('\t').collect();
            match f[..] {
                [name, guid, txg] => Ok(Snap {
                    name: name.to_string(),
                    guid: guid.parse().map_err(|_| format!("a GUID: {line:?}"))?,
                    createtxg: txg.parse().map_err(|_| format!("a createtxg: {line:?}"))?,
                }),
                _ => Err(format!(
                    "zfs list gave a line that is not a snapshot: {line:?}"
                )),
            }
        })
        .collect()
}

/// A device number's major and minor.
fn numbers(rdev: u64) -> (u32, u32) {
    (rustix::fs::major(rdev), rustix::fs::minor(rdev))
}

/// The four label areas of the device at `path`, as
/// `skyzfs_nvlist::read_labels` takes them: each label's `vdev_phys_t`
/// (`PHYS_SIZE` bytes) with its offset on the device, the end labels
/// placed on the device's size rounded down to a whole label, as ZFS
/// places them ([`skyzfs_nvlist::phys_offsets`]).
fn label_areas(path: &Path) -> io::Result<Areas> {
    let mut f = fs::File::open(path)?;
    let size = f.seek(SeekFrom::End(0))?;
    let offsets =
        skyzfs_nvlist::phys_offsets(size).ok_or_else(|| io::Error::other(TooSmall(size)))?;
    let mut areas = Vec::with_capacity(offsets.len());
    for at in offsets {
        let mut buf = vec![0u8; skyzfs_nvlist::PHYS_SIZE];
        f.seek(SeekFrom::Start(at))?;
        f.read_exact(&mut buf)?;
        areas.push((at, buf));
    }
    Ok(areas)
}

/// The error of [`label_areas`] for a device of this many bytes, too
/// small for four labels: told apart from any other error by its type,
/// not by [`io::ErrorKind::Other`], which other errors may have too.
#[derive(Debug)]
struct TooSmall(u64);

impl std::fmt::Display for TooSmall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} bytes, too small for four labels", self.0)
    }
}

impl std::error::Error for TooSmall {}

/// Whether the label areas of `device`, as [`label_areas`] read them,
/// hold a label of the pool `guid` ([`Undo::labelled`]). A device not
/// there, or too small for four labels, holds none of a pool. Any other
/// error of the read is an error: nothing is known of the device's
/// labels, whatever its kind.
fn holds_label(device: &str, areas: io::Result<Areas>, guid: u64) -> Result<bool, Error> {
    let areas = match areas {
        Ok(a) => a,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) if e.get_ref().is_some_and(|i| i.is::<TooSmall>()) => return Ok(false),
        Err(e) => return Err(Error::Failed(format!("the labels of {device}: {e}"))),
    };
    Ok(areas
        .iter()
        .any(|(at, area)| skyzfs_nvlist::read_label(*at, area).is_ok_and(|c| c.pool_guid == guid)))
}

/// One directory on the path down to the private directory, as `lstat`
/// reads it (design §5.4 at 1ad9eec; [`private_dir`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    /// The directory.
    pub path: PathBuf,
    /// Its owner.
    pub uid: u32,
    /// Its mode's permission bits, with set-id and sticky.
    pub mode: u32,
    /// A directory, and not a symbolic link.
    pub dir: bool,
    /// Whether its POSIX access ACL grants write to anyone but the
    /// owner ([`acl_grants_write`]).
    pub acl_write: bool,
}

const STICKY: u32 = 0o1000;

/// The design's bar (§5.4 at 1ad9eec), judged on what was read: `d` is
/// the private directory, `ancestors` every directory above it from `/`
/// down, `agent` the agent's effective uid. The reasons it fails, one
/// for each directory that does; none when it holds.
///
/// - `d` is a directory the agent owns with no group or other bit at
///   all (mode 0700 or less) and no ACL that grants write.
/// - Each ancestor is a directory owned by root or the agent, and has
///   no group or other write bit and no ACL that grants one, or is
///   sticky with the entry below it on the path owned by the agent.
///
/// Conservative reading, marked: the design names the owners in the
/// first branch; the sticky branch is held to them too, since the
/// owner of a sticky directory can still rename or remove any entry
/// in it.
pub fn private_refusals(d: &Seen, ancestors: &[Seen], agent: u32) -> Vec<String> {
    let mut no = Vec::new();
    let path = |s: &Seen| s.path.display().to_string();
    if !d.dir {
        no.push(format!(
            "{} is not a directory (a link is not followed)",
            path(d)
        ));
    } else if d.uid != agent {
        no.push(format!(
            "{} is owned by uid {}, not the agent's {agent}",
            path(d),
            d.uid
        ));
    } else if d.mode & 0o077 != 0 || d.acl_write {
        no.push(format!(
            "{} has mode {:04o}{}: no group or other bit may be set",
            path(d),
            d.mode,
            if d.acl_write {
                " and an ACL that grants write"
            } else {
                ""
            }
        ));
    }
    for (i, a) in ancestors.iter().enumerate() {
        let below = ancestors.get(i + 1).unwrap_or(d);
        if !a.dir {
            no.push(format!(
                "{} is not a directory (a link is not followed)",
                path(a)
            ));
        } else if a.uid != 0 && a.uid != agent {
            no.push(format!(
                "{} is owned by uid {}, neither root nor the agent's {agent}",
                path(a),
                a.uid
            ));
        } else if (a.mode & 0o022 != 0 || a.acl_write)
            && !(a.mode & STICKY != 0 && below.uid == agent)
        {
            no.push(format!(
                "{} has mode {:04o}{}, and {}",
                path(a),
                a.mode,
                if a.acl_write {
                    " and an ACL that grants write"
                } else {
                    ""
                },
                if a.mode & STICKY == 0 {
                    "is not sticky: another user can write in it".to_string()
                } else {
                    format!(
                        "is sticky, but {} below it is owned by uid {}, not the agent's {agent}",
                        path(below),
                        below.uid
                    )
                }
            ));
        }
    }
    no
}

/// Whether a POSIX access ACL, as the kernel stores it in the extended
/// attribute `system.posix_acl_access` (a version 2 header, then 8-byte
/// entries of tag, permissions and id, little-endian), grants write to
/// anyone but the owner: a named user, the owning group or a named
/// group with `w` while the mask, where there is one, has `w`, or the
/// other entry with `w`. A value that does not parse counts as one that
/// grants write. On Linux the mode's group bits are the mask, so the
/// mode check sees the same thing; this reads it anyway.
pub fn acl_grants_write(value: &[u8]) -> bool {
    const USER: u16 = 0x02;
    const GROUP_OBJ: u16 = 0x04;
    const GROUP: u16 = 0x08;
    const MASK: u16 = 0x10;
    const OTHER: u16 = 0x20;
    const W: u16 = 0o2;
    let Some((head, rest)) = value.split_first_chunk::<4>() else {
        return true;
    };
    if u32::from_le_bytes(*head) != 2 || rest.len() % 8 != 0 {
        return true;
    }
    let entries: Vec<(u16, u16)> = rest
        .as_chunks::<8>()
        .0
        .iter()
        .map(|e| {
            (
                u16::from_le_bytes([e[0], e[1]]),
                u16::from_le_bytes([e[2], e[3]]),
            )
        })
        .collect();
    let mask_w = entries
        .iter()
        .find(|(t, _)| *t == MASK)
        .is_none_or(|(_, p)| p & W != 0);
    entries.iter().any(|(tag, perm)| {
        perm & W != 0
            && match *tag {
                USER | GROUP_OBJ | GROUP => mask_w,
                OTHER => true,
                _ => false,
            }
    })
}

/// Every directory above `d`, absolute and resolved, from `/` down to
/// its parent.
fn above(d: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut up = d.to_path_buf();
    while up.pop() {
        out.push(up.clone());
    }
    out.reverse();
    out
}

/// The value of the extended attribute that `get` reads (`lgetxattr`
/// of one name on one path): `None` where there is none (`ENODATA`, or
/// `EOPNOTSUPP` where the file system keeps none). Sized first with an
/// empty buffer and read again while it grows (`ERANGE`), so that a
/// large ACL is read whole (review of #230 at efbfe31, defect 2). Any
/// other error is an error: the bar fails closed.
pub fn read_xattr(
    mut get: impl FnMut(&mut [u8]) -> Result<usize, rustix::io::Errno>,
) -> io::Result<Option<Vec<u8>>> {
    use rustix::io::Errno;
    for _ in 0..8 {
        let size = match get(&mut []) {
            Ok(n) => n,
            Err(e) if e == Errno::NODATA || e == Errno::OPNOTSUPP => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let mut buf = vec![0u8; size];
        match get(&mut buf[..]) {
            Ok(n) => {
                buf.truncate(n);
                return Ok(Some(buf));
            }
            Err(e) if e == Errno::RANGE => continue,
            Err(e) if e == Errno::NODATA || e == Errno::OPNOTSUPP => return Ok(None),
            Err(e) => return Err(e.into()),
        }
    }
    Err(io::Error::other(
        "an extended attribute kept growing while it was read",
    ))
}

/// `path` as `lstat` reads it, with its ACL ([`Seen`]). An NFSv4 ACL
/// (`system.nfs4_acl`), which the bar does not parse, counts as one
/// that grants write (review of #230 at efbfe31).
fn seen(path: &Path) -> io::Result<Seen> {
    seen_with(path, &mut |name, b| rustix::fs::lgetxattr(path, name, b))
}

/// Read the extended attribute NAME into BUF: `lgetxattr` of one path.
type GetXattr<'a> = dyn FnMut(&str, &mut [u8]) -> Result<usize, rustix::io::Errno> + 'a;

/// [`seen`], with each extended attribute read by `get(NAME, BUF)` (a
/// test gives an NFSv4 ACL that no file system here keeps).
fn seen_with(path: &Path, get: &mut GetXattr<'_>) -> io::Result<Seen> {
    use std::os::unix::fs::MetadataExt as _;
    let m = fs::symlink_metadata(path)?;
    let posix = read_xattr(|b| get("system.posix_acl_access", b))?;
    let nfs4 = read_xattr(|b| get("system.nfs4_acl", b))?;
    let acl_write = posix.is_some_and(|v| acl_grants_write(&v)) || nfs4.is_some();
    Ok(Seen {
        path: path.to_path_buf(),
        uid: m.uid(),
        mode: m.mode() & 0o7777,
        dir: m.file_type().is_dir(),
        acl_write,
    })
}

/// Why [`private_dir`] refuses the altroot: a link on its typed path
/// (`typed_refusal`), another fault of that path, or a private
/// directory that does not keep other users out. Each is said in its
/// own words (review of #230 at 0ce4c60, defect 2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// `at`, a prefix of the typed path, is a symbolic link whose text
    /// is `to`.
    Link {
        /// The link, as a prefix of the typed path.
        at: PathBuf,
        /// What the link holds, as it holds it.
        to: PathBuf,
    },
    /// The typed path is not absolute, has a `.` or `..` component, or
    /// has a component that is not a directory.
    Path(String),
    /// The private directory, or a directory above it, lets another
    /// user in.
    Open(String),
}

/// Whether `path` is absolute with no `.` or `..` component, judged on
/// its text: [`Path::components`] drops an interior or trailing `.`, so
/// it cannot see one (review of #230 at 0ce4c60, defect 1).
fn dotless_absolute(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt as _;
    let bytes = path.as_os_str().as_bytes();
    bytes.first() == Some(&b'/') && !bytes.split(|b| *b == b'/').any(|c| c == b"." || c == b"..")
}

/// The first link, or other thing that is not a directory, on the
/// part of `path` that exists, read with `lstat` from the root down;
/// `None` when every component that exists is a directory. `path` must
/// be absolute with no `.` or `..` component, which is judged on its
/// text ([`dotless_absolute`]).
fn typed_refusal(path: &Path) -> io::Result<Option<Refusal>> {
    use std::path::Component;
    if !dotless_absolute(path) {
        return Ok(Some(Refusal::Path(format!(
            "the altroot {} must be absolute with no . or .. component",
            path.display()
        ))));
    }
    let mut at = PathBuf::from("/");
    for c in path.components() {
        let Component::Normal(n) = c else {
            continue;
        };
        at.push(n);
        match fs::symlink_metadata(&at) {
            Ok(m) if m.file_type().is_symlink() => {
                let to = fs::read_link(&at)?;
                return Ok(Some(Refusal::Link { at, to }));
            }
            Ok(m) if !m.is_dir() => {
                return Ok(Some(Refusal::Path(format!(
                    "{} is not a directory",
                    at.display()
                ))));
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        }
    }
    Ok(None)
}

/// The private directory D of design §5.4 (1ad9eec): the altroot's
/// parent, judged on the altroot's path as typed, which is the path
/// ZFS is given (`zpool import -R`) and the browse mounts under.
///
/// - No component of the typed path that exists may be a link or
///   anything but a directory, so the typed path is the resolved one
///   and what is checked is what ZFS uses (review of #230 at efbfe31,
///   B-1).
/// - D's own parent must exist, so that every directory above D is one
///   that was there.
/// - Every directory above D, read with `lstat`, is judged by
///   [`private_refusals`] before D is made, so a refusal leaves nothing
///   made (defect 3). Where D is still to be made, the entry below the
///   last of them is the agent's.
/// - D is made by the agent, mode 0700, when it does not exist; then D
///   is judged with them.
///
/// - Where the check after the `mkdir` refuses D (a file system that
///   ignores the mode or owner it is given: vfat, or NFS with
///   root_squash), D is removed again, so a refusal leaves nothing made
///   (review of #230 at 0ce4c60, defect 3).
///
/// `Ok(Ok(D))` when the bar holds, `Ok(Err(why))` when it does not;
/// `Err` when a directory cannot be read.
///
/// Conservative reading, marked (confirmed by the lead at efbfe31): D
/// is the altroot's parent, the nearest directory above it; an
/// existing D is used as it is and not changed, so one that is not
/// private is refused rather than made so.
pub fn private_dir(altroot: &Path, agent: u32) -> io::Result<Result<PathBuf, Refusal>> {
    private_dir_seen(altroot, agent, &mut |p| seen(p))
}

/// [`private_dir`], with each directory read by `look` (a test gives
/// one that reports what no local file system makes).
fn private_dir_seen(
    altroot: &Path,
    agent: u32,
    look: &mut dyn FnMut(&Path) -> io::Result<Seen>,
) -> io::Result<Result<PathBuf, Refusal>> {
    if let Some(why) = typed_refusal(altroot)? {
        return Ok(Err(why));
    }
    let Some(d) = altroot.parent().filter(|d| d.parent().is_some()) else {
        return Ok(Err(Refusal::Path(format!(
            "the altroot {} has no parent other than /, which is no private directory",
            altroot.display()
        ))));
    };
    let ancestors = match above(d)
        .iter()
        .map(|a| look(a))
        .collect::<io::Result<Vec<_>>>()
    {
        Ok(a) => a,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok(Err(Refusal::Path(format!(
                "the private directory {} cannot be made: a directory above it does not \
                 exist ({e})",
                d.display()
            ))));
        }
        Err(e) => return Err(e),
    };
    let there = match fs::symlink_metadata(d) {
        Ok(_) => Some(look(d)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    // Before anything is made: the ancestors, with the D the agent
    // would make below the last of them.
    let to_make = Seen {
        path: d.to_path_buf(),
        uid: agent,
        mode: 0o700,
        dir: true,
        acl_write: false,
    };
    let no = private_refusals(there.as_ref().unwrap_or(&to_make), &ancestors, agent);
    if !no.is_empty() {
        return Ok(Err(Refusal::Open(no.join("; "))));
    }
    if there.is_none() {
        use std::os::unix::fs::DirBuilderExt as _;
        if let Err(e) = fs::DirBuilder::new().mode(0o700).create(d) {
            return Ok(Err(Refusal::Path(format!(
                "the private directory {} cannot be made: {e}",
                d.display()
            ))));
        }
        let made = match look(d) {
            Ok(made) => made,
            Err(e) => {
                let _ = fs::remove_dir(d);
                return Err(e);
            }
        };
        let no = private_refusals(&made, &ancestors, agent);
        if !no.is_empty() {
            let mut why = no.join("; ");
            if let Err(e) = fs::remove_dir(d) {
                why.push_str(&format!(
                    "; the directory {} made for it could not be removed: {e}",
                    d.display()
                ));
            }
            return Ok(Err(Refusal::Open(why)));
        }
    }
    Ok(Ok(d.to_path_buf()))
}

/// The refusal [`Ops::private_dir`] gives for `why`: a link on the
/// altroot's path names the path to give instead, the path with its
/// links followed ([`real_path`]); a fault of the path is said as it
/// is; and only a directory that lets other users in is said to (review
/// of #230 at 0ce4c60, defect 2).
pub fn refusal_error(altroot: &Path, why: Refusal) -> Error {
    match why {
        Refusal::Link { at, to } => {
            let give = real_path(altroot).map_or_else(
                |_| "the path the link leads to".to_string(),
                |p| p.display().to_string(),
            );
            Error::Refused(format!(
                "the altroot {} holds a symbolic link: {} holds {}. ZFS is given the altroot \
                 as typed, so its path must hold no link (design §5.4): give {give}",
                altroot.display(),
                at.display(),
                to.display()
            ))
        }
        Refusal::Path(why) => Error::Refused(why),
        Refusal::Open(why) => Error::Refused(format!(
            "the altroot's private directory does not keep other users out (design §5.4): {why}"
        )),
    }
}

impl<H: Host> Ops for System<H> {
    fn reached(&mut self, at: &str) {
        if let Some((point, die)) = &mut self.kill {
            if point == at {
                die(&kill_line(at));
            }
        }
    }

    fn keep(&mut self, state: State, guid: u64) -> Result<(), Error> {
        let Some(template) = &self.record else {
            return Ok(());
        };
        let record = Record {
            state,
            guid,
            ..template.clone()
        };
        undo::save(&crate::fs::Disk, &self.setup.work, &record).map_err(|e| {
            Error::Failed(format!(
                "the record {}/{}: {e}",
                self.setup.work.display(),
                undo::RECORD
            ))
        })
    }

    fn scale(&mut self, datasets: u64) {
        self.datasets = self.datasets.max(datasets);
    }

    fn now_ns(&mut self) -> u64 {
        let t = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
        u64::try_from(t.tv_sec).unwrap_or(0) * 1_000_000_000 + u64::try_from(t.tv_nsec).unwrap_or(0)
    }

    fn emit(&mut self, line: &str) {
        (self.out)(line);
    }

    fn pause(&mut self, at: &str) -> Result<(), Error> {
        let Some(p) = &self.pause else {
            return Ok(());
        };
        if !p.points.contains(at) {
            return Ok(());
        }
        let file = p.file.clone();
        (self.out)(&format!("paused {at}"));
        loop {
            match fs::remove_file(&file) {
                Ok(()) => break,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(e) => {
                    return Err(Error::Failed(format!(
                        "the pause's file {}: {e}",
                        file.display()
                    )))
                }
            }
        }
        (self.out)(&format!("resumed {at}"));
        Ok(())
    }

    fn make_clone(&mut self, snapshot: &str) -> Result<String, Error> {
        let s = self.setup.clone();
        let vol = s.volume();
        let manifest = s.work.join("manifest");
        let (vol, manifest_s, run_dir) = (
            vol.to_string_lossy().into_owned(),
            manifest.to_string_lossy().into_owned(),
            s.run_dir.to_string_lossy().into_owned(),
        );
        let args = [
            "clone",
            "--dir",
            &vol,
            "--endpoint",
            &s.endpoint,
            "--bucket",
            &s.bucket,
            "--volume",
            &s.clone,
            "--from",
            &s.source,
            "--snapshot",
            snapshot,
            "--manifest-out",
            &manifest_s,
            "--run-dir",
            &run_dir,
        ];
        let out = self.run_keyed(&args, self.limits.clone)?;
        // skyzfsd's 1 is any error not named by another status, an
        // object storage or I/O error as well as a refusal: it is not
        // read as a refusal of the restore's premises (review of #230,
        // D8). Its words go with the failure; its 19 and 20 are the
        // key's and the mark's ([`child_failed`]).
        if out.code != Some(0) {
            return Err(child_failed(out.code, said(&s.skyzfsd, &args[..2], &out)));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    fn resolve(&mut self, snapshot: &str, line: &str) -> Result<Resolved, Error> {
        let s = self.setup.clone();
        let manifest = s.work.join("manifest");
        let group = clone_line(line).map_err(Error::Failed)?;
        let bytes = fs::read(&manifest)
            .map_err(|e| Error::Failed(format!("the manifest {}: {e}", manifest.display())))?;
        if bytes.is_empty() {
            return Err(Error::Refused(format!(
                "snap/{snapshot} was published with no manifest: no restore is made of it"
            )));
        }
        let manifest = Manifest::decode(&bytes)
            .map_err(|e| Error::Refused(format!("the manifest of snap/{snapshot}: {e}")))?;
        Ok(Resolved {
            manifest,
            group,
            facts: vec![(
                "cloned".into(),
                vec![s.clone.clone(), s.source.clone(), group.to_string()],
            )],
        })
    }

    fn clone_volume(&mut self, _snapshot: &str) -> Result<Clone, Error> {
        let s = self.setup.clone();
        let out_path = s.work.join("serve.out");
        let err_path = s.work.join("serve.err");
        let file = |p: &Path| {
            fs::File::create(p).map_err(|e| Error::Failed(format!("{}: {e}", p.display())))
        };
        let (stdout, stderr) = (file(&out_path)?, file(&err_path)?);
        let mut command = Command::new(&s.skyzfsd);
        crate::host::without_withheld(&mut command);
        if let Some(name) = self.keyed.withheld() {
            command.env_remove(name);
        }
        let piped = self.keyed.stdin();
        let mut child = command
            .args(serve_args(&s))
            .args(self.keyed.words())
            .stdin(if piped.is_empty() {
                Stdio::null()
            } else {
                Stdio::piped()
            })
            .stdout(stdout)
            .stderr(stderr)
            .process_group(0)
            .spawn()
            .map_err(|e| Error::Failed(format!("{} serve: {e}", s.skyzfsd)))?;
        // The passphrase, at most 4097 bytes, fits the pipe's buffer: the
        // write does not wait for the serve to read it, and the pipe is
        // closed after it. A serve that ended first is seen below.
        if let Some(mut input) = child.stdin.take() {
            let _ = input.write_all(piped);
        }
        let pid = child.id();
        self.serve = Some(child);
        fs::write(s.work.join("serve.pid"), format!("{pid}\n"))
            .map_err(|e| Error::Failed(format!("serve.pid: {e}")))?;
        let start = Instant::now();
        let device = loop {
            let text = fs::read_to_string(&out_path).unwrap_or_default();
            if let Some(d) = ready_line(&text) {
                break d.to_string();
            }
            let ended = match self.serve.as_mut().map(Child::try_wait) {
                Some(Ok(Some(status))) => Some((status.to_string(), status.code())),
                Some(Err(e)) => Some((e.to_string(), None)),
                _ => None,
            };
            if let Some((how, code)) = ended {
                let err = fs::read_to_string(&err_path).unwrap_or_default();
                return Err(child_failed(
                    code,
                    format!(
                        "skyzfsd serve of the clone ended ({how}) before its device was ready: \
                         {}",
                        err.trim()
                    ),
                ));
            }
            if start.elapsed() > self.limits.serve {
                return Err(Error::Failed(format!(
                    "skyzfsd serve of the clone (pid {pid}) gave no device within {} s; it is \
                     left running",
                    self.limits.serve.as_secs()
                )));
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let rdev = match self.host.stat(Path::new(&device)) {
            Ok(Node::Block(rdev)) => rdev,
            Ok(_) => return Err(Error::Failed(format!("{device} is not a block device"))),
            Err(e) => return Err(Error::Failed(format!("{device}: {e}"))),
        };
        let areas = label_areas(Path::new(&device))
            .map_err(|e| Error::Failed(format!("the labels of {device}: {e}")))?;
        let dev = s.work.join("dev");
        let name = Path::new(&device)
            .file_name()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("clone"));
        fs::create_dir(&dev)
            .and_then(|()| std::os::unix::fs::symlink(&device, dev.join(name)))
            .map_err(|e| Error::Failed(format!("{}: {e}", dev.display())))?;
        let (major, minor) = numbers(rdev);
        Ok(Clone {
            device: (major, minor),
            areas,
            facts: vec![(
                "served".into(),
                vec![device, format!("{major}:{minor}"), pid.to_string()],
            )],
        })
    }

    fn imported_leaves(&mut self) -> Result<Vec<Option<(u32, u32)>>, Error> {
        let status = self.read("zpool", &["status", "-P", "-L"])?;
        let mut leaves = Vec::new();
        for path in status_leaves(&status) {
            match self.host.stat(Path::new(&path)) {
                Ok(Node::Block(rdev)) => leaves.push(Some(numbers(rdev))),
                // A regular file (a file vdev, such as a log given as a
                // file) cannot be the clone's block device: left out, so
                // that a pool with one does not refuse every later
                // restore on the machine (the testing session's kill rig,
                // run 47501445104).
                Ok(Node::File) => {}
                Ok(Node::Other) | Err(_) => leaves.push(None),
            }
        }
        Ok(leaves)
    }

    fn new_guid(&mut self) -> Result<u64, Error> {
        let mut f = fs::File::open("/dev/urandom")
            .map_err(|e| Error::Failed(format!("/dev/urandom: {e}")))?;
        loop {
            let mut b = [0u8; 8];
            f.read_exact(&mut b)
                .map_err(|e| Error::Failed(format!("/dev/urandom: {e}")))?;
            let g = u64::from_le_bytes(b);
            if g != 0 {
                return Ok(g);
            }
        }
    }

    fn run_tool(
        &mut self,
        config: &[u8],
        device: (u32, u32),
        expected: u64,
        new: u64,
        name: &str,
    ) -> Result<(String, Option<i32>), Error> {
        let path = self.setup.work.join("config");
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o400)
            .open(&path)
            .map_err(|e| Error::Failed(format!("{}: {e}", path.display())))?;
        io::Write::write_all(&mut f, config)
            .and_then(|()| f.sync_all())
            .map_err(|e| Error::Failed(format!("{}: {e}", path.display())))?;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o400));
        let launcher = self.setup.launcher.to_string_lossy().into_owned();
        let tool = self.setup.tool.to_string_lossy().into_owned();
        let config = path.to_string_lossy().into_owned();
        let numbers = format!("{}:{}", device.0, device.1);
        let ids = format!("{}:{}", self.setup.tool_ids.0, self.setup.tool_ids.1);
        let (expected, new) = (expected.to_string(), new.to_string());
        let out = self.run(
            &launcher,
            &[&ids, &tool, &numbers, &config, &expected, &new, name],
            self.limits.tool,
        )?;
        let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
        if out.code != Some(0) && !out.stderr.is_empty() {
            // The launcher's own failure is on both; the tool's words
            // are on its standard error.
            let err = String::from_utf8_lossy(&out.stderr);
            if !text.contains(err.trim()) {
                text.push_str(&format!("stderr\t{}\n", err.trim().replace('\n', " | ")));
            }
        }
        Ok((text, out.code))
    }

    fn import(
        &mut self,
        guid: u64,
        pool: &str,
        altroot: &Path,
        readonly: bool,
    ) -> Result<(), Error> {
        let dev = self.setup.work.join("dev").to_string_lossy().into_owned();
        let alt = altroot.to_string_lossy().into_owned();
        let guid = guid.to_string();
        let mut args = vec![
            "import",
            "-d",
            &dev,
            "-o",
            "cachefile=none",
            "-N",
            "-R",
            &alt,
        ];
        if readonly {
            args.extend(["-o", "readonly=on"]);
        }
        args.extend([guid.as_str(), pool]);
        let limit = self.change_limit();
        self.must("zpool", &args, limit).map(drop)
    }

    fn status(&mut self) -> io::Result<Option<crate::hold::Shown>> {
        System::status(self)
    }

    fn add_log(&mut self, pool: &str, device: &str) -> Result<(), Error> {
        let limit = self.change_limit();
        self.must("zpool", &["add", pool, "log", device], limit)
            .map(drop)
    }

    fn snapshots(&mut self, pool: &str) -> Result<Vec<Snap>, Error> {
        let limit = self.snapshots_limit();
        let out = self.must(
            "zfs",
            &[
                "list",
                "-H",
                "-p",
                "-t",
                "snapshot",
                "-o",
                "name,guid,createtxg",
                "-r",
                pool,
            ],
            limit,
        )?;
        snapshot_lines(&out).map_err(Error::Failed)
    }

    fn holds(&mut self, snapshots: &[String]) -> Result<Vec<(String, String)>, Error> {
        let names: Vec<&str> = snapshots.iter().map(String::as_str).collect();
        let mut all = Vec::new();
        for batch in holds_batches(&names) {
            let mut args = vec!["holds", "-H"];
            args.extend(batch.iter().copied());
            let out = self.read("zfs", &args)?;
            let asked: BTreeSet<&str> = batch.iter().copied().collect();
            all.extend(hold_lines(&out, &asked).map_err(Error::Failed)?);
        }
        Ok(all)
    }

    fn release(&mut self, tag: &str, snapshot: &str) -> Result<(), Error> {
        self.zfs(&["release", tag, snapshot]).map(drop)
    }

    fn datasets(&mut self, pool: &str) -> Result<Vec<Dataset>, Error> {
        let out = self.read(
            "zfs",
            &[
                "list",
                "-H",
                "-p",
                "-o",
                "name,guid,origin",
                "-t",
                "filesystem,volume",
                "-r",
                pool,
            ],
        )?;
        dataset_lines(&out).map_err(Error::Failed)
    }

    fn set(
        &mut self,
        dataset: &str,
        prop: &str,
        value: &str,
        unmounted: bool,
    ) -> Result<(), Error> {
        let kv = format!("{prop}={value}");
        let mut args = vec!["set"];
        if unmounted {
            args.push("-u");
        }
        args.extend([kv.as_str(), dataset]);
        self.zfs(&args).map(drop)
    }

    fn inherit(&mut self, dataset: &str, prop: &str) -> Result<(), Error> {
        self.zfs(&["inherit", "-S", prop, dataset]).map(drop)
    }

    fn limits(&mut self, dataset: &str) -> Result<BTreeMap<String, plan::Limit>, Error> {
        let props = plan::LIMITS.join(",");
        let args = [
            "get",
            "-H",
            "-p",
            "-o",
            "property,value,received,source",
            props.as_str(),
            dataset,
        ];
        let out = self.read("zfs", &args)?;
        plan::limit_lines(&out).map_err(|e| Error::Failed(format!("zfs {}: {e}", args.join(" "))))
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), Error> {
        self.zfs(&["rename", "-u", from, to]).map(drop)
    }

    fn destroy(&mut self, dataset: &str) -> Result<(), Error> {
        self.zfs(&["destroy", "-r", dataset]).map(drop)
    }

    fn local(&mut self, dataset: &str) -> Result<BTreeMap<String, Vec<u8>>, Error> {
        let get = |columns| {
            [
                "get", "-H", "-p", "-s", "local", "-o", columns, "all", dataset,
            ]
        };
        let pairs = self.read_bytes("zfs", &get("name,property"))?;
        let values = self.read_bytes("zfs", &get("name,property,value"))?;
        let one_by_one = match local_values(dataset, &pairs, &values).map_err(Error::Failed)? {
            Ok(read) => return Ok(read),
            Err(properties) => properties,
        };
        let mut read = BTreeMap::new();
        for property in one_by_one {
            let args = ["get", "-H", "-p", "-o", "value", property.as_str(), dataset];
            let out = self.read_bytes("zfs", &args)?;
            let value = one_value(&out).ok_or_else(|| {
                Error::Failed(format!(
                    "zfs {}: the value cannot be read ({} bytes)",
                    args.join(" "),
                    out.len()
                ))
            })?;
            read.insert(property, value);
        }
        Ok(read)
    }

    fn rollback(&mut self, snapshot: &str) -> Result<(), Error> {
        self.zfs(&["rollback", "-r", snapshot]).map(drop)
    }

    fn wait_free(&mut self, pool: &str) -> Result<bool, Error> {
        let args = ["wait", "-t", "free", pool];
        match self.host.run("zpool", &args, &[], FREE_SLICE) {
            Ok(out) if out.code == Some(0) => Ok(true),
            Ok(out) => Err(Error::Failed(said("zpool", &args, &out))),
            Err(e) if e.kind() == io::ErrorKind::TimedOut => Ok(false),
            Err(e) => Err(Error::Failed(format!("zpool {}: {e}", args.join(" ")))),
        }
    }

    fn freeing(&mut self, pool: &str) -> Result<u64, Error> {
        let args = ["get", "-H", "-p", "-o", "value", "freeing", pool];
        let out = self.read("zpool", &args)?;
        out.strip_suffix('\n')
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| {
                Error::Failed(format!(
                    "zpool {}: not a number of bytes: {out:?}",
                    args.join(" ")
                ))
            })
    }

    fn mountpoint(&mut self, dataset: &str) -> Result<String, Error> {
        let out = self.read("zfs", &["get", "-H", "-o", "value", "mountpoint", dataset])?;
        Ok(out.strip_suffix('\n').unwrap_or(&out).to_string())
    }

    fn received(&mut self, dataset: &str, prop: &str) -> Result<plan::Received, Error> {
        let args = ["get", "-H", "-o", "received,source", prop, dataset];
        let out = self.read("zfs", &args)?;
        plan::received_line(&out).map_err(|e| Error::Failed(format!("zfs {}: {e}", args.join(" "))))
    }

    fn feature(&mut self, pool: &str, name: &str) -> Result<String, Error> {
        let prop = format!("feature@{name}");
        let args = ["get", "-H", "-o", "value", prop.as_str(), pool];
        let out = self.read("zpool", &args)?;
        match out.strip_suffix('\n') {
            Some(v @ ("disabled" | "enabled" | "active")) => Ok(v.to_string()),
            _ => Err(Error::Failed(format!(
                "zpool {}: not a feature's state: {out:?}",
                args.join(" ")
            ))),
        }
    }

    fn mount(&mut self, dataset: &str) -> Result<(), Error> {
        self.zfs(&["mount", dataset]).map(drop)
    }

    fn unmount(&mut self, source: &str, place: &str) -> Result<(), Error> {
        let limit = self.change_limit();
        if source.contains('@') {
            // `zfs unmount` refuses a snapshot's mount.
            self.must("umount", &[place], limit).map(drop)
        } else {
            self.zfs(&["unmount", source]).map(drop)
        }
    }

    fn mounted(&mut self, pool: &str) -> Result<Vec<(String, String)>, Error> {
        let table = self.mount_table()?;
        Ok(mount_lines(&table, pool))
    }

    fn private_dir(&mut self, altroot: &Path) -> Result<PathBuf, Error> {
        let agent = rustix::process::geteuid().as_raw();
        match private_dir(altroot, agent) {
            Ok(Ok(d)) => Ok(d),
            Ok(Err(why)) => Err(refusal_error(altroot, why)),
            Err(e) => Err(Error::Failed(format!(
                "cannot read the directories above the altroot {}: {e}",
                altroot.display()
            ))),
        }
    }

    fn real_path(&mut self, path: &Path) -> Result<PathBuf, Error> {
        real_path(path)
            .map_err(|e| Error::Failed(format!("cannot resolve {}: {e}", path.display())))
    }

    fn mount_read_only(&mut self, source: &str, target: &Path) -> Result<(), Error> {
        fs::create_dir_all(target)
            .map_err(|e| Error::Failed(format!("no place at {}: {e}", target.display())))?;
        // A live dataset whose mountpoint is not legacy mounts through
        // mount(8) only with zfsutil (the browse's control).
        let options = if source.contains('@') {
            "ro"
        } else {
            "ro,zfsutil"
        };
        let target = target.to_string_lossy().into_owned();
        let limit = self.change_limit();
        self.must(
            "mount",
            &["-t", "zfs", "-o", options, source, &target],
            limit,
        )
        .map(drop)
    }
}

/// Why the work directory cannot take a restore: it holds an entry
/// other than the lock ([`undo::LOCK`]). With `record_decides`, one
/// that holds a record ([`undo::RECORD`]) is not refused here: the
/// record decides ([`undo::before`]). `None` where it is missing.
pub fn work_refusal(work: &Path, record_decides: bool) -> Result<Option<String>, io::Error> {
    let entries = match fs::read_dir(work) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut names: Vec<String> = entries
        .map(|e| e.map(|e| e.file_name().to_string_lossy().into_owned()))
        .collect::<Result<_, _>>()?;
    names.retain(|n| n != undo::LOCK);
    if names.is_empty() || (record_decides && names.iter().any(|n| n == undo::RECORD)) {
        return Ok(None);
    }
    names.sort();
    let shown = work.display();
    Ok(Some(format!(
        "{shown} is not empty ({}): a restore starts only in a work directory that is missing \
         or empty, or that holds the record of one cut off. {}",
        names.join(", "),
        cleanup(work, None, None)
    )))
}

/// What a person does with a work directory a restore left where no
/// record that reads says what it made ([`undo::cleanup_of`] where one
/// does): the restored or browsed pool stays where it is wanted;
/// otherwise each step undone by hand. With no record that reads,
/// nothing says that the restore made the clone, which may be another's
/// (as [`undo::cleanup_of`] says of a record before
/// [`undo::State::Cloned`]): `delete --clone` is named only with that
/// warning, for a person who knows it is the restore's. A log device
/// the restore added leaves with the exported pool but keeps its
/// labels, and a retry's `zpool add`, which has no `-f`, refuses a
/// device of an exported pool: so its labels are cleared after the
/// export (review of #230 at 238b932, R3). `log` is the restore's
/// `--log`, or `None` where it is not known (a browse adds none).
pub fn cleanup(work: &Path, pool: Option<&str>, log: Option<&str>) -> String {
    let w = work.display();
    let export = pool.map_or_else(
        || "export the pool it imported, if any (zpool export POOL; a browse's mounts are \
            unmounted first)"
            .to_string(),
        |p| format!("export the pool {p}, if it was imported (zpool export {p}; a browse's mounts are unmounted first)"),
    );
    let labels = log.map_or_else(
        || {
            "if a restore added its log device to the pool, clear that device's labels after \
            the export (zpool labelclear -f LOG), or a retry's zpool add refuses it"
                .to_string()
        },
        |l| {
            format!(
                "if the log device {l} was added to the pool, clear its labels after the export \
                 (zpool labelclear -f {l}), or a retry's zpool add refuses it"
            )
        },
    );
    format!(
        "To clean up after a restore that did not end done: {export}; {labels}; stop the \
         clone's server, whose pid is in {w}/serve.pid (kill PID); then remove {w}. A clone \
         the restore made stays in object storage, pinning its snapshot of the source, until \
         it is deleted. Nothing here says that the restore made one: a clone of that name may \
         be another's (made by a restore into another work directory, where this restore's \
         skyzfsd clone was refused), and its delete does not ask who made it: it refuses \
         the clone only while a daemon serves it (its lease is live). So delete it only where \
         you know that this restore made it (skyzfsd delete --clone --endpoint URL --bucket B \
         --volume CLONE --from SOURCE)"
    )
}

/// The line of standard error before a kill by the test hook
/// `--kill-at POINT` (as the publish's, [`crate::program::kill_line`]).
pub fn kill_line(point: &str) -> String {
    format!("skyzfs-agent: test hook --kill-at: killed at {point}\n")
}

/// The pool names and GUIDs of `zpool list -H -p -o name,guid`.
pub fn pool_lines(out: &str) -> Result<Vec<(String, u64)>, String> {
    out.lines()
        .filter(|l| !l.is_empty())
        .map(|l| {
            let (name, guid) = l
                .split_once('\t')
                .ok_or_else(|| format!("zpool list: a line that is not NAME<tab>GUID: {l:?}"))?;
            let guid = guid
                .trim()
                .parse::<u64>()
                .map_err(|_| format!("zpool list: a GUID that is not a number: {l:?}"))?;
            Ok((name.to_string(), guid))
        })
        .collect()
}

/// Whether the arguments of a process (`/proc/PID/cmdline`, split at
/// its NULs) are those of `skyzfsd serve --dir VOL ...`, the serve a
/// restore starts ([`Ops::clone_volume`]).
pub fn serves(cmdline: &[u8], vol: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt as _;
    let args: Vec<&[u8]> = cmdline.split(|b| *b == 0).collect();
    args.len() >= 4
        && args[1] == b"serve"
        && args[2] == b"--dir"
        && args[3] == vol.as_os_str().as_bytes()
}

/// The mount points of `table` (`/proc/self/mounts`) at or under `dir`.
pub fn mounts_under(table: &str, dir: &Path) -> Vec<String> {
    table
        .lines()
        .filter_map(|l| l.split(' ').nth(1))
        .map(unescape)
        .filter(|p| Path::new(p).starts_with(dir))
        .collect()
}

impl<H: Host> System<H> {
    /// The pids of `skyzfsd serve --dir WORK/vol`: the one this process
    /// started, the one `serve.pid` names, and any other that `/proc`
    /// shows (one started before a kill left no `serve.pid`). A pid is
    /// taken only where its arguments are those of the serve.
    fn serve_pids(&mut self) -> Vec<u32> {
        let vol = self.setup.volume();
        let mut pids = BTreeSet::new();
        if let Some(c) = &self.serve {
            pids.insert(c.id());
        }
        if let Ok(text) = fs::read_to_string(self.setup.work.join("serve.pid")) {
            if let Ok(pid) = text.trim().parse::<u32>() {
                pids.insert(pid);
            }
        }
        if let Ok(entries) = fs::read_dir("/proc") {
            for e in entries.flatten() {
                if let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) {
                    pids.insert(pid);
                }
            }
        }
        pids.into_iter()
            .filter(|pid| fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|c| serves(&c, &vol)))
            .collect()
    }

    /// The status of the work directory's volume's daemon
    /// ([`crate::hold::STATUS`] in the volume's directory under the run
    /// directory, [`skyzfs_control::volume_run_dir`]): none where the
    /// volume's directory is not there (no daemon serves it).
    fn status(&mut self) -> io::Result<Option<crate::hold::Shown>> {
        let dir = match skyzfs_control::volume_run_dir(&self.setup.run_dir, &self.setup.volume()) {
            Ok(dir) => dir,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        crate::hold::read(&mut self.host, &dir.join(crate::hold::STATUS))
    }

    /// Whether a process holds the lock of the work directory's volume.
    fn volume_held(&self) -> Result<bool, Error> {
        let path = self.setup.volume().join("lock");
        let file = match fs::File::open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(Error::Failed(format!("{}: {e}", path.display()))),
        };
        match file.try_lock() {
            Ok(()) => Ok(false),
            Err(fs::TryLockError::WouldBlock) => Ok(true),
            Err(fs::TryLockError::Error(e)) => {
                Err(Error::Failed(format!("{}: {e}", path.display())))
            }
        }
    }
}

/// [`Undo`] on the machine ([`super::undo`]).
impl<H: Host> Undo for System<H> {
    fn emit(&mut self, line: &str) {
        (self.out)(line);
    }

    fn reached(&mut self, point: &str) {
        Ops::reached(self, point);
    }

    fn pools(&mut self) -> Result<Vec<(String, u64)>, Error> {
        let out = self.read("zpool", &["list", "-H", "-p", "-o", "name,guid"])?;
        pool_lines(&out).map_err(Error::Failed)
    }

    fn mounted(&mut self, pool: &str) -> Result<Vec<(String, String)>, Error> {
        Ops::mounted(self, pool)
    }

    fn unmount(&mut self, source: &str, place: &str) -> Result<(), Error> {
        Ops::unmount(self, source, place)
    }

    fn export(&mut self, pool: &str) -> Result<(), Error> {
        let limit = self.change_limit();
        self.must("zpool", &["export", pool], limit).map(drop)
    }

    fn labelled(&mut self, device: &str, guid: u64) -> Result<bool, Error> {
        holds_label(device, label_areas(Path::new(device)), guid)
    }

    fn labelclear(&mut self, device: &str) -> Result<(), Error> {
        let limit = self.change_limit();
        self.must("zpool", &["labelclear", "-f", device], limit)
            .map(drop)
    }

    fn stop_serve(&mut self) -> Result<Vec<u32>, Error> {
        let pids = self.serve_pids();
        for pid in &pids {
            let Some(p) = i32::try_from(*pid)
                .ok()
                .and_then(rustix::process::Pid::from_raw)
            else {
                continue;
            };
            // SIGTERM: the serve stops in order and lets its lease go.
            match rustix::process::kill_process(p, rustix::process::Signal::TERM) {
                Ok(()) | Err(rustix::io::Errno::SRCH) => {}
                Err(e) => return Err(Error::Failed(format!("kill -TERM {pid}: {e}"))),
            }
        }
        let start = Instant::now();
        loop {
            if let Some(c) = self.serve.as_mut() {
                if let Ok(Some(_)) = c.try_wait() {
                    self.serve = None;
                }
            }
            let left: Vec<u32> = self
                .serve_pids()
                .into_iter()
                .filter(|p| pids.contains(p))
                .collect();
            if left.is_empty() && !self.volume_held()? {
                return Ok(pids);
            }
            if start.elapsed() > self.limits.serve {
                return Err(Error::Failed(format!(
                    "the clone's server did not end within {} s of SIGTERM, or a process still \
                     holds the lock of {} (serves left: {left:?}); nothing in the work \
                     directory is removed",
                    self.limits.serve.as_secs(),
                    self.setup.volume().display()
                )));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn clear_work(&mut self) -> Result<Vec<String>, Error> {
        let work = self.setup.work.clone();
        let table = self.mount_table()?;
        let real = fs::canonicalize(&work).unwrap_or_else(|_| work.clone());
        let under = mounts_under(&table, &real);
        if !under.is_empty() {
            return Err(Error::Failed(format!(
                "something is mounted in the work directory ({}): nothing in it is removed",
                under.join(", ")
            )));
        }
        let mut names = Vec::new();
        let entries = match fs::read_dir(&work) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(names),
            Err(e) => return Err(Error::Failed(format!("{}: {e}", work.display()))),
        };
        for e in entries {
            let e = e.map_err(|e| Error::Failed(format!("{}: {e}", work.display())))?;
            let name = e.file_name().to_string_lossy().into_owned();
            if name == undo::RECORD || name == undo::LOCK {
                continue;
            }
            let path = e.path();
            // A link is removed, never followed.
            let dir = fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir());
            let r = if dir {
                fs::remove_dir_all(&path)
            } else {
                fs::remove_file(&path)
            };
            r.map_err(|e| Error::Failed(format!("{}: {e}", path.display())))?;
            names.push(name);
        }
        names.sort();
        crate::fs::Fs::sync_dir(&crate::fs::Disk, &work)
            .map_err(|e| Error::Failed(format!("{}: {e}", work.display())))?;
        Ok(names)
    }

    fn delete_clone(&mut self, record: &Record) -> Result<bool, Error> {
        let skyzfsd = self.setup.skyzfsd.clone();
        // The clone and its source opened with the key of this run: the
        // record names no secret (the daemon plan's §1.9).
        let args = [
            "delete",
            "--clone",
            "--endpoint",
            &record.endpoint,
            "--bucket",
            &record.bucket,
            "--volume",
            &record.clone,
            "--from",
            &record.source,
        ];
        let start = Instant::now();
        loop {
            let out = self.run_keyed(&args, self.limits.clone)?;
            match out.code {
                Some(0) => {
                    let text = String::from_utf8_lossy(&out.stdout);
                    return Ok(!text.starts_with("nothing to delete"));
                }
                Some(5) if start.elapsed() < self.limits.delete_in_use => {
                    std::thread::sleep(self.limits.delete_wait);
                }
                code => return Err(child_failed(code, said(&skyzfsd, &args[..2], &out))),
            }
        }
    }

    fn remove_record(&mut self) -> Result<(), Error> {
        undo::remove(&crate::fs::Disk, &self.setup.work)
            .map_err(|e| Error::Failed(format!("the record: {e}")))
    }

    fn load_record(&mut self) -> Result<Found, Error> {
        undo::load(&crate::fs::Disk, &self.setup.work)
            .map_err(|e| Error::Failed(format!("the record: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    /// A mount's target is resolved as the kernel would walk it: links
    /// in the part that exists followed, an absolute one from the root,
    /// the part a mount would make kept as written; a dangling link is
    /// an error, not a path to make (the lead's ruling on #230 at
    /// 5fe5cf4).
    #[test]
    fn a_mount_target_is_resolved_through_the_links_that_exist() {
        use std::os::unix::fs::symlink;
        let d = tempfile::tempdir().expect("dir");
        let root = fs::canonicalize(d.path()).expect("real");
        let alt = root.join("alt");
        let host = root.join("host");
        fs::create_dir_all(alt.join("srv/a")).expect("alt");
        fs::create_dir_all(alt.join("srv/in")).expect("in");
        fs::create_dir_all(&host).expect("host");
        // In a mounted parent: an absolute link out, a relative one
        // that stays in, and a dangling one.
        symlink(&host, alt.join("srv/a/out")).expect("out");
        symlink("../in", alt.join("srv/a/rel")).expect("rel");
        symlink(root.join("gone"), alt.join("srv/a/dead")).expect("dead");

        assert_eq!(real_path(&alt).expect("alt"), alt);
        assert_eq!(
            real_path(&alt.join("srv/a/b/c")).expect("made"),
            alt.join("srv/a/b/c")
        );
        assert_eq!(real_path(&alt.join("srv/a/out")).expect("out"), host);
        assert_eq!(
            real_path(&alt.join("srv/a/out/x/y")).expect("below out"),
            host.join("x/y")
        );
        assert_eq!(
            real_path(&alt.join("srv/a/rel/z")).expect("rel"),
            alt.join("srv/in/z")
        );
        assert!(real_path(&alt.join("srv/a/dead/z")).is_err());

        // And so through the machine's Ops, a failure an error of the run.
        let mut system = quiet(crate::host::fake::Fake::default());
        assert_eq!(
            Ops::real_path(&mut system, &alt.join("srv/a/out/x")).expect("ops"),
            host.join("x")
        );
        assert!(matches!(
            Ops::real_path(&mut system, &alt.join("srv/a/dead/z")),
            Err(Error::Failed(_))
        ));

        // An altroot that is itself a link resolves to where it points.
        let alias = root.join("alias");
        symlink(&alt, &alias).expect("alias");
        assert_eq!(
            real_path(&alias.join("srv/a/b")).expect("alias"),
            alt.join("srv/a/b")
        );

        // A `..` after a link applies to where the link led, as the
        // kernel and `mkdir -p` walk it, not to the link's own parent
        // (review of #230 at 1960f5b, B1): lexically each of these is
        // under the altroot.
        assert_eq!(
            real_path(&alt.join("srv/a/out/../b")).expect("out .."),
            root.join("b")
        );
        assert_eq!(
            real_path(&alt.join("srv/a/rel/../x")).expect("rel .."),
            alt.join("srv/x")
        );
        // A `..` after a component that does not exist takes it off, a
        // `.` is dropped, and `..` at the root stays there.
        assert_eq!(
            real_path(&alt.join("srv/a/none/../c")).expect("none .."),
            alt.join("srv/a/c")
        );
        assert_eq!(
            real_path(&alt.join("./srv/a/out/./x")).expect("dots"),
            host.join("x")
        );
        assert_eq!(real_path(Path::new("/..")).expect("root"), Path::new("/"));
        // A loop of links is an error, as is a path that is not absolute.
        symlink(alt.join("srv/a/l2"), alt.join("srv/a/l1")).expect("l1");
        symlink(alt.join("srv/a/l1"), alt.join("srv/a/l2")).expect("l2");
        assert!(real_path(&alt.join("srv/a/l1/x")).is_err());
        assert!(real_path(Path::new("srv/a")).is_err());
        // A path through a file is an error (ENOTDIR), not a missing
        // directory.
        fs::write(alt.join("srv/a/file"), b"").expect("file");
        assert!(real_path(&alt.join("srv/a/file/x")).is_err());
        // And so is a `..` after a file, which a lexical pop would take
        // as the file's directory while the kernel fails with ENOTDIR,
        // and a file as the last component (review of #230 at efbfe31,
        // defect 1).
        let e = real_path(&alt.join("srv/a/file/../b")).expect_err("file ..");
        assert_eq!(e.kind(), io::ErrorKind::NotADirectory, "{e}");
        assert!(real_path(&alt.join("srv/a/file")).is_err());
    }

    /// The sized read of an extended attribute: none where there is
    /// none, the whole value however large and however it grows between
    /// the two reads, and an error, never "none", for any other failure
    /// (review of #230 at efbfe31, defect 2, and the plant that read
    /// every error as no ACL).
    #[test]
    fn an_extended_attribute_is_read_whole_or_the_read_fails() {
        use rustix::io::Errno;
        for none in [Errno::NODATA, Errno::OPNOTSUPP] {
            assert_eq!(read_xattr(|_| Err(none)).expect("none"), None);
        }
        for bad in [Errno::IO, Errno::ACCESS, Errno::NOMEM] {
            assert!(read_xattr(|_| Err(bad)).is_err(), "{bad:?}");
        }
        // 4 KiB, larger than any first guess.
        let big = vec![7u8; 4096];
        let v = read_xattr(|b| {
            if b.is_empty() {
                Ok(big.len())
            } else {
                b[..big.len()].copy_from_slice(&big);
                Ok(big.len())
            }
        })
        .expect("read");
        assert_eq!(v, Some(big.clone()));
        // It grows once between the size and the read: read again.
        let mut size = 8usize;
        let mut asked = 0;
        let v = read_xattr(|b| {
            asked += 1;
            if b.is_empty() {
                return Ok(size);
            }
            if size == 8 {
                size = 16;
                return Err(Errno::RANGE);
            }
            b.fill(1);
            Ok(b.len())
        })
        .expect("read");
        assert_eq!(v, Some(vec![1u8; 16]));
        assert_eq!(asked, 4);
        // A failure of the read itself is an error too.
        assert!(read_xattr(|b| if b.is_empty() { Ok(4) } else { Err(Errno::IO) }).is_err());
        // One that keeps growing ends.
        let mut n = 0usize;
        assert!(read_xattr(|b| {
            if b.is_empty() {
                n += 8;
                Ok(n)
            } else {
                Err(Errno::RANGE)
            }
        })
        .is_err());
        // On a real directory, a large ACL is read whole where the file
        // system keeps ACLs (130 named users, about 1 KiB).
        let d = tempfile::tempdir().expect("dir");
        let mut v = 2u32.to_le_bytes().to_vec();
        let mut entry = |tag: u16, perm: u16, id: u32| {
            v.extend_from_slice(&tag.to_le_bytes());
            v.extend_from_slice(&perm.to_le_bytes());
            v.extend_from_slice(&id.to_le_bytes());
        };
        entry(0x01, 7, u32::MAX);
        for id in 0..130 {
            entry(0x02, 5, 10_000 + id);
        }
        entry(0x04, 5, u32::MAX);
        entry(0x10, 5, u32::MAX);
        entry(0x20, 5, u32::MAX);
        match rustix::fs::setxattr(
            d.path(),
            "system.posix_acl_access",
            &v,
            rustix::fs::XattrFlags::empty(),
        ) {
            Ok(()) => {
                let got =
                    read_xattr(|b| rustix::fs::lgetxattr(d.path(), "system.posix_acl_access", b))
                        .expect("read")
                        .expect("there");
                assert_eq!(got.len(), v.len());
                assert!(!seen(d.path()).expect("seen").acl_write);
            }
            Err(e) => eprintln!("no POSIX ACL on this file system ({e}): the getter's test only"),
        }
    }

    /// Design §5.4 (1ad9eec): the judge of the private directory and
    /// its ancestors, on what `lstat` would read.
    #[test]
    fn the_private_directory_and_its_ancestors_are_judged_by_the_bar() {
        let s = |path: &str, uid: u32, mode: u32| Seen {
            path: PathBuf::from(path),
            uid,
            mode,
            dir: true,
            acl_write: false,
        };
        let agent = 1000;
        let up = |d: &[Seen]| d.to_vec();
        let root = s("/", 0, 0o755);
        let d = s("/a/d", agent, 0o700);
        let ok = |a: &[Seen], d: &Seen| private_refusals(d, a, agent);
        assert!(ok(&up(&[root.clone(), s("/a", agent, 0o755)]), &d).is_empty());
        // D: the agent's, no group or other bit, not a link, no ACL.
        for (bad, why) in [
            (s("/a/d", 0, 0o700), "owned by uid 0"),
            (s("/a/d", agent, 0o750), "mode 0750"),
            (s("/a/d", agent, 0o701), "mode 0701"),
            (
                Seen {
                    dir: false,
                    ..d.clone()
                },
                "not a directory",
            ),
            (
                Seen {
                    acl_write: true,
                    ..d.clone()
                },
                "an ACL that grants write",
            ),
        ] {
            let no = ok(&up(&[root.clone(), s("/a", 0, 0o755)]), &bad);
            assert!(
                no.len() == 1 && no[0].starts_with("/a/d ") && no[0].contains(why),
                "{no:?}"
            );
        }
        // An ancestor: root's or the agent's, no group or other write.
        for (a, why) in [
            (
                s("/a", 77, 0o755),
                "owned by uid 77, neither root nor the agent's 1000",
            ),
            (s("/a", 0, 0o775), "mode 0775, and is not sticky"),
            (s("/a", 0, 0o757), "mode 0757, and is not sticky"),
            (
                Seen {
                    acl_write: true,
                    ..s("/a", 0, 0o755)
                },
                "and an ACL that grants write",
            ),
            (
                Seen {
                    dir: false,
                    ..s("/a", 0, 0o755)
                },
                "not a directory",
            ),
            // Sticky, but the entry below it is not the agent's.
            (
                s("/a", 0, 0o1777),
                "is sticky, but /a/d below it is owned by uid 0",
            ),
            // Sticky and the agent's entry, but another user's directory.
            (s("/a", 77, 0o1777), "owned by uid 77"),
        ] {
            let d = if why.contains("below it") {
                s("/a/d", 0, 0o700)
            } else {
                d.clone()
            };
            let no = ok(&up(&[root.clone(), a]), &d);
            assert!(
                no.iter().any(|n| n.starts_with("/a ") && n.contains(why)),
                "{why}: {no:?}"
            );
        }
        // Sticky with the agent's entry below it: a `/tmp` is fine, and
        // the entry below is the next on the path, not D.
        assert!(ok(&up(&[root.clone(), s("/a", 0, 0o1777)]), &d).is_empty());
        let deeper = s("/a/b/d", agent, 0o700);
        assert!(ok(
            &up(&[root.clone(), s("/a", 0, 0o1777), s("/a/b", agent, 0o755)]),
            &deeper
        )
        .is_empty());
        let no = ok(
            &up(&[root.clone(), s("/a", 0, 0o1777), s("/a/b", 0, 0o755)]),
            &deeper,
        );
        assert!(
            no.len() == 1 && no[0].contains("/a/b below it is owned by uid 0"),
            "{no:?}"
        );
        // The root itself is judged.
        let no = ok(&up(&[s("/", 0, 0o777), s("/a", 0, 0o755)]), &d);
        assert!(no.len() == 1 && no[0].starts_with("/ "), "{no:?}");
    }

    #[test]
    fn every_directory_above_the_private_one_is_walked() {
        let p = |v: &[&str]| v.iter().map(PathBuf::from).collect::<Vec<_>>();
        assert_eq!(above(Path::new("/a/b/d")), p(&["/", "/a", "/a/b"]));
        assert_eq!(above(Path::new("/d")), p(&["/"]));
    }

    #[test]
    fn a_posix_acl_that_grants_write_is_seen() {
        let acl = |entries: &[(u16, u16)]| -> Vec<u8> {
            let mut v = 2u32.to_le_bytes().to_vec();
            for (tag, perm) in entries {
                v.extend_from_slice(&tag.to_le_bytes());
                v.extend_from_slice(&perm.to_le_bytes());
                v.extend_from_slice(&u32::MAX.to_le_bytes());
            }
            v
        };
        let base = [(0x01, 7), (0x04, 5), (0x20, 5)];
        assert!(!acl_grants_write(&acl(&base)));
        assert!(acl_grants_write(&acl(&[(0x01, 7), (0x04, 7), (0x20, 5)])));
        assert!(acl_grants_write(&acl(&[(0x01, 7), (0x04, 5), (0x20, 7)])));
        // A named user or group with w, effective through the mask.
        let named =
            |tag: u16, mask: u16| acl(&[(0x01, 7), (tag, 7), (0x04, 5), (0x10, mask), (0x20, 5)]);
        assert!(acl_grants_write(&named(0x02, 7)));
        assert!(acl_grants_write(&named(0x08, 6)));
        assert!(!acl_grants_write(&named(0x02, 5)));
        assert!(!acl_grants_write(&named(0x08, 1)));
        // The owner's own w is no grant to another.
        assert!(!acl_grants_write(&acl(&[(0x01, 2), (0x04, 0), (0x20, 0)])));
        // What does not parse counts as a grant.
        assert!(acl_grants_write(&[2, 0, 0]));
        assert!(acl_grants_write(&acl(&base)[..9]));
        let mut v1 = acl(&base);
        v1[0] = 1;
        assert!(acl_grants_write(&v1));
    }

    /// An NFSv4 ACL, which the bar does not parse, counts as one that
    /// grants write, whatever it holds; a POSIX one is parsed; neither
    /// is no grant (review of #230 at 0ce4c60, a test gap).
    #[test]
    fn an_nfs4_acl_counts_as_a_grant_of_write() {
        use rustix::io::Errno;
        let t = tempfile::tempdir().expect("dir");
        let acl = |name: &'static str, value: Vec<u8>| {
            move |n: &str, b: &mut [u8]| -> Result<usize, Errno> {
                if n != name {
                    return Err(Errno::NODATA);
                }
                if !b.is_empty() {
                    b[..value.len()].copy_from_slice(&value);
                }
                Ok(value.len())
            }
        };
        let s = seen_with(t.path(), &mut acl("system.nfs4_acl", vec![0, 0, 0, 1])).expect("seen");
        assert!(s.acl_write);
        let s = seen_with(t.path(), &mut |_, _| Err(Errno::NODATA)).expect("seen");
        assert!(!s.acl_write);
        let s = seen_with(t.path(), &mut |_, _| Err(Errno::OPNOTSUPP)).expect("seen");
        assert!(!s.acl_write);
        // A POSIX ACL with no write for anyone but the owner: no grant.
        let mut v = 2u32.to_le_bytes().to_vec();
        for (tag, perm) in [(0x01u16, 7u16), (0x04, 5), (0x20, 5)] {
            v.extend_from_slice(&tag.to_le_bytes());
            v.extend_from_slice(&perm.to_le_bytes());
            v.extend_from_slice(&u32::MAX.to_le_bytes());
        }
        let s = seen_with(t.path(), &mut acl("system.posix_acl_access", v)).expect("seen");
        assert!(!s.acl_write);
        // Another error fails closed.
        assert!(seen_with(t.path(), &mut |_, _| Err(Errno::IO)).is_err());
    }

    /// `zfs get`'s value with exactly one newline taken off: a second
    /// one is kept, so a value that differs from the place is seen to
    /// (review of #230 at 0ce4c60, a test gap).
    #[test]
    fn a_mount_point_is_read_with_one_newline_taken_off() {
        let words = "zfs get -H -o value mountpoint new/a";
        let mut host = crate::host::fake::Fake::default();
        host.ok(words, "/alt/srv/a\n");
        assert_eq!(quiet(host).mountpoint("new/a"), Ok("/alt/srv/a".into()));
        let mut host = crate::host::fake::Fake::default();
        host.ok(words, "/alt/srv/a\n\n");
        assert_eq!(quiet(host).mountpoint("new/a"), Ok("/alt/srv/a\n".into()));
        let mut host = crate::host::fake::Fake::default();
        host.ok(words, "/alt/srv/a");
        assert_eq!(quiet(host).mountpoint("new/a"), Ok("/alt/srv/a".into()));
    }

    /// A D the agent made that the check after the `mkdir` refuses (a
    /// file system that ignores the mode given, which no local one here
    /// does, so the look reports it) is removed again: a refusal leaves
    /// nothing made (review of #230 at 0ce4c60, defect 3).
    #[test]
    fn a_made_directory_the_check_refuses_is_removed() {
        let me = rustix::process::geteuid().as_raw();
        let t = tempfile::tempdir().expect("dir");
        let base = fs::canonicalize(t.path()).expect("real");
        let d = base.join("d");
        let mut look = |p: &Path| -> io::Result<Seen> {
            let mut s = seen(p)?;
            if p == d {
                s.mode = 0o777;
            }
            Ok(s)
        };
        match private_dir_seen(&d.join("alt"), me, &mut look).expect("read") {
            Err(Refusal::Open(why)) => {
                assert!(
                    why.contains(&format!("{} has mode 0777", d.display())),
                    "{why}"
                )
            }
            other => panic!("{other:?}"),
        }
        assert!(!d.exists(), "the refused D is left");
        // One that was there is not removed: it is not the agent's to.
        fs::create_dir(&d).expect("mkdir");
        assert!(matches!(
            private_dir_seen(&d.join("alt"), me, &mut look).expect("read"),
            Err(Refusal::Open(_))
        ));
        assert!(d.exists());
    }

    /// Each refusal in its own words: a link names the path to give
    /// instead and is not said to let other users in (review of #230
    /// at 0ce4c60, defect 2).
    #[test]
    fn each_refusal_of_the_altroot_is_said_in_its_own_words() {
        use std::os::unix::fs::symlink;
        let t = tempfile::tempdir().expect("dir");
        let base = fs::canonicalize(t.path()).expect("real");
        fs::create_dir(base.join("real")).expect("mkdir");
        symlink("real", base.join("ln")).expect("ln");
        let alt = base.join("ln/d/alt");
        let why = refusal_error(
            &alt,
            Refusal::Link {
                at: base.join("ln"),
                to: "real".into(),
            },
        );
        assert_eq!(
            why,
            Error::Refused(format!(
                "the altroot {} holds a symbolic link: {} holds real. ZFS is given the \
                 altroot as typed, so its path must hold no link (design §5.4): give {}",
                alt.display(),
                base.join("ln").display(),
                base.join("real/d/alt").display()
            ))
        );
        assert_eq!(
            refusal_error(&alt, Refusal::Path("p".into())),
            Error::Refused("p".into())
        );
        assert_eq!(
            refusal_error(&alt, Refusal::Open("o".into())),
            Error::Refused(
                "the altroot's private directory does not keep other users out (design §5.4): o"
                    .into()
            )
        );
    }

    /// The bar on real directories (design §5.4 at 1ad9eec): each
    /// refusal the lead named, and what passes. The cases that need a
    /// directory of another user are made with `chown` when the test
    /// runs as root; otherwise the judge's test above holds them.
    #[test]
    fn the_private_directory_is_made_and_checked_on_real_directories() {
        use std::os::unix::fs::{symlink, MetadataExt as _};
        let me = rustix::process::geteuid().as_raw();
        let t = tempfile::tempdir().expect("dir");
        let base = fs::canonicalize(t.path()).expect("real");
        let mode = |p: &Path, m: u32| {
            fs::set_permissions(p, fs::Permissions::from_mode(m)).expect("chmod");
        };
        let dir = |rel: &str, m: u32| -> PathBuf {
            let p = base.join(rel);
            fs::create_dir_all(&p).expect("mkdir");
            mode(&p, m);
            p
        };
        // Each kind of refusal as a line: `link: AT is a symbolic link
        // (to TO)`, `path: WHY` or `open: WHY`.
        let refused = |alt: &Path| -> String {
            match private_dir(alt, me).expect("read") {
                Ok(d) => panic!("{} passed with {}", alt.display(), d.display()),
                Err(Refusal::Link { at, to }) => format!(
                    "link: {} is a symbolic link (to {})",
                    at.display(),
                    to.display()
                ),
                Err(Refusal::Path(why)) => format!("path: {why}"),
                Err(Refusal::Open(why)) => format!("open: {why}"),
            }
        };

        // A missing D is made, mode 0700, and returned resolved; one that
        // is there and private is taken as it is.
        let d = private_dir(&base.join("d/alt"), me)
            .expect("read")
            .expect("made");
        assert_eq!(d, base.join("d"));
        let m = fs::symlink_metadata(&d).expect("made");
        assert_eq!((m.mode() & 0o7777, m.uid()), (0o700, me));
        assert_eq!(
            private_dir(&base.join("d/alt"), me).expect("read"),
            Ok(base.join("d"))
        );
        // A link anywhere on the altroot's path as typed is refused,
        // and nothing is made where it leads: ZFS is given that path,
        // not the one the check would resolve (review of #230 at
        // efbfe31, B-1).
        symlink(&base, base.join("via")).expect("via");
        let why = refused(&base.join("via/d/alt"));
        assert!(
            why.contains(&format!(
                "{} is a symbolic link (to {})",
                base.join("via").display(),
                base.display()
            )),
            "{why}"
        );
        let elsewhere = dir("host_etc", 0o755);
        symlink(&elsewhere, base.join("p")).expect("p");
        let why = refused(&base.join("p/nologin/alt"));
        assert!(why.contains("is a symbolic link"), "{why}");
        assert!(!elsewhere.join("nologin").exists());
        // The altroot itself a link, and a path through a file.
        dir("d2", 0o700);
        symlink(base.join("d"), base.join("d2/alt")).expect("alt link");
        let why = refused(&base.join("d2/alt"));
        assert!(why.contains("is a symbolic link"), "{why}");
        fs::write(base.join("f"), b"").expect("file");
        let why = refused(&base.join("f/d/alt"));
        assert_eq!(
            why,
            format!("path: {} is not a directory", base.join("f").display())
        );
        // A `.` or `..` component, interior or last, judged on the text:
        // `Path::components` drops a `.`, so it is not what judges
        // (review of #230 at 0ce4c60, defect 1). Nothing is made.
        for typed in [
            "d/./alt",
            "d/alt/.",
            "./d/alt",
            "x/../d/alt",
            "d/alt/..",
            "d//alt/.",
        ] {
            let alt = PathBuf::from(format!("{}/{typed}", base.display()));
            let why = refused(&alt);
            assert_eq!(
                why,
                format!(
                    "path: the altroot {} must be absolute with no . or .. component",
                    alt.display()
                ),
                "{typed}"
            );
        }
        assert!(!base.join("x").exists());
        let why = refused(Path::new("rel/d/alt"));
        assert!(
            why.starts_with("path: the altroot rel/d/alt must be absolute"),
            "{why}"
        );

        // D with a group or other bit; D a link; D's parent missing; an
        // altroot with no parent but `/`.
        dir("open/d", 0o750);
        let why = refused(&base.join("open/d/alt"));
        assert!(
            why.starts_with("open: ")
                && why.contains(&format!("{} has mode 0750", base.join("open/d").display())),
            "{why}"
        );
        symlink(base.join("d"), base.join("ln")).expect("ln");
        let why = refused(&base.join("ln/alt"));
        assert!(
            why.contains(&format!(
                "{} is a symbolic link (to {})",
                base.join("ln").display(),
                base.join("d").display()
            )),
            "{why}"
        );
        let why = refused(&base.join("gone/d/alt"));
        assert!(
            why.starts_with("path: ")
                && why.contains("cannot be made: a directory above it does not exist"),
            "{why}"
        );
        assert!(!base.join("gone").exists());
        let why = refused(Path::new("/alt"));
        assert!(why.contains("no parent other than /"), "{why}");

        // A group-writable parent, and a world-writable one that is not
        // sticky.
        for m in [0o775, 0o777, 0o757] {
            let p = dir(&format!("w{m:o}"), m);
            let why = refused(&p.join("d/alt"));
            assert!(
                why.contains(&format!(
                    "{} has mode {m:04o}, and is not sticky",
                    p.display()
                )),
                "{why}"
            );
            // Refused before D is made (review of #230 at efbfe31,
            // defect 3).
            assert!(!p.join("d").exists(), "{} made", p.join("d").display());
        }
        // A sticky world-writable parent whose entry below is the
        // agent's passes, as `/tmp` does.
        let s = dir("sticky", 0o1777);
        assert_eq!(
            private_dir(&s.join("d/alt"), me).expect("read"),
            Ok(s.join("d"))
        );

        // An ACL that grants write to a named user, where the file
        // system keeps ACLs (the kernel shows its mask in the mode's
        // group bits too).
        let a = dir("acl", 0o755);
        let mut v = 2u32.to_le_bytes().to_vec();
        for (tag, perm, id) in [
            (0x01u16, 7u16, u32::MAX),
            (0x02, 7, 4242),
            (0x04, 5, u32::MAX),
            (0x10, 7, u32::MAX),
            (0x20, 5, u32::MAX),
        ] {
            v.extend_from_slice(&tag.to_le_bytes());
            v.extend_from_slice(&perm.to_le_bytes());
            v.extend_from_slice(&id.to_le_bytes());
        }
        match rustix::fs::setxattr(
            &a,
            "system.posix_acl_access",
            &v,
            rustix::fs::XattrFlags::empty(),
        ) {
            Ok(()) => {
                assert!(seen(&a).expect("seen").acl_write);
                let why = refused(&a.join("d/alt"));
                assert!(
                    why.contains(&format!(
                        "{} has mode 0775 and an ACL that grants write",
                        a.display()
                    )),
                    "{why}"
                );
            }
            Err(e) => eprintln!("no POSIX ACL on this file system ({e}): the parser's test only"),
        }

        if me != 0 {
            eprintln!("not root: the cases of another user's directory are the judge's test only");
            return;
        }
        let other = 4242u32;
        // A parent owned by another user.
        let o = dir("other", 0o755);
        std::os::unix::fs::chown(&o, Some(other), None).expect("chown");
        let why = refused(&o.join("d/alt"));
        assert!(
            why.contains(&format!(
                "{} is owned by uid {other}, neither root nor the agent's 0",
                o.display()
            )),
            "{why}"
        );
        // A sticky parent with the entry below it owned by someone else.
        let s2 = dir("sticky2", 0o1777);
        let e = dir("sticky2/e", 0o755);
        std::os::unix::fs::chown(&e, Some(other), None).expect("chown");
        let why = refused(&e.join("d/alt"));
        assert!(
            why.contains(&format!(
                "{} has mode 1777, and is sticky, but {} below it is owned by uid {other}",
                s2.display(),
                e.display()
            )),
            "{why}"
        );
        // D owned by another user.
        let od = dir("od/d", 0o700);
        std::os::unix::fs::chown(&od, Some(other), None).expect("chown");
        let why = refused(&od.join("alt"));
        assert!(
            why.contains(&format!(
                "{} is owned by uid {other}, not the agent's 0",
                od.display()
            )),
            "{why}"
        );
    }

    /// The clone's labels are read from the device as `skyzfs_nvlist`
    /// takes them: each label's `vdev_phys_t` at its offset, the end
    /// labels where ZFS puts them on a device whose size is not a
    /// multiple of a label. The recording `config`'s first cut, written
    /// into a device file of its size and of that size and 12 KiB more,
    /// reads back as the same areas and the same configuration.
    #[test]
    fn the_clones_labels_are_read_where_zfs_puts_them() {
        use std::io::Write;
        let (group, areas) = crate::restore::tests::cuts_of("config")
            .into_iter()
            .next()
            .expect("a cut");
        let shape = |a: &Areas| a.iter().map(|(at, b)| (*at, b.len())).collect::<Vec<_>>();
        let expected = super::super::labels::configuration(
            std::array::from_fn(|i| (areas[i].0, areas[i].1.as_slice())),
            group,
        )
        .expect("the cut reads");
        let size = 512 << 20;
        for extra in [0, 12 << 10] {
            let d = tempfile::tempdir().expect("dir");
            let path = d.path().join("dev");
            let mut f = fs::File::create(&path).expect("create");
            f.set_len(size + extra).expect("size");
            for (at, area) in &areas {
                f.seek(SeekFrom::Start(*at)).expect("seek");
                f.write_all(area).expect("write");
            }
            drop(f);
            let read = label_areas(&path).expect("the labels read");
            assert_eq!(shape(&read), shape(&areas), "extra {extra}");
            assert!(read == areas, "extra {extra}: the bytes differ");
            let got = super::super::labels::configuration(
                std::array::from_fn(|i| (read[i].0, read[i].1.as_slice())),
                group,
            )
            .expect("the device's labels read");
            assert_eq!(got, expected, "extra {extra}");
        }
        let d = tempfile::tempdir().expect("dir");
        let small = d.path().join("small");
        fs::File::create(&small)
            .and_then(|f| f.set_len(4 * (256 << 10) - 1))
            .expect("small");
        let e = label_areas(&small).expect_err("too small");
        assert!(e.to_string().contains("too small for four labels"), "{e}");
    }

    #[test]
    fn the_clone_line_names_its_group() {
        let line = "cloned /w/vol: 1048576 bytes, volume aa, identity bb, in object storage \
                    e/b/c (made), a clone of the snapshot t of pg at commit 03, the pool's \
                    transaction group 812\n";
        assert_eq!(clone_line(line), Ok(812));
        let found = line.replace("812\n", "812, found here\n");
        assert_eq!(clone_line(&found), Ok(812));
        let old = "cloned /w/vol: ... a clone of the snapshot t of pg at commit 03\n";
        assert!(clone_line(old).unwrap_err().contains("older"));
        let cloned =
            |tail: &str| format!("cloned /w/vol: 1 bytes, the pool's transaction group {tail}\n");
        assert!(clone_line(&cloned("x")).is_err());
        for bad in ["812x", "+812", "", "99999999999999999999"] {
            assert!(clone_line(&cloned(bad)).is_err(), "{bad:?}");
        }
        // Only the line that starts `cloned `, once, and the phrase on it
        // once.
        assert!(clone_line("the pool's transaction group 5\n").is_err());
        assert_eq!(clone_line(&format!("a warning\n{line}")), Ok(812));
        assert!(clone_line(&format!("{line}{line}")).is_err());
        let dir = line.replace("/w/vol", "/w/the pool's transaction group 5");
        let e = clone_line(&dir).expect_err("twice");
        assert!(e.contains("more than once"), "{e}");
        let best = line.replace(
            "812\n",
            "812, with no manifest: best effort, and no restore can be made from it\n",
        );
        assert_eq!(clone_line(&best), Ok(812));
    }

    #[test]
    fn the_ready_line_is_taken_whole() {
        assert_eq!(ready_line("ready /dev/ublkb3\n"), Some("/dev/ublkb3"));
        assert_eq!(
            ready_line("note\nready /dev/ublkb12\nmore"),
            Some("/dev/ublkb12")
        );
        // Cut as it is written: not yet.
        assert_eq!(ready_line("ready /dev/ublk"), None);
        assert_eq!(ready_line("ready nowhere\n"), None);
        assert_eq!(ready_line(""), None);
    }

    #[test]
    fn the_status_gives_every_leaf_of_every_pool() {
        let status =
            "  pool: tank\n state: ONLINE\nconfig:\n\n\tNAME          STATE\n\ttank          \
                      ONLINE\n\t  mirror-0    ONLINE\n\t    /dev/sda1 ONLINE\n\t    /dev/sdb1 \
                      ONLINE\n\tlogs\n\t  /dev/nvme0n1p3 ONLINE\n\nerrors: No known data \
                      errors\n\n  pool: other\nconfig:\n\tother ONLINE\n\t  /var/f.img ONLINE\n";
        assert_eq!(
            status_leaves(status),
            ["/dev/sda1", "/dev/sdb1", "/dev/nvme0n1p3", "/var/f.img"]
        );
        assert!(status_leaves("no pools available\n").is_empty());
    }

    #[test]
    fn the_mount_table_gives_the_pools_mounts_deepest_first() {
        let table = "new /alt/new zfs rw 0 0\n\
                     newer /alt/newer zfs rw 0 0\n\
                     new/a /alt/srv/a zfs rw 0 0\n\
                     new/a\\040b /alt/srv/a\\040b/x zfs rw 0 0\n\
                     new@t /alt/snap zfs ro 0 0\n\
                     new/b /mnt/b tmpfs rw 0 0\n\
                     /dev/sda1 / ext4 rw 0 0\n";
        assert_eq!(
            mount_lines(table, "new"),
            [
                ("new/a b".to_string(), "/alt/srv/a b/x".to_string()),
                ("new/a".to_string(), "/alt/srv/a".to_string()),
                ("new".to_string(), "/alt/new".to_string()),
                ("new@t".to_string(), "/alt/snap".to_string()),
            ]
        );
    }

    #[test]
    fn a_hold_line_that_is_not_one_fails_the_read() {
        let asked: BTreeSet<&str> = ["p@a", "p@b"].into_iter().collect();
        assert_eq!(
            hold_lines("p@a\tskyzfs-publish\tThu\np@b\tx\tThu\n", &asked),
            Ok(vec![
                ("p@a".into(), "skyzfs-publish".into()),
                ("p@b".into(), "x".into())
            ])
        );
        assert!(hold_lines("p@a\tx\n", &asked).is_err());
        assert!(hold_lines("p@c\tx\tThu\n", &asked).is_err());
        assert!(hold_lines("p@a\tx\ty\tThu\n", &asked).is_err());
        assert_eq!(hold_lines("", &asked), Ok(vec![]));
    }

    #[test]
    fn local_properties_and_snapshots_read_or_fail() {
        let pairs = b"p/a\tmountpoint\np/a\tuser:x\n";
        let l = local_values(
            "p/a",
            pairs,
            b"p/a\tmountpoint\t/srv/a\np/a\tuser:x\ta\tb\n",
        )
        .expect("read")
        .expect("trusted");
        assert_eq!(l["mountpoint"], b"/srv/a");
        assert_eq!(l["user:x"], b"a\tb");
        // A value with a newline: its line ends early, and the rest
        // reads as a line of its own. Nothing of that read is taken; each
        // property is read again alone (review of #230, D4).
        let again = local_values(
            "p/a",
            pairs,
            b"p/a\tmountpoint\t/srv/a\np/a\tuser:x\tone\ntwo\n",
        )
        .expect("read");
        assert_eq!(again, Err(s(&["mountpoint", "user:x"])));
        // A value that forges a line of a property not local is caught
        // by the pairs: compression is not one the first read listed.
        let again = local_values(
            "p/a",
            b"p/a\tuser:x\n",
            b"p/a\tuser:x\ta\np/a\tcompression\tlz4\n",
        )
        .expect("read");
        assert_eq!(again, Err(s(&["user:x"])));
        // The pairs: of the dataset asked, a property once each.
        assert!(local_values("p/a", b"p/b\tuser:x\n", b"").is_err());
        assert!(local_values("p/a", b"p/a\tuser:x\np/a\tuser:x\n", b"").is_err());
        assert!(local_values("p/a", b"p/a\n", b"").is_err());
        assert_eq!(local_values("p/a", b"", b""), Ok(Ok(BTreeMap::new())));
        // A value read alone is its whole output but the last newline.
        assert_eq!(one_value(b"one\ntwo\n"), Some(b"one\ntwo".to_vec()));
        assert_eq!(one_value(b"\n"), Some(vec![]));
        assert_eq!(one_value(b"cut"), None);
        assert_eq!(one_value(&[b'x'; VALUE_MOST + 2][..]), None);
        let d = dataset_lines("p\t17\t-\np/c\t18\tp/a@s\n").expect("read");
        assert_eq!(
            d,
            [
                Dataset {
                    name: "p".into(),
                    guid: 17,
                    origin: None
                },
                Dataset {
                    name: "p/c".into(),
                    guid: 18,
                    origin: Some("p/a@s".into())
                }
            ]
        );
        assert!(dataset_lines("p\t17\n").is_err());
        assert!(dataset_lines("p\t+17\t-\n").is_err());
        assert!(dataset_lines("p\t17\tp/a\n").is_err());
        assert!(dataset_lines("\t17\t-\n").is_err());
        let s = snapshot_lines("p@t\t17\t40\np/a@t\t18\t40\n").expect("read");
        assert_eq!(s[1].name, "p/a@t");
        assert_eq!((s[1].guid, s[1].createtxg), (18, 40));
        assert!(snapshot_lines("p@t\t17\n").is_err());
        assert!(snapshot_lines("p@t\tx\t40\n").is_err());
    }

    /// M3.5b: the limits of a command that reads or changes the pool grow
    /// with the larger count the run has read, up to their most (the
    /// lead's ruling on its plan, point 3).
    #[test]
    fn the_limits_grow_with_the_count_of_datasets() {
        let mut sys = quiet(crate::host::fake::Fake::default());
        let l = Limits::default();
        assert_eq!((sys.read_limit(), sys.change_limit()), (l.read, l.change));
        Ops::scale(&mut sys, 1000);
        assert_eq!(sys.read_limit(), l.read + l.per_dataset * 1000);
        assert_eq!(sys.change_limit(), l.change + l.per_dataset * 1000);
        // A smaller count later does not shrink them.
        Ops::scale(&mut sys, 10);
        assert_eq!(sys.read_limit(), l.read + l.per_dataset * 1000);
        Ops::scale(&mut sys, 1_000_000);
        assert_eq!(
            (sys.read_limit(), sys.change_limit()),
            (l.read_most, l.change_most)
        );
    }

    /// The list of snapshots walks every snapshot in the pool, and no
    /// count the run has read says how many there are: it is let run the
    /// longest limit of a read, whatever the count of datasets. (With a
    /// read's limit, 302.2 s for 11 datasets, a restore of 11 011
    /// snapshots at a 100 ms origin failed in it; #412.) The limit is an
    /// end all the same, and the other reads keep theirs.
    #[test]
    fn the_list_of_snapshots_has_the_longest_limit_of_a_read() {
        let snaps = "zfs list -H -p -t snapshot -o name,guid,createtxg -r new";
        let datasets = "zfs list -H -p -o name,guid,origin -t filesystem,volume -r new";
        let holds = "zfs holds -H new@t";
        let l = Limits::default();
        for count in [0, 11, 1_000_000] {
            let mut host = crate::host::fake::Fake::default();
            host.ok(snaps, "new@t\t17\t40\n");
            host.ok(datasets, "new\t5\t-\n");
            host.ok(holds, "");
            let mut sys = quiet(host);
            Ops::scale(&mut sys, count);
            sys.snapshots("new").expect("snapshots");
            sys.datasets("new").expect("datasets");
            sys.holds(&["new@t".to_string()]).expect("holds");
            let read = sys.read_limit();
            assert_eq!(sys.host.words(), [snaps, datasets, holds]);
            let limits: Vec<Duration> = sys.host.ran.iter().map(|c| c.limit).collect();
            assert_eq!(limits, [l.read_most, read, read], "{count} datasets");
        }
        // The list that takes its whole limit is given up, by name.
        let mut host = crate::host::fake::Fake::default();
        host.hangs.insert(snaps.into(), 0);
        let e = quiet(host).snapshots("new").expect_err("hung");
        assert!(
            matches!(&e, Error::Failed(why) if why.starts_with(snaps)),
            "{e:?}"
        );
        // Limits whose most is below their read's never shorten it.
        let mut host = crate::host::fake::Fake::default();
        host.ok(snaps, "");
        let mut sys = quiet(host);
        sys.limits.read_most = Duration::from_secs(1);
        sys.snapshots("new").expect("snapshots");
        assert_eq!(sys.host.ran[0].limit, l.read);
    }

    /// The `skyzfsd serve` a restore starts (M3.7): `serve --dir VOL
    /// --run-dir RUN`, with `--hydrate` or `--hydrate=MIB` where the
    /// restore was given it and nothing more where not; the undo still
    /// finds it by its first arguments.
    ///
    /// Mutants: `--hydrate` passed with no restore's; the rate dropped;
    /// `--hydrate MIB` as two words (which the daemon takes for no
    /// value).
    #[test]
    fn the_serve_of_a_restore_passes_hydrate_as_given() {
        let mut setup = Setup {
            skyzfsd: "skyzfsd".into(),
            launcher: "/l".into(),
            tool: "/t".into(),
            tool_ids: (64000, 64001),
            endpoint: "http://e".into(),
            bucket: "b".into(),
            source: "pg".into(),
            clone: "c".into(),
            run_dir: "/run/s".into(),
            work: PathBuf::from("/w/r1"),
            hydrate: None,
        };
        let line = |setup: &Setup| {
            serve_args(setup)
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(line(&setup), "serve --dir /w/r1/vol --run-dir /run/s");
        setup.hydrate = Some(None);
        assert_eq!(
            line(&setup),
            "serve --dir /w/r1/vol --run-dir /run/s --hydrate"
        );
        setup.hydrate = Some(Some(64));
        assert_eq!(
            line(&setup),
            "serve --dir /w/r1/vol --run-dir /run/s --hydrate=64"
        );
        let mut cmdline = b"skyzfsd\0".to_vec();
        for arg in serve_args(&setup) {
            use std::os::unix::ffi::OsStrExt as _;
            cmdline.extend_from_slice(arg.as_bytes());
            cmdline.push(0);
        }
        assert!(serves(&cmdline, Path::new("/w/r1/vol")));
    }

    /// The undo's readings: the pools with their GUIDs, the serve of the
    /// work directory's volume by its arguments, and the mounts in the
    /// work directory.
    #[test]
    fn the_undo_reads_pools_serves_and_mounts_as_they_are_written() {
        assert_eq!(
            pool_lines("tank\t17\nnew\t4242\n"),
            Ok(vec![("tank".to_string(), 17), ("new".to_string(), 4242)])
        );
        assert!(pool_lines("tank 17\n").is_err());
        assert!(pool_lines("tank\t-\n").is_err());
        let vol = Path::new("/w/r1/vol");
        assert!(serves(
            b"skyzfsd\0serve\0--dir\0/w/r1/vol\0--run-dir\0/run/s\0",
            vol
        ));
        assert!(serves(b"/usr/bin/skyzfsd\0serve\0--dir\0/w/r1/vol\0", vol));
        assert!(!serves(b"skyzfsd\0serve\0--dir\0/w/r2/vol\0", vol));
        assert!(!serves(b"skyzfsd\0clone\0--dir\0/w/r1/vol\0", vol));
        assert!(!serves(b"skyzfsd\0serve\0--dir\0/w/r1/vol/x\0", vol));
        assert!(!serves(b"skyzfsd\0serve\0", vol));
        let table = "tank/a /w/r1/mnt zfs rw 0 0\n/dev/sda1 /w/r10 ext4 rw 0 0\n\
                     tmpfs /w/r1 tmpfs rw 0 0\nnew/x /w/r1/a\\040b zfs rw 0 0\n";
        assert_eq!(
            mounts_under(table, Path::new("/w/r1")),
            ["/w/r1/mnt", "/w/r1", "/w/r1/a b"]
        );
        assert!(mounts_under(table, Path::new("/w/r2")).is_empty());
        assert_eq!(
            kill_line("undo:export"),
            "skyzfs-agent: test hook --kill-at: killed at undo:export\n"
        );
    }

    /// A system whose work directory is `work`, with `limits`.
    fn at(
        host: crate::host::fake::Fake,
        work: &Path,
        limits: Limits,
    ) -> System<crate::host::fake::Fake> {
        let mut sys = quiet(host);
        sys.setup.work = work.to_path_buf();
        sys.limits = limits;
        sys
    }

    /// A label area as ZFS writes it at `at`: the configuration of a
    /// device of the pool `pool`, sealed with its checksum; or, unsealed,
    /// one whose checksum does not hold.
    fn label(at: u64, pool: u64, sealed: bool) -> Vec<u8> {
        use skyzfs_nvlist::{NvList, Value};
        let mut list = NvList::new();
        for (name, n) in [
            ("version", 5000),
            ("state", 0),
            ("txg", 9),
            ("pool_guid", pool),
            ("top_guid", 11),
            ("guid", 12),
            ("vdev_children", 1),
        ] {
            list.set(name, Value::U64(n));
        }
        list.set("name", Value::Str("pool".into()));
        list.set("vdev_tree", Value::List(NvList::new()));
        list.set("features_for_read", Value::List(NvList::new()));
        let bytes = skyzfs_nvlist::encode(&list).expect("encoded");
        let mut area = vec![0u8; skyzfs_nvlist::PHYS_SIZE];
        area[..bytes.len()].copy_from_slice(&bytes);
        if sealed {
            skyzfs_uberblock::seal(&mut area, at, skyzfs_uberblock::ByteOrder::Little);
        }
        area
    }

    /// A device is taken as holding a label of the record's pool only
    /// where one of its four labels reads (its checksum holds at its
    /// place) and names the pool's GUID: a label of another pool, one
    /// whose checksum does not hold, a missing device and one too small
    /// for four labels are not the pool's.
    #[test]
    fn a_device_holds_the_pools_label_only_by_its_guid() {
        use std::io::Write as _;
        let d = tempfile::tempdir().expect("dir");
        let mut sys = at(Default::default(), d.path(), Limits::default());
        let write = |name: &str, size: u64, labels: &[(usize, u64, bool)]| {
            let path = d.path().join(name);
            let mut f = fs::File::create(&path).expect("made");
            f.set_len(size).expect("sized");
            let offsets = skyzfs_nvlist::phys_offsets(size).expect("four labels");
            for &(n, pool, sealed) in labels {
                f.seek(SeekFrom::Start(offsets[n])).expect("seek");
                f.write_all(&label(offsets[n], pool, sealed))
                    .expect("written");
            }
            path.to_string_lossy().into_owned()
        };
        let size = 64 << 20;
        // One label of the pool, the third, is enough; the others zero.
        let ours = write("ours", size, &[(2, 4242, true)]);
        assert!(Undo::labelled(&mut sys, &ours, 4242).expect("read"));
        assert!(!Undo::labelled(&mut sys, &ours, 7).expect("read"));
        // Every label of another pool.
        let theirs = write(
            "theirs",
            size,
            &[(0, 7, true), (1, 7, true), (2, 7, true), (3, 7, true)],
        );
        assert!(!Undo::labelled(&mut sys, &theirs, 4242).expect("read"));
        assert!(Undo::labelled(&mut sys, &theirs, 7).expect("read"));
        // The pool's GUID in a label whose checksum does not hold.
        let torn = write("torn", size, &[(0, 4242, false)]);
        assert!(!Undo::labelled(&mut sys, &torn, 4242).expect("read"));
        let gone = d.path().join("gone").to_string_lossy().into_owned();
        assert!(!Undo::labelled(&mut sys, &gone, 4242).expect("missing"));
        let small = d.path().join("small");
        fs::File::create(&small)
            .and_then(|f| f.set_len(4096))
            .expect("small");
        let small = small.to_string_lossy().into_owned();
        assert!(!Undo::labelled(&mut sys, &small, 4242).expect("small"));
        // A device that cannot be read for any other reason is an error,
        // not a device with no label.
        let under = format!("{small}/x");
        assert!(
            matches!(Undo::labelled(&mut sys, &under, 4242), Err(Error::Failed(w)) if w.contains("the labels of")),
            "{under}"
        );
    }

    /// Review of #234: of the errors of a label read, only a device not
    /// there or too small for four labels is taken as holding no label.
    /// Another error of the kind `Other`, which [`TooSmall`]'s has too,
    /// is an error of the undo, not a device with no label.
    #[test]
    fn only_a_device_too_small_or_missing_is_taken_as_holding_no_label() {
        let small = holds_label("/dev/x", Err(io::Error::other(TooSmall(4096))), 1);
        assert!(matches!(small, Ok(false)), "{small:?}");
        let gone = holds_label("/dev/x", Err(io::ErrorKind::NotFound.into()), 1);
        assert!(matches!(gone, Ok(false)), "{gone:?}");
        let planted = io::Error::other("planted");
        assert_eq!(planted.kind(), io::ErrorKind::Other);
        let other = holds_label("/dev/x", Err(planted), 1);
        assert!(
            matches!(&other, Err(Error::Failed(w)) if w == "the labels of /dev/x: planted"),
            "{other:?}"
        );
        let denied = holds_label("/dev/x", Err(io::ErrorKind::PermissionDenied.into()), 1);
        assert!(matches!(denied, Err(Error::Failed(_))), "{denied:?}");
    }

    /// Review of #234: the record's read and its remove made to fail on
    /// the machine (a directory where the record is): each is an error
    /// that names the record, `after` says that the record could not be
    /// read, and the directory is left as it was.
    #[test]
    fn a_record_that_cannot_be_read_or_removed_is_an_error() {
        let d = tempfile::tempdir().expect("dir");
        let mut sys = at(Default::default(), d.path(), Limits::default());
        let planted = d.path().join(undo::RECORD).join("x");
        fs::create_dir_all(&planted).expect("planted");
        let e = Undo::load_record(&mut sys).expect_err("a directory");
        assert!(
            matches!(&e, Error::Failed(w) if w.starts_with("the record: ")),
            "{e:?}"
        );
        let e = Undo::remove_record(&mut sys).expect_err("a directory");
        assert!(
            matches!(&e, Error::Failed(w) if w.starts_with("the record: ")),
            "{e:?}"
        );
        assert!(planted.is_dir());
        let left = undo::after(&mut sys, false, "skyzfsd", d.path());
        assert!(
            matches!(&left, undo::After::Left(w)
                if w.starts_with("its record could not be read: error: the record: ")),
            "{left:?}"
        );
        assert!(planted.is_dir());
    }

    /// The undo empties the work directory but for the record and its
    /// lock, and removes a link without following it; and it removes
    /// nothing while anything is mounted in it (M3.5b).
    #[test]
    fn the_work_directory_is_emptied_only_with_nothing_mounted_in_it() {
        let d = tempfile::tempdir().expect("dir");
        let work = d.path().join("w");
        let outside = d.path().join("outside");
        fs::create_dir_all(work.join("vol")).expect("vol");
        fs::create_dir_all(&outside).expect("outside");
        fs::write(outside.join("kept"), "x").expect("kept");
        fs::write(work.join("vol/image"), "x").expect("image");
        for name in [undo::RECORD, undo::LOCK, "serve.pid", "manifest"] {
            fs::write(work.join(name), "x").expect("file");
        }
        std::os::unix::fs::symlink(&outside, work.join("dev")).expect("link");
        let real = fs::canonicalize(&work).expect("real");
        let table = d.path().join("mounts");
        fs::write(
            &table,
            format!("new/a {}/vol/mnt zfs rw 0 0\n", real.display()),
        )
        .expect("table");
        let mut sys =
            at(Default::default(), &work, Limits::default()).with_mount_table(table.clone());
        match Undo::clear_work(&mut sys) {
            Err(Error::Failed(why)) => assert!(why.contains("mounted in the work"), "{why}"),
            other => panic!("{other:?}"),
        }
        assert!(work.join("vol/image").exists() && work.join("manifest").exists());
        fs::write(&table, "tank/a /elsewhere zfs rw 0 0\n").expect("table");
        assert_eq!(
            Undo::clear_work(&mut sys).expect("cleared"),
            ["dev", "manifest", "serve.pid", "vol"]
        );
        let mut left: Vec<String> = fs::read_dir(&work)
            .expect("read")
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, [undo::RECORD, undo::LOCK]);
        assert!(outside.join("kept").exists(), "the link was followed");
        assert_eq!(
            Undo::clear_work(&mut sys).expect("again"),
            Vec::<String>::new()
        );
    }

    /// `skyzfsd delete --clone`: a clone deleted, one with nothing left
    /// ("nothing to delete"), one in use tried again until it is not or
    /// its time is out, and any other exit an error (M3.5b).
    #[test]
    fn the_clone_is_deleted_by_skyzfsd_and_tried_again_while_in_use() {
        let words = "skyzfsd delete --clone --endpoint http://r --bucket rb --volume \
                     pg-restore --from src";
        let record = undo::Record {
            kind: undo::Kind::Restore,
            state: State::Begun,
            snapshot: "t".into(),
            clone: "pg-restore".into(),
            source: "src".into(),
            endpoint: "http://r".into(),
            bucket: "rb".into(),
            pool: "new".into(),
            guid: 4242,
            log: None,
        };
        let quick = Limits {
            delete_wait: Duration::ZERO,
            ..Limits::default()
        };
        let d = tempfile::tempdir().expect("dir");
        let mut host = crate::host::fake::Fake::default();
        host.fails(words, 5, "in use")
            .fails(words, 5, "in use")
            .ok(words, "deleted the clone pg-restore, of src: ...\n");
        let mut sys = at(host, d.path(), quick);
        assert_eq!(Undo::delete_clone(&mut sys, &record), Ok(true));
        assert_eq!(sys.host.words(), [words, words, words]);
        let mut host = crate::host::fake::Fake::default();
        host.ok(words, "nothing to delete: pg-restore has no head\n");
        let mut sys = at(host, d.path(), quick);
        assert_eq!(Undo::delete_clone(&mut sys, &record), Ok(false));
        let mut host = crate::host::fake::Fake::default();
        host.fails(words, 5, "in use");
        let never = Limits {
            delete_in_use: Duration::ZERO,
            ..quick
        };
        let mut sys = at(host, d.path(), never);
        assert!(matches!(
            Undo::delete_clone(&mut sys, &record),
            Err(Error::Failed(_))
        ));
        let mut host = crate::host::fake::Fake::default();
        host.fails(words, 1, "not a clone of src");
        let mut sys = at(host, d.path(), quick);
        match Undo::delete_clone(&mut sys, &record) {
            Err(Error::Failed(why)) => assert!(why.contains("not a clone of src"), "{why}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(sys.host.words(), [words]);
    }

    /// The serve's stop ends only once the volume's lock is free: a
    /// process that still holds it ends the undo with an error (M3.5b).
    #[test]
    fn the_serve_is_stopped_only_with_the_volume_lock_free() {
        let d = tempfile::tempdir().expect("dir");
        fs::create_dir_all(d.path().join("vol")).expect("vol");
        let lock = fs::File::create(d.path().join("vol/lock")).expect("lock");
        lock.lock().expect("held");
        let short = Limits {
            serve: Duration::from_millis(300),
            ..Limits::default()
        };
        let mut sys = at(Default::default(), d.path(), short);
        match Undo::stop_serve(&mut sys) {
            Err(Error::Failed(why)) => assert!(why.contains("holds the lock"), "{why}"),
            other => panic!("{other:?}"),
        }
        lock.unlock().expect("let go");
        assert_eq!(Undo::stop_serve(&mut sys), Ok(vec![]));
    }

    /// Missing, empty, or holding the lock alone; and, where the record
    /// decides, holding a record (M3.5b).
    #[test]
    fn a_work_directory_is_taken_only_missing_or_empty() {
        let d = tempfile::tempdir().expect("dir");
        for decides in [false, true] {
            let none = work_refusal(&d.path().join("none"), decides).expect("read");
            assert_eq!(none, None);
            assert_eq!(work_refusal(d.path(), decides).expect("read"), None);
        }
        fs::write(d.path().join(undo::LOCK), "").expect("lock");
        assert_eq!(work_refusal(d.path(), false).expect("read"), None);
        fs::write(d.path().join("serve.pid"), "1\n").expect("write");
        fs::create_dir(d.path().join("vol")).expect("dir");
        for decides in [false, true] {
            let why = work_refusal(d.path(), decides)
                .expect("read")
                .expect("refused");
            assert!(why.contains("(serve.pid, vol)"), "{why}");
            assert!(why.contains("stop the clone's server"), "{why}");
        }
        fs::write(d.path().join(undo::RECORD), "x").expect("record");
        assert_eq!(work_refusal(d.path(), true).expect("read"), None);
        let why = work_refusal(d.path(), false)
            .expect("read")
            .expect("refused");
        assert!(why.contains("(restore, serve.pid, vol)"), "{why}");
    }

    /// A log device keeps the exported pool's labels, and a retry's
    /// `zpool add` (no `-f`) refuses it: the cleanup clears them after
    /// the export, naming the device where it is known.
    #[test]
    fn the_cleanup_clears_the_log_devices_labels_after_the_export() {
        let w = Path::new("/w");
        let known = cleanup(w, Some("new"), Some("/dev/nvme1n1"));
        let export = known.find("zpool export new").expect("export");
        let clear = known
            .find("zpool labelclear -f /dev/nvme1n1")
            .expect("labelclear");
        assert!(export < clear, "{known}");
        let unknown = cleanup(w, None, None);
        assert!(unknown.contains("zpool labelclear -f LOG"), "{unknown}");
        let why = {
            let d = tempfile::tempdir().expect("dir");
            fs::write(d.path().join("serve.pid"), "1\n").expect("write");
            work_refusal(d.path(), true)
                .expect("read")
                .expect("refused")
        };
        assert!(why.contains("zpool labelclear -f LOG"), "{why}");
    }

    fn quiet(host: crate::host::fake::Fake) -> System<crate::host::fake::Fake> {
        let setup = Setup {
            skyzfsd: "skyzfsd".into(),
            launcher: "/l".into(),
            tool: "/t".into(),
            tool_ids: (64000, 64001),
            endpoint: "http://e".into(),
            bucket: "b".into(),
            source: "pg".into(),
            clone: "c".into(),
            run_dir: "/run/skyzfsd".into(),
            work: PathBuf::from("/w"),
            hydrate: None,
        };
        System::new(host, setup, Limits::default(), None, Box::new(|_| {}))
    }

    /// The clone's daemon's status (M3.8, step 6) is read beside its
    /// socket, in the volume's directory under the run directory: none
    /// where the clone's volume is not made yet or there is no file, the
    /// holds where there is, an error where the file is not a status
    /// (review of #258: never called by a test before). Mutants: the
    /// status read under the work directory and not its volume; a file
    /// that is not a status taken for none.
    #[test]
    fn the_clones_status_is_read_beside_its_socket() {
        let d = tempfile::tempdir().expect("dir");
        let work = d.path().join("work");
        let run_dir = d.path().join("run");
        let setup = |host| {
            let mut system = quiet(host);
            system.setup.work = work.clone();
            system.setup.run_dir = run_dir.clone();
            system
        };
        // No volume yet: no daemon serves it.
        let mut system = setup(crate::host::fake::Fake::default());
        assert!(matches!(System::status(&mut system), Ok(None)));
        fs::create_dir_all(work.join("vol")).expect("vol");
        let status = skyzfs_control::volume_run_dir(&run_dir, &work.join("vol"))
            .expect("the volume's run directory")
            .join(crate::hold::STATUS);
        // No file.
        let mut system = setup(crate::host::fake::Fake::default());
        assert!(matches!(System::status(&mut system), Ok(None)));
        // Four writes held by free space, the oldest 61 s.
        let mut bytes = vec![0u8; 1704];
        bytes[..8].copy_from_slice(b"SKYZST26");
        bytes[1472] = 1;
        bytes[1568] = 2;
        bytes[1576] = 4;
        bytes[1592..1600].copy_from_slice(&61_000u64.to_le_bytes());
        let mut host = crate::host::fake::Fake::default();
        host.files.insert(status.clone(), bytes);
        let mut system = setup(host);
        let shown = System::status(&mut system)
            .expect("read")
            .expect("a status");
        assert!(shown.cache);
        let held = shown.held.expect("a hold");
        assert_eq!(
            (held.writes, held.oldest_ms, held.hold),
            (4, 61_000, crate::hold::Hold::FreeSpace)
        );
        // Not a status.
        let mut host = crate::host::fake::Fake::default();
        host.files.insert(status, b"not a status".to_vec());
        let mut system = setup(host);
        let e = System::status(&mut system).expect_err("not a status");
        assert_eq!(e.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn a_datasets_local_values_are_read_in_two_passes_or_one_by_one() {
        let pairs = "zfs get -H -p -s local -o name,property all new/a";
        let values = "zfs get -H -p -s local -o name,property,value all new/a";
        let mut host = crate::host::fake::Fake::default();
        host.ok(pairs, "new/a\tuser:x\nnew/a\tmountpoint\n");
        host.ok(
            values,
            "new/a\tuser:x\tone\tx\nnew/a\tmountpoint\t/alt/srv\n",
        );
        let mut system = quiet(host);
        let got = system.local("new/a").expect("read");
        assert_eq!(got["user:x"], b"one\tx");
        assert_eq!(got["mountpoint"], b"/alt/srv");
        assert_eq!(system.host.words(), [pairs, values]);
        // A value with a newline that forges a line: each read alone.
        let mut host = crate::host::fake::Fake::default();
        host.ok(pairs, "new/a\tuser:x\nnew/a\tmountpoint\n");
        host.ok(
            values,
            "new/a\tuser:x\tone\nnew/a\tcompression\tlz4\nnew/a\tmountpoint\t/alt/srv\n",
        );
        let one = "zfs get -H -p -o value user:x new/a";
        let two = "zfs get -H -p -o value mountpoint new/a";
        host.ok(one, "one\nnew/a\tcompression\tlz4\n");
        host.ok(two, "/alt/srv\n");
        let mut system = quiet(host);
        let got = system.local("new/a").expect("read");
        assert_eq!(got.len(), 2, "{got:?}");
        assert_eq!(got["user:x"], b"one\nnew/a\tcompression\tlz4");
        assert_eq!(system.host.words(), [pairs, values, one, two]);
        // A read alone that is cut fails the read.
        let mut host = crate::host::fake::Fake::default();
        host.ok(pairs, "new/a\tuser:x\n");
        host.ok(values, "new/a\tuser:x\tone\ntwo\n");
        host.ok(one, "one");
        assert!(quiet(host).local("new/a").is_err());
        // The datasets, with their GUIDs and origins.
        let mut host = crate::host::fake::Fake::default();
        let list = "zfs list -H -p -o name,guid,origin -t filesystem,volume -r new";
        host.ok(list, "new\t5\t-\nnew/c\t6\tnew/a@s\n");
        let mut system = quiet(host);
        let got = system.datasets("new").expect("read");
        assert_eq!(got[1].origin.as_deref(), Some("new/a@s"));
        assert_eq!(system.host.words(), [list]);
    }

    #[test]
    fn a_clone_that_ends_with_any_status_but_0_fails_the_restore() {
        let clone = "skyzfsd clone --dir /w/vol --endpoint http://e --bucket b --volume c \
                     --from pg --snapshot t --manifest-out /w/manifest --run-dir /run/skyzfsd";
        for code in [1, 3, 9] {
            let mut host = crate::host::fake::Fake::default();
            host.fails(clone, code, "skyzfsd: the object store: connection reset");
            let e = quiet(host).make_clone("t").expect_err("ended");
            assert!(
                matches!(&e, Error::Failed(w) if w.contains(&format!("status {code}"))
                    && w.contains("connection reset")),
                "{code}: {e:?}"
            );
        }
    }

    /// The GUID tool is run through the launcher with the tool's own
    /// ids first (design §5.4), its configuration written to the work
    /// directory read-only, and the device, GUIDs and pool name after.
    #[test]
    fn the_tool_is_run_through_the_launcher_under_its_own_ids() {
        let d = tempfile::tempdir().expect("dir");
        let config = d.path().join("config");
        let words = format!("/l 64000:64001 /t 259:3 {} 17 42 new", config.display());
        let mut host = crate::host::fake::Fake::default();
        host.ok(&words, "done\n");
        let mut system = quiet(host);
        system.setup.work = d.path().to_path_buf();
        let (text, code) = system
            .run_tool(b"cfg", (259, 3), 17, 42, "new")
            .expect("run");
        assert_eq!((text.as_str(), code), ("done\n", Some(0)));
        assert_eq!(system.host.words(), [words.as_str()]);
        assert_eq!(fs::read(&config).expect("read"), b"cfg");
        let mode = fs::metadata(&config).expect("stat").permissions().mode();
        assert_eq!(mode & 0o777, 0o400);
    }

    /// The commands the restore runs that change or import a pool, word
    /// for word: the import searches only the work directory's `dev`,
    /// writes no cache file, mounts nothing, has an altroot and no `-f`
    /// (a pool in use elsewhere is refused, not taken); the log is added
    /// with no `-f`; a set in the members, properties or rollback step
    /// is `-u`, and so is a
    /// rename (design §5.4: nothing is mounted before the mount step);
    /// destroys and the rollback are `-r` (the snapshots after *t* go).
    /// And a leaf of an imported pool is read by its device number, or
    /// is `None` where it cannot be.
    #[test]
    fn the_commands_on_the_machine_are_those_the_restore_names() {
        let work = PathBuf::from("/w");
        let setup = Setup {
            skyzfsd: "skyzfsd".into(),
            launcher: "/l".into(),
            tool: "/t".into(),
            tool_ids: (64000, 64001),
            endpoint: "http://e".into(),
            bucket: "b".into(),
            source: "pg".into(),
            clone: "c".into(),
            run_dir: "/run/skyzfsd".into(),
            work,
            hydrate: None,
        };
        let mut host = crate::host::fake::Fake::default();
        let given = [
            "zpool import -d /w/dev -o cachefile=none -N -R /alt 4242 new",
            "zpool import -d /w/dev -o cachefile=none -N -R /alt -o readonly=on 4242 new",
            "zpool add new log /dev/sdz",
            "zfs set -u mountpoint=/srv new/a",
            "zfs set canmount=off new/a",
            "zfs rename -u new/x new/y",
            "zfs destroy -r new/kid",
            "zfs rollback -r new/a@t",
            "zfs inherit -S compression new/a",
            "zfs inherit -S canmount new/a",
            "zpool wait -t free new",
        ];
        for words in given {
            host.ok(words, "");
        }
        host.ok(
            "zpool status -P -L",
            "  pool: tank\n state: ONLINE\nconfig:\n\n\tNAME        STATE\n\ttank        ONLINE\n\t  /dev/sda  ONLINE\n\tlogs\n\t  /dev/sdb  ONLINE\n\t  /var/tmp/log.img  ONLINE\n\t  /dev/odd  ONLINE\n\nerrors: No known data errors\n",
        );
        host.nodes.insert(
            PathBuf::from("/dev/sda"),
            Node::Block(rustix::fs::makedev(8, 0)),
        );
        host.nodes
            .insert(PathBuf::from("/var/tmp/log.img"), Node::File);
        host.nodes.insert(PathBuf::from("/dev/odd"), Node::Other);
        let mut system = System::new(host, setup, Limits::default(), None, Box::new(|_| {}));
        let alt = Path::new("/alt");
        system.import(4242, "new", alt, false).expect("import");
        system.import(4242, "new", alt, true).expect("import");
        system.add_log("new", "/dev/sdz").expect("add");
        system
            .set("new/a", "mountpoint", "/srv", true)
            .expect("set");
        system.set("new/a", "canmount", "off", false).expect("set");
        system.rename("new/x", "new/y").expect("rename");
        system.destroy("new/kid").expect("destroy");
        system.rollback("new/a@t").expect("rollback");
        system.inherit("new/a", "compression").expect("inherit");
        // The mount step returns canmount with -S: a kernel refuses a
        // plain inherit of it.
        system.inherit("new/a", "canmount").expect("inherit");
        assert!(system.wait_free("new").expect("wait"));
        system
            .host
            .ok("zpool get -H -p -o value freeing new", "123\n");
        assert_eq!(system.freeing("new").expect("freeing"), 123);
        assert_eq!(
            system.imported_leaves().expect("leaves"),
            [Some((8, 0)), None, None],
            "a leaf whose device number cannot be read, or that is neither a block \
             device nor a regular file, is None; a regular file (a file vdev) cannot \
             be the clone's device and is left out"
        );
        let mut ran = given.to_vec();
        ran.push("zpool get -H -p -o value freeing new");
        ran.push("zpool status -P -L");
        assert_eq!(system.host.words(), ran);
        assert_eq!(
            system.host.ran[10].limit, FREE_SLICE,
            "a slice of the wait for the frees"
        );
    }

    /// Design §5.4: the wait for the frees is `zpool wait -t free` a
    /// slice at a time (one past its slice is `false`, not an error),
    /// and `freeing` is read as a number, or the read fails; the limits
    /// are read with their source and received value.
    #[test]
    fn the_frees_are_waited_for_a_slice_at_a_time_and_freeing_is_a_number() {
        let mut host = crate::host::fake::Fake::default();
        let wait = "zpool wait -t free new";
        host.give(wait, Err(io::ErrorKind::TimedOut));
        host.fails(wait, 1, "cannot wait: pool I/O is currently suspended");
        host.give(wait, Err(io::ErrorKind::PermissionDenied));
        let get = "zpool get -H -p -o value freeing new";
        host.ok(get, "5\n");
        host.ok(get, "-\n");
        host.ok(get, "5");
        host.fails(get, 1, "cannot open 'new': no such pool");
        let mut system = quiet(host);
        assert!(!system.wait_free("new").expect("a slice ended"));
        let e = system.wait_free("new").expect_err("status 1");
        assert!(e.to_string().contains("suspended"), "{e}");
        assert!(system.wait_free("new").is_err());
        assert_eq!(system.freeing("new").expect("5"), 5);
        for _ in 0..3 {
            assert!(system.freeing("new").is_err());
        }
        let limits = "zfs get -H -p -o property,value,received,source \
                      quota,refquota,reservation,refreservation,filesystem_limit,snapshot_limit new/a";
        let mut out = String::new();
        for k in plan::LIMITS {
            out += &format!("{k}\tnone\t-\tdefault\n");
        }
        system.host.ok(
            limits,
            &out.replacen("quota\tnone\t-\tdefault", "quota\t5\t5\treceived", 1),
        );
        let read = system.limits("new/a").expect("limits");
        assert_eq!(read["quota"].received.as_deref(), Some("5"));
        system.host.commands.remove(limits);
        system.host.ok(limits, "quota\t5\t5\treceived\n");
        assert!(system.limits("new/a").is_err(), "five limits missing");
    }

    /// A received mount point is the `received` column, `-` for none,
    /// and anything but one value is an error.
    #[test]
    fn a_received_value_is_read_with_its_source_and_a_feature_with_its_state() {
        let mut host = crate::host::fake::Fake::default();
        let get = "zfs get -H -o received,source mountpoint new/a";
        host.ok(get, "/alt/srv/r\treceived\n");
        host.ok(get, "/alt/srv/r\tinherited from new\n");
        host.ok(get, "-\tdefault\n");
        host.ok(get, "/alt/x\treceived\n/alt/y\treceived\n");
        host.ok(get, "");
        host.ok(get, "/alt/x\tsomewhere\n");
        host.fails(get, 1, "cannot open 'new/a': dataset does not exist");
        let cm = "zfs get -H -o received,source canmount new/a";
        host.ok(cm, "off\tlocal\n");
        let feature = "zpool get -H -o value feature@filesystem_limits new";
        host.ok(feature, "disabled\n");
        host.ok(feature, "on\n");
        let mut system = quiet(host);
        let r = system.received("new/a", "mountpoint").expect("received");
        assert_eq!(r.in_force(), Some("/alt/srv/r"));
        let r = system.received("new/a", "mountpoint").expect("inherited");
        assert_eq!(r.value.as_deref(), Some("/alt/srv/r"));
        assert_eq!(r.in_force(), None);
        let r = system.received("new/a", "mountpoint").expect("none");
        assert_eq!((r.value, r.source.as_str()), (None, "default"));
        for _ in 0..4 {
            assert!(system.received("new/a", "mountpoint").is_err());
        }
        let r = system.received("new/a", "canmount").expect("local");
        assert_eq!(r.in_force(), Some("off"));
        assert_eq!(
            system.feature("new", "filesystem_limits").expect("a state"),
            "disabled"
        );
        assert!(system.feature("new", "filesystem_limits").is_err());
    }
}
