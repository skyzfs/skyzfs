//! NOT BUILT (step f1, first commit): the bodies below say "not built".
//!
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
        Source::Stdin => read_stdin_from(|_| Ok(0)),
        Source::Recovery(path) => {
            crate::recovery::read_as(path, effective_user()).map(|(_, unlocking)| unlocking)
        }
    }
}

fn not_built() -> SourceError {
    SourceError::Io {
        what: "a passphrase source".into(),
        why: "not built".into(),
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
    let _ = (
        path,
        user,
        planted(Plant::PassphraseVecGrows),
        planted(Plant::EmptyBeforeStrip),
    );
    Err(not_built())
}

/// The bytes of the file at `path`, at most `limit`.
pub(crate) fn read_checked(path: &Path, user: u32, limit: usize) -> Result<Secret, SourceError> {
    let _ = (path, user, limit);
    #[cfg(test)]
    crate::tests::hooks::after_fstat(path);
    Err(not_built())
}

/// Standard input as `read` gives it: at most [`PASSPHRASE_MAX`] bytes.
pub(crate) fn read_stdin_from(
    read: impl FnMut(&mut [u8]) -> io::Result<usize>,
) -> Result<Unlocking, SourceError> {
    let _ = read;
    Err(not_built())
}

/// An environment variable's value, `value` as `var_os` gave it.
pub(crate) fn read_env(name: &OsStr, value: Option<OsString>) -> Result<Unlocking, SourceError> {
    let _ = (name, value.map(|v| Zeroizing::new(v.into_encoded_bytes())));
    seen(&Secret::with_capacity(0));
    Err(not_built())
}

/// Record, in a test build, the buffer a source is read into (D-T1).
fn seen(buf: &Secret) {
    #[cfg(test)]
    crate::tests::hooks::seen(buf.as_bytes().as_ptr() as usize, buf.capacity());
    #[cfg(not(test))]
    let _ = buf;
}
