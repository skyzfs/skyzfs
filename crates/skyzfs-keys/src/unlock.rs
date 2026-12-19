//! The unlock (the plan's §1.2, the note's §3.1): which slot a passphrase
//! is tried on, and steps 3 to 5 under the node's KDF lock.
//!
//! **The order**, the same for every program: the slot choice (`--slot
//! N` against the recovery key file's position) before anything is read;
//! the superblock's parse (step 3's bounds, no KDF on a field out of
//! them) before the lock; the lock; steps 3 to 5
//! (`UnverifiedSuperblock::unlock`); the passphrase cleared; the lock
//! released. Every failure of steps 3 to 5, the parse's included, is
//! [`UnlockError::DoesNotOpen`], one message and exit 19; a KDF that
//! could not run (no memory for it) is [`UnlockError::Kdf`], exit 1.

use skynbd_format::{FormatError, UnverifiedSuperblock, VerifiedSuperblock};
use skynbd_types::VolumeId;
use skyzfs_crypt::{CryptError, Expectation, Kdf, LineageKey, SlotChoice, SlotPosition};

use crate::exit;
use crate::lock::{acquire, Holder, Lock, LockConfig, LockError};
use crate::plant::{planted, Plant};
use crate::source::Unlocking;

/// An unlock refused.
#[derive(Debug, thiserror::Error)]
pub enum UnlockError {
    /// Steps 3 to 5 failed, whichever: the same words for each (exit 19).
    #[error("the passphrase does not open this volume, or its header is damaged")]
    DoesNotOpen,
    /// `--slot` and the recovery key file name two positions (exit 2).
    #[error("--slot {slot} and the recovery key file's position {file} disagree")]
    SlotDisagrees {
        /// The recovery key file's position.
        file: u8,
        /// `--slot`.
        slot: u8,
    },
    /// The node's KDF lock refused (exit 2).
    #[error(transparent)]
    Lock(#[from] LockError),
    /// The KDF could not run, a failure that is not a verdict on the
    /// passphrase or the header (exit 1).
    #[error("the KDF could not run: {0}")]
    Kdf(String),
}

impl UnlockError {
    /// Its exit status: 19 for [`UnlockError::DoesNotOpen`]
    /// ([`exit::DOES_NOT_OPEN`]), 2 for a slot choice or the lock, 1 for
    /// a KDF that could not run.
    pub fn exit_status(&self) -> u8 {
        match self {
            UnlockError::DoesNotOpen => exit::DOES_NOT_OPEN,
            UnlockError::SlotDisagrees { .. } => exit::USAGE,
            UnlockError::Lock(e) => e.exit_status(),
            UnlockError::Kdf(_) => exit::ERROR,
        }
    }
}

/// Which slot to try: `--slot N` (`slot`), or the position the source
/// names (the recovery key file's), each alone `At` it; both, `At` it
/// where they agree and refused where they do not; neither, `Each`, in
/// position order (the note's §3.1).
pub fn slot_choice(
    slot: Option<SlotPosition>,
    unlocking: &Unlocking,
) -> Result<SlotChoice, UnlockError> {
    let choice = match (slot, unlocking.position()) {
        (Some(s), Some(f)) if s != f => {
            return Err(UnlockError::SlotDisagrees {
                file: f.get(),
                slot: s.get(),
            })
        }
        (Some(s), _) | (None, Some(s)) => SlotChoice::At(s),
        (None, None) => SlotChoice::Each,
    };
    if planted(Plant::SlotHintIgnored) {
        return Ok(SlotChoice::Each);
    }
    Ok(choice)
}

/// What an unlock is for: the KDF, the lock, the volume (as the reader
/// derived its id itself), `--slot`, and the expectation where the reader
/// has one (node A's `remote`; node B has none).
pub struct Opening<'a> {
    /// The KDF: `skyzfs_crypt::Argon2id`, or a test's stub.
    pub kdf: &'a dyn Kdf,
    /// The node's KDF lock.
    pub lock: &'a LockConfig,
    /// Who takes the lock.
    pub holder: Holder<'a>,
    /// The volume whose superblock it is.
    pub volume: VolumeId,
    /// `--slot N`.
    pub slot: Option<SlotPosition>,
    /// What the reader expects of the key (B1).
    pub expect: Option<&'a Expectation>,
}

/// An unlock that held: the verified superblock, the key with its
/// context, and whether the KDF ran without the node's lock.
#[derive(Debug)]
pub struct Unlocked {
    /// The superblock, its MAC checked for the volume.
    pub superblock: VerifiedSuperblock,
    /// The volume key with its context.
    pub key: LineageKey,
    /// The KDF ran without the node's lock (`serve`'s `kdf_unlocked`).
    pub kdf_unlocked: bool,
    /// The position whose slot the passphrase opened (the slot a `key
    /// change` replaces, M4.5f step f6).
    pub position: SlotPosition,
}

impl Opening<'_> {
    /// Steps 3 to 5 of `superblock` (an SSUP v3's bytes: `sb.copy`, or
    /// `sb/0`) with `unlocking`, in the module's order. `say` is given the
    /// lock's warning (no directory to be made) and its waiter's line.
    /// The passphrase is cleared, and the lock released, before this
    /// returns, whatever it returns.
    pub fn unlock(
        &self,
        unlocking: Unlocking,
        superblock: &[u8],
        say: &mut dyn FnMut(&str),
    ) -> Result<Unlocked, UnlockError> {
        let choice = slot_choice(self.slot, &unlocking)?;
        let parsed =
            UnverifiedSuperblock::parse(superblock).map_err(|_| UnlockError::DoesNotOpen)?;
        let lock = acquire(self.lock, &self.holder, say)?;
        if let Lock::Unlocked { why } = &lock {
            say(why);
        }
        let kdf_unlocked = lock.unlocked();
        let opened = parsed.unlock_slot(
            self.kdf,
            unlocking.passphrase(),
            self.volume,
            choice,
            self.expect,
        );
        drop(unlocking);
        drop(lock);
        match opened {
            Ok((superblock, key, position)) => Ok(Unlocked {
                superblock,
                key,
                kdf_unlocked,
                position,
            }),
            Err(FormatError::Crypt(CryptError::Kdf(why))) => Err(UnlockError::Kdf(why)),
            Err(_) => Err(UnlockError::DoesNotOpen),
        }
    }
}
