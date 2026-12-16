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
use crate::plant::{planted, Plant};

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
        let key = self.derive(&[
            b"skyzfs/obj/v1",
            &[kind.number()],
            volume,
            &self.key_id.be(),
            salt,
        ])?;
        let bytes: &[u8; KEY_LEN] = &key;
        aead_key(bytes)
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
        let mut salt = [0u8; SALT_LEN];
        if !planted(Plant::ObjFixedSalt) {
            getrandom::fill(&mut salt).map_err(|e| CryptError::NoRandomness(e.to_string()))?;
        }
        self.seal_object_with_salt(kind, volume, header, body, &salt)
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
        let key = self.object_key(kind, volume, salt)?;
        let aad = self.object_aad(kind, volume, header);
        let mut out = Vec::with_capacity(OBJECT_OVERHEAD + body.len());
        out.extend_from_slice(salt);
        out.extend_from_slice(body);
        let tag = key
            .seal_in_place_separate_tag(
                nonce(0),
                aead::Aad::from(aad.as_slice()),
                &mut out[SALT_LEN..],
            )
            .map_err(|_| CryptError::Crypto("AES-256-GCM seal of an object"))?;
        out.extend_from_slice(tag.as_ref());
        Ok(out)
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
        if sealed.len() < OBJECT_OVERHEAD {
            return Err(CryptError::Auth(AuthKind::Object));
        }
        let (salt, rest) = sealed.split_at(SALT_LEN);
        let key = self.object_key(kind, volume, salt)?;
        let aad = self.object_aad(kind, volume, header);
        let mut buf = rest.to_vec();
        let len = key
            .open_in_place(nonce(0), aead::Aad::from(aad.as_slice()), &mut buf)
            .map_err(|_| CryptError::Auth(AuthKind::Object))?
            .len();
        buf.truncate(len);
        Ok(buf)
    }
}
