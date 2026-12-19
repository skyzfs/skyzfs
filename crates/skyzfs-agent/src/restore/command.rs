//! `skyzfs-agent restore` and `skyzfs-agent browse`: the premises
//! checked before anything is made, the run ([`super::run`] on
//! [`super::system::System`]), and what is said at its end.
//!
//! # Before anything is made
//!
//! In this order, each a refusal (exit 5) that makes nothing:
//!
//! 1. The work directory is missing, or empty, or holds only the
//!    record's lock, or holds a record ([`work_refusal`]): files
//!    without a record are those of an M3.5 restore, or of one whose
//!    record is gone, and a person decides ([`super::system::cleanup`]).
//! 2. For a restore, the log device (`--log`) is a block device, or a
//!    regular file all of whose bytes are allocated ([`log_refusal`]):
//!    the design makes the log allocated storage, and the agent makes
//!    no file of its own (the lead's ruling on point 2).
//! 3. The lock `WORK/restore.lock` is free: another restore, browse or
//!    undo of the same `WORK` is refused, and not undone under it.
//! 4. A record in `WORK` goes to the record ([`undo::before`]): one of a
//!    run cut off before its mount step is undone (`undo found ...`, an
//!    error of exit 1 when its undo fails); one of a run that reached
//!    its mount step, or one that does not read, is refused. After the
//!    undo, `WORK` must hold nothing but the lock (1. again).
//! 5. No pool of the name `--pool` is imported on this node.
//!
//! # At the end
//!
//! A restore that is done says on standard error where the pool's
//! device comes from: `skyzfsd serve`, started by the restore and left
//! running. After a reboot the device is gone until that serve is
//! started again for the work directory's volume (who starts it is not
//! M3.5: the lead's ruling on point 1). A browse that is done says how
//! to end it. A restore or browse that is not done says whether it made
//! nothing, or what it made is undone ([`undo::after`]), or what it
//! made is left (its undo failed, or the test hook `--keep-on-failure`)
//! and how to clean it up by hand ([`undo::cleanup_of`]).
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt};
use std::path::Path;

use super::run::{self, Error, Options};
use super::system::{work_refusal, Die, Limits, Pause, Setup, System};
use super::undo::{self, After, Record};
use crate::host::Host;
use crate::keys::Keys;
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
    /// The test hook `--kill-at POINT` ([`kill_points`]).
    pub kill_at: Option<String>,
    /// The test hook `--keep-on-failure`: a run that ends with an error
    /// is not undone ([`undo::after`]).
    pub keep_on_failure: bool,
    /// The test hook `--undo-done`: a record of a run that reached its
    /// mount step, found at the start, is undone and not refused
    /// ([`undo::before`]).
    pub undo_done: bool,
    /// The passphrase's source, `--slot` and the KDF lock's options,
    /// handed to each `skyzfsd` that opens the clone or its source
    /// ([`crate::keys`], M4.5f9), or `--plain`.
    pub keys: Keys,
}

/// The points of the test hook `--kill-at`: each record written
/// ([`run::POINTS`]), each step ended (`step:NAME`, [`run::STEPS`]) and
/// each step of the undo ([`undo::POINTS`]).
pub fn kill_points() -> Vec<String> {
    run::POINTS
        .iter()
        .map(|p| p.to_string())
        .chain(run::STEPS.iter().map(|s| format!("step:{s}")))
        .chain(undo::POINTS.iter().map(|p| p.to_string()))
        .collect()
}

/// `--hydrate=MIB`: a whole number of MiB a second, 1 to 4096, as
/// `skyzfsd serve --hydrate=MIB` takes it (M3.7).
pub fn hydrate_mib(mib: &str) -> Result<u64, String> {
    match mib.parse::<u64>() {
        Ok(n) if (1..=4096).contains(&n) && !mib.starts_with('+') => Ok(n),
        _ => Err(format!(
            "--hydrate: {mib:?} is not a whole number of MiB a second from 1 to 4096"
        )),
    }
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

/// Run `restore` (`restore` true) or `browse` with `r` on `host`; the
/// output lines to `out`, the rest to `err`. The exit code: 0 done, 1
/// an error, 2 a passphrase source refused (before anything else), 5
/// refused, 13 barred during a hold, 19 the passphrase does not open the
/// clone or its source, 20 refs refused by a `refs.mark` ([`exit_of`]).
/// `die` is the test hook `--kill-at`'s kill.
pub fn execute<H: Host>(
    restore: bool,
    r: &Restore,
    host: H,
    out: Box<dyn FnMut(&str)>,
    err: &mut dyn Write,
    die: Option<Die>,
) -> i32 {
    let work = &r.setup.work;
    let o = &r.options;
    let refused = |err: &mut dyn Write, why: String| {
        let _ = writeln!(err, "skyzfs-agent: refused: {why}");
        exit::PREMISE
    };
    let failed = |err: &mut dyn Write, why: String| {
        let _ = writeln!(err, "skyzfs-agent: error: {why}");
        exit::ERROR
    };
    let ended = |err: &mut dyn Write, e: Error| match e {
        Error::Refused(why) => refused(err, why),
        Error::Failed(why) => failed(err, why),
        e @ (Error::Barred(_) | Error::DoesNotOpen(_) | Error::RefsRefused(_)) => {
            let _ = writeln!(err, "skyzfs-agent: {e}");
            exit_of(&e)
        }
    };
    // A source on standard input or in the environment is read once,
    // before anything is looked at or made (the daemon plan's §1.1).
    let keyed = match r.keys.read() {
        Ok(keyed) => keyed,
        Err(e) => {
            let _ = writeln!(err, "skyzfs-agent: {e}\nskyzfs-agent: nothing was made");
            return exit::USAGE;
        }
    };
    let fresh = match fs::symlink_metadata(work) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => true,
        Ok(m) if m.is_dir() => false,
        Ok(_) => return refused(err, format!("{} is not a directory", work.display())),
        Err(e) => return failed(err, format!("{}: {e}", work.display())),
    };
    // A work directory with a record goes to the record ([`undo::before`]);
    // any other that is not empty is refused, and nothing is made in it.
    if !fresh {
        match work_refusal(work, true) {
            Ok(None) => {}
            Ok(Some(why)) => return refused(err, why),
            Err(e) => return failed(err, format!("{}: {e}", work.display())),
        }
    }
    if let Some(log) = &o.log {
        if let Some(why) = log_refusal(Path::new(log)) {
            return refused(err, why);
        }
    }
    let mut system = System::new(
        host,
        r.setup.clone(),
        Limits::default(),
        r.pause.clone(),
        out,
    )
    .with_record(template(restore, r))
    .with_keys(keyed);
    if let (Some(point), Some(die)) = (&r.kill_at, die) {
        system = system.with_kill(point.clone(), die);
    }
    if fresh {
        if let Err(e) = no_pool_named(&mut system, &o.pool) {
            return ended(err, e);
        }
        if let Err(e) = fs::DirBuilder::new().mode(0o700).create(work) {
            if e.kind() != io::ErrorKind::AlreadyExists {
                return failed(err, format!("{}: {e}", work.display()));
            }
        }
    }
    // Held to the end of the run and of its undo.
    let _lock = match crate::fs::Fs::lock(&crate::fs::Disk, &work.join(undo::LOCK)) {
        Ok(lock) => lock,
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
            return refused(
                err,
                format!(
                    "another restore, browse or undo holds {}/{}",
                    work.display(),
                    undo::LOCK
                ),
            )
        }
        Err(e) => return failed(err, format!("{}/{}: {e}", work.display(), undo::LOCK)),
    };
    if !fresh {
        if let Err(e) = undo::before(&mut system, &r.setup.skyzfsd, work, r.undo_done) {
            return ended(err, e);
        }
        match work_refusal(work, false) {
            Ok(None) => {}
            Ok(Some(why)) => return refused(err, why),
            Err(e) => return failed(err, format!("{}: {e}", work.display())),
        }
        if let Err(e) = no_pool_named(&mut system, &o.pool) {
            return ended(err, e);
        }
    }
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
    let e = match result {
        Ok(()) if restore => {
            let _ = writeln!(
                err,
                "{}",
                restored_message(&o.snapshot, &o.pool, &pid, &vol, &run_dir, &alt)
            );
            keyed_note(err, &r.keys);
            return exit::PUBLISHED;
        }
        Ok(()) => {
            // The record as kept, with the pool's GUID.
            let record = match undo::Undo::load_record(&mut system) {
                Ok(undo::Found::Present(record)) => record,
                _ => template(false, r),
            };
            let _ = writeln!(
                err,
                "{}",
                browsed_message(&record, &pid, &alt, &r.setup.skyzfsd, work)
            );
            keyed_note(err, &r.keys);
            return exit::PUBLISHED;
        }
        Err(e) => e,
    };
    let code = exit_of(&e);
    let _ = writeln!(err, "skyzfs-agent: {e}");
    match undo::after(&mut system, r.keep_on_failure, &r.setup.skyzfsd, work) {
        After::Nothing => {
            let _ = writeln!(err, "skyzfs-agent: nothing was made");
            code
        }
        After::Undone => {
            let _ = writeln!(
                err,
                "skyzfs-agent: what the {} made is undone: the pool exported, the clone's \
                 server stopped, {} emptied and the clone deleted in object storage",
                undo::kind_word(if restore {
                    undo::Kind::Restore
                } else {
                    undo::Kind::Browse
                }),
                work.display()
            );
            code
        }
        After::Left(why) => {
            let _ = writeln!(err, "skyzfs-agent: what it made is left: {why}");
            keyed_note(err, &r.keys);
            exit::ERROR
        }
    }
}

/// The exit code of a restore or browse that ended with `e`: 5 refused,
/// 1 an error, 13 barred during a hold (M3.8, step 6: restore's `zpool
/// add` of its log device while the clone's daemon holds a write), as
/// `skyzfs-agent zpool`'s bar ends; `skyzfsd`'s 19 and 20, of a child
/// that opens the clone or its source, passed through with their
/// meanings (M4.5f9): 19 the passphrase does not open it
/// ([`exit::DOES_NOT_OPEN`]), 20 refs refused by a `refs.mark`
/// ([`exit::REFS_REFUSED`]).
pub fn exit_of(e: &Error) -> i32 {
    match e {
        Error::Refused(_) => exit::PREMISE,
        Error::Failed(_) => exit::ERROR,
        Error::Barred(_) => exit::BARRED,
        Error::DoesNotOpen(_) => exit::DOES_NOT_OPEN,
        Error::RefsRefused(_) => exit::REFS_REFUSED,
    }
}

/// Where a source was given, the line that says the `skyzfsd` commands
/// named for a person (a serve after a reboot, a delete by hand) take it
/// too, in the words a child is given ([`Keys::child_words`]).
fn keyed_note(err: &mut dyn Write, keys: &Keys) {
    if keys.source.is_some() {
        let _ = writeln!(
            err,
            "skyzfs-agent: the clone is encrypted: each skyzfsd command named above takes {} \
             as well (with --passphrase-stdin, the passphrase on its standard input)",
            keys.child_words().join(" ")
        );
    }
}

/// Refused where a pool of the name `pool` is imported on this node.
fn no_pool_named<U: undo::Undo>(u: &mut U, pool: &str) -> Result<(), Error> {
    if u.pools()?.iter().any(|(name, _)| name == pool) {
        return Err(Error::Refused(format!(
            "a pool named {pool} is imported on this node: give another --pool"
        )));
    }
    Ok(())
}

/// The record a restore or browse with `r` keeps ([`undo`]), with its
/// state and GUID to be given ([`run::Ops::keep`]).
pub fn template(restore: bool, r: &Restore) -> Record {
    let (s, o) = (&r.setup, &r.options);
    Record {
        kind: if restore {
            undo::Kind::Restore
        } else {
            undo::Kind::Browse
        },
        state: undo::State::Begun,
        snapshot: o.snapshot.clone(),
        clone: s.clone.clone(),
        source: s.source.clone(),
        endpoint: s.endpoint.clone(),
        bucket: s.bucket.clone(),
        pool: o.pool.clone(),
        guid: 1,
        log: if restore { o.log.clone() } else { None },
    }
}

/// What the agent says after a browse: how to end it, which is the
/// undo's steps by hand ([`undo::cleanup_of`]).
pub fn browsed_message(
    record: &Record,
    pid: &str,
    alt: &dyn std::fmt::Display,
    skyzfsd: &str,
    work: &Path,
) -> String {
    format!(
        "skyzfs-agent: snap/{} is shown read-only under {alt} from the pool {}, served by \
         skyzfsd (pid {pid}) from {}. To end it: {}",
        record.snapshot,
        record.pool,
        work.join("vol").display(),
        undo::cleanup_of(record, skyzfsd, work).trim_start_matches("To clean up by hand: ")
    )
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
    use std::time::Duration;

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

    /// A restore barred during a hold ends with 13, as a person's barred
    /// command does, and not with an error's 1 (review of #258); a
    /// refusal with 5, an error with 1. Mutant: the bar's code 1.
    #[test]
    fn a_barred_restore_ends_with_thirteen() {
        assert_eq!(exit_of(&Error::Barred("held".into())), 13);
        assert_eq!(exit::BARRED, 13);
        assert_eq!(exit_of(&Error::Refused("no".into())), exit::PREMISE);
        assert_eq!(exit_of(&Error::Failed("no".into())), exit::ERROR);
        assert_ne!(exit::ERROR, 13);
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
                hydrate: None,
            },
            options: Options {
                snapshot: "t".into(),
                pool: "new".into(),
                altroot: "/alt".into(),
                log,
                controls: Default::default(),
            },
            pause: None,
            kill_at: None,
            keep_on_failure: false,
            undo_done: false,
            keys: Default::default(),
        }
    }

    /// `execute` with `host`: its code, its standard error, and the
    /// commands it ran.
    fn execute_on(
        restore: bool,
        r: &Restore,
        host: crate::host::fake::Fake,
    ) -> (i32, String, Vec<String>) {
        let (code, err, ran, _) = execute_out(restore, r, host);
        (code, err, ran)
    }

    /// [`execute_on`], with the lines of its output too.
    fn execute_out(
        restore: bool,
        r: &Restore,
        host: crate::host::fake::Fake,
    ) -> (i32, String, Vec<String>, Vec<String>) {
        let ran = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let lines = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut err = Vec::new();
        let kept = lines.clone();
        let code = execute(
            restore,
            r,
            Recorder(host, ran.clone()),
            Box::new(move |l: &str| kept.borrow_mut().push(l.to_string())),
            &mut err,
            None,
        );
        let ran = ran.borrow().clone();
        let lines = lines.borrow().clone();
        (code, String::from_utf8_lossy(&err).into_owned(), ran, lines)
    }

    /// M3.5b: a work directory with a record goes to the record. One of
    /// a run cut off before its mount step is undone (here: no pool of
    /// its GUID, no serve, its files removed, the clone deleted where the
    /// record says cloned, and not touched where it says begun) and the
    /// run starts anew; one that reached it, or that does not read, is
    /// refused with nothing run or removed; a work directory another
    /// agent holds is refused.
    #[test]
    fn a_work_directory_with_a_record_goes_to_the_record() {
        use crate::fs::Disk;
        let d = tempfile::tempdir().expect("dir");
        let work = d.path().join("work");
        let r = restore_in(&work, None);
        let fill = |state: undo::State| {
            fs::create_dir_all(work.join("vol")).expect("vol");
            fs::write(work.join("serve.pid"), "999999999\n").expect("pid");
            let rec = Record {
                state,
                guid: 4242,
                ..template(true, &r)
            };
            undo::save(&Disk, &work, &rec).expect("save");
        };
        let list = "zpool list -H -p -o name,guid";
        let delete = "skyzfsd delete --clone --endpoint http://e --bucket b --volume c --from pg";

        fill(undo::State::Cloned);
        let mut host = crate::host::fake::Fake::default();
        host.ok(list, "tank\t17\n");
        host.ok(delete, "deleted the clone c, of pg: ...\n");
        let (_, err, ran, out) = execute_out(false, &r, host);
        assert_eq!(ran[..2], [list.to_string(), delete.to_string()], "{err}");
        assert_eq!(
            out[..5],
            [
                "undo found restore cloned",
                "undo serve 0",
                "undo work 2 serve.pid vol",
                "undo clone deleted",
                "undo record",
            ],
            "{err}"
        );
        assert!(!work.join(undo::RECORD).exists() && !work.join("vol").exists());
        assert!(work.join(undo::LOCK).exists());

        // A pool of the run's name with another GUID is not the record's:
        // the undo leaves it, and the run is then refused for its name.
        // The record says begun: it does not say the run made the clone,
        // so the clone's name is not deleted (review of #234; another
        // restore's clone may hold it).
        fill(undo::State::Begun);
        let mut host = crate::host::fake::Fake::default();
        host.ok(list, "new\t17\n");
        host.ok(delete, "deleted the clone c, of pg: ...\n");
        let (code, err, ran, out) = execute_out(false, &r, host);
        assert_eq!(code, exit::PREMISE, "{err}");
        assert!(
            err.contains("a pool named new is imported on this node"),
            "{err}"
        );
        assert_eq!(ran, [list.to_string(), list.to_string()], "{err}");
        assert_eq!(
            out,
            [
                "undo found restore begun",
                "undo serve 0",
                "undo work 2 serve.pid vol",
                "undo record",
            ],
            "{err}"
        );
        assert!(!work.join(undo::RECORD).exists() && !work.join("vol").exists());

        for (state, corrupt) in [(undo::State::Done, false), (undo::State::Begun, true)] {
            fill(state);
            if corrupt {
                fs::write(work.join(undo::RECORD), b"SZRU").expect("corrupt");
            }
            let (code, err, ran, out) = execute_out(true, &r, Default::default());
            assert_eq!(code, exit::PREMISE, "{err}");
            let said = if corrupt {
                "does not read"
            } else {
                "reached its mount step"
            };
            assert!(err.contains(said), "{err}");
            assert!(ran.is_empty() && out.is_empty(), "{ran:?} {out:?}");
            assert!(work.join("vol").exists() && work.join(undo::RECORD).exists());
        }

        // Held by another: refused before the record is read.
        let lock = crate::fs::Fs::lock(&Disk, &work.join(undo::LOCK)).expect("lock");
        let (code, err, ran) = execute_on(true, &r, Default::default());
        assert_eq!(code, exit::PREMISE, "{err}");
        assert!(
            err.contains("another restore, browse or undo holds"),
            "{err}"
        );
        assert!(ran.is_empty());
        drop(lock);
    }

    /// M3.5b (Q2): a run that ends with an error is undone through the
    /// command, with the record's words. Here `skyzfsd clone` ends 0 and
    /// what it printed does not read, after the record says cloned: the
    /// undo deletes the run's clone and removes the record, keeping the
    /// lock. With `--keep-on-failure` the same run leaves its record and
    /// runs nothing more, and its words say to delete the clone. Where
    /// `skyzfsd clone` fails instead (review of #234: as it does for a
    /// name whose clone another restore made and served), the record
    /// says begun and nothing deletes the clone, nor do the words say to.
    #[test]
    fn a_failed_run_is_undone_by_the_command() {
        for (keep, made) in [(false, true), (true, true), (false, false), (true, false)] {
            let d = tempfile::tempdir().expect("dir");
            let work = d.path().join("work");
            let mut r = restore_in(&work, None);
            r.keep_on_failure = keep;
            let private = d.path().join("private");
            fs::DirBuilder::new()
                .mode(0o700)
                .create(&private)
                .expect("private");
            r.options.altroot = private.join("alt");
            let list = "zpool list -H -p -o name,guid";
            let clone = format!(
                "skyzfsd clone --dir {w}/vol --endpoint http://e --bucket b --volume c \
                 --from pg --snapshot t --manifest-out {w}/manifest --run-dir /run/skyzfsd",
                w = work.display()
            );
            let delete =
                "skyzfsd delete --clone --endpoint http://e --bucket b --volume c --from pg";
            let mut host = crate::host::fake::Fake::default();
            host.ok(list, "tank\t17\n");
            host.ok(delete, "deleted the clone c, of pg: ...\n");
            if made {
                host.ok(&clone, "cloned c\n");
            } else {
                host.fails(
                    &clone,
                    1,
                    "skyzfsd: the volume c was served: not a clone to take",
                );
            }
            let (code, err, ran, out) = execute_out(false, &r, host);
            assert_eq!(code, exit::ERROR, "{err}");
            assert!(out[1].starts_with("fact record begun "), "{out:?}");
            let records = if made {
                assert!(out[2].starts_with("fact record cloned "), "{out:?}");
                3
            } else {
                assert!(err.contains("the volume c was served"), "{err}");
                2
            };
            let told = err.contains("delete --clone");
            if keep {
                assert_eq!(ran, [list.to_string(), clone], "{err}");
                assert_eq!(out[records..], ["undo kept"], "{err}");
                assert!(work.join(undo::RECORD).exists());
                assert_eq!(told, made, "{err}");
                continue;
            }
            let mut want = vec![list.to_string(), clone, list.to_string()];
            let mut lines = vec!["undo serve 0", "undo work 0"];
            if made {
                want.push(delete.to_string());
                lines.push("undo clone deleted");
            }
            lines.push("undo record");
            assert_eq!(ran, want, "{err}");
            assert_eq!(out[records..], lines, "{err}");
            assert!(!told, "{err}");
            assert!(err.contains("what the browse made is undone"), "{err}");
            assert!(!work.join(undo::RECORD).exists());
            assert!(work.join(undo::LOCK).exists());
        }
    }

    /// D-T10's exit mapping (the daemon plan's §1.2; M4.5f7's carried
    /// item): a restore or a browse whose `skyzfsd clone` ends with 19
    /// (the passphrase does not open the source) ends with 19, and one
    /// whose clone ends with 20 (refs refused by `refs.mark`) with 20, not
    /// 1; the child's words are said, and the undo runs as after any
    /// error.
    #[test]
    fn a_child_that_does_not_open_ends_the_run_with_its_status() {
        let said = "skyzfsd: the passphrase does not open this volume, or its header is damaged";
        for restore in [true, false] {
            for (status, code) in [(19, exit::DOES_NOT_OPEN), (20, exit::REFS_REFUSED)] {
                let d = tempfile::tempdir().expect("dir");
                let work = d.path().join("work");
                // A restore's log: a regular file, every byte allocated.
                let log = d.path().join("log");
                fs::write(&log, vec![1u8; 1 << 16]).expect("log");
                let mut r = restore_in(&work, restore.then(|| log.display().to_string()));
                let private = d.path().join("private");
                fs::DirBuilder::new()
                    .mode(0o700)
                    .create(&private)
                    .expect("private");
                r.options.altroot = private.join("alt");
                r.keys = Keys {
                    source: Some(crate::keys::KeySource::File("/k/pass".into())),
                    ..Keys::default()
                };
                let list = "zpool list -H -p -o name,guid";
                let clone = format!(
                    "skyzfsd clone --dir {w}/vol --endpoint http://e --bucket b --volume c \
                     --from pg --snapshot t --manifest-out {w}/manifest --run-dir /run/skyzfsd \
                     --passphrase-file /k/pass",
                    w = work.display()
                );
                let mut host = crate::host::fake::Fake::default();
                host.ok(list, "tank\t17\n");
                host.fails(&clone, status, said);
                let (got, err, ran, out) = execute_out(restore, &r, host);
                assert_eq!(got, code, "{restore} {status}: {err}");
                assert!(err.contains(said), "{err}");
                assert_eq!(ran, [list.to_string(), clone, list.to_string()], "{err}");
                assert_eq!(
                    out.last().map(String::as_str),
                    Some("undo record"),
                    "{out:?}"
                );
                assert!(err.contains("made is undone"), "{err}");
                assert!(!work.join(undo::RECORD).exists());
            }
        }
    }

    /// The undo of a run cut off with its clone made runs `skyzfsd delete
    /// --clone` in the next run's process, with that run's key (the
    /// daemon plan's §1.9: the record names no secret); and a source that
    /// the daemon's reader refuses is exit 2 before anything is looked at.
    #[test]
    fn the_undo_deletes_with_the_key_of_the_run_and_a_source_refused_makes_nothing() {
        use crate::fs::Disk;
        let d = tempfile::tempdir().expect("dir");
        let work = d.path().join("work");
        let mut r = restore_in(&work, None);
        r.keys = Keys {
            source: Some(crate::keys::KeySource::Recovery("/k/recovery".into())),
            slot: Some(1),
            ..Keys::default()
        };
        fs::create_dir_all(work.join("vol")).expect("vol");
        let rec = Record {
            state: undo::State::Cloned,
            guid: 4242,
            ..template(true, &r)
        };
        undo::save(&Disk, &work, &rec).expect("save");
        let list = "zpool list -H -p -o name,guid";
        let delete = "skyzfsd delete --clone --endpoint http://e --bucket b --volume c --from pg \
                      --recovery-key-file /k/recovery --slot 1";
        let mut host = crate::host::fake::Fake::default();
        host.ok(list, "tank\t17\n");
        host.ok(delete, "deleted the clone c, of pg: ...\n");
        let (_, err, ran, out) = execute_out(false, &r, host);
        assert_eq!(ran[..2], [list.to_string(), delete.to_string()], "{err}");
        assert!(out.iter().any(|l| l == "undo clone deleted"), "{out:?}");

        let name = "SKYZFS_AGENT_RESTORE_UNSET";
        std::env::remove_var(name);
        let d = tempfile::tempdir().expect("dir");
        let work = d.path().join("work");
        let mut r = restore_in(&work, None);
        r.keys = Keys {
            source: Some(crate::keys::KeySource::Env(name.into())),
            ..Keys::default()
        };
        let (code, err, ran) = execute_on(true, &r, Default::default());
        assert_eq!(code, exit::USAGE, "{err}");
        assert!(err.contains("is not set"), "{err}");
        assert!(err.contains("nothing was made"), "{err}");
        assert!(ran.is_empty() && !work.exists(), "{ran:?}");
    }

    /// The review of #363: the undo of an earlier run's record runs
    /// `delete --clone` with this run's key; where that key does not open
    /// the earlier run's clone (`skyzfsd`'s 19), the run ends with 19 and
    /// says that the earlier run's clone, and its record, are kept.
    #[test]
    fn an_earlier_clone_this_key_does_not_open_is_said_to_be_kept() {
        use crate::fs::Disk;
        let d = tempfile::tempdir().expect("dir");
        let work = d.path().join("work");
        let mut r = restore_in(&work, None);
        r.keys = Keys {
            source: Some(crate::keys::KeySource::File("/k/other".into())),
            ..Keys::default()
        };
        fs::create_dir_all(work.join("vol")).expect("vol");
        let rec = Record {
            state: undo::State::Cloned,
            guid: 4242,
            ..template(true, &r)
        };
        undo::save(&Disk, &work, &rec).expect("save");
        let list = "zpool list -H -p -o name,guid";
        let delete = "skyzfsd delete --clone --endpoint http://e --bucket b --volume c --from pg \
                      --passphrase-file /k/other";
        let mut host = crate::host::fake::Fake::default();
        host.ok(list, "tank\t17\n");
        host.fails(
            delete,
            19,
            "skyzfsd: the passphrase does not open this volume, or its header is damaged",
        );
        let (code, err, ran, _) = execute_out(false, &r, host);
        assert_eq!(code, exit::DOES_NOT_OPEN, "{err}");
        assert_eq!(ran, [list.to_string(), delete.to_string()], "{err}");
        assert!(
            err.contains("The clone c of the earlier restore is kept, and so is its record"),
            "{err}"
        );
        assert!(work.join(undo::RECORD).exists());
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
        let list = "zpool list -H -p -o name,guid";
        let mut host = crate::host::fake::Fake::default();
        host.ok(list, "tank\t17\nnew\t4242\n");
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
