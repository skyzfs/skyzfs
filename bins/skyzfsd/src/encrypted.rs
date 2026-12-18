//! The uploads of an encrypted volume with its key (M4.5f step f3,
//! `docs/skyzfs-m4-encryption-daemon-plan.md` §1.4 step 8, §1.10 and
//! §1.12).
//!
//! - **[`Crypto`]**: the key the start unlocked, shared by the uploads'
//!   views, their engine and the fetcher, with what the status says of
//!   it (`encryption`, `key_id`, `kdf_unlocked`, `sb_generation`,
//!   `sb_refused`, `auth_failures_superblock`).
//! - **Step 8** ([`SbCheck`]): before the lease's first take, `sb/0` is
//!   read and held against `sb.copy` with the key already held and **no
//!   KDF**: the same bytes, nothing to do; a superblock that verifies
//!   under the key and the volume's expectation with a higher generation
//!   (a slot changed elsewhere) replaces `sb.copy`, and `sb_generation`
//!   follows; anything else refuses the uploads of this instance
//!   (`sb_refused`), and the pool is still served. An error of object
//!   storage records nothing, and the check is made again before the
//!   next take.
//! - **The status** ([`Crypto::shown`]): the twenty keys of status version 32,
//!   0 on a plain volume; the `refs_*` keys and `accept_refs_refused` from
//!   the volume's refs mark (step f4, [`Crypto::set_mark`]).
//! - **`refs.mark`** ([`DirFiles`], [`identity_of`]): the mark's file in
//!   the volume's directory, written whole, and whose a mark is.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use skynbd_engine::Encryption;
use skynbd_format::{FormatError, UnverifiedSuperblock};
use skynbd_refs::RefExpectation;
use skynbd_store::{ObjectStore, StoreError};
use skynbd_types::VolumeId;
use skyzfs_crypt::{AuthKind, CryptError, Expectation, Kdf, LineageKey};
use skyzfs_ublk::status::EncryptionShown;
use skyzfs_upload::mark::{Identity, Mark, MarkFiles, MARK_FILE};
use skyzfs_upload::{Figures, StartCheck, StartChecked};

use crate::remote::Remote;

/// The file of the verified superblock in the volume's directory (the
/// start's, `crate::start::SB_COPY` on Linux).
pub const SB_COPY: &str = "sb.copy";

/// The key of an encrypted volume, unlocked at the start, and what the
/// status says of it.
#[derive(Debug)]
pub struct Crypto {
    key: Arc<LineageKey>,
    kdf_unlocked: bool,
    sb_generation: AtomicU64,
    sb_refused: AtomicBool,
    auth_superblock: AtomicU64,
    /// The volume's refs mark, once the uploads have made it (step f4).
    mark: OnceLock<Arc<Mark>>,
}

impl Crypto {
    /// `key`, unlocked from an `sb.copy` of `generation`; `kdf_unlocked`
    /// where its KDF ran without the node's lock.
    pub fn new(key: Arc<LineageKey>, generation: u64, kdf_unlocked: bool) -> Arc<Self> {
        Arc::new(Self {
            key,
            kdf_unlocked,
            sb_generation: AtomicU64::new(generation),
            sb_refused: AtomicBool::new(false),
            auth_superblock: AtomicU64::new(0),
            mark: OnceLock::new(),
        })
    }

    /// The volume's refs mark, whose figures the status shows (step f4).
    /// Set once; a second is ignored.
    pub fn set_mark(&self, mark: Arc<Mark>) {
        let _ = self.mark.set(mark);
    }

    /// The volume's refs mark, once set.
    pub fn mark(&self) -> Option<&Arc<Mark>> {
        self.mark.get()
    }

    /// The key.
    pub fn key(&self) -> &Arc<LineageKey> {
        &self.key
    }

    /// The engine's encryption under the key.
    pub fn encryption(&self) -> Encryption {
        Encryption::Sealed(Arc::clone(&self.key))
    }

    /// The generation of `sb.copy` as now verified.
    pub fn sb_generation(&self) -> u64 {
        self.sb_generation.load(Ordering::SeqCst)
    }

    /// Whether step 8 refused the uploads.
    pub fn sb_refused(&self) -> bool {
        self.sb_refused.load(Ordering::SeqCst)
    }

    /// The status's keys of the encryption: the uploader's `figures`
    /// where it has made its driver, and the bytes encryption added to
    /// what was PUT (`put_bytes_crypto`, the meter's).
    pub fn shown(&self, figures: Option<&Figures>, put_bytes_crypto: u64) -> EncryptionShown {
        let mut shown = EncryptionShown::default();
        shown.set("encryption", 1);
        shown.set("key_id", u64::from(self.key.key_id().0));
        shown.set("put_bytes_crypto", put_bytes_crypto);
        shown.set("sb_generation", self.sb_generation());
        shown.set("sb_refused", u64::from(self.sb_refused()));
        shown.set("kdf_unlocked", u64::from(self.kdf_unlocked));
        let superblock = self.auth_superblock.load(Ordering::SeqCst);
        shown.set("auth_failures_superblock", superblock);
        let mut auth_object = 0;
        if let Some(mark) = self.mark() {
            let m = mark.figures();
            shown.set("refs_seq_high", m.seq_high);
            shown.set("refs_seq_mark", m.seq_mark);
            shown.set("refs_replay_refusals_seq", m.refusals[0]);
            shown.set("refs_replay_refusals_body", m.refusals[1]);
            shown.set("refs_replay_refusals_head", m.refusals[2]);
            shown.set("refs_replay_refusals_rows", m.refusals[3]);
            shown.set("refs_refused", u64::from(m.refused));
            shown.set("refs_walk_missing", m.walk_missing);
            shown.set("accept_refs_refused", m.accept_refused);
            auth_object = m.auth_object;
        }
        shown.set("auth_failures_object", auth_object);
        if let Some(figures) = figures {
            let auth = &figures.auth_failures;
            shown.set("auth_failures_frame", auth.frame);
            shown.set("auth_failures_object", auth_object + auth.object);
            shown.set("auth_failures_superblock", superblock + auth.superblock);
            shown.set("auth_failures_hash", auth.hash);
            shown.set("segment_id_reused", figures.segment_id_reused);
        }
        shown
    }
}

/// Whose a mark is (step f4): the volume `vol`, the lineage and the KCV
/// of `key`.
pub fn identity_of(vol: VolumeId, key: &LineageKey) -> Result<Identity, CryptError> {
    Ok(Identity {
        volume: vol,
        lineage: VolumeId(ulid::Ulid::from_bytes(*key.lineage())),
        kcv: key.kcv()?,
    })
}

/// `refs.mark` in a volume's directory ([`MarkFiles`]): read whole,
/// written whole as `sb.copy` is (a new file, synced, renamed, the
/// directory synced), removed with a sync of the directory.
#[derive(Debug, Clone)]
pub struct DirFiles(pub PathBuf);

impl MarkFiles for DirFiles {
    fn read(&self) -> std::io::Result<Option<Vec<u8>>> {
        match std::fs::read(self.0.join(MARK_FILE)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn write(&self, bytes: &[u8]) -> std::io::Result<()> {
        skyzfs_keys::write_replacing(&self.0, MARK_FILE, bytes)
    }

    fn remove(&self) -> std::io::Result<()> {
        match std::fs::remove_file(self.0.join(MARK_FILE)) {
            Ok(()) => std::fs::File::open(&self.0)?.sync_all(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }
}

/// What the status says of a volume's encryption where no key is held:
/// every key 0 on a plain volume; `encryption` 1 alone on an encrypted
/// one whose key could not be had (served with no upload).
pub fn shown_without_key(encrypted: bool) -> EncryptionShown {
    let mut shown = EncryptionShown::default();
    shown.set("encryption", u64::from(encrypted));
    shown
}

/// What the refs of the volume of `remote` are: sealed under the
/// lineage and key its file names, or plain. What every store used
/// without an engine compares its refs store's expectation with before
/// its first request (the engine plan's B2; [`skyzfs_upload::Keeper::expecting`]).
pub fn ref_expectation(remote: &Remote) -> RefExpectation {
    match &remote.encryption {
        Some(encryption) => RefExpectation::Sealed {
            lineage: VolumeId(ulid::Ulid::from_bytes(encryption.expect.lineage)),
            key_id: encryption.expect.key_id,
        },
        None => RefExpectation::Plain,
    }
}

/// Step 8 of an encrypted volume's start ([module docs](self)), before
/// the lease's first take.
pub struct SbCheck<S> {
    store: S,
    vol: VolumeId,
    dir: PathBuf,
    expect: Expectation,
    /// `sb.copy`'s bytes as verified at the start, or as replaced since.
    copy: Vec<u8>,
    crypto: Arc<Crypto>,
    /// The KDF, which step 8 never runs: held for the plant P26 alone.
    kdf: Arc<dyn Kdf + Send + Sync>,
}

impl<S: ObjectStore> SbCheck<S> {
    /// Step 8 of volume `vol` in `dir`, whose `sb.copy` holds `copy`,
    /// against `sb/0` in `store`, with `crypto`'s key and the expectation
    /// of the volume's file `remote`. `kdf` is never run (the plant P26
    /// alone runs it).
    pub fn new(
        store: S,
        vol: VolumeId,
        dir: PathBuf,
        expect: Expectation,
        copy: Vec<u8>,
        crypto: Arc<Crypto>,
        kdf: Arc<dyn Kdf + Send + Sync>,
    ) -> Self {
        Self {
            store,
            vol,
            dir,
            expect,
            copy,
            crypto,
            kdf,
        }
    }

    /// Step 8, once.
    pub async fn run(&mut self) -> StartChecked {
        let key = skynbd_engine::keys::superblock(self.vol, 0);
        let bytes = match self.store.get(&key, None).await {
            Ok(bytes) => bytes.to_vec(),
            Err(StoreError::NotFound(_)) => {
                return self.refuse("object storage holds no superblock (sb/0) of the volume")
            }
            Err(e) => return StartChecked::Retry(format!("sb/0 could not be read: {e}")),
        };
        if bytes == self.copy {
            return StartChecked::Passed;
        }
        if plant::planted(plant::Plant::KdfInStep8) {
            // The plant's run: of no passphrase, so nothing secret.
            let mut out = [0u8; skyzfs_crypt::KDF_OUT_LEN];
            let _ = self.kdf.derive(
                &skyzfs_crypt::Passphrase::new(Vec::new()),
                &[0; skyzfs_crypt::SALT_LEN],
                skyzfs_crypt::SlotParams::FLOOR,
                &mut out,
            );
        }
        let verified = UnverifiedSuperblock::parse(&bytes)
            .and_then(|sb| sb.verify(&self.crypto.key, self.vol, Some(&self.expect)));
        let verified = match verified {
            Ok(verified) => verified,
            Err(e) => {
                if matches!(
                    e,
                    FormatError::Crypt(CryptError::Auth(AuthKind::Superblock))
                ) {
                    self.crypto.auth_superblock.fetch_add(1, Ordering::SeqCst);
                }
                return self.refuse(&format!(
                    "sb/0 differs from sb.copy and does not verify under the volume's key: {e}"
                ));
            }
        };
        let (got, had) = (verified.generation(), self.crypto.sb_generation());
        if got <= had && !plant::planted(plant::Plant::SbOlderAccepted) {
            return self.refuse(&format!(
                "sb/0 differs from sb.copy and is of generation {got}, not above sb.copy's {had}"
            ));
        }
        if let Err(e) = skyzfs_keys::write_replacing(&self.dir, SB_COPY, verified.bytes()) {
            return StartChecked::Retry(format!("writing {SB_COPY}: {e}"));
        }
        self.copy = bytes;
        self.crypto.sb_generation.store(got, Ordering::SeqCst);
        StartChecked::Passed
    }

    fn refuse(&self, why: &str) -> StartChecked {
        self.crypto.sb_refused.store(true, Ordering::SeqCst);
        StartChecked::Refused(format!("step 8: {why}"))
    }
}

impl<S: ObjectStore + Send + Sync> StartCheck for SbCheck<S> {
    fn check(&mut self) -> Pin<Box<dyn Future<Output = StartChecked> + Send + '_>> {
        Box::pin(self.run())
    }
}

/// The plants of step f3 (the plan's §5.2), each set only by this crate's
/// tests, on one thread.
pub(crate) mod plant {
    /// A plant of step f3, by the plan's number and name.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Plant {
        /// P26 `kdf-in-step-8`: step 8 runs the KDF. Caught by D-T6.
        KdfInStep8,
        /// P28 `sb-older-accepted`: step 8 takes a superblock of a
        /// generation not above `sb.copy`'s. Caught by D-T6.
        SbOlderAccepted,
        /// P-D5 `plain-view`: `view_of` builds a plain refs store
        /// whatever the volume. Caught by D-T16.
        PlainView,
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
