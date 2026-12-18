//! What the programs do around the encryption's unlock (step f1 of
//! `docs/skyzfs-m4-encryption-daemon-plan.md`, "the plan" below; the
//! encryption note `docs/skyzfs-m4-encryption-design.md`, "the note",
//! §3.1 and §4.1). `skyzfs-crypt` has the primitives and `skynbd-format`
//! the superblock; this crate has what `skyzfsd`, `skyzfs-nodeb` and the
//! agent share before and around steps 3 to 5 of a start (the plan's Q1).
//!
//! # What is here
//!
//! - **The passphrase sources** (the plan's §1.1, [`Source`], [`read`]):
//!   a file (opened with `O_NOFOLLOW`, checked by `fstat` on the
//!   descriptor: a regular file of the effective user with no group or
//!   other bit), an environment variable, standard input, and the
//!   recovery key file. Each is read **once into a buffer whose capacity
//!   is fixed before the read** (a file's length from its `fstat` and
//!   one byte, standard input 4 KiB and one byte), on a page of its own
//!   ([`skyzfs_crypt::Secret`]); a read that would pass it is refused,
//!   never grown into. Then one trailing `\n` (and a `\r` before it) is
//!   stripped, and **only then** an empty passphrase is refused, before
//!   any lock, read of a superblock or request.
//! - **The node's KDF lock** (the plan's §1.2, the note's Q5,
//!   [`acquire`]): an exclusive `flock` on `kdf.lock` in a directory of
//!   the effective user's with mode 0700, the file 0600 and opened with
//!   `O_NOFOLLOW`; a link, another owner or a group or other bit is
//!   refused; the holder writes who it is into the file, and a waiter
//!   names it after 5 s and is refused at its limit; a directory that
//!   cannot be made runs the KDF unlocked, with a warning.
//! - **The unlock** (the plan's §1.2, the note's §3.1, [`Opening`]): the
//!   slot choice ([`slot_choice`]: `--slot N`, the recovery key file's
//!   position, or each slot in position order), the superblock parsed
//!   before the lock, steps 3 to 5 under the lock, the passphrase cleared
//!   and the lock released before it returns. Every failure of steps 3
//!   to 5 is one error with one message and exit status 19
//!   ([`exit::DOES_NOT_OPEN`]); a KDF that could not run is not.
//! - **The recovery key file** (the plan's §1.6, Q4, [`RecoveryFile`]):
//!   `skyzfs-recovery 1`, a versioned text file of six lines, made with
//!   `O_EXCL` and mode 0400; and the generated passphrases, 52 base32
//!   characters of 32 random bytes ([`generate_passphrase`]).
//! - **Files written whole** ([`write_replacing`] for `sb.copy` and
//!   `refs.mark`, as `remote` is; [`write_new`] for files made once).
//! - **Not dumpable** (the plan's §1.5, [`not_dumpable`]):
//!   `PR_SET_DUMPABLE` 0, first in every command that reads a passphrase.
//!
//! Exit statuses are [`exit`]'s: 2 for a source, the lock or a slot
//! choice refused, 19 for "does not open", 1 for a KDF that could not run.
//!
//! On a system that is not Unix the file sources and the lock are not
//! built (a file source is refused, the KDF runs unlocked with a
//! warning) and the process stays dumpable: native clients there are a
//! later milestone's.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod dumpable;
mod files;
mod lock;
mod plant;
mod recovery;
mod source;
mod unlock;

pub use dumpable::{is_dumpable, not_dumpable};
pub use files::{write_new, write_replacing, NEW_SUFFIX};
pub use lock::{
    acquire, HeldLock, Holder, Lock, LockConfig, LockError, DEFAULT_LOCK_DIR, DEFAULT_WAIT_S,
    LOCK_FILE, SAY_AFTER, WAIT_S_MAX, WAIT_S_MIN,
};
pub use recovery::{
    generate_passphrase, is_generated, RecoveryFile, GENERATED_LEN, RECOVERY_FIRST_LINE,
};
pub use source::{read, Source, SourceError, Unlocking, PASSPHRASE_MAX};
pub use unlock::{slot_choice, Opening, UnlockError, Unlocked};

/// The exit statuses this crate's errors map to, shared by `skyzfsd`,
/// `skyzfs-nodeb` and the agent (the plan's §1.2 and §6.3).
pub mod exit {
    /// A store error, or a KDF that could not run.
    pub const ERROR: u8 = 1;
    /// A usage error: a source refused, an empty passphrase, the lock
    /// refused, `--slot` and the recovery key file disagreeing.
    pub const USAGE: u8 = 2;
    /// "The passphrase does not open this volume, or its header is
    /// damaged": every failure of steps 3 to 5 (the plan's Q7).
    pub const DOES_NOT_OPEN: u8 = 19;
}

#[cfg(test)]
mod tests;
