//! Files written whole (the plan's §1.3, §1.6): a file that replaces its
//! last version only once the new one is on the disk (`sb.copy`,
//! `refs.mark`, as `remote` is), and a file made once that never
//! replaces anything (the recovery key file, a generated passphrase).

use std::fs::File;
use std::io::{self, Write};
use std::path::Path;

/// What a file written by [`write_replacing`] is written under before it
/// is renamed: its name and this.
pub const NEW_SUFFIX: &str = ".new";

/// Write `bytes` as `dir/name`: whole into `dir/name.new` (made, or
/// emptied, mode 0600, not through a link), synced, renamed over
/// `dir/name`, and `dir` synced. A crash leaves `dir/name` as it was or
/// as it is now, never a part of either.
pub fn write_replacing(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let new = dir.join(format!("{name}{NEW_SUFFIX}"));
    {
        let mut file = open(&new, false, 0o600)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    std::fs::rename(&new, dir.join(name))?;
    sync_dir(dir)
}

/// Write `bytes` as a new file at `path` (`O_EXCL`: a file, a link or
/// anything else there is an error), with permission bits `mode`, synced
/// with its directory. A write that fails removes the file it made.
pub fn write_new(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    let mut file = open(path, true, mode)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(e) = written {
        let _ = std::fs::remove_file(path);
        return Err(e);
    }
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    sync_dir(dir)
}

/// `path` opened to write: made new (`O_EXCL`) where `new`, else made
/// or emptied; never through a link; mode `mode` where it is made.
fn open(path: &Path, new: bool, mode: u32) -> io::Result<File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true);
    if new {
        opts.create_new(true);
    } else {
        opts.create(true).truncate(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(mode).custom_flags(
            (rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::CLOEXEC).bits() as i32,
        );
    }
    #[cfg(not(unix))]
    let _ = mode;
    opts.open(path)
}

/// `dir` synced, so that a rename or a new name in it is on the disk.
fn sync_dir(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        File::open(dir)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        Ok(())
    }
}
