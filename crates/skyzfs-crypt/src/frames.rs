//! A segment's frames (the note's §3.3) and the widened ranged read
//! (§3.4).
//!
//! A segment of n plaintext bytes is cut into ⌈n/F⌉ frames of F bytes,
//! the last of 1 to F; each is stored as its ciphertext and then its
//! 16-byte tag, so plaintext offset o is in frame ⌊o/F⌋, whose stored
//! bytes begin at ⌊o/F⌋·(F + 16). The segment's key is derived from the
//! whole context, the namespace volume id included (review N1, K4); the
//! nonce is the frame index; the associated data names the format, the
//! suite, the namespace, the key id, the segment, F and the frame index.
//! There is no last-frame flag (review N3): the reader cannot know the
//! segment's length, and the store returns the bytes to an object's end
//! for a range that ends past it.

use std::ops::Range;

use ring::aead;

use crate::error::{AuthKind, CryptError};
use crate::keys::{aead_key, nonce, KeyId, LineageKey, SegmentId, VolumeId, KEY_LEN};
use crate::plant::{planted, Plant};

/// The length of a frame's GCM tag, in bytes.
pub const TAG_LEN: usize = 16;
/// The frame layout's version, the first byte of every frame's
/// associated data.
pub const FRAME_FORMAT: u8 = 1;
/// The segment key's HKDF label (§3.2). Named once: it holds `seg/`, which
/// the engine's list of the places that name a segment's object key
/// (`SEGMENT_KEY_SITES`, M4.5b) knows as a label, with no key and no I/O.
const SEGMENT_LABEL: &[u8] = b"skyzfs/seg/v1";

/// The plaintext size of a frame, from the fixed set that SSUP v3 may
/// record (§3.3, Q1): {64 KiB} in v1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FrameSize {
    /// 64 KiB.
    K64,
}

/// The frames and the stored bytes that hold a plaintext range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Widened {
    /// The frames, by index.
    pub frames: Range<u64>,
    /// Their stored bytes: the range to GET.
    pub stored: Range<u64>,
}

impl FrameSize {
    /// F, in plaintext bytes.
    pub const fn bytes(self) -> u64 {
        match self {
            FrameSize::K64 => 64 * 1024,
        }
    }

    /// A stored frame's bytes, F + 16, for every frame but a short last
    /// one.
    pub const fn stored_bytes(self) -> u64 {
        self.bytes() + TAG_LEN as u64
    }

    /// The frame size whose F is `bytes`, if it is in the fixed set.
    pub const fn from_bytes(bytes: u32) -> Option<FrameSize> {
        match bytes {
            65536 => Some(FrameSize::K64),
            _ => None,
        }
    }

    /// F as SSUP v3 and the derivations write it, four bytes big-endian.
    pub(crate) const fn be(self) -> [u8; 4] {
        // F is 64 KiB, well below u32::MAX.
        (self.bytes() as u32).to_be_bytes()
    }

    /// The number of frames of a segment of `n` plaintext bytes.
    pub const fn frames(self, n: u64) -> u64 {
        n.div_ceil(self.bytes())
    }

    /// The stored length of a segment of `n` plaintext bytes:
    /// n + 16·⌈n/F⌉.
    pub const fn stored_len(self, n: u64) -> u64 {
        n + TAG_LEN as u64 * self.frames(n)
    }

    /// The plaintext length of a segment stored in `stored` bytes (§6:
    /// n = T − 16·⌈T/(F+16)⌉), or `None` where no plaintext length gives
    /// it (a last frame of 16 bytes or fewer).
    pub const fn plain_len(self, stored: u64) -> Option<u64> {
        let frames = stored.div_ceil(self.stored_bytes());
        if frames == 0 {
            return Some(0);
        }
        let last = stored - (frames - 1) * self.stored_bytes();
        if last <= TAG_LEN as u64 {
            return None;
        }
        Some(stored - TAG_LEN as u64 * frames)
    }

    /// The frames that hold the plaintext range `plain`, and their stored
    /// bytes, from the first frame's start to the last frame's end
    /// (§3.4). An empty range holds no frame.
    pub fn widen(self, plain: Range<u64>) -> Result<Widened, CryptError> {
        if plain.start > plain.end {
            return Err(CryptError::BadRange(plain));
        }
        let first = plain.start / self.bytes();
        let end = if plain.start == plain.end {
            first
        } else {
            (plain.end - 1) / self.bytes() + 1
        };
        let start = first.checked_mul(self.stored_bytes());
        let stop = end.checked_mul(self.stored_bytes());
        match (start, stop) {
            (Some(start), Some(stop)) => Ok(Widened {
                frames: first..end,
                stored: start..stop,
            }),
            _ => Err(CryptError::BadRange(plain)),
        }
    }
}

impl LineageKey {
    /// The key of `segment` found under `namespace`, with `key_id` (§3.2:
    /// `"skyzfs/seg/v1"` ‖ suite ‖ namespace volume id ‖ key id ‖ segment
    /// id ‖ F).
    fn segment_key(
        &self,
        namespace: &VolumeId,
        segment: &SegmentId,
        key_id: KeyId,
    ) -> Result<aead::LessSafeKey, CryptError> {
        let suite = [self.suite.number()];
        let (key_id, frame) = (key_id.be(), self.frame.be());
        let key = if planted(Plant::KeyNoNamespace) {
            self.derive(&[SEGMENT_LABEL, &suite, &key_id, segment, &frame])?
        } else {
            self.derive(&[SEGMENT_LABEL, &suite, namespace, &key_id, segment, &frame])?
        };
        let bytes: &[u8; KEY_LEN] = &key;
        aead_key(bytes)
    }

    /// The associated data of frame `index` (§3.2: format version ‖ suite
    /// ‖ namespace volume id ‖ key id ‖ segment id ‖ F ‖ frame index).
    /// `last` is the plant P4's flag only.
    fn frame_aad(
        &self,
        namespace: &VolumeId,
        segment: &SegmentId,
        key_id: KeyId,
        index: u64,
        last: bool,
    ) -> Vec<u8> {
        let mut aad = Vec::with_capacity(2 + 16 + 4 + 16 + 4 + 8 + 1);
        aad.push(FRAME_FORMAT);
        aad.push(self.suite.number());
        aad.extend_from_slice(namespace);
        aad.extend_from_slice(&key_id.be());
        aad.extend_from_slice(segment);
        aad.extend_from_slice(&self.frame.be());
        if !planted(Plant::AadNoIndex) {
            aad.extend_from_slice(&index.to_be_bytes());
        }
        if planted(Plant::LastFrameFlag) {
            aad.push(u8::from(last));
        }
        aad
    }

    /// The nonce of frame `index`: the index as 96 bits, big-endian.
    fn frame_nonce(index: u64) -> aead::Nonce {
        if planted(Plant::NonceZero) || planted(Plant::AadNoIndex) {
            return nonce(0);
        }
        nonce(index)
    }

    /// The stored bytes of segment `segment` of the volume `namespace`
    /// whose plaintext is `plain`: each frame's ciphertext and then its
    /// tag, n + 16·⌈n/F⌉ bytes in all. Deterministic: the same segment
    /// sealed again gives the same bytes, so that a PUT made again sends
    /// what the first sent (§3.3).
    pub fn seal_segment(
        &self,
        namespace: &VolumeId,
        segment: &SegmentId,
        plain: &[u8],
    ) -> Result<Vec<u8>, CryptError> {
        let key = self.segment_key(namespace, segment, self.key_id)?;
        let f = self.frame.bytes() as usize;
        let n = plain.len() as u64;
        let mut out = Vec::with_capacity(self.frame.stored_len(n) as usize);
        let frames = self.frame.frames(n);
        for (index, chunk) in (0u64..).zip(plain.chunks(f)) {
            let aad = self.frame_aad(namespace, segment, self.key_id, index, index + 1 == frames);
            let at = out.len();
            out.extend_from_slice(chunk);
            let tag = key
                .seal_in_place_separate_tag(
                    Self::frame_nonce(index),
                    aead::Aad::from(aad.as_slice()),
                    &mut out[at..],
                )
                .map_err(|_| CryptError::Crypto("AES-256-GCM seal of a frame"))?;
            out.extend_from_slice(tag.as_ref());
        }
        Ok(out)
    }

    /// The plaintext range `plain` of segment `segment` found under
    /// `namespace`, from `stored`: the bytes the store returned for
    /// [`FrameSize::widen`]'s stored range, which end at the object's end
    /// where the range passes it (§3.4). Every frame returned is opened;
    /// every frame but the last is F + 16 bytes, the last at least 17.
    ///
    /// Errors: [`CryptError::Auth`] of a frame where a tag fails (one
    /// flipped byte, a frame moved to another index, segment, namespace
    /// or key id); [`CryptError::Short`] where the bytes end before
    /// `plain` does; [`CryptError::Frames`] where the bytes are more than
    /// the frames asked or the last is too short. Never other bytes.
    pub fn open_segment_range(
        &self,
        namespace: &VolumeId,
        segment: &SegmentId,
        plain: Range<u64>,
        stored: &[u8],
    ) -> Result<Vec<u8>, CryptError> {
        let widened = self.frame.widen(plain.clone())?;
        let asked = widened.stored.end - widened.stored.start;
        if stored.len() as u64 > asked {
            return Err(CryptError::Frames(format!(
                "{} bytes for frames of {asked}",
                stored.len()
            )));
        }
        if plain.is_empty() {
            return Ok(Vec::new());
        }
        let key = self.segment_key(namespace, segment, self.key_id)?;
        let f = self.frame.bytes();
        let mut out = Vec::with_capacity(stored.len());
        let mut buf = Vec::with_capacity(self.frame.stored_bytes() as usize);
        let chunks = stored.chunks(self.frame.stored_bytes() as usize);
        for (index, chunk) in (widened.frames.start..).zip(chunks) {
            if chunk.len() <= TAG_LEN {
                return Err(CryptError::Frames(format!(
                    "frame {index} of {} bytes",
                    chunk.len()
                )));
            }
            let last = (chunk.len() as u64) < self.frame.stored_bytes();
            buf.clear();
            buf.extend_from_slice(chunk);
            let opened = self.open_frame(&key, namespace, segment, index, last, &mut buf);
            match opened {
                Ok(len) => out.extend_from_slice(&buf[..len]),
                Err(e) => {
                    if !planted(Plant::TrialKeyIds) {
                        return Err(e);
                    }
                    // Plant P20: a failed frame tried again under other
                    // key ids, what review N8 forbids.
                    let mut found = false;
                    for other in 1..=4u32 {
                        let other = KeyId(other);
                        if other == self.key_id {
                            continue;
                        }
                        let key = self.segment_key(namespace, segment, other)?;
                        buf.clear();
                        buf.extend_from_slice(chunk);
                        let aad = self.frame_aad(namespace, segment, other, index, last);
                        if let Ok(p) = key.open_in_place(
                            Self::frame_nonce(index),
                            aead::Aad::from(aad.as_slice()),
                            &mut buf,
                        ) {
                            let len = p.len();
                            out.extend_from_slice(&buf[..len]);
                            found = true;
                            break;
                        }
                    }
                    if !found {
                        return Err(e);
                    }
                }
            }
        }
        let base = widened.frames.start * f;
        let ends = base + out.len() as u64;
        if plain.end > ends {
            return Err(CryptError::Short { asked: plain, ends });
        }
        let from = (plain.start - base) as usize;
        out.truncate((plain.end - base) as usize);
        out.drain(..from);
        Ok(out)
    }

    /// Open frame `index` in place in `buf` (ciphertext and tag): the
    /// plaintext's length, at the start of `buf`.
    fn open_frame(
        &self,
        key: &aead::LessSafeKey,
        namespace: &VolumeId,
        segment: &SegmentId,
        index: u64,
        last: bool,
        buf: &mut [u8],
    ) -> Result<usize, CryptError> {
        let aad = self.frame_aad(namespace, segment, self.key_id, index, last);
        key.open_in_place(
            Self::frame_nonce(index),
            aead::Aad::from(aad.as_slice()),
            buf,
        )
        .map(|p| p.len())
        .map_err(|_| CryptError::Auth(AuthKind::Frame))
    }
}
