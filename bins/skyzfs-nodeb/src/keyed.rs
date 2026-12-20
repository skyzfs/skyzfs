//! Node B and an encrypted volume (M4.5f step f8; the daemon plan's
//! §1.9, `docs/skyzfs-m4-encryption-daemon-plan.md`).
//!
//! Every command takes one choice of how it reads the volume:
//!
//! - `--passphrase-file PATH`: the volume is encrypted. The process is
//!   made not dumpable, then the passphrase is read (`skyzfs_keys::read`:
//!   a regular file of this user with no group or other bit, one
//!   trailing newline stripped, refused empty) before any request. Then
//!   `sb/0` is read, and the passphrase opens it with no expectation
//!   (node B has no `remote`: the note's §4.2), under the node's KDF lock
//!   (`--kdf-lock-dir`, `--kdf-lock-wait-s`), on the slot `--slot N`
//!   names or on each in turn. A plain superblock is refused (exit 2)
//!   before any KDF; every failure of steps 3 to 5 is exit 19 with the
//!   same words ([`skyzfs_keys::exit::DOES_NOT_OPEN`]). The refs store is
//!   then sealed under the key (`ObjectRefStore::expecting`), and every
//!   engine the command opens carries it.
//! - `--plain`: the volume is plain; nothing more is read. Its refs
//!   store and its engines refuse an encrypted volume's objects by their
//!   version.
//! - Neither: refused (exit 2, step f10 of the plan), before anything is
//!   read and with no request ([`NEITHER`]).
//!
//! `put` makes the volume: with a passphrase, an encrypted one as
//! `skyzfsd create` makes one with no local files (the plan's §1.6 step
//! 2, then `Engine::create_reserved`), with `--recovery-key-file PATH`
//! (a new recovery key file, its slot at position 1) or
//! `--no-recovery-key`. `bucket` opens no volume.
//!
//! **Every store agrees with its volume** (the engine plan's B2, D-T16):
//! a tool that writes refs with no engine open, and a read that takes a
//! reader's pin, compares its refs store's expectation with the
//! volume's ([`agree`]) before its first request.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use skynbd_engine::{Encryption, EngineConfig};
use skynbd_format::{Codec, NewSuperblock, Superblock};
use skynbd_refs::{ObjectRefStore, RefExpectation, RefStore};
use skynbd_store::{ObjectStore, Precondition, StoreError};
use skynbd_types::VolumeId;
use skyzfs_crypt::{
    make_passphrase_slot, FrameSize, Kdf, KeyId, LineageKey, Passphrase, Slot, SlotParams,
    SlotPosition, Suite, VolumeKey, SLOT_POSITIONS,
};
use skyzfs_keys::{exit, Holder, Lock, LockConfig, Opening, RecoveryFile, Source, Unlocking};

use plant::{planted, Plant};

/// The operator's slot of a volume `put` makes, as `skyzfsd create`'s.
const OPERATOR_SLOT: u8 = 0;

/// The recovery key's slot of a volume `put` makes, as `skyzfsd create`'s.
const RECOVERY_SLOT: u8 = 1;

/// The words of a command given neither `--plain` nor
/// `--passphrase-file` (step f10): a usage error, exit 2, no request.
pub(crate) const NEITHER: &str = "give --plain for a plain volume or --passphrase-file PATH \
                                  for an encrypted one: a command with neither is refused, \
                                  and nothing was read or asked";

/// How the command reads the volume: the choice on its command line,
/// which is required ([`NEITHER`]). The default is only the parser's
/// start: it sets the choice given, or refuses the command line.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum Choice {
    /// `--plain`.
    #[default]
    Plain,
    /// `--passphrase-file PATH`.
    Passphrase(PathBuf),
}

/// `put`'s recovery key: `--recovery-key-file PATH` or `--no-recovery-key`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Recovery {
    /// A new recovery key file at the path, its slot at position 1.
    File(PathBuf),
    /// No recovery key.
    None,
}

/// The key's options of a command.
#[derive(Debug, Clone, Default)]
pub(crate) struct KeyArgs {
    /// The choice.
    pub(crate) choice: Choice,
    /// `--slot N`: the one slot tried.
    pub(crate) slot: Option<SlotPosition>,
    /// `--kdf-lock-dir DIR`.
    pub(crate) lock_dir: Option<PathBuf>,
    /// `--kdf-lock-wait-s N`.
    pub(crate) lock_wait_s: Option<u64>,
    /// `put`'s recovery key.
    pub(crate) recovery: Option<Recovery>,
}

impl KeyArgs {
    /// Whether a passphrase source is given.
    pub(crate) fn has_source(&self) -> bool {
        matches!(self.choice, Choice::Passphrase(_))
    }

    /// The node's KDF lock the options name.
    fn lock(&self) -> Result<LockConfig, Failure> {
        LockConfig::new(self.lock_dir.clone(), self.lock_wait_s)
            .map_err(|e| Failure::new(e.exit_status(), e.to_string()))
    }
}

/// A command that failed: its exit status and its words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Failure {
    /// The exit status.
    pub(crate) code: u8,
    /// What went wrong.
    pub(crate) why: String,
}

impl Failure {
    /// A failure with `code`.
    pub(crate) fn new(code: u8, why: impl Into<String>) -> Self {
        Self {
            code,
            why: why.into(),
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.why)
    }
}

/// Node B's own error (a store that does not answer, a usage error, the
/// local file): exit 2, as before M4.5f.
impl From<String> for Failure {
    fn from(why: String) -> Self {
        Self::new(exit::USAGE, why)
    }
}

/// A volume as node B opened it: its id, and the key its passphrase
/// opened, none for a plain volume.
#[derive(Clone)]
pub(crate) struct Volume {
    /// The volume's id.
    pub(crate) id: VolumeId,
    /// The lineage key, where the volume is encrypted.
    pub(crate) key: Option<Arc<LineageKey>>,
}

impl std::fmt::Debug for Volume {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Volume")
            .field("id", &self.id)
            .field("key_id", &self.key.as_ref().map(|k| k.key_id()))
            .finish()
    }
}

impl Volume {
    /// A plain volume.
    pub(crate) fn plain(id: VolumeId) -> Self {
        Self { id, key: None }
    }

    /// An encrypted volume under `key`.
    pub(crate) fn sealed(id: VolumeId, key: Arc<LineageKey>) -> Self {
        Self { id, key: Some(key) }
    }

    /// What its refs store must read and write.
    pub(crate) fn expectation(&self) -> RefExpectation {
        match &self.key {
            None => RefExpectation::Plain,
            Some(key) => RefExpectation::of_key(key),
        }
    }

    /// Its engines' encryption.
    pub(crate) fn encryption(&self) -> Encryption {
        match &self.key {
            None => Encryption::Plain,
            Some(key) => Encryption::Sealed(Arc::clone(key)),
        }
    }

    /// The engine's configuration for every open of node B: no emap is
    /// ever taken (M4.5b, the encryption design's §1), so each open walks
    /// the tree and checks every node's hash; the volume's encryption.
    /// A plain `put` still writes an emap at its snapshot
    /// (`Engine::snapshot_create`), which no SkyZFS open reads; an
    /// encrypted one writes none (M4.5e5).
    pub(crate) fn engine_config(&self) -> EngineConfig {
        EngineConfig {
            use_emap: false,
            encryption: self.encryption(),
            ..EngineConfig::default()
        }
    }

    /// Its refs store over `store`: sealed under its key, or plain.
    pub(crate) fn refs<S: ObjectStore>(&self, store: S) -> Arc<ObjectRefStore<S>> {
        Arc::new(ObjectRefStore::expecting(store, self.key.clone()))
    }
}

/// The refs store `refs` against the volume `vol` (D-T16): refused with
/// no request made where the store reads the other kind of refs object.
pub(crate) fn agree<R: RefStore + ?Sized>(refs: &R, vol: &Volume) -> Result<(), String> {
    if planted(Plant::NoAgreement) {
        return Ok(());
    }
    let (have, want) = (refs.expectation(), vol.expectation());
    if have != want {
        return Err(format!(
            "the refs store expects {have:?} and the volume's refs are {want:?}: no request made"
        ));
    }
    Ok(())
}

/// The words of a plain superblock given a passphrase.
fn plain_words(name: &str) -> String {
    format!(
        "the volume {name} is plain (its superblock is not encrypted): it takes no passphrase; \
         give --plain"
    )
}

/// The words of an encrypted volume read as plain.
pub(crate) const ENCRYPTED_WORDS: &str =
    "the volume is encrypted: --plain does not read it; give --passphrase-file";

/// Whether `bytes` are a plain superblock (SSUP v2), as `skyzfsd` tells it.
fn plain_superblock(bytes: &[u8]) -> bool {
    bytes.get(4..6) == Some(&2u16.to_le_bytes()[..])
}

/// The passphrase of `args`' source: read before any request.
fn passphrase(path: &Path) -> Result<Unlocking, Failure> {
    skyzfs_keys::read(&Source::File(path.to_path_buf()))
        .map_err(|e| Failure::new(e.exit_status(), e.to_string()))
}

/// The volume `name` (id `id`) of `store` as `args` choose to read it,
/// as `command`: plain with no request; with a passphrase, `sb/0`
/// opened as the module's docs say. `say` is given the lock's lines.
pub(crate) async fn volume<S: ObjectStore>(
    store: &S,
    (name, id): (&str, VolumeId),
    command: &str,
    args: &KeyArgs,
    kdf: &dyn Kdf,
    say: &mut dyn FnMut(&str),
) -> Result<Volume, Failure> {
    let Choice::Passphrase(path) = &args.choice else {
        return Ok(Volume::plain(id));
    };
    let lock = args.lock()?;
    let unlocking = passphrase(path)?;
    let at = skynbd_engine::keys::superblock(id, 0);
    let bytes = match store.get(&at, None).await {
        Ok(bytes) => bytes,
        Err(StoreError::NotFound(_)) => {
            return Err(Failure::from(format!(
                "object storage holds no superblock ({at}) of the volume {name}: there is \
                 nothing to open"
            )))
        }
        Err(e) => return Err(Failure::from(format!("{at}: {e}"))),
    };
    if plain_superblock(&bytes) && !planted(Plant::PlainNotChecked) {
        return Err(Failure::from(plain_words(name)));
    }
    let slot = if planted(Plant::SlotDropped) {
        None
    } else {
        args.slot
    };
    let opening = Opening {
        kdf,
        lock: &lock,
        holder: Holder {
            command,
            volume: name,
        },
        volume: id,
        slot,
        expect: None,
    };
    let unlocked = opening
        .unlock(unlocking, &bytes, say)
        .map_err(|e| Failure::new(e.exit_status(), e.to_string()))?;
    Ok(Volume::sealed(id, Arc::new(unlocked.key)))
}

/// A volume `put` makes encrypted, before any request: its key, S (its
/// superblock of generation 1, the operator's slot at 0 and the
/// recovery key's at 1 where one is asked for), and the recovery key
/// file written.
pub(crate) struct NewVolume {
    /// The volume, under its new key.
    pub(crate) vol: Volume,
    /// S.
    pub(crate) superblock: Vec<u8>,
    /// The recovery key file this run wrote.
    pub(crate) recovery: Option<PathBuf>,
}

impl NewVolume {
    /// What a failure after the volume was made says it left: the
    /// recovery key file this run wrote, or nothing.
    pub(crate) fn kept(&self) -> String {
        match &self.recovery {
            Some(path) => format!(" The recovery key file {} is kept", path.display()),
            None => String::new(),
        }
    }
}

/// `put`'s new encrypted volume `name` (id `id`) of `size` bytes, as
/// `skyzfsd create`'s first attempt makes one with no local files but
/// the recovery key file: a new volume key of the lineage `id` (key id
/// 1, suite 1, frames of 64 KiB), the slots made under the node's KDF
/// lock, S, the recovery key file (mode 0400, `O_EXCL`). Nothing is
/// asked of object storage.
pub(crate) fn new_volume(
    (name, id): (&str, VolumeId),
    size: u64,
    args: &KeyArgs,
    kdf: &dyn Kdf,
    say: &mut dyn FnMut(&str),
) -> Result<NewVolume, Failure> {
    let Choice::Passphrase(path) = &args.choice else {
        return Err(Failure::from(
            "put of an encrypted volume needs --passphrase-file".to_string(),
        ));
    };
    let Some(recovery) = &args.recovery else {
        return Err(Failure::from(
            "put with --passphrase-file needs --recovery-key-file PATH or --no-recovery-key"
                .to_string(),
        ));
    };
    let lock = args.lock()?;
    let unlocking = passphrase(path)?;
    let failed = |what: &str, e: &dyn std::fmt::Display| {
        Failure::new(exit::ERROR, format!("{what}: {e}. Nothing was made"))
    };
    let key = Arc::new(LineageKey::new(
        VolumeKey::generate().map_err(|e| failed("a new volume key", &e))?,
        id.0.to_bytes(),
        KeyId::FIRST,
        Suite::One,
        FrameSize::K64,
    ));
    let recovery_pass = match recovery {
        Recovery::File(_) => Some(
            skyzfs_keys::generate_passphrase().map_err(|e| failed("a recovery passphrase", &e))?,
        ),
        Recovery::None => None,
    };
    let position = |n: u8| SlotPosition::new(n).ok_or_else(|| failed("a slot", &"no position"));
    let mut slots: [Option<Slot>; SLOT_POSITIONS] = Default::default();
    {
        let command = "skyzfs-nodeb put";
        let held = skyzfs_keys::acquire(
            &lock,
            &Holder {
                command,
                volume: name,
            },
            say,
        )
        .map_err(|e| Failure::new(e.exit_status(), e.to_string()))?;
        if let Lock::Unlocked { why } = &held {
            say(why);
        }
        let slot = |pass: &Passphrase, at: u8, params: SlotParams| {
            make_passphrase_slot(kdf, pass, &key, position(at)?, params)
                .map_err(|e| failed("a slot", &e))
        };
        slots[usize::from(OPERATOR_SLOT)] = Some(slot(
            unlocking.passphrase(),
            OPERATOR_SLOT,
            SlotParams::DEFAULT,
        )?);
        if let Some(pass) = &recovery_pass {
            slots[usize::from(RECOVERY_SLOT)] =
                Some(slot(pass, RECOVERY_SLOT, SlotParams::GENERATED)?);
        }
        drop(unlocking);
        drop(held);
    }
    let created_at_ms = now_ms();
    let superblock = NewSuperblock {
        plain: Superblock {
            vol_id: id,
            size,
            format_major: 1,
            created_at_ms,
            shard_bytes: EngineConfig::default().shard_bytes,
        },
        generation: 1,
        slots,
    }
    .encode(&key, id)
    .map_err(|e| failed("the superblock", &e))?;
    let written = match (recovery, &recovery_pass) {
        (Recovery::File(path), Some(pass)) => {
            RecoveryFile {
                volume: name.to_owned(),
                id,
                position: position(RECOVERY_SLOT)?,
                superblock: superblock.clone(),
            }
            .write(path, pass)
            .map_err(|e| {
                Failure::from(format!(
                    "{}: the recovery key file could not be made ({e}). Nothing was made",
                    path.display()
                ))
            })?;
            Some(path.clone())
        }
        _ => None,
    };
    Ok(NewVolume {
        vol: Volume::sealed(id, key),
        superblock,
        recovery: written,
    })
}

/// The time now, in Unix milliseconds, as a superblock records it.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

/// The words of a `put` onto a name whose `sb/0` is another volume's.
fn taken(name: &str, at: &str) -> Failure {
    Failure::from(format!(
        "the volume {name} exists already (its superblock {at} is another's): put makes a new \
         volume. Nothing was made"
    ))
}

/// The bytes of a sector: a volume's size is a nonzero multiple of it.
const SECTOR: u64 = 512;

/// `put`'s image of `size` bytes, checked before anything is made or
/// asked (the review of #362): a volume's size is a nonzero multiple of
/// 512, the rule of the engine's `geometry`, which refuses any other only
/// after `sb/0` is reserved.
pub(crate) fn volume_size(image: &str, size: u64) -> Result<(), Failure> {
    if size == 0 || !size.is_multiple_of(SECTOR) {
        return Err(Failure::from(format!(
            "{image}: {size} bytes is not a volume's size (a nonzero multiple of {SECTOR}). \
             Nothing was made"
        )));
    }
    Ok(())
}

/// A plain volume's `sb/0` put where there is none (`IfNoneMatch`,
/// the review of #362): `Engine::create_volume` puts its superblock
/// unconditionally, so without this a plain `put` onto a name that holds
/// a volume, encrypted or plain, overwrites its superblock before the
/// refs refuse it. On a 412 `sb/0` is read back and taken only where it
/// is these bytes (this put's own reply lost); anything else is another
/// volume's, refused, nothing written. `create_volume` then puts its own
/// superblock over the one this run reserved.
pub(crate) async fn reserve_plain<S: ObjectStore>(
    store: &S,
    name: &str,
    id: VolumeId,
    size: u64,
) -> Result<(), Failure> {
    let at = skynbd_engine::keys::superblock(id, 0);
    let superblock = Superblock {
        vol_id: id,
        size,
        format_major: 1,
        created_at_ms: now_ms(),
        shard_bytes: EngineConfig::default().shard_bytes,
    }
    .encode()
    .map_err(|e| Failure::from(format!("the superblock: {e}")))?;
    match store
        .put_if(&at, superblock.clone().into(), Precondition::IfNoneMatch)
        .await
    {
        Ok(_) => Ok(()),
        Err(StoreError::PreconditionFailed(_)) => {
            let there = store
                .get(&at, None)
                .await
                .map_err(|e| Failure::from(format!("{at}: {e}")))?;
            if there[..] == superblock[..] {
                return Ok(());
            }
            let mut refused = taken(name, &at);
            if same_plain_superblock(&there, id, size) {
                refused.why.push_str(&format!(
                    ". It is a plain superblock of this name and size, which a plain put cut off \
                     after it reserved the name also leaves: node B cannot tell the two apart. If \
                     it is that, delete {at} and put again"
                ));
            }
            Err(refused)
        }
        Err(e) => Err(Failure::from(format!("{at}: {e}"))),
    }
}

/// Whether `there` is a plain superblock of the volume `id` and `size`
/// bytes: what a plain `put` of the same name and image leaves where it
/// was cut off after [`reserve_plain`] and before its refs (the review of
/// #362; its `created_at_ms` is its own, so the bytes differ).
fn same_plain_superblock(there: &[u8], id: VolumeId, size: u64) -> bool {
    Superblock::decode(there).is_ok_and(|sb| sb.vol_id == id && sb.size == size)
}

/// S of `new` put where there is none (`IfNoneMatch`): on a 412, `sb/0`
/// read back and taken where it is S (this put's own reply lost);
/// anything else is another volume's, refused, and the recovery key file
/// this run wrote removed. A store error keeps the file and says so.
pub(crate) async fn reserve<S: ObjectStore>(
    store: &S,
    name: &str,
    new: &NewVolume,
) -> Result<(), Failure> {
    let at = skynbd_engine::keys::superblock(new.vol.id, 0);
    let kept = || new.kept();
    match store
        .put_if(
            &at,
            new.superblock.clone().into(),
            Precondition::IfNoneMatch,
        )
        .await
    {
        Ok(_) => Ok(()),
        Err(StoreError::PreconditionFailed(_)) => {
            let there = store
                .get(&at, None)
                .await
                .map_err(|e| Failure::from(format!("{at}: {e}.{}", kept())))?;
            if there[..] == new.superblock[..] {
                return Ok(());
            }
            if let Some(path) = &new.recovery {
                let _ = std::fs::remove_file(path);
            }
            Err(taken(name, &at))
        }
        Err(e) => Err(Failure::from(format!("{at}: {e}.{}", kept()))),
    }
}

pub(crate) mod plant {
    //! The defects step f8's tests plant (a `cfg(test)` thread-local:
    //! no build of node B has them).

    /// A defect a test plants.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Plant {
        /// P-B1 `nodeb-plain-store`: `open` builds `ObjectRefStore::new`
        /// whatever the key. Caught by D-T19.
        PlainStore,
        /// P-B2 `nodeb-no-agreement`: a tool or a reader's pin uses a
        /// refs store of the other kind. Caught by D-T16.
        NoAgreement,
        /// P-B3 `nodeb-slot-dropped`: `--slot` read and not given to the
        /// unlock. Caught by D-T2.
        SlotDropped,
        /// P-B4 `nodeb-passphrase-on-plain`: a plain superblock not
        /// refused before the unlock. Caught by D-T7.
        PlainNotChecked,
        /// P-B5 `nodeb-manifest-as-stored`: `snap-row` holds the stored
        /// `SZMN` to its row, not the manifest it opens to. Caught by
        /// D-T19.
        ManifestAsStored,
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
