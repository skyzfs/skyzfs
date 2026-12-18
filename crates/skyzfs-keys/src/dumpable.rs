//! Not dumpable (the plan's §1.5, the note's §4.1): `PR_SET_DUMPABLE` 0,
//! first in every command that reads a passphrase. No option turns it
//! off. What it takes from other readers of the process's `/proc/<pid>/`
//! is the plan's §1.5 table.

use std::io;

/// Make this process not dumpable (`PR_SET_DUMPABLE` 0): no core dump
/// where `fs.suid_dumpable` is 0, its `/proc/<pid>/` entries owned by
/// root, and no `ptrace` by a user that is not root. Pages a
/// [`skyzfs_crypt::Secret`] holds are left out of a core where one is
/// still made (`fs.suid_dumpable` 2). Nothing on a system that is not
/// Linux.
pub fn not_dumpable() -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable)
            .map_err(io::Error::from)
    }
    #[cfg(not(target_os = "linux"))]
    {
        Ok(())
    }
}

/// Whether this process is dumpable (`PR_GET_DUMPABLE` not 0); `None` on
/// a system that is not Linux.
pub fn is_dumpable() -> io::Result<Option<bool>> {
    #[cfg(target_os = "linux")]
    {
        let now = rustix::process::dumpable_behavior().map_err(io::Error::from)?;
        Ok(Some(now != rustix::process::DumpableBehavior::NotDumpable))
    }
    #[cfg(not(target_os = "linux"))]
    {
        Ok(None)
    }
}
