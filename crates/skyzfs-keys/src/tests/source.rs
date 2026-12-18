//! D-T1 `a_passphrase_is_read_once_and_sized_once` (the plan's §1.1, the
//! note's §4.1 and its carried item 2, #331's item 2): each source; a
//! file's type, owner, mode and link refused; a file that grows during
//! the read refused; standard input past 4 KiB refused; the buffer's
//! capacity and address unchanged by the read; one `\n` (and `\r\n`)
//! stripped, a second kept; an empty passphrase refused after the strip
//! and before the KDF lock (no KDF run, no lock file).

use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::{Path, PathBuf};

use skyzfs_crypt::{SlotParams, SLOT_POSITIONS};

use super::hooks::{on_after_fstat, take_seen};
use super::{
    ensure, holder, lock_in, run_all, slot_with, superblock, tempdir, volume, AnyPassphrase, Run,
    Said,
};
use crate::source::{read_env, read_file, read_stdin_from};
use crate::{exit, read, Opening, Source, SourceError, Unlocking, PASSPHRASE_MAX};

/// A file in `dir` named `name` holding `bytes`, mode `mode`.
pub(super) fn file(dir: &Path, name: &str, bytes: &[u8], mode: u32) -> Result<PathBuf, String> {
    let path = dir.join(name);
    std::fs::write(&path, bytes).map_err(|e| format!("{name}: {e}"))?;
    set_mode(&path, mode)?;
    Ok(path)
}

#[cfg(unix)]
pub(super) fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .map_err(|e| format!("chmod {}: {e}", path.display()))
}

#[cfg(not(unix))]
pub(super) fn set_mode(_: &Path, _: u32) -> Result<(), String> {
    Ok(())
}

fn bytes_of(u: &Result<Unlocking, SourceError>) -> Result<Vec<u8>, String> {
    match u {
        Ok(u) => Ok(u.passphrase().as_bytes().to_vec()),
        Err(e) => Err(e.to_string()),
    }
}

/// A reader of `bytes` in pieces of at most `piece`, as a pipe gives.
fn pieces(bytes: Vec<u8>, piece: usize) -> impl FnMut(&mut [u8]) -> std::io::Result<usize> {
    let mut at = 0;
    move |buf: &mut [u8]| {
        let n = piece.min(buf.len()).min(bytes.len() - at);
        buf[..n].copy_from_slice(&bytes[at..at + n]);
        at += n;
        Ok(n)
    }
}

/// One trailing `\n`, and a `\r` before it, stripped from every source;
/// nothing else.
pub(super) fn check_one_newline_is_stripped() -> Result<(), String> {
    let dir = tempdir()?;
    let cases: [(&[u8], &[u8]); 7] = [
        (b"pass", b"pass"),
        (b"pass\n", b"pass"),
        (b"pass\r\n", b"pass"),
        (b"pass\n\n", b"pass\n"),
        (b"pass\r\r\n", b"pass\r"),
        (b" pass \t\n", b" pass \t"),
        (b"\rpass", b"\rpass"),
    ];
    for (k, (given, want)) in cases.iter().enumerate() {
        let path = file(dir.path(), &format!("p{k}"), given, 0o600)?;
        let from_file = bytes_of(&read(&Source::File(path)));
        let from_stdin = bytes_of(&read_stdin_from(pieces(given.to_vec(), 3)));
        let name = OsString::from(format!("SKYZFS_KEYS_TEST_{k}"));
        let value = OsString::from(String::from_utf8_lossy(given).into_owned());
        let from_env = bytes_of(&read_env(&name, Some(value)));
        for (what, got) in [
            ("file", from_file),
            ("stdin", from_stdin),
            ("env", from_env),
        ] {
            ensure(got.as_deref() == Ok(*want), || {
                format!("{given:?} from {what}: {got:?}, not {want:?}")
            })?;
        }
    }
    Ok(())
}

/// A file source opened as itself and checked on its descriptor: a link,
/// a directory, a FIFO, another owner, a group or other bit, and a length
/// over 4 KiB are each refused, with exit 2 and before any buffer.
#[cfg(unix)]
pub(super) fn check_a_file_is_checked_before_its_read() -> Result<(), String> {
    let dir = tempdir()?;
    let me = crate::source::effective_user();
    let good = file(dir.path(), "good", b"pass\n", 0o600)?;
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&good, &link).map_err(|e| format!("symlink: {e}"))?;
    let fifo = dir.path().join("fifo");
    rustix::fs::mknodat(
        rustix::fs::CWD,
        &fifo,
        rustix::fs::FileType::Fifo,
        rustix::fs::Mode::from_raw_mode(0o600),
        0,
    )
    .map_err(|e| format!("mkfifo: {e}"))?;
    let group = file(dir.path(), "group", b"pass\n", 0o640)?;
    let other = file(dir.path(), "other", b"pass\n", 0o604)?;
    let long = file(dir.path(), "long", &[b'a'; PASSPHRASE_MAX + 1], 0o600)?;
    let max = file(dir.path(), "max", &[b'a'; PASSPHRASE_MAX], 0o600)?;
    let cases: [(&Path, u32, &str); 7] = [
        (&link, me, "a link"),
        (dir.path(), me, "not a regular file"),
        (&fifo, me, "not a regular file"),
        (&good, me + 1, "owned by uid"),
        (&group, me, "mode 640"),
        (&other, me, "mode 604"),
        (&long, me, "more than 4096 bytes"),
    ];
    for (path, user, want) in cases {
        take_seen();
        let got = read_file(path, user);
        let seen = take_seen();
        match got {
            Err(e) => {
                ensure(e.to_string().contains(want), || {
                    format!("{}: refused as {e}, not as {want:?}", path.display())
                })?;
                ensure(e.exit_status() == exit::USAGE, || {
                    format!("{}: exit {}", path.display(), e.exit_status())
                })?;
                ensure(seen.is_empty(), || {
                    format!("{}: a buffer made before the refusal", path.display())
                })?;
            }
            Ok(_) => return Err(format!("{}: read, not refused ({want})", path.display())),
        }
    }
    let got = bytes_of(&read_file(&max, me));
    ensure(got.as_ref().map(Vec::len) == Ok(PASSPHRASE_MAX), || {
        format!("a file of 4096 bytes: {:?}", got.map(|g| g.len()))
    })?;
    let name = "SKYZFS_KEYS_TEST_ABSENT";
    let got = read_env(OsStr::new(name), None);
    ensure(matches!(&got, Err(SourceError::NoVariable { .. })), || {
        format!("no variable: {:?}", got.map(|_| ()))
    })?;
    Ok(())
}

/// Not built where a file source is not (no Unix owner and mode).
#[cfg(not(unix))]
pub(super) fn check_a_file_is_checked_before_its_read() -> Result<(), String> {
    Ok(())
}

/// Not built where a file source is not.
#[cfg(not(unix))]
pub(super) fn check_no_source_is_grown_into() -> Result<(), String> {
    Ok(())
}

/// A file that grows between its `fstat` and the end of its read is
/// refused, never grown into; standard input past 4 KiB is refused.
#[cfg(unix)]
pub(super) fn check_no_source_is_grown_into() -> Result<(), String> {
    let dir = tempdir()?;
    let path = file(dir.path(), "grows", b"pass\n", 0o600)?;
    let grown = {
        let _hook = on_after_fstat(Box::new(|p: &Path| {
            if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(p) {
                let _ = f.write_all(b"more\n");
            }
        }));
        read(&Source::File(path.clone()))
    };
    ensure(matches!(&grown, Err(SourceError::Grew { .. })), || {
        format!("a file that grew: {:?}", bytes_of(&grown))
    })?;
    let at_max = bytes_of(&read_stdin_from(pieces(vec![b'b'; PASSPHRASE_MAX], 1000)));
    ensure(at_max.as_ref().map(Vec::len) == Ok(PASSPHRASE_MAX), || {
        format!("4096 bytes on stdin: {:?}", at_max.map(|g| g.len()))
    })?;
    let over = read_stdin_from(pieces(vec![b'b'; PASSPHRASE_MAX + 1], 1000));
    ensure(matches!(&over, Err(SourceError::TooLong { .. })), || {
        format!("4097 bytes on stdin: {:?}", bytes_of(&over))
    })?;
    Ok(())
}

/// The buffer a source is read into is made once, before the first read,
/// with its capacity fixed (a file's length and one byte, standard input
/// 4 KiB and one byte, a variable's length): the same address and
/// capacity when the read ends, and the passphrase returned is in it.
pub(super) fn check_the_buffer_is_sized_once() -> Result<(), String> {
    let dir = tempdir()?;
    let given = b"a passphrase of some length\n";
    let path = file(dir.path(), "p", given, 0o600)?;
    let name = OsString::from("SKYZFS_KEYS_TEST_SIZED");
    let value = OsString::from("from the environment");
    let cases: [(&str, usize, Run); 3] = [
        (
            "a file",
            given.len() + 1,
            Box::new(|| read(&Source::File(path.clone()))),
        ),
        (
            "standard input",
            PASSPHRASE_MAX + 1,
            Box::new(|| read_stdin_from(pieces(given.to_vec(), 5))),
        ),
        (
            "a variable",
            value.len(),
            Box::new(|| read_env(&name, Some(value.clone()))),
        ),
    ];
    for (what, cap, run) in cases {
        take_seen();
        let got = run().map_err(|e| format!("{what}: {e}"))?;
        let seen = take_seen();
        let [(at0, cap0), (at1, cap1)] = seen[..] else {
            return Err(format!(
                "{what}: buffers seen {seen:?}, not one before and after"
            ));
        };
        ensure(cap0 == cap1, || {
            format!("{what}: the buffer's capacity changed during the read: {cap0} before, {cap1} after")
        })?;
        ensure(at0 == at1, || {
            format!("{what}: the buffer moved during the read: {at0:#x} before, {at1:#x} after")
        })?;
        ensure(cap0 == cap, || {
            format!("{what}: a buffer of capacity {cap0}, not {cap}")
        })?;
        let held = got.passphrase().as_bytes().as_ptr() as usize;
        ensure(held == at0, || {
            format!("{what}: the passphrase at {held:#x}, not in the buffer read into ({at0:#x})")
        })?;
    }
    Ok(())
}

/// A source that is empty once its newline is stripped (a file of `\n`,
/// `\r\n`, or nothing; an empty stdin or variable) is refused "the
/// passphrase is empty", exit 2: no KDF runs and no lock file is opened,
/// even with a slot that would open under any passphrase.
pub(super) fn check_an_empty_passphrase_is_refused_before_the_lock() -> Result<(), String> {
    let dir = tempdir()?;
    let lock_dir = dir.path().join("lock");
    let lock = lock_in(&lock_dir, 2000);
    let kdf = AnyPassphrase::default();
    let mut slots: [Option<_>; SLOT_POSITIONS] = Default::default();
    slots[0] = Some(slot_with(&kdf, b"x", 0, SlotParams::DEFAULT));
    let sb = superblock(slots);
    kdf.runs.set(0);
    let opening = Opening {
        kdf: &kdf,
        lock: &lock,
        holder: holder(),
        volume: volume(),
        slot: None,
        expect: None,
    };
    let newline = file(dir.path(), "newline", b"\n", 0o600)?;
    let crlf = file(dir.path(), "crlf", b"\r\n", 0o600)?;
    let empty = file(dir.path(), "empty", b"", 0o600)?;
    let cases: [(&str, Run); 5] = [
        (
            "a file of \\n",
            Box::new(|| read(&Source::File(newline.clone()))),
        ),
        (
            "a file of \\r\\n",
            Box::new(|| read(&Source::File(crlf.clone()))),
        ),
        (
            "an empty file",
            Box::new(|| read(&Source::File(empty.clone()))),
        ),
        (
            "an empty stdin",
            Box::new(|| read_stdin_from(pieces(Vec::new(), 1))),
        ),
        (
            "an empty variable",
            Box::new(|| read_env(OsStr::new("SKYZFS_KEYS_TEST_EMPTY"), Some(OsString::new()))),
        ),
    ];
    for (what, run) in cases {
        match run() {
            Err(SourceError::Empty) => {
                let e = SourceError::Empty;
                ensure(e.to_string() == "the passphrase is empty", || e.to_string())?;
                ensure(e.exit_status() == exit::USAGE, || {
                    format!("exit {}", e.exit_status())
                })?;
            }
            Err(e) => return Err(format!("{what}: refused as {e}, not as empty")),
            Ok(unlocking) => {
                let said = Said::default();
                let opened = opening.unlock(unlocking, &sb, &mut said.say());
                return Err(format!(
                    "{what} read as a passphrase: {} KDF run(s), the lock file {}, {}",
                    kdf.runs.get(),
                    if lock.file().exists() {
                        "made"
                    } else {
                        "not made"
                    },
                    match opened {
                        Ok(_) => "unlocked".to_owned(),
                        Err(e) => format!("refused ({e})"),
                    }
                ));
            }
        }
    }
    ensure(kdf.runs.get() == 0, || {
        format!("{} KDF runs", kdf.runs.get())
    })?;
    ensure(!lock_dir.exists(), || "the lock directory made".into())?;
    Ok(())
}

#[test]
fn a_passphrase_is_read_once_and_sized_once() {
    run_all(
        "D-T1",
        &[
            ("one newline stripped", check_one_newline_is_stripped),
            (
                "a file checked first",
                check_a_file_is_checked_before_its_read,
            ),
            ("nothing grown into", check_no_source_is_grown_into),
            ("sized once", check_the_buffer_is_sized_once),
            (
                "empty refused first",
                check_an_empty_passphrase_is_refused_before_the_lock,
            ),
        ],
    );
}
