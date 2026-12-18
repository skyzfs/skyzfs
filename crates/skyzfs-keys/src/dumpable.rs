//! NOT BUILT (step f1, first commit): the bodies below say "not built".
//!
//! Not dumpable (the plan's §1.5, the note's §4.1): `PR_SET_DUMPABLE` 0,
//! first in every command that reads a passphrase. No option turns it
//! off. What it takes from other readers of the process's `/proc/<pid>/`
//! is the plan's §1.5 table.

use std::io;

/// Make this process not dumpable (not built).
pub fn not_dumpable() -> io::Result<()> {
    Err(io::Error::other("not built"))
}

/// Whether this process is dumpable (not built).
pub fn is_dumpable() -> io::Result<Option<bool>> {
    Err(io::Error::other("not built"))
}
