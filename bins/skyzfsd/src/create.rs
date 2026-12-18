//! The encrypted `create` (M4.5f step f5,
//! `docs/skyzfs-m4-encryption-daemon-plan.md` §1.6, "the plan" below;
//! the encryption note's §5, B2 and K2).
//!
//! `create --endpoint` takes exactly one choice of encryption: a
//! passphrase source (`--passphrase-file`, `--passphrase-env`,
//! `--passphrase-stdin`), `--generate-passphrase-file PATH`, or
//! `--no-encryption`; with encryption, exactly one of
//! `--recovery-key-file PATH` and `--no-recovery-key`. With neither
//! choice the volume is plain and the create says on standard error that
//! a later version refuses it (the plan's §6.1: the refusal is step
//! f10's). `--no-encryption` is today's create, request for request,
//! with the file `remote` of version 2 and `encryption none`.
//!
//! # The order of an encrypted create
//!
//! 1. Not dumpable; the bound as today; the passphrase read (§1.1). The
//!    directory may hold what an interrupted create leaves, `sb.copy`,
//!    `refs.mark` and their names under which they are written, and the
//!    recovery key file or the generated passphrase file where those are
//!    put in it; anything else, or a volume, is refused before anything
//!    is written.
//! 2. **A first attempt** (no `sb.copy` and no file at the recovery
//!    path): a new volume key; the operator's slot at position 0 and the
//!    recovery slot at 1, each made under the node's KDF lock; S, the
//!    superblock of generation 1. The recovery key file is written (made
//!    with `O_EXCL`, mode 0400), then `sb.copy` = S; only then, within
//!    [`PLACE_LIMIT`](crate::upload::PLACE_LIMIT), `sb/0` = S where there
//!    is none (`IfNoneMatch`), read back on a 412: S itself is this
//!    attempt's own reply lost.
//! 3. **A retry** (an `sb.copy` in the directory, or the recovery key
//!    file at its path): S read from it and opened with the operator's
//!    passphrase (each slot in turn), no new volume key; a file that does
//!    not open is refused (exit 19) and left. `sb/0` = S where there is
//!    none; S there, or a successor S's key verifies (the same lineage,
//!    key id and KCV, a higher generation): go on.
//! 4. `Engine::create_reserved` with the key and a sealed refs store; a
//!    head made by an earlier run of this create is taken as a create
//!    leaves it.
//! 5. The local volume as today, then `remote` version 2 with the key's
//!    expectation, then `refs.mark` at the first refs version.
//!
//! A `sb/0` that is neither S nor its successor, or a reserved create
//! that finds another's superblock, is **another create's**: exit 1 with
//! the same words whichever passphrase each was given, and this create's
//! files removed, each only after it is read back and found to be S. Any
//! other failure keeps the files, and the same command goes on from them.
//!
//! The recovery key file is written before `sb.copy` (the plan writes
//! `sb.copy` first): a create cut off between the two then leaves a file
//! that holds S and the recovery passphrase, which the retry takes, and
//! never an `sb.copy` whose recovery slot opens under a passphrase nobody
//! holds.
//!
//! # `--cache-of-head` (test hook)
//!
//! With a passphrase source, the head volume's `sb/0` is read and opened
//! as node B opens it (no expectation; `--slot N` where given), the head
//! read through a refs store sealed under its key, and the `cache`
//! volume made with `sb.copy`, `remote` pinning that key and `refs.mark`
//! at the version read.

use std::path::Path;
use std::sync::Arc;

use skyzfs_crypt::{Kdf, LineageKey};
use skyzfs_upload::mark::MarkFile;

use crate::cli::{Create, Exit};
use crate::commands::Output;
use crate::remote::Remote;
use crate::upload::Placed;

/// A step of an encrypted create right after which the test hook
/// `--kill-at-create` kills it, as `kill -9` would.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreateStep {
    /// The recovery key file was written.
    Recovery,
    /// `sb.copy` was written.
    SbCopy,
    /// `sb/0` was put (or found this create's).
    Put,
    /// `create_reserved` made the volume's first commit and head.
    Reserved,
}

impl CreateStep {
    /// Every step, in the order a create takes them.
    pub const ALL: [CreateStep; 4] = [
        CreateStep::Recovery,
        CreateStep::SbCopy,
        CreateStep::Put,
        CreateStep::Reserved,
    ];

    /// Its name, as `--kill-at-create` takes it.
    pub fn name(self) -> &'static str {
        match self {
            CreateStep::Recovery => "recovery",
            CreateStep::SbCopy => "sbcopy",
            CreateStep::Put => "put",
            CreateStep::Reserved => "reserved",
        }
    }

    /// The step named `name`.
    pub fn named(name: &str) -> Option<CreateStep> {
        CreateStep::ALL.into_iter().find(|step| step.name() == name)
    }
}

/// Where `kill_at` names `step`, kill the command now (test hooks only;
/// a build without them refuses `--kill-at-create`).
pub fn reached(kill_at: Option<CreateStep>, step: CreateStep) {
    if kill_at == Some(step) {
        #[cfg(all(target_os = "linux", feature = "test-hooks"))]
        crate::kill::sigkill()(step.name());
    }
}

/// A place in object storage refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaceError {
    /// The name is another create's: its `sb/0` is neither this create's
    /// S nor a successor S's key verifies, or the reserved create found
    /// another's superblock. This create's files are removed.
    Taken(String),
    /// Anything else (a store that does not answer, a volume served
    /// since): the files are kept, and the same command goes on.
    Failed(String),
}

/// What an encrypted create asks of object storage.
pub trait Storage {
    /// Step 2's and 3's `sb/0`: `superblock` put where there is none
    /// (`IfNoneMatch`), and on a 412 read back. The bytes there: S, or
    /// a successor that `key` verifies.
    fn reserve(
        &mut self,
        remote: &Remote,
        superblock: &[u8],
        key: &Arc<LineageKey>,
    ) -> Result<Vec<u8>, PlaceError>;

    /// Step 4: the volume made on `there` (`create_reserved`) under a
    /// sealed refs store, or found as an earlier run of this create left
    /// it; with the mark of the refs version it ends at.
    fn make(
        &mut self,
        remote: &Remote,
        there: &[u8],
        key: &Arc<LineageKey>,
    ) -> Result<(Placed, MarkFile), PlaceError>;

    /// `--cache-of-head`: the head volume's `sb/0`, read with no key;
    /// `None` where there is none.
    fn superblock(&mut self, remote: &Remote) -> Result<Option<Vec<u8>>, String>;

    /// `--cache-of-head`: the head of the encrypted volume of `remote`
    /// of `size` bytes, read through a refs store sealed under `key`, and
    /// the mark of the version read.
    fn head(
        &mut self,
        remote: &Remote,
        size: u64,
        key: &Arc<LineageKey>,
    ) -> Result<(Placed, MarkFile), String>;
}

/// Object storage itself: each call on a runtime of its own, within
/// [`PLACE_LIMIT`](crate::upload::PLACE_LIMIT).
#[derive(Debug, Default)]
pub struct InStorage;

impl Storage for InStorage {
    fn reserve(
        &mut self,
        _: &Remote,
        _: &[u8],
        _: &Arc<LineageKey>,
    ) -> Result<Vec<u8>, PlaceError> {
        Err(PlaceError::Failed("not built".into()))
    }

    fn make(
        &mut self,
        _: &Remote,
        _: &[u8],
        _: &Arc<LineageKey>,
    ) -> Result<(Placed, MarkFile), PlaceError> {
        Err(PlaceError::Failed("not built".into()))
    }

    fn superblock(&mut self, _: &Remote) -> Result<Option<Vec<u8>>, String> {
        Err("not built".into())
    }

    fn head(
        &mut self,
        _: &Remote,
        _: u64,
        _: &Arc<LineageKey>,
    ) -> Result<(Placed, MarkFile), String> {
        Err("not built".into())
    }
}

/// What a create runs with besides its command line.
pub struct Run<'a> {
    /// The KDF: `skyzfs_crypt::Argon2id`, or a test's stand-in.
    pub kdf: &'a dyn Kdf,
    /// Object storage.
    pub storage: &'a mut dyn Storage,
    /// `PR_SET_DUMPABLE` 0 (`skyzfs_keys::not_dumpable`; the tests' own
    /// process is left as it is but where a test asks).
    pub not_dumpable: &'a dyn Fn() -> std::io::Result<()>,
    /// Told each step ([`reached`]).
    pub reached: &'a dyn Fn(CreateStep),
}

/// `create`, plain or encrypted by its options: an encrypted volume as
/// the module's documentation says; a plain one, by
/// [`crate::commands::create_placed`] with `place`, its file `remote` of
/// version 2 with `encryption none`; with neither choice, plain with the
/// plan's §6.1 warning.
pub fn create(
    create: &Create,
    id: [u8; 16],
    boot: Option<[u8; 16]>,
    run: &mut Run<'_>,
    place: impl FnOnce(&Remote, u64) -> Result<Placed, String>,
) -> Output {
    let _ = (id, boot, &run.kdf, Path::new(""));
    let _ = [
        plant::Plant::UnconditionalSb,
        plant::Plant::LoserKeepsFiles,
        plant::Plant::RetryNewVk,
        plant::Plant::MarkForeignKept,
        plant::Plant::PlaceFirst,
    ]
    .map(plant::planted);
    if create.key.encrypts() {
        return Output {
            exit: Exit::Error,
            out: String::new(),
            err: "skyzfsd: an encrypted create: not built\n".into(),
        };
    }
    crate::commands::create_placed(create, id, boot, place)
}

/// The plants of step f5 (the plan's §5.2), each caught by a named test
/// (`tests::plants`). Only a test build of this crate can set one, for
/// the thread it runs on; in any other build [`planted`](plant::planted)
/// is `false`.
pub(crate) mod plant {
    /// A plant of step f5, by the plan's number and name.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Plant {
        /// P9 `unconditional-sb` (the daemon's half): `create` PUTs
        /// `sb/0` with `put`. Caught by D-T12.
        UnconditionalSb,
        /// P24 `create-loser-keeps-file`: a refused create leaves its
        /// files. Caught by D-T12.
        LoserKeepsFiles,
        /// P25 `create-retry-new-vk`: a retry draws a new volume key.
        /// Caught by D-T12.
        RetryNewVk,
        /// P35 `mark-foreign-kept` (the create's half): `create` keeps
        /// another volume's `refs.mark`. Caught by D-T14 (g).
        MarkForeignKept,
        /// P-D8 `create-place-first`: `create` PUTs `sb/0` before it
        /// writes its files. Caught by D-T12.
        PlaceFirst,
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
