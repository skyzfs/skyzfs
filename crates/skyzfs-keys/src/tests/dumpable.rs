//! D-T8 `not_dumpable_not_dumped`, the crate's half (the plan's §1.5, the
//! note's test 16): after `not_dumpable`, `PR_GET_DUMPABLE` reads 0 and
//! the process's own `/proc/self/` is still read; a passphrase read from
//! a source is on a page marked `dd` in `/proc/self/smaps` (a volume key's
//! page is `skyzfs-crypt`'s test). The in-process call per command's
//! entry function, and the `/proc/<pid>/` entries seen from another user,
//! are f2's (`--pause-after-unlock`).

use crate::{is_dumpable, not_dumpable};

/// Sets this process dumpable again when dropped, so that the rest of
/// the test binary runs as it began.
#[cfg(target_os = "linux")]
struct Dumpable;

#[cfg(target_os = "linux")]
impl Drop for Dumpable {
    fn drop(&mut self) {
        let _ = rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::Dumpable);
    }
}

#[cfg(target_os = "linux")]
pub(super) fn check_not_dumpable_not_dumped() -> Result<(), String> {
    use super::{ensure, tempdir};
    use crate::{read, Source};

    let _restore = Dumpable;
    not_dumpable().map_err(|e| format!("PR_SET_DUMPABLE: {e}"))?;
    let now = is_dumpable().map_err(|e| format!("PR_GET_DUMPABLE: {e}"))?;
    ensure(now == Some(false), || {
        format!("PR_GET_DUMPABLE after not_dumpable: {now:?}")
    })?;
    std::fs::read_to_string("/proc/self/smaps").map_err(|e| format!("/proc/self/smaps: {e}"))?;
    let dir = tempdir()?;
    let path = super::source::file(dir.path(), "p", b"a passphrase\n", 0o600)?;
    let unlocking = read(&Source::File(path)).map_err(|e| e.to_string())?;
    let at = unlocking.passphrase().as_bytes().as_ptr() as usize;
    let flags = super::vm_flags_of(at)?;
    ensure(flags.split(' ').any(|f| f == "dd"), || {
        format!("the passphrase's page has VmFlags {flags:?}, without dd")
    })?;
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn not_dumpable_not_dumped() {
    if let Err(why) = check_not_dumpable_not_dumped() {
        panic!("D-T8: {why}");
    }
}

/// Elsewhere nothing changes.
#[cfg(not(target_os = "linux"))]
#[test]
fn not_dumpable_not_dumped() {
    assert!(not_dumpable().is_ok());
    assert!(matches!(is_dumpable(), Ok(None)));
}
