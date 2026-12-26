//! The intent map (design §5.2, "An intent map for the other case";
//! work package M2.3).
//!
//! The cut state lives in memory the kernel keeps while the machine
//! runs, and is trusted only in the boot that wrote it. After a restart
//! of the machine a new state begins, and without more it counts the
//! whole volume as changed: the next cut would be the whole volume. The
//! intent map narrows that. It holds one bit for each region of the
//! volume, in a file on the volume's own durable file system, and keeps
//! this invariant:
//!
//! > A region whose content may differ from the newest cut committed in
//! > object storage (the map's **base**) has its bit set on the disk.
//!
//! Two rules keep it:
//!
//! - **Set before written.** A write or a write-zeroes into a region
//!   whose bit the disk does not hold for certain waits until the bit
//!   is written and synced ([`IntentMap::covers`], [`IntentMap::set`],
//!   [`IntentMap::write_begin`], [`IntentMap::synced`]). A write into a
//!   region whose bit is held goes on at once.
//! - **Cleared only behind a committed cut.** Once cut *C* is committed
//!   in object storage, and not before, the bits are cleared of the
//!   regions in which nothing changed after *C*'s instant
//!   ([`IntentMap::clear`]); a block in the open map or in a held cut
//!   newer than *C* is such a change (`state.rs`). The header names *C*
//!   as the base ([`IntentMap::commit`]). Neither needs a sync: a clear
//!   that a power cut loses names a region too many, which costs an
//!   upload and no block, and a base that a power cut loses is an older
//!   committed cut, or none, which names more than *C* would (none: the
//!   whole volume). What the regions not named hold is the newest
//!   committed cut's content whichever base the header names, since
//!   commits only move forward. A store told to sync the header
//!   ([`super::HoldCuts::intent_header_sync`], M2.4d) begins a sync of
//!   the file on its helper once they are written. The release does not
//!   wait for it (a write into a clean region does, as for any sync of
//!   the map under way), and it narrows the window in which a power cut
//!   costs a whole upload to the sync's own time.
//!
//! # Where the code is
//!
//! The map in memory, and the rule by which a bit may be relied on, are
//! in [`skyzfs_proved::intent`], whose `spec.rs` states them function by
//! function, and Verus proves them (FIP-0001): a bit counted as
//! **durable** is in whatever a power cut leaves of the file, and a
//! range set, written and synced is covered. The page format, and when a
//! start trusts a map that it finds, are in its module
//! [`format`](skyzfs_proved::intent::format), with no proof.
//! [`IntentMap`] here gives the store that map with the defects that the
//! tests plant in front of it.
//!
//! What the proof assumes of the store is in
//! `crates/skyzfs-proved/TRUSTED.md`. A sync covers only the writes that
//! have ended when it begins ([`IntentMap::sync_begin`]): the store
//! writes the pages by direct I/O on its own thread, so a page's write
//! has ended when the sync begins. Two writes of one page are never in
//! flight together, so that the later one is the one the disk keeps. And
//! the token of each sync comes back with that sync's result
//! ([`IntentMap::synced`]): the store keeps it beside the sync under way,
//! and every end of a sync goes through one function
//! (`InPlace::intent_synced`).
//!
//! # A start that acknowledges a failure
//!
//! It takes the map up by the same rules as any other
//! ([`IntentMap::trust`]; the lead's question 1 on M2.3). A failure ends
//! the volume at a write or a sync that failed, but no write begins
//! before its bit is durable, and a failed write or sync of the map fails
//! the request it guards before that request begins. To the map, then, a
//! failed volume is a power cut: every region a write may have changed is named on
//! the disk, whichever writes reached it and whichever did not. The cut
//! state is not taken up after a failure, so this is where the map
//! keeps a failure from costing an upload of the whole volume. No case
//! was found that needs the map distrusted there; a write to the image
//! by anything but the daemon is outside these rules, after a failure
//! or not.
//!
//! # Discards
//!
//! A discard is not noted, as the cut state does not note one until M4:
//! the store's discard changes no content (rule R6 lets a discarded
//! block keep it). A block discarded since the base therefore reads, at
//! the start after a power cut, as the last write before the discard
//! left it: in a region the map names if that write came after the
//! base, and otherwise as the base holds it.
//!
//! A discard that a cut committed is a hole in the base while the image
//! keeps the bytes, and its region's bit is cleared with the cut's: the
//! invariant above is about what the pool can reach, and no pool that
//! goes on from the base reaches the block. **A rewound pool may.** So
//! every region is named, durably, before the uberblock that begins a
//! rewind is written, and stays named until the whole cut after the
//! rewind is committed (`InPlace::blocks_to_name`). Without that, a state
//! begun anew in between counted the regions written since and no
//! others, and its first cut left such a block a hole in object storage.

use skyzfs_blk::Buf;
use skyzfs_proved::intent as proved;

use super::Mutants;

pub(crate) use proved::format::Distrust;
pub use proved::Base;
#[cfg(test)]
pub(crate) use proved::PER_PAGE;
pub(crate) use proved::{Shape, SyncToken, PAGE};

/// The intent map's name in the volume's directory.
pub(crate) const INTENT_NAME: &str = "intent.map";

/// The intent map in memory: see the [module documentation](self).
#[derive(Debug)]
pub(crate) struct IntentMap {
    map: proved::IntentMap,
    mutants: Mutants,
}

impl IntentMap {
    /// [`proved::IntentMap::new`].
    pub(crate) fn new(shape: Shape, token: [u8; 16], mutants: Mutants) -> Self {
        debug_assert!(shape.region_blocks > 0, "a region has blocks");
        Self {
            map: proved::IntentMap::new(shape, token),
            mutants,
        }
    }

    /// [`proved::IntentMap::read`].
    pub(crate) fn read(bytes: &[u8], shape: Shape, mutants: Mutants) -> Result<Self, Distrust> {
        debug_assert!(shape.region_blocks > 0, "a region has blocks");
        let map = proved::IntentMap::read(bytes, shape)?;
        Ok(Self { map, mutants })
    }

    /// [`proved::IntentMap::trust`].
    pub(crate) fn trust(&self, found: Option<[u8; 16]>) -> Result<(), Distrust> {
        self.map.trust(found)
    }

    /// [`proved::IntentMap::kept_by`].
    pub(crate) fn kept_by(&mut self, token: [u8; 16]) {
        self.map.kept_by(token);
    }

    pub(crate) fn shape(&self) -> Shape {
        self.map.shape()
    }

    /// The newest cut committed, if the map names one.
    pub(crate) fn base(&self) -> Option<Base> {
        self.map.base()
    }

    /// The regions named now.
    pub(crate) fn named(&self) -> Vec<u64> {
        self.map.named()
    }

    /// How many regions the map names ([`proved::IntentMap::named_count`]).
    pub(crate) fn named_count(&self) -> u64 {
        self.map.named_count()
    }

    /// Whether a write into blocks `first..first + count` may begin
    /// ([`proved::IntentMap::covers`]).
    pub(crate) fn covers(&self, first: u64, count: u64) -> bool {
        self.mutants.has(Mutants::INTENT_WRITE_UNCOVERED) || self.map.covers(first, count)
    }

    /// How many regions a write into blocks `first..first + count` would
    /// name anew ([`proved::IntentMap::unnamed_of`]).
    pub(crate) fn unnamed_of(&self, first: u64, count: u64) -> u64 {
        self.map.unnamed_of(first, count)
    }

    /// Name every region that blocks `first..first + count` touch
    /// ([`proved::IntentMap::set`]).
    pub(crate) fn set(&mut self, first: u64, count: u64) {
        if !self.mutants.has(Mutants::INTENT_SET_LOST) {
            self.map.set(first, count);
        }
    }

    /// Whether a page is to be written.
    #[cfg(test)]
    pub(crate) fn has_dirty(&self) -> bool {
        self.map.has_dirty()
    }

    /// The pages to write now, as `(offset, image)`, the header first
    /// ([`proved::IntentMap::write_begin`]).
    pub(crate) fn write_begin(&mut self) -> Vec<(u64, Buf)> {
        let image = |write: proved::Write| {
            let mut image = Buf::zeroed(1);
            write.image_into(&mut image);
            (write.at, image)
        };
        self.map.write_begin().into_iter().map(image).collect()
    }

    /// A sync of the file begins, which covers every write issued so
    /// far; `None` while one is under way
    /// ([`proved::IntentMap::sync_begin`]).
    #[must_use = "without a token no sync has begun"]
    pub(crate) fn sync_begin(&mut self) -> Option<SyncToken> {
        self.map.sync_begin()
    }

    /// The sync of `token` has ended, well or not
    /// ([`proved::IntentMap::synced`]).
    pub(crate) fn synced(&mut self, token: SyncToken, ok: bool) {
        self.map.synced(token, ok);
    }

    /// Cut `base` is committed in object storage: the header is to name
    /// it. Called only after the commit, as [`IntentMap::clear`] is.
    pub(crate) fn commit(&mut self, base: Base) {
        self.map.commit(base);
    }

    /// Clear the bit of every region for which `changed` says that
    /// nothing in it changed after the instant of the cut just
    /// committed; how many ([`proved::IntentMap::clear`]). Called only
    /// once that cut is committed in object storage.
    pub(crate) fn clear(&mut self, changed: impl Fn(u64, u64) -> bool) -> u64 {
        let defect = self.mutants.has(Mutants::INTENT_CLEARED_CHANGED);
        self.map
            .clear(|first, count| changed(first, count) && !defect)
    }
}

/// The defect `rebase --plant keep-evict-early` plants (M3.10; test
/// hooks only): the intent map in `dir` is kept under start token
/// `token` (its header's token rewritten, resealed, synced), so that the
/// start after a keep takes it up, with the regions it names now, rather
/// than beginning a new state with every region named. Nothing where
/// there is no map, or its header is not whole.
#[cfg(any(test, feature = "test-hooks"))]
pub(crate) fn keep_under<D: crate::io::Dir>(dir: &D, token: [u8; 16]) -> std::io::Result<()> {
    use crate::io::File as _;
    let mut file = match dir.open(INTENT_NAME) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let mut header = vec![0u8; PAGE];
    file.read_at(0, &mut header)?;
    if !proved::format::is_header(&header) {
        return Ok(());
    }
    proved::format::put_token(&mut header, token);
    file.write_at(0, &header)?;
    file.sync()
}

#[cfg(test)]
mod model;
#[cfg(test)]
mod tests;
