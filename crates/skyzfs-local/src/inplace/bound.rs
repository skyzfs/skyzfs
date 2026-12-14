//! The least bound a `cache` volume takes at its creation (M3 notes,
//! "M3.8: design note", item 3, and the ruling of "M3.8a").
//!
//! A bound is the most bytes on flash the volume may hold (N3). The
//! least one this node allows is the sum of four terms:
//!
//! - the **labels** ([`LABELS`], 1 MiB: the first and last chunk of the
//!   image, 512 KiB each, which nothing evicts);
//! - the **copies' bound** (`state::default_bound` of the size);
//! - the **state**: the present map's file
//!   (`present::Shape::file_len`, with a slot for each chunk, as
//!   `present::Shape::for_volume` sizes it until the pooled maps), the
//!   intent map's (`intent::Shape::file_len`, in regions of 4 MiB, the
//!   only region a bounded volume takes, Q3) and the small files
//!   ([`SMALL_FILES`]);
//! - the **floor** *F* ([`floor`]): 3 × `zfs_dirty_data_max`, rounded
//!   up to whole regions of 4 MiB.
//!
//! The first three are N3's minimum; the floor is the ruling's, added
//! to it. Nothing here reads the parameter: the caller gives it, as read
//! at the creation, and the volume file records it
//! ([`crate::volume::Bound`]).

use skyzfs_blk::BLOCK_SIZE;

use super::{intent, present, state};

/// The ruling's multiple of `zfs_dirty_data_max` that the floor is.
pub const FLOOR_MULTIPLE: u64 = 3;

/// The floor is counted in whole regions of this size: 4 MiB, the
/// intent map's region, in which the M3.8a probes measured the groups.
pub const FLOOR_REGION: u64 = 4 << 20;

/// The labels: the first and the last chunk of the image, 512 KiB each.
pub const LABELS: u64 = 1 << 20;

/// What the least bound keeps for the volume's small files (`volume`,
/// `volume.start`, `lock`, `volume.failed`, `remote`, `clone` and what
/// their writes leave under another name for a while): sixteen files of
/// one 4 KiB block each. Each is well under a block.
pub const SMALL_FILES: u64 = 16 * 4096;

/// N3's count gives each chunk of the image that has a slot of the
/// present map at least this many bytes, whatever few blocks it holds
/// (M3 notes, "M3.8: design note", item 1, point 1), so that the slots
/// cannot run out before the bytes do: 256 KiB, a quarter of a chunk.
pub const CHUNK_COUNTED: u64 = 256 << 10;

/// The floor *F* for a node whose `zfs_dirty_data_max` is
/// `dirty_data_max` bytes: [`FLOOR_MULTIPLE`] times it, rounded up to
/// whole [`FLOOR_REGION`]s. It does not wrap: a parameter so large that
/// the floor would pass `u64::MAX` gives `u64::MAX`.
pub fn floor(dirty_data_max: u64) -> u64 {
    dirty_data_max
        .saturating_mul(FLOOR_MULTIPLE)
        .div_ceil(FLOOR_REGION)
        .saturating_mul(FLOOR_REGION)
}

/// N3's count of a `cache` volume of `size` bytes with every block
/// present: its image in whole chunks, the copies' bound
/// (`default_bound`, or `copies_len`, the copies file's
/// length, where more) and `state`, the state's bytes (the present map,
/// the intent map and [`SMALL_FILES`]). What hydration needs room for
/// (M3.7), and what `rebase --keep-local` (M3.10, step K1) reads offline
/// with the same terms: one function, so that the two cannot differ.
pub fn whole_volume_bytes(size: u64, copies_len: u64, state: u64) -> u64 {
    // The present map's chunk: 256 blocks of 4 KiB.
    let chunk = super::present::CHUNK_BLOCKS * skyzfs_blk::BLOCK_SIZE;
    let image = size.div_ceil(chunk).saturating_mul(chunk);
    let copies = super::state::default_bound(size).max(copies_len);
    image.saturating_add(copies).saturating_add(state)
}

/// The free bytes `rebase --keep-local` asks of the file system before
/// it fetches every absent block (M3.10, step K1): `whole` (as
/// [`whole_volume_bytes`] counts it) less what the image has `allocated`
/// already, plus the `reserve` (the floor) and hydration's headroom above
/// it (the reserve again, at least
/// [`HYDRATE_HEADROOM`](super::HYDRATE_HEADROOM)): the copies' bound is
/// what the first whole cut needs under writes.
pub fn keep_free_needed(whole: u64, allocated: u64, reserve: u64) -> u64 {
    whole
        .saturating_sub(allocated)
        .saturating_add(reserve)
        .saturating_add(reserve.max(super::HYDRATE_HEADROOM))
}

/// The terms of the least bound of a volume ([`least`]), in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Least {
    /// The floor *F* ([`floor`]).
    pub floor: u64,
    /// The copies' bound (`state::default_bound`).
    pub copies: u64,
    /// The state: the present map, the intent map and the small files.
    pub state: u64,
    /// The labels ([`LABELS`]).
    pub labels: u64,
}

impl Least {
    /// The least bound: the sum of the terms. It does not wrap.
    pub fn total(&self) -> u64 {
        self.floor
            .saturating_add(self.copies)
            .saturating_add(self.state)
            .saturating_add(self.labels)
    }
}

/// The least bound of a `cache` volume of `size` bytes on a node whose
/// `zfs_dirty_data_max` is `dirty_data_max` bytes.
pub fn least(size: u64, dirty_data_max: u64) -> Least {
    let blocks = size / BLOCK_SIZE;
    let present = present::Shape::for_volume([0; 16], blocks).file_len();
    let intent = intent::Shape {
        identity: [0; 16],
        region_blocks: state::DEFAULT_INTENT_REGION / BLOCK_SIZE,
        blocks,
    }
    .file_len();
    Least {
        floor: floor(dirty_data_max),
        copies: state::default_bound(size),
        state: present.saturating_add(intent).saturating_add(SMALL_FILES),
        labels: LABELS,
    }
}

#[cfg(test)]
mod tests;
