//! Key slots (the note's §3.1) and the superblock's steps 3 to 5 and 8
//! (§5, B1).
//!
//! A slot wraps the volume key under a key-encryption key (KEK): v1 has
//! one kind, `passphrase`, where Argon2id(passphrase, the slot's 32-byte
//! salt, the slot's parameters) gives 64 bytes, the KEK (the first 32)
//! and a **check** (the last 32), stored in the slot and compared in
//! constant time before any unwrap (review N7: the wrap commits to its
//! key). The wrap is AES-256-GCM with nonce 0 (the KEK is fresh per salt)
//! and associated data `"skyzfs/slot/v1"` ‖ lineage id ‖ slot position ‖
//! slot kind ‖ KDF parameters ‖ key id. Positions are fixed, 0 to 7
//! (review K1).

use ring::aead;
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, Zeroizing};

use crate::error::{AuthKind, CryptError};
use crate::frames::{FrameSize, TAG_LEN};
use crate::keys::{aead_key, nonce, Kcv, KeyId, LineageKey, Suite, VolumeId, VolumeKey, KEY_LEN};
use crate::object::SALT_LEN;
use crate::plant::{planted, Plant};
use crate::secret::Secret;

/// The number of slot positions in a superblock.
pub const SLOT_POSITIONS: usize = 8;
/// The KDF's output: the KEK and then the check.
pub const KDF_OUT_LEN: usize = 64;
/// The length of a slot's check, in bytes.
pub const CHECK_LEN: usize = 32;
/// The length of a slot's wrapped volume key: the key and its tag.
pub const WRAPPED_LEN: usize = KEY_LEN + TAG_LEN;

/// A slot's Argon2id parameters (Q5): memory in KiB, passes, lanes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SlotParams {
    /// Memory, KiB.
    pub m_kib: u32,
    /// Passes.
    pub t: u32,
    /// Lanes.
    pub p: u32,
}

impl SlotParams {
    /// A new slot's parameters: 256 MiB, 3 passes, 4 lanes.
    pub const DEFAULT: SlotParams = SlotParams {
        m_kib: 256 * 1024,
        t: 3,
        p: 4,
    };
    /// A generated passphrase's slot (recovery, unattended): at the
    /// floor, RFC 9106's second choice (64 MiB, 3 passes, 4 lanes).
    pub const GENERATED: SlotParams = SlotParams {
        m_kib: 64 * 1024,
        t: 3,
        p: 4,
    };
    /// The floor of each parameter: 64 MiB, 3 passes, 1 lane.
    pub const FLOOR: SlotParams = SlotParams {
        m_kib: 64 * 1024,
        t: 3,
        p: 1,
    };
    /// The ceiling of each parameter: 1 GiB, 10 passes, 16 lanes.
    pub const CEILING: SlotParams = SlotParams {
        m_kib: 1024 * 1024,
        t: 10,
        p: 16,
    };

    /// Whether each parameter is between the floor and the ceiling.
    pub const fn within_bounds(&self) -> bool {
        let (lo, hi) = (Self::FLOOR, Self::CEILING);
        self.m_kib >= lo.m_kib
            && self.m_kib <= hi.m_kib
            && self.t >= lo.t
            && self.t <= hi.t
            && self.p >= lo.p
            && self.p <= hi.p
    }

    /// [`SlotParams::within_bounds`], as an error that says which.
    pub fn check(&self) -> Result<(), CryptError> {
        if self.within_bounds() {
            return Ok(());
        }
        let (lo, hi) = (Self::FLOOR, Self::CEILING);
        Err(CryptError::Params(format!(
            "m {} KiB, t {}, p {}: each must be from m {} t {} p {} to m {} t {} p {}",
            self.m_kib, self.t, self.p, lo.m_kib, lo.t, lo.p, hi.m_kib, hi.t, hi.p
        )))
    }

    fn be(&self) -> [u8; 12] {
        let mut out = [0u8; 12];
        out[..4].copy_from_slice(&self.m_kib.to_be_bytes());
        out[4..8].copy_from_slice(&self.t.to_be_bytes());
        out[8..].copy_from_slice(&self.p.to_be_bytes());
        out
    }
}

/// A slot's kind. v1 has one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SlotKind {
    /// A passphrase through Argon2id.
    Passphrase,
}

impl SlotKind {
    /// The kind's number, as a slot records it.
    pub const fn number(self) -> u8 {
        match self {
            SlotKind::Passphrase => 1,
        }
    }
}

/// A slot's position, 0 to 7: fixed, as LUKS's key slots are (review
/// K1). A slot change re-encodes its own position only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SlotPosition(u8);

impl SlotPosition {
    /// Position `n`, if it is 0 to 7.
    pub const fn new(n: u8) -> Option<SlotPosition> {
        if (n as usize) < SLOT_POSITIONS {
            Some(SlotPosition(n))
        } else {
            None
        }
    }

    /// The position's number.
    pub const fn get(self) -> u8 {
        self.0
    }

    /// Every position, 0 to 7.
    pub fn all() -> impl Iterator<Item = SlotPosition> {
        (0..SLOT_POSITIONS as u8).map(SlotPosition)
    }
}

/// A key slot as the superblock holds it. The fields are as read, before
/// any bound: [`unlock`] bounds them before any KDF. Its `Debug` shows
/// neither the check nor the wrapped key.
#[derive(Clone, PartialEq, Eq)]
pub struct Slot {
    /// The kind's number ([`SlotKind::number`]).
    pub kind: u8,
    /// The KDF's parameters.
    pub params: SlotParams,
    /// The KDF's salt.
    pub salt: [u8; SALT_LEN],
    /// The check: the KDF's last 32 bytes.
    pub check: [u8; CHECK_LEN],
    /// The volume key wrapped under the KEK, and its tag.
    pub wrapped: [u8; WRAPPED_LEN],
}

impl std::fmt::Debug for Slot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Slot")
            .field("kind", &self.kind)
            .field("params", &self.params)
            .finish_non_exhaustive()
    }
}

/// A passphrase, on a [`Secret`] page (left out of a core dump where the
/// system allows it, M4.5f1), cleared on drop. Its `Debug` shows nothing
/// of it, not its length.
pub struct Passphrase(Secret);

impl Passphrase {
    /// The passphrase whose bytes are `bytes`: copied onto a page of its
    /// own, and `bytes` cleared before it is freed. A reader that sizes
    /// its buffer once reads into a [`Secret`] and takes
    /// [`Passphrase::from_secret`] instead, with no copy.
    pub fn new(bytes: Vec<u8>) -> Passphrase {
        let bytes = Zeroizing::new(bytes);
        Passphrase(Secret::from_slice(&bytes))
    }

    /// The passphrase that `bytes` holds, taken without a copy.
    pub fn from_secret(bytes: Secret) -> Passphrase {
        Passphrase(bytes)
    }

    /// Its bytes, for a [`Kdf`].
    pub fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

impl std::fmt::Debug for Passphrase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Passphrase(..)")
    }
}

/// The KDF of a passphrase slot: Argon2id ([`Argon2id`]), or a stub in a
/// test that counts its runs (the note's tests 6 and 7).
pub trait Kdf {
    /// Fill `out` from `passphrase`, `salt` and `params`.
    fn derive(
        &self,
        passphrase: &Passphrase,
        salt: &[u8; SALT_LEN],
        params: SlotParams,
        out: &mut [u8; KDF_OUT_LEN],
    ) -> Result<(), CryptError>;
}

/// Argon2id, version 0x13 (RFC 9106), with no secret and no associated
/// data. Refuses parameters out of bounds itself, as well. Its memory, m
/// KiB, is allocated here (an allocation that fails is
/// [`CryptError::Kdf`], not an abort) and cleared before it is freed.
#[derive(Debug, Clone, Copy, Default)]
pub struct Argon2id;

impl Kdf for Argon2id {
    fn derive(
        &self,
        passphrase: &Passphrase,
        salt: &[u8; SALT_LEN],
        params: SlotParams,
        out: &mut [u8; KDF_OUT_LEN],
    ) -> Result<(), CryptError> {
        params.check()?;
        let argon = argon2::Params::new(params.m_kib, params.t, params.p, Some(KDF_OUT_LEN))
            .map_err(|e| CryptError::Params(e.to_string()))?;
        let blocks_wanted = argon.block_count();
        let argon = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, argon);
        let mut blocks: Vec<argon2::Block> = Vec::new();
        blocks
            .try_reserve_exact(blocks_wanted)
            .map_err(|e| CryptError::Kdf(format!("{} KiB: {e}", params.m_kib)))?;
        blocks.resize(blocks_wanted, argon2::Block::default());
        let hashed =
            argon.hash_password_into_with_memory(passphrase.as_bytes(), salt, out, &mut blocks);
        blocks.zeroize();
        drop(blocks);
        hashed.map_err(|e| CryptError::Kdf(e.to_string()))
    }
}

/// The associated data of a slot's wrap.
fn slot_aad(
    lineage: &VolumeId,
    position: SlotPosition,
    kind: u8,
    params: &SlotParams,
    key_id: KeyId,
) -> Vec<u8> {
    let mut aad = Vec::with_capacity(14 + 16 + 1 + 1 + 12 + 4);
    aad.extend_from_slice(b"skyzfs/slot/v1");
    aad.extend_from_slice(lineage);
    aad.push(position.get());
    aad.push(kind);
    aad.extend_from_slice(&params.be());
    aad.extend_from_slice(&key_id.be());
    aad
}

/// The KEK of a KDF's output.
fn kek(out: &[u8; KDF_OUT_LEN]) -> Result<aead::LessSafeKey, CryptError> {
    let mut bytes = Zeroizing::new([0u8; KEY_LEN]);
    bytes.copy_from_slice(&out[..KEY_LEN]);
    aead_key(&bytes)
}

/// The volume key that `wrapped` holds under `kek`.
fn unwrap_key(
    kek: &aead::LessSafeKey,
    wrapped: &[u8; WRAPPED_LEN],
    aad: &[u8],
) -> Result<VolumeKey, CryptError> {
    let mut buf = Zeroizing::new(*wrapped);
    let opened = kek
        .open_in_place(nonce(0), aead::Aad::from(aad), buf.as_mut())
        .map_err(|_| CryptError::DoesNotOpen)?;
    let bytes: &[u8; KEY_LEN] = (&*opened).try_into().map_err(|_| CryptError::DoesNotOpen)?;
    Ok(VolumeKey::from_bytes(bytes))
}

/// A new passphrase slot at `position` that wraps `key`'s volume key,
/// with a fresh salt and `params` (never a replaced slot's, review N6),
/// which must be within the bounds. An empty passphrase makes no slot
/// ([`CryptError::EmptyPassphrase`]), checked first, before the bounds,
/// the salt and the KDF. Before it is returned, the new slot
/// is unwrapped with its own KEK and the key it holds is checked against
/// `key`'s KCV (§3.5).
pub fn make_passphrase_slot(
    kdf: &dyn Kdf,
    passphrase: &Passphrase,
    key: &LineageKey,
    position: SlotPosition,
    params: SlotParams,
) -> Result<Slot, CryptError> {
    if passphrase.as_bytes().is_empty() && !planted(Plant::EmptyPassphraseSlot) {
        return Err(CryptError::EmptyPassphrase);
    }
    params.check()?;
    let mut salt = [0u8; SALT_LEN];
    getrandom::fill(&mut salt).map_err(|e| CryptError::NoRandomness(e.to_string()))?;
    let mut out = Zeroizing::new([0u8; KDF_OUT_LEN]);
    kdf.derive(passphrase, &salt, params, &mut out)?;
    let kek = kek(&out)?;
    let kind = SlotKind::Passphrase.number();
    let aad = slot_aad(&key.lineage, position, kind, &params, key.key_id);
    let mut wrapped = [0u8; WRAPPED_LEN];
    wrapped[..KEY_LEN].copy_from_slice(key.vk.expose());
    let tag = kek
        .seal_in_place_separate_tag(
            nonce(0),
            aead::Aad::from(aad.as_slice()),
            &mut wrapped[..KEY_LEN],
        )
        .map_err(|_| CryptError::Crypto("AES-256-GCM wrap of a volume key"))?;
    wrapped[KEY_LEN..].copy_from_slice(tag.as_ref());
    let mut check = [0u8; CHECK_LEN];
    check.copy_from_slice(&out[KEY_LEN..]);
    let again = unwrap_key(&kek, &wrapped, &aad)
        .map_err(|_| CryptError::Crypto("a new slot that does not unwrap"))?;
    let again = LineageKey::new(again, key.lineage, key.key_id, key.suite, key.frame);
    if !again.kcv_is(&key.kcv()?)? {
        return Err(CryptError::Crypto("a new slot that wraps another key"));
    }
    Ok(Slot {
        kind,
        params,
        salt,
        check,
        wrapped,
    })
}

/// The volume key that `slot`, at `position` of a superblock of lineage
/// `lineage` and key id `key_id`, wraps under `passphrase`: the slot's
/// kind and parameters bounded before the KDF runs, its check compared in
/// constant time before any unwrap. [`CryptError::DoesNotOpen`] for any
/// failure but a KDF that could not run ([`CryptError::Kdf`]).
pub fn open_slot(
    kdf: &dyn Kdf,
    passphrase: &Passphrase,
    slot: &Slot,
    lineage: &VolumeId,
    key_id: KeyId,
    position: SlotPosition,
) -> Result<VolumeKey, CryptError> {
    if !slot_bounded(slot) {
        return Err(CryptError::DoesNotOpen);
    }
    let mut out = Zeroizing::new([0u8; KDF_OUT_LEN]);
    kdf.derive(passphrase, &slot.salt, slot.params, &mut out)
        .map_err(only_kdf)?;
    let check_is = bool::from(out[KEY_LEN..].ct_eq(&slot.check));
    if !check_is && !planted(Plant::WrapNotCommitting) {
        return Err(CryptError::DoesNotOpen);
    }
    let aad = slot_aad(lineage, position, slot.kind, &slot.params, key_id);
    unwrap_key(&kek(&out).map_err(only_kdf)?, &slot.wrapped, &aad)
}

/// Whether a slot is one this build can open within the bounds. Under the
/// plant P6 the parameters are not bounded.
fn slot_bounded(slot: &Slot) -> bool {
    slot.kind == SlotKind::Passphrase.number()
        && (slot.params.within_bounds() || planted(Plant::KdfBeforeBounds))
}

/// Every error as [`CryptError::DoesNotOpen`], but a KDF that could not
/// run.
fn only_kdf(e: CryptError) -> CryptError {
    match e {
        CryptError::Kdf(why) => CryptError::Kdf(why),
        _ => CryptError::DoesNotOpen,
    }
}

/// The fields of a superblock (SSUP v3) that the keys rest on, as
/// decoded and before any bound: what [`unlock`] and [`verify_header`]
/// bound and check. The encoding is M4.5d's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyHeader {
    /// The suite's number.
    pub suite: u8,
    /// F, in bytes.
    pub frame: u32,
    /// The lineage id.
    pub lineage: VolumeId,
    /// The key id.
    pub key_id: u32,
    /// The key check value.
    pub kcv: Kcv,
    /// The generation (§3.1); compared by the caller (step 8).
    pub generation: u64,
    /// The eight positions, each empty or a slot.
    pub slots: [Option<Slot>; SLOT_POSITIONS],
}

impl KeyHeader {
    /// Step 3's bounds on the fields the keys rest on: suite in {1}, F in
    /// the fixed set, at least one slot, every slot of a known kind with
    /// its parameters between the floor and the ceiling. The suite and
    /// the frame size where they hold.
    pub fn bounded(&self) -> Option<(Suite, FrameSize)> {
        let suite = Suite::from_number(self.suite)?;
        let frame = FrameSize::from_bytes(self.frame)?;
        let mut slots = self.slots.iter().flatten().peekable();
        slots.peek()?;
        if !slots.all(slot_bounded) {
            return None;
        }
        Some((suite, frame))
    }
}

/// A superblock's MAC and what it covers: the reader's own volume id
/// (§3.2), the encoded bytes before the MAC, and the MAC.
#[derive(Debug, Clone, Copy)]
pub struct HeaderMac<'a> {
    /// The volume the reader opens, as it derived its id itself.
    pub volume: &'a VolumeId,
    /// The encoded superblock, everything before the MAC.
    pub signed: &'a [u8],
    /// The MAC.
    pub mac: &'a [u8],
}

/// Which slot a passphrase is tried on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotChoice {
    /// The slot at this position only.
    At(SlotPosition),
    /// Each slot in position order until one's check holds: one KDF per
    /// slot tried, up to eight.
    Each,
}

/// What a reader expects of a volume's key before it reads the bucket
/// (B1): node A's `remote` pins the lineage id, the key id and the KCV.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Expectation {
    /// The lineage id.
    pub lineage: VolumeId,
    /// The key id.
    pub key_id: KeyId,
    /// The KCV.
    pub kcv: Kcv,
}

/// Steps 3 to 5 of a start (§5): bound `header`'s fields (no KDF where
/// one is out of bounds), run the KDF of the slot chosen, compare its
/// check in constant time and only then unwrap, check the MAC over the
/// whole encoded superblock with the key unwrapped, the KCV against the
/// key, and the lineage id, key id and KCV against `expect`. Only then
/// is any field acted on: the key returned carries the header's lineage
/// id, key id, suite and frame size. Every failure is
/// [`CryptError::DoesNotOpen`], but a KDF that could not run.
pub fn unlock(
    kdf: &dyn Kdf,
    passphrase: &Passphrase,
    header: &KeyHeader,
    mac: HeaderMac<'_>,
    choice: SlotChoice,
    expect: Option<&Expectation>,
) -> Result<LineageKey, CryptError> {
    unlock_slot(kdf, passphrase, header, mac, choice, expect).map(|(key, _)| key)
}

/// [`unlock`], with the position whose slot the passphrase opened: the
/// slot a `key change` replaces, and a `key remove` asks `--yes` for
/// (M4.5f step f6).
pub fn unlock_slot(
    kdf: &dyn Kdf,
    passphrase: &Passphrase,
    header: &KeyHeader,
    mac: HeaderMac<'_>,
    choice: SlotChoice,
    expect: Option<&Expectation>,
) -> Result<(LineageKey, SlotPosition), CryptError> {
    let (suite, frame) = header.bounded().ok_or(CryptError::DoesNotOpen)?;
    let key_id = KeyId(header.key_id);
    let tried: Vec<SlotPosition> = match choice {
        SlotChoice::At(at) => vec![at],
        SlotChoice::Each => SlotPosition::all().collect(),
    };
    let mut vk = None;
    for at in tried {
        let Some(slot) = &header.slots[usize::from(at.get())] else {
            continue;
        };
        match open_slot(kdf, passphrase, slot, &header.lineage, key_id, at) {
            Ok(key) => {
                vk = Some((key, at));
                break;
            }
            Err(CryptError::Kdf(why)) => return Err(CryptError::Kdf(why)),
            Err(_) => continue,
        }
    }
    let (vk, at) = vk.ok_or(CryptError::DoesNotOpen)?;
    let key = LineageKey::new(vk, header.lineage, key_id, suite, frame);
    match verify_mac_kcv(&key, header, mac, expect) {
        Ok(()) => Ok((key, at)),
        Err(_) => Err(CryptError::DoesNotOpen),
    }
}

/// Step 8 of a start (§5): a superblock that differs from the local copy,
/// checked with the key already held and **no KDF**: its fields bounded
/// as at step 3, its suite, frame size, lineage id and key id the key's,
/// its MAC under the key, its KCV the key's, and the lineage id, key id
/// and KCV against `expect`. The generation is the caller's to compare.
/// [`CryptError::Auth`] of the superblock for any failure.
pub fn verify_header(
    key: &LineageKey,
    header: &KeyHeader,
    mac: HeaderMac<'_>,
    expect: Option<&Expectation>,
) -> Result<(), CryptError> {
    let refused = CryptError::Auth(AuthKind::Superblock);
    let (suite, frame) = header.bounded().ok_or(refused.clone())?;
    if suite != key.suite
        || frame != key.frame
        || header.lineage != key.lineage
        || KeyId(header.key_id) != key.key_id
    {
        return Err(refused);
    }
    verify_mac_kcv(key, header, mac, expect).map_err(|_| refused)
}

/// Step 5: the MAC, the KCV, and `expect`.
fn verify_mac_kcv(
    key: &LineageKey,
    header: &KeyHeader,
    mac: HeaderMac<'_>,
    expect: Option<&Expectation>,
) -> Result<(), CryptError> {
    key.verify_superblock_mac(mac.volume, mac.signed, mac.mac)?;
    if !key.kcv_is(&header.kcv)? {
        return Err(CryptError::DoesNotOpen);
    }
    if let Some(expect) = expect {
        if expect.lineage != header.lineage
            || expect.key_id != KeyId(header.key_id)
            || expect.kcv != header.kcv
        {
            return Err(CryptError::DoesNotOpen);
        }
    }
    Ok(())
}
