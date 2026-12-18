//! Step f1's tests (the plan's §5.1): D-T1 (`source`), D-T2's crate half
//! (`unlock`), D-T3 (`lock`), D-T8's crate half (`dumpable`), the
//! recovery key file and the files written whole (`recovery`), and the
//! plants P37, P-D1, P-D2 and P-D4 (`plants`).
//!
//! Each property a plant must break is a `check_*` function that says
//! what failed; its test calls it with no plant set, and `plants` calls
//! it with one, where it must fail as the plan says.
//!
//! Where the file sources and the lock are not built (not Unix), their
//! checks are not either, and what only they use is left unused.

#![cfg_attr(not(unix), allow(unused_imports, dead_code))]

use std::cell::{Cell, RefCell};
use std::path::Path;

use skynbd_format::{NewSuperblock, Superblock};
use skynbd_types::VolumeId;
use skyzfs_crypt::{
    make_passphrase_slot, CryptError, Expectation, FrameSize, Kdf, KeyId, LineageKey, Passphrase,
    Slot, SlotParams, SlotPosition, Suite, VolumeKey, KDF_OUT_LEN, SALT_LEN, SLOT_POSITIONS,
};

use crate::{Holder, LockConfig};

mod dumpable;
mod lock;
mod plants;
mod recovery;
mod source;
mod unlock;

/// What the crate's code tells a test build (`source.rs`).
pub(crate) mod hooks {
    use std::cell::RefCell;
    use std::path::Path;

    /// What a test does to a file between its `fstat` and its read.
    type Hook = Box<dyn Fn(&Path)>;

    thread_local! {
        /// The buffers a source was read into: address and capacity, as
        /// each read began and ended.
        static SEEN: RefCell<Vec<(usize, usize)>> = const { RefCell::new(Vec::new()) };
        /// What to do to a file between its `fstat` and its read.
        static AFTER_FSTAT: RefCell<Option<Hook>> = const { RefCell::new(None) };
    }

    /// A buffer's address and capacity.
    pub(crate) fn seen(at: usize, capacity: usize) {
        SEEN.with(|s| s.borrow_mut().push((at, capacity)));
    }

    /// What `seen` was told on this thread since the last call.
    pub(crate) fn take_seen() -> Vec<(usize, usize)> {
        SEEN.with(|s| std::mem::take(&mut *s.borrow_mut()))
    }

    /// Between a file's `fstat` and its read.
    pub(crate) fn after_fstat(path: &Path) {
        AFTER_FSTAT.with(|a| {
            if let Some(f) = a.borrow().as_ref() {
                f(path)
            }
        });
    }

    /// `f` run between the next file reads' `fstat` and read, on this
    /// thread, until the guard is dropped.
    pub(crate) fn on_after_fstat(f: Hook) -> AfterFstat {
        AFTER_FSTAT.with(|a| *a.borrow_mut() = Some(f));
        AfterFstat
    }

    /// Unsets `on_after_fstat`'s function on drop.
    pub(crate) struct AfterFstat;

    impl Drop for AfterFstat {
        fn drop(&mut self) {
            AFTER_FSTAT.with(|a| *a.borrow_mut() = None);
        }
    }
}

/// A stand-in KDF that counts its runs: BLAKE3 in XOF mode over the
/// passphrase, the salt and the parameters.
#[derive(Default)]
pub(crate) struct Counting {
    pub(crate) runs: Cell<u32>,
}

impl Kdf for Counting {
    fn derive(
        &self,
        passphrase: &Passphrase,
        salt: &[u8; SALT_LEN],
        params: SlotParams,
        out: &mut [u8; KDF_OUT_LEN],
    ) -> Result<(), CryptError> {
        self.runs.set(self.runs.get() + 1);
        derive(Some(passphrase.as_bytes()), salt, params, out);
        Ok(())
    }
}

/// A stand-in KDF whose output does not depend on the passphrase: a slot
/// made under it opens under any passphrase, the empty one too (D-T1's
/// stub slot). Counts its runs.
#[derive(Default)]
pub(crate) struct AnyPassphrase {
    pub(crate) runs: Cell<u32>,
}

impl Kdf for AnyPassphrase {
    fn derive(
        &self,
        _: &Passphrase,
        salt: &[u8; SALT_LEN],
        params: SlotParams,
        out: &mut [u8; KDF_OUT_LEN],
    ) -> Result<(), CryptError> {
        self.runs.set(self.runs.get() + 1);
        derive(None, salt, params, out);
        Ok(())
    }
}

/// A KDF that cannot run: its memory could not be had.
pub(crate) struct NoMemory;

impl Kdf for NoMemory {
    fn derive(
        &self,
        _: &Passphrase,
        _: &[u8; SALT_LEN],
        _: SlotParams,
        _: &mut [u8; KDF_OUT_LEN],
    ) -> Result<(), CryptError> {
        Err(CryptError::Kdf("no memory for 1048576 KiB".into()))
    }
}

fn derive(pass: Option<&[u8]>, salt: &[u8], params: SlotParams, out: &mut [u8]) {
    let mut h = blake3::Hasher::new();
    if let Some(p) = pass {
        h.update(p);
    }
    h.update(salt);
    h.update(&params.m_kib.to_be_bytes());
    h.update(&params.t.to_be_bytes());
    h.update(&params.p.to_be_bytes());
    h.finalize_xof().fill(out);
}

/// The test's lineage id: 40..4f.
pub(crate) const LINEAGE: [u8; 16] = [
    0x40, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x4b, 0x4c, 0x4d, 0x4e, 0x4f,
];

/// The test volume's id.
pub(crate) fn volume() -> VolumeId {
    VolumeId::from_string("01JF8Z4C8DB5WVJ4ZQ9Q5N3V2M").expect("a ULID")
}

/// Another volume's id.
pub(crate) fn other_volume() -> VolumeId {
    VolumeId::from_string("01JF8Z4C8DB5WVJ4ZQ9Q5N3V2N").expect("a ULID")
}

/// The test key, key id 1, with volume key bytes `vk`.
pub(crate) fn key_of(vk: u8) -> LineageKey {
    LineageKey::new(
        VolumeKey::from_bytes(&[vk; 32]),
        LINEAGE,
        KeyId(1),
        Suite::One,
        FrameSize::K64,
    )
}

/// The test key.
pub(crate) fn key() -> LineageKey {
    key_of(7)
}

/// What node A's `remote` expects of the test key.
pub(crate) fn expectation() -> Expectation {
    let key = key();
    Expectation {
        lineage: LINEAGE,
        key_id: KeyId(1),
        kcv: key.kcv().expect("a KCV"),
    }
}

/// Position `n`.
pub(crate) fn at(n: u8) -> SlotPosition {
    SlotPosition::new(n).expect("a position")
}

/// A slot of the test key at `n` for `passphrase`, made with `kdf`.
pub(crate) fn slot_with(kdf: &dyn Kdf, passphrase: &[u8], n: u8, params: SlotParams) -> Slot {
    make_passphrase_slot(
        kdf,
        &Passphrase::new(passphrase.to_vec()),
        &key(),
        at(n),
        params,
    )
    .expect("a slot")
}

/// The test volume's superblock (SSUP v3, generation 1) with `slots`.
pub(crate) fn superblock(slots: [Option<Slot>; SLOT_POSITIONS]) -> Vec<u8> {
    NewSuperblock {
        plain: Superblock {
            vol_id: volume(),
            size: 1 << 40,
            format_major: 1,
            created_at_ms: 1_753_000_000_000,
            shard_bytes: 64 << 20,
        },
        generation: 1,
        slots,
    }
    .encode(&key(), volume())
    .expect("a superblock")
}

/// A lock configuration in `dir`, waiting at most `wait_ms`.
pub(crate) fn lock_in(dir: &Path, wait_ms: u64) -> LockConfig {
    LockConfig {
        dir: dir.to_owned(),
        wait: std::time::Duration::from_millis(wait_ms),
        say_after: std::time::Duration::from_millis(wait_ms / 4),
    }
}

/// The test's holder.
pub(crate) fn holder() -> Holder<'static> {
    Holder {
        command: "test",
        volume: "pg-data",
    }
}

/// What `say` was told, collected.
#[derive(Default)]
pub(crate) struct Said(pub(crate) RefCell<Vec<String>>);

impl Said {
    pub(crate) fn say(&self) -> impl FnMut(&str) + '_ {
        |line: &str| self.0.borrow_mut().push(line.to_owned())
    }
}

/// A property, which says what failed.
pub(crate) type Check = fn() -> Result<(), String>;

/// A read of a source, for a table of cases.
pub(crate) type Run<'a> = Box<dyn Fn() -> Result<crate::Unlocking, crate::SourceError> + 'a>;

/// Run every check of `checks`, and fail with every failure, named.
pub(crate) fn run_all(test: &str, checks: &[(&str, Check)]) {
    let failed: Vec<String> = checks
        .iter()
        .filter_map(|(what, check)| check().err().map(|why| format!("{what}: {why}")))
        .collect();
    assert!(failed.is_empty(), "{test}: {failed:#?}");
}

/// `Ok` where `cond`, else `Err(why)`.
pub(crate) fn ensure(cond: bool, why: impl FnOnce() -> String) -> Result<(), String> {
    if cond {
        Ok(())
    } else {
        Err(why())
    }
}

/// A temporary directory, as an error where it cannot be made.
pub(crate) fn tempdir() -> Result<tempfile::TempDir, String> {
    tempfile::tempdir().map_err(|e| format!("a temporary directory: {e}"))
}

/// The `VmFlags` of the mapping of this process that holds `addr`, from
/// `/proc/self/smaps`.
#[cfg(target_os = "linux")]
pub(crate) fn vm_flags_of(addr: usize) -> Result<String, String> {
    let smaps = std::fs::read_to_string("/proc/self/smaps")
        .map_err(|e| format!("/proc/self/smaps: {e}"))?;
    let mut inside = false;
    for line in smaps.lines() {
        let head = line.split(' ').next().and_then(|r| r.split_once('-'));
        if let Some((a, b)) = head {
            if let (Ok(a), Ok(b)) = (usize::from_str_radix(a, 16), usize::from_str_radix(b, 16)) {
                inside = a <= addr && addr < b;
                continue;
            }
        }
        if inside {
            if let Some(flags) = line.strip_prefix("VmFlags:") {
                return Ok(flags.trim().to_owned());
            }
        }
    }
    Err(format!("no mapping of /proc/self/smaps holds {addr:#x}"))
}
