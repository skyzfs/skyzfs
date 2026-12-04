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
//!   RUN`, started in a process group of its own with its output in
//!   `WORK/serve.out` and `WORK/serve.err`, and left running: the
//!   restored pool's device is the one it serves. Its first line,
//!   `ready /dev/ublkbN` ([`ready_line`]), is waited for, at most
//!   [`Limits::serve`]; its pid is written to `WORK/serve.pid`. The
//!   four label areas are then read from the device.
//! - [`Ops::imported_leaves`]: `zpool status -P -L` of every pool; each
//!   word that begins a vdev's line with `/` is a leaf, and its device
//!   number is read by `stat` ([`status_leaves`]).
//! - [`Ops::run_tool`]: the configuration written to `WORK/config`
//!   (mode 0400), then `LAUNCHER TOOL MAJOR:MINOR WORK/config EXPECTED
//!   NEW NAME`.
//! - [`Ops::import`]: `zpool import -d WORK/dev -o cachefile=none -N -R
//!   ALTROOT [-o readonly=on] GUID POOL`, where `WORK/dev` holds one
//!   entry, a link to the clone's device, so that no other device is
//!   scanned. No `-f`: the tool exported the pool (this module's
//!   reading; the stand-in forced the read-only import).
//! - [`Ops::add_log`]: `zpool add POOL log DEVICE`, without `-f`: a
//!   device that holds a label or a file system is refused by ZFS, and
//!   a person decides.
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
//! `zfs get -H -p -s local -o property,value all DS`, one property a
//! line. A value with a newline makes a line with no tab, which fails
//! the read ([`local_lines`]); a value with a newline and a tab after it
//! is read as two properties. The manifest's values hold no NUL and are
//! text ([`super::plan::text_locals`]); a pool's own values after *t*
//! are what this reads, and a value so made is not one ZFS gives a
//! native property.
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use super::plan::Snap;
use super::run::{Areas, Clone, Error, Ops, Resolved};
use crate::host::{Host, Node, Output};
use crate::manifest::Manifest;
use crate::zfs::cli::holds_batches;

/// The size of one of the pool's four label areas.
pub const LABEL: u64 = 256 << 10;

/// The time limits of the commands, provisional (no figure of a run
/// sets them yet).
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
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            clone: Duration::from_secs(600),
            serve: Duration::from_secs(120),
            tool: Duration::from_secs(300),
            read: Duration::from_secs(300),
            change: Duration::from_secs(900),
        }
    }
}

/// Where the restore's files are, and the programs it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setup {
    /// `skyzfsd`.
    pub skyzfsd: String,
    /// `skyzfs-reguid-launch`, an absolute path.
    pub launcher: PathBuf,
    /// The GUID tool, an absolute path.
    pub tool: PathBuf,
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
    /// nothing; it is never waited for once ready.
    serve: Option<Child>,
}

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
        }
    }

    /// The pid of the serve this restore started, if it did.
    pub fn serve_pid(&self) -> Option<u32> {
        self.serve.as_ref().map(Child::id)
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
        let limit = self.limits.change;
        self.must("zfs", args, limit)
    }

    fn read(&mut self, program: &str, args: &[&str]) -> Result<String, Error> {
        let limit = self.limits.read;
        self.must(program, args, limit)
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

/// The group named on `skyzfsd clone`'s line (`..., the pool's
/// transaction group G[...]`).
pub fn clone_line(line: &str) -> Result<u64, String> {
    let at = "the pool's transaction group ";
    let Some(i) = line.find(at) else {
        return Err(format!(
            "skyzfsd clone's line names no transaction group (a skyzfsd older than this \
             agent?): {}",
            line.trim()
        ));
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

/// `zfs get -H -p -s local -o property,value all DS`'s lines.
pub fn local_lines(out: &str) -> Result<BTreeMap<String, String>, String> {
    let mut local = BTreeMap::new();
    for line in out.lines() {
        let Some((k, v)) = line.split_once('\t') else {
            return Err(format!(
                "zfs get gave a line that is not a property: {line:?} (a value with a newline)"
            ));
        };
        local.insert(k.to_string(), v.to_string());
    }
    Ok(local)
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

/// The four label areas of the device at `path`.
fn label_areas(path: &Path) -> io::Result<Areas> {
    let mut f = fs::File::open(path)?;
    let size = f.seek(SeekFrom::End(0))?;
    if size < 4 * LABEL {
        return Err(io::Error::other(format!(
            "{size} bytes, too small for four labels"
        )));
    }
    let mut areas = Vec::with_capacity(4);
    for at in [0, LABEL, size - 2 * LABEL, size - LABEL] {
        let mut buf = vec![0u8; LABEL as usize];
        f.seek(SeekFrom::Start(at))?;
        f.read_exact(&mut buf)?;
        areas.push((at, buf));
    }
    Ok(areas)
}

impl<H: Host> Ops for System<H> {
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

    fn resolve(&mut self, snapshot: &str) -> Result<Resolved, Error> {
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
        let out = self.run(&s.skyzfsd, &args, self.limits.clone)?;
        match out.code {
            Some(0) => {}
            // skyzfsd's refusals (status 1) say what to do.
            Some(1) => return Err(Error::Refused(said(&s.skyzfsd, &args[..2], &out))),
            _ => return Err(Error::Failed(said(&s.skyzfsd, &args[..2], &out))),
        }
        let line = String::from_utf8_lossy(&out.stdout).into_owned();
        let group = clone_line(&line).map_err(Error::Failed)?;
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
        let child = Command::new(&s.skyzfsd)
            .arg("serve")
            .arg("--dir")
            .arg(s.volume())
            .arg("--run-dir")
            .arg(&s.run_dir)
            .stdin(Stdio::null())
            .stdout(stdout)
            .stderr(stderr)
            .process_group(0)
            .spawn()
            .map_err(|e| Error::Failed(format!("{} serve: {e}", s.skyzfsd)))?;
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
                Some(Ok(Some(status))) => Some(status.to_string()),
                Some(Err(e)) => Some(e.to_string()),
                _ => None,
            };
            if let Some(how) = ended {
                let err = fs::read_to_string(&err_path).unwrap_or_default();
                return Err(Error::Failed(format!(
                    "skyzfsd serve of the clone ended ({how}) before its device was ready: {}",
                    err.trim()
                )));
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
            leaves.push(match self.host.stat(Path::new(&path)) {
                Ok(Node::Block(rdev)) => Some(numbers(rdev)),
                _ => None,
            });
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
        let (expected, new) = (expected.to_string(), new.to_string());
        let out = self.run(
            &launcher,
            &[&tool, &numbers, &config, &expected, &new, name],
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
        let limit = self.limits.change;
        self.must("zpool", &args, limit).map(drop)
    }

    fn add_log(&mut self, pool: &str, device: &str) -> Result<(), Error> {
        let limit = self.limits.change;
        self.must("zpool", &["add", pool, "log", device], limit)
            .map(drop)
    }

    fn snapshots(&mut self, pool: &str) -> Result<Vec<Snap>, Error> {
        let out = self.read(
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

    fn datasets(&mut self, pool: &str) -> Result<Vec<String>, Error> {
        let out = self.read(
            "zfs",
            &[
                "list",
                "-H",
                "-o",
                "name",
                "-t",
                "filesystem,volume",
                "-r",
                pool,
            ],
        )?;
        Ok(out.lines().map(str::to_string).collect())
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
        self.zfs(&["inherit", prop, dataset]).map(drop)
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), Error> {
        self.zfs(&["rename", "-u", from, to]).map(drop)
    }

    fn destroy(&mut self, dataset: &str) -> Result<(), Error> {
        self.zfs(&["destroy", "-r", dataset]).map(drop)
    }

    fn local(&mut self, dataset: &str) -> Result<BTreeMap<String, String>, Error> {
        let out = self.read(
            "zfs",
            &[
                "get",
                "-H",
                "-p",
                "-s",
                "local",
                "-o",
                "property,value",
                "all",
                dataset,
            ],
        )?;
        local_lines(&out).map_err(Error::Failed)
    }

    fn rollback(&mut self, snapshot: &str) -> Result<(), Error> {
        self.zfs(&["rollback", "-r", snapshot]).map(drop)
    }

    fn mountpoint(&mut self, dataset: &str) -> Result<String, Error> {
        let out = self.read("zfs", &["get", "-H", "-o", "value", "mountpoint", dataset])?;
        Ok(out.trim_end_matches('\n').to_string())
    }

    fn mount(&mut self, dataset: &str) -> Result<(), Error> {
        self.zfs(&["mount", dataset]).map(drop)
    }

    fn unmount(&mut self, source: &str, place: &str) -> Result<(), Error> {
        let limit = self.limits.change;
        if source.contains('@') {
            // `zfs unmount` refuses a snapshot's mount.
            self.must("umount", &[place], limit).map(drop)
        } else {
            self.zfs(&["unmount", source]).map(drop)
        }
    }

    fn mounted(&mut self, pool: &str) -> Result<Vec<(String, String)>, Error> {
        let table = fs::read_to_string("/proc/self/mounts")
            .map_err(|e| Error::Failed(format!("/proc/self/mounts: {e}")))?;
        Ok(mount_lines(&table, pool))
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
        let limit = self.limits.change;
        self.must(
            "mount",
            &["-t", "zfs", "-o", options, source, &target],
            limit,
        )
        .map(drop)
    }
}

/// What a work directory holds that keeps a restore from starting in
/// it: nothing where it is missing or empty (the lead's ruling on point
/// 6 of the plan: until M3.5b's record, a restore does not start where
/// another left its files).
pub fn work_refusal(work: &Path) -> Result<Option<String>, io::Error> {
    let entries = match fs::read_dir(work) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut names: Vec<String> = entries
        .map(|e| e.map(|e| e.file_name().to_string_lossy().into_owned()))
        .collect::<Result<_, _>>()?;
    if names.is_empty() {
        return Ok(None);
    }
    names.sort();
    let shown = work.display();
    Ok(Some(format!(
        "{shown} is not empty ({}): a restore starts only in a work directory that is missing \
         or empty. {}",
        names.join(", "),
        cleanup(work, None)
    )))
}

/// What a person does with a work directory a restore left: the
/// restored or browsed pool stays where it is wanted; otherwise each
/// step undone by hand (M3.5b makes this the agent's).
pub fn cleanup(work: &Path, pool: Option<&str>) -> String {
    let w = work.display();
    let export = pool.map_or_else(
        || "export the pool it imported, if any (zpool export POOL; a browse's mounts are \
            unmounted first)"
            .to_string(),
        |p| format!("export the pool {p}, if it was imported (zpool export {p}; a browse's mounts are unmounted first)"),
    );
    format!(
        "To clean up after a restore that did not end done: {export}; stop the clone's \
         server, whose pid is in {w}/serve.pid (kill PID); then remove {w}. A log device \
         added to the pool leaves with it. The clone stays in object storage, pinned, until \
         it is deleted (M3.7)"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(clone_line("the pool's transaction group x").is_err());
        for bad in ["812x", "+812", "", "99999999999999999999"] {
            let l = format!("the pool's transaction group {bad}\n");
            assert!(clone_line(&l).is_err(), "{bad:?}");
        }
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
        let l = local_lines("mountpoint\t/srv/a\nuser:x\ta b\n").expect("read");
        assert_eq!(l["mountpoint"], "/srv/a");
        assert_eq!(l["user:x"], "a b");
        assert!(local_lines("user:x\tone\ntwo\n").is_err());
        let s = snapshot_lines("p@t\t17\t40\np/a@t\t18\t40\n").expect("read");
        assert_eq!(s[1].name, "p/a@t");
        assert_eq!((s[1].guid, s[1].createtxg), (18, 40));
        assert!(snapshot_lines("p@t\t17\n").is_err());
        assert!(snapshot_lines("p@t\tx\t40\n").is_err());
    }

    #[test]
    fn a_work_directory_is_taken_only_missing_or_empty() {
        let d = tempfile::tempdir().expect("dir");
        assert_eq!(work_refusal(&d.path().join("none")).expect("read"), None);
        assert_eq!(work_refusal(d.path()).expect("read"), None);
        fs::write(d.path().join("serve.pid"), "1\n").expect("write");
        fs::create_dir(d.path().join("vol")).expect("dir");
        let why = work_refusal(d.path()).expect("read").expect("refused");
        assert!(why.contains("(serve.pid, vol)"), "{why}");
        assert!(why.contains("stop the clone's server"), "{why}");
    }

    /// The commands the restore runs that change or import a pool, word
    /// for word: the import searches only the work directory's `dev`,
    /// writes no cache file, mounts nothing, has an altroot and no `-f`
    /// (a pool in use elsewhere is refused, not taken); the log is added
    /// with no `-f`; a set in the properties step is `-u`, and so is a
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
            endpoint: "http://e".into(),
            bucket: "b".into(),
            source: "pg".into(),
            clone: "c".into(),
            run_dir: "/run/skyzfsd".into(),
            work,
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
            "zfs inherit compression new/a",
        ];
        for words in given {
            host.ok(words, "");
        }
        host.ok(
            "zpool status -P -L",
            "  pool: tank\n state: ONLINE\nconfig:\n\n\tNAME        STATE\n\ttank        ONLINE\n\t  /dev/sda  ONLINE\n\tlogs\n\t  /dev/sdb  ONLINE\n\nerrors: No known data errors\n",
        );
        host.nodes.insert(
            PathBuf::from("/dev/sda"),
            Node::Block(rustix::fs::makedev(8, 0)),
        );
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
        assert_eq!(
            system.imported_leaves().expect("leaves"),
            [Some((8, 0)), None],
            "a leaf whose device number cannot be read is None"
        );
        let mut ran = given.to_vec();
        ran.push("zpool status -P -L");
        assert_eq!(system.host.words(), ran);
    }
}
