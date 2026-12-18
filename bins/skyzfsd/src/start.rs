//! The start of `serve` before its memory is locked (M4.5f step f2:
//! `docs/skyzfs-m4-encryption-daemon-plan.md`, "the plan", §1.4 steps 1
//! to 6; the encryption note `docs/skyzfs-m4-encryption-design.md` §5,
//! B1).
//!
//! # The order
//!
//! 1. **Not dumpable** (`PR_SET_DUMPABLE` 0, the plan's §1.5), for every
//!    serve, encrypted or not; then the volume file's quick look.
//! 2. **`remote`** read (version 1 or 2, [`crate::remote`]): read once,
//!    here, and handed to the rest of the serve. A volume that has none,
//!    or whose `remote` names no encryption, skips steps 3 and 4: it is
//!    refused a passphrase source and an `sb.copy` beside it (a `remote`
//!    of version 1 for an encrypted volume), and is served as before.
//! 3. **The passphrase** from its one source (`skyzfs_keys::read`); an
//!    encrypted volume with none given is refused (exit 2) before
//!    anything else is read.
//! 4. **`sb.copy`** ([`SB_COPY`]) read from the volume's directory, and
//!    steps 3 to 5 of the note run on it under the node's KDF lock with
//!    `--slot` and the expectation `remote` pins
//!    (`skyzfs_keys::Opening`): the passphrase is cleared and the lock
//!    released before it returns. Only then is any field acted on: the
//!    suite and F must be `remote`'s, and the size the volume file's.
//!    With no `sb.copy`, `sb/0` is read from object storage within
//!    [`PLACE_LIMIT`](crate::upload::PLACE_LIMIT), unlocked the same way
//!    and written as `sb.copy`; where storage does not answer or holds
//!    none, there is no key and no KDF may run later: the serve is
//!    refused (exit 1), or, with `--serve-without-upload`, served with
//!    no upload (the plan's Q6; a `cache` volume, which reads its absent
//!    blocks with the key, is refused all the same).
//! 5. (`refs.mark`: step f4.)
//! 6. **`lock_all_memory`**: nothing after it runs a KDF.
//!
//! Every failure of steps 3 to 5 of the note is exit 19 with one
//! message ([`Exit::DoesNotOpen`]); a source, a slot choice or the lock
//! refused is exit 2; a KDF that could not run, exit 1.
//!
//! Nothing here says the passphrase, its length, the key or a slot's
//! check or wrapped key (the plan's D-T9).
//!
//! The steps that touch the process or object storage are [`Steps`],
//! which `serve` gives as itself and a test as a record of the order.

use std::io;
use std::sync::Arc;

use skynbd_format::VerifiedSuperblock;
use skyzfs_crypt::{Kdf, LineageKey};

use crate::cli::{Exit, Serve};
use crate::remote::Remote;

/// The copy of the volume's superblock (SSUP v3) as node A last wrote
/// or verified it, in the volume's directory (the plan's §1.3).
pub const SB_COPY: &str = "sb.copy";

/// A step of the start, in the order the plan's §1.4 gives (D-T5
/// records it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Step 1: `PR_SET_DUMPABLE` 0.
    NotDumpable,
    /// Step 2: `remote` read.
    Remote,
    /// Step 3: the passphrase read.
    Passphrase,
    /// Step 4: `sb.copy` read from the directory.
    SbCopy,
    /// Step 4 with no `sb.copy`: `sb/0` asked of object storage.
    SbAsked,
    /// Steps 3 to 5 of the note held: the passphrase cleared, the KDF
    /// lock released.
    Unlocked,
    /// `sb/0` written as `sb.copy`.
    SbCopyWritten,
    /// Step 6: memory locked.
    MemoryLocked,
}

/// What the start does to the process and asks of object storage:
/// `serve`'s own, or a test's record.
pub trait Steps {
    /// `PR_SET_DUMPABLE` 0.
    fn not_dumpable(&mut self) -> io::Result<()>;
    /// `sb/0` of the volume `remote` names, within the place's limit:
    /// `Ok(None)` where storage answers that there is none, `Err` where
    /// it does not answer.
    fn superblock(&mut self, remote: &Remote) -> Result<Option<Vec<u8>>, String>;
    /// `mlockall`.
    fn lock_all_memory(&mut self) -> io::Result<()>;
    /// A step done.
    fn done(&mut self, step: Step);
    /// A line for standard error.
    fn say(&mut self, line: &str);
}

/// What the start found of the volume's key.
#[derive(Debug)]
pub enum Key {
    /// A plain volume, or one with no place in object storage.
    Plain,
    /// An encrypted volume, unlocked.
    Unlocked {
        /// The volume key with its context, for the uploads and the
        /// fetcher (step f3).
        key: Arc<LineageKey>,
        /// `sb.copy` as verified, for step 8 (step f3).
        superblock: Box<VerifiedSuperblock>,
        /// The KDF ran without the node's lock (`kdf_unlocked`, in the
        /// status from step f3).
        kdf_unlocked: bool,
    },
    /// An encrypted volume whose key could not be had (no `sb.copy`, and
    /// object storage did not give `sb/0`), served with no upload under
    /// `--serve-without-upload`.
    Unavailable,
}

/// What the start read before memory was locked.
#[derive(Debug)]
pub struct Started {
    /// The volume's place in object storage, read once.
    pub remote: Option<Remote>,
    /// Its key.
    pub key: Key,
}

/// A start refused: the exit status and what to say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    /// The exit status.
    pub exit: Exit,
    /// Why, in words.
    pub why: String,
}

/// Steps 1 to 6 of `serve`'s start (the module's docs), with `kdf` for
/// the unlock: `skyzfs_crypt::Argon2id`, or a test's stub. Not built.
pub fn prepare(serve: &Serve, steps: &mut dyn Steps, kdf: &dyn Kdf) -> Result<Started, Refused> {
    use plant::{planted, Plant};
    let _ = (serve, steps, kdf);
    let _ = [
        Plant::ActBeforeMac,
        Plant::TrustBucketScheme,
        Plant::SecretInLog,
        Plant::KdfAfterLock,
    ]
    .map(planted);
    Err(Refused {
        exit: Exit::Error,
        why: "the start of serve (M4.5f step f2): not built".into(),
    })
}

/// The plants of step f2 (the plan's §5.2), each caught by a named test
/// (`tests::plants`). Only a test build of this crate can set one, for
/// the thread it runs on; in any other build [`planted`] is `false`.
pub(crate) mod plant {
    /// A plant of step f2, by the plan's number and name.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Plant {
        /// P5 `act-before-mac` (the daemon's half): `serve` takes
        /// `sb.copy`'s size before its MAC. Caught by D-T5.
        ActBeforeMac,
        /// P8 `trust-bucket-scheme` (the daemon's half): the expectation
        /// taken from the superblock, not `remote` (so none is checked).
        /// Caught by D-T7.
        TrustBucketScheme,
        /// P29 `secret-in-log`: the passphrase's length said. Caught by
        /// D-T9.
        SecretInLog,
        /// P-D3 `kdf-after-lock`: `serve` locks memory before its KDF.
        /// Caught by D-T5.
        KdfAfterLock,
    }

    #[cfg(test)]
    thread_local! {
        static PLANTED: std::cell::Cell<Option<Plant>> = const { std::cell::Cell::new(None) };
    }

    /// Whether `plant` is set on this thread.
    #[cfg(test)]
    pub(crate) fn planted(plant: Plant) -> bool {
        PLANTED.with(|p| p.get() == Some(plant))
    }

    /// Whether `plant` is set: never, outside this crate's tests.
    #[cfg(not(test))]
    #[inline(always)]
    pub(crate) const fn planted(_: Plant) -> bool {
        false
    }

    /// `plant` set on this thread until the guard is dropped.
    #[cfg(test)]
    pub(crate) fn plant(plant: Plant) -> Planted {
        PLANTED.with(|p| p.set(Some(plant)));
        Planted
    }

    /// A plant set; unset on drop.
    #[cfg(test)]
    pub(crate) struct Planted;

    #[cfg(test)]
    impl Drop for Planted {
        fn drop(&mut self) {
            PLANTED.with(|p| p.set(None));
        }
    }
}

#[cfg(test)]
mod tests;
