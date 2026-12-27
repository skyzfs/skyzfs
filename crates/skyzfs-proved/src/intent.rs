//! The intent map (`docs/skyzfs-design.md` §5.2, "An intent map for the
//! other case"): one bit for each region of a volume, which says that
//! the region may differ from the newest cut committed in object
//! storage, and the rule by which such a bit may be relied on. Proved.
//! What the functions do is stated in [`spec`], function by function,
//! and there too is the theorem they are for: a bit counted as durable
//! is in whatever a power cut leaves of the map's file. The store calls
//! them through `inplace/intent.rs` of `skyzfs-local`, which says what
//! the map is for and what the store does with it.
//!
//! The page format, and the rules by which a start trusts a map that it
//! finds, are in [`format`](mod@format). They have no theorem.
//!
//! # A sync and its token
//!
//! What the disk holds of a page is known only once a sync after its
//! write has ended. A bit the disk holds for certain is **durable** here.
//! A write of a page with a bit cleared takes that certainty away at
//! once; a sync gives back, for each page, the bits that both the write
//! it covered and every later write of the page have set. A page
//! written while a sync runs takes out of that sync's record the bits
//! it clears, whatever a later write sets again: the disk may keep the
//! write that cleared it and lose the one that set it again.
//!
//! One sync runs at a time. [`IntentMap::sync_begin`] refuses a second
//! one, and gives a [`SyncToken`] for one that it begins.
//! [`IntentMap::synced`] takes that token by value, so a caller that was
//! refused has no end to report, and no end is reported twice. A token
//! names its sync and its map, by the start token that the map is kept
//! under; that of another sync or of another map changes nothing. For
//! the same reason a map cannot be copied: a copy's token would end the
//! original's sync.
//!
//! Neither a map nor a token is `Clone` or `Copy`, and nothing outside
//! this module makes a token. A function here that hands one out, or can
//! change one, is listed in `TRUSTED.md`, and CI holds the list against
//! the source (`scripts/ci/verus_tokens.py`): a new one would verify, and
//! no example below could name it. What the compiler has to refuse, it is
//! asked to refuse here. Each case beside one that differs from it in
//! that step alone, and compiles:
//!
//! ```
//! use skyzfs_proved::intent::{Base, IntentMap, Shape, SyncToken};
//! # let shape = Shape { identity: [7; 16], region_blocks: 64, blocks: 640 };
//! let mut map = IntentMap::new(shape, [1; 16]);
//! let token = map.sync_begin().expect("no sync runs");
//! map.synced(token, true);
//! fn copied<T: Clone>() {}
//! copied::<Base>();
//! fn by_default<T: Default>() {}
//! by_default::<u64>();
//! ```
//!
//! A token is used once:
//!
//! ```compile_fail,E0382
//! use skyzfs_proved::intent::{IntentMap, Shape};
//! # let shape = Shape { identity: [7; 16], region_blocks: 64, blocks: 640 };
//! let mut map = IntentMap::new(shape, [1; 16]);
//! let token = map.sync_begin().expect("no sync runs");
//! map.synced(token, true);
//! map.synced(token, true);
//! ```
//!
//! It is not copied, and neither is a map:
//!
//! ```compile_fail,E0277
//! use skyzfs_proved::intent::SyncToken;
//! fn copied<T: Clone>() {}
//! copied::<SyncToken>();
//! ```
//!
//! ```compile_fail,E0277
//! use skyzfs_proved::intent::IntentMap;
//! fn copied<T: Clone>() {}
//! copied::<IntentMap>();
//! ```
//!
//! It is not made elsewhere:
//!
//! ```compile_fail,E0277
//! use skyzfs_proved::intent::SyncToken;
//! fn by_default<T: Default>() {}
//! by_default::<SyncToken>();
//! ```
//!
//! ```compile_fail,E0451
//! use skyzfs_proved::intent::SyncToken;
//! let token = SyncToken { map: [1; 16], id: 1 };
//! ```
//!
//! Nor is one made into that of another map, or of another sync. Each
//! field has its own example, since the one above fails while either of
//! them is private:
//!
//! ```
//! use skyzfs_proved::intent::SyncToken;
//! fn changed(mut token: SyncToken, other: SyncToken) { token = other; drop(token); }
//! ```
//!
//! ```compile_fail,E0616
//! use skyzfs_proved::intent::SyncToken;
//! fn changed(mut token: SyncToken) { token.map = [1; 16]; }
//! ```
//!
//! ```compile_fail,E0616
//! use skyzfs_proved::intent::SyncToken;
//! fn changed(mut token: SyncToken) { token.id = 1; }
//! ```
//!
//! What a caller drops without a look is a warning, and here an error:
//! what [`IntentMap::sync_begin`] answers, and a token by itself.
//!
//! ```
//! #![deny(unused_must_use)]
//! use skyzfs_proved::intent::{IntentMap, Shape};
//! # let shape = Shape { identity: [7; 16], region_blocks: 64, blocks: 640 };
//! let mut map = IntentMap::new(shape, [1; 16]);
//! let _answer = map.sync_begin();
//! ```
//!
//! ```compile_fail
//! #![deny(unused_must_use)]
//! use skyzfs_proved::intent::{IntentMap, Shape};
//! # let shape = Shape { identity: [7; 16], region_blocks: 64, blocks: 640 };
//! let mut map = IntentMap::new(shape, [1; 16]);
//! map.sync_begin();
//! ```
//!
//! ```compile_fail
//! #![deny(unused_must_use)]
//! use skyzfs_proved::intent::{IntentMap, Shape};
//! # let shape = Shape { identity: [7; 16], region_blocks: 64, blocks: 640 };
//! let mut map = IntentMap::new(shape, [1; 16]);
//! map.sync_begin().expect("no sync runs");
//! ```
//!
//! # What a caller must see to
//!
//! Two preconditions. **A region has blocks** ([`Shape::region_blocks`]
//! is not 0): [`IntentMap::new`] and the functions of [`Shape`] ask for
//! it, and so a map that exists has it. **What [`IntentMap::clear`] is
//! given to ask can be asked** about the blocks of every region: it does
//! not panic, and comes back. The functions of a map ask besides that it
//! is one that this module made (`IntentMap::wf`). Its fields are private
//! and each function keeps that, so no caller outside the crate can break
//! it.
//!
//! The rest are not preconditions, and no proof covers them
//! (`TRUSTED.md`): that the pages are written, and that their writes have
//! ended well, before the sync that covers them begins; that a token
//! comes back with the result of that sync of the file; that
//! [`IntentMap::clear`] is called only behind a committed cut.

use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verifier::external)]
pub mod format;
pub(crate) mod proof;
pub mod spec;

#[cfg(verus_keep_ghost)]
use {crate::maps::spec::bit, proof::*, spec::*};

verus! {

/// The regions one bit page holds. That they are as many as a page has
/// room for is checked in [`format`](mod@format), as is the next.
pub const PER_PAGE: u64 = 32_672;

/// The words of a bit page's bits in memory, the last one partly used.
pub const WORDS_PER_PAGE: usize = 511;

/// A page of the map's file, in bytes.
pub const PAGE: usize = 4096;

/// The newest cut committed in object storage, which the regions not
/// named hold as it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Base {
    /// The cut state that made the cut (`CutState::id` in
    /// `skyzfs-local`): the numbers of cuts begin again with each state.
    pub state: [u8; 16],
    /// The cut's number, in the cut state that made it.
    pub number: u64,
    /// Its transaction group.
    pub group: u64,
}

/// What a map is for: the volume and its regions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    /// The volume's identity.
    pub identity: [u8; 16],
    /// The blocks of a region: a power of two, at least 64. Only that it
    /// is not 0 is relied on here.
    pub region_blocks: u64,
    /// The volume's blocks.
    pub blocks: u64,
}

/// `of` of these make up `all`, the last one perhaps short.
fn parts(all: u64, of: u64) -> (n: u64)
    requires of > 0,
    ensures n == (all + of - 1) / (of as int),
{
    proof { rounded_up(all as int, of as int); }
    all / of + if all.is_multiple_of(of) { 0 } else { 1 }
}

impl Shape {
    /// The regions of the volume, the last one perhaps short.
    pub fn regions(&self) -> (regions: u64)
        requires self.region_blocks > 0,
        ensures regions == self.region_count(),
    {
        parts(self.blocks, self.region_blocks)
    }

    /// The bit pages.
    pub fn bit_pages(&self) -> (pages: u64)
        requires self.region_blocks > 0,
        ensures pages == self.page_count(),
    {
        parts(self.regions(), PER_PAGE)
    }

    /// The file's length in bytes.
    pub fn file_len(&self) -> (len: u64)
        requires self.region_blocks > 0,
        ensures len == (1 + self.page_count()) * PAGE,
    {
        (1 + self.bit_pages()) * PAGE as u64
    }

    /// The regions that blocks `first..first + count` touch.
    pub fn regions_of(&self, first: u64, count: u64) -> (regions: core::ops::Range<u64>)
        requires self.region_blocks > 0,
        ensures
            regions.start <= regions.end <= self.region_count(),
            forall|r: int| #[trigger] self.touched(first as int, count as int).contains(r) <==> regions.start <= r < regions.end,
    {
        let end = first.saturating_add(count);
        let end = if end < self.blocks { end } else { self.blocks };
        proof { self.touched_between(first as int, count as int, end as int); }
        if count == 0 || first >= end {
            return 0..0;
        }
        first / self.region_blocks..(end - 1) / self.region_blocks + 1
    }

    /// The blocks of region `region`, as `(first, count)`: none for a
    /// region that the volume does not have.
    pub fn blocks_of(&self, region: u64) -> (blocks: (u64, u64))
        requires self.region_blocks > 0,
        ensures blocks == self.region_at(region as int),
    {
        if region >= self.regions() {
            return (self.blocks, 0);
        }
        proof { self.region_inside(region as int); }
        let first = region * self.region_blocks;
        let rest = self.blocks - first;
        (first, if self.region_blocks < rest { self.region_blocks } else { rest })
    }
}

/// What a page to be written holds.
#[derive(Debug, PartialEq, Eq)]
pub enum Holds {
    /// The header.
    Header {
        /// The volume and its regions.
        shape: Shape,
        /// The start token that the map is kept under.
        token: [u8; 16],
        /// The newest cut committed.
        base: Option<Base>,
    },
    /// A bit page.
    Bits {
        /// Its number, from 1 on.
        page: u64,
        /// Its [`WORDS_PER_PAGE`] words.
        words: Vec<u64>,
    },
}

/// A page to be written to the map's file. Its bytes:
/// [`Write::image_into`].
#[derive(Debug, PartialEq, Eq)]
pub struct Write {
    /// Where, in bytes.
    pub at: u64,
    /// What.
    pub holds: Holds,
}

// To a reviewer: no new function may return one, or change one. Whoever
// has a forged token can report the sync under way as ended well while it
// still runs, and the map then marks bits durable that no completed sync
// covers: after a power cut, a changed region may not be named. The proof
// accepts such a function, so CI checks for it (`verus_tokens.py`).
/// One sync of a map under way: see the [module documentation](self).
#[must_use = "a sync ends only when its token comes back: pass it to `IntentMap::synced`"]
#[derive(Debug)]
pub struct SyncToken {
    /// The start token of the map that gave it.
    map: [u8; 16],
    /// The number of its sync.
    id: u64,
}

/// The intent map in memory: see the [module documentation](self).
#[derive(Debug)]
pub struct IntentMap {
    shape: Shape,
    /// The start token of the start that keeps it.
    token: [u8; 16],
    base: Option<Base>,
    /// The bits as they are to be, one `WORDS_PER_PAGE` run a page.
    bits: Vec<u64>,
    /// How many regions of the volume `bits` names
    /// ([`IntentMap::named_count`]): kept, so that nobody has to count.
    tallied: u64,
    /// The bits the disk holds set for certain.
    durable: Vec<u64>,
    /// Whether each page is to be written: the header (0), and the bit
    /// pages (from 1 on).
    dirty: Vec<bool>,
    /// For each bit page written since the last sync began, the bits it
    /// was written with last. Bit page `p` is at `p - 1`.
    unsynced: Vec<Option<Vec<u64>>>,
    /// For each bit page that the sync under way covers, the bits that
    /// every write of it since the covered one has set.
    syncing: Vec<Option<Vec<u64>>>,
    /// Whether a sync is under way.
    running: bool,
    /// How many syncs have begun: the number of the newest.
    begun: u64,
}

/// Whether two tokens of a start are the same, all sixteen bytes.
fn same(a: &[u8; 16], b: &[u8; 16]) -> (same: bool)
    ensures same == (a@ == b@),
{
    let mut i: usize = 0;
    while i < 16
        invariant i <= 16, forall|j: int| 0 <= j < i ==> a[j] == b[j],
        decreases 16 - i,
    {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    proof { assert(a@ =~= b@); }
    true
}

/// Where region `region`'s bit lies in a vector of bits: its word, and
/// the bit in it.
fn place(region: u64) -> (place: (usize, u64))
    requires usize::BITS == 64,
    ensures place.0 == word_of(region as int), place.1 == 1u64 << (bit_of(region as int) as u64),
{
    let within = region % PER_PAGE;
    ((region / PER_PAGE) as usize * WORDS_PER_PAGE + (within / 64) as usize, 1 << (within % 64))
}

fn is_set(bits: &[u64], region: u64) -> (set: bool)
    requires usize::BITS == 64,
    ensures set == regions_in(bits@).contains(region as int),
{
    let (word, bit) = place(region);
    word < bits.len() && bits[word] & bit != 0
}

/// Set region `region`'s bit.
fn put(bits: &mut [u64], region: u64)
    requires usize::BITS == 64, word_of(region as int) < old(bits).len(),
    ensures final(bits).len() == old(bits).len(), regions_in(final(bits)@) == regions_in(old(bits)@).insert(region as int),
{
    let (word, bit) = place(region);
    proof { put_bit(bits@, region as int); }
    bits[word] |= bit;
}

/// Clear region `region`'s bit.
fn take(bits: &mut [u64], region: u64)
    requires usize::BITS == 64, word_of(region as int) < old(bits).len(),
    ensures final(bits).len() == old(bits).len(), regions_in(final(bits)@) == regions_in(old(bits)@).remove(region as int),
{
    let (word, bit) = place(region);
    proof { take_bit(bits@, region as int); }
    bits[word] &= !bit;
}

/// A page's words of `bits`, from word `from` on.
fn words_at(bits: &[u64], from: usize) -> (words: Vec<u64>)
    requires from + WORDS_PER_PAGE <= bits.len(),
    ensures words@ == bits@.subrange(from as int, from + WORDS_PER_PAGE),
{
    let mut words = Vec::with_capacity(WORDS_PER_PAGE);
    while words.len() < WORDS_PER_PAGE
        invariant words.len() <= WORDS_PER_PAGE, from + WORDS_PER_PAGE <= bits.len(), words@ =~= bits@.subrange(from as int, from + words.len()),
        decreases WORDS_PER_PAGE - words.len(),
    {
        words.push(bits[from + words.len()]);
    }
    words
}

/// Take out of `bits`, from word `from` on, what `words` does not have.
fn narrow(bits: &mut [u64], from: usize, words: &[u64])
    requires from + words.len() <= old(bits).len(),
    ensures
        final(bits).len() == old(bits).len(),
        forall|i: int| 0 <= i < old(bits).len() ==> #[trigger] final(bits)[i]
            == if from <= i < from + words.len() { old(bits)[i] & words[i - from] } else { old(bits)[i] },
{
    let mut i: usize = 0;
    while i < words.len()
        invariant
            i <= words.len(), from + words.len() <= bits.len(), bits.len() == old(bits).len(),
            forall|j: int| 0 <= j < bits.len() ==> #[trigger] bits[j]
                == if from <= j < from + i { old(bits)[j] & words[j - from] } else { old(bits)[j] },
        decreases words.len() - i,
    {
        bits[from + i] &= words[i];
        i += 1;
    }
}

/// Add to `bits`, from word `from` on, what `words` has.
fn widen(bits: &mut [u64], from: usize, words: &[u64])
    requires from + words.len() <= old(bits).len(),
    ensures
        final(bits).len() == old(bits).len(),
        forall|i: int| 0 <= i < old(bits).len() ==> #[trigger] final(bits)[i]
            == if from <= i < from + words.len() { old(bits)[i] | words[i - from] } else { old(bits)[i] },
{
    let mut i: usize = 0;
    while i < words.len()
        invariant
            i <= words.len(), from + words.len() <= bits.len(), bits.len() == old(bits).len(),
            forall|j: int| 0 <= j < bits.len() ==> #[trigger] bits[j]
                == if from <= j < from + i { old(bits)[j] | words[j - from] } else { old(bits)[j] },
        decreases words.len() - i,
    {
        bits[from + i] |= words[i];
        i += 1;
    }
}

/// Whether a page's words name any region.
fn any_named(words: &[u64]) -> (any: bool)
    requires words.len() == WORDS_PER_PAGE, usize::BITS == 64,
    ensures any == exists|k: int| 0 <= k < PER_PAGE && #[trigger] bit(words[k / 64], k % 64),
{
    let mut k: u64 = 0;
    while k < PER_PAGE
        invariant
            k <= PER_PAGE, words.len() == WORDS_PER_PAGE, usize::BITS == 64,
            forall|j: int| 0 <= j < k ==> !#[trigger] bit(words[j / 64], j % 64),
        decreases PER_PAGE - k,
    {
        if words[(k / 64) as usize] & (1 << (k % 64)) != 0 {
            proof { assert(bit(words[k as int / 64], k as int % 64)); }
            return true;
        }
        k += 1;
    }
    false
}

/// How many of the volume's regions `bits` names, counted a word at a
/// time. Bits past the last region, which a file can hold, are none.
fn count_named(bits: &[u64], shape: &Shape) -> (count: u64)
    requires usize::BITS == 64, shape.region_blocks > 0, bits.len() == shape.page_count() * WORDS_PER_PAGE,
    ensures count == tally(regions_in(bits@), 0, shape.region_count()),
{
    let regions = shape.regions();
    let mut count: u64 = 0;
    let mut region: u64 = 0;
    while region < regions
        invariant
            usize::BITS == 64, shape.region_blocks > 0, bits.len() == shape.page_count() * WORDS_PER_PAGE,
            regions == shape.region_count(), region <= regions,
            count == tally(regions_in(bits@), 0, region as int), count <= region,
        decreases regions - region,
    {
        let (word, bit) = place(region);
        proof { shape.has_place(region as int); }
        if (region % PER_PAGE).is_multiple_of(64) && region % PER_PAGE + 64 <= PER_PAGE && regions - region >= 64 {
            proof { tally_word(bits@, region as int); }
            count += bits[word].count_ones() as u64;
            region += 64;
        } else {
            if bits[word] & bit != 0 {
                count += 1;
            }
            region += 1;
        }
    }
    count
}

/// Mark page `page` as one to be written.
fn mark(dirty: &mut [bool], page: usize)
    requires page < old(dirty).len(),
    ensures final(dirty).len() == old(dirty).len(), marked(final(dirty)@) == marked(old(dirty)@).insert(page as int),
{
    dirty[page] = true;
    proof { assert(marked(dirty@) =~= marked(old(dirty)@).insert(page as int)); }
}

/// The records of `pages` bit pages, none of them written.
fn no_records(pages: usize) -> (records: Vec<Option<Vec<u64>>>)
    ensures records.len() == pages, forall|p: int| 0 <= p < pages ==> #[trigger] records[p] is None,
{
    let mut records = Vec::new();
    while records.len() < pages
        invariant records.len() <= pages, forall|p: int| 0 <= p < records.len() ==> #[trigger] records[p] is None,
        decreases pages - records.len(),
    {
        records.push(None);
    }
    records
}

impl IntentMap {
    /// A new map, kept under `token`: no base, and every region named,
    /// so that the invariant holds whatever was written before it began
    /// (a cut state taken up beside a map that was lost holds changes
    /// after a cut's instant that no bit of a new map would name).
    /// Without a base the whole volume is the next upload in any case,
    /// and the first commit clears what it may. Every page is to be
    /// written ([`IntentMap::write_begin`]).
    pub fn new(shape: Shape, token: [u8; 16]) -> (map: Self)
        requires shape.region_blocks > 0, usize::BITS == 64,
        ensures map.wf(), map@ == State::new(shape, token),
    {
        let (pages, regions) = (shape.bit_pages() as usize, shape.regions());
        let mut bits: Vec<u64> = vec![0; pages * WORDS_PER_PAGE];
        let mut region: u64 = 0;
        proof { none_set(bits@); }
        while region < regions
            invariant
                usize::BITS == 64, region <= regions, regions == shape.region_count(), pages == shape.page_count(),
                bits.len() == pages * WORDS_PER_PAGE,
                regions_in(bits@) == ISet::new(|r: int| 0 <= r < region),
            decreases regions - region,
        {
            put(&mut bits, region);
            region += 1;
            proof { assert(regions_in(bits@) =~= ISet::new(|r: int| 0 <= r < region)); }
        }
        let map = Self {
            shape,
            token,
            base: None,
            durable: vec![0; bits.len()],
            bits,
            tallied: regions,
            dirty: vec![true; pages + 1],
            unsynced: no_records(pages),
            syncing: no_records(pages),
            running: false,
            begun: 0,
        };
        proof {
            none_set(map.durable@);
            tally_all(map@.bits, 0, regions as int);
            assert(map@ =~~= State::new(shape, token));
        }
        map
    }

    /// The map that a file held, which names in `bits` what the disk
    /// holds: the caller syncs the file before it relies on that. `None`
    /// if `bits` is not of the length that `shape` asks for.
    pub fn found(shape: Shape, token: [u8; 16], base: Option<Base>, bits: Vec<u64>) -> (map: Option<Self>)
        requires usize::BITS == 64,
        ensures
            map is Some <==> shape.region_blocks > 0 && bits.len() == shape.page_count() * WORDS_PER_PAGE,
            map matches Some(m) ==> m.wf() && m@ == State::found(shape, token, base, regions_in(bits@)),
    {
        if shape.region_blocks == 0 || bits.len() as u64 != shape.bit_pages() * WORDS_PER_PAGE as u64 {
            return None;
        }
        let pages = shape.bit_pages() as usize;
        let map = Self {
            shape,
            token,
            base,
            tallied: count_named(&bits, &shape),
            durable: bits.clone(),
            bits,
            dirty: vec![false; pages + 1],
            unsynced: no_records(pages),
            syncing: no_records(pages),
            running: false,
            begun: 0,
        };
        proof {
            assert(map.durable@ =~= map.bits@);
            assert(map@ =~~= State::found(shape, token, base, regions_in(bits@)));
        }
        Some(map)
    }

    /// Keep the map under `token` from now on: the header is to be
    /// written, and synced before the start serves. A sync under way is
    /// over and made nothing durable, since its token names the old one,
    /// and the pages of the regions it covered are to be written again.
    pub fn kept_by(&mut self, token: [u8; 16])
        requires old(self).wf(),
        ensures final(self).wf(), final(self)@ == old(self)@.kept_by(token@),
    {
        let mut page: usize = 1;
        while page < self.dirty.len()
            invariant
                1 <= page <= self.dirty.len(), self.wf(),
                self@ == (State { dirty: self@.dirty, ..old(self)@ }), self.running == old(self).running,
                forall|p: int| #[trigger] self@.dirty.contains(p)
                    <==> old(self)@.dirty.contains(p) || p < page && pages_of(regions_recorded(self.syncing@)).contains(p),
            decreases self.dirty.len() - page,
        {
            proof { self.recorded_on(page as int); }
            if let Some(words) = &self.syncing[page - 1] {
                if any_named(words) {
                    mark(&mut self.dirty, page);
                }
            }
            page += 1;
        }
        self.syncing = no_records(self.syncing.len());
        self.running = false;
        self.token = token;
        mark(&mut self.dirty, 0);
        proof { assert(self@ =~~= old(self)@.kept_by(token@)); }
    }

    /// The volume and its regions.
    pub fn shape(&self) -> (shape: Shape)
        ensures shape == self@.shape,
    {
        self.shape
    }

    /// The newest cut committed, if the map names one.
    pub fn base(&self) -> (base: Option<Base>)
        ensures base == self@.base,
    {
        self.base
    }

    /// The regions named now, in order.
    pub fn named(&self) -> (named: Vec<u64>)
        requires self.wf(),
        ensures
            forall|i: int, j: int| 0 <= i < j < named.len() ==> named[i] < named[j],
            forall|r: int| 0 <= r < self@.shape.region_count() ==> (#[trigger] self@.bits.contains(r) <==> named@.contains(r as u64)),
            forall|i: int| 0 <= i < named.len() ==> #[trigger] named[i] < self@.shape.region_count(),
            named.len() == tally(self@.bits, 0, self@.shape.region_count()),
    {
        let regions = self.shape.regions();
        let mut named: Vec<u64> = Vec::new();
        let mut region: u64 = 0;
        while region < regions
            invariant
                self.wf(), regions == self.shape.region_count(), region <= regions,
                forall|i: int, j: int| 0 <= i < j < named.len() ==> named[i] < named[j],
                forall|r: int| 0 <= r < region ==> (#[trigger] self@.bits.contains(r) <==> named@.contains(r as u64)),
                forall|i: int| 0 <= i < named.len() ==> #[trigger] named[i] < region,
                named.len() == tally(self@.bits, 0, region as int),
            decreases regions - region,
        {
            let ghost before = named@;
            if is_set(&self.bits, region) {
                named.push(region);
                proof {
                    assert(named@[before.len() as int] == region);
                    assert forall|r: u64| #[trigger] before.contains(r) implies named@.contains(r) by {
                        assert(named@[before.index_of(r)] == r);
                    }
                }
            }
            region += 1;
        }
        named
    }

    /// How many regions the map names: [`IntentMap::named`]'s length, for
    /// the status, which asks at every write of its file (S2 of the
    /// review of #106), and for the room that a write asks for. The map
    /// keeps the number, so it is not counted here.
    pub fn named_count(&self) -> (count: u64)
        requires self.wf(),
        ensures count == tally(self@.bits, 0, self@.shape.region_count()),
    {
        self.tallied
    }

    /// Whether every region that blocks `first..first + count` touch is
    /// named, and its bit held by the disk: a write there may begin. A
    /// bit cleared here and not yet written is still on the disk, but
    /// the write of its page will clear it there, so it does not cover
    /// a write until it is set again ([`IntentMap::set`]).
    pub fn covers(&self, first: u64, count: u64) -> (covers: bool)
        requires self.wf(),
        ensures covers == self@.covers(first as int, count as int),
    {
        let regions = self.shape.regions_of(first, count);
        let mut region = regions.start;
        while region < regions.end
            invariant
                self.wf(), regions.start <= region <= regions.end,
                forall|r: int| regions.start <= r < region ==> #[trigger] self@.bits.contains(r) && self@.durable.contains(r),
                forall|r: int| #[trigger] self@.shape.touched(first as int, count as int).contains(r) <==> regions.start <= r < regions.end,
            decreases regions.end - region,
        {
            if !(is_set(&self.bits, region) && is_set(&self.durable, region)) {
                proof { assert(self@.shape.touched(first as int, count as int).contains(region as int)); }
                return false;
            }
            region += 1;
        }
        true
    }

    /// How many of the regions that blocks `first..first + count` touch
    /// the map does not name: what a write there would add to the
    /// since-cut regions (M3 notes, "M3.8: design note", item 1,
    /// point 4.2: the write's own region counted if it is not named
    /// yet).
    pub fn unnamed_of(&self, first: u64, count: u64) -> (unnamed: u64)
        requires self.wf(),
        ensures unnamed == tally(self@.shape.touched(first as int, count as int).difference(self@.bits), 0, self@.shape.region_count()),
    {
        let regions = self.shape.regions_of(first, count);
        let ghost wanted = self@.shape.touched(first as int, count as int).difference(self@.bits);
        let mut unnamed: u64 = 0;
        let mut region = regions.start;
        proof { tally_none(wanted, 0, region as int); }
        while region < regions.end
            invariant
                self.wf(), regions.start <= region <= regions.end <= self.shape.region_count(),
                wanted == self@.shape.touched(first as int, count as int).difference(self@.bits),
                forall|r: int| #[trigger] self@.shape.touched(first as int, count as int).contains(r) <==> regions.start <= r < regions.end,
                unnamed == tally(wanted, 0, region as int), unnamed <= region,
            decreases regions.end - region,
        {
            if !is_set(&self.bits, region) {
                unnamed += 1;
            }
            region += 1;
        }
        proof { tally_past(wanted, 0, region as int, self.shape.region_count()); }
        unnamed
    }

    /// Name every region that blocks `first..first + count` touch: their
    /// pages are to be written and synced before a write there begins.
    pub fn set(&mut self, first: u64, count: u64)
        requires old(self).wf(),
        ensures final(self).wf(), final(self)@ == old(self)@.set(first as int, count as int),
    {
        let regions = self.shape.regions_of(first, count);
        let mut region = regions.start;
        while region < regions.end
            invariant
                self.wf(), regions.start <= region <= regions.end <= self.shape.region_count(),
                self@ == (State { bits: self@.bits, dirty: self@.dirty, ..old(self)@ }),
                self@.bits == old(self)@.bits.union(between(regions.start as int, region as int)),
                self@.dirty == old(self)@.dirty.union(pages_of(self@.durable.complement().intersect(between(regions.start as int, region as int)))),
            decreases regions.end - region,
        {
            let ghost earlier = self@.durable.complement().intersect(between(regions.start as int, region as int));
            proof {
                rounded_up(self.shape.blocks as int, self.shape.region_blocks as int);
                tally_insert(self@.bits, region as int, self.shape.region_count());
            }
            if !is_set(&self.bits, region) {
                self.tallied += 1;
            }
            put(&mut self.bits, region);
            if !is_set(&self.durable, region) {
                mark(&mut self.dirty, (region / PER_PAGE + 1) as usize);
            }
            proof {
                pages_insert(earlier, region as int);
                let next = self@.durable.complement().intersect(between(regions.start as int, region + 1));
                assert(next =~= if self@.durable.contains(region as int) { earlier } else { earlier.insert(region as int) });
            }
            region += 1;
        }
        proof {
            let touched = self@.shape.touched(first as int, count as int);
            assert(between(regions.start as int, regions.end as int) =~= touched);
            assert(self@.durable.complement().intersect(touched) =~= touched.difference(self@.durable));
            assert(self@ =~= old(self)@.set(first as int, count as int));
        }
    }

    /// Whether a page is to be written.
    pub fn has_dirty(&self) -> (has: bool)
        requires self.wf(),
        ensures has == exists|p: int| self@.dirty.contains(p),
    {
        let mut page: usize = 0;
        while page < self.dirty.len()
            invariant self.wf(), page <= self.dirty.len(), forall|p: int| 0 <= p < page ==> !self.dirty[p],
            decreases self.dirty.len() - page,
        {
            if self.dirty[page] {
                proof { assert(self@.dirty.contains(page as int)); }
                return true;
            }
            page += 1;
        }
        false
    }

    /// The pages to write now, the header first. A bit cleared in a page
    /// written is no longer durable from here on, and the sync under way,
    /// if any, will not make it so (D1 of the review of #105: it covers an
    /// earlier write of this page, and a later one may set the bit again);
    /// a bit set becomes durable when a sync that began after this write
    /// ends ([`IntentMap::sync_begin`], [`IntentMap::synced`]).
    pub fn write_begin(&mut self) -> (writes: Vec<Write>)
        requires old(self).wf(),
        ensures final(self).wf(), final(self)@ == old(self)@.written(), old(self)@.writes(writes@),
    {
        let mut writes = Vec::new();
        let mut page: usize = 0;
        let ghost mut pages: Seq<int> = Seq::empty();
        while page < self.dirty.len()
            invariant
                old(self).wf(), self.wf(), page <= self.dirty.len(), self.written_until(old(self), page as int),
                old(self)@.writes_until(pages, writes@, page as int),
            decreases self.dirty.len() - page,
        {
            let ghost earlier = (pages, writes@);
            if self.dirty[page] {
                proof {
                    assert(old(self)@.dirty.contains(page as int));
                    self.shape.few_pages();
                    assert(page * PAGE < u64::MAX);
                }
                self.dirty[page] = false;
                let holds = if page == 0 {
                    Holds::Header { shape: self.shape, token: self.token, base: self.base }
                } else {
                    let from = (page - 1) * WORDS_PER_PAGE;
                    let words = words_at(&self.bits, from);
                    proof { assert(regions_on(page as int, words@) =~= self@.bits.intersect(ISet::new(|r: int| page_of(r) == page))); }
                    narrow(&mut self.durable, from, &words);
                    if let Some(covered) = &mut self.syncing[page - 1] {
                        narrow(covered, 0, &words);
                    }
                    self.unsynced[page - 1] = Some(words.clone());
                    Holds::Bits { page: page as u64, words }
                };
                writes.push(Write { at: page as u64 * PAGE as u64, holds });
                proof {
                    pages = pages.push(page as int);
                    old(self)@.one_more(earlier.0, earlier.1, page as int, writes@.last());
                }
            }
            page += 1;
        }
        proof {
            and_or();
            let (now, then) = (self@, old(self)@.written());
            assert(now.dirty =~= then.dirty && now.durable =~= then.durable);
            assert(now.unsynced =~= then.unsynced);
            assert(now.syncing =~~= then.syncing);
            assert(now =~~= then);
        }
        writes
    }

    /// A sync of the file begins: it covers every write issued so far,
    /// each of which the caller has seen end, and no later one. `None`
    /// while a sync is under way: none has begun then, and the caller has
    /// no end to report.
    #[must_use = "without a token no sync has begun"]
    pub fn sync_begin(&mut self) -> (token: Option<SyncToken>)
        requires old(self).wf(),
        ensures
            final(self).wf(),
            token is Some == old(self)@.may_sync(),
            token is None ==> final(self)@ == old(self)@,
            token is Some ==> final(self)@ == old(self)@.sync_begun() && final(self)@.ends(token->0),
    {
        if self.running || self.begun == u64::MAX {
            return None;
        }
        // No sync runs, so there is no record of one.
        core::mem::swap(&mut self.unsynced, &mut self.syncing);
        self.running = true;
        self.begun += 1;
        proof { assert(self@ =~~= old(self)@.sync_begun()); }
        Some(SyncToken { map: self.token, id: self.begun })
    }

    /// The sync of `token` has ended, well or not. Where it succeeded,
    /// each bit page it covered holds for certain the bits set both in
    /// the write it covered and in every later write of the page
    /// ([`IntentMap::write_begin`] takes the others out of its record).
    /// The token of another map's sync, or of one that ended when the map
    /// was taken over ([`IntentMap::kept_by`]), changes nothing.
    pub fn synced(&mut self, token: SyncToken, ok: bool)
        requires old(self).wf(),
        ensures final(self).wf(), final(self)@ == old(self)@.synced(token, ok),
    {
        if !(self.running && token.id == self.begun && same(&token.map, &self.token)) {
            return;
        }
        let mut page: usize = 0;
        while page < self.syncing.len()
            invariant
                self.wf(), self.running, page <= self.syncing.len(), self.synced_until(old(self), page as int, ok),
            decreases self.syncing.len() - page,
        {
            if ok {
                if let Some(words) = &self.syncing[page] {
                    widen(&mut self.durable, page * WORDS_PER_PAGE, words);
                }
            }
            self.syncing[page] = None;
            page += 1;
        }
        self.running = false;
        proof {
            and_or();
            assert(self@ =~~= old(self)@.synced(token, ok));
        }
    }

    /// Cut `base` is committed in object storage: the header is to name
    /// it. Called only after the commit, as [`IntentMap::clear`] is.
    pub fn commit(&mut self, base: Base)
        requires old(self).wf(),
        ensures final(self).wf(), final(self)@ == old(self)@.committed(base),
    {
        self.base = Some(base);
        mark(&mut self.dirty, 0);
        proof { assert(self@ =~~= old(self)@.committed(base)); }
    }

    /// Clear the bit of every region for which `changed` says that
    /// nothing in it changed after the instant of the cut just
    /// committed: it is asked about each region named, as its blocks
    /// `(first, count)`. Called only once that cut is committed in object
    /// storage. The pages are to be written; no sync is needed for a
    /// clear. How many it cleared.
    pub fn clear(&mut self, changed: impl Fn(u64, u64) -> bool) -> (cleared: u64)
        requires
            old(self).wf(),
            forall|r: int| #[trigger] changed.requires(old(self)@.shape.region_at(r)),
        ensures
            final(self).wf(),
            final(self)@ == old(self)@.cleared(old(self)@.bits.difference(final(self)@.bits)),
            forall|r: int| #[trigger] old(self)@.bits.contains(r) ==> if 0 <= r < old(self)@.shape.region_count() {
                changed.ensures(old(self)@.shape.region_at(r), final(self)@.bits.contains(r))
            } else {
                final(self)@.bits.contains(r)
            },
            cleared == tally(old(self)@.bits.difference(final(self)@.bits), 0, old(self)@.shape.region_count()),
    {
        let regions = self.shape.regions();
        let mut cleared: u64 = 0;
        let mut region: u64 = 0;
        while region < regions
            invariant
                self.wf(), regions == self.shape.region_count(), region <= regions, cleared <= region,
                forall|r: int| #[trigger] changed.requires(self@.shape.region_at(r)),
                self@ == old(self)@.cleared(old(self)@.bits.difference(self@.bits)),
                forall|r: int| #[trigger] old(self)@.bits.contains(r) ==> if 0 <= r < region {
                    changed.ensures(self@.shape.region_at(r), self@.bits.contains(r))
                } else {
                    self@.bits.contains(r)
                },
                cleared == tally(old(self)@.bits.difference(self@.bits), 0, region as int),
            decreases regions - region,
        {
            let ghost gone = old(self)@.bits.difference(self@.bits);
            if is_set(&self.bits, region) {
                let (first, count) = self.shape.blocks_of(region);
                proof { assert(changed.requires(self@.shape.region_at(region as int))); }
                if !changed(first, count) {
                    proof {
                        let left = self@.bits.remove(region as int);
                        tally_insert(left, region as int, regions as int);
                        assert(left.insert(region as int) =~= self@.bits);
                    }
                    take(&mut self.bits, region);
                    self.tallied -= 1;
                    mark(&mut self.dirty, (region / PER_PAGE + 1) as usize);
                    cleared += 1;
                    proof { pages_insert(gone, region as int); }
                }
            }
            proof {
                let now = old(self)@.bits.difference(self@.bits);
                assert(now =~= gone || now =~= gone.insert(region as int));
                tally_same(gone, now, 0, region as int);
                assert(self@ =~~= old(self)@.cleared(now));
            }
            region += 1;
        }
        cleared
    }
}

} // verus!
