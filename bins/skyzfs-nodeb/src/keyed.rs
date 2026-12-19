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
//! - Neither: until step f10, read as `--plain` (the plan's §6.1); f10
//!   refuses it with exit 2 and no request.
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
use skynbd_format::{NewSuperblock, Superblock};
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

/// How the command reads the volume: the choice on its command line.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum Choice {
    /// Neither `--plain` nor a source: plain until f10.
    #[default]
    Neither,
    /// `--plain`.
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
    match (refs.expectation(), vol.expectation()) {
        (RefExpectation::Plain, RefExpectation::Plain) => Ok(()),
        _ => Err("agreement of a sealed refs store: not built".to_string()),
    }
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
    let _ = (store, name, command, path, kdf, say);
    Err(Failure::from("--passphrase-file: not built".to_string()))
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
    let _ = (name, id, size, args, kdf, say);
    Err(Failure::from("put of an encrypted volume: not built".to_string()))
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
    let kept = || match &new.recovery {
        Some(path) => format!(" The recovery key file {} is kept", path.display()),
        None => String::new(),
    };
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
            Err(Failure::from(format!(
                "the volume {name} exists already (its superblock {at} is another's): put makes \
                 a new volume. Nothing was made"
            )))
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
