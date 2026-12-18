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
//!    [`PLACE_LIMIT`], `sb/0` = S where there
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
//! `--generate-passphrase-file PATH` writes its passphrase (52 base32
//! characters and a newline, `O_EXCL`, mode 0400) after the directory's
//! check and before anything else. A file there already is taken only in
//! that form, a regular file of mode 0400, as an earlier run's, cut off,
//! and read as the passphrase; anything else is refused (exit 2) and left.
//! Its slot is made with `SlotParams::DEFAULT`, as any operator's slot.
//! A create that loses the race removes it with its other files only
//! where this run wrote it; one it found there is kept, and said.
//!
//! A `refs.mark` in the directory that is not this volume's (another
//! volume, lineage or KCV, or not a mark) is removed before `sb/0` is
//! asked, and said; this create writes its own once its refs land. A
//! plain create removes any mark, which is never a plain volume's.
//!
//! # `--cache-of-head` (test hook)
//!
//! With a passphrase source, the head volume's `sb/0` is read and opened
//! as node B opens it (no expectation; `--slot N` where given), the head
//! read through a refs store sealed under its key, and the `cache`
//! volume made with `sb.copy`, `remote` pinning that key and `refs.mark`
//! at the version read.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use skynbd_format::{NewSuperblock, Superblock};
use skynbd_store::{ObjectStore as _, StoreError};
use skyzfs_crypt::{
    make_passphrase_slot, Expectation, FrameSize, Kdf, KeyId, LineageKey, Passphrase, Secret, Slot,
    SlotParams, SlotPosition, Suite, VolumeKey, SLOT_POSITIONS,
};
use skyzfs_keys::{Holder, Lock, Opening, RecoveryFile, Source, Unlocking};
use skyzfs_local::inplace::OpenError;
use skyzfs_upload::mark::{keep_or_replace, Kept, MarkFile, MarkFiles as _, MARK_FILE};

use crate::cli::{Create, CreatePassphrase, Exit};
use crate::commands::{self, Output};
use crate::encrypted::{DirFiles, SB_COPY};
use crate::remote::{Encryption, Remote};
use crate::upload::{Placed, PLACE_LIMIT, SHARD_BYTES};
use plant::{planted, Plant};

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
/// [`PLACE_LIMIT`].
#[derive(Debug, Default)]
pub struct InStorage;

impl Storage for InStorage {
    fn reserve(
        &mut self,
        remote: &Remote,
        superblock: &[u8],
        key: &Arc<LineageKey>,
    ) -> Result<Vec<u8>, PlaceError> {
        crate::upload::within(PLACE_LIMIT, async {
            let (objects, _) = crate::upload::connect(remote, Some(Arc::clone(key))).await;
            Ok(crate::upload::reserve_sealed(&objects, remote.id, superblock, key).await)
        })
        .unwrap_or_else(|why| Err(PlaceError::Failed(why)))
    }

    fn make(
        &mut self,
        remote: &Remote,
        there: &[u8],
        key: &Arc<LineageKey>,
    ) -> Result<(Placed, MarkFile), PlaceError> {
        crate::upload::within(PLACE_LIMIT, async {
            let (objects, refs) = crate::upload::connect(remote, Some(Arc::clone(key))).await;
            Ok(crate::upload::make_sealed(objects, refs, remote, there, key).await)
        })
        .unwrap_or_else(|why| Err(PlaceError::Failed(why)))
    }

    fn superblock(&mut self, remote: &Remote) -> Result<Option<Vec<u8>>, String> {
        crate::upload::within(PLACE_LIMIT, async {
            let (objects, _) = crate::upload::connect(remote, None).await;
            match objects
                .get(&skynbd_engine::keys::superblock(remote.id, 0), None)
                .await
            {
                Ok(bytes) => Ok(Some(bytes.to_vec())),
                Err(StoreError::NotFound(_)) => Ok(None),
                Err(e) => Err(format!(
                    "reading the superblock of the volume {} in object storage: {e}",
                    remote.name
                )),
            }
        })
    }

    fn head(
        &mut self,
        remote: &Remote,
        size: u64,
        key: &Arc<LineageKey>,
    ) -> Result<(Placed, MarkFile), String> {
        crate::upload::within(PLACE_LIMIT, async {
            let (objects, refs) = crate::upload::connect(remote, Some(Arc::clone(key))).await;
            crate::upload::head_sealed(objects, refs, remote, size, key).await
        })
    }
}

/// What a create runs with besides its command line.
pub struct Run<'a> {
    /// The KDF: `skyzfs_crypt::Argon2id`, or a test's stand-in.
    pub kdf: &'a dyn Kdf,
    /// Object storage.
    pub storage: &'a mut dyn Storage,
    /// `PR_SET_DUMPABLE` 0 (`skyzfs_keys::not_dumpable`; the tests' own
    /// process is left as it is).
    pub not_dumpable: &'a dyn Fn() -> io::Result<()>,
    /// Told each step ([`reached`]).
    pub reached: &'a dyn Fn(CreateStep),
}

/// `create`, plain or encrypted by its options: an encrypted volume as
/// the module's documentation says; a plain one, by
/// [`crate::commands::create_placed`] with `place`, its file `remote` of
/// version 2 with `encryption none`, a `refs.mark` of another volume in
/// the directory removed first; with neither choice, plain with the
/// plan's §6.1 warning.
pub fn create(
    create: &Create,
    id: [u8; 16],
    boot: Option<[u8; 16]>,
    run: &mut Run<'_>,
    place: impl FnOnce(&Remote, u64) -> Result<Placed, String>,
) -> Output {
    let Some(remote) = &create.remote else {
        return commands::create_placed(create, id, boot, place);
    };
    match &create.key.passphrase {
        None => plain(create, id, boot, place),
        Some(CreatePassphrase::Source(source)) if create.cache_of_head => {
            cache_of_head(create, remote, source, id, boot, run)
        }
        Some(passphrase) => Encrypted {
            create,
            remote,
            passphrase,
            id,
            boot,
        }
        .run(run),
    }
}

/// The plain create in object storage: a `refs.mark` in a directory that
/// holds no volume is another volume's (a plain volume has none), and is
/// removed, and said, first; then today's create.
fn plain(
    create: &Create,
    id: [u8; 16],
    boot: Option<[u8; 16]>,
    place: impl FnOnce(&Remote, u64) -> Result<Placed, String>,
) -> Output {
    let shown = create.dir.display();
    let mut said = String::new();
    if create.key.neither() {
        said.push_str(&format!(
            "skyzfsd: warning: {shown}: neither a passphrase nor --no-encryption was given: the \
             volume in object storage is plain, and a later version refuses a create with \
             neither: give --no-encryption for a plain volume\n"
        ));
    }
    if holds_no_volume(&create.dir) && !planted(Plant::MarkForeignKept) {
        match keep_or_replace(&DirFiles(create.dir.clone()), None) {
            Ok(Kept::Replaced(why)) => said.push_str(&format!(
                "skyzfsd: {shown}: the file {MARK_FILE} was removed: {why}\n"
            )),
            Ok(Kept::None | Kept::Own) => {}
            Err(e) => {
                return Output::error(format_args!(
                    "{shown}: not created: its {MARK_FILE} could not be read or removed: {e}. \
                     Nothing was made"
                ))
            }
        }
    }
    let mut output = commands::create_placed(create, id, boot, place);
    output.err.insert_str(0, &said);
    output
}

/// Whether `dir` exists and holds no volume file.
fn holds_no_volume(dir: &Path) -> bool {
    dir.is_dir() && !dir.join(skyzfs_local::volume::VOLUME_NAME).exists()
}

/// The exit of a status `skyzfs_keys` gives: 2, 19, else 1.
fn exit_of(status: u8) -> Exit {
    match status {
        skyzfs_keys::exit::USAGE => Exit::Usage,
        skyzfs_keys::exit::DOES_NOT_OPEN => Exit::DoesNotOpen,
        _ => Exit::Error,
    }
}

/// A refusal with `exit` and its words.
fn said(exit: Exit, why: impl std::fmt::Display) -> Output {
    Output {
        exit,
        out: String::new(),
        err: format!("skyzfsd: {why}\n"),
    }
}

/// Whether `name` is `file`'s, or the name it is written under first.
fn named(name: &str, file: &str) -> bool {
    name == file
        || name
            .strip_prefix(file)
            .is_some_and(|rest| rest == skyzfs_keys::NEW_SUFFIX)
}

/// The directory `dir` made where it is missing (its last part only,
/// mode 0700); whether it was made here.
fn make_dir(dir: &Path) -> Result<bool, Output> {
    use std::os::unix::fs::DirBuilderExt;
    let shown = dir.display();
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(Output::error(format_args!(
            "{shown}: its parent directory does not exist: create makes only the last part"
        ))),
        Err(e) => Err(Output::error(format_args!("{shown}: {e}"))),
    }
}

/// The step 1 check of the directory, before anything is written: no
/// volume, and no file but what an interrupted create leaves and the
/// files `beside`. A directory that is missing is made later.
fn check_dir(dir: &Path, beside: &dyn Fn(&str) -> bool) -> Result<(), Output> {
    let names: Vec<String> = match std::fs::read_dir(dir) {
        Ok(entries) => entries
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(Output::error(format_args!("{}: {e}", dir.display()))),
    };
    let leftover = |name: &str| skyzfs_local::store::CREATE_LEFTOVERS.contains(&name);
    if names
        .iter()
        .any(|name| name == skyzfs_local::volume::VOLUME_NAME)
    {
        return Err(commands::refusal(OpenError::Exists, dir, beside));
    }
    if names.iter().any(|name| !leftover(name) && !beside(name)) {
        return Err(commands::refusal(OpenError::NotEmpty, dir, beside));
    }
    Ok(())
}

/// The bound of `create`, read and checked before anything is made
/// (M3.8, step 1), as `commands::create_placed` checks it.
fn bound_of(create: &Create) -> Result<Option<skyzfs_local::volume::Bound>, Output> {
    let bound =
        commands::asked_bound(create.bound, &create.dirty_data_max, "created", &create.dir)?;
    if let Some(bound) = bound {
        if let Err(words) = crate::bound::fit("create", create.size, bound) {
            return Err(commands::under_least(&words));
        }
    }
    Ok(bound)
}

/// What `remote` pins of `key`.
fn pinned(key: &LineageKey) -> Result<Encryption, Output> {
    let kcv = key
        .kcv()
        .map_err(|e| Output::error(format_args!("the key's check value: {e}")))?;
    Ok(Encryption {
        suite: key.suite(),
        frame: key.frame(),
        expect: Expectation {
            lineage: *key.lineage(),
            key_id: key.key_id(),
            kcv,
        },
    })
}

/// The line `created ...` and the warnings of a create done, as
/// `commands::create_placed` prints them.
fn done(
    create: &Create,
    id: [u8; 16],
    boot: Option<[u8; 16]>,
    made: ([u8; 16], u32),
    in_storage: String,
    mut warning: String,
) -> Output {
    use std::fmt::Write as _;
    let shown = create.dir.display();
    let (identity, write_unit) = made;
    if let Some(note) =
        boot.and_then(|boot| commands::create_warning(&create.dir, &create.run_dir, &boot))
    {
        let _ = writeln!(warning, "skyzfsd: {note}");
    }
    if let Some(note) =
        commands::write_unit_note(write_unit, skyzfs_local::volume::system_write_unit())
    {
        let _ = writeln!(warning, "skyzfsd: {shown}: {note}");
    }
    Output {
        exit: Exit::Done,
        out: format!(
            "created {shown}: {} bytes, volume {}, identity {}{in_storage}\n",
            create.size,
            commands::hex(&id),
            commands::hex(&identity)
        ),
        err: warning,
    }
}

/// The operator's passphrase of an encrypted create, and whether this
/// run wrote it (a file it generated).
fn read_passphrase(passphrase: &CreatePassphrase) -> Result<(Unlocking, bool), Output> {
    let refused = |e: skyzfs_keys::SourceError| said(exit_of(e.exit_status()), e);
    match passphrase {
        CreatePassphrase::Source(source) => skyzfs_keys::read(source)
            .map(|u| (u, false))
            .map_err(refused),
        CreatePassphrase::Generate(path) => {
            match std::fs::symlink_metadata(path) {
                Ok(meta) => return generated_there(path, &meta).map(|u| (u, false)),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(Output::error(format_args!("{}: {e}", path.display()))),
            }
            let generated = skyzfs_keys::generate_passphrase()
                .map_err(|e| Output::error(format_args!("a passphrase to generate: {e}")))?;
            let mut line = Secret::with_capacity(skyzfs_keys::GENERATED_LEN + 1);
            let bytes = generated.as_bytes();
            let filled = line.spare_mut().get_mut(..bytes.len()).map(|spare| {
                spare.copy_from_slice(bytes);
            });
            let mut ok = filled.is_some() && line.mark_filled(bytes.len());
            if ok {
                if let Some(spare) = line.spare_mut().first_mut() {
                    *spare = b'\n';
                    ok = line.mark_filled(1);
                } else {
                    ok = false;
                }
            }
            if !ok {
                return Err(Output::error("a generated passphrase past its page"));
            }
            skyzfs_keys::write_new(path, line.as_bytes(), 0o400).map_err(|e| {
                Output::error(format_args!(
                    "{}: the generated passphrase could not be written: {e}. Nothing was made",
                    path.display()
                ))
            })?;
            Ok((Unlocking::new(generated, None), true))
        }
    }
}

/// The passphrase of a file already at `--generate-passphrase-file`'s
/// `path` (`meta` its own, a link not followed): taken only in the form
/// this create writes it, a regular file of mode 0400 holding 52 base32
/// characters and a newline, which is an earlier run's, cut off. Anything
/// else is the operator's own file and is refused (exit 2), left as it
/// is: its passphrase would get a slot at parameters made for 256 random
/// bits, and a lost race would remove it.
fn generated_there(path: &Path, meta: &std::fs::Metadata) -> Result<Unlocking, Output> {
    use std::os::unix::fs::PermissionsExt;
    let not_generated = |what: &dyn std::fmt::Display| {
        said(
            Exit::Usage,
            format_args!(
                "{}: {what}: --generate-passphrase-file writes a new file, and takes one there \
                 already only as it writes it (a regular file of mode 0400 holding {} base32 \
                 characters and a newline). It is left as it is: give it with --passphrase-file, \
                 or name a path where there is no file",
                path.display(),
                skyzfs_keys::GENERATED_LEN
            ),
        )
    };
    if !meta.file_type().is_file() {
        return Err(not_generated(&"not a regular file"));
    }
    let mode = meta.permissions().mode() & 0o7777;
    if mode != 0o400 {
        return Err(not_generated(&format_args!(
            "its mode is {mode:o}, not 400"
        )));
    }
    let length = u64::try_from(skyzfs_keys::GENERATED_LEN + 1).unwrap_or(u64::MAX);
    if meta.len() != length {
        return Err(not_generated(&format_args!(
            "it is {} bytes, not {length}",
            meta.len()
        )));
    }
    let unlocking = skyzfs_keys::read(&Source::File(path.to_path_buf()))
        .map_err(|e| said(exit_of(e.exit_status()), e))?;
    // The read strips one newline (and a carriage return before it):
    // of the file's 53 bytes, 52 are left only where the last was a
    // newline alone.
    if !skyzfs_keys::is_generated(unlocking.passphrase().as_bytes()) {
        return Err(not_generated(&"it is not a generated passphrase"));
    }
    Ok(unlocking)
}

/// An encrypted create in object storage (the module's documentation).
struct Encrypted<'a> {
    create: &'a Create,
    remote: &'a Remote,
    passphrase: &'a CreatePassphrase,
    id: [u8; 16],
    boot: Option<[u8; 16]>,
}

/// What a first attempt or a retry holds before `sb/0`: S, its key, and
/// what the directory and the recovery key file hold of it.
struct Keyed {
    superblock: Vec<u8>,
    key: Arc<LineageKey>,
}

impl Encrypted<'_> {
    fn dir(&self) -> &Path {
        &self.create.dir
    }

    fn sb_copy(&self) -> PathBuf {
        self.dir().join(SB_COPY)
    }

    fn recovery(&self) -> Option<&Path> {
        self.create.key.recovery.as_deref()
    }

    fn generated(&self) -> Option<&Path> {
        match self.passphrase {
            CreatePassphrase::Generate(path) => Some(path),
            CreatePassphrase::Source(_) => None,
        }
    }

    /// Whether `name`, in the directory, is one of this create's files.
    fn beside(&self, name: &str) -> bool {
        let in_dir = |path: Option<&Path>| {
            path.is_some_and(|path| {
                path.parent() == Some(self.dir())
                    && path.file_name().is_some_and(|file| file == name)
            })
        };
        named(name, SB_COPY)
            || named(name, MARK_FILE)
            || in_dir(self.recovery())
            || in_dir(self.generated())
    }

    fn holder(&self) -> Holder<'_> {
        Holder {
            command: "create",
            volume: &self.remote.name,
        }
    }

    fn run(&self, run: &mut Run<'_>) -> Output {
        match self.steps(run) {
            Ok(output) | Err(output) => output,
        }
    }

    fn steps(&self, run: &mut Run<'_>) -> Result<Output, Output> {
        let shown = self.dir().display();
        let remote = self.remote;
        (run.not_dumpable)().map_err(|e| {
            Output::error(format_args!(
                "the process could not be made not dumpable: {e}"
            ))
        })?;
        let bound = bound_of(self.create)?;
        check_dir(self.dir(), &|name| self.beside(name))?;
        let (unlocking, wrote_generated) = read_passphrase(self.passphrase)?;
        let mut notes = String::new();
        let mut say = |line: &str| notes.push_str(&format!("skyzfsd: {line}\n"));
        let mut sb_copy = match std::fs::read(self.sb_copy()) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => {
                return Err(Output::error(format_args!(
                    "{}: {e}",
                    self.sb_copy().display()
                )))
            }
        };
        let mut recovery_left = self
            .recovery()
            .is_some_and(|path| std::fs::symlink_metadata(path).is_ok());
        if (sb_copy.is_some() || recovery_left) && planted(Plant::RetryNewVk) {
            let _ = std::fs::remove_file(self.sb_copy());
            if let Some(path) = self.recovery() {
                let _ = std::fs::remove_file(path);
            }
            sb_copy = None;
            recovery_left = false;
        }
        let made;
        let mut placed_first = None;
        let keyed = if sb_copy.is_some() || recovery_left {
            let keyed = self.retry(run, unlocking, sb_copy.as_deref(), &mut say)?;
            made = Made {
                dir: make_dir(self.dir())?,
                generated: wrote_generated,
            };
            if sb_copy.is_none() {
                self.write_sb_copy(&keyed.superblock)?;
                (run.reached)(CreateStep::SbCopy);
            }
            keyed
        } else {
            let (keyed, recovery) = self.first(run, unlocking, &mut say)?;
            made = Made {
                dir: make_dir(self.dir())?,
                generated: wrote_generated,
            };
            if planted(Plant::PlaceFirst) {
                placed_first = Some(self.reserve(run, &keyed, made)?);
            }
            if let (Some(path), Some(pass)) = (self.recovery(), recovery) {
                RecoveryFile {
                    volume: remote.name.clone(),
                    id: remote.id,
                    position: RECOVERY_SLOT,
                    superblock: keyed.superblock.clone(),
                }
                .write(path, &pass)
                .map_err(|e| {
                    Output::error(format_args!(
                        "{}: the recovery key file could not be made: {e}. Nothing was made in \
                         object storage",
                        path.display()
                    ))
                })?;
                (run.reached)(CreateStep::Recovery);
            }
            self.write_sb_copy(&keyed.superblock)?;
            (run.reached)(CreateStep::SbCopy);
            keyed
        };
        // A refs.mark of another volume: replaced once this one's
        // lands, and removed now, so that a create that fails below
        // leaves none (D-T14 (g)).
        if !planted(Plant::MarkForeignKept) {
            let identity = crate::encrypted::identity_of(remote.id, &keyed.key)
                .map_err(|e| Output::error(format_args!("the key's identity: {e}")))?;
            match keep_or_replace(&DirFiles(self.dir().to_path_buf()), Some(&identity)) {
                Ok(Kept::Replaced(why)) => say(&format!(
                    "{shown}: the file {MARK_FILE} was replaced: {why}"
                )),
                Ok(Kept::None | Kept::Own) => {}
                Err(e) => {
                    return Err(Output::error(format_args!(
                        "{shown}: not created: its {MARK_FILE} could not be read or removed: {e}"
                    )))
                }
            }
        }
        let there = match placed_first {
            Some(there) => there,
            None => self.reserve(run, &keyed, made)?,
        };
        if there != keyed.superblock {
            // A successor `key add` wrote since: it is the volume's now.
            self.write_sb_copy(&there)?;
        }
        let (placed, mark) = match run.storage.make(remote, &there, &keyed.key) {
            Ok(made) => made,
            Err(e) => return Err(self.not_placed(e, &keyed, made)),
        };
        (run.reached)(CreateStep::Reserved);
        let beside = |name: &str| self.beside(name);
        let made = commands::in_directory(self.dir(), |dir| {
            let made = commands::make(self.create, dir, self.id, None, bound, &beside)?;
            let encrypted = remote.clone().encrypted(pinned(&keyed.key)?);
            crate::remote::write(self.dir(), &encrypted).map_err(|e| {
                Output::error(format_args!(
                    "{shown}: the volume was made, but its place in object storage could not be \
                     written in {} ({e}). Remove {shown}'s volume and run the same create again",
                    self.dir().join(crate::remote::REMOTE).display()
                ))
            })?;
            DirFiles(self.dir().to_path_buf())
                .write(&mark.encode())
                .map_err(|e| {
                    Output::error(format_args!(
                        "{shown}: the volume was made, but {MARK_FILE} could not be written: {e}"
                    ))
                })?;
            Ok::<_, Output>(made)
        })?;
        let recovery = match self.recovery() {
            Some(path) => format!(", its recovery key in {}", path.display()),
            None => ", with no recovery key".to_owned(),
        };
        let in_storage = format!(
            ", in object storage {remote} ({}), encrypted{recovery}",
            placed.said()
        );
        Ok(done(
            self.create,
            self.id,
            self.boot,
            made,
            in_storage,
            notes,
        ))
    }

    /// Step 2's key: a new volume key, its slots made under the KDF lock
    /// (the operator's at 0, the recovery key's at 1), S; and the
    /// recovery passphrase where one is asked for.
    fn first(
        &self,
        run: &Run<'_>,
        unlocking: Unlocking,
        say: &mut dyn FnMut(&str),
    ) -> Result<(Keyed, Option<Passphrase>), Output> {
        let remote = self.remote;
        let failed = |what: &str, e: &dyn std::fmt::Display| {
            Output::error(format_args!("{what}: {e}. Nothing was made"))
        };
        let vk = VolumeKey::generate().map_err(|e| failed("a new volume key", &e))?;
        let key = Arc::new(LineageKey::new(
            vk,
            remote.id.0.to_bytes(),
            KeyId::FIRST,
            Suite::One,
            FrameSize::K64,
        ));
        let floor = self.create.key.floor_slots;
        // The operator's slot at DEFAULT however its passphrase came, a
        // generated one too (the plan's §1.6).
        let operator = if floor {
            SlotParams::FLOOR
        } else {
            SlotParams::DEFAULT
        };
        let recovery_params = if floor {
            SlotParams::FLOOR
        } else {
            SlotParams::GENERATED
        };
        let recovery = match self.recovery() {
            Some(_) => Some(
                skyzfs_keys::generate_passphrase()
                    .map_err(|e| failed("a recovery passphrase", &e))?,
            ),
            None => None,
        };
        let mut slots: [Option<Slot>; SLOT_POSITIONS] = Default::default();
        {
            let lock = skyzfs_keys::acquire(&self.create.key.lock, &self.holder(), say)
                .map_err(|e| said(exit_of(e.exit_status()), e))?;
            if let Lock::Unlocked { why } = &lock {
                say(why);
            }
            let slot = |pass: &Passphrase, at: SlotPosition, params: SlotParams| {
                make_passphrase_slot(run.kdf, pass, &key, at, params)
                    .map_err(|e| failed("a slot", &e))
            };
            slots[0] = Some(slot(unlocking.passphrase(), OPERATOR_SLOT, operator)?);
            if let Some(pass) = &recovery {
                slots[usize::from(RECOVERY_SLOT.get())] =
                    Some(slot(pass, RECOVERY_SLOT, recovery_params)?);
            }
            drop(unlocking);
            drop(lock);
        }
        let created_at_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| {
                u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
            });
        let superblock = NewSuperblock {
            plain: Superblock {
                vol_id: remote.id,
                size: self.create.size,
                format_major: 1,
                created_at_ms,
                shard_bytes: SHARD_BYTES,
            },
            generation: 1,
            slots,
        }
        .encode(&key, remote.id)
        .map_err(|e| failed("the superblock", &e))?;
        Ok((Keyed { superblock, key }, recovery))
    }

    /// Step 3's key: S from `sb.copy`, or from the recovery key file,
    /// opened with the operator's passphrase (each slot in turn), no new
    /// volume key. A file that does not open is refused and left.
    fn retry(
        &self,
        run: &Run<'_>,
        unlocking: Unlocking,
        sb_copy: Option<&[u8]>,
        say: &mut dyn FnMut(&str),
    ) -> Result<Keyed, Output> {
        let shown = self.dir().display();
        let remote = self.remote;
        let from_file = match self.recovery() {
            Some(path) if std::fs::symlink_metadata(path).is_ok() => {
                let (file, _) =
                    RecoveryFile::read(path).map_err(|e| said(exit_of(e.exit_status()), e))?;
                if file.id != remote.id || file.volume != remote.name {
                    return Err(said(
                        Exit::Usage,
                        format_args!(
                            "{}: the recovery key file of the volume {} ({}), not of {}. It is \
                             left as it is",
                            path.display(),
                            file.volume,
                            file.id,
                            remote.name
                        ),
                    ));
                }
                Some(file.superblock)
            }
            Some(path) => {
                return Err(Output::error(format_args!(
                    "{shown} holds {SB_COPY} of an earlier run of this create, and the recovery \
                     key file {} it wrote first is missing: its recovery slot would open under a \
                     passphrase nobody holds. Nothing was done",
                    path.display()
                )))
            }
            None => None,
        };
        let superblock = match (sb_copy, &from_file) {
            (Some(copy), _) => copy.to_vec(),
            (None, Some(file)) => file.clone(),
            (None, None) => {
                return Err(Output::error("a retry with no file to go on from"));
            }
        };
        let opened = Opening {
            kdf: run.kdf,
            lock: &self.create.key.lock,
            holder: self.holder(),
            volume: remote.id,
            slot: None,
            expect: None,
        }
        .unlock(unlocking, &superblock, say)
        .map_err(|e| {
            let mut refused = said(exit_of(e.exit_status()), e);
            if let Some(other) = sb_copy.and_then(|_| named_volume(&superblock)) {
                if other != remote.id && refused.exit == Exit::DoesNotOpen {
                    refused.err.push_str(&format!(
                        "skyzfsd: {}: it names the volume {other}, not {} ({}): an earlier create \
                         of another volume left it. It is left as it is\n",
                        self.sb_copy().display(),
                        remote.name,
                        remote.id
                    ));
                }
            }
            refused
        })?;
        if from_file.is_some_and(|file| file != superblock) {
            return Err(Output::error(format_args!(
                "{shown}: {SB_COPY} and the recovery key file hold two superblocks: they are not \
                 of one run of this create. Nothing was done"
            )));
        }
        if opened.superblock.plain().size != self.create.size {
            return Err(Output::error(format_args!(
                "{shown}: the files an earlier run of this create left are of a volume of {} \
                 bytes, not {}. Nothing was done",
                opened.superblock.plain().size,
                self.create.size
            )));
        }
        Ok(Keyed {
            superblock,
            key: Arc::new(opened.key),
        })
    }

    fn write_sb_copy(&self, superblock: &[u8]) -> Result<(), Output> {
        skyzfs_keys::write_replacing(self.dir(), SB_COPY, superblock).map_err(|e| {
            Output::error(format_args!(
                "{}: {SB_COPY} could not be written: {e}",
                self.dir().display()
            ))
        })
    }

    /// `sb/0` = S where there is none; the bytes there, S or a successor.
    fn reserve(&self, run: &mut Run<'_>, keyed: &Keyed, made: Made) -> Result<Vec<u8>, Output> {
        match run
            .storage
            .reserve(self.remote, &keyed.superblock, &keyed.key)
        {
            Ok(there) => {
                (run.reached)(CreateStep::Put);
                Ok(there)
            }
            Err(e) => Err(self.not_placed(e, keyed, made)),
        }
    }

    /// A place refused: another create's name, and this create's files
    /// removed (each read back first, and found this create's); or a
    /// failure, and the files kept for the same command.
    fn not_placed(&self, e: PlaceError, keyed: &Keyed, made: Made) -> Output {
        let shown = self.dir().display();
        let remote = self.remote;
        match e {
            PlaceError::Taken(why) => {
                let removed = if planted(Plant::LoserKeepsFiles) {
                    String::new()
                } else {
                    self.remove_files(&keyed.superblock, made)
                };
                let kept = match self.generated() {
                    Some(path) if !made.generated && std::fs::symlink_metadata(path).is_ok() => {
                        format!(". {} is kept: this run did not write it", path.display())
                    }
                    _ => String::new(),
                };
                Output::error(format_args!(
                    "{shown}: not created: {remote}: {why}. This create's files were removed{removed}; \
                     nothing was made in {shown}{kept}"
                ))
            }
            PlaceError::Failed(why) => Output::error(format_args!(
                "{shown}: not created: {remote}: {why}. The files this create wrote are kept: \
                 the same command goes on from them"
            )),
        }
    }

    /// Remove `sb.copy` and the recovery key file, each only where it is
    /// this create's (read back and found to hold S), the generated
    /// passphrase file only where this run wrote it (never one it found
    /// there), and the directory where this run made it and it is empty.
    /// What could not be removed, in words.
    fn remove_files(&self, superblock: &[u8], made: Made) -> String {
        let mut kept = Vec::new();
        let mut remove = |path: &Path| match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => kept.push(format!("{} ({e})", path.display())),
        };
        if std::fs::read(self.sb_copy()).is_ok_and(|bytes| bytes == superblock) {
            remove(&self.sb_copy());
        }
        if let Some(path) = self.recovery() {
            if RecoveryFile::read(path).is_ok_and(|(file, _)| file.superblock == superblock) {
                remove(path);
            }
        }
        if let Some(path) = self.generated().filter(|_| made.generated) {
            remove(path);
        }
        if made.dir {
            let _ = std::fs::remove_dir(self.dir());
        }
        if kept.is_empty() {
            String::new()
        } else {
            format!(" but {}", kept.join(", "))
        }
    }
}

/// The volume id an SSUP v3 names in its plain body (bytes 8 to 24),
/// read without the key: for the words of a refusal only, never acted
/// on.
fn named_volume(superblock: &[u8]) -> Option<skynbd_types::VolumeId> {
    let bytes: [u8; 16] = superblock.get(8..24)?.try_into().ok()?;
    Some(skynbd_types::VolumeId(ulid::Ulid::from_bytes(bytes)))
}

/// What this run of an encrypted create made itself, which a lost race
/// may remove: the directory, and the generated passphrase file.
#[derive(Debug, Clone, Copy)]
struct Made {
    dir: bool,
    generated: bool,
}

/// The operator's slot of a new volume.
const OPERATOR_SLOT: SlotPosition = match SlotPosition::new(0) {
    Some(at) => at,
    None => panic!("position 0"),
};

/// The recovery key's slot of a new volume.
const RECOVERY_SLOT: SlotPosition = match SlotPosition::new(1) {
    Some(at) => at,
    None => panic!("position 1"),
};

/// Test hook `--cache-of-head` of an encrypted volume (the module's
/// documentation).
fn cache_of_head(
    create: &Create,
    remote: &Remote,
    source: &Source,
    id: [u8; 16],
    boot: Option<[u8; 16]>,
    run: &mut Run<'_>,
) -> Output {
    let shown = create.dir.display();
    let mut steps = || -> Result<Output, Output> {
        (run.not_dumpable)().map_err(|e| {
            Output::error(format_args!(
                "the process could not be made not dumpable: {e}"
            ))
        })?;
        let bound = bound_of(create)?;
        let beside = |name: &str| named(name, SB_COPY) || named(name, MARK_FILE);
        check_dir(&create.dir, &beside)?;
        let unlocking = skyzfs_keys::read(source).map_err(|e| said(exit_of(e.exit_status()), e))?;
        let refused = |why: String| {
            Output::error(format_args!(
                "{shown}: not created: {remote}: {why}. Nothing was made in {shown}"
            ))
        };
        let superblock = run
            .storage
            .superblock(remote)
            .map_err(&refused)?
            .ok_or_else(|| refused("it has no superblock: there is no base to take".into()))?;
        let mut notes = String::new();
        let mut say = |line: &str| notes.push_str(&format!("skyzfsd: {line}\n"));
        let opened = Opening {
            kdf: run.kdf,
            lock: &create.key.lock,
            holder: Holder {
                command: "create --cache-of-head",
                volume: &remote.name,
            },
            volume: remote.id,
            slot: create.key.slot,
            expect: None,
        }
        .unlock(unlocking, &superblock, &mut say)
        .map_err(|e| said(exit_of(e.exit_status()), e))?;
        let key = Arc::new(opened.key);
        let (placed, mark) = run
            .storage
            .head(remote, create.size, &key)
            .map_err(refused)?;
        let Placed::Head(head) = placed else {
            return Err(Output::error("--cache-of-head found no head"));
        };
        let encrypted = remote.clone().encrypted(pinned(&key)?);
        let made = commands::in_directory(&create.dir, |dir| {
            skyzfs_keys::write_replacing(&create.dir, SB_COPY, &superblock).map_err(|e| {
                Output::error(format_args!("{shown}: {SB_COPY} could not be written: {e}"))
            })?;
            let made = commands::make(create, dir, id, Some(head), bound, &beside)?;
            crate::remote::write(&create.dir, &encrypted).map_err(|e| {
                Output::error(format_args!(
                    "{shown}: the volume was made, but its place could not be written: {e}"
                ))
            })?;
            DirFiles(create.dir.clone())
                .write(&mark.encode())
                .map_err(|e| {
                    Output::error(format_args!(
                        "{shown}: the volume was made, but {MARK_FILE} could not be written: {e}"
                    ))
                })?;
            Ok::<_, Output>(made)
        })?;
        let in_storage = format!(
            ", in object storage {remote} ({}), encrypted",
            placed.said()
        );
        Ok(done(create, id, boot, made, in_storage, notes))
    };
    match steps() {
        Ok(output) | Err(output) => output,
    }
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
