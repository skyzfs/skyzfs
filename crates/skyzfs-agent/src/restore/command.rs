//! `skyzfs-agent restore` and `skyzfs-agent browse`: the premises
//! checked before anything is made, the run ([`super::run`] on
//! [`super::system::System`]), and what is said at its end.
//!
//! # Before anything is made
//!
//! In this order, each a refusal (exit 5) that makes nothing:
//!
//! 1. The work directory is missing or empty ([`work_refusal`]). A
//!    restore leaves its files there, done or not: a restore that is
//!    done keeps the clone's volume there, served, and one that is not
//!    is cleaned up by hand ([`cleanup`]) until M3.5b makes that the
//!    agent's (the lead's ruling on point 6 of the plan).
//! 2. For a restore, the log device (`--log`) is a block device, or a
//!    regular file all of whose bytes are allocated ([`log_refusal`]):
//!    the design makes the log allocated storage, and the agent makes
//!    no file of its own (the lead's ruling on point 2).
//! 3. No pool of the name `--pool` is imported on this node.
//!
//! # At the end
//!
//! A restore that is done says on standard error where the pool's
//! device comes from: `skyzfsd serve`, started by the restore and left
//! running. After a reboot the device is gone until that serve is
//! started again for the work directory's volume (who starts it is not
//! M3.5: the lead's ruling on point 1). A browse that is done says how
//! to end it. A restore or browse that is not done says what it left
//! and how to clean it up.
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt};
use std::path::Path;
use std::time::Duration;

use super::run::{self, Error, Options};
use super::system::{cleanup, work_refusal, Limits, Pause, Setup, System};
use crate::host::Host;
use crate::program::exit;

/// `skyzfsd serve`'s run directory where `--run-dir` is not given.
pub const RUN_DIR: &str = "/run/skyzfsd";

/// The GUID tool's user and group ids where `--reguid-ids` is not given
/// (design §5.4: ids of its own, not 0 and not nobody's).
///
/// Conservative reading, where the design is silent on how the ids are
/// chosen: a fixed pair, outside the ranges Debian and systemd hand out
/// (65000 to 65533 is reserved; systemd's dynamic users end at 65519),
/// that the launcher refuses where a process holds the user id. An
/// operator whose host uses it names others with `--reguid-ids`.
pub const TOOL_IDS: (u32, u32) = (65533, 65533);

/// `--reguid-ids UID:GID`: decimal, and neither 0, nobody's (65534) nor
/// -1 to the kernel (65535, 4294967295), which the launcher refuses too.
pub fn tool_ids(s: &str) -> Result<(u32, u32), String> {
    let number = |w: &str| -> Option<u32> {
        if w.is_empty() || !w.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        w.parse()
            .ok()
            .filter(|n| ![0, 65534, 65535, u32::MAX].contains(n))
    };
    s.split_once(':')
        .and_then(|(u, g)| Some((number(u)?, number(g)?)))
        .ok_or_else(|| {
            format!(
                "--reguid-ids: {s:?} is not UID:GID in decimal, neither 0, 65534, 65535 \
                 nor 4294967295"
            )
        })
}

/// What `restore` and `browse` are asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restore {
    /// The programs and the places.
    pub setup: Setup,
    /// The snapshot, the pool, the altroot, the log, the rig's controls.
    pub options: Options,
    /// The test hook's pause.
    pub pause: Option<Pause>,
}

/// A snapshot's name as `skyzfsd clone` takes it: 1 to 128 of `A-Z`,
/// `a-z`, `0-9`, `.`, `-` and `_`.
pub fn snapshot_name(t: &str) -> Result<(), String> {
    let ok = (1..=128).contains(&t.len())
        && t.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
    if ok {
        Ok(())
    } else {
        Err(format!(
            "--snapshot: {t:?} is not 1 to 128 of A-Z, a-z, 0-9, '.', '-' and '_'"
        ))
    }
}

/// The words ZFS keeps from the start of a pool's name.
const RESERVED: [&str; 6] = ["mirror", "raidz", "draid", "spare", "log", "cache"];

/// A pool's name: a letter, then letters, digits, `_`, `-`, `.` and
/// `:`, at most 200 bytes, and not beginning with a word ZFS keeps (a
/// conservative reading of ZFS's rule, which also takes a space).
pub fn pool_name(p: &str) -> Result<(), String> {
    let ok = !p.is_empty()
        && p.len() <= 200
        && p.as_bytes()[0].is_ascii_alphabetic()
        && p.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'))
        && !RESERVED.iter().any(|r| p.starts_with(r));
    if ok {
        Ok(())
    } else {
        Err(format!(
            "--pool: {p:?} is not a pool's name: a letter, then letters, digits, '_', '-', \
             '.' and ':', not beginning with {}",
            RESERVED.join(", ")
        ))
    }
}

/// Why `log` is not a log device a restore adds: missing, neither a
/// block device nor a regular file, or a file with bytes that are not
/// allocated (sparse). `None` where it is one.
pub fn log_refusal(log: &Path) -> Option<String> {
    let shown = log.display();
    let m = match fs::metadata(log) {
        Ok(m) => m,
        Err(e) => return Some(format!("the log device {shown}: {e}")),
    };
    if m.file_type().is_block_device() {
        return None;
    }
    if !m.is_file() {
        return Some(format!(
            "the log device {shown} is neither a block device nor a regular file"
        ));
    }
    let allocated = m.blocks().saturating_mul(512);
    if m.len() == 0 || allocated < m.len() {
        return Some(format!(
            "the log device {shown} is a file of {} bytes of which {allocated} are allocated: \
             the pool's log is allocated storage, and a sparse file can fail a write the log \
             has acknowledged. Allocate it whole first (for one, fallocate -l SIZE {shown}) or \
             give a block device",
            m.len()
        ));
    }
    None
}

/// Whether `zpool list -H -o name` names `pool`.
fn imported<H: Host>(host: &mut H, pool: &str) -> Result<bool, String> {
    let out = host
        .run(
            "zpool",
            &["list", "-H", "-o", "name"],
            &[],
            Duration::from_secs(60),
        )
        .map_err(|e| format!("zpool list: {e}"))?;
    if out.code != Some(0) {
        return Err(format!(
            "zpool list: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .any(|l| l == pool))
}

/// Run `restore` (`restore` true) or `browse` with `r` on `host`; the
/// output lines to `out`, the rest to `err`. The exit code: 0 done, 1
/// an error, 5 refused.
pub fn execute<H: Host>(
    restore: bool,
    r: &Restore,
    mut host: H,
    out: Box<dyn FnMut(&str)>,
    err: &mut dyn Write,
) -> i32 {
    let work = &r.setup.work;
    let o = &r.options;
    let refused = |err: &mut dyn Write, why: String| {
        let _ = writeln!(err, "skyzfs-agent: refused: {why}");
        exit::PREMISE
    };
    match work_refusal(work) {
        Ok(None) => {}
        Ok(Some(why)) => return refused(err, why),
        Err(e) => {
            let _ = writeln!(err, "skyzfs-agent: error: {}: {e}", work.display());
            return exit::ERROR;
        }
    }
    if let Some(log) = &o.log {
        if let Some(why) = log_refusal(Path::new(log)) {
            return refused(err, why);
        }
    }
    match imported(&mut host, &o.pool) {
        Ok(false) => {}
        Ok(true) => {
            return refused(
                err,
                format!(
                    "a pool named {} is imported on this node: give another --pool",
                    o.pool
                ),
            )
        }
        Err(e) => {
            let _ = writeln!(err, "skyzfs-agent: error: {e}");
            return exit::ERROR;
        }
    }
    if let Err(e) = fs::DirBuilder::new().mode(0o700).create(work) {
        if e.kind() != io::ErrorKind::AlreadyExists {
            let _ = writeln!(err, "skyzfs-agent: error: {}: {e}", work.display());
            return exit::ERROR;
        }
    }
    let mut system = System::new(
        host,
        r.setup.clone(),
        Limits::default(),
        r.pause.clone(),
        out,
    );
    let result = if restore {
        run::restore(&mut system, o)
    } else {
        run::browse(&mut system, o)
    };
    let pid = system
        .serve_pid()
        .map_or_else(|| "none started".to_string(), |p| p.to_string());
    let vol = r.setup.volume();
    let (vol, alt, run_dir) = (
        vol.display(),
        o.altroot.display(),
        r.setup.run_dir.display(),
    );
    match result {
        Ok(()) if restore => {
            let _ = writeln!(
                err,
                "{}",
                restored_message(&o.snapshot, &o.pool, &pid, &vol, &run_dir, &alt)
            );
            exit::PUBLISHED
        }
        Ok(()) => {
            let _ = writeln!(
                err,
                "skyzfs-agent: snap/{} is shown read-only under {alt} from the pool {}, \
                 served by skyzfsd (pid {pid}) from {vol}. To end it: unmount its mounts under \
                 {alt}, zpool export {}, stop the server (kill {pid}), and remove {}",
                o.snapshot,
                o.pool,
                o.pool,
                work.display()
            );
            exit::PUBLISHED
        }
        Err(e) => {
            let code = match e {
                Error::Refused(_) => exit::PREMISE,
                Error::Failed(_) => exit::ERROR,
            };
            let _ = writeln!(
                err,
                "skyzfs-agent: {e}\nskyzfs-agent: {}",
                cleanup(work, Some(&o.pool), o.log.as_deref())
            );
            code
        }
    }
}

/// What the agent says after a restore: where the pool's device is
/// served from, and how the pool is imported after a reboot, under its
/// altroot and with nothing mounted (the lead's ruling on #230 at
/// 1960f5b, P1).
pub fn restored_message(
    snapshot: &str,
    pool: &str,
    pid: &str,
    vol: &dyn std::fmt::Display,
    run_dir: &dyn std::fmt::Display,
    alt: &dyn std::fmt::Display,
) -> String {
    format!(
        "skyzfs-agent: restored snap/{snapshot} into the pool {pool}. Its device is served by \
         skyzfsd (pid {pid}) from {vol}: after a reboot the device is gone until \
         skyzfsd serve --dir {vol} --run-dir {run_dir} is started again, and the pool, \
         imported with no cache file, is then imported by hand under its altroot and \
         with nothing mounted (zpool import -N -R {alt} {pool}); never import it without \
         the altroot or mount it at its stored mount points, which on the node that \
         holds the original are the original's, and a mount by hand is not checked \
         for where its links lead"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lead's ruling on #230 at 1960f5b (P1): after a reboot the
    /// pool is imported under its altroot with nothing mounted, never
    /// at its stored mount points.
    #[test]
    fn the_message_after_a_restore_says_how_to_import_it() {
        let m = restored_message("t1", "back", "77", &"/w/vol", &"/w/run", &"/r/d/alt");
        assert!(m.contains("(zpool import -N -R /r/d/alt back)"), "{m}");
        assert!(
            m.contains(
                "never import it without the altroot or mount it at its stored mount points"
            ),
            "{m}"
        );
        assert!(
            m.contains("skyzfsd serve --dir /w/vol --run-dir /w/run"),
            "{m}"
        );
        assert!(
            m.starts_with("skyzfs-agent: restored snap/t1 into the pool back."),
            "{m}"
        );
    }

    #[test]
    fn the_tools_ids_are_its_own() {
        assert_eq!(tool_ids("64000:64001"), Ok((64000, 64001)));
        assert_eq!(tool_ids("65533:65533"), Ok(TOOL_IDS));
        assert_eq!(tool_ids("4294967294:1"), Ok((4294967294, 1)));
        for bad in [
            "",
            "64000",
            "64000:",
            ":64000",
            "0:64000",
            "64000:0",
            "65534:64000",
            "64000:65534",
            "65535:1",
            "1:65535",
            "4294967295:1",
            "4294967296:1",
            "+1:1",
            "1:-1",
            " 1:1",
            "1:1:1",
            "0x10:1",
        ] {
            let e = tool_ids(bad).err();
            assert!(e.is_some_and(|e| e.contains("--reguid-ids")), "{bad:?}");
        }
    }

    #[test]
    fn names_are_taken_as_the_daemon_and_zfs_take_them() {
        assert!(snapshot_name("skz-20261204T1100Z").is_ok());
        assert!(snapshot_name("").is_err());
        assert!(snapshot_name("a/b").is_err());
        assert!(snapshot_name(&"x".repeat(129)).is_err());
        assert!(pool_name("restored-1").is_ok());
        for bad in ["", "1tank", "tank/a", "tank@t", "mirror1", "log", "a b"] {
            assert!(pool_name(bad).is_err(), "{bad:?}");
        }
    }

    fn restore_in(work: &Path, log: Option<String>) -> Restore {
        Restore {
            setup: Setup {
                skyzfsd: "skyzfsd".into(),
                launcher: "/l".into(),
                tool: "/t".into(),
                tool_ids: TOOL_IDS,
                endpoint: "http://e".into(),
                bucket: "b".into(),
                source: "pg".into(),
                clone: "c".into(),
                run_dir: "/run/skyzfsd".into(),
                work: work.to_path_buf(),
            },
            options: Options {
                snapshot: "t".into(),
                pool: "new".into(),
                altroot: "/alt".into(),
                log,
                controls: Default::default(),
            },
            pause: None,
        }
    }

    /// `execute` with `host`: its code, its standard error, and the
    /// commands it ran.
    fn execute_on(
        restore: bool,
        r: &Restore,
        host: crate::host::fake::Fake,
    ) -> (i32, String, Vec<String>) {
        let ran = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut err = Vec::new();
        let code = execute(
            restore,
            r,
            Recorder(host, ran.clone()),
            Box::new(|_| {}),
            &mut err,
        );
        let ran = ran.borrow().clone();
        (code, String::from_utf8_lossy(&err).into_owned(), ran)
    }

    /// The fake host, with the commands it ran kept outside it.
    struct Recorder(
        crate::host::fake::Fake,
        std::rc::Rc<std::cell::RefCell<Vec<String>>>,
    );

    impl Host for Recorder {
        fn run(
            &mut self,
            program: &str,
            args: &[&str],
            stdin: &[u8],
            limit: Duration,
        ) -> io::Result<crate::host::Output> {
            let mut words = vec![program];
            words.extend(args);
            self.1.borrow_mut().push(words.join(" "));
            self.0.run(program, args, stdin, limit)
        }

        fn run_step_until(
            &mut self,
            program: &str,
            _args: &[&str],
            _stdin: &[u8],
            _limit: Duration,
            _stop: &mut dyn FnMut(&mut Self) -> bool,
        ) -> io::Result<Option<crate::host::Output>> {
            Err(io::Error::other(format!(
                "{program}: not a step of these tests"
            )))
        }

        fn read(&mut self, path: &Path) -> io::Result<Vec<u8>> {
            self.0.read(path)
        }

        fn stat(&mut self, path: &Path) -> io::Result<crate::host::Node> {
            self.0.stat(path)
        }
    }

    #[test]
    fn what_execute_refuses_it_refuses_before_any_command() {
        let d = tempfile::tempdir().expect("dir");
        // A work directory that is not empty: refused, nothing run.
        let work = d.path().join("work");
        fs::create_dir(&work).expect("dir");
        fs::write(work.join("serve.pid"), "1\n").expect("write");
        for restore in [true, false] {
            let (code, err, ran) =
                execute_on(restore, &restore_in(&work, None), Default::default());
            assert_eq!(code, exit::PREMISE, "{err}");
            assert!(
                err.contains("refused") && err.contains("serve.pid"),
                "{err}"
            );
            assert!(ran.is_empty(), "{ran:?}");
        }
        // A log that is not allocated whole: refused, nothing run.
        let work = d.path().join("fresh");
        let sparse = d.path().join("sparse");
        fs::File::create(&sparse)
            .and_then(|f| f.set_len(64 << 20))
            .expect("sparse");
        let r = restore_in(&work, Some(sparse.display().to_string()));
        let (code, err, ran) = execute_on(true, &r, Default::default());
        assert_eq!(code, exit::PREMISE, "{err}");
        assert!(err.contains("fallocate"), "{err}");
        assert!(ran.is_empty(), "{ran:?}");
        assert!(
            !work.exists(),
            "the work directory is made after the refusals"
        );
        // A pool of the name imported: refused after the one read.
        let list = "zpool list -H -o name";
        let mut host = crate::host::fake::Fake::default();
        host.ok(list, "tank\nnew\n");
        let (code, err, ran) = execute_on(true, &restore_in(&work, None), host);
        assert_eq!(code, exit::PREMISE, "{err}");
        assert!(err.contains("a pool named new is imported"), "{err}");
        assert_eq!(ran, [list]);
        assert!(!work.exists());
        // A failed read is an error, not a refusal.
        let mut host = crate::host::fake::Fake::default();
        host.fails(list, 1, "no ZFS here");
        let (code, err, _) = execute_on(false, &restore_in(&work, None), host);
        assert_eq!(code, exit::ERROR, "{err}");
        assert!(err.contains("no ZFS here"), "{err}");
    }

    #[test]
    fn a_log_device_must_be_allocated_storage() {
        let d = tempfile::tempdir().expect("dir");
        let missing = d.path().join("none");
        assert!(log_refusal(&missing).expect("refused").contains("none"));
        assert!(log_refusal(d.path())
            .expect("refused")
            .contains("neither a block device"));
        let sparse = d.path().join("sparse");
        fs::File::create(&sparse)
            .and_then(|f| f.set_len(64 << 20))
            .expect("sparse");
        let why = log_refusal(&sparse).expect("refused");
        assert!(why.contains("fallocate -l SIZE"), "{why}");
        let empty = d.path().join("empty");
        fs::write(&empty, b"").expect("empty");
        assert!(log_refusal(&empty).is_some());
        let whole = d.path().join("whole");
        fs::write(&whole, vec![1u8; 1 << 20]).expect("whole");
        let _ = fs::File::open(&whole).and_then(|f| f.sync_all());
        assert_eq!(log_refusal(&whole), None);
    }
}
