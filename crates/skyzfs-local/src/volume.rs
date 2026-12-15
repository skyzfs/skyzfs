//! The volume file: what makes a directory a volume of the in-place
//! store, and what the store must know of it before it touches the
//! image.
//!
//! # The file
//!
//! [`VOLUME_NAME`] in the volume's directory. It is written by
//! [`Volume::create`]: under another name ([`VOLUME_NEW_NAME`]), synced,
//! renamed, and the directory synced. Only a change of the volume's
//! policy writes it again, by the same procedure over the file that is
//! there (the M3 notes' "N2 additions"): the promotion of a hydrated
//! `cache` volume to `complete` (M3.7, `inplace/hydrate.rs`), and the
//! demotion of a `complete` one to `cache` (`inplace/demote.rs`). Nothing
//! else changes it; a death in the procedure leaves the old file or the
//! new one, whole. Little endian.
//!
//! | Offset | Bytes | Field |
//! |---|---|---|
//! | 0 | 8 | magic `SKYZVOL1` |
//! | 8 | 16 | the volume's id |
//! | 24 | 8 | the volume's size in bytes |
//! | 32 | 4 | the volume's block size in bytes |
//! | 36 | 4 | the write unit: what the layers below the store rewrite as a whole when a part of it is written ([`write_unit_for`]) |
//! | 40 | 16 | the store's identity: random at create, and how a record outside the directory names this volume |
//! | 56 | 4 | CRC-32C of bytes 0 to 55 |
//!
//! **Versions.** The magic names the version, and a file is read only if
//! its length and its magic are exactly a version's, as the daemon's
//! status file is. A daemon that meets a version it does not know
//! refuses the volume and says so; it does not guess.
//!
//! **Version 2** (`SKYZVOL2`, 64 bytes; work package M3.1a) has the
//! fields above at the same offsets, then:
//!
//! | Offset | Bytes | Field |
//! |---|---|---|
//! | 56 | 4 | the policy ([`Policy`]): 0 `complete`, 1 `cache` |
//! | 60 | 4 | CRC-32C of bytes 0 to 59 |
//!
//! **Version 3** (`SKYZVOL3`, 80 bytes; M3.8) has the fields of
//! version 2 at the same offsets, the policy always 1 (`cache`), then:
//!
//! | Offset | Bytes | Field |
//! |---|---|---|
//! | 60 | 8 | the bound in bytes ([`Bound::bytes`]), above zero |
//! | 68 | 8 | `zfs_dirty_data_max` as read at the creation ([`Bound::dirty_data_max`]) |
//! | 76 | 4 | CRC-32C of bytes 0 to 75 |
//!
//! A `complete` volume is written as version 1, so that every volume
//! made before M3 and every one made since without a base reads the
//! same to an older daemon; version 2 is written for `cache` volumes
//! with no bound only, which an older daemon refuses as unknown rather
//! than serving the image's holes as zeros (M3 notes, N2); version 3
//! for bounded `cache` volumes only, which a daemon before M3.8 refuses
//! as unknown rather than serving them with no bound. All three are
//! read; a version 2 file is an unbounded `cache` volume (M3 notes,
//! "M3.8: design note", item 3).
//!
//! # The start token
//!
//! [`START_NAME`] in the volume's directory holds sixteen random bytes,
//! which every open of the volume writes anew, synced, before it
//! changes anything else ([`write_start_token`]). A held cut's state
//! records the token under which its instance served, and a start takes
//! the state up only if the token it found is that one (M2.2b): an open
//! between them, with cuts held or not, from the same run directory or
//! another, changes the token, and the state is begun anew. A token
//! that cannot be read whole is none, and matches no state.
//!
//! Design §5.2 calls it the start generation. It is random and not
//! counted: the rule needs only that it changes, and a random token
//! never comes again, even where the file was lost or a volume was made
//! again in the directory, where a count would start over.
//!
//! A directory that holds the log store's superblock ([`LEGACY_NAME`])
//! was made by a daemon from before M1.3t and is refused: the volume is
//! to be created again. There is no conversion.

use std::io;

use crate::io::{Dir, File};

/// The volume file's name in the volume's directory.
pub const VOLUME_NAME: &str = "volume";

/// What the volume file is made under before it is renamed.
pub const VOLUME_NEW_NAME: &str = "volume.new";

/// The failure marker's name: written when the volume fails, so that a
/// later start finds it. Its content is nothing; its presence is all.
pub const MARKER_NAME: &str = "volume.failed";

/// The log store's superblock: a directory that holds it was made by a
/// daemon with a log store, before M1.3t.
pub const LEGACY_NAME: &str = "log.super";

/// The start token's name in the volume's directory (see the module
/// documentation).
pub const START_NAME: &str = "volume.start";

/// The length of a start token.
const START_LEN: u64 = 16;

/// The start token the last open wrote, if it can be read whole.
pub fn start_token<D: Dir>(dir: &D) -> Option<[u8; 16]> {
    let file = dir.open(START_NAME).ok()?;
    if file.len().ok()? != START_LEN {
        return None;
    }
    let mut token = [0; 16];
    file.read_at(0, &mut token).ok()?;
    Some(token)
}

/// Write `token` as the start token, and sync it: the file, and the
/// directory where the file is new.
pub fn write_start_token<D: Dir>(dir: &D, token: [u8; 16]) -> io::Result<()> {
    let (mut file, created) = match dir.open(START_NAME) {
        Ok(file) => (file, false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => (dir.create(START_NAME)?, true),
        Err(e) => return Err(e),
    };
    file.write_at(0, &token)?;
    file.sync()?;
    if created {
        dir.sync()?;
    }
    Ok(())
}

const MAGIC: &[u8; 8] = b"SKYZVOL1";
const LEN: usize = 60;
const MAGIC_2: &[u8; 8] = b"SKYZVOL2";
const LEN_2: usize = 64;
const MAGIC_3: &[u8; 8] = b"SKYZVOL3";
const LEN_3: usize = 80;

/// What the volume holds locally (design §5.1; M3 notes N1 and N2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Policy {
    /// Every block is in the home image: a hole there reads as zeros.
    #[default]
    Complete,
    /// Only the blocks the present map names are; the others are the
    /// base's, in object storage, and are fetched when read
    /// (`crate::inplace::present`).
    Cache,
}

/// The smallest write unit: no page and no physical sector is smaller.
pub const MIN_WRITE_UNIT: u32 = 4096;
/// The largest write unit a volume can have.
pub const MAX_WRITE_UNIT: u32 = 65536;

/// What the volume file says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Volume {
    /// The volume's id.
    pub id: [u8; 16],
    /// The volume's size in bytes.
    pub size: u64,
    /// The volume's block size in bytes.
    pub block_size: u32,
    /// The write unit: a power of two from [`MIN_WRITE_UNIT`] to
    /// [`MAX_WRITE_UNIT`].
    pub write_unit: u32,
    /// The store's identity.
    pub identity: [u8; 16],
    /// What the volume holds locally.
    pub policy: Policy,
    /// A `cache` volume's bound (M3.8), as `clone --bound` or
    /// `create --cache-of-head --bound` gave it; `None`: unbounded.
    pub bound: Option<Bound>,
}

/// A `cache` volume's bound, and what the node's ZFS said when it was
/// set (M3 notes, "M3.8: design note", items 3 and 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bound {
    /// The most bytes on flash the volume may hold (N3's count): above
    /// zero.
    pub bytes: u64,
    /// `zfs_dirty_data_max` as read at the creation, in bytes: the
    /// floor and the reserve come from it at a start where the
    /// parameter cannot be read (Q6). Nothing derived from it is kept.
    pub dirty_data_max: u64,
}

/// Why a directory's volume file cannot be read. None of these fails
/// the volume: the start is refused and nothing is written.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum VolumeError {
    /// The directory holds no volume file.
    #[error("the directory holds no volume file (`{VOLUME_NAME}`)")]
    Missing,
    /// The directory holds the log store's superblock.
    #[error(
        "the directory holds a volume created by a daemon with a log store (before M1.3t), \
         which this daemon does not serve and does not convert; create a new volume in another \
         directory, or remove this one's files first (its data is lost then)"
    )]
    Legacy,
    /// A volume file of a version this daemon does not know.
    #[error(
        "the volume file is of a version this daemon does not know (magic {magic:?}, {len} \
         bytes): written by a newer daemon, or not a volume file"
    )]
    Unknown {
        /// Its first bytes, as far as they go.
        magic: String,
        /// Its length.
        len: usize,
    },
    /// A volume file of this version whose checksum or values do not
    /// hold.
    #[error("the volume file is damaged: {0}")]
    Damaged(&'static str),
    /// It could not be read.
    #[error("reading the volume file: {0:?}")]
    Io(io::ErrorKind),
}

/// The write unit of the system the daemon runs on: its page, within
/// what a volume can have.
pub fn system_write_unit() -> u32 {
    page_unit(crate::fs::page_size())
}

/// The write unit of a system whose page is `page` bytes: the page,
/// within what a volume can have.
fn page_unit(page: u32) -> u32 {
    page.clamp(MIN_WRITE_UNIT, MAX_WRITE_UNIT)
}

/// The write unit to give a new volume in a directory whose file system
/// has blocks of `block` bytes ([`crate::io::Dir::block_size`]): the
/// larger of [`system_write_unit`] and the block. A file system writes
/// back whole blocks, so a write unit below its block would not be how
/// far a write reaches. `None` if that is no unit a volume can have: a
/// block that is not a power of two, or one above [`MAX_WRITE_UNIT`].
pub fn write_unit_for(block: u64) -> Option<u32> {
    unit_for(crate::fs::page_size(), block)
}

/// [`write_unit_for`] on a system whose page is `page` bytes.
fn unit_for(page: u32, block: u64) -> Option<u32> {
    let block = u32::try_from(block).ok().filter(|b| b.is_power_of_two())?;
    let unit = block.max(page_unit(page));
    (unit <= MAX_WRITE_UNIT).then_some(unit)
}

impl Volume {
    /// Whether the values can describe a volume.
    pub(crate) fn valid(&self) -> bool {
        self.check().is_ok()
    }

    fn check(&self) -> Result<(), VolumeError> {
        let unit = self.write_unit;
        if !unit.is_power_of_two() || !(MIN_WRITE_UNIT..=MAX_WRITE_UNIT).contains(&unit) {
            return Err(VolumeError::Damaged(
                "the write unit is not one a volume has",
            ));
        }
        // This version has one block size, the contract's: a file that
        // says another is not one it wrote, and it does not guess
        // (a later version that has others says so in its magic).
        if u64::from(self.block_size) != skyzfs_blk::BLOCK_SIZE {
            return Err(VolumeError::Damaged(
                "the block size is not the one this version has",
            ));
        }
        if self.size == 0 || !self.size.is_multiple_of(u64::from(self.block_size)) {
            return Err(VolumeError::Damaged(
                "the size is not a whole number of blocks",
            ));
        }
        match self.bound {
            Some(_) if self.policy != Policy::Cache => Err(VolumeError::Damaged(
                "a bound on a volume that is not a cache volume",
            )),
            Some(bound) if bound.bytes == 0 => Err(VolumeError::Damaged("a bound of nothing")),
            _ => Ok(()),
        }
    }

    /// The file's bytes: version 1 for a `complete` volume, version 2
    /// for an unbounded `cache` one, version 3 for a bounded one.
    pub(crate) fn encode(&self) -> Vec<u8> {
        let (magic, len) = match (self.policy, self.bound) {
            (Policy::Complete, _) => (MAGIC, LEN),
            (Policy::Cache, None) => (MAGIC_2, LEN_2),
            (Policy::Cache, Some(_)) => (MAGIC_3, LEN_3),
        };
        let mut bytes = vec![0u8; len];
        bytes[..8].copy_from_slice(magic);
        bytes[8..24].copy_from_slice(&self.id);
        bytes[24..32].copy_from_slice(&self.size.to_le_bytes());
        bytes[32..36].copy_from_slice(&self.block_size.to_le_bytes());
        bytes[36..40].copy_from_slice(&self.write_unit.to_le_bytes());
        bytes[40..56].copy_from_slice(&self.identity);
        if self.policy == Policy::Cache {
            bytes[56..60].copy_from_slice(&1u32.to_le_bytes());
            if let Some(bound) = self.bound {
                bytes[60..68].copy_from_slice(&bound.bytes.to_le_bytes());
                bytes[68..76].copy_from_slice(&bound.dirty_data_max.to_le_bytes());
            }
        }
        let crc = crc32c::crc32c(&bytes[..len - 4]);
        bytes[len - 4..].copy_from_slice(&crc.to_le_bytes());
        bytes
    }

    fn decode(bytes: &[u8]) -> Result<Self, VolumeError> {
        let version_1 = bytes.len() == LEN && &bytes[..8] == MAGIC;
        let version_2 = bytes.len() == LEN_2 && &bytes[..8] == MAGIC_2;
        let version_3 = bytes.len() == LEN_3 && &bytes[..8] == MAGIC_3;
        if !version_1 && !version_2 && !version_3 {
            let magic = bytes.get(..8).unwrap_or(bytes);
            return Err(VolumeError::Unknown {
                magic: String::from_utf8_lossy(magic).into_owned(),
                len: bytes.len(),
            });
        }
        let u32_at = |at: usize| {
            u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        let sum_at = bytes.len() - 4;
        if u32_at(sum_at) != crc32c::crc32c(&bytes[..sum_at]) {
            return Err(VolumeError::Damaged("its checksum does not match"));
        }
        let u64_at = |at: usize| {
            let mut word = [0u8; 8];
            word.copy_from_slice(&bytes[at..at + 8]);
            u64::from_le_bytes(word)
        };
        let policy = match (version_1, u32_at(56)) {
            (true, _) | (false, 0) => Policy::Complete,
            (false, 1) => Policy::Cache,
            (false, _) => return Err(VolumeError::Damaged("the policy is not one a volume has")),
        };
        // Version 2 is a `cache` volume with no bound: not a bound of
        // nothing, which no file holds.
        let bound = version_3.then(|| Bound {
            bytes: u64_at(60),
            dirty_data_max: u64_at(68),
        });
        let mut id = [0u8; 16];
        id.copy_from_slice(&bytes[8..24]);
        let mut size = [0u8; 8];
        size.copy_from_slice(&bytes[24..32]);
        let mut identity = [0u8; 16];
        identity.copy_from_slice(&bytes[40..56]);
        let volume = Self {
            id,
            size: u64::from_le_bytes(size),
            block_size: u32_at(32),
            write_unit: u32_at(36),
            identity,
            policy,
            bound,
        };
        volume.check()?;
        Ok(volume)
    }

    /// Write the volume file of `self` into `dir`: under another name,
    /// synced, renamed, and the directory synced. An earlier attempt's
    /// file under the other name is replaced. Fails if the directory
    /// holds a volume file already.
    pub fn create<D: Dir>(&self, dir: &D) -> io::Result<()> {
        self.check()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.to_string()))?;
        if dir.list()?.iter().any(|name| name == VOLUME_NAME) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "the directory holds a volume file already",
            ));
        }
        match dir.remove(VOLUME_NEW_NAME) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let mut file = dir.create(VOLUME_NEW_NAME)?;
        file.write_at(0, &self.encode())?;
        file.sync()?;
        drop(file);
        dir.rename(VOLUME_NEW_NAME, VOLUME_NAME)?;
        dir.sync()
    }

    /// Read the volume file of `dir`. Writes nothing and takes no lock.
    pub fn read<D: Dir>(dir: &D) -> Result<Self, VolumeError> {
        let names = dir.list().map_err(|e| VolumeError::Io(e.kind()))?;
        if !names.iter().any(|name| name == VOLUME_NAME) {
            return Err(if names.iter().any(|name| name == LEGACY_NAME) {
                VolumeError::Legacy
            } else {
                VolumeError::Missing
            });
        }
        let file = dir
            .open(VOLUME_NAME)
            .map_err(|e| VolumeError::Io(e.kind()))?;
        let len = file.len().map_err(|e| VolumeError::Io(e.kind()))?;
        // Longer than any version is not one; read enough to say what
        // it starts with.
        let len = usize::try_from(len).unwrap_or(usize::MAX);
        let mut bytes = vec![0u8; len.min(4096)];
        file.read_at(0, &mut bytes)
            .map_err(|e| VolumeError::Io(e.kind()))?;
        if len > bytes.len() {
            return Err(VolumeError::Unknown {
                magic: String::from_utf8_lossy(&bytes[..8]).into_owned(),
                len,
            });
        }
        Self::decode(&bytes)
    }
}

/// The identity of the volume in `dir` ([`Volume::identity`]), read
/// without opening the volume: no lock is taken and nothing is written.
/// For whoever must tell which volume a directory holds while a daemon
/// may be serving it. `None` if the directory holds no volume this
/// daemon can read.
pub fn identity_of<D: Dir>(dir: &D) -> Option<[u8; 16]> {
    Volume::read(dir).ok().map(|volume| volume.identity)
}

#[cfg(test)]
mod tests;
