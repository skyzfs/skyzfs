//! The node's KDF lock (the plan's §1.2, the note's Q5): one KDF at a
//! time on a node, so that N starts take N KDFs' time and one KDF's
//! memory. An exclusive `flock` on [`LOCK_FILE`] in the lock directory
//! ([`DEFAULT_LOCK_DIR`], or `--kdf-lock-dir`), held around a whole
//! unlock attempt (every slot tried) and the freeing of the KDF's memory.
//!
//! **Who can hold it** (the note's Q5, the delta review's item 4):
//! `flock` works on a descriptor opened read-only, so a lock file anyone
//! can open lets anyone block every encrypted start. So the directory is
//! made 0700 where missing, the file opened with `O_NOFOLLOW` and made
//! 0600, and a directory or file of another owner, with a group or other
//! bit, or a link, is refused (exit 2, saying which): there the lock
//! would be someone else's. A directory that cannot be made (not root, a
//! read-only `/run`) runs the KDF **unlocked**, with a warning: the lock
//! bounds a node's memory and keeps nothing secret.
//!
//! The holder writes its pid, command and volume into the file; a waiter
//! says after [`SAY_AFTER`] who holds it, and is refused at its limit
//! (`--kdf-lock-wait-s`, [`WAIT_S_MIN`] to [`WAIT_S_MAX`], default
//! [`DEFAULT_WAIT_S`]) naming the holder. A process that dies drops the
//! lock with its descriptor.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::exit;
#[cfg(unix)]
use crate::plant::{planted, Plant};

/// The node's lock directory by default (the note's Q5): a run directory
/// of its own, not the daemon's `/run/skyzfsd` (the plan's §7 item 10).
pub const DEFAULT_LOCK_DIR: &str = "/run/skyzfs";

/// The lock file's name in its directory.
pub const LOCK_FILE: &str = "kdf.lock";

/// `--kdf-lock-wait-s` by default: several ceiling attempts of eight
/// slots in a row (the note's Q5).
pub const DEFAULT_WAIT_S: u64 = 300;

/// The least `--kdf-lock-wait-s`.
pub const WAIT_S_MIN: u64 = 1;

/// The most `--kdf-lock-wait-s`.
pub const WAIT_S_MAX: u64 = 3600;

/// How long a waiter waits before it says who holds the lock.
pub const SAY_AFTER: Duration = Duration::from_secs(5);

/// How often a waiter tries the lock again.
#[cfg(unix)]
const POLL: Duration = Duration::from_millis(20);

/// The most bytes of the holder's record a waiter reads.
#[cfg(unix)]
const RECORD_MAX: usize = 512;

/// Where the lock is and how long a waiter waits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockConfig {
    /// The lock directory.
    pub dir: PathBuf,
    /// How long a waiter waits before it is refused.
    pub wait: Duration,
    /// How long a waiter waits before it says who holds the lock.
    pub say_after: Duration,
}

impl Default for LockConfig {
    fn default() -> LockConfig {
        LockConfig {
            dir: PathBuf::from(DEFAULT_LOCK_DIR),
            wait: Duration::from_secs(DEFAULT_WAIT_S),
            say_after: SAY_AFTER,
        }
    }
}

impl LockConfig {
    /// `--kdf-lock-dir` (or the default) and `--kdf-lock-wait-s` (or the
    /// default), the wait refused outside [`WAIT_S_MIN`] to
    /// [`WAIT_S_MAX`].
    pub fn new(dir: Option<PathBuf>, wait_s: Option<u64>) -> Result<LockConfig, LockError> {
        let wait_s = wait_s.unwrap_or(DEFAULT_WAIT_S);
        if !(WAIT_S_MIN..=WAIT_S_MAX).contains(&wait_s) {
            return Err(LockError::Wait(wait_s));
        }
        Ok(LockConfig {
            dir: dir.unwrap_or_else(|| PathBuf::from(DEFAULT_LOCK_DIR)),
            wait: Duration::from_secs(wait_s),
            say_after: SAY_AFTER,
        })
    }

    /// The lock file's path.
    pub fn file(&self) -> PathBuf {
        self.dir.join(LOCK_FILE)
    }
}

/// Who takes the lock, written into the file for a waiter to name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Holder<'a> {
    /// The command (`serve`, `clone`, `skyzfs-nodeb get`, ...).
    pub command: &'a str,
    /// The volume's name, or its id.
    pub volume: &'a str,
}

/// The lock taken, or the KDF to run without it.
#[derive(Debug)]
pub enum Lock {
    /// Held until dropped.
    Held(HeldLock),
    /// No directory could be made: the KDF runs unlocked (`serve` sets
    /// `kdf_unlocked`). `why` is the warning to print.
    Unlocked {
        /// The warning: the directory and why it could not be made.
        why: String,
    },
}

impl Lock {
    /// Whether the KDF runs without the node's lock.
    pub fn unlocked(&self) -> bool {
        matches!(self, Lock::Unlocked { .. })
    }
}

/// The lock held: released when dropped (its record cleared first).
#[derive(Debug)]
pub struct HeldLock {
    #[cfg(unix)]
    file: std::fs::File,
    path: PathBuf,
}

impl HeldLock {
    /// The lock file's path.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for HeldLock {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            let _ = self.file.set_len(0);
        }
    }
}

/// The lock refused (exit 2, [`LockError::exit_status`]).
#[derive(Debug, thiserror::Error)]
pub enum LockError {
    /// The directory is a link.
    #[error("{}: the KDF lock's directory is a link; it must be a directory of this process's user, mode 0700", .path.display())]
    DirLink {
        /// The directory.
        path: PathBuf,
    },
    /// The directory is not a directory.
    #[error("{}: the KDF lock's directory is not a directory", .path.display())]
    DirNotDir {
        /// The directory.
        path: PathBuf,
    },
    /// The directory is another user's.
    #[error("{}: the KDF lock's directory is owned by uid {owner}, not by this process's user (uid {user})", .path.display())]
    DirOwner {
        /// The directory.
        path: PathBuf,
        /// Its owner.
        owner: u32,
        /// The effective user.
        user: u32,
    },
    /// The directory has a group or other bit.
    #[error("{}: the KDF lock's directory has mode {mode:o}, which gives its group or others access; it must be 0700", .path.display())]
    DirMode {
        /// The directory.
        path: PathBuf,
        /// Its permission bits.
        mode: u32,
    },
    /// The lock file is a link.
    #[error("{}: the KDF lock file is a link; it must be a file of this process's user, mode 0600", .path.display())]
    FileLink {
        /// The file.
        path: PathBuf,
    },
    /// The lock file is not a regular file.
    #[error("{}: the KDF lock file is not a regular file", .path.display())]
    FileNotRegular {
        /// The file.
        path: PathBuf,
    },
    /// The lock file is another user's.
    #[error("{}: the KDF lock file is owned by uid {owner}, not by this process's user (uid {user})", .path.display())]
    FileOwner {
        /// The file.
        path: PathBuf,
        /// Its owner.
        owner: u32,
        /// The effective user.
        user: u32,
    },
    /// The lock file has a group or other bit.
    #[error("{}: the KDF lock file has mode {mode:o}, which gives its group or others access; it must be 0600", .path.display())]
    FileMode {
        /// The file.
        path: PathBuf,
        /// Its permission bits.
        mode: u32,
    },
    /// Another process held the lock for the whole wait.
    #[error("{}: the KDF lock is held by {holder}; waited {waited_s} s (--kdf-lock-wait-s)", .path.display())]
    TimedOut {
        /// The file.
        path: PathBuf,
        /// What the holder wrote into it.
        holder: String,
        /// How long this process waited.
        waited_s: u64,
    },
    /// `--kdf-lock-wait-s` out of its bounds.
    #[error("--kdf-lock-wait-s {0}: must be {WAIT_S_MIN} to {WAIT_S_MAX}")]
    Wait(u64),
    /// The directory or the file could not be opened, checked or locked.
    #[error("{}: {why}", .path.display())]
    Io {
        /// The directory or the file.
        path: PathBuf,
        /// The error.
        why: String,
    },
}

impl LockError {
    /// Its exit status: 2 ([`exit::USAGE`]).
    pub fn exit_status(&self) -> u8 {
        exit::USAGE
    }
}

/// Take the node's KDF lock for `holder`, as the module's docs say.
/// `say` is given the waiter's line, once, after [`LockConfig::say_after`].
pub fn acquire(
    cfg: &LockConfig,
    holder: &Holder<'_>,
    say: &mut dyn FnMut(&str),
) -> Result<Lock, LockError> {
    acquire_as(cfg, holder, say, crate::source::effective_user())
}

/// [`acquire`] with `user` as the owner the directory and file must have.
#[cfg(unix)]
pub(crate) fn acquire_as(
    cfg: &LockConfig,
    holder: &Holder<'_>,
    say: &mut dyn FnMut(&str),
    user: u32,
) -> Result<Lock, LockError> {
    use rustix::fs::{FlockOperation, Mode, OFlags};
    use rustix::io::Errno;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};

    let dir = &cfg.dir;
    let io = |path: &Path, e: std::io::Error| LockError::Io {
        path: path.to_owned(),
        why: e.to_string(),
    };
    match std::fs::symlink_metadata(dir) {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            match std::fs::DirBuilder::new().mode(0o700).create(dir) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => {
                    return Ok(Lock::Unlocked {
                        why: format!(
                            "{}: the KDF lock's directory cannot be made ({e}); the KDF runs without the node's lock",
                            dir.display()
                        ),
                    })
                }
            }
        }
        Err(e) => return Err(io(dir, e)),
    }
    let meta = std::fs::symlink_metadata(dir).map_err(|e| io(dir, e))?;
    if meta.file_type().is_symlink() {
        return Err(LockError::DirLink { path: dir.clone() });
    }
    if !meta.is_dir() {
        return Err(LockError::DirNotDir { path: dir.clone() });
    }
    let dir_flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let dir_fd = match rustix::fs::open(dir, dir_flags, Mode::empty()) {
        Ok(fd) => fd,
        Err(Errno::LOOP) => return Err(LockError::DirLink { path: dir.clone() }),
        Err(Errno::NOTDIR) => return Err(LockError::DirNotDir { path: dir.clone() }),
        Err(e) => return Err(io(dir, e.into())),
    };
    let dir_stat = rustix::fs::fstat(&dir_fd).map_err(|e| io(dir, e.into()))?;
    if dir_stat.st_uid != user {
        return Err(LockError::DirOwner {
            path: dir.clone(),
            owner: dir_stat.st_uid,
            user,
        });
    }
    if dir_stat.st_mode & 0o077 != 0 {
        return Err(LockError::DirMode {
            path: dir.clone(),
            mode: dir_stat.st_mode & 0o7777,
        });
    }

    let path = cfg.file();
    let planted_open = planted(Plant::KdfLockOpen);
    let mut flags = OFlags::RDWR | OFlags::CREATE | OFlags::CLOEXEC | OFlags::NONBLOCK;
    if !planted_open {
        flags |= OFlags::NOFOLLOW;
    }
    let mode = if planted_open { 0o644 } else { 0o600 };
    let fd = match rustix::fs::openat(&dir_fd, LOCK_FILE, flags, Mode::from_raw_mode(mode)) {
        Ok(fd) => fd,
        Err(Errno::LOOP) => return Err(LockError::FileLink { path }),
        Err(e) => return Err(io(&path, e.into())),
    };
    if planted_open {
        rustix::fs::fchmod(&fd, Mode::from_raw_mode(0o644)).map_err(|e| io(&path, e.into()))?;
    }
    let file = std::fs::File::from(fd);
    let meta = file.metadata().map_err(|e| io(&path, e))?;
    if !meta.file_type().is_file() {
        return Err(LockError::FileNotRegular { path });
    }
    if meta.uid() != user {
        return Err(LockError::FileOwner {
            path,
            owner: meta.uid(),
            user,
        });
    }
    if meta.mode() & 0o077 != 0 && !planted_open {
        return Err(LockError::FileMode {
            path,
            mode: meta.mode() & 0o7777,
        });
    }

    let start = std::time::Instant::now();
    let mut said = false;
    loop {
        match rustix::fs::flock(&file, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => break,
            Err(Errno::WOULDBLOCK) | Err(Errno::INTR) => {}
            Err(e) => return Err(io(&path, e.into())),
        }
        let waited = start.elapsed();
        if waited >= cfg.wait {
            return Err(LockError::TimedOut {
                holder: holder_of(&file),
                path,
                waited_s: waited.as_secs(),
            });
        }
        if !said && waited >= cfg.say_after {
            said = true;
            say(&format!(
                "{}: waiting for the KDF lock, held by {}",
                path.display(),
                holder_of(&file)
            ));
        }
        std::thread::sleep(POLL);
    }
    let record = format!(
        "pid {} command {} volume {}\n",
        std::process::id(),
        holder.command,
        holder.volume
    );
    let written = file
        .set_len(0)
        .and_then(|()| rustix::io::pwrite(&file, record.as_bytes(), 0).map_err(Into::into));
    if let Err(e) = written {
        return Err(io(&path, e));
    }
    Ok(Lock::Held(HeldLock { file, path }))
}

/// Not built where there is no `flock` and no Unix owner and mode: the
/// KDF runs unlocked, with the warning.
#[cfg(not(unix))]
pub(crate) fn acquire_as(
    cfg: &LockConfig,
    _: &Holder<'_>,
    _: &mut dyn FnMut(&str),
    _: u32,
) -> Result<Lock, LockError> {
    Ok(Lock::Unlocked {
        why: format!(
            "{}: the KDF lock is not built on this system; the KDF runs without the node's lock",
            cfg.dir.display()
        ),
    })
}

/// What the holder wrote into the lock file, for a waiter to name it.
#[cfg(unix)]
fn holder_of(file: &std::fs::File) -> String {
    let mut buf = [0u8; RECORD_MAX];
    let n = rustix::io::pread(file, &mut buf, 0).unwrap_or(0);
    let text = String::from_utf8_lossy(&buf[..n]);
    match text.lines().next().map(str::trim) {
        Some(line) if !line.is_empty() => line.to_owned(),
        _ => "a process that has not written its name".to_owned(),
    }
}
