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
//! 5. **`refs.mark`** read (step f4, `skyzfs_upload::mark`): a mark of
//!    another volume, lineage or key, or a file that is not a mark, is
//!    refused (exit 2): it was copied here, and `create` or `clone`
//!    replaces it; none is trust on first use, the bucket's version taken
//!    at the uploads' first check.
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

use std::io::{self, Read as _};
use std::path::Path;
use std::sync::Arc;

use skynbd_format::{VerifiedSuperblock, SSUP_V3_LEN};
use skyzfs_crypt::{Kdf, LineageKey};
use skyzfs_keys::{Holder, Opening};
use skyzfs_local::fs::FsDir;
use skyzfs_local::volume::{Policy, Volume, VolumeError, LEGACY_NAME, VOLUME_NAME};

use crate::cli::{Exit, Serve};
use crate::remote::{Encryption, Remote};

/// The copy of the volume's superblock (SSUP v3) as node A last wrote
/// or verified it, in the volume's directory (the plan's §1.3).
pub const SB_COPY: &str = crate::encrypted::SB_COPY;

/// The most bytes of `sb.copy` read: one more than an SSUP v3, so that a
/// longer file is refused by the parse and not read whole.
const SB_COPY_READ: u64 = SSUP_V3_LEN as u64 + 1;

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

/// The steps of `serve`'s start and of `accept-refs`' unlock on this
/// node: the process made not dumpable, `sb/0` read through a client of
/// object storage within the place's limit, memory locked, and each line
/// said on standard error.
pub struct OwnSteps;

impl Steps for OwnSteps {
    fn not_dumpable(&mut self) -> io::Result<()> {
        skyzfs_keys::not_dumpable()
    }

    fn superblock(&mut self, remote: &Remote) -> Result<Option<Vec<u8>>, String> {
        crate::upload::within(crate::upload::PLACE_LIMIT, async {
            // Before the unlock: no key yet, and only the objects are read.
            let (store, _) = crate::upload::connect(remote, None).await;
            let key = skynbd_engine::keys::superblock(remote.id, 0);
            match skynbd_store::ObjectStore::get(&*store, &key, None).await {
                Ok(bytes) => Ok(Some(bytes.to_vec())),
                Err(skynbd_store::StoreError::NotFound(_)) => Ok(None),
                Err(e) => Err(e.to_string()),
            }
        })
    }

    fn lock_all_memory(&mut self) -> io::Result<()> {
        skyzfs_ublk_sys::lock_all_memory()
    }

    fn done(&mut self, _: Step) {}

    fn say(&mut self, line: &str) {
        crate::to_stderr(&format!("skyzfsd: {line}\n"));
    }
}

/// What the start found of the volume's key.
#[derive(Debug)]
pub enum Key {
    /// A plain volume, or one with no place in object storage.
    Plain,
    /// An encrypted volume, unlocked.
    Unlocked {
        /// The volume key with its context, for the uploads, the fetcher
        /// and the channel's `look` (step f3).
        key: Arc<LineageKey>,
        /// `sb.copy` as verified, for step 8 (step f3, `crate::encrypted`).
        superblock: Box<VerifiedSuperblock>,
        /// The KDF ran without the node's lock (`kdf_unlocked`, in the
        /// status since step f3).
        kdf_unlocked: bool,
        /// `refs.mark` as read, this volume's (step f4); `None` where
        /// there is none.
        mark: Option<Box<skyzfs_upload::mark::MarkFile>>,
        /// The position whose slot the passphrase opened (the key
        /// commands', step f6).
        position: skyzfs_crypt::SlotPosition,
    },
    /// An encrypted volume whose key could not be had (no `sb.copy`, and
    /// object storage did not give `sb/0`), served with no upload under
    /// `--serve-without-upload`.
    Unavailable,
}

impl Key {
    /// The key the uploads, the fetcher and the channel's `look` take
    /// (M4.5f step f3): an unlocked volume's, and none for a plain volume
    /// or one whose key could not be had.
    pub fn lineage_key(&self) -> Option<Arc<LineageKey>> {
        match self {
            Key::Unlocked { key, .. } => Some(Arc::clone(key)),
            Key::Plain | Key::Unavailable => None,
        }
    }
}

/// Who unlocks a volume, and with what: `serve`'s start, or `accept-refs`
/// (step f4) and the key commands (step f6) in their own process.
#[derive(Debug, Clone, Copy)]
pub struct Unlocker<'a> {
    /// The volume's directory.
    pub dir: &'a Path,
    /// The passphrase's source, the slot and the KDF lock.
    pub key: &'a crate::cli::KeyOptions,
    /// Whether a volume whose key cannot be had is served with no upload.
    pub serve_without_upload: bool,
    /// The command, as the KDF lock's holder names it.
    pub command: &'static str,
}

impl<'a> Unlocker<'a> {
    /// `serve`'s.
    pub fn of_serve(serve: &'a Serve) -> Self {
        Self {
            dir: &serve.dir,
            key: &serve.key,
            serve_without_upload: serve.serve_without_upload,
            command: "serve",
        }
    }
}

/// An encrypted volume's key from its `sb.copy` (or `sb/0`) and the
/// passphrase `by` gives, with its `refs.mark` read: steps 3 to 5 of
/// `serve`'s start, for a command that unlocks in its own process
/// (`accept-refs`, step f4; the key commands, step f6). Every failure of the note's steps 3 to 5 is
/// [`Exit::DoesNotOpen`].
pub fn unlock_by(
    by: &Unlocker<'_>,
    steps: &mut dyn Steps,
    kdf: &dyn Kdf,
    remote: &Remote,
    encryption: &Encryption,
) -> Result<Key, Refused> {
    unlock(by, steps, kdf, remote, encryption)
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

impl From<String> for Refused {
    /// Words with exit 1: what is neither a usage error nor exit 19.
    fn from(why: String) -> Self {
        refused(Exit::Error, why)
    }
}

fn refused(exit: Exit, why: impl Into<String>) -> Refused {
    Refused {
        exit,
        why: why.into(),
    }
}

/// The exit of a status `skyzfs_keys` gives: 2, 19, else 1.
pub(crate) fn exit_of(status: u8) -> Exit {
    match status {
        skyzfs_keys::exit::USAGE => Exit::Usage,
        skyzfs_keys::exit::DOES_NOT_OPEN => Exit::DoesNotOpen,
        _ => Exit::Error,
    }
}

/// Steps 1 to 6 of `serve`'s start (the module's docs), with `kdf` for
/// the unlock: `skyzfs_crypt::Argon2id`, or a test's stub.
pub fn prepare(serve: &Serve, steps: &mut dyn Steps, kdf: &dyn Kdf) -> Result<Started, Refused> {
    steps.not_dumpable().map_err(|e| {
        refused(
            Exit::Error,
            format!("the daemon cannot be made not dumpable (PR_SET_DUMPABLE): {e}"),
        )
    })?;
    steps.done(Step::NotDumpable);
    look(&serve.dir)?;
    let remote = crate::remote::read(&serve.dir).map_err(|why| refused(Exit::Error, why))?;
    steps.done(Step::Remote);
    let after_lock = plant::planted(plant::Plant::KdfAfterLock);
    if after_lock {
        lock_memory(serve, steps)?;
    }
    let key = match remote.as_ref().and_then(|r| r.encryption.map(|e| (r, e))) {
        None => plain(serve)?,
        Some((remote, encryption)) => {
            unlock(&Unlocker::of_serve(serve), steps, kdf, remote, &encryption)?
        }
    };
    if !after_lock {
        lock_memory(serve, steps)?;
    }
    Ok(Started { remote, key })
}

/// The quick look of step 1: the directory holds a volume file.
fn look(dir: &Path) -> Result<(), Refused> {
    if dir.join(VOLUME_NAME).is_file() {
        return Ok(());
    }
    if dir.join(LEGACY_NAME).is_file() {
        return Err(refused(
            Exit::Error,
            format!("{}: {}", dir.display(), VolumeError::Legacy),
        ));
    }
    Err(refused(
        Exit::Error,
        format!("{} holds no volume", dir.display()),
    ))
}

/// Step 6: memory locked, or a warning where `--unsafe-allow-unlocked-
/// memory` takes it unlocked.
fn lock_memory(serve: &Serve, steps: &mut dyn Steps) -> Result<(), Refused> {
    match steps.lock_all_memory() {
        Ok(()) => {}
        Err(e) if serve.allow_unlocked_memory => {
            steps.say(&format!("warning: memory is not locked ({e})"));
        }
        Err(e) => {
            return Err(refused(
                Exit::Error,
                format!("the daemon's memory cannot be locked: {e}"),
            ))
        }
    }
    steps.done(Step::MemoryLocked);
    Ok(())
}

/// A volume whose `remote` names no encryption, or that has none: no
/// passphrase source is taken, and an `sb.copy` beside it is refused
/// (an encrypted volume's `remote` replaced by one of version 1).
fn plain(serve: &Serve) -> Result<Key, Refused> {
    let dir = serve.dir.display();
    if serve.key.source.is_some() {
        return Err(refused(
            Exit::Usage,
            format!(
                "{dir}: a passphrase source is given, and the volume's file remote names no \
                 encryption (or it has none): a plain volume takes none"
            ),
        ));
    }
    if std::fs::symlink_metadata(serve.dir.join(SB_COPY)).is_ok() {
        return Err(refused(
            Exit::Usage,
            format!(
                "{dir}: the file {SB_COPY} is an encrypted volume's, and the volume's file \
                 remote names no encryption (or it has none): refused, as a remote that does \
                 not pin the volume's key"
            ),
        ));
    }
    Ok(Key::Plain)
}

/// Steps 3 and 4 of an encrypted volume (the module's docs).
fn unlock(
    serve: &Unlocker<'_>,
    steps: &mut dyn Steps,
    kdf: &dyn Kdf,
    remote: &Remote,
    encryption: &Encryption,
) -> Result<Key, Refused> {
    let dir = serve.dir.display();
    let Some(source) = &serve.key.source else {
        return Err(refused(
            Exit::Usage,
            format!(
                "{dir}: the volume's file remote names encryption: give its passphrase \
                 (--passphrase-file, --passphrase-env, --passphrase-stdin or \
                 --recovery-key-file)"
            ),
        ));
    };
    let unlocking =
        skyzfs_keys::read(source).map_err(|e| refused(exit_of(e.exit_status()), e.to_string()))?;
    steps.done(Step::Passphrase);
    if plant::planted(plant::Plant::SecretInLog) {
        let len = unlocking.passphrase().as_bytes().len();
        steps.say(&format!("read a passphrase of {len} bytes"));
    }
    let volume = FsDir::new(serve.dir)
        .map_err(|e| e.to_string())
        .and_then(|fs| Volume::read(&fs).map_err(|e| e.to_string()))
        .map_err(|e| refused(Exit::Error, format!("{dir}: {e}")))?;
    let (bytes, from_store) = match read_sb_copy(serve.dir)? {
        Some(bytes) => {
            steps.done(Step::SbCopy);
            (bytes, false)
        }
        None => {
            steps.done(Step::SbAsked);
            let why = match steps.superblock(remote) {
                Ok(Some(bytes)) => Ok(bytes),
                Ok(None) => Err("object storage holds no superblock (sb/0) of the volume".into()),
                Err(e) => Err(format!(
                    "object storage did not give the volume's superblock ({e})"
                )),
            };
            match why {
                Ok(bytes) => (bytes, true),
                Err(why) => {
                    drop(unlocking);
                    return no_key(serve, steps, &volume, &why);
                }
            }
        }
    };
    opened(
        serve, steps, kdf, remote, encryption, &volume, unlocking, bytes, from_store,
    )
}

/// Steps 3 to 5 of the note on `bytes`, then the fields acted on, and
/// `sb.copy` written where `bytes` came from object storage.
#[allow(clippy::too_many_arguments)]
fn opened(
    serve: &Unlocker<'_>,
    steps: &mut dyn Steps,
    kdf: &dyn Kdf,
    remote: &Remote,
    encryption: &Encryption,
    volume: &Volume,
    unlocking: skyzfs_keys::Unlocking,
    bytes: Vec<u8>,
    from_store: bool,
) -> Result<Key, Refused> {
    let dir = serve.dir.display();
    if plant::planted(plant::Plant::ActBeforeMac) {
        if let Some(size) = bytes.get(24..32) {
            let mut be = [0u8; 8];
            be.copy_from_slice(size);
            let size = u64::from_be_bytes(be);
            if size != volume.size {
                return Err(refused(
                    Exit::Error,
                    format!(
                        "{dir}: {SB_COPY} is of a volume of {size} bytes, not {}",
                        volume.size
                    ),
                ));
            }
        }
    }
    let expect = if plant::planted(plant::Plant::TrustBucketScheme) {
        None
    } else {
        Some(&encryption.expect)
    };
    let opening = Opening {
        kdf,
        lock: &serve.key.lock,
        holder: Holder {
            command: serve.command,
            volume: &remote.name,
        },
        volume: remote.id,
        slot: serve.key.slot,
        expect,
    };
    let unlocked = opening
        .unlock(unlocking, &bytes, &mut |line| steps.say(line))
        .map_err(|e| refused(exit_of(e.exit_status()), e.to_string()))?;
    steps.done(Step::Unlocked);
    let key = &unlocked.key;
    if (key.suite(), key.frame()) != (encryption.suite, encryption.frame) {
        return Err(refused(
            Exit::DoesNotOpen,
            skyzfs_keys::UnlockError::DoesNotOpen.to_string(),
        ));
    }
    let size = unlocked.superblock.plain().size;
    if size != volume.size {
        return Err(refused(
            Exit::Error,
            format!(
                "{dir}: the volume's superblock is of a volume of {size} bytes, and the volume \
                 holds {}",
                volume.size
            ),
        ));
    }
    if from_store {
        skyzfs_keys::write_replacing(serve.dir, SB_COPY, unlocked.superblock.bytes())
            .map_err(|e| refused(Exit::Error, format!("{dir}: writing {SB_COPY}: {e}")))?;
        steps.done(Step::SbCopyWritten);
    }
    let mark = mark_of(serve.dir, remote, &unlocked.key)?;
    Ok(Key::Unlocked {
        key: Arc::new(unlocked.key),
        superblock: Box::new(unlocked.superblock),
        kdf_unlocked: unlocked.kdf_unlocked,
        mark: mark.map(Box::new),
        position: unlocked.position,
    })
}

/// `refs.mark` in `dir`, of the volume of `remote` under `key` (step 5,
/// step f4): `None` where there is none; refused with exit 2 where it is
/// not a mark or is another volume's, lineage's or key's, and exit 1
/// where it cannot be read.
fn mark_of(
    dir: &Path,
    remote: &Remote,
    key: &LineageKey,
) -> Result<Option<skyzfs_upload::mark::MarkFile>, Refused> {
    use skyzfs_upload::mark::{read_mark, MarkError};
    let shown = dir.display();
    let identity = crate::encrypted::identity_of(remote.id, key)
        .map_err(|e| refused(Exit::Error, format!("{shown}: the key's check value: {e}")))?;
    let mark = match read_mark(&crate::encrypted::DirFiles(dir.to_path_buf())) {
        Ok(mark) => mark,
        Err(MarkError::Io(e)) => return Err(refused(Exit::Error, format!("{shown}: {e}"))),
        Err(e) => {
            return Err(refused(
                Exit::Usage,
                format!("{shown}: {e}: remove it only after checking where it came from"),
            ))
        }
    };
    if let Some(why) = mark.as_ref().and_then(|mark| mark.foreign(&identity)) {
        return Err(refused(
            Exit::Usage,
            format!(
                "{shown}: refs.mark is not this volume's ({why}): it was copied from another \
                 volume's directory; serve refuses it, and create or clone replaces it"
            ),
        ));
    }
    Ok(mark)
}

/// No `sb.copy` and no `sb/0` (`why`): refused, or served with no
/// upload under `--serve-without-upload` (the plan's Q6), but never a
/// `cache` volume, whose absent blocks are read with the key.
fn no_key(
    serve: &Unlocker<'_>,
    steps: &mut dyn Steps,
    volume: &Volume,
    why: &str,
) -> Result<Key, Refused> {
    let dir = serve.dir.display();
    let missing = format!("{dir}: the file {SB_COPY} is missing, and {why}");
    if volume.policy == Policy::Cache {
        return Err(refused(
            Exit::Error,
            format!(
                "{missing}: the volume's key cannot be had, and a cache volume reads its \
                 absent blocks with it; run skyzfsd key restore-header, or serve again once \
                 object storage answers"
            ),
        ));
    }
    if !serve.serve_without_upload {
        return Err(refused(
            Exit::Error,
            format!(
                "{missing}: the volume's key cannot be had, and no KDF runs once memory is \
                 locked; run skyzfsd key restore-header, serve again once object storage \
                 answers, or give --serve-without-upload to serve the pool with no upload"
            ),
        ));
    }
    steps.say(&format!(
        "warning: {missing}: the volume's key cannot be had; served with no upload \
         (--serve-without-upload)"
    ));
    Ok(Key::Unavailable)
}

/// `sb.copy`'s bytes, `None` where the directory has none; at most
/// [`SB_COPY_READ`] of them.
pub(crate) fn read_sb_copy(dir: &Path) -> Result<Option<Vec<u8>>, Refused> {
    let path = dir.join(SB_COPY);
    let failed = |e: io::Error| refused(Exit::Error, format!("{}: {e}", path.display()));
    let file = match std::fs::File::open(&path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(failed(e)),
    };
    let mut bytes = Vec::with_capacity(SSUP_V3_LEN + 1);
    file.take(SB_COPY_READ)
        .read_to_end(&mut bytes)
        .map_err(failed)?;
    Ok(Some(bytes))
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
