//! The volume key, the context of every derivation, and the derivations
//! that are not a segment's or an object's (the note's §3.1, §3.2).

use ring::{aead, hkdf, hmac};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::error::{AuthKind, CryptError};
use crate::frames::FrameSize;
use crate::secret::Secret;

/// Length of the volume key and of every derived key, in bytes.
pub const KEY_LEN: usize = 32;
/// Length of a key check value, in bytes.
pub const KCV_LEN: usize = 16;
/// Length of the superblock's MAC, in bytes.
pub const MAC_LEN: usize = 32;

/// A volume's id: the sixteen big-endian bytes of its ULID. In every
/// derivation, MAC and associated data, the one **the reader derived
/// itself** (from the name it was asked to open, or the namespace under
/// whose prefix it found the object), never one read from the object
/// being checked (§3.2).
pub type VolumeId = [u8; 16];

/// The HKDF info of `accept-refs`' key, K_acc (M4.5f, the daemon plan's
/// §1.11.7): `"skyzfs/accept-refs/v1"`.
pub const ACCEPT_REFS_KEY_INFO: &[u8] = b"skyzfs/accept-refs/v1";

/// The label that begins every message `accept-refs` MACs under K_acc:
/// `"skyzfs/accept-refs/v1"`, the same words as the key's info, so that
/// a MAC of this key is of nothing else.
pub const ACCEPT_REFS_MESSAGE: &[u8] = b"skyzfs/accept-refs/v1";

/// The length of a serving daemon's `accept-refs` challenge.
pub const ACCEPT_REFS_CHALLENGE_LEN: usize = 32;

/// What `accept-refs` MACs: [`ACCEPT_REFS_MESSAGE`] ‖ volume id ‖
/// challenge ‖ `seq` big-endian ‖ `digest`.
fn accept_refs_message(
    volume: &VolumeId,
    challenge: &[u8; ACCEPT_REFS_CHALLENGE_LEN],
    seq: u64,
    digest: &[u8; 32],
) -> Vec<u8> {
    let mut message = Vec::with_capacity(ACCEPT_REFS_MESSAGE.len() + 16 + 32 + 8 + 32);
    message.extend_from_slice(ACCEPT_REFS_MESSAGE);
    message.extend_from_slice(volume);
    message.extend_from_slice(challenge);
    message.extend_from_slice(&seq.to_be_bytes());
    message.extend_from_slice(digest);
    message
}
/// A segment's id: the sixteen big-endian bytes of its ULID.
pub type SegmentId = [u8; 16];
/// A key check value (§3.1).
pub type Kcv = [u8; KCV_LEN];

/// The id of a volume key in its lineage (§3.1): 1 for the key made at
/// create. In every derivation and every frame's associated data, so
/// that rotation can add ids with no format change. A reader never tries
/// a second key id (review N8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyId(pub u32);

impl KeyId {
    /// The key made at create.
    pub const FIRST: KeyId = KeyId(1);

    pub(crate) fn be(self) -> [u8; 4] {
        self.0.to_be_bytes()
    }
}

/// The suite of an encrypted volume, as SSUP v3 records it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Suite {
    /// Suite 1: AES-256-GCM, HKDF-SHA256, HMAC-SHA256, Argon2id.
    One,
}

impl Suite {
    /// The suite's number.
    pub const fn number(self) -> u8 {
        match self {
            Suite::One => 1,
        }
    }

    /// The suite numbered `n`, if this build has it.
    pub const fn from_number(n: u8) -> Option<Suite> {
        match n {
            1 => Some(Suite::One),
            _ => None,
        }
    }
}

/// A volume key (§3.1): 32 random bytes made once per lineage, never
/// stored unwrapped. Its bytes are on a [`Secret`] page of their own
/// (left out of a core dump where the system allows it, M4.5f1), so that
/// moving the key moves no copy of them; cleared on drop; its `Debug`
/// shows nothing of it. Not `Clone`: who needs it twice shares it.
pub struct VolumeKey {
    bytes: Secret,
}

impl VolumeKey {
    /// A new volume key, from the operating system, drawn straight onto
    /// its page.
    pub fn generate() -> Result<VolumeKey, CryptError> {
        let mut bytes = Secret::with_capacity(KEY_LEN);
        getrandom::fill(bytes.spare_mut()).map_err(|e| CryptError::NoRandomness(e.to_string()))?;
        if !bytes.mark_filled(KEY_LEN) {
            return Err(CryptError::Crypto("a volume key's page"));
        }
        Ok(VolumeKey { bytes })
    }

    /// The volume key whose bytes are `bytes` (a copy: the caller clears
    /// its own).
    pub fn from_bytes(bytes: &[u8; KEY_LEN]) -> VolumeKey {
        VolumeKey {
            bytes: Secret::from_slice(bytes),
        }
    }

    /// Its 32 bytes.
    pub(crate) fn expose(&self) -> &[u8] {
        self.bytes.as_bytes()
    }
}

impl Zeroize for VolumeKey {
    fn zeroize(&mut self) {
        self.bytes.zeroize();
    }
}

impl Drop for VolumeKey {
    fn drop(&mut self) {
        self.zeroize();
    }
}

impl ZeroizeOnDrop for VolumeKey {}

impl std::fmt::Debug for VolumeKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("VolumeKey(..)")
    }
}

/// A volume key with the context of every derivation: its lineage id
/// (the HKDF salt), its key id, and the suite and frame size of the
/// volume. What an engine is given once the superblock is verified (§5,
/// B1), or what `create` makes beside a new key.
#[derive(Debug)]
pub struct LineageKey {
    pub(crate) vk: VolumeKey,
    pub(crate) lineage: VolumeId,
    pub(crate) key_id: KeyId,
    pub(crate) suite: Suite,
    pub(crate) frame: FrameSize,
}

/// HKDF's output length, for `ring`.
struct Len(usize);

impl hkdf::KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

/// HKDF-SHA256 (RFC 5869) of `ikm` under `salt`, with the concatenation
/// of `info` as its info, into `out`.
pub(crate) fn hkdf_sha256(
    salt: &[u8],
    ikm: &[u8],
    info: &[&[u8]],
    out: &mut [u8],
) -> Result<(), CryptError> {
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(ikm);
    prk.expand(info, Len(out.len()))
        .and_then(|okm| okm.fill(out))
        .map_err(|_| CryptError::Crypto("HKDF output length"))
}

/// One AES-256-GCM key, from its bytes.
pub(crate) fn aead_key(bytes: &[u8; KEY_LEN]) -> Result<aead::LessSafeKey, CryptError> {
    aead::UnboundKey::new(&aead::AES_256_GCM, bytes)
        .map(aead::LessSafeKey::new)
        .map_err(|_| CryptError::Crypto("AES-256-GCM key length"))
}

/// The 96-bit nonce whose last eight bytes are `n`, big-endian.
pub(crate) fn nonce(n: u64) -> aead::Nonce {
    let mut bytes = [0u8; aead::NONCE_LEN];
    bytes[4..].copy_from_slice(&n.to_be_bytes());
    aead::Nonce::assume_unique_for_key(bytes)
}

impl LineageKey {
    /// `vk` with its context.
    pub fn new(
        vk: VolumeKey,
        lineage: VolumeId,
        key_id: KeyId,
        suite: Suite,
        frame: FrameSize,
    ) -> LineageKey {
        LineageKey {
            vk,
            lineage,
            key_id,
            suite,
            frame,
        }
    }

    /// The lineage id: the volume id of the volume where the key was made.
    pub fn lineage(&self) -> &VolumeId {
        &self.lineage
    }

    /// The key id.
    pub fn key_id(&self) -> KeyId {
        self.key_id
    }

    /// The suite.
    pub fn suite(&self) -> Suite {
        self.suite
    }

    /// The frame size of the volume's segments.
    pub fn frame(&self) -> FrameSize {
        self.frame
    }

    /// A key derived from the volume key under the lineage id with `info`
    /// (§3.2), in a buffer cleared on drop.
    pub(crate) fn derive(&self, info: &[&[u8]]) -> Result<Zeroizing<[u8; KEY_LEN]>, CryptError> {
        let mut out = Zeroizing::new([0u8; KEY_LEN]);
        hkdf_sha256(&self.lineage, self.vk.expose(), info, out.as_mut())?;
        Ok(out)
    }

    /// The key check value (§3.1): the first 16 bytes of
    /// HMAC-SHA256(HKDF(VK, `"skyzfs/kcv/v1"`), lineage id ‖ key id).
    pub fn kcv(&self) -> Result<Kcv, CryptError> {
        let key = self.derive(&[b"skyzfs/kcv/v1"])?;
        let key = hmac::Key::new(hmac::HMAC_SHA256, key.as_ref());
        let mut ctx = hmac::Context::with_key(&key);
        ctx.update(&self.lineage);
        ctx.update(&self.key_id.be());
        let tag = ctx.sign();
        let mut kcv = [0u8; KCV_LEN];
        kcv.copy_from_slice(&tag.as_ref()[..KCV_LEN]);
        Ok(kcv)
    }

    /// The superblock's MAC key for `volume` (§3.2:
    /// `"skyzfs/sb/v1"` ‖ volume id ‖ key id).
    fn superblock_key(&self, volume: &VolumeId) -> Result<hmac::Key, CryptError> {
        let key = self.derive(&[b"skyzfs/sb/v1", volume, &self.key_id.be()])?;
        Ok(hmac::Key::new(hmac::HMAC_SHA256, key.as_ref()))
    }

    /// The MAC of a superblock of `volume` (the reader's own id, §3.2)
    /// whose encoded bytes before the MAC are `signed`: HMAC-SHA256 over
    /// all of them (B1).
    pub fn superblock_mac(
        &self,
        volume: &VolumeId,
        signed: &[u8],
    ) -> Result<[u8; MAC_LEN], CryptError> {
        let tag = hmac::sign(&self.superblock_key(volume)?, signed);
        let mut mac = [0u8; MAC_LEN];
        mac.copy_from_slice(tag.as_ref());
        Ok(mac)
    }

    /// Whether `mac` is the MAC of `signed` for `volume`, compared in
    /// constant time: [`CryptError::Auth`] of the superblock if not.
    pub fn verify_superblock_mac(
        &self,
        volume: &VolumeId,
        signed: &[u8],
        mac: &[u8],
    ) -> Result<(), CryptError> {
        hmac::verify(&self.superblock_key(volume)?, signed, mac)
            .map_err(|_| CryptError::Auth(AuthKind::Superblock))
    }

    /// The key of `accept-refs`' proof (M4.5f, the daemon plan's
    /// §1.11.7): K_acc = HKDF(VK, [`ACCEPT_REFS_KEY_INFO`]), under the
    /// lineage id as every derived key.
    fn accept_refs_key(&self) -> Result<hmac::Key, CryptError> {
        let key = self.derive(&[ACCEPT_REFS_KEY_INFO])?;
        Ok(hmac::Key::new(hmac::HMAC_SHA256, key.as_ref()))
    }

    /// `accept-refs`' answer to a serving daemon's challenge (M4.5f, the
    /// daemon plan's §1.11.7): HMAC-SHA256(K_acc,
    /// [`ACCEPT_REFS_MESSAGE`] ‖ volume id ‖ challenge ‖ `seq` (8 bytes,
    /// big-endian) ‖ `digest`), with K_acc = HKDF-SHA256(VK, info
    /// [`ACCEPT_REFS_KEY_INFO`]). It proves that the client holds
    /// VK, for the version (`seq`, the body's `digest`) it accepts, once:
    /// the challenge is the daemon's, fresh at each ask.
    pub fn accept_refs_mac(
        &self,
        volume: &VolumeId,
        challenge: &[u8; ACCEPT_REFS_CHALLENGE_LEN],
        seq: u64,
        digest: &[u8; 32],
    ) -> Result<[u8; MAC_LEN], CryptError> {
        let _ = (
            accept_refs_message(volume, challenge, seq, digest),
            self.accept_refs_key()?,
        );
        // Not built (M4.5f step f4, its red commit).
        let mac = [0u8; MAC_LEN];
        Ok(mac)
    }

    /// Whether `mac` is [`LineageKey::accept_refs_mac`] of the same
    /// fields, compared in constant time (`ring::hmac::verify`). A `mac`
    /// of another length is not.
    pub fn accept_refs_mac_is(
        &self,
        volume: &VolumeId,
        challenge: &[u8; ACCEPT_REFS_CHALLENGE_LEN],
        seq: u64,
        digest: &[u8; 32],
        mac: &[u8],
    ) -> Result<bool, CryptError> {
        let _ = (
            accept_refs_message(volume, challenge, seq, digest),
            mac,
            self.accept_refs_key()?,
        );
        // Not built (M4.5f step f4, its red commit).
        Ok(false)
    }

    /// Whether `kcv` is this key's, in constant time.
    pub(crate) fn kcv_is(&self, kcv: &Kcv) -> Result<bool, CryptError> {
        Ok(bool::from(self.kcv()?.ct_eq(kcv)))
    }
}
