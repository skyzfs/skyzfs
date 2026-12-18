//! D-T3 `one_kdf_at_a_time_on_a_node`, the crate's half (the plan's
//! §1.2, the note's Q5 and test 16's lock): two openers of one lock file
//! take it in turn; the directory is made 0700 and the file 0600; a link
//! (the directory or the file), a group or other bit, another owner are
//! refused (exit 2); a waiter names the holder and is refused at its
//! limit; no directory to be made runs unlocked with the warning. `serve`'s
//! `kdf_unlocked` is f2's.

use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use super::source::set_mode;
use super::{ensure, holder, lock_in, run_all, tempdir, Said};
use crate::lock::acquire_as;
use crate::{acquire, exit, Holder, Lock, LockConfig, LockError, LOCK_FILE};

fn me() -> u32 {
    crate::source::effective_user()
}

fn mode_of(path: &Path) -> Result<u32, String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        std::fs::symlink_metadata(path)
            .map(|m| m.mode() & 0o7777)
            .map_err(|e| format!("{}: {e}", path.display()))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(0)
    }
}

/// A lock directory that is missing is made 0700, its file 0600, and the
/// holder's record written into the file while it is held.
pub(super) fn check_the_lock_is_made_for_its_owner_alone() -> Result<(), String> {
    let base = tempdir()?;
    let dir = base.path().join("skyzfs");
    let cfg = lock_in(&dir, 1000);
    let said = Said::default();
    let lock = acquire(&cfg, &holder(), &mut said.say()).map_err(|e| e.to_string())?;
    ensure(matches!(lock, Lock::Held(_)), || {
        format!("not held: {lock:?}")
    })?;
    let file_mode = mode_of(&cfg.file())?;
    ensure(file_mode & 0o077 == 0, || {
        format!("the lock file was made with mode {file_mode:o}")
    })?;
    let dir_mode = mode_of(&dir)?;
    ensure(dir_mode & 0o077 == 0, || {
        format!("the lock directory was made with mode {dir_mode:o}")
    })?;
    let record = std::fs::read_to_string(cfg.file()).map_err(|e| e.to_string())?;
    let want = format!("pid {} command test volume pg-data\n", std::process::id());
    ensure(record == want, || {
        format!("the record {record:?}, not {want:?}")
    })?;
    drop(lock);
    ensure(said.0.borrow().is_empty(), || {
        format!("said {:?}", said.0.borrow())
    })?;
    Ok(())
}

/// What the lock refuses, each with exit 2 and saying which: the lock
/// file a link (to a file of the user's own, mode 0600), the directory a
/// link, not a directory, the directory or the file with a group or other
/// bit, the directory of another owner, the file of another owner (where
/// this test can make one: as root).
#[cfg(unix)]
pub(super) fn check_what_the_lock_refuses() -> Result<(), String> {
    let base = tempdir()?;
    let mk = |name: &str, mode: u32| -> Result<std::path::PathBuf, String> {
        let d = base.path().join(name);
        std::fs::create_dir(&d).map_err(|e| format!("{name}: {e}"))?;
        set_mode(&d, mode)?;
        Ok(d)
    };
    let target = base.path().join("target");
    std::fs::write(&target, b"").map_err(|e| e.to_string())?;
    set_mode(&target, 0o600)?;
    let file_link = mk("file-link", 0o700)?;
    std::os::unix::fs::symlink(&target, file_link.join(LOCK_FILE)).map_err(|e| e.to_string())?;
    let real = mk("real", 0o700)?;
    let dir_link = base.path().join("dir-link");
    std::os::unix::fs::symlink(&real, &dir_link).map_err(|e| e.to_string())?;
    let not_dir = base.path().join("not-dir");
    std::fs::write(&not_dir, b"").map_err(|e| e.to_string())?;
    let dir_group = mk("dir-group", 0o750)?;
    let dir_other = mk("dir-other", 0o701)?;
    let file_group = mk("file-group", 0o700)?;
    std::fs::write(file_group.join(LOCK_FILE), b"").map_err(|e| e.to_string())?;
    set_mode(&file_group.join(LOCK_FILE), 0o640)?;
    let cases: Vec<(&Path, u32, &str)> = vec![
        (&file_link, me(), "the KDF lock file is a link"),
        (&dir_link, me(), "the KDF lock's directory is a link"),
        (
            &not_dir,
            me(),
            "the KDF lock's directory is not a directory",
        ),
        (&dir_group, me(), "directory has mode 750"),
        (&dir_other, me(), "directory has mode 701"),
        (&file_group, me(), "lock file has mode 640"),
        (&real, me() + 1, "directory is owned by uid"),
    ];
    for (dir, user, want) in cases {
        let cfg = lock_in(dir, 1000);
        match acquire_as(&cfg, &holder(), &mut |_| {}, user) {
            Err(e) => {
                ensure(e.to_string().contains(want), || {
                    format!("{}: refused as {e}, not {want:?}", dir.display())
                })?;
                ensure(e.exit_status() == exit::USAGE, || {
                    format!("{}: exit {}", dir.display(), e.exit_status())
                })?;
            }
            Ok(lock) => {
                return Err(format!(
                    "{}: taken ({lock:?}), not refused: {want}",
                    dir.display()
                ))
            }
        }
    }
    let target_now = std::fs::read(&target).map_err(|e| e.to_string())?;
    ensure(target_now.is_empty(), || {
        "the link's target was written".into()
    })?;
    if me() == 0 {
        let theirs = mk("file-theirs", 0o700)?;
        let f = theirs.join(LOCK_FILE);
        std::fs::write(&f, b"").map_err(|e| e.to_string())?;
        set_mode(&f, 0o600)?;
        std::os::unix::fs::chown(&f, Some(65534), Some(65534)).map_err(|e| e.to_string())?;
        let cfg = lock_in(&theirs, 1000);
        match acquire(&cfg, &holder(), &mut |_| {}) {
            Err(LockError::FileOwner { owner: 65534, .. }) => {}
            other => return Err(format!("a lock file of uid 65534: {other:?}")),
        }
    } else {
        eprintln!("D-T3: not root, so no lock file of another owner can be made here; the directory's owner is checked through the user given");
    }
    Ok(())
}

/// Not built where the lock is not.
#[cfg(not(unix))]
pub(super) fn check_what_the_lock_refuses() -> Result<(), String> {
    Ok(())
}

/// Two openers take the lock in turn, never at once; a waiter says who
/// holds it after its `say_after`, and is refused at its limit naming the
/// holder (exit 2).
#[cfg(unix)]
pub(super) fn check_one_holder_at_a_time() -> Result<(), String> {
    let base = tempdir()?;
    let dir = base.path().join("skyzfs");
    let inside = Arc::new(AtomicU32::new(0));
    let most = Arc::new(AtomicU32::new(0));
    let start = Arc::new(Barrier::new(3));
    let mut threads = Vec::new();
    for k in 0..3 {
        let (dir, inside, most, start) = (dir.clone(), inside.clone(), most.clone(), start.clone());
        threads.push(std::thread::spawn(move || -> Result<(), String> {
            let cfg = lock_in(&dir, 10_000);
            let name = format!("opener-{k}");
            let who = Holder {
                command: &name,
                volume: "pg-data",
            };
            start.wait();
            for _ in 0..3 {
                let lock = acquire(&cfg, &who, &mut |_| {}).map_err(|e| e.to_string())?;
                let now = inside.fetch_add(1, Ordering::SeqCst) + 1;
                most.fetch_max(now, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(30));
                inside.fetch_sub(1, Ordering::SeqCst);
                drop(lock);
            }
            Ok(())
        }));
    }
    for t in threads {
        t.join().map_err(|_| "an opener panicked".to_string())??;
    }
    let most = most.load(Ordering::SeqCst);
    ensure(most == 1, || format!("{most} holders at once"))?;

    let cfg = lock_in(&dir, 800);
    let held = acquire(
        &cfg,
        &Holder {
            command: "serve",
            volume: "the-holder",
        },
        &mut |_| {},
    )
    .map_err(|e| e.to_string())?;
    let waiter = {
        let cfg = cfg.clone();
        std::thread::spawn(move || {
            let said = Said::default();
            let began = Instant::now();
            let got = acquire(&cfg, &holder(), &mut said.say());
            let lines = said.0.borrow().clone();
            (got.map(|l| format!("{l:?}")), began.elapsed(), lines)
        })
    };
    let (got, waited, said) = waiter
        .join()
        .map_err(|_| "the waiter panicked".to_string())?;
    let name = format!("pid {} command serve volume the-holder", std::process::id());
    match got {
        Err(e @ LockError::TimedOut { .. }) => {
            ensure(e.to_string().contains(&name), || {
                format!("the refusal {e} does not name {name:?}")
            })?;
            ensure(e.exit_status() == exit::USAGE, || {
                format!("exit {}", e.exit_status())
            })?;
        }
        other => return Err(format!("a waiter past its limit: {other:?}")),
    }
    ensure(waited >= Duration::from_millis(800), || {
        format!("refused after {waited:?}")
    })?;
    ensure(said.len() == 1 && said[0].contains(&name), || {
        format!("the waiter said {said:?}")
    })?;
    let turn = {
        let cfg = lock_in(&dir, 5000);
        std::thread::spawn(move || {
            let began = Instant::now();
            let got = acquire(&cfg, &holder(), &mut |_| {}).map(|l| matches!(l, Lock::Held(_)));
            (got.map_err(|e| e.to_string()), began.elapsed())
        })
    };
    std::thread::sleep(Duration::from_millis(300));
    drop(held);
    let (got, waited) = turn.join().map_err(|_| "the second panicked".to_string())?;
    ensure(
        got == Ok(true) && waited >= Duration::from_millis(250),
        || format!("the second opener: {got:?} after {waited:?}"),
    )?;
    Ok(())
}

/// Not built where the lock is not.
#[cfg(not(unix))]
pub(super) fn check_one_holder_at_a_time() -> Result<(), String> {
    Ok(())
}

/// A directory that cannot be made (its parent missing) runs the KDF
/// unlocked, with a warning naming it.
pub(super) fn check_no_directory_runs_unlocked() -> Result<(), String> {
    let base = tempdir()?;
    let dir = base.path().join("missing").join("skyzfs");
    let cfg = lock_in(&dir, 1000);
    let got = acquire(&cfg, &holder(), &mut |_| {}).map_err(|e| e.to_string())?;
    match &got {
        Lock::Unlocked { why } => {
            ensure(
                why.contains(&dir.display().to_string()) && why.contains("without the node's lock"),
                || format!("the warning {why:?}"),
            )?;
        }
        Lock::Held(_) => return Err("held, with no directory to be made".into()),
    }
    ensure(got.unlocked(), || "unlocked() is false".into())?;
    ensure(!dir.exists(), || "the directory made".into())?;
    Ok(())
}

/// `--kdf-lock-wait-s` is 1 to 3600.
pub(super) fn check_the_wait_is_bounded() -> Result<(), String> {
    for s in [0, 3601] {
        let got = LockConfig::new(None, Some(s));
        ensure(matches!(got, Err(LockError::Wait(w)) if w == s), || {
            format!("--kdf-lock-wait-s {s}: {got:?}")
        })?;
    }
    let got = LockConfig::new(None, None).map_err(|e| e.to_string())?;
    ensure(
        got.dir == Path::new("/run/skyzfs") && got.wait == Duration::from_secs(300),
        || format!("the default: {got:?}"),
    )?;
    Ok(())
}

#[test]
fn one_kdf_at_a_time_on_a_node() {
    run_all(
        "D-T3",
        &[
            (
                "made for its owner",
                check_the_lock_is_made_for_its_owner_alone,
            ),
            ("refusals", check_what_the_lock_refuses),
            ("one at a time", check_one_holder_at_a_time),
            ("unlocked", check_no_directory_runs_unlocked),
            ("the wait", check_the_wait_is_bounded),
        ],
    );
}
