//! The cut state as the store has it (design §5.2, D7; work package
//! M2.2): [`skyzfs_proved::state`], whose documentation says what it
//! records and by which rules, over a region of the store's.
//!
//! The cut state itself moved to `skyzfs-proved` to be proved there
//! (FIP-0001 stage 2, `docs/fip-0001-stage2-model.md` §4). Here are
//!
//! - the regions that it lives in: in memory for the tests
//!   ([`MemRegion`]), and a file mapped into the daemon and locked
//!   ([`StoreRegion`]), which a start opens ([`Taken::open`]);
//! - [`CutState`], which passes every call on. Built for the tests or with
//!   `test-hooks`, it also plants the defects that need no place inside the
//!   cut state (`state/planted.rs`), and hands on those that do
//!   ([`skyzfs_proved::state::planted`]);
//! - the tests of the cut state.

use std::io;
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex, MutexGuard};

use skyzfs_blk::BLOCK_SIZE;
use skyzfs_mapped::{Mapped, Opened};
use skyzfs_proved::region::{self, Words};
use skyzfs_proved::state as proved;
use skyzfs_uberblock::State;
#[cfg(test)]
use {
    proved::{
        hole_bits, hole_chunks, hole_words, maps::Maps, MOST_CUTS_AT_START, OPEN_SHIFT, RUN_LOOK,
    },
    skyzfs_proved::region::Region as _,
    skyzfs_uberblock::ROOT_WORDS,
};

pub(crate) use proved::{at, words_of, MAGIC};
pub use proved::{
    records_for, words_for, Figures, HeldCut, Holes, Owner, Phase, Read, Region, RegionError,
    Slice, HOLE_BLOCKS, OLDEST_READ, SLICE_ZERO_RUNS, VERSION,
};

use super::{MoreMutants, Mutants};

/// The version of a state from before the imports' note, whose region a
/// start lengthens by it.
const UNNOTED: u64 = 3;

/// What a death at a store into a [`MemRegion`] panics with: a test
/// catches it as the daemon's death.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lost;

/// A region in memory, shared by every instance that a test starts on
/// it: what the kernel's pages of a mapped file are to a process that
/// dies. A test can make a store the last one ([`MemRegion::die_at`]).
#[derive(Debug, Clone, Default)]
pub struct MemRegion(Arc<Mutex<Mem>>);

#[derive(Debug, Default)]
struct Mem {
    words: Vec<u64>,
    stores: u64,
    /// The loads made so far.
    loads: u64,
    /// The stores left before the death, if one is to come.
    left: Option<u64>,
}

impl MemRegion {
    /// A region of `words` zeros.
    pub fn new(words: usize) -> Self {
        Self(Arc::new(Mutex::new(Mem {
            words: vec![0; words],
            ..Mem::default()
        })))
    }

    fn mem(&self) -> MutexGuard<'_, Mem> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Die at the `n`th store from now, counting from 0: that store and
    /// every one after it are not made, and the first panics with
    /// `Lost`.
    pub fn die_at(&self, n: u64) {
        self.mem().left = Some(n);
    }

    /// No death to come: the next instance stores again.
    pub fn revive(&self) {
        self.mem().left = None;
    }

    /// The stores made so far.
    pub fn stores(&self) -> u64 {
        self.mem().stores
    }

    /// The loads made so far: what a reading of the state costs.
    pub fn loads(&self) -> u64 {
        self.mem().loads
    }

    /// A region of its own holding what this one holds now: a file
    /// that a power cut left as it was then.
    #[cfg(test)]
    pub(crate) fn snapshot(&self) -> Self {
        Self(Arc::new(Mutex::new(Mem {
            words: self.mem().words.clone(),
            ..Mem::default()
        })))
    }
}

impl Words for MemRegion {
    fn load(&self, at: usize) -> u64 {
        let mut mem = self.mem();
        mem.loads += 1;
        mem.words.get(at).copied().unwrap_or(0)
    }
}

impl region::Region for MemRegion {
    type Rest = ();

    fn store(&mut self, at: usize, value: u64) {
        let mut mem = self.mem();
        if let Some(left) = mem.left {
            if left == 0 {
                drop(mem);
                std::panic::panic_any(Lost);
            }
            mem.left = Some(left - 1);
        }
        if let Some(word) = mem.words.get_mut(at) {
            *word = value;
        }
        mem.stores += 1;
    }
}

impl Region for MemRegion {
    fn words(&self) -> usize {
        self.mem().words.len()
    }
}

/// The region a store's cut state lives in ([`super::CutRegion`]).
#[derive(Debug)]
pub enum StoreRegion {
    /// A region in memory (the tests').
    Memory(MemRegion),
    /// A region the kernel keeps while the machine is up, mapped and
    /// locked.
    Mapped(Mapped),
}

impl Words for StoreRegion {
    fn load(&self, at: usize) -> u64 {
        match self {
            StoreRegion::Memory(region) => region.load(at),
            StoreRegion::Mapped(region) => region.load(at),
        }
    }
}

impl region::Region for StoreRegion {
    type Rest = ();

    fn store(&mut self, at: usize, value: u64) {
        match self {
            StoreRegion::Memory(region) => region.store(at, value),
            StoreRegion::Mapped(region) => region.store(at, value),
        }
    }
}

impl Region for StoreRegion {
    fn words(&self) -> usize {
        match self {
            StoreRegion::Memory(region) => region.words(),
            StoreRegion::Mapped(region) => region.words(),
        }
    }
}

/// A store's cut state's region as its open had it, with what its
/// start needs to take the state up or begin one.
#[derive(Debug)]
pub(crate) struct Taken {
    pub(crate) region: StoreRegion,
    /// Whether the region was there with the length the volume needs,
    /// or with the length a state of version 2 or 3 needs and such a state
    /// in it: only then can it hold a state to take up.
    pub(crate) kept: bool,
    /// The version of the state a named region held when it was there
    /// with another length, read before it was made again: a state of a
    /// version this code does not read is refused for its version,
    /// which the start says, whatever its length (version 1 is two
    /// words shorter).
    pub(crate) found_version: Option<u64>,
    /// Whose a state must be to be taken up: with the start token this
    /// open found.
    pub(crate) owner: Owner,
    /// The start token this open wrote, under which the state is kept
    /// from this start on.
    pub(crate) start: [u8; 16],
    /// The bound on the copies, in bytes.
    pub(crate) bound: u64,
    /// The blocks of a region of the intent map.
    pub(crate) intent_region_blocks: u64,
    /// Whether the map's header is synced at each release
    /// ([`super::HoldCuts::intent_header_sync`]).
    pub(crate) intent_header_sync: bool,
}

/// The default region of the intent map: 4 MiB, the lead's decision
/// from M2.T4's second round. At 64 MiB the map named about 88 times
/// what had changed since the newest committed cut, and at 1 MiB its
/// syncs and its page writes on the queue's thread cost 8% of tpcb and
/// 12 to 16% of select. At 4 MiB it names about nine times what
/// changed, and the cost of 2 to 3% could not be told apart from noise
/// in one run.
pub const DEFAULT_INTENT_REGION: u64 = 4 << 20;
/// The smallest region of the intent map: a word of the cut state's
/// maps (64 blocks).
pub const MIN_INTENT_REGION: u64 = 64 * BLOCK_SIZE;
/// The largest region of the intent map: 1 GiB.
pub const MAX_INTENT_REGION: u64 = 1 << 30;

impl Taken {
    /// Have the region `hold` names for a volume of `size` bytes: map a
    /// named one, allocated in full and locked, or take the memory
    /// given. An error says why the region cannot be had.
    ///
    /// `found` is the start token this open found, none where there was
    /// none to read whole, and `start` the one it writes.
    pub(crate) fn open(
        hold: &super::HoldCuts,
        size: u64,
        identity: [u8; 16],
        found: Option<[u8; 16]>,
        start: [u8; 16],
    ) -> Result<Self, String> {
        let bound = hold.bound.unwrap_or_else(|| default_bound(size));
        let intent_region = hold.intent_region.unwrap_or(DEFAULT_INTENT_REGION);
        if !intent_region.is_power_of_two()
            || !(MIN_INTENT_REGION..=MAX_INTENT_REGION).contains(&intent_region)
        {
            return Err(format!(
                "a region of the intent map of {intent_region} bytes: it must be a power of two \
                 from {MIN_INTENT_REGION} to {MAX_INTENT_REGION} bytes"
            ));
        }
        let (blocks, records) = (size / BLOCK_SIZE, records_for(bound));
        let words = words_for(blocks, records);
        // A named state of version 2 is kept at its own length, shorter
        // by the hole set (M2.4e): a start takes it up as it was. One of
        // version 3 is lengthened by the imports' note, with its words as
        // they were, and becomes one of version 4 as it is taken up. A
        // region in memory is the tests' (the daemon names its region),
        // and is kept only at the length of this version.
        let old_words = words_of(OLDEST_READ, blocks, records);
        let unnoted_words = words_of(UNNOTED, blocks, records);
        let mut found_version = None;
        let (region, kept) = match &hold.region {
            super::CutRegion::Memory(region) if region.words() >= words => {
                (StoreRegion::Memory(region.clone()), true)
            }
            super::CutRegion::Memory(_) => (StoreRegion::Memory(MemRegion::new(words)), false),
            super::CutRegion::Named(path) => {
                let found = found_in(path);
                found_version = found.map(|(version, _)| version);
                let opened = match found {
                    Some((OLDEST_READ, len)) if len == old_words as u64 * 8 => {
                        Mapped::open(path, old_words)
                    }
                    Some((UNNOTED, len)) if len == unnoted_words as u64 * 8 => {
                        Mapped::open_grown(path, words, unnoted_words)
                    }
                    _ => Mapped::open(path, words),
                };
                let (region, opened) = opened.map_err(|e| e.to_string())?;
                (
                    StoreRegion::Mapped(region),
                    matches!(opened, Opened::Kept | Opened::Grown),
                )
            }
        };
        Ok(Self {
            region,
            kept,
            found_version,
            owner: Owner {
                volume: identity,
                boot: hold.boot,
                // No token found matches no state: a begun state's
                // token is random.
                start: found.unwrap_or_default(),
            },
            start,
            bound,
            intent_region_blocks: intent_region / BLOCK_SIZE,
            intent_header_sync: hold.intent_header_sync,
        })
    }
}

/// The version of the cut state in the file at `path`, read from its
/// header, and the file's length in bytes; `None` where there is no
/// file, or no state's magic in it.
fn found_in(path: &std::path::Path) -> Option<(u64, u64)> {
    use std::io::Read;
    let mut header = [0u8; 16];
    let mut file = std::fs::File::open(path).ok()?;
    file.read_exact(&mut header).ok()?;
    let len = file.metadata().ok()?.len();
    let (words, _) = header.as_chunks::<8>();
    let word = |i: usize| words.get(i).map(|word| u64::from_le_bytes(*word));
    (word(at::MAGIC) == Some(MAGIC))
        .then(|| word(at::VERSION))
        .flatten()
        .map(|version| (version, len))
}

/// The provisional default of the bound on the copies: 1/256 of the
/// volume, at least 256 MiB, so that its records, which are locked,
/// take 1/65536 of the volume (put to the lead with the layout, M2.2;
/// set from M2.T4's figures).
pub fn default_bound(size: u64) -> u64 {
    (size / 256).max(256 << 20)
}

/// The I/O the state asks for when it keeps blocks' content: read a run
/// of blocks from the home image, and write their copies into a run of
/// slots, each in one call (M2.2d). A buffer holds whole blocks, at most
/// [`proved::RUN_BLOCKS`], and is aligned for direct I/O.
pub trait Copier {
    /// Read the blocks of the home image from block `first`, as many as
    /// `buf` holds, into `buf`.
    fn read_image(&mut self, first: u64, buf: &mut [u8]) -> io::Result<()>;
    /// Write `buf` into the slots of the copies file from slot `first`,
    /// a block a slot. Whole before it returns: a later instance reads
    /// it. The store writes it by direct I/O, so that a failure of the
    /// write is its error and not a later writeback's (M2.2c).
    fn write_copies(&mut self, first: u32, buf: &[u8]) -> io::Result<()>;
}

/// A region as [`CutState`] has it: the store's own, and before it, in a
/// build for the tests or the rigs, what a planted defect keeps from it.
pub struct Medium<R> {
    region: R,
    #[cfg(any(test, feature = "test-hooks"))]
    mutants: Mutants,
    #[cfg(any(test, feature = "test-hooks"))]
    unrecorded: planted::Unrecorded,
    #[cfg(any(test, feature = "test-hooks"))]
    split: planted::Split,
    #[cfg(any(test, feature = "test-hooks"))]
    uncounted: planted::Uncounted,
}

impl<R: Region> Medium<R> {
    #[cfg_attr(
        not(any(test, feature = "test-hooks")),
        allow(unused_variables, reason = "a shipped daemon plants nothing")
    )]
    fn over(region: R, mutants: Mutants) -> Self {
        Self {
            region,
            #[cfg(any(test, feature = "test-hooks"))]
            mutants,
            #[cfg(any(test, feature = "test-hooks"))]
            unrecorded: planted::Unrecorded::new(mutants),
            #[cfg(any(test, feature = "test-hooks"))]
            split: planted::Split::new(mutants),
            #[cfg(any(test, feature = "test-hooks"))]
            uncounted: planted::Uncounted::default(),
        }
    }
}

impl<R: Region> Words for Medium<R> {
    fn load(&self, at: usize) -> u64 {
        #[cfg(any(test, feature = "test-hooks"))]
        if let Some(value) = self.unrecorded.load(at).or_else(|| self.split.load(at)) {
            return value;
        }
        let word = self.region.load(at);
        #[cfg(any(test, feature = "test-hooks"))]
        let word = self.uncounted.load(at, word);
        word
    }
}

impl<R: Region> region::Region for Medium<R> {
    type Rest = proved::Beside;

    fn store(&mut self, at: usize, value: u64) {
        #[cfg(any(test, feature = "test-hooks"))]
        {
            if !self.unrecorded.store(&self.region, at, value)
                && !planted::left_uncleared(self.mutants, &self.region, at, value)
            {
                for (at, value) in self.split.store(&self.region, at, value) {
                    self.region.store(at, value);
                }
            }
        }
        #[cfg(not(any(test, feature = "test-hooks")))]
        self.region.store(at, value);
    }
}

impl<R: Region> Region for Medium<R> {
    fn words(&self) -> usize {
        self.region.words()
    }
}

/// What the proof of a change assumes of the two files: a [`Copier`]
/// reaches them, and what each of the calls promises is what
/// [`proved::Medium`] says.
impl<R: Region, C: Copier + ?Sized> proved::Medium<C> for Medium<R> {
    type Buf = skyzfs_blk::Buf;

    fn buf(&self, blocks: usize) -> Self::Buf {
        // Aligned, for a read by direct I/O.
        skyzfs_blk::Buf::zeroed(blocks)
    }

    fn read_image(&self, io: &mut C, first: u64, buf: &mut Self::Buf) -> bool {
        io.read_image(first, buf).is_ok()
    }

    fn write_copies(&mut self, io: &mut C, first: u32, buf: &Self::Buf) -> bool {
        io.write_copies(first, buf).is_ok()
    }
}

/// The cut state over a region of the store's:
/// [`skyzfs_proved::state::CutState`], with the same calls.
pub struct CutState<R: Region> {
    state: proved::CutState<Medium<R>>,
    /// The defects of discard tracking planted ([`CutState::plant_more`]).
    #[cfg(any(test, feature = "test-hooks"))]
    more: MoreMutants,
    /// Whether the state is a `cache` volume's, for the defect
    /// `DISCARD_ON_CACHE`.
    #[cfg(any(test, feature = "test-hooks"))]
    present_only: bool,
}

impl<R: Region> Deref for CutState<R> {
    type Target = proved::CutState<Medium<R>>;

    fn deref(&self) -> &Self::Target {
        &self.state
    }
}

impl<R: Region> DerefMut for CutState<R> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.state
    }
}

impl<R: Region> std::fmt::Debug for CutState<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.state.fmt(f)
    }
}

/// Whether `region` has the words that a begin asks for: those of a state
/// of the oldest version. [`Taken::open`] gives no shorter one.
fn has_room(region: &impl Region, size: u64, bound: u64) -> bool {
    region.words() >= words_of(OLDEST_READ, size / BLOCK_SIZE, records_for(bound))
}

impl<R: Region> CutState<R> {
    fn over(state: proved::CutState<Medium<R>>) -> Self {
        Self {
            state,
            #[cfg(any(test, feature = "test-hooks"))]
            more: MoreMutants::default(),
            #[cfg(any(test, feature = "test-hooks"))]
            present_only: false,
        }
    }

    /// Begin a state in `region` for a volume of `size` bytes, with a
    /// bound of `bound` bytes on the copies, owned by `owner`: no cut,
    /// and the whole volume counted as changed in the first epoch.
    #[cfg(test)]
    pub fn begin(region: R, size: u64, bound: u64, owner: Owner, mutants: Mutants) -> Self {
        Self::begin_with(region, size, bound, owner, mutants, None, None)
    }

    /// [`skyzfs_proved::state::CutState::begin_with`].
    pub(crate) fn begin_with(
        region: R,
        size: u64,
        bound: u64,
        owner: Owner,
        mutants: Mutants,
        changed: Option<&[(u64, u64)]>,
        holes: Option<&[(u64, u64)]>,
    ) -> Self {
        debug_assert!(has_room(&region, size, bound));
        Self::over(proved::CutState::begin_with(
            Medium::over(region, mutants),
            size,
            bound,
            owner,
            proved::planted::Mutants(mutants.0),
            changed,
            holes,
        ))
    }

    /// [`skyzfs_proved::state::CutState::begin_present`].
    pub(crate) fn begin_present(
        region: R,
        size: u64,
        bound: u64,
        owner: Owner,
        mutants: Mutants,
        present: &[(u64, u64)],
    ) -> Self {
        debug_assert!(has_room(&region, size, bound));
        let mut state = Self::over(proved::CutState::begin_present(
            Medium::over(region, mutants),
            size,
            bound,
            owner,
            proved::planted::Mutants(mutants.0),
            present,
        ));
        state.hold_present_only(true);
        state
    }

    /// [`skyzfs_proved::state::CutState::view`].
    pub(crate) fn view(
        region: R,
        size: u64,
        bound: u64,
        owner: Owner,
        mutants: Mutants,
    ) -> Result<Self, (RegionError, R)> {
        #[cfg(any(test, feature = "test-hooks"))]
        let owner = planted::owner_taken(&region, owner, mutants);
        let medium = Medium::over(region, mutants);
        #[cfg(any(test, feature = "test-hooks"))]
        let checked = medium.uncounted.during_check(mutants);
        let view = proved::CutState::view(
            medium,
            size,
            bound,
            owner,
            proved::planted::Mutants(mutants.0),
        );
        #[cfg(any(test, feature = "test-hooks"))]
        checked.over();
        view.map(Self::over)
            .map_err(|(e, medium)| (e, medium.region))
    }

    /// The region, given back
    /// ([`skyzfs_proved::state::CutState::into_region`]).
    pub(crate) fn into_region(self) -> R {
        self.state.into_region().region
    }

    /// Take up the state that `region` holds for a volume of `size`
    /// bytes, owned by `owner`, as a start after a lost daemon does,
    /// once the start's sync has succeeded: finish what a death
    /// interrupted. The tests' start: it keeps the token it found,
    /// where the store's start reads with [`CutState::view`] and takes
    /// up with [`CutState::take_up`] under the token its open wrote.
    #[cfg(test)]
    pub fn restore(
        region: R,
        size: u64,
        bound: u64,
        owner: Owner,
        mutants: Mutants,
    ) -> Result<Self, (RegionError, R)> {
        let state = Self::view(region, size, bound, owner, mutants)?;
        Ok(state.take_up(owner.start))
    }

    /// [`skyzfs_proved::state::CutState::take_up`].
    pub(crate) fn take_up(mut self, start: [u8; 16]) -> Self {
        self.state = self.state.take_up(start);
        self
    }

    /// The store's start: a volume that holds its present blocks alone, a
    /// `cache` one, says so before the repair. Which copies a held cut
    /// needs, and so which the repair frees, depends on it.
    pub(crate) fn take_up_of(mut self, start: [u8; 16], present_only: bool) -> Self {
        self.hold_present_only(present_only);
        self.take_up(start)
    }

    /// [`skyzfs_proved::state::CutState::hold_present_only`].
    pub(crate) fn hold_present_only(&mut self, present_only: bool) {
        #[cfg(any(test, feature = "test-hooks"))]
        {
            self.present_only = present_only;
        }
        self.state.hold_present_only(present_only);
    }

    /// Plant the defects of discard tracking (the tests', and the test
    /// build's `serve --plant`).
    pub(crate) fn plant_more(&mut self, more: MoreMutants) {
        #[cfg(any(test, feature = "test-hooks"))]
        {
            self.more = more;
        }
        self.state.plant_more(proved::planted::MoreMutants(more.0));
    }

    /// Blocks `first` to `first + count` are discarded: how many were
    /// noted ([`skyzfs_proved::state::CutState::discard`]).
    pub(crate) fn discard(&mut self, first: u64, count: u64) -> u64 {
        #[cfg(any(test, feature = "test-hooks"))]
        if self.more.has(MoreMutants::DISCARD_ON_CACHE) && self.present_only {
            // The defect: a `cache` volume's state notes a discard as a
            // `complete` one's does. It is told that it is one, for this
            // call.
            self.state.hold_present_only(false);
            let noted = self.state.discard(first, count);
            self.state.hold_present_only(true);
            return noted;
        }
        self.state.discard(first, count)
    }

    /// [`skyzfs_proved::state::CutState::freeze`].
    pub(crate) fn freeze(&mut self, state: &State, itself: bool) -> u64 {
        #[cfg(any(test, feature = "test-hooks"))]
        return self.state.freeze_planted(state, itself);
        #[cfg(not(any(test, feature = "test-hooks")))]
        self.state.freeze(state, itself)
    }

    /// [`skyzfs_proved::state::CutState::flushed`].
    pub(crate) fn flushed(&mut self, number: u64) {
        #[cfg(any(test, feature = "test-hooks"))]
        self.state.flushed_planted(number);
        #[cfg(not(any(test, feature = "test-hooks")))]
        self.state.flushed(number);
    }

    /// [`skyzfs_proved::state::CutState::flush_failed`].
    pub(crate) fn flush_failed(&mut self, number: u64) {
        #[cfg(any(test, feature = "test-hooks"))]
        self.state.flush_failed_planted(number);
        #[cfg(not(any(test, feature = "test-hooks")))]
        self.state.flush_failed(number);
    }

    /// [`skyzfs_proved::state::CutState::release`].
    pub(crate) fn release(&mut self, number: u64) -> bool {
        #[cfg(any(test, feature = "test-hooks"))]
        return self.state.release_planted(number);
        #[cfg(not(any(test, feature = "test-hooks")))]
        self.state.release(number)
    }

    /// [`skyzfs_proved::state::CutState::change`], which has no error to
    /// give: a copy that cannot be made costs a cut, never the write. Only a
    /// planted defect fails here.
    pub(crate) fn change<Io: ?Sized>(
        &mut self,
        first: u64,
        count: u64,
        io: &mut Io,
    ) -> io::Result<()>
    where
        Medium<R>: proved::Medium<Io>,
    {
        #[cfg(any(test, feature = "test-hooks"))]
        return self.state.change_planted(first, count, io);
        #[cfg(not(any(test, feature = "test-hooks")))]
        {
            self.state.change(first, count, io);
            Ok(())
        }
    }

    /// [`skyzfs_proved::state::CutState::slice_from`].
    pub(crate) fn slice_from(&self, number: u64, from: u64, limit: usize) -> Option<Slice> {
        #[cfg(any(test, feature = "test-hooks"))]
        return self.state.slice_from_planted(number, from, limit);
        #[cfg(not(any(test, feature = "test-hooks")))]
        self.state.slice_from(number, from, limit)
    }

    /// [`skyzfs_proved::state::CutState::abandon_uploading`].
    pub(crate) fn abandon_uploading(&mut self, number: u64) -> bool {
        #[cfg(any(test, feature = "test-hooks"))]
        return self.state.abandon_uploading_planted(number);
        #[cfg(not(any(test, feature = "test-hooks")))]
        self.state.abandon_uploading(number)
    }

    /// [`skyzfs_proved::state::CutState::abandon_all`].
    pub(crate) fn abandon_all(&mut self) -> Vec<u64> {
        self.abandon_all_present(&[])
    }

    /// [`skyzfs_proved::state::CutState::abandon_all_present`].
    pub(crate) fn abandon_all_present(&mut self, present: &[(u64, u64)]) -> Vec<u64> {
        #[cfg(any(test, feature = "test-hooks"))]
        return self.state.abandon_all_planted(present);
        #[cfg(not(any(test, feature = "test-hooks")))]
        self.state.abandon_all_present(present)
    }

    /// The word as a daemon from before it left it, for the tests.
    #[cfg(test)]
    pub(crate) fn unvouched_as_before(&mut self) {
        self.vouch_whole_cuts(false);
    }
}

#[cfg(any(test, feature = "test-hooks"))]
mod planted;

#[cfg(test)]
pub(crate) mod tests;
