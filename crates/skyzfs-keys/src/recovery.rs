//! NOT BUILT (step f1, first commit): the bodies below say "not built".
//!
//! The recovery key file (the plan's §1.6, Q4) and the generated
//! passphrases. A text file of six lines, each `key value` and a `\n`:
//!
//! ```text
//! skyzfs-recovery 1
//! volume pg-data
//! id 4C8DB5WVJ4ZQ9Q5N3V2M1T0R8S
//! position 1
//! passphrase <52 base32 characters: 32 random bytes>
//! superblock <base64 of the 1131 bytes of S>
//! ```
//!
//! The first line is the version: a file of another version is refused,
//! never guessed at. The passphrase is RFC 4648 base32 without padding
//! (`A` to `Z`, `2` to `7`), so a person can type it; the superblock is
//! RFC 4648 base64 with padding. `--recovery-key-file` reads the
//! passphrase line and the position, not the whole file as the passphrase
//! (the plan's §1.2). Made with `O_EXCL`, mode 0400, synced with its
//! directory; read as a passphrase file is (a regular file of the
//! effective user with no group or other bit, not through a link).

use std::path::Path;

use skynbd_format::SSUP_V3_LEN;
use skynbd_types::VolumeId;
use skyzfs_crypt::{CryptError, Passphrase, Secret, SlotPosition};

use crate::source::{read_checked, SourceError, Unlocking, PASSPHRASE_MAX};

/// The first line of a recovery key file: its format and version.
pub const RECOVERY_FIRST_LINE: &str = "skyzfs-recovery 1";

/// The characters of a generated passphrase: 32 random bytes in base32
/// without padding.
pub const GENERATED_LEN: usize = 52;

/// The random bytes of a generated passphrase.
const GENERATED_BYTES: usize = 32;

/// RFC 4648's base32 alphabet.
const BASE32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// RFC 4648's base64 alphabet.
const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// What a recovery key file holds besides its passphrase, which is read
/// only onto a secret page ([`RecoveryFile::read`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryFile {
    /// The volume's name.
    pub volume: String,
    /// The volume's id.
    pub id: VolumeId,
    /// The position of the slot its passphrase opens.
    pub position: SlotPosition,
    /// S: the superblock's 1131 bytes as `create` (or `key add`) made it.
    pub superblock: Vec<u8>,
}

impl RecoveryFile {
    /// The file at `path`: checked as a passphrase file is, read once,
    /// parsed; with the passphrase and the position as an [`Unlocking`].
    pub fn read(path: &Path) -> Result<(RecoveryFile, Unlocking), SourceError> {
        read_as(path, crate::source::effective_user())
    }

    /// Write the file at `path`, which must not exist (`O_EXCL`), mode
    /// 0400, synced with its directory.
    pub fn write(&self, path: &Path, passphrase: &Passphrase) -> std::io::Result<()> {
        let _ = (
            path,
            passphrase,
            SSUP_V3_LEN,
            BASE32,
            BASE64,
            GENERATED_BYTES,
        );
        let _ = (base32_into, base64, unbase64);
        Err(std::io::Error::other("not built"))
    }
}

/// [`RecoveryFile::read`], with `user` as the owner the file must have.
pub(crate) fn read_as(path: &Path, user: u32) -> Result<(RecoveryFile, Unlocking), SourceError> {
    let _ = read_checked(path, user, PASSPHRASE_MAX)?;
    Err(SourceError::Recovery {
        path: path.to_owned(),
        why: "not built".into(),
    })
}

/// A new passphrase: 32 random bytes from the operating system, as
/// [`GENERATED_LEN`] base32 characters, on a secret page.
pub fn generate_passphrase() -> Result<Passphrase, CryptError> {
    let _ = (
        Secret::with_capacity(0),
        SlotPosition::new(0),
        VolumeId::from_string(""),
    );
    Err(CryptError::Crypto("not built"))
}

/// RFC 4648 base32 of `raw`, no padding, into `out`.
pub(crate) fn base32_into(raw: &[u8], out: &mut [u8]) {
    let _ = (raw, out);
}

/// The characters of base32 without padding for `n` bytes.
#[cfg(test)]
pub(crate) fn base32_len(n: usize) -> usize {
    (n * 8).div_ceil(5)
}

/// RFC 4648 base64 of `raw`, with padding.
pub(crate) fn base64(raw: &[u8]) -> String {
    let _ = raw;
    String::new()
}

/// The bytes that RFC 4648 base64 `text` encodes.
pub(crate) fn unbase64(text: &[u8]) -> Option<Vec<u8>> {
    let _ = text;
    None
}
