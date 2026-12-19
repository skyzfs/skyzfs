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
    /// 0400, synced with its directory. Refused before anything is made:
    /// a volume name that is empty or holds a space or a control
    /// character, a passphrase that is not [`GENERATED_LEN`] base32
    /// characters, a superblock that is not 1131 bytes.
    pub fn write(&self, path: &Path, passphrase: &Passphrase) -> std::io::Result<()> {
        let invalid = |why: &str| std::io::Error::new(std::io::ErrorKind::InvalidInput, why);
        if !name_ok(&self.volume) {
            return Err(invalid("a recovery key file's volume name is empty or holds a space or a control character"));
        }
        if !base32_ok(passphrase.as_bytes()) {
            return Err(invalid(
                "a recovery key file's passphrase is 52 base32 characters",
            ));
        }
        if self.superblock.len() != SSUP_V3_LEN {
            return Err(invalid("a recovery key file's superblock is 1131 bytes"));
        }
        let head = format!(
            "{RECOVERY_FIRST_LINE}\nvolume {}\nid {}\nposition {}\npassphrase ",
            self.volume,
            self.id,
            self.position.get()
        );
        let tail = format!("\nsuperblock {}\n", base64(&self.superblock));
        let mut text = Secret::with_capacity(head.len() + GENERATED_LEN + tail.len());
        for part in [head.as_bytes(), passphrase.as_bytes(), tail.as_bytes()] {
            text.spare_mut()[..part.len()].copy_from_slice(part);
            if !text.mark_filled(part.len()) {
                return Err(std::io::Error::other("a recovery key file past its buffer"));
            }
        }
        crate::files::write_new(path, text.as_bytes(), 0o400)
    }
}

/// [`RecoveryFile::read`], with `user` as the owner the file must have.
pub(crate) fn read_as(path: &Path, user: u32) -> Result<(RecoveryFile, Unlocking), SourceError> {
    let text = read_checked(path, user, PASSPHRASE_MAX)?;
    parse(path, &text)
}

/// The six lines of `text`.
fn parse(path: &Path, text: &Secret) -> Result<(RecoveryFile, Unlocking), SourceError> {
    let refused = |why: String| SourceError::Recovery {
        path: path.to_owned(),
        why,
    };
    let bytes = text.as_bytes();
    let Some(body) = bytes.strip_suffix(b"\n") else {
        return Err(refused("its last line does not end with a newline".into()));
    };
    let lines: Vec<&[u8]> = body.split(|&b| b == b'\n').collect();
    let first = lines.first().copied().unwrap_or_default();
    if first != RECOVERY_FIRST_LINE.as_bytes() {
        return Err(refused(match first.strip_prefix(b"skyzfs-recovery ") {
            Some(v) => format!(
                "version {} is not read by this build (it reads {RECOVERY_FIRST_LINE:?})",
                String::from_utf8_lossy(v)
            ),
            None => format!("its first line is not {RECOVERY_FIRST_LINE:?}"),
        }));
    }
    if lines.len() != 6 {
        return Err(refused(format!("{} lines, not 6", lines.len())));
    }
    let field = |n: usize, key: &str| -> Result<&[u8], SourceError> {
        let line = lines[n];
        line.strip_prefix(key.as_bytes())
            .and_then(|rest| rest.strip_prefix(b" "))
            .ok_or_else(|| refused(format!("line {} is not `{key} ...`", n + 1)))
    };
    let text_of = |n: usize, key: &str| -> Result<&str, SourceError> {
        std::str::from_utf8(field(n, key)?).map_err(|_| refused(format!("its {key} is not UTF-8")))
    };
    let volume = text_of(1, "volume")?;
    if !name_ok(volume) {
        return Err(refused(
            "its volume name is empty or holds a space or a control character".into(),
        ));
    }
    let id = VolumeId::from_string(text_of(2, "id")?)
        .map_err(|_| refused("its id is not a ULID".into()))?;
    let position = text_of(3, "position")?;
    let position = match position.as_bytes() {
        [d @ b'0'..=b'7'] => SlotPosition::new(d - b'0'),
        _ => None,
    }
    .ok_or_else(|| refused(format!("its position {position:?} is not 0 to 7")))?;
    let passphrase = field(4, "passphrase")?;
    if !base32_ok(passphrase) {
        return Err(refused(format!(
            "its passphrase is not {GENERATED_LEN} base32 characters"
        )));
    }
    let superblock = unbase64(field(5, "superblock")?)
        .filter(|s| s.len() == SSUP_V3_LEN)
        .ok_or_else(|| {
            refused(format!(
                "its superblock is not base64 of {SSUP_V3_LEN} bytes"
            ))
        })?;
    let file = RecoveryFile {
        volume: volume.to_owned(),
        id,
        position,
        superblock,
    };
    let unlocking = Unlocking::new(
        Passphrase::from_secret(Secret::from_slice(passphrase)),
        Some(position),
    );
    Ok((file, unlocking))
}

/// A volume name as `remote` takes one: not empty, no whitespace or
/// control character.
fn name_ok(name: &str) -> bool {
    !name.is_empty() && !name.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Whether `s` is a generated passphrase: [`GENERATED_LEN`] characters of
/// the base32 alphabet, whose last character carries no bit past the 256.
fn base32_ok(s: &[u8]) -> bool {
    s.len() == GENERATED_LEN
        && s.iter().all(|c| BASE32.contains(c))
        && s.last()
            .and_then(|c| BASE32.iter().position(|b| b == c))
            .is_some_and(|v| v & 0b1111 == 0)
}

/// Whether `passphrase` is in the form [`generate_passphrase`] makes:
/// [`GENERATED_LEN`] characters of RFC 4648's base32 alphabet, whose last
/// character carries no bit past the 256. `create` takes a file already
/// at `--generate-passphrase-file`'s path only in that form.
pub fn is_generated(passphrase: &[u8]) -> bool {
    base32_ok(passphrase)
}

/// A new passphrase: 32 random bytes from the operating system, as
/// [`GENERATED_LEN`] base32 characters, on a secret page (the random
/// bytes on one too, cleared once encoded). The recovery key's, and
/// `--generate-passphrase-file`'s (the plan's §1.6).
pub fn generate_passphrase() -> Result<Passphrase, CryptError> {
    let mut raw = Secret::with_capacity(GENERATED_BYTES);
    getrandom::fill(raw.spare_mut()).map_err(|e| CryptError::NoRandomness(e.to_string()))?;
    if !raw.mark_filled(GENERATED_BYTES) {
        return Err(CryptError::Crypto("a generated passphrase's page"));
    }
    let mut text = Secret::with_capacity(GENERATED_LEN);
    base32_into(raw.as_bytes(), text.spare_mut());
    if !text.mark_filled(GENERATED_LEN) {
        return Err(CryptError::Crypto("a generated passphrase's page"));
    }
    Ok(Passphrase::from_secret(text))
}

/// RFC 4648 base32 of `raw`, no padding, into `out`, which holds exactly
/// its characters.
pub(crate) fn base32_into(raw: &[u8], out: &mut [u8]) {
    let mut acc: u32 = 0;
    let mut bits = 0;
    let mut at = 0;
    for &b in raw {
        acc = (acc << 8) | u32::from(b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            if let Some(o) = out.get_mut(at) {
                *o = BASE32[((acc >> bits) & 31) as usize];
            }
            at += 1;
        }
    }
    if bits > 0 {
        if let Some(o) = out.get_mut(at) {
            *o = BASE32[((acc << (5 - bits)) & 31) as usize];
        }
    }
}

/// The characters of base32 without padding for `n` bytes.
#[cfg(test)]
pub(crate) fn base32_len(n: usize) -> usize {
    (n * 8).div_ceil(5)
}

/// RFC 4648 base64 of `raw`, with padding.
pub(crate) fn base64(raw: &[u8]) -> String {
    let mut out = String::with_capacity(raw.len().div_ceil(3) * 4);
    for chunk in raw.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for k in 0..4 {
            if k <= chunk.len() {
                out.push(char::from(BASE64[((n >> (18 - 6 * k)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The bytes that RFC 4648 base64 `text` (with padding) encodes, if it is
/// canonical: a multiple of four characters, padding only at the end,
/// no bit set past the last byte.
pub(crate) fn unbase64(text: &[u8]) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(4) {
        return None;
    }
    let value = |c: u8| BASE64.iter().position(|&b| b == c).map(|v| v as u32);
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let quads = text.len() / 4;
    for (q, quad) in text.chunks(4).enumerate() {
        let pad = quad.iter().rev().take_while(|&&c| c == b'=').count();
        if pad > 2 || (pad > 0 && q + 1 != quads) {
            return None;
        }
        let mut n: u32 = 0;
        for &c in &quad[..4 - pad] {
            n = (n << 6) | value(c)?;
        }
        n <<= 6 * pad as u32;
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        let keep = 3 - pad;
        if bytes[keep..].iter().any(|&b| b != 0) {
            return None;
        }
        out.extend_from_slice(&bytes[..keep]);
    }
    Some(out)
}
