//! The sealed small object (the note's §2 and §3.2): the refs object,
//! both snapshot manifests and the clone base, each encrypted and
//! authenticated whole.
//!
//! Sealed as `salt ‖ ciphertext ‖ tag`, after the format's own frame
//! header (M4.5d's). The salt is 32 fresh random bytes at every seal, and
//! the object's key is derived from it (`"skyzfs/obj/v1"` ‖ kind ‖ volume
//! id ‖ key id ‖ salt), so a key seals one object once and the nonce is
//! 0. The associated data is the frame header ‖ kind ‖ volume id ‖ key
//! id: an object copied to another kind, volume or key id, or with
//! another flag in its header, fails its tag.

use ring::aead;

use crate::error::{AuthKind, CryptError};
use crate::frames::TAG_LEN;
use crate::keys::{aead_key, nonce, LineageKey, VolumeId, KEY_LEN};

/// The length of a sealed object's salt, in bytes.
pub const SALT_LEN: usize = 32;
/// What sealing adds to an object's body: its salt and its tag.
pub const OBJECT_OVERHEAD: usize = SALT_LEN + TAG_LEN;

/// A sealed small object's kind (§2, §3.2), in its key and its
/// associated data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ObjectKind {
    /// The refs object, `refs` (SREF v2).
    Refs,
    /// A SkyNBD snapshot manifest, `snap/<SnapId>` (SSNP v2).
    SkyNbdManifest,
    /// A ZFS manifest, `skyzfs/manifest/<SnapId>` (`SZMN` v1).
    ZfsManifest,
    /// A clone's base, `base` (SCLN v2).
    CloneBase,
}

impl ObjectKind {
    /// The kind's number in a key's info and the associated data.
    pub const fn number(self) -> u8 {
        match self {
            ObjectKind::Refs => 1,
            ObjectKind::SkyNbdManifest => 2,
            ObjectKind::ZfsManifest => 3,
            ObjectKind::CloneBase => 4,
        }
    }
}

impl LineageKey {
    /// The key of the object of `kind` of `volume` sealed with `salt`.
    fn object_key(
        &self,
        kind: ObjectKind,
        volume: &VolumeId,
        salt: &[u8],
    ) -> Result<aead::LessSafeKey, CryptError> {
        Err(CryptError::Crypto("not built"))
    }

    /// The associated data of an object of `kind` of `volume` whose frame
    /// header is `header`.
    fn object_aad(&self, kind: ObjectKind, volume: &VolumeId, header: &[u8]) -> Vec<u8> {
        let mut aad = Vec::with_capacity(header.len() + 1 + 16 + 4);
        aad.extend_from_slice(header);
        aad.push(kind.number());
        aad.extend_from_slice(volume);
        aad.extend_from_slice(&self.key_id.be());
        aad
    }

    /// `body` sealed as an object of `kind` of `volume` (the writer's own
    /// volume id), whose format's frame header is `header`: a fresh salt,
    /// then the ciphertext and its tag. Two seals of one body differ in
    /// salt and in ciphertext (review K4).
    pub fn seal_object(
        &self,
        kind: ObjectKind,
        volume: &VolumeId,
        header: &[u8],
        body: &[u8],
    ) -> Result<Vec<u8>, CryptError> {
        Err(CryptError::Crypto("not built"))
    }

    /// [`LineageKey::seal_object`] with the salt given: for known-answer
    /// tests only, since a salt used twice seals two objects under one
    /// key and nonce.
    pub(crate) fn seal_object_with_salt(
        &self,
        kind: ObjectKind,
        volume: &VolumeId,
        header: &[u8],
        body: &[u8],
        salt: &[u8; SALT_LEN],
    ) -> Result<Vec<u8>, CryptError> {
        Err(CryptError::Crypto("not built"))
    }

    /// The body of `sealed` (what follows the frame header `header`),
    /// opened as an object of `kind` of `volume`: the id the reader
    /// derived itself, never one from the body (§3.2).
    /// [`CryptError::Auth`] of an object for anything that does not open,
    /// a truncated object included.
    pub fn open_object(
        &self,
        kind: ObjectKind,
        volume: &VolumeId,
        header: &[u8],
        sealed: &[u8],
    ) -> Result<Vec<u8>, CryptError> {
        Err(CryptError::Crypto("not built"))
    }
}
