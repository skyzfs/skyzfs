//! NOT BUILT (step f1, first commit): the bodies below say "not built".
//!
//! Files written whole (the plan's §1.3, §1.6): a file that replaces its
//! last version only once the new one is on the disk (`sb.copy`,
//! `refs.mark`, as `remote` is), and a file made once that never
//! replaces anything (the recovery key file, a generated passphrase).

use std::io;
use std::path::Path;

/// What a file written by [`write_replacing`] is written under before it
/// is renamed: its name and this.
pub const NEW_SUFFIX: &str = ".new";

/// Write `bytes` as `dir/name`, whole (not built).
pub fn write_replacing(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let _ = (dir, name, bytes);
    Err(io::Error::other("not built"))
}

/// Write `bytes` as a new file at `path` (not built).
pub fn write_new(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    let _ = (path, bytes, mode);
    Err(io::Error::other("not built"))
}
