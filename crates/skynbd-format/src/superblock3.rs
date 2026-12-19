//! SSUP v3, the encrypted volume's superblock `sb/0` (M4.5d, the formats
//! plan's §1.2; the encryption note's §3.1, §3.5 and §5, B1).
//!
//! Every SSUP v3 is exactly [`SSUP_V3_LEN`] = 1131 bytes: the frame
//! (`SSUP 03 00 00 00`), the plain fields and the fields the keys rest on
//! at fixed offsets, big-endian, eight slot positions of 125 bytes (an
//! empty one all zeros), and an HMAC-SHA256 over every byte before it,
//! under a key derived from the volume key, the lineage id, the key id
//! and **the reader's own volume id** (the note's §3.2). Nothing is
//! sealed: the superblock is read before any key exists.
//!
//! | Offset | Bytes | Field |
//! |---|---|---|
//! | 0 | 8 | frame: `SSUP`, version 3 and flags 0, u16 little-endian |
//! | 8 | 16 | `vol_id`, the ULID's 16 bytes |
//! | 24 | 8 | `size`, u64 |
//! | 32 | 2 | `format_major`, u16 |
//! | 34 | 8 | `created_at_ms`, u64 |
//! | 42 | 8 | `shard_bytes`, u64 |
//! | 50 | 1 | suite, {1} |
//! | 51 | 4 | F, u32, {65536} |
//! | 55 | 16 | lineage id |
//! | 71 | 4 | key id, u32 |
//! | 75 | 16 | KCV |
//! | 91 | 8 | generation, u64, at least 1 |
//! | 99 + 125·k | 125 | position k: kind (0 empty, 1 passphrase), m, t, p (u32 each), the KDF's salt (32), the check (32), the wrapped volume key and its tag (48) |
//! | 1099 | 32 | the MAC over bytes [0, 1099) |
//!
//! # The order of a read
//!
//! [`UnverifiedSuperblock::parse`] acts on no field but to refuse it
//! (step 3): the frame as a sealed object's is checked
//! ([`FormatError::Truncated`], [`FormatError::BadMagic`],
//! [`FormatError::PlainWhereSealed`] below version 3,
//! [`FormatError::UnsupportedVersion`] above it, [`FormatError::Flags`]),
//! then the length ([`FormatError::Length`]), each position's kind byte
//! in {0, 1} and each empty position all zeros, and a generation of at
//! least 1 ([`FormatError::Field`]). Then [`UnverifiedSuperblock::unlock`]
//! (steps 3 to 5: `skyzfs_crypt::unlock` bounds the suite, F, at least
//! one slot and every slot's parameters before any KDF, opens a slot,
//! checks the MAC, the KCV and the expectation) or
//! [`UnverifiedSuperblock::verify`] (step 8: the same with the key held
//! and no KDF); only then is the body's volume id compared with the
//! reader's ([`FormatError::Mismatch`]).
//!
//! # Unverified is not verified (F-T15)
//!
//! What a superblock holds is reached only through a
//! [`VerifiedSuperblock`], which only [`UnverifiedSuperblock::unlock`] and
//! [`UnverifiedSuperblock::verify`] make. This compiles:
//!
//! ```no_run
//! use skynbd_format::{FormatError, UnverifiedSuperblock};
//! use skyzfs_crypt::{Argon2id, Passphrase, SlotChoice};
//!
//! fn open(b: &[u8], vol: skynbd_types::VolumeId, p: &Passphrase) -> Result<u64, FormatError> {
//!     let u = UnverifiedSuperblock::parse(b)?;
//!     let (sb, _key) = u.unlock(&Argon2id, p, vol, SlotChoice::Each, None)?;
//!     let slots = sb.key_header().slots.iter().flatten().count() as u64;
//!     Ok(sb.plain().size + sb.plain().shard_bytes + sb.generation() + slots)
//! }
//! ```
//!
//! and none of these does. An unverified superblock is not a verified
//! one:
//!
//! ```compile_fail
//! use skynbd_format::{UnverifiedSuperblock, VerifiedSuperblock};
//!
//! fn trusted(u: UnverifiedSuperblock) -> VerifiedSuperblock {
//!     u
//! }
//! ```
//!
//! Its size, shard size, generation and slots are not reachable before
//! `unlock` or `verify`:
//!
//! ```compile_fail
//! fn size(u: &skynbd_format::UnverifiedSuperblock) -> u64 {
//!     u.plain().size
//! }
//! ```
//!
//! ```compile_fail
//! fn shard_bytes(u: &skynbd_format::UnverifiedSuperblock) -> u64 {
//!     u.plain().shard_bytes
//! }
//! ```
//!
//! ```compile_fail
//! fn generation(u: &skynbd_format::UnverifiedSuperblock) -> u64 {
//!     u.generation()
//! }
//! ```
//!
//! ```compile_fail
//! fn slots(u: &skynbd_format::UnverifiedSuperblock) -> usize {
//!     u.key_header().slots.iter().flatten().count()
//! }
//! ```
//!
//! ```compile_fail
//! fn fields(u: &skynbd_format::UnverifiedSuperblock) -> u64 {
//!     u.header.generation + u.plain.size
//! }
//! ```
//!
//! ```compile_fail
//! fn bytes(u: &skynbd_format::UnverifiedSuperblock) -> &[u8] {
//!     u.bytes()
//! }
//! ```
//!
//! And there is no function from bytes to "plain or encrypted": the plain
//! decoder gives a plain superblock and the parse an unverified SSUP v3,
//! and neither gives the other (the formats plan's §2.1).
//!
//! ```compile_fail
//! use skynbd_format::{Codec, Superblock, UnverifiedSuperblock};
//!
//! fn either(b: &[u8]) -> Result<UnverifiedSuperblock, skynbd_format::FormatError> {
//!     Superblock::decode(b)
//! }
//! ```
//!
//! ```compile_fail
//! use skynbd_format::{Superblock, UnverifiedSuperblock};
//!
//! fn either(b: &[u8]) -> Result<Superblock, skynbd_format::FormatError> {
//!     UnverifiedSuperblock::parse(b)
//! }
//! ```

use skynbd_types::VolumeId;
use skyzfs_crypt::{
    Expectation, FrameSize, HeaderMac, Kdf, KeyHeader, KeyId, LineageKey, Passphrase, Slot,
    SlotChoice, SlotKind, SlotParams, SlotPosition, Suite, MAC_LEN, SLOT_POSITIONS,
};

use crate::plant::{planted, Plant};
use crate::sealed::sealed_frame;
use crate::{crypt_id, magic, FormatError, Superblock, FRAME_LEN, SSUP_V3_LEN};

// The plan's §1.2: the offsets of the fixed fields, the positions and the
// MAC.
const VOL: usize = FRAME_LEN;
const SIZE: usize = 24;
const FORMAT_MAJOR: usize = 32;
const CREATED: usize = 34;
const SHARD: usize = 42;
const SUITE: usize = 50;
const F: usize = 51;
const LINEAGE: usize = 55;
const KEY_ID: usize = 71;
const KCV: usize = 75;
const GENERATION: usize = 91;
const POSITIONS: usize = 99;
/// A position's length.
const POSITION: usize = 125;
/// Where the MAC begins: every byte before it is under it.
const MAC: usize = POSITIONS + SLOT_POSITIONS * POSITION;

const _: () = assert!(MAC + MAC_LEN == SSUP_V3_LEN);
const _: () = assert!(VOL + 16 == SIZE && SIZE + 8 == FORMAT_MAJOR && FORMAT_MAJOR + 2 == CREATED);
const _: () = assert!(CREATED + 8 == SHARD && SHARD + 8 == SUITE && SUITE + 1 == F);
const _: () = assert!(F + 4 == LINEAGE && LINEAGE + 16 == KEY_ID && KEY_ID + 4 == KCV);
const _: () = assert!(KCV + 16 == GENERATION && GENERATION + 8 == POSITIONS);

/// The SSUP version this module reads and writes.
const VERSION: u16 = 3;

fn field(what: &'static str) -> FormatError {
    FormatError::Field {
        magic: magic::SUPERBLOCK,
        what,
    }
}

fn mismatch(what: &'static str) -> FormatError {
    FormatError::Mismatch {
        magic: magic::SUPERBLOCK,
        what,
    }
}

/// `N` bytes of `b` from `at`. Every caller's offsets lie within an
/// object whose length the parse or the encoder has fixed.
fn take<const N: usize>(b: &[u8], at: usize) -> [u8; N] {
    let mut out = [0u8; N];
    out.copy_from_slice(&b[at..at + N]);
    out
}

/// Position `k`'s byte range.
const fn position(k: usize) -> std::ops::Range<usize> {
    POSITIONS + POSITION * k..POSITIONS + POSITION * (k + 1)
}

/// The bytes under the MAC: all before it. Under the plant P-F3 the
/// fixed fields alone.
fn signed(b: &[u8]) -> &[u8] {
    if planted(Plant::SbMacShort) {
        return &b[..POSITIONS];
    }
    &b[..b.len() - MAC_LEN]
}

/// The MAC: the last 32 bytes.
fn mac_of(b: &[u8]) -> &[u8] {
    &b[b.len() - MAC_LEN..]
}

/// The volume id the MAC's key is derived with: the reader's own, never
/// one read from the object (the note's §3.2). Under the plant P-F4 the
/// one at offset 8.
fn mac_volume(b: &[u8], vol: VolumeId) -> skyzfs_crypt::VolumeId {
    if planted(Plant::SbMacBodyVolume) {
        return take(b, VOL);
    }
    crypt_id(vol)
}

/// `b`, 1131 bytes, with its MAC made for `vol` under `key`.
fn sealed_with_mac(
    mut b: Vec<u8>,
    key: &LineageKey,
    vol: VolumeId,
) -> Result<Vec<u8>, FormatError> {
    let mac = key.superblock_mac(&mac_volume(&b, vol), signed(&b))?;
    b[MAC..].copy_from_slice(&mac);
    Ok(b)
}

/// Whether `slot` is one a superblock may hold: a passphrase slot with
/// its parameters between the floor and the ceiling.
fn bounded(slot: &Slot) -> Result<(), FormatError> {
    if slot.kind == SlotKind::Passphrase.number() && slot.params.within_bounds() {
        Ok(())
    } else {
        Err(field("slot out of bounds"))
    }
}

/// `slot`'s 125 bytes, or 125 zeros, into `out`.
fn write_position(out: &mut [u8], slot: Option<&Slot>) {
    out.fill(0);
    let Some(s) = slot else {
        return;
    };
    out[0] = s.kind;
    out[1..5].copy_from_slice(&s.params.m_kib.to_be_bytes());
    out[5..9].copy_from_slice(&s.params.t.to_be_bytes());
    out[9..13].copy_from_slice(&s.params.p.to_be_bytes());
    out[13..45].copy_from_slice(&s.salt);
    out[45..77].copy_from_slice(&s.check);
    out[77..].copy_from_slice(&s.wrapped);
}

/// A position's 125 bytes whose kind is 1, as a slot.
fn read_position(b: &[u8]) -> Slot {
    Slot {
        kind: b[0],
        params: SlotParams {
            m_kib: u32::from_be_bytes(take(b, 1)),
            t: u32::from_be_bytes(take(b, 5)),
            p: u32::from_be_bytes(take(b, 9)),
        },
        salt: take(b, 13),
        check: take(b, 45),
        wrapped: take(b, 77),
    }
}

/// The plain fields into bytes 8 to 50.
fn write_plain(out: &mut [u8], p: &Superblock) {
    out[VOL..SIZE].copy_from_slice(&p.vol_id.0.to_bytes());
    out[SIZE..FORMAT_MAJOR].copy_from_slice(&p.size.to_be_bytes());
    out[FORMAT_MAJOR..CREATED].copy_from_slice(&p.format_major.to_be_bytes());
    out[CREATED..SHARD].copy_from_slice(&p.created_at_ms.to_be_bytes());
    out[SHARD..SUITE].copy_from_slice(&p.shard_bytes.to_be_bytes());
}

/// The generation into bytes 91 to 99.
fn write_generation(out: &mut [u8], generation: u64) {
    out[GENERATION..POSITIONS].copy_from_slice(&generation.to_be_bytes());
}

/// A superblock to write as SSUP v3: at `create` (generation 1, the
/// operator's slot at position 0 and the recovery slot at 1), and for
/// the recovery file and `sb.copy`, which hold the same bytes. The
/// suite, F, lineage id, key id and KCV are the key's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSuperblock {
    /// The plain fields, as a v2 superblock has them.
    pub plain: Superblock,
    /// The generation: 1 at create, raised by one at every slot change.
    pub generation: u64,
    /// The eight positions, each empty or a slot.
    pub slots: [Option<Slot>; SLOT_POSITIONS],
}

impl NewSuperblock {
    /// The superblock's 1131 bytes, MACed under `key` for `vol`, the
    /// volume whose `sb/0` it is. Refused: a key whose suite or F is not
    /// in the fixed sets, no slot, a slot out of bounds (its kind, or a
    /// parameter outside the floor and the ceiling), generation 0, and
    /// `plain.vol_id` other than `vol`: what no reader would take is not
    /// written.
    pub fn encode(&self, key: &LineageKey, vol: VolumeId) -> Result<Vec<u8>, FormatError> {
        if self.plain.vol_id != vol {
            return Err(mismatch("volume id is not the one it is MACed for"));
        }
        if self.generation == 0 {
            return Err(field("generation is 0"));
        }
        if self.slots.iter().all(Option::is_none) {
            return Err(field("no slot"));
        }
        for slot in self.slots.iter().flatten() {
            bounded(slot)?;
        }
        let suite = key.suite().number();
        let frame = u32::try_from(key.frame().bytes())
            .ok()
            .filter(|f| FrameSize::from_bytes(*f) == Some(key.frame()))
            .filter(|_| Suite::from_number(suite) == Some(key.suite()))
            .ok_or_else(|| field("key's suite or F is not in the fixed sets"))?;
        let mut out = crate::frame(
            magic::SUPERBLOCK,
            VERSION,
            0,
            &[0u8; SSUP_V3_LEN - FRAME_LEN],
        );
        write_plain(&mut out, &self.plain);
        out[SUITE] = suite;
        out[F..LINEAGE].copy_from_slice(&frame.to_be_bytes());
        out[LINEAGE..KEY_ID].copy_from_slice(key.lineage());
        out[KEY_ID..KCV].copy_from_slice(&key.key_id().0.to_be_bytes());
        out[KCV..GENERATION].copy_from_slice(&key.kcv()?);
        write_generation(&mut out, self.generation);
        for (k, slot) in self.slots.iter().enumerate() {
            write_position(&mut out[position(k)], slot.as_ref());
        }
        sealed_with_mac(out, key, vol)
    }
}

/// An SSUP v3 as read, its fields bounded by the parse and its MAC not
/// yet checked: nothing it holds can be had from it but by
/// [`UnverifiedSuperblock::unlock`] or [`UnverifiedSuperblock::verify`]
/// (the module's docs). Its `Debug` shows none of it.
pub struct UnverifiedSuperblock {
    bytes: Vec<u8>,
    header: KeyHeader,
    plain: Superblock,
}

impl std::fmt::Debug for UnverifiedSuperblock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("UnverifiedSuperblock(..)")
    }
}

impl UnverifiedSuperblock {
    /// Step 3's parse of `bytes`, in the order of the module's docs. Acts
    /// on no field but to refuse it.
    pub fn parse(bytes: &[u8]) -> Result<Self, FormatError> {
        let m = magic::SUPERBLOCK;
        sealed_frame(bytes, m)?;
        let loose = planted(Plant::SbLengthLoose) && bytes.len() > SSUP_V3_LEN;
        if bytes.len() != SSUP_V3_LEN && !loose {
            return Err(FormatError::Length {
                magic: m,
                version: VERSION,
                got: bytes.len() as u64,
                want: SSUP_V3_LEN as u64,
            });
        }
        let mut slots: [Option<Slot>; SLOT_POSITIONS] = Default::default();
        for (k, slot) in slots.iter_mut().enumerate() {
            let at = &bytes[position(k)];
            match at[0] {
                0 => {
                    if at[1..].iter().any(|&b| b != 0) && !planted(Plant::SbEmptyPositionLoose) {
                        return Err(field("empty slot position holds bytes"));
                    }
                }
                1 => *slot = Some(read_position(at)),
                _ => return Err(field("slot position's kind is not 0 or 1")),
            }
        }
        let generation = u64::from_be_bytes(take(bytes, GENERATION));
        if generation == 0 {
            return Err(field("generation is 0"));
        }
        let header = KeyHeader {
            suite: bytes[SUITE],
            frame: u32::from_be_bytes(take(bytes, F)),
            lineage: take(bytes, LINEAGE),
            key_id: u32::from_be_bytes(take(bytes, KEY_ID)),
            kcv: take(bytes, KCV),
            generation,
            slots,
        };
        let plain = Superblock {
            vol_id: VolumeId(u128::from_be_bytes(take(bytes, VOL)).into()),
            size: u64::from_be_bytes(take(bytes, SIZE)),
            format_major: u16::from_be_bytes(take(bytes, FORMAT_MAJOR)),
            created_at_ms: u64::from_be_bytes(take(bytes, CREATED)),
            shard_bytes: u64::from_be_bytes(take(bytes, SHARD)),
        };
        Ok(UnverifiedSuperblock {
            bytes: bytes.to_vec(),
            header,
            plain,
        })
    }

    /// Steps 3 to 5 of a start (the note's §5): `skyzfs_crypt::unlock`
    /// on the parsed header, with the MAC over bytes [0, 1099) under the
    /// key for `vol`, the volume the reader derived itself; then the
    /// body's volume id must be `vol`. Every refusal of the crate is
    /// [`skyzfs_crypt::CryptError::DoesNotOpen`], but a KDF that could
    /// not run, which passes through as [`skyzfs_crypt::CryptError::Kdf`]
    /// (not a verdict on the passphrase or the header). Returns the
    /// verified superblock and the volume key with its context.
    pub fn unlock(
        self,
        kdf: &dyn Kdf,
        pass: &Passphrase,
        vol: VolumeId,
        choice: SlotChoice,
        expect: Option<&Expectation>,
    ) -> Result<(VerifiedSuperblock, LineageKey), FormatError> {
        self.unlock_slot(kdf, pass, vol, choice, expect)
            .map(|(superblock, key, _)| (superblock, key))
    }

    /// [`UnverifiedSuperblock::unlock`], with the position whose slot the
    /// passphrase opened (`skyzfs_crypt::unlock_slot`): the slot a `key
    /// change` replaces (M4.5f step f6).
    pub fn unlock_slot(
        self,
        kdf: &dyn Kdf,
        pass: &Passphrase,
        vol: VolumeId,
        choice: SlotChoice,
        expect: Option<&Expectation>,
    ) -> Result<(VerifiedSuperblock, LineageKey, SlotPosition), FormatError> {
        let volume = mac_volume(&self.bytes, vol);
        let mac = HeaderMac {
            volume: &volume,
            signed: signed(&self.bytes),
            mac: mac_of(&self.bytes),
        };
        let (key, at) = skyzfs_crypt::unlock_slot(kdf, pass, &self.header, mac, choice, expect)?;
        Ok((self.verified(vol)?, key, at))
    }

    /// Step 8 of a start: the superblock checked with the key already
    /// held and **no KDF** (`skyzfs_crypt::verify_header`: the fields
    /// bounded, the suite, F, lineage id and key id the key's, the MAC
    /// for `vol`, the KCV, the expectation); then the body's volume id
    /// must be `vol`. The caller compares the generation with its copy's
    /// (step 8 requires a higher one).
    pub fn verify(
        self,
        key: &LineageKey,
        vol: VolumeId,
        expect: Option<&Expectation>,
    ) -> Result<VerifiedSuperblock, FormatError> {
        let volume = mac_volume(&self.bytes, vol);
        let mac = HeaderMac {
            volume: &volume,
            signed: signed(&self.bytes),
            mac: mac_of(&self.bytes),
        };
        skyzfs_crypt::verify_header(key, &self.header, mac, expect)?;
        self.verified(vol)
    }

    /// After the MAC: the body's volume id must be the reader's.
    fn verified(self, vol: VolumeId) -> Result<VerifiedSuperblock, FormatError> {
        if self.plain.vol_id != vol {
            return Err(mismatch("volume id is not the reader's"));
        }
        Ok(VerifiedSuperblock {
            bytes: self.bytes,
            header: self.header,
            plain: self.plain,
        })
    }
}

/// An SSUP v3 whose MAC holds for the reader's volume, under the key the
/// reader holds or unwrapped: only [`UnverifiedSuperblock::unlock`] and
/// [`UnverifiedSuperblock::verify`] make one. Its `Debug` shows the
/// plain fields and the header (a slot's `Debug` shows neither its check
/// nor its wrapped key), not the bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct VerifiedSuperblock {
    bytes: Vec<u8>,
    header: KeyHeader,
    plain: Superblock,
}

impl std::fmt::Debug for VerifiedSuperblock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VerifiedSuperblock")
            .field("plain", &self.plain)
            .field("header", &self.header)
            .finish_non_exhaustive()
    }
}

impl VerifiedSuperblock {
    /// The plain fields: the volume's id, size, format and geometry.
    pub fn plain(&self) -> &Superblock {
        &self.plain
    }

    /// The fields the keys rest on: suite, F, lineage id, key id, KCV,
    /// generation and the eight positions.
    pub fn key_header(&self) -> &KeyHeader {
        &self.header
    }

    /// The generation (the note's §3.1), for step 8's comparison and the
    /// status's `sb_generation`.
    pub fn generation(&self) -> u64 {
        self.header.generation
    }

    /// The 1131 bytes as read, for the byte-for-byte comparison of `sb/0`
    /// with `sb.copy` (step 8).
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// `key` must be the one this superblock's header names: its suite,
    /// F, lineage id, key id and KCV.
    fn key_is_its(&self, key: &LineageKey) -> Result<(), FormatError> {
        let h = &self.header;
        let same = key.suite().number() == h.suite
            && key.frame().bytes() == u64::from(h.frame)
            && key.lineage() == &h.lineage
            && key.key_id() == KeyId(h.key_id)
            && key.kcv()? == h.kcv;
        if same {
            Ok(())
        } else {
            Err(mismatch("key is not the superblock's"))
        }
    }

    /// `vol` must be this superblock's volume.
    fn vol_is_its(&self, vol: VolumeId) -> Result<(), FormatError> {
        if self.plain.vol_id == vol {
            Ok(())
        } else {
            Err(mismatch("volume id is not the one it is MACed for"))
        }
    }

    /// This superblock's 1131 bytes changed by `change`, MACed again
    /// under `key` for `vol`.
    fn remade(
        &self,
        key: &LineageKey,
        vol: VolumeId,
        change: impl FnOnce(&mut [u8]),
    ) -> Result<Vec<u8>, FormatError> {
        let mut out = self.bytes[..SSUP_V3_LEN].to_vec();
        change(&mut out);
        sealed_with_mac(out, key, vol)
    }

    /// The superblock with position `at` set to `slot`, or emptied
    /// (the note's §3.5, at the byte level): the other seven positions'
    /// bytes copied as they are, never re-encoded and never moved; the
    /// generation raised by one (refused past `u64::MAX`); MACed again for
    /// `vol`. Refused: a key or a volume that is not this superblock's, a
    /// slot out of bounds, and the removal of the last slot. Whether a new
    /// slot wraps the same volume key is checked where it is made
    /// (`skyzfs_crypt::make_passphrase_slot`).
    pub fn change_slot(
        &self,
        key: &LineageKey,
        vol: VolumeId,
        at: SlotPosition,
        slot: Option<Slot>,
    ) -> Result<Vec<u8>, FormatError> {
        self.key_is_its(key)?;
        self.vol_is_its(vol)?;
        if let Some(s) = &slot {
            bounded(s)?;
        }
        let k = usize::from(at.get());
        let others = (self.header.slots.iter().enumerate())
            .filter(|(n, s)| *n != k && s.is_some())
            .count();
        if slot.is_none() && others == 0 {
            return Err(field("no slot would be left"));
        }
        let generation = if planted(Plant::GenerationKept) {
            self.header.generation
        } else {
            (self.header.generation.checked_add(1))
                .ok_or_else(|| field("generation would pass u64::MAX"))?
        };
        self.remade(key, vol, |out| {
            if slot.is_none() && planted(Plant::SlotChangeCompacts) {
                out.copy_within(position(k).end..MAC, position(k).start);
                out[position(SLOT_POSITIONS - 1)].fill(0);
            } else {
                write_position(&mut out[position(k)], slot.as_ref());
            }
            write_generation(out, generation);
        })
    }

    /// The superblock of a clone of this volume (the note's §4.3):
    /// `clone`'s plain fields, and the suite, F, lineage id, key id, KCV,
    /// generation and the eight positions copied byte for byte (the
    /// slots' wraps name the lineage, not the volume, so they open in the
    /// clone); MACed for the clone's own volume id. Refused: a key that is
    /// not this superblock's, and a clone of the same volume id.
    pub fn for_clone(&self, key: &LineageKey, clone: Superblock) -> Result<Vec<u8>, FormatError> {
        self.key_is_its(key)?;
        if clone.vol_id == self.plain.vol_id {
            return Err(mismatch("clone is its source's volume"));
        }
        self.remade(key, clone.vol_id, |out| write_plain(out, &clone))
    }

    /// The superblock at `generation`, every other byte as it is, MACed
    /// again for `vol`: `key restore-header` from the recovery file (the
    /// note's §8), whose copy must be put above the generation found.
    /// Refused at or below this superblock's generation, and for a key or
    /// a volume that is not this superblock's.
    pub fn with_generation(
        &self,
        key: &LineageKey,
        vol: VolumeId,
        generation: u64,
    ) -> Result<Vec<u8>, FormatError> {
        self.key_is_its(key)?;
        self.vol_is_its(vol)?;
        if generation <= self.header.generation {
            return Err(field("generation is not above the current one"));
        }
        self.remade(key, vol, |out| write_generation(out, generation))
    }
}
