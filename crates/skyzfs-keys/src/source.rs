//! The passphrase sources (the plan's §1.1, the note's §4.1): each read
//! once into a buffer whose capacity is fixed before the read, the
//! trailing newline stripped, and only then the empty check.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};

use skyzfs_crypt::{Passphrase, Secret, SlotPosition};
use zeroize::Zeroizing;

use crate::exit;
use crate::plant::{planted, Plant};

/// The most bytes a passphrase source may hold, its newline included: a
/// file's length, standard input, an environment variable's value.
pub const PASSPHRASE_MAX: usize = 4096;

/// Where a passphrase comes from. Never a value on the command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// `--passphrase-file PATH`: a regular file of the effective user,
    /// with no group or other permission bit, opened as itself (not
    /// through a link).
    File(PathBuf),
    /// `--passphrase-env NAME`: the variable's value. Weak (the note's
    /// Q4): `/proc/<pid>/environ` keeps it; a caller removes `NAME` from
    /// every child's environment ([`Source::env_name`]).
    Env(OsString),
    /// `--passphrase-stdin`: standard input, read to its end.
    Stdin,
    /// `--recovery-key-file PATH`: the recovery key file's passphrase
    /// line, and its position (the plan's §1.2, §1.6).
    Recovery(PathBuf),
}

impl Source {
    /// The variable an [`Source::Env`] names, for a caller to remove from
    /// its children's environment.
    pub fn env_name(&self) -> Option<&OsStr> {
        match self {
            Source::Env(name) => Some(name),
            _ => None,
        }
    }
}

/// A passphrase as read, with the position its source names (the
/// recovery key file's), if any. Its `Debug` shows nothing of the
/// passphrase.
pub struct Unlocking {
    passphrase: Passphrase,
    position: Option<SlotPosition>,
}

impl Unlocking {
    /// A passphrase, and the position its source names. For a caller that
    /// has its passphrase from elsewhere (a test, the agent's pipe); the
    /// sources here are [`read`].
    pub fn new(passphrase: Passphrase, position: Option<SlotPosition>) -> Unlocking {
        Unlocking {
            passphrase,
            position,
        }
    }

    /// The passphrase.
    pub fn passphrase(&self) -> &Passphrase {
        &self.passphrase
    }

    /// The position the source names: the recovery key file's.
    pub fn position(&self) -> Option<SlotPosition> {
        self.position
    }
}

impl std::fmt::Debug for Unlocking {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Unlocking")
            .field("position", &self.position)
            .finish_non_exhaustive()
    }
}

/// A source refused (exit 2, [`SourceError::exit_status`]). No message
/// says anything of the passphrase, not its length.
#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    /// The path names a link: a passphrase file is opened as itself.
    #[error("{}: a link; a passphrase or recovery key file is opened as itself, not through a link", .path.display())]
    Link {
        /// The path given.
        path: PathBuf,
    },
    /// Not a regular file.
    #[error("{}: not a regular file", .path.display())]
    NotRegular {
        /// The path given.
        path: PathBuf,
    },
    /// Of another owner than the effective user.
    #[error("{}: owned by uid {owner}, not by this process's user (uid {user})", .path.display())]
    Owner {
        /// The path given.
        path: PathBuf,
        /// The file's owner.
        owner: u32,
        /// The effective user.
        user: u32,
    },
    /// A group or other permission bit.
    #[error("{}: mode {mode:o} gives its group or others access; it must be readable by its owner only (chmod 600)", .path.display())]
    Mode {
        /// The path given.
        path: PathBuf,
        /// The file's permission bits.
        mode: u32,
    },
    /// More than the source may hold.
    #[error("{what}: more than {limit} bytes")]
    TooLong {
        /// The source.
        what: String,
        /// Its limit.
        limit: usize,
    },
    /// The file grew between its `fstat` and the end of its read.
    #[error("{}: the file grew while it was read", .path.display())]
    Grew {
        /// The path given.
        path: PathBuf,
    },
    /// The variable is not set.
    #[error("the environment variable {name} is not set")]
    NoVariable {
        /// Its name.
        name: String,
    },
    /// Empty once its trailing newline is stripped.
    #[error("the passphrase is empty")]
    Empty,
    /// Not a recovery key file this build reads.
    #[error("{}: not a recovery key file: {why}", .path.display())]
    Recovery {
        /// The path given.
        path: PathBuf,
        /// What is wrong with it.
        why: String,
    },
    /// The source could not be opened or read.
    #[error("{what}: {why}")]
    Io {
        /// The source.
        what: String,
        /// The error.
        why: String,
    },
    /// Not built on this system (a file source where there is no Unix
    /// owner and mode to check).
    #[error("{0}: not built on this system")]
    Unsupported(&'static str),
}

impl SourceError {
    /// Its exit status: 2, a usage error ([`exit::USAGE`]).
    pub fn exit_status(&self) -> u8 {
        exit::USAGE
    }
}

/// The passphrase `source` gives, read once (the module's docs): the
/// source's own checks, the read, the strip of one trailing newline, then
/// the empty check. Nothing else is opened, read or locked.
pub fn read(source: &Source) -> Result<Unlocking, SourceError> {
    match source {
        Source::File(path) => read_file(path, effective_user()),
        Source::Env(name) => read_env(name, std::env::var_os(name)),
        Source::Stdin => read_stdin(),
        Source::Recovery(path) => {
            crate::recovery::read_as(path, effective_user()).map(|(_, unlocking)| unlocking)
        }
    }
}

/// The effective user's id (0 where there is none to check).
pub(crate) fn effective_user() -> u32 {
    #[cfg(unix)]
    {
        rustix::process::geteuid().as_raw()
    }
    #[cfg(not(unix))]
    {
        0
    }
}

/// A file source, checked against `user` as its owner.
pub(crate) fn read_file(path: &Path, user: u32) -> Result<Unlocking, SourceError> {
    let bytes = read_checked(path, user, PASSPHRASE_MAX)?;
    let passphrase = finish(bytes)?;
    Ok(Unlocking::new(passphrase, None))
}

/// The bytes of the file at `path`, at most `limit`: opened with
/// `O_NOFOLLOW`, its type, owner and mode checked by `fstat` on the
/// descriptor, its length from the same `fstat`, then read once into a
/// buffer of that length and one byte.
#[cfg(unix)]
pub(crate) fn read_checked(path: &Path, user: u32, limit: usize) -> Result<Secret, SourceError> {
    use rustix::fs::{Mode, OFlags};
    use std::os::unix::fs::MetadataExt;

    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
    let fd = match rustix::fs::open(path, flags, Mode::empty()) {
        Ok(fd) => fd,
        Err(rustix::io::Errno::LOOP) => {
            return Err(SourceError::Link {
                path: path.to_owned(),
            })
        }
        Err(e) => return Err(io_error(path, e.into())),
    };
    let file = std::fs::File::from(fd);
    let meta = file.metadata().map_err(|e| io_error(path, e))?;
    if !meta.file_type().is_file() {
        return Err(SourceError::NotRegular {
            path: path.to_owned(),
        });
    }
    if meta.uid() != user {
        return Err(SourceError::Owner {
            path: path.to_owned(),
            owner: meta.uid(),
            user,
        });
    }
    if meta.mode() & 0o077 != 0 {
        return Err(SourceError::Mode {
            path: path.to_owned(),
            mode: meta.mode() & 0o7777,
        });
    }
    let len = usize::try_from(meta.len()).unwrap_or(usize::MAX);
    if len > limit {
        return Err(SourceError::TooLong {
            what: path.display().to_string(),
            limit,
        });
    }
    #[cfg(test)]
    crate::tests::hooks::after_fstat(path);
    let mut file = file;
    fill(
        |buf| io::Read::read(&mut file, buf),
        len,
        || SourceError::Grew {
            path: path.to_owned(),
        },
        |e| io_error(path, e),
    )
}

/// Not built where there is no Unix owner and mode to check.
#[cfg(not(unix))]
pub(crate) fn read_checked(_: &Path, _: u32, _: usize) -> Result<Secret, SourceError> {
    Err(SourceError::Unsupported(
        "a passphrase or recovery key file",
    ))
}

#[cfg(unix)]
fn io_error(path: &Path, e: io::Error) -> SourceError {
    SourceError::Io {
        what: path.display().to_string(),
        why: e.to_string(),
    }
}

/// Standard input, read to its end from its descriptor (not through a
/// buffer of the standard library, which would keep a copy).
fn read_stdin() -> Result<Unlocking, SourceError> {
    #[cfg(unix)]
    let read = |buf: &mut [u8]| {
        use std::os::fd::AsFd;
        rustix::io::read(io::stdin().as_fd(), buf).map_err(io::Error::from)
    };
    #[cfg(not(unix))]
    let read = |buf: &mut [u8]| io::Read::read(&mut io::stdin(), buf);
    read_stdin_from(read)
}

/// Standard input as `read` gives it: at most [`PASSPHRASE_MAX`] bytes.
pub(crate) fn read_stdin_from(
    read: impl FnMut(&mut [u8]) -> io::Result<usize>,
) -> Result<Unlocking, SourceError> {
    let too_long = || SourceError::TooLong {
        what: "standard input".into(),
        limit: PASSPHRASE_MAX,
    };
    let bytes = fill(read, PASSPHRASE_MAX, too_long, |e| SourceError::Io {
        what: "standard input".into(),
        why: e.to_string(),
    })?;
    Ok(Unlocking::new(finish(bytes)?, None))
}

/// An environment variable's value, `value` as `var_os` gave it: copied
/// once into a buffer of its length, and the copy `var_os` made cleared.
pub(crate) fn read_env(name: &OsStr, value: Option<OsString>) -> Result<Unlocking, SourceError> {
    let Some(value) = value else {
        return Err(SourceError::NoVariable {
            name: name.to_string_lossy().into_owned(),
        });
    };
    let value = Zeroizing::new(value.into_encoded_bytes());
    if value.len() > PASSPHRASE_MAX {
        return Err(SourceError::TooLong {
            what: format!("the environment variable {}", name.to_string_lossy()),
            limit: PASSPHRASE_MAX,
        });
    }
    let mut bytes = Secret::with_capacity(value.len());
    seen(&bytes);
    bytes.spare_mut().copy_from_slice(&value);
    if !bytes.mark_filled(value.len()) {
        return Err(SourceError::Io {
            what: format!("the environment variable {}", name.to_string_lossy()),
            why: "a copy past its buffer".into(),
        });
    }
    seen(&bytes);
    Ok(Unlocking::new(finish(bytes)?, None))
}

/// Read with `read` until its end into one buffer of `limit` bytes and
/// one, made before the first read and never grown: a read that fills
/// the last byte is `over()`.
fn fill(
    mut read: impl FnMut(&mut [u8]) -> io::Result<usize>,
    limit: usize,
    over: impl FnOnce() -> SourceError,
    failed: impl Fn(io::Error) -> SourceError,
) -> Result<Secret, SourceError> {
    if planted(Plant::PassphraseVecGrows) {
        return fill_growing(read, limit, over, failed);
    }
    let mut buf = Secret::with_capacity(limit.saturating_add(1));
    seen(&buf);
    loop {
        let n = match read(buf.spare_mut()) {
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(failed(e)),
        };
        if n == 0 {
            break;
        }
        if !buf.mark_filled(n) {
            return Err(failed(io::Error::other("a read past its buffer")));
        }
        if buf.len() > limit {
            return Err(over());
        }
    }
    seen(&buf);
    Ok(buf)
}

/// P-D1 `passphrase-vec-grows`: the source read with `read_to_end` into a
/// `Vec` that grows as it reads.
fn fill_growing(
    mut read: impl FnMut(&mut [u8]) -> io::Result<usize>,
    limit: usize,
    over: impl FnOnce() -> SourceError,
    failed: impl Fn(io::Error) -> SourceError,
) -> Result<Secret, SourceError> {
    struct Reader<F>(F);
    impl<F: FnMut(&mut [u8]) -> io::Result<usize>> io::Read for Reader<F> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            (self.0)(buf)
        }
    }
    let mut v = Zeroizing::new(Vec::new());
    seen_at(v.as_ptr() as usize, v.capacity());
    io::Read::read_to_end(&mut Reader(&mut read), &mut v).map_err(failed)?;
    seen_at(v.as_ptr() as usize, v.capacity());
    if v.len() > limit {
        return Err(over());
    }
    Ok(Secret::from_slice(&v))
}

/// The passphrase that `bytes` holds: one trailing `\n` stripped, and a
/// `\r` before it; then refused if empty.
fn finish(mut bytes: Secret) -> Result<Passphrase, SourceError> {
    if planted(Plant::EmptyBeforeStrip) {
        if bytes.is_empty() {
            return Err(SourceError::Empty);
        }
        strip(&mut bytes);
        return Ok(Passphrase::from_secret(bytes));
    }
    strip(&mut bytes);
    if bytes.is_empty() {
        return Err(SourceError::Empty);
    }
    Ok(Passphrase::from_secret(bytes))
}

/// One trailing `\n` stripped, and a `\r` before it; nothing else.
fn strip(bytes: &mut Secret) {
    if bytes.as_bytes().last() == Some(&b'\n') {
        let mut len = bytes.len() - 1;
        if len > 0 && bytes.as_bytes()[len - 1] == b'\r' {
            len -= 1;
        }
        bytes.truncate(len);
    }
}

/// Record, in a test build, the buffer a source is read into (D-T1).
fn seen(buf: &Secret) {
    seen_at(buf.as_bytes().as_ptr() as usize, buf.capacity());
}

/// Record, in a test build, a buffer's address and capacity.
fn seen_at(at: usize, capacity: usize) {
    #[cfg(test)]
    crate::tests::hooks::seen(at, capacity);
    #[cfg(not(test))]
    let _ = (at, capacity);
}
