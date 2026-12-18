//! The recovery key file (the plan's §1.6, Q4), the generated
//! passphrases, and the files written whole (§1.3): the format written
//! and read back, each malformed line refused, the encodings against
//! RFC 4648's vectors, `O_EXCL` and mode 0400, and a file replaced only
//! whole.

use std::path::Path;

use skyzfs_crypt::{Passphrase, SlotParams, SLOT_POSITIONS};

use super::source::set_mode;
use super::{at, ensure, run_all, slot_with, superblock, tempdir, volume, Counting};
use crate::recovery::{base32_into, base32_len, base64, unbase64};
use crate::{
    generate_passphrase, write_new, write_replacing, RecoveryFile, SourceError, GENERATED_LEN,
    NEW_SUFFIX, RECOVERY_FIRST_LINE,
};

fn sb() -> Vec<u8> {
    let mut slots: [Option<_>; SLOT_POSITIONS] = Default::default();
    slots[0] = Some(slot_with(
        &Counting::default(),
        b"op",
        0,
        SlotParams::DEFAULT,
    ));
    superblock(slots)
}

fn file_for(position: u8) -> RecoveryFile {
    RecoveryFile {
        volume: "pg-data".into(),
        id: volume(),
        position: at(position),
        superblock: sb(),
    }
}

#[cfg(unix)]
fn mode_of(path: &Path) -> Result<u32, String> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path)
        .map(|m| m.mode() & 0o7777)
        .map_err(|e| e.to_string())
}

/// RFC 4648 §10's vectors, base32 (unpadded) and base64; 32 bytes are
/// 52 base32 characters; a generated passphrase is such, and two differ.
pub(super) fn check_the_encodings() -> Result<(), String> {
    let vectors: [(&str, &str, &str); 7] = [
        ("", "", ""),
        ("f", "MY", "Zg=="),
        ("fo", "MZXQ", "Zm8="),
        ("foo", "MZXW6", "Zm9v"),
        ("foob", "MZXW6YQ", "Zm9vYg=="),
        ("fooba", "MZXW6YTB", "Zm9vYmE="),
        ("foobar", "MZXW6YTBOI", "Zm9vYmFy"),
    ];
    for (raw, b32, b64) in vectors {
        let mut out = vec![0u8; base32_len(raw.len())];
        base32_into(raw.as_bytes(), &mut out);
        ensure(out == b32.as_bytes(), || {
            format!("base32 {raw:?}: {:?}", String::from_utf8_lossy(&out))
        })?;
        ensure(base64(raw.as_bytes()) == b64, || format!("base64 {raw:?}"))?;
        ensure(
            unbase64(b64.as_bytes()).as_deref() == Some(raw.as_bytes()),
            || format!("unbase64 {b64:?}"),
        )?;
    }
    for bad in [
        "Zg=", "Zh==", "Zm9=", "Z===", "Zg==Zg==", "Zm9v!A==", "=Zm9",
    ] {
        ensure(unbase64(bad.as_bytes()).is_none(), || {
            format!("unbase64 took {bad:?}")
        })?;
    }
    ensure(base32_len(32) == GENERATED_LEN, || "52".into())?;
    let a = generate_passphrase().map_err(|e| e.to_string())?;
    let b = generate_passphrase().map_err(|e| e.to_string())?;
    for p in [&a, &b] {
        ensure(
            p.as_bytes().len() == GENERATED_LEN
                && p.as_bytes()
                    .iter()
                    .all(|c| c.is_ascii_uppercase() || (b'2'..=b'7').contains(c)),
            || {
                format!(
                    "a generated passphrase of {} characters",
                    p.as_bytes().len()
                )
            },
        )?;
    }
    ensure(a.as_bytes() != b.as_bytes(), || {
        "two generated passphrases equal".into()
    })?;
    Ok(())
}

/// The file written as the plan's §1.6 shows it, mode 0400, `O_EXCL`;
/// read back with its passphrase on a page of its own and its position.
#[cfg(unix)]
pub(super) fn check_the_file_is_written_and_read() -> Result<(), String> {
    let dir = tempdir()?;
    let path = dir.path().join("pg-data.recovery");
    let pass = generate_passphrase().map_err(|e| e.to_string())?;
    let file = file_for(1);
    file.write(&path, &pass)
        .map_err(|e| format!("write: {e}"))?;
    let mode = mode_of(&path)?;
    ensure(mode == 0o400, || format!("mode {mode:o}"))?;
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let want = format!(
        "{RECOVERY_FIRST_LINE}\nvolume pg-data\nid {}\nposition 1\npassphrase {}\nsuperblock {}\n",
        volume(),
        String::from_utf8_lossy(pass.as_bytes()),
        base64(&file.superblock)
    );
    ensure(text == want, || format!("the file:\n{text}\nnot\n{want}"))?;
    let (got, unlocking) = RecoveryFile::read(&path).map_err(|e| e.to_string())?;
    ensure(got == file, || format!("read back {got:?}"))?;
    ensure(unlocking.position() == Some(at(1)), || {
        "the position".into()
    })?;
    ensure(unlocking.passphrase().as_bytes() == pass.as_bytes(), || {
        "another passphrase read back".into()
    })?;
    let again = file.write(&path, &pass);
    ensure(
        again.as_ref().err().map(std::io::Error::kind) == Some(std::io::ErrorKind::AlreadyExists),
        || format!("a second write: {again:?}"),
    )?;
    let not_ours = Passphrase::new(b"not 52 base32 characters".to_vec());
    let refused = file.write(&dir.path().join("other"), &not_ours);
    ensure(
        refused.is_err() && !dir.path().join("other").exists(),
        || format!("a passphrase that is not generated: {refused:?}"),
    )?;
    Ok(())
}

/// Not built where a file source is not.
#[cfg(not(unix))]
pub(super) fn check_the_file_is_written_and_read() -> Result<(), String> {
    Ok(())
}

/// Each line that is not the format's is refused, saying so: another
/// version, a line missing or added, each field malformed, no final
/// newline; and a file checked as a passphrase file is (mode 0640).
#[cfg(unix)]
pub(super) fn check_a_malformed_file_is_refused() -> Result<(), String> {
    let dir = tempdir()?;
    let pass = generate_passphrase().map_err(|e| e.to_string())?;
    let p = String::from_utf8_lossy(pass.as_bytes()).into_owned();
    let s = base64(&sb());
    let id = volume().to_string();
    let good = format!("{RECOVERY_FIRST_LINE}\nvolume pg-data\nid {id}\nposition 1\npassphrase {p}\nsuperblock {s}\n");
    let swap = |from: &str, to: &str| good.replacen(from, to, 1);
    let cases: Vec<(&str, String, &str)> = vec![
        (
            "version 2",
            swap("skyzfs-recovery 1", "skyzfs-recovery 2"),
            "version 2 is not read",
        ),
        (
            "not one",
            swap("skyzfs-recovery 1", "skyzfs-remote 1"),
            "first line",
        ),
        ("no final newline", good.trim_end().to_owned(), "newline"),
        ("a line more", format!("{good}extra 1\n"), "7 lines"),
        (
            "a line less",
            good.replacen("position 1\n", "", 1),
            "5 lines",
        ),
        (
            "volume missing",
            swap("volume pg-data", "name pg-data"),
            "line 2",
        ),
        (
            "a space in the name",
            swap("volume pg-data", "volume pg data"),
            "volume name",
        ),
        (
            "an id that is not a ULID",
            swap(&format!("id {id}"), "id 42"),
            "ULID",
        ),
        ("position 8", swap("position 1", "position 8"), "not 0 to 7"),
        (
            "position 01",
            swap("position 1", "position 01"),
            "not 0 to 7",
        ),
        ("a short passphrase", swap(&p, &p[..51]), "base32"),
        (
            "a lower-case passphrase",
            swap(&p, &p.to_lowercase()),
            "base32",
        ),
        (
            "a superblock cut",
            swap(&s, &s[..s.len() - 4]),
            "superblock",
        ),
        (
            "a superblock not base64",
            swap(&s, &s.replace('A', "*")),
            "superblock",
        ),
    ];
    for (what, text, want) in cases {
        let path = dir.path().join(what.replace(' ', "-"));
        std::fs::write(&path, &text).map_err(|e| e.to_string())?;
        set_mode(&path, 0o400)?;
        match RecoveryFile::read(&path) {
            Err(e @ SourceError::Recovery { .. }) => ensure(e.to_string().contains(want), || {
                format!("{what}: refused as {e}, not {want:?}")
            })?,
            Err(e) => return Err(format!("{what}: {e}")),
            Ok(_) => return Err(format!("{what}: read")),
        }
    }
    let path = dir.path().join("group");
    std::fs::write(&path, &good).map_err(|e| e.to_string())?;
    set_mode(&path, 0o440)?;
    ensure(
        matches!(RecoveryFile::read(&path), Err(SourceError::Mode { .. })),
        || "a recovery key file of mode 0440 read".into(),
    )?;
    Ok(())
}

/// Not built where a file source is not.
#[cfg(not(unix))]
pub(super) fn check_a_malformed_file_is_refused() -> Result<(), String> {
    Ok(())
}

/// `write_replacing` leaves the file whole and no `.new`; it does not
/// write through a link at `.new`. `write_new` refuses a file or a link
/// at its path.
#[cfg(unix)]
pub(super) fn check_files_are_written_whole() -> Result<(), String> {
    let dir = tempdir()?;
    write_replacing(dir.path(), "sb.copy", b"first").map_err(|e| e.to_string())?;
    write_replacing(dir.path(), "sb.copy", b"second").map_err(|e| e.to_string())?;
    let got = std::fs::read(dir.path().join("sb.copy")).map_err(|e| e.to_string())?;
    ensure(got == b"second", || format!("{got:?}"))?;
    let new = dir.path().join(format!("sb.copy{NEW_SUFFIX}"));
    ensure(!new.exists(), || "sb.copy.new left".into())?;
    let target = dir.path().join("target");
    std::fs::write(&target, b"kept").map_err(|e| e.to_string())?;
    std::os::unix::fs::symlink(&target, &new).map_err(|e| e.to_string())?;
    let through = write_replacing(dir.path(), "sb.copy", b"third");
    ensure(through.is_err(), || "written through a link at .new".into())?;
    let kept = std::fs::read(&target).map_err(|e| e.to_string())?;
    ensure(kept == b"kept", || "the link's target changed".into())?;
    let made = dir.path().join("made");
    write_new(&made, b"once", 0o400).map_err(|e| e.to_string())?;
    ensure(mode_of(&made)? == 0o400, || "mode".into())?;
    ensure(write_new(&made, b"twice", 0o400).is_err(), || {
        "made twice".into()
    })?;
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(dir.path().join("absent"), &link).map_err(|e| e.to_string())?;
    ensure(write_new(&link, b"x", 0o400).is_err(), || {
        "made through a dangling link".into()
    })?;
    ensure(!dir.path().join("absent").exists(), || {
        "the link's target made".into()
    })?;
    Ok(())
}

/// Not built where the checks are not.
#[cfg(not(unix))]
pub(super) fn check_files_are_written_whole() -> Result<(), String> {
    Ok(())
}

/// A `name.new` left by an earlier write (the review of step f1) is not
/// written into: `write_replacing` makes the file new, mode 0600, of
/// this process's user, whatever the leftover's mode, its owner (as
/// root, a leftover of uid 65534) or its other names (a hard link to a
/// file of mode 644, which keeps its bytes).
#[cfg(unix)]
pub(super) fn check_a_leftover_new_file_is_not_reused() -> Result<(), String> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let dir = tempdir()?;
    let at = |name: &str| dir.path().join(name);
    let new = at(&format!("sb.copy{NEW_SUFFIX}"));
    let leftover = |mode: u32| -> Result<(), String> {
        std::fs::write(&new, b"stale").map_err(|e| e.to_string())?;
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(mode))
            .map_err(|e| e.to_string())
    };
    let written = |case: &str| -> Result<(), String> {
        write_replacing(dir.path(), "sb.copy", case.as_bytes())
            .map_err(|e| format!("{case}: {e}"))?;
        let got = std::fs::read(at("sb.copy")).map_err(|e| e.to_string())?;
        ensure(got == case.as_bytes(), || {
            format!("{case}: sb.copy holds {got:?}")
        })?;
        let mode = mode_of(&at("sb.copy"))?;
        ensure(mode == 0o600, || {
            format!("{case}: sb.copy has mode {mode:o}")
        })?;
        let owner = std::fs::metadata(at("sb.copy"))
            .map_err(|e| e.to_string())?
            .uid();
        let user = crate::source::effective_user();
        ensure(owner == user, || {
            format!("{case}: sb.copy is owned by uid {owner}, not {user}")
        })?;
        ensure(!new.exists(), || format!("{case}: sb.copy.new left"))
    };
    leftover(0o644)?;
    written("a leftover of mode 644")?;
    leftover(0o400)?;
    written("a leftover of mode 400")?;
    let victim = at("victim");
    std::fs::write(&victim, b"victim").map_err(|e| e.to_string())?;
    std::fs::set_permissions(&victim, std::fs::Permissions::from_mode(0o644))
        .map_err(|e| e.to_string())?;
    std::fs::hard_link(&victim, &new).map_err(|e| e.to_string())?;
    written("a leftover that is a hard link")?;
    let kept = std::fs::read(&victim).map_err(|e| e.to_string())?;
    ensure(kept == b"victim", || {
        format!("a leftover that is a hard link: the file it names holds {kept:?}")
    })?;
    if crate::source::effective_user() == 0 {
        leftover(0o644)?;
        std::os::unix::fs::chown(&new, Some(65534), Some(65534)).map_err(|e| e.to_string())?;
        written("a leftover of uid 65534")?;
    }
    Ok(())
}

/// Not built where the checks are not.
#[cfg(not(unix))]
pub(super) fn check_a_leftover_new_file_is_not_reused() -> Result<(), String> {
    Ok(())
}

#[test]
fn the_recovery_key_file_and_the_files_written_whole() {
    run_all(
        "the recovery key file",
        &[
            ("the encodings", check_the_encodings),
            ("written and read", check_the_file_is_written_and_read),
            ("malformed", check_a_malformed_file_is_refused),
            ("written whole", check_files_are_written_whole),
            ("a leftover .new", check_a_leftover_new_file_is_not_reused),
        ],
    );
}
