//! `skyzfsd key add`, `key remove`, `key change` and `key restore-header`
//! (M4.5f step f6, `docs/skyzfs-m4-encryption-daemon-plan.md` §1.7, "the
//! plan" below; the encryption note's §3.5 and §8).
//!
//! ```text
//! skyzfsd key add --dir DIR SOURCE [--slot N]
//!                 (--new-passphrase-file PATH | --new-recovery-key-file PATH)
//! skyzfsd key remove --dir DIR SOURCE [--slot N] --position N [--yes]
//! skyzfsd key change --dir DIR SOURCE [--slot N] --new-passphrase-file PATH
//! skyzfsd key restore-header --dir DIR --from FILE [--generation N] [SOURCE [--slot N]]
//! ```
//!
//! Each is a process of its own, never a serving daemon's (its memory is
//! locked, and it runs no KDF after its start), and each may run while the
//! volume is served: `sb/0` changes only by a conditional PUT, and `serve`'s
//! next start finds `sb/0` equal to the `sb.copy` written here (or, at its
//! step 8, a verified successor of its own `sb.copy`).
//!
//! # A slot change (`add`, `remove`, `change`)
//!
//! 1. **Not dumpable** (`PR_SET_DUMPABLE` 0), first.
//! 2. `remote` read: an encrypted volume's, else exit 2.
//! 3. The new passphrase read (`add` and `change`), before any KDF: an
//!    empty one is exit 2 with no KDF run; a recovery key file to be made
//!    where a file is already is exit 2.
//! 4. `sb.copy` opened with SOURCE, under the node's KDF lock, with the
//!    expectation `remote` pins (`serve`'s steps 3 to 5,
//!    [`crate::start::unlock_by`]): exit 19 for a passphrase that does
//!    not open it, before any request. A directory with no `sb.copy` is
//!    refused (exit 1): the volume's next serve writes it from `sb/0`, or
//!    `key restore-header` puts one back.
//! 5. `sb/0` read with its version: it must be `sb.copy`, or a successor
//!    the key verifies with the same expectation and a higher generation
//!    (written by another node's slot change); anything else is exit 1.
//! 6. The new superblock from it, at the byte level
//!    (`VerifiedSuperblock::change_slot`): every other position byte for
//!    byte, the generation raised by one. `add`: a new slot at the lowest
//!    empty position (none: exit 2), of `SlotParams::DEFAULT` with a fresh
//!    salt (`GENERATED` for a recovery key); `remove`: `--position N`
//!    emptied (an empty position, the last slot, and without `--yes` the
//!    slot SOURCE opened: exit 2); `change`: the slot SOURCE opened
//!    replaced in place by a slot of the new passphrase, of today's
//!    parameters and a fresh salt, never the old slot's.
//! 7. **The KCV compared before the PUT**: a new slot is opened again with
//!    its passphrase, under the same KDF lock, and the superblock must
//!    open with `remote`'s expectation (its MAC, its KCV and the
//!    expectation's); a removal's superblock is verified under the key.
//!    Anything else is exit 1, nothing written.
//! 8. `add --new-recovery-key-file`: the file written (`O_EXCL`, mode
//!    0400) with the new slot's position and the new superblock, before
//!    the PUT, so that a slot that lands always has its passphrase on
//!    disk; removed again where the PUT is known not to have landed.
//! 9. `sb/0` PUT with `IfMatch` of the version read: a concurrent change
//!    loses it (exit 1, nothing written: run again).
//! 10. `sb.copy` replaced, only after the PUT.
//!
//! # `restore-header`
//!
//! `sb/0` put back where it is missing or damaged (the note's §8): where
//! the directory has an `sb.copy`, that, and not the recovery key file
//! `--from` names (and it says so), as it is; from the recovery key file
//! otherwise, its superblock re-MACed at a generation one above the
//! highest known (the file's, `sb/0`'s where the key verifies it, and
//! `--generation N`), and `sb.copy` written after it. Either is opened
//! first, under the KDF lock with `remote`'s expectation, by SOURCE where
//! one is given and else by the recovery passphrase the file holds: exit
//! 19 for a file that does not open, or whose lineage, key id or KCV is
//! not `remote`'s. `IfNoneMatch` where `sb/0` is gone, `IfMatch` where it
//! is there. It prints the generation written and, from the file, that
//! the slots revert to those the file holds.
//!
//! Every command prints that a slot change revokes nothing (the note's
//! §3.5), and none says the passphrase, its length, the volume key or a
//! slot's check or wrapped key (the plan's D-T9).

use std::io;

use skynbd_store::Precondition;
use skyzfs_crypt::Kdf;

use crate::cli::KeyCommand;
use crate::commands::Output;
use crate::remote::Remote;

/// The line every key command prints (the note's §3.5).
pub const REVOKES_NOTHING: &str = "a slot change revokes nothing: whoever read an earlier sb/0 \
     and knows a passphrase that opened it keeps the volume key";

/// What a key command asks of object storage: `sb/0` and its version,
/// and a conditional PUT of it.
pub trait Storage {
    /// `sb/0` of the volume `remote` names, with its version (the ETag);
    /// `Ok(None)` where storage answers that there is none.
    fn superblock(&mut self, remote: &Remote) -> Result<Option<(Vec<u8>, String)>, String>;

    /// `sb/0` = `bytes` under `pre`.
    fn put(&mut self, remote: &Remote, bytes: &[u8], pre: Precondition) -> Result<(), PutError>;
}

/// A conditional PUT of `sb/0` that did not land.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PutError {
    /// Its condition failed: `sb/0` changed since it was read, or is
    /// there where none was. Nothing was written.
    Lost,
    /// Anything else: whether it landed is not known.
    Failed(String),
}

/// Object storage itself: each call on a runtime of its own, within
/// [`crate::upload::PLACE_LIMIT`].
#[derive(Debug, Default)]
pub struct InStorage;

impl Storage for InStorage {
    fn superblock(&mut self, _: &Remote) -> Result<Option<(Vec<u8>, String)>, String> {
        Err("not built".into())
    }

    fn put(&mut self, _: &Remote, _: &[u8], _: Precondition) -> Result<(), PutError> {
        Err(PutError::Failed("not built".into()))
    }
}

/// What a key command runs with besides its command line.
pub struct Run<'a> {
    /// The KDF: `skyzfs_crypt::Argon2id`, or a test's stand-in.
    pub kdf: &'a dyn Kdf,
    /// Object storage.
    pub storage: &'a mut dyn Storage,
    /// `PR_SET_DUMPABLE` 0 (`skyzfs_keys::not_dumpable`).
    pub not_dumpable: &'a dyn Fn() -> io::Result<()>,
}

/// A key command (the module's documentation).
pub fn key(command: &KeyCommand, run: &mut Run<'_>) -> Output {
    let _ = (
        command,
        run,
        REVOKES_NOTHING,
        plant::planted(plant::Plant::NoKcvCheck),
    );
    Output::error("key: not built")
}

/// The plants of step f6 (the plan's §5.2), each caught by a named test
/// (`start::tests::key`'s `plants`). Only a test build of this crate can
/// set one, for the thread it runs on; in any other build
/// [`planted`](plant::planted) is `false`.
pub(crate) mod plant {
    /// A plant of step f6, by the plan's number and name.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Plant {
        /// P10 `no-kcv-check`: `key add` PUTs its superblock without
        /// opening the new slot again and comparing the KCV. Caught by
        /// D-T13.
        NoKcvCheck,
        /// P23 `slot-renumber` (the daemon's half): `key remove` compacts
        /// the positions after the removed one. Caught by D-T13.
        SlotRenumber,
        /// P36 `restore-header-gen-1`: `key restore-header` puts the
        /// recovery key file's superblock back as it is. Caught by
        /// D-T13.
        RestoreHeaderGen1,
        /// P-D10 `dumpable-left`: `key add` does not clear
        /// `PR_SET_DUMPABLE`. Caught by D-T8.
        DumpableLeft,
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
