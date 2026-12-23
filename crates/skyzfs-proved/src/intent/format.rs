//! The page format of the intent map's file, and the rules by which a
//! start trusts a map that it finds.
//!
//! **Nothing in this module is proved** (FIP-0001 §6): the verifier does
//! not look at it, and the tests of `inplace/intent.rs` in
//! `skyzfs-local` and of this crate are what holds it. What a write is
//! to hold ([`Write`]) and what a map found names from then on
//! ([`IntentMap::found`]) are proved.
//!
//! # The file
//!
//! Pages of 4 KiB: page 0 is the header, and page *p* ≥ 1 holds the bits
//! of regions `(p - 1) * PER_PAGE ..`; a bit set is a region named. Every
//! page ends with a CRC-32C of the rest of it, and a bit page begins with
//! its own number, so that a page torn by a power cut, or one written for
//! another place, is seen. A map that is missing or cannot be read is not
//! taken up.
//!
//! | Header, bytes | |
//! |---|---|
//! | 0..8 | `SKZINTNT` |
//! | 8..12 | the version, 2 |
//! | 16..32 | the volume's identity |
//! | 32..40 | the blocks of a region |
//! | 40..48 | the volume's blocks |
//! | 48..64 | the start token |
//! | 64 | 1 if there is a base |
//! | 72..80 | the base's number |
//! | 80..88 | its transaction group |
//! | 88..104 | its cut state |
//!
//! | Bit page, bytes | |
//! |---|---|
//! | 0..8 | its number |
//! | 8..4092 | its bits |
//!
//! Numbers are little-endian, and what is not named is zero.
//!
//! # Trust
//!
//! A start takes up the map only if all of these hold, and otherwise
//! the whole volume counts as changed ([`Distrust`]):
//!
//! - every page is whole (its checksum holds), of this format, for this
//!   volume (its identity) and this region size;
//! - it names the start token of the start before this one: every open
//!   writes a new token before it changes anything else, and a start
//!   that kept the map records its own token in it, synced, before it
//!   serves. A start that did not keep it (one that held no cuts, a
//!   refused one, a build without the map) leaves the token of an older
//!   start, and a write it made can be in a region whose bit is clear;
//! - it has a base: without a committed cut, there is nothing for its
//!   regions to differ from, and the whole volume is the next upload.

use super::{Base, Holds, IntentMap, Shape, Write, PAGE, PER_PAGE, WORDS_PER_PAGE};

/// The header's first bytes.
const MAGIC: [u8; 8] = *b"SKZINTNT";

/// This format's version. A file of another is not taken up. Version 2
/// (M2.4) names the base's cut state ([`Base::state`]); a map of
/// version 1 counts the whole volume as changed once.
pub const VERSION: u32 = 2;

/// Where a bit page's bits begin: after its number.
const BITS_AT: usize = 8;

/// Where every page's checksum lies: its last four bytes.
const SUM_AT: usize = PAGE - 4;

// A bit page has room for as many regions as the proved code puts in one.
const _: () = assert!(PER_PAGE == ((SUM_AT - BITS_AT) * 8) as u64);
const _: () = assert!(WORDS_PER_PAGE == (PER_PAGE as usize).div_ceil(64));

/// Why a start does not take up the map it found.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Distrust {
    /// There is no map.
    #[error("there is no intent map")]
    Missing,
    /// It could not be read whole.
    #[error("the intent map could not be read: {0}")]
    Unreadable(String),
    /// A page's checksum does not hold, or a bit page names another
    /// place: a page torn by a power cut, or damaged.
    #[error("page {0} of the intent map is not whole")]
    Torn(u64),
    /// Another format.
    #[error("the intent map is of another format")]
    Format,
    /// Another version of the format, read before the header's
    /// checksum.
    #[error("the intent map is of version {0}, and this daemon reads version {VERSION}")]
    Version(u32),
    /// Another volume's: one made again in the same directory.
    #[error("the intent map is another volume's")]
    Identity,
    /// Another region size, or another length of volume.
    #[error("the intent map has another region size or volume length")]
    Shape,
    /// It does not name the token of the start before this one: an open
    /// that did not keep it came between.
    #[error("the intent map was not kept by the start before this one")]
    Token,
    /// No cut was committed since it began.
    #[error("the intent map has no committed cut")]
    NoBase,
}

impl IntentMap {
    /// The map in `bytes`, the whole file as read, checked against
    /// `shape`. Its token and base are checked by [`IntentMap::trust`].
    /// What it names is taken as durable ([`IntentMap::found`]): the
    /// caller syncs the file before it relies on that (a page a dead
    /// instance wrote by direct I/O can still be in the device's cache).
    pub fn read(bytes: &[u8], shape: Shape) -> Result<Self, Distrust> {
        if bytes.len() < PAGE {
            return Err(Distrust::Format);
        }
        let page = |p: u64| &bytes[p as usize * PAGE..(p as usize + 1) * PAGE];
        let header = page(0);
        if header[..8] != MAGIC {
            return Err(Distrust::Format);
        }
        let u32_at =
            |at: usize| u32::from_le_bytes(header[at..at + 4].try_into().unwrap_or([0; 4]));
        let u64_at =
            |at: usize| u64::from_le_bytes(header[at..at + 8].try_into().unwrap_or([0; 8]));
        // The version before the checksum: a map of another version is
        // refused as such, whatever its checksum (the lead's condition
        // on M2.4b's question 4).
        let version = u32_at(8);
        if version != VERSION {
            return Err(Distrust::Version(version));
        }
        if !whole(header) {
            return Err(Distrust::Torn(0));
        }
        if header[16..32] != shape.identity {
            return Err(Distrust::Identity);
        }
        if u64_at(32) != shape.region_blocks || u64_at(40) != shape.blocks {
            return Err(Distrust::Shape);
        }
        if bytes.len() as u64 != shape.file_len() {
            return Err(Distrust::Shape);
        }
        let mut token = [0; 16];
        token.copy_from_slice(&header[48..64]);
        let base = (header[64] == 1).then(|| {
            let mut state = [0; 16];
            state.copy_from_slice(&header[88..104]);
            Base {
                state,
                number: u64_at(72),
                group: u64_at(80),
            }
        });
        let mut words = Vec::with_capacity(shape.bit_pages() as usize * WORDS_PER_PAGE);
        for p in 1..=shape.bit_pages() {
            let bits = page(p);
            if !whole(bits) {
                return Err(Distrust::Torn(p));
            }
            if u64::from_le_bytes(bits[..8].try_into().unwrap_or([0; 8])) != p {
                return Err(Distrust::Torn(p));
            }
            // The last word is half there.
            for word in bits[BITS_AT..SUM_AT].chunks(8) {
                let mut eight = [0u8; 8];
                eight[..word.len()].copy_from_slice(word);
                words.push(u64::from_le_bytes(eight));
            }
        }
        IntentMap::found(shape, token, base, words).ok_or(Distrust::Shape)
    }

    /// Whether a start that found start token `found` may take this map
    /// up. Whether the start acknowledges a failure does not matter: see
    /// `inplace/intent.rs` in `skyzfs-local`.
    pub fn trust(&self, found: Option<[u8; 16]>) -> Result<(), Distrust> {
        if found != Some(self.token) {
            return Err(Distrust::Token);
        }
        if self.base.is_none() {
            return Err(Distrust::NoBase);
        }
        Ok(())
    }
}

impl Write {
    /// The page's bytes, into `image`: a page of zeros.
    pub fn image_into(&self, image: &mut [u8]) {
        match &self.holds {
            Holds::Header { shape, token, base } => header_into(shape, token, *base, image),
            Holds::Bits { page, words } => {
                image[..8].copy_from_slice(&page.to_le_bytes());
                for (at, word) in image[BITS_AT..SUM_AT].chunks_mut(8).zip(words) {
                    at.copy_from_slice(&word.to_le_bytes()[..at.len()]);
                }
            }
        }
        seal(image);
    }
}

fn header_into(shape: &Shape, token: &[u8; 16], base: Option<Base>, image: &mut [u8]) {
    image[..8].copy_from_slice(&MAGIC);
    image[8..12].copy_from_slice(&VERSION.to_le_bytes());
    image[16..32].copy_from_slice(&shape.identity);
    image[32..40].copy_from_slice(&shape.region_blocks.to_le_bytes());
    image[40..48].copy_from_slice(&shape.blocks.to_le_bytes());
    image[48..64].copy_from_slice(token);
    if let Some(base) = base {
        image[64] = 1;
        image[72..80].copy_from_slice(&base.number.to_le_bytes());
        image[80..88].copy_from_slice(&base.group.to_le_bytes());
        image[88..104].copy_from_slice(&base.state);
    }
}

/// Whether a page's checksum holds.
pub fn whole(page: &[u8]) -> bool {
    let sum = u32::from_le_bytes(page[SUM_AT..].try_into().unwrap_or([0; 4]));
    crc32c::crc32c(&page[..SUM_AT]) == sum
}

/// Put a page's checksum in place.
pub fn seal(page: &mut [u8]) {
    let sum = crc32c::crc32c(&page[..SUM_AT]);
    page[SUM_AT..].copy_from_slice(&sum.to_le_bytes());
}

/// Whether a page begins as the header of a map does, and is whole.
pub fn is_header(page: &[u8]) -> bool {
    page[..8] == MAGIC && whole(page)
}

/// The defect `rebase --plant keep-evict-early` plants (M3.10): put
/// `token` in the place of a header's start token, and its checksum.
pub fn put_token(header: &mut [u8], token: [u8; 16]) {
    header[48..64].copy_from_slice(&token);
    seal(header);
}
