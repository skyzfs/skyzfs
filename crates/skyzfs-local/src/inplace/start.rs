//! The in-place store's own create, open and start (M1.3t): the volume
//! is its directory's [`volume`](crate::volume) file and its home
//! image, and nothing else.
//!
//! A start has two phases, as it had when the store was entered from
//! the log store, so that the daemon's lifecycle and its rigs see the
//! same steps:
//!
//! 1. **The open** ([`Opened::open`]), under the volume's lock, in the
//!    lifecycle: the volume file is read and checked, the failure
//!    marker is looked at, the home image is opened and checked
//!    against the volume file, a store that holds cuts maps the region
//!    of its cut state ([`HoldCuts`]), and a new start token is written
//!    ([`crate::volume::START_NAME`]), whether the store holds cuts or
//!    not, before an acknowledged marker is removed. A volume this
//!    daemon cannot serve is refused by reason ([`OpenError`]), and
//!    nothing is written but the token, the removal of an acknowledged
//!    marker and the region. None of these refusals fails the volume.
//! 2. **The start** ([`Opened::start`]), once the device is this
//!    instance's: the home image is synced, the kernel's cache of it
//!    dropped, and the I/O threads started ([`InPlace::assemble`]). A
//!    failed sync there fails the volume ([`StartError::Failed`]).

use std::io;
use std::path::PathBuf;

use skyzfs_blk::{Base, Geometry, BLOCK_SIZE, BLOCK_USIZE, SIZE_UNIT};

use super::present::{PresentMap, RebaseMark, RebaseMutants, Shape, Unreadable};
use super::{InPlace, IoMode, MarkerWriter, Mutants, Parts, StartError};
use crate::fetch::Fetch;
use crate::io::{Dir, File};
use crate::store::{stranger, FailureObserver, Waker, Zeroes, HOME_NAME, HOME_NEW_NAME};
use crate::volume::{Volume, VolumeError, LEGACY_NAME, MARKER_NAME, VOLUME_NAME};

/// What a new volume is ([`create`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VolumeConfig {
    /// The volume's id.
    pub volume: [u8; 16],
    /// The volume's size in MiB.
    pub size_mib: u64,
    /// What the volume holds before anything is written.
    pub base: Base,
    /// The write unit: see [`Volume::write_unit`] and
    /// [`crate::volume::write_unit_for`].
    pub write_unit: u32,
}

impl VolumeConfig {
    /// The volume file of a volume of this configuration with
    /// `identity`, if the values can describe one.
    fn volume(&self, identity: [u8; 16]) -> Option<Volume> {
        let size = self.size_mib.checked_mul(SIZE_UNIT).filter(|s| *s > 0)?;
        let volume = Volume {
            id: self.volume,
            size,
            block_size: u32::try_from(BLOCK_SIZE).ok()?,
            write_unit: self.write_unit,
            identity,
            policy: crate::volume::Policy::Complete,
            bound: None,
        };
        volume.valid().then_some(volume)
    }
}

/// How a volume is opened ([`Opened::open`]).
#[derive(Debug, Clone)]
pub struct OpenOptions {
    /// How many requests may be in flight.
    pub queue_depth: u32,
    /// Whether the volume is served read-only.
    pub read_only: bool,
    /// Open a volume that is marked as failed, and remove the marker.
    /// The caller knows that no client is attached that was told more
    /// than the disk holds.
    pub acknowledge_failure: bool,
    /// Called once, at the moment the store decides that the volume
    /// has failed, and before the failure marker is attempted: the
    /// marker needs the disk that has just failed and may take minutes
    /// or never be written, and a transport has to give up its
    /// attachment at once (design §4.2). It is called from the thread
    /// that executes the store's requests and is expected to return
    /// quickly. A failure at the start's own sync calls it too.
    pub on_failure: Option<FailureObserver>,
    /// How the store reads and writes the home image ([`IoMode`]).
    pub io: IoMode,
    /// Whether the store holds cuts, and where their state lives
    /// ([`HoldCuts`]). `None`: it holds none, as the daemon's does
    /// unless it is told to (`serve --hold-cuts`): before the uploader
    /// (M2.4) nothing lets a held cut go but the rigs' commands.
    pub hold_cuts: Option<HoldCuts>,
    /// A `cache` volume's read-ahead (M3.1b): a miss fetches the window
    /// of this many bytes, aligned to its size, that holds it, less the
    /// blocks present or being fetched. A whole number of blocks from
    /// one block (no read-ahead) to [`MAX_READ_AHEAD`], or the open is
    /// refused; `None`: [`DEFAULT_READ_AHEAD`]. The daemon serves with
    /// 64 KiB to 1 MiB (the lead's ruling on M3.1b), to be tuned against
    /// a distant origin; the store also takes a single block, which the
    /// tests use to see each read's own fetch.
    pub read_ahead: Option<u64>,
    /// A `cache` volume's cap on its read-ahead under way, in bytes
    /// (M3 notes, "M3.8: design note", item 5): the blocks fetches were
    /// begun for because a miss was widened to its window, outside the
    /// reads' own blocks, from the begin until the fetch's end is taken.
    /// Where a miss's window would take them past the cap, the miss
    /// fetches its own blocks only and the read-ahead is dropped, never
    /// waited for; a read's own blocks are never held back by it.
    /// `None`: [`DEFAULT_READ_AHEAD_CAP`]. Any figure is taken: one
    /// under a window means no read-ahead.
    pub read_ahead_cap: Option<u64>,
}

/// How a store holds cuts (design §5.2; `inplace/state.rs`).
#[derive(Debug, Clone)]
pub struct HoldCuts {
    /// Where the cut state lives.
    pub region: CutRegion,
    /// The id of this boot of the machine. The state is begun under it
    /// and taken up by a later start only in the same boot.
    pub boot: [u8; 16],
    /// The bound on the copies, in bytes; `None`: the provisional
    /// default, 1/256 of the volume and at least 256 MiB.
    pub bound: Option<u64>,
    /// The size of a region of the intent map, in bytes: a power of two
    /// from [`super::MIN_INTENT_REGION`] (64 blocks) to
    /// [`super::MAX_INTENT_REGION`] (1 GiB), or the open is refused;
    /// `None`: the default, 4 MiB ([`super::DEFAULT_INTENT_REGION`]). A start with
    /// another size than the map was kept with counts the whole volume
    /// once.
    pub intent_region: Option<u64>,
    /// Whether the intent map's header is synced at each release of a
    /// committed cut and where a committed cut is named
    /// ([`super::InPlace::release_cut`],
    /// [`super::InPlace::name_committed_cut`]; M2.4d, for the lead's Q7
    /// of M2.4b). Off, the header is written without a sync, as built in
    /// M2.3: a power cut that loses it costs one whole upload. On, a
    /// sync of the map's file begins on its helper once the header is
    /// written, not on the queue's thread.
    pub intent_header_sync: bool,
}

/// The read-ahead of a `cache` volume when none is asked for: 256 KiB.
pub const DEFAULT_READ_AHEAD: u64 = 256 * 1024;

/// The longest read-ahead a store takes: 1 MiB.
pub const MAX_READ_AHEAD: u64 = 1024 * 1024;

/// The cap on a `cache` volume's read-ahead under way when none is
/// asked for: 256 MiB (the lead's ruling on the review of #240).
pub const DEFAULT_READ_AHEAD_CAP: u64 = 256 << 20;

/// The read-ahead `asked` names, in blocks; `None` where the store does
/// not take it.
pub(crate) fn read_ahead_blocks(asked: Option<u64>) -> Option<u64> {
    let bytes = asked.unwrap_or(DEFAULT_READ_AHEAD);
    (BLOCK_SIZE..=MAX_READ_AHEAD)
        .contains(&bytes)
        .then_some(bytes)
        .filter(|bytes| bytes.is_multiple_of(BLOCK_SIZE))
        .map(|bytes| bytes / BLOCK_SIZE)
}

/// Where a store's cut state lives: a region that a death of the daemon
/// leaves as it was, for the next start to take up.
#[derive(Debug, Clone)]
pub enum CutRegion {
    /// A region in memory, which every start given it shares: what the
    /// kernel's pages of a mapped file are to a daemon that dies. The
    /// tests'. One too small for the volume is replaced by a new one.
    Memory(super::state::MemRegion),
    /// A region the kernel keeps while the machine is up, by its name
    /// (`skyzfs-mapped`): on Linux a file's path, which the daemon puts
    /// in the volume's run directory, on tmpfs. The open maps it,
    /// allocated in full and locked, and is refused where it cannot.
    Named(PathBuf),
}

impl Default for OpenOptions {
    fn default() -> Self {
        Self {
            queue_depth: 64,
            read_only: false,
            acknowledge_failure: false,
            on_failure: None,
            io: IoMode::default(),
            hold_cuts: None,
            read_ahead: None,
            read_ahead_cap: None,
        }
    }
}

/// Why a volume could not be created or opened. None of these fails
/// the volume: nothing was served, and nothing was written but what
/// each says.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    /// The parameters cannot describe a volume.
    #[error("the volume's parameters are not valid")]
    InvalidConfig,
    /// The system gave no random bytes for the volume's identity.
    #[error("the system gave no random bytes for the volume's identity")]
    NoRandomness,
    /// Another instance holds the volume's lock. Nothing was read or
    /// written.
    #[error("the volume is open in another instance")]
    Locked,
    /// `create`: the directory holds a file that no creation leaves
    /// ([`crate::store::CREATE_LEFTOVERS`]). Nothing was removed or
    /// written, not even the lock file.
    #[error("the directory holds a file that is not a volume's")]
    NotEmpty,
    /// `create`: the directory holds a volume.
    #[error("the directory holds a volume already")]
    Exists,
    /// The volume file is missing, of a version this daemon does not
    /// know, damaged, or the directory holds a volume of the log store.
    #[error("{0}")]
    Volume(#[from] VolumeError),
    /// The volume is marked as failed ([`MARKER_NAME`]), and the open
    /// was not told to acknowledge it.
    #[error("the volume is marked as failed")]
    MarkedFailed,
    /// The home image does not fit the volume file.
    #[error("the volume is damaged: {0}")]
    Damaged(&'static str),
    /// A call on the volume's files failed.
    #[error("{during} failed ({kind:?})")]
    Io {
        /// What the store was doing.
        during: &'static str,
        /// The error's kind.
        kind: io::ErrorKind,
    },
    /// A file system under the volume has blocks larger than its write
    /// unit. Nothing was written. The write unit is what a create and
    /// every open hold the system to (the volume file's
    /// [`Volume::write_unit`]): a volume made where pages are 4 KiB and
    /// opened where they are 16 or 64 KiB, or moved to a file system
    /// with larger blocks, is refused.
    #[error(
        "{what} is on a file system with blocks of {block} bytes, larger than the volume's \
         write unit of {unit} bytes"
    )]
    Blocks {
        /// What is there.
        what: Under,
        /// The file system's block size.
        block: u64,
        /// The volume's write unit.
        unit: u64,
    },
    /// The region of the cut state could not be mapped, allocated in
    /// full or locked ([`HoldCuts`]): the error names the limit that
    /// refused it where one did. Nothing was written but the region.
    #[error("the region of the held cuts: {0}")]
    CutRegion(String),
    /// A `cache` volume's present map cannot be read, or an
    /// acknowledging open cannot make its distrust of the tentative
    /// marks durable (F1 of #198's review): the start is refused (the
    /// lead's ruling on M3.1a). Nothing but the map's header was
    /// written, and the failure marker is still there.
    #[error("{0}")]
    Present(String),
    /// A rebase of the volume has begun and not ended (M3.8 Q8): its
    /// record ([`super::rebase::REBASE_NAME`]) is in the directory, or
    /// the present map's header is marked begun. Nothing was written:
    /// `skyzfsd rebase` run again finishes it.
    #[error("a rebase of the volume has begun and not ended ({0}): run skyzfsd rebase again")]
    RebaseBegun(String),
    /// The system's page is larger than the volume's write unit.
    /// Nothing was written.
    #[error(
        "this system's pages are {page} bytes, larger than the volume's write unit of {unit} \
         bytes"
    )]
    Pages {
        /// The system's page size.
        page: u64,
        /// The volume's write unit.
        unit: u64,
    },
    /// The same, where the block size could not be read.
    #[error(
        "the block size of the file system under {what} could not be read ({kind:?}): \
         whether a write there stays within the volume's write unit cannot be checked"
    )]
    BlocksUnknown {
        /// What is there.
        what: Under,
        /// The error's kind.
        kind: io::ErrorKind,
    },
}

/// What of a volume a file system's block size was read for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Under {
    /// The volume's directory: where every file of the volume is made.
    Directory,
    /// The home image: checked for itself at every open, since it can
    /// lie on another file system than its directory (a mount point, a
    /// link elsewhere). A create makes it in the directory, so the
    /// directory's check covers it there.
    Home,
}

impl std::fmt::Display for Under {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Directory => "the volume's directory",
            Self::Home => "the volume's home image (home.img)",
        })
    }
}

fn io_error(during: &'static str) -> impl Fn(io::Error) -> OpenError {
    move |e| OpenError::Io {
        during,
        kind: e.kind(),
    }
}

/// Refuse a system whose page is larger than `unit`.
fn pages_within_unit(page: u64, unit: u64) -> Result<(), OpenError> {
    if page <= unit {
        Ok(())
    } else {
        Err(OpenError::Pages { page, unit })
    }
}

/// Refuse a block size that is not at most `unit`.
fn within_unit(what: Under, block: io::Result<u64>, unit: u64) -> Result<(), OpenError> {
    match block {
        Ok(block) if block <= unit => Ok(()),
        Ok(block) => Err(OpenError::Blocks { what, block, unit }),
        Err(e) => Err(OpenError::BlocksUnknown {
            what,
            kind: e.kind(),
        }),
    }
}

/// `volume`'s home image in `dir`, opened and checked as every open
/// checks it: there, its block within the write unit where `blocks`,
/// and of the volume's size. A rebase checks it the same way before it
/// changes anything ([`super::rebase::stored`]). Nothing is written.
pub(super) fn open_home<D: Dir>(
    dir: &D,
    volume: &Volume,
    blocks: bool,
) -> Result<D::File, OpenError> {
    let home = match dir.open(HOME_NAME) {
        Ok(home) => home,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(OpenError::Damaged("there is no home image"))
        }
        Err(e) => return Err(io_error("opening the home image")(e)),
    };
    // The image is checked for itself: it can lie on another file
    // system than its directory (a mount point, a link elsewhere).
    if blocks {
        within_unit(Under::Home, home.block_size(), u64::from(volume.write_unit))?;
    }
    let size = home.len().map_err(io_error("reading the home image"))?;
    if size != volume.size {
        return Err(OpenError::Damaged(
            "the home image is not of the volume's size",
        ));
    }
    Ok(home)
}

/// Take the lock of the volume in `dir` and nothing else: nothing is
/// read or written. While another instance has the lock this fails
/// with [`OpenError::Locked`]. Dropping the lock releases it.
pub fn lock<D: Dir>(dir: &D) -> Result<D::Lock, OpenError> {
    match dir.try_lock() {
        Ok(lock) => Ok(lock),
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => Err(OpenError::Locked),
        Err(e) => Err(io_error("locking the directory")(e)),
    }
}

/// Make a new volume in `dir`, under its lock, and release the lock.
/// Returns what its volume file says.
///
/// The home image is made under another name, filled with the base,
/// synced and renamed, and the directory synced; the volume file is
/// made last ([`Volume::create`]), so a creation that was cut off
/// leaves no volume, only leftovers that the next one removes. A
/// directory that holds a name no creation leaves is refused with
/// nothing written ([`OpenError::NotEmpty`]), as is one that holds a
/// volume, of this store or of the log store.
pub fn create<D: Dir>(dir: &D, config: &VolumeConfig) -> Result<Volume, OpenError> {
    create_with(dir, config, Mutants::default())
}

/// [`create`], with the whole home image written with zeros
/// (`skyzfsd create --zero-fill`, not the default). A new image is a
/// hole, and every first direct write to a part of it allocates there,
/// which the next sync must make durable as metadata; written with
/// zeros at its creation, it has no hole. Its content does not change.
///
/// The zeros are written into the image under its creation's name,
/// with the lock held and before the volume file is made: no instance
/// can serve the volume while they are written, and a creation cut off
/// or failed among them leaves no volume. With a base every block is
/// written anyway, and this is [`create`].
pub fn create_zero_filled<D: Dir>(dir: &D, config: &VolumeConfig) -> Result<Volume, OpenError> {
    make(dir, config, true, None, &|_| false, Mutants::default())
}

/// [`create`], of a `cache` volume (design §5.1; M3 notes N1): one that
/// holds only the blocks read or written here, and reads the others
/// from the base, the committed cut `base_commit` names, through a
/// fetch ([`Opened::serve_cache`]). The home image is a hole, and the
/// present map ([`PRESENT_NAME`](super::PRESENT_NAME)) names no block
/// present; it is made and synced, with the base's commit in its
/// header, after the image and before the volume file, so a creation
/// cut off leaves no volume. The base must be
/// [`Base::Empty`]: a `cache` volume's base is the committed cut's, and
/// is never written at the creation; `create --zero-fill` is refused
/// for the same reason (the lead's ruling on M3.1a).
pub fn create_cache<D: Dir>(
    dir: &D,
    config: &VolumeConfig,
    base_commit: [u8; 32],
) -> Result<Volume, OpenError> {
    make(
        dir,
        config,
        false,
        Some(Cache {
            base_commit,
            given: &[],
            beside: &|_| false,
            bound: None,
        }),
        &|_| false,
        Mutants::default(),
    )
}

/// Blocks given to a new `cache` volume: `(offset, bytes)`.
type Given<'a> = &'a [(u64, &'a [u8])];

/// [`create_cache`], with the blocks of `given` present from the start:
/// each `(offset, data)` is written into the home image at `offset`
/// before the image is synced, and its blocks are marked present, firm,
/// in the map, which is made after that sync. `skyzfsd clone` gives the
/// pool's four labels so (M3 notes N2 row 2): the first start reads the
/// rings from them, where an absent ring would be unknown and no cut
/// could open as itself until the pool had read them. Nothing ever
/// evicts a block yet (N3 is later), so present is what "pinned" means
/// for now. A range that is not whole blocks within the volume, or that
/// is empty, is refused with nothing made ([`OpenError::InvalidConfig`]).
///
/// `beside` tells the names of files that the caller writes into the
/// directory before the volume and keeps beside it (`skyzfsd clone`'s
/// record, which it writes first so that a clone cut off part way is
/// known again, and the names it writes that record under first): a
/// directory that holds them and no volume is not refused as holding a
/// stranger's file, and the creation neither removes nor touches them.
/// Any other name is refused as by [`create`]. It is a test and not a
/// list because the directory is listed more than once, before the lock
/// and under it, and a name the caller's kind writes may appear between
/// those listings (another clone's record being staged; #221's review at
/// 48d06c9, D1): such a name is the caller's at every listing.
pub fn create_cache_given<D: Dir>(
    dir: &D,
    config: &VolumeConfig,
    base_commit: [u8; 32],
    given: &[(u64, &[u8])],
    beside: &dyn Fn(&str) -> bool,
) -> Result<Volume, OpenError> {
    create_cache_bounded(dir, config, base_commit, given, beside, None)
}

/// [`create_cache_given`], with the volume's `bound` (M3.8, step 1):
/// `Some`, the volume file is version 3 and records it, and the
/// parameter it was checked against ([`crate::volume::Bound`]); `None`,
/// unbounded, as [`create_cache_given`]. The bound is only recorded:
/// nothing here checks it against the least bound
/// ([`super::bound::least`]), which the caller does before anything is
/// made, and the store serves a bounded volume as an unbounded one
/// until eviction (M3.8, step 4).
pub fn create_cache_bounded<D: Dir>(
    dir: &D,
    config: &VolumeConfig,
    base_commit: [u8; 32],
    given: &[(u64, &[u8])],
    beside: &dyn Fn(&str) -> bool,
    bound: Option<crate::volume::Bound>,
) -> Result<Volume, OpenError> {
    make(
        dir,
        config,
        false,
        Some(Cache {
            base_commit,
            given,
            beside,
            bound,
        }),
        &|_| false,
        Mutants::default(),
    )
}

/// What [`create_cache_bounded`] passes to [`make`]: the base commit,
/// the blocks given, the test of the caller's names, and the bound.
#[derive(Clone, Copy)]
struct Cache<'a> {
    base_commit: [u8; 32],
    given: Given<'a>,
    beside: &'a dyn Fn(&str) -> bool,
    bound: Option<crate::volume::Bound>,
}

/// [`create`], and with `zero_fill` [`create_zero_filled`], with the
/// files `beside` kept as [`create_cache_given`] keeps them: a directory
/// that holds them and no volume is not refused as holding a stranger's
/// file, and the creation neither removes nor touches them. `skyzfsd
/// create` of an encrypted volume gives its superblock's copy, its refs
/// mark and the recovery key file where it is put in the directory
/// (M4.5f step f5), which it writes before the volume.
pub fn create_beside<D: Dir>(
    dir: &D,
    config: &VolumeConfig,
    zero_fill: bool,
    beside: &dyn Fn(&str) -> bool,
) -> Result<Volume, OpenError> {
    make(dir, config, zero_fill, None, beside, Mutants::default())
}

/// [`create`], with defects planted for the tests.
pub(crate) fn create_with<D: Dir>(
    dir: &D,
    config: &VolumeConfig,
    mutants: Mutants,
) -> Result<Volume, OpenError> {
    make(dir, config, false, None, &|_| false, mutants)
}

/// [`create`], and with `zero_fill` [`create_zero_filled`], and with
/// `cache` the base commit and the blocks given of
/// [`create_cache_given`]; with no `cache`, the files `plain_beside`
/// kept as [`create_beside`] keeps them (a `cache` volume's are its
/// own).
fn make<D: Dir>(
    dir: &D,
    config: &VolumeConfig,
    zero_fill: bool,
    cache: Option<Cache<'_>>,
    plain_beside: &dyn Fn(&str) -> bool,
    mutants: Mutants,
) -> Result<Volume, OpenError> {
    if cache.is_some() && (zero_fill || config.base != Base::Empty) {
        return Err(OpenError::InvalidConfig);
    }
    let given = cache.map_or(&[][..], |cache| cache.given);
    let beside: &dyn Fn(&str) -> bool = cache.map_or(plain_beside, |cache| cache.beside);
    // The names a creation does not refuse: its own leftovers, and what
    // the caller keeps beside the volume.
    let stranger = |names: &[String]| {
        let names: Vec<String> = names.iter().filter(|name| !beside(name)).cloned().collect();
        stranger(&names).is_some()
    };
    let size = config.size_mib.saturating_mul(SIZE_UNIT);
    let whole = |at: u64, len: u64| {
        len > 0
            && at.is_multiple_of(BLOCK_SIZE)
            && len.is_multiple_of(BLOCK_SIZE)
            && at.checked_add(len).is_some_and(|end| end <= size)
    };
    if given
        .iter()
        .any(|(at, data)| !whole(*at, data.len() as u64))
    {
        return Err(OpenError::InvalidConfig);
    }
    let mut identity = [0u8; 16];
    getrandom::fill(&mut identity).map_err(|_| OpenError::NoRandomness)?;
    let mut volume = config.volume(identity).ok_or(OpenError::InvalidConfig)?;
    if let Some(cache) = cache {
        volume.policy = crate::volume::Policy::Cache;
        volume.bound = cache.bound;
        if !volume.valid() {
            return Err(OpenError::InvalidConfig);
        }
    }
    let unit = u64::from(volume.write_unit);
    // Before anything is made: every file of the volume is created in
    // this directory, under a name that did not exist, so it is on this
    // file system.
    if !mutants.has(Mutants::ANY_PAGES) {
        pages_within_unit(dir.page_size(), unit)?;
    }
    if !mutants.has(Mutants::ANY_BLOCKS) {
        within_unit(Under::Directory, dir.block_size(), unit)?;
    }
    // Before the lock, which makes a file: a directory with a file of
    // somebody else is refused and left exactly as it was. A directory
    // that holds a volume has its lock file already, and whether that
    // volume is in use is what the lock says first. Then everything
    // again under the lock, for what another instance did in between.
    // A volume of the log store (before M1.3t) is refused here too,
    // before the lock, so that its directory is left exactly as it was:
    // no daemon serves it any more, so there is no use to ask its lock.
    let found = dir.list().map_err(io_error("listing the directory"))?;
    let holds = |names: &[String], name: &str| names.iter().any(|found| found == name);
    if holds(&found, LEGACY_NAME) && !holds(&found, VOLUME_NAME) {
        return Err(VolumeError::Legacy.into());
    }
    if !holds(&found, VOLUME_NAME) && stranger(&found) {
        return Err(OpenError::NotEmpty);
    }
    let _lock = lock(dir)?;
    let names = dir.list().map_err(io_error("listing the directory"))?;
    if holds(&names, VOLUME_NAME) {
        return Err(OpenError::Exists);
    }
    if holds(&names, LEGACY_NAME) {
        return Err(VolumeError::Legacy.into());
    }
    if stranger(&names) {
        return Err(OpenError::NotEmpty);
    }
    // What is here under one of a creation's own names is left from a
    // creation that was interrupted; nothing is removed under any
    // other name. (The volume file's own leftover is the volume file's
    // to replace.)
    for name in [HOME_NEW_NAME, HOME_NAME, super::PRESENT_NAME] {
        if holds(&names, name) {
            dir.remove(name).map_err(io_error("removing leftovers"))?;
        }
    }
    let creating = io_error("creating the home image");
    let mut home = dir.create(HOME_NEW_NAME).map_err(&creating)?;
    home.extend(volume.size).map_err(&creating)?;
    if config.base != Base::Empty {
        // The base, block by block, a megabyte at a time.
        let per_chunk = SIZE_UNIT / BLOCK_SIZE;
        let mut chunk = vec![0u8; SIZE_UNIT as usize];
        for mib in 0..config.size_mib {
            for (i, block) in chunk.chunks_mut(BLOCK_USIZE).enumerate() {
                config.base.fill_block(mib * per_chunk + i as u64, block);
            }
            home.write_at(mib * SIZE_UNIT, &chunk).map_err(&creating)?;
        }
    } else if zero_fill {
        crate::store::write_zeros(&mut home, 0, volume.size)
            .map_err(io_error("writing the home image with zeros"))?;
    }
    for (at, data) in given {
        home.write_at(*at, data)
            .map_err(io_error("writing the blocks given"))?;
    }
    home.sync().map_err(&creating)?;
    drop(home);
    dir.rename(HOME_NEW_NAME, HOME_NAME).map_err(&creating)?;
    dir.sync().map_err(&creating)?;
    if let Some(cache) = cache {
        create_present(dir, &volume, cache.base_commit, cache.given, mutants)
            .map_err(io_error("creating the present map"))?;
    }
    volume
        .create(dir)
        .map_err(io_error("creating the volume file"))?;
    Ok(volume)
}

/// A new `cache` volume's present map: the blocks of `given` present and
/// firm (the image that holds them was synced before), no other, made
/// in no boot, with the base's commit; synced, and the directory synced.
fn create_present<D: Dir>(
    dir: &D,
    volume: &Volume,
    commit: [u8; 32],
    given: &[(u64, &[u8])],
    mutants: Mutants,
) -> io::Result<()> {
    let shape = Shape::for_volume(volume.identity, volume.size / BLOCK_SIZE);
    let mut map = PresentMap::new(shape, [0; 16], mutants);
    map.set_base(commit);
    for (at, data) in given {
        map.mark(at / BLOCK_SIZE, data.len() as u64 / BLOCK_SIZE)
            .map_err(|full| {
                io::Error::other(format!(
                    "no slot in the present map for chunk {}",
                    full.chunk
                ))
            })?;
    }
    let firming = map.firm_begin();
    map.firm(firming);
    let mut file = dir.create(super::PRESENT_NAME)?;
    file.extend(shape.file_len())?;
    for (at, page) in map.write_begin() {
        file.write_at(at, &page)?;
    }
    file.sync()?;
    dir.sync()
}

/// Write and sync the header an acknowledging open has set to name no
/// boot ([`PresentMap::distrust`]), as the open writes everything: not
/// by direct I/O, and synced before the open goes on.
fn write_distrust<F: File>(map: &mut PresentMap, file: &mut F, mutants: Mutants) -> io::Result<()> {
    for (at, page) in map.write_begin() {
        file.write_at(at, &page)?;
    }
    if mutants.has(Mutants::CACHE_DISTRUST_UNSYNCED) {
        return Ok(());
    }
    map.sync_begin();
    let synced = file.sync();
    map.synced(synced.is_ok());
    synced
}

/// The map of a `cache` volume, read at the open: one that cannot be
/// read refuses the start (the lead's ruling on M3.1a). The file is
/// synced before it is read: a page the instance before wrote by direct
/// I/O may still be in the device's cache only, and the reader takes the
/// newest copy of each page for a synced one, which a later write must
/// never go over. A failed sync refuses the start with nothing written
/// (F3 of #198's review).
pub(super) fn read_present<D: Dir>(
    dir: &D,
    volume: &Volume,
    mutants: Mutants,
) -> Result<(PresentMap, D::File), Unreadable> {
    let shape = Shape::for_volume(volume.identity, volume.size / BLOCK_SIZE);
    let mut file = match dir.open(super::PRESENT_NAME) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(Unreadable::Missing),
        Err(e) => return Err(Unreadable::Io(e.to_string())),
    };
    let len = file.len().map_err(|e| Unreadable::Io(e.to_string()))?;
    if len < shape.file_len() {
        return Err(Unreadable::Missing);
    }
    // A longer file is one this version did not write (nit 4 of #198's
    // review).
    if len > shape.file_len() {
        return Err(Unreadable::Shape);
    }
    if !mutants.has(Mutants::PRESENT_READ_UNSYNCED) {
        file.sync()
            .map_err(|e| Unreadable::Io(format!("syncing it: {e}")))?;
    }
    let mut bytes = vec![0u8; usize::try_from(shape.file_len()).map_err(|_| Unreadable::Shape)?];
    file.read_at(0, &mut bytes)
        .map_err(|e| Unreadable::Io(e.to_string()))?;
    let map = PresentMap::read(&bytes, shape, mutants)?;
    Ok((map, file))
}

/// The failure marker's writer: [`MARKER_NAME`] made (or found),
/// synced, and the directory synced (unless `unsynced`, a planted
/// defect). Returns whether that worked.
fn write_marker<D: Dir>(dir: &D, unsynced: bool) -> bool {
    let file = match dir.create(MARKER_NAME) {
        Ok(file) => Some(file),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => dir.open(MARKER_NAME).ok(),
        Err(_) => None,
    };
    let Some(mut file) = file else {
        return false;
    };
    file.sync().is_ok() && (unsynced || dir.sync().is_ok())
}

/// What the open finds: the home image, the volume, the device, whether
/// a failure was acknowledged, and the held cuts' region.
type OpenedParts<D> = (
    <D as Dir>::File,
    Volume,
    Geometry,
    bool,
    Option<super::state::Taken>,
    Option<(PresentMap, <D as Dir>::File)>,
    bool,
);

/// A volume opened under its lock, and not yet started: the first
/// phase of a start (see [`Opened::open`] and [`Opened::start`]).
pub struct Opened<D: Dir> {
    dir: D,
    home: D::File,
    lock: D::Lock,
    volume: Volume,
    geometry: Geometry,
    options: OpenOptions,
    acknowledged: bool,
    /// The cut state's region, as the open had it.
    cuts: Option<super::state::Taken>,
    /// Whether the device is one this instance took over.
    taken_over: bool,
    /// A `cache` volume's present map, as the open read it, and its file.
    present: Option<(PresentMap, D::File)>,
    /// A `cache` volume's fetch and this boot's id
    /// ([`Opened::serve_cache`]).
    fetch: Option<(Box<dyn Fetch>, [u8; 16])>,
    /// Whether the open removed a promoted volume's stale present map.
    stale_map_removed: bool,
    /// The defects planted for the start ([`Opened::plant_more`]).
    more: super::MoreMutants,
}

impl<D: Dir> std::fmt::Debug for Opened<D> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Opened")
            .field("volume", &self.volume)
            .field("geometry", &self.geometry)
            .field("acknowledged", &self.acknowledged)
            .finish_non_exhaustive()
    }
}

impl<D: Dir> Opened<D> {
    /// Open the volume in `dir` under `lock`, which is held already
    /// ([`lock`], on the same directory), and which the volume takes
    /// over. If the open fails the lock comes back with the error,
    /// still held.
    ///
    /// In order: the volume file is read ([`Volume::read`]); the
    /// system's page, the directory's file system and the home image's
    /// are held to the volume's write unit; the failure marker refuses
    /// the volume unless `options` acknowledge it, and is then removed
    /// and the directory synced; the home image must be of the volume's
    /// size; a new start token is written ([`crate::volume::START_NAME`]),
    /// before the marker goes; on a `complete` volume, a present map left
    /// by a promotion cut short (M3.7) is removed and the directory
    /// synced ([`Opened::stale_map_removed`]). Nothing else is written,
    /// and no refusal fails the volume.
    pub fn open(dir: D, lock: D::Lock, options: OpenOptions) -> Result<Self, (OpenError, D::Lock)> {
        Self::open_with(dir, lock, options, Mutants::default())
    }

    /// [`Opened::open`], with defects planted for the tests.
    pub(crate) fn open_with(
        dir: D,
        lock: D::Lock,
        options: OpenOptions,
        mutants: Mutants,
    ) -> Result<Self, (OpenError, D::Lock)> {
        Self::open_rebase_with(dir, lock, options, mutants, RebaseMutants::default())
    }

    /// [`Opened::open_with`], with the rebase's defects planted too.
    pub(crate) fn open_rebase_with(
        dir: D,
        lock: D::Lock,
        options: OpenOptions,
        mutants: Mutants,
        rebase: RebaseMutants,
    ) -> Result<Self, (OpenError, D::Lock)> {
        match Self::open_unlocked(&dir, &options, mutants, rebase) {
            Ok((home, volume, geometry, acknowledged, cuts, present, stale)) => Ok(Self {
                dir,
                home,
                lock,
                volume,
                geometry,
                options,
                acknowledged,
                cuts,
                taken_over: false,
                present,
                fetch: None,
                stale_map_removed: stale,
                more: super::MoreMutants::default(),
            }),
            Err(e) => Err((e, lock)),
        }
    }

    fn open_unlocked(
        dir: &D,
        options: &OpenOptions,
        mutants: Mutants,
        rebase: RebaseMutants,
    ) -> Result<OpenedParts<D>, OpenError> {
        let volume = Volume::read(dir)?;
        if read_ahead_blocks(options.read_ahead).is_none() {
            return Err(OpenError::InvalidConfig);
        }
        let unit = u64::from(volume.write_unit);
        if !mutants.has(Mutants::ANY_PAGES) {
            pages_within_unit(dir.page_size(), unit)?;
        }
        let blocks = !mutants.has(Mutants::ANY_BLOCKS);
        if blocks {
            within_unit(Under::Directory, dir.block_size(), unit)?;
        }
        let home = open_home(
            dir,
            &volume,
            blocks && !mutants.has(Mutants::HOME_ANY_BLOCKS),
        )?;
        let geometry = Geometry::new(
            volume.size / SIZE_UNIT,
            options.queue_depth,
            options.read_only,
        )
        .ok()
        .filter(|_| volume.size.is_multiple_of(SIZE_UNIT))
        .ok_or(OpenError::InvalidConfig)?;
        let names = dir.list().map_err(io_error("listing the directory"))?;
        let marked = names.iter().any(|name| name == MARKER_NAME);
        if marked && !options.acknowledge_failure {
            return Err(OpenError::MarkedFailed);
        }
        // A rebase begun and not ended (M3.8 Q8): its record, before
        // anything is written, and the header's mark below.
        if names.iter().any(|name| name == super::rebase::REBASE_NAME)
            && !rebase.has(RebaseMutants::OPEN_IGNORES_RECORD)
        {
            return Err(OpenError::RebaseBegun(format!(
                "its record, {}, is in the directory",
                super::rebase::REBASE_NAME
            )));
        }
        // A new start token, written by every open before it changes
        // anything else, held cuts or not: a cut state is taken up only
        // under the token its instance served under, so that no open
        // between is missed (`crate::volume::START_NAME`).
        let found = crate::volume::start_token(dir);
        let mut start = [0u8; 16];
        getrandom::fill(&mut start).map_err(|_| OpenError::NoRandomness)?;
        // The region before the token and the marker: a start refused
        // here leaves the volume as it found it.
        let cuts = options
            .hold_cuts
            .as_ref()
            .map(|hold| super::state::Taken::open(hold, volume.size, volume.identity, found, start))
            .transpose()
            .map_err(OpenError::CutRegion)?;
        // A `cache` volume's map, before the token and the marker too.
        // An open that acknowledges a failure makes its distrust of the
        // tentative marks durable here, before the marker goes: a start
        // that dies or is refused after this open, with no marker left
        // and the lifecycle's failure note removed, must not leave the
        // next start trusting them (F1 of #198's review, form (a)). The
        // option, not the marker found, decides: the lifecycle
        // acknowledges a failure its note names even where the store's
        // marker was never written, and that failure was as real.
        let present = match volume.policy {
            crate::volume::Policy::Complete => None,
            crate::volume::Policy::Cache => {
                let (mut map, mut file) = read_present(dir, &volume, mutants)
                    .map_err(|e| OpenError::Present(e.to_string()))?;
                if matches!(map.rebase_mark(), Some(RebaseMark::Begun(_)))
                    && !rebase.has(RebaseMutants::OPEN_IGNORES_BEGUN)
                {
                    return Err(OpenError::RebaseBegun(
                        "the present map's header is marked begun".into(),
                    ));
                }
                let mark_found = marked || !mutants.has(Mutants::CACHE_DISTRUST_IF_MARKED);
                if options.acknowledge_failure
                    && mark_found
                    && !mutants.has(Mutants::CACHE_ACKNOWLEDGED_TRUSTED)
                {
                    map.distrust();
                    write_distrust(&mut map, &mut file, mutants).map_err(|e| {
                        OpenError::Present(format!("writing the present map's distrust: {e}"))
                    })?;
                }
                Some((map, file))
            }
        };
        let advance = options.hold_cuts.is_some() || !mutants.has(Mutants::START_KEPT_WITHOUT_CUTS);
        let after = mutants.has(Mutants::START_AFTER_ACKNOWLEDGING);
        if advance && !after {
            crate::volume::write_start_token(dir, start)
                .map_err(io_error("writing the start token"))?;
        }
        if marked {
            // Acknowledged: the marker goes, durably, before anything
            // is served. Where that fails the volume stays marked, and
            // the start is refused: nothing was served.
            dir.remove(MARKER_NAME)
                .and_then(|()| dir.sync())
                .map_err(io_error("removing the failure marker"))?;
        }
        if advance && after {
            crate::volume::write_start_token(dir, start)
                .map_err(io_error("writing the start token"))?;
        }
        // A `complete` volume with a present map: a promotion (M3.7) cut
        // short after its volume file said `complete` and before the
        // map's removal was durable, or a demotion (`demote.rs`) cut
        // short before its volume file said `cache` durably, whose map
        // may be half made. Every block is in the image, which the
        // promotion synced first and the demotion never changed; the map
        // says nothing of a `complete` volume, and goes, durably, before
        // anything is served.
        let stale = volume.policy == crate::volume::Policy::Complete
            && names.iter().any(|name| name == super::PRESENT_NAME)
            && !mutants.has(Mutants::STALE_MAP_KEPT);
        if stale {
            dir.remove(super::PRESENT_NAME)
                .and_then(|()| dir.sync())
                .map_err(io_error("removing a promoted volume's stale present map"))?;
        }
        Ok((home, volume, geometry, marked, cuts, present, stale))
    }

    /// The volume as its file says.
    pub fn volume(&self) -> Volume {
        self.volume
    }

    /// The volume's identity ([`Volume::identity`]).
    pub fn identity(&self) -> [u8; 16] {
        self.volume.identity
    }

    /// The device the volume is served as.
    pub fn geometry(&self) -> Geometry {
        self.geometry
    }

    /// Whether this open removed the present map of a `complete`
    /// volume: a promotion (M3.7) cut short after the volume file said
    /// `complete`, before the map's removal was durable, or a demotion
    /// cut short before the volume file said `cache`.
    pub fn stale_map_removed(&self) -> bool {
        self.stale_map_removed
    }

    /// Whether this open found the volume marked as failed and removed
    /// the marker, as it was told to.
    pub fn acknowledged(&self) -> bool {
        self.acknowledged
    }

    /// The device this volume is served as is one this instance took
    /// over, not one it created: the mark the cut state holds is kept
    /// (`InPlace::take_up_cut_state`). Without this call the start
    /// takes the device for a created one.
    pub fn device_taken_over(&mut self) {
        self.taken_over = true;
    }

    /// The base commit a `cache` volume's present map names, as the
    /// open read it; `None` for a `complete` volume.
    pub fn cache_base(&self) -> Option<[u8; 32]> {
        self.present.as_ref().and_then(|(map, _)| map.base())
    }

    /// A `cache` volume reads its absent blocks through `fetch`;
    /// `boot` is this boot of the machine's id, which decides whether
    /// the map's tentative marks are trusted (amendment B1). A `cache`
    /// volume started without this call is refused
    /// ([`StartError::Present`]); on a `complete` volume it does
    /// nothing.
    pub fn serve_cache(&mut self, fetch: Box<dyn Fetch>, boot: [u8; 16]) {
        self.fetch = Some((fetch, boot));
    }

    /// Plant `mutants` of [`super::MoreMutants`] for the start, for the
    /// tests. The store keeps them ([`InPlace::plant_more`] replaces
    /// them).
    #[cfg(test)]
    pub(crate) fn plant_more(&mut self, mutants: u32) {
        self.more = super::MoreMutants(mutants);
    }

    /// Plant `plant` for the start, before it (the test build's `serve
    /// --plant no-rewind-start-check`, M4.2): its rule is the start's.
    /// False, and nothing planted, for a plant that is not the start's
    /// ([`super::Plant::at_start`]).
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn plant_at_start(&mut self, plant: super::Plant) -> bool {
        if !plant.at_start() {
            return false;
        }
        self.more.0 |= plant.bits().3;
        true
    }

    /// The second phase: sync the home image, drop the kernel's cache of
    /// it, and start the I/O threads. `waker`
    /// is called when a sync that a flush began ends on the file's
    /// helper, and when an I/O thread has a result. Where the sync
    /// fails, the volume has failed: the observer has been called, and
    /// the marker is handed back unwritten with the lock
    /// ([`StartError::Failed`]).
    pub fn start(self, waker: Option<Waker>) -> Result<InPlace<D>, StartError>
    where
        D: Clone + Send + 'static,
        D::Lock: Send + 'static,
        D::File: Send + 'static,
    {
        self.start_with(waker, Mutants::default())
    }

    pub(crate) fn start_with(
        self,
        waker: Option<Waker>,
        mutants: Mutants,
    ) -> Result<InPlace<D>, StartError>
    where
        D: Clone + Send + 'static,
        D::Lock: Send + 'static,
        D::File: Send + 'static,
    {
        let cache = match (self.present, self.fetch) {
            (None, _) => None,
            (Some(_), None) => {
                return Err(StartError::Present(
                    "a cache volume is started with no fetch".to_owned(),
                ))
            }
            (Some((mut map, file)), Some((fetch, boot))) => Some(super::cache::CacheStart {
                map: {
                    map.plant(mutants);
                    map
                },
                file,
                fetch,
                boot,
                read_ahead: read_ahead_blocks(self.options.read_ahead).unwrap_or(1),
                read_ahead_cap: self
                    .options
                    .read_ahead_cap
                    .unwrap_or(DEFAULT_READ_AHEAD_CAP),
                bound: self.volume.bound,
                write_unit: if self
                    .more
                    .has(super::MoreMutants::TAKE_UP_PUNCHES_PARTIAL_UNITS)
                {
                    BLOCK_SIZE
                } else {
                    u64::from(self.volume.write_unit)
                },
            }),
        };
        let marker: MarkerWriter = {
            let dir = self.dir.clone();
            let unsynced = mutants.has(Mutants::MARKER_UNSYNCED);
            Box::new(move || write_marker(&dir, unsynced))
        };
        InPlace::assemble(
            Parts {
                dir: self.dir,
                home: self.home,
                lock: Some(self.lock),
                geometry: self.geometry,
                identity: self.volume.identity,
                zeroes: Zeroes::default(),
                marker,
                observer: self.options.on_failure,
                io: self.options.io,
                cuts: self.cuts.map(|region| super::CutsAtStart {
                    region,
                    acknowledged: self.options.acknowledge_failure,
                    taken_over: self.taken_over,
                }),
                cache,
                more: self.more,
            },
            waker.map(Waker::into_call),
            mutants,
        )
    }
}

impl Opened<crate::fs::FsDir> {
    /// Another hold on the volume's lock ([`FsLock::share`](crate::fs::FsLock::share)):
    /// the directory stays locked until the store and every such hold
    /// are gone. For an owner that has work to do under the lock after
    /// the store has ended, on whatever thread it ended.
    pub fn share_lock(&self) -> crate::fs::FsLock {
        self.lock.share()
    }
}

/// The identity of the volume in `dir` ([`Volume::identity`]), read
/// without opening the volume: see [`crate::volume::identity_of`].
pub fn identity_of<D: Dir>(dir: &D) -> Option<[u8; 16]> {
    crate::volume::identity_of(dir)
}
