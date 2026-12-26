//! The maps of changed blocks (design §5.2), behind what the cut state
//! asks of them.
//!
//! The protocol in `state.rs` names a map by its number, below
//! [`MAPS`], and asks of it six things, never how it is laid out:
//! whether a block is in it ([`Maps::contains`]), to put a block in it
//! ([`Maps::insert`]), to move all of one map into another
//! ([`Maps::move_into`]), to clear one ([`Maps::clear`]), what a pass
//! over one costs ([`Maps::weight`]), and the blocks in some maps, in
//! order ([`Maps::blocks`]), some of them from a block on
//! ([`Maps::blocks_from`]), or the first of them in a range of blocks
//! ([`Maps::first_in`]). A freeze and a taking only rename maps (the
//! word of the count names the open map, a cut's map word its parts),
//! so they do not reach in here. What the protocol relies on, at every
//! store a death can follow, is all a layout has to keep:
//!
//! - after `insert` returns, the block is in the map, and every later
//!   pass over the map (a move, a clearing, a listing) finds it;
//! - during `move_into(from, to)`, a block in either map before is in
//!   one of them after each store; at the end it is in `to`, and `from`
//!   is empty, so that a move a death interrupted is finished by doing
//!   it again;
//! - `clear` is for a map that nothing names; one a death left partly
//!   cleared is finished by clearing it again.
//!
//! # Where the code is
//!
//! The layout (a bit for each block, with a summary before it) and every
//! function that stores into a map are in [`crate::maps`], whose
//! `spec.rs` states the guarantees above and more, function by function,
//! and Verus proves them (FIP-0001). [`Maps`] here gives that code the
//! cut state's [`Region`], and has the listings that no theorem speaks
//! of, which read through the proved functions: [`Maps::set_words`],
//! [`Maps::weight`], [`Maps::blocks`] and [`Maps::blocks_from`].
//!
//! The proofs ask one thing of the code here, that the region holds the
//! maps, which every call checks in a build with debug assertions. What
//! they assume besides is in `TRUSTED.md`. This module is not proved
//! itself, as all of [`super`]; it is public for its tests, which are in
//! `skyzfs-local`.
//!
//! # A layout in proportion to a cache (M3; design goal 9)
//!
//! The flat layout is in proportion to the volume. Behind a cache much
//! smaller than the volume (M3's `cache` policy), the blocks that can be
//! in any map are at most the blocks written since the oldest held
//! cut's instant, which are local; so a layout in proportion to the
//! cache is a pool of chunks (a word of bits for 64 blocks, say, or a
//! few) shared by the maps, sized by the cache, and for each map a
//! directory from a chunk's place in the volume to a chunk of the pool,
//! itself a table sized by the pool (a flat directory for a hundred TiB
//! would be as large as the maps it saves). It keeps the guarantees
//! above as follows: `insert` takes a clean chunk from the pool and
//! names it in the directory in one store, before it sets the bit; a
//! move hands a chunk over by renaming its directory entry in one store
//! when `to` has none at that place, and otherwise sets the bits in
//! `to`'s chunk before it frees `from`'s; `clear` frees the chunks after
//! it has cleared their entries. None of that changes the protocol.
//!
//! What changes is the pool running out. A chunk counted as changed
//! whole (a directory entry with no bits) costs no chunk and keeps a
//! held cut's map a superset of its changes, which is safe for what is
//! uploaded. Two rules of `state.rs` then need care, and are where the
//! death-safety argument changes: the open map must stay exact, since a
//! block in it is one that needs no copy (a block counted in it wrongly
//! would be overwritten uncopied); and a record's `lo` is taken from the
//! newest held map that holds the block, as the epoch its content
//! dates from, which a map that only may hold it does not say (it would
//! have to fall through to the next exact map below, or to 0). So with
//! a pool that can run out, the open map gets chunks first, a held map
//! gives up chunks by counting them whole, and the copy rule reads
//! exactness from the directory. Until M3 the store holds the whole
//! volume, and this layout is enough; the region's format version is
//! what lets M3 change it.

use vstd::prelude::*;

use super::{Region, MAPS};
use crate::maps as proved;
use crate::region::Words;

const _: () = assert!(MAPS == proved::MAPS);

/// A region as the proved code reads it.
struct Loads<'a, R>(&'a R);

/// A region as the proved code stores into it.
struct Stores<'a, R>(&'a mut R);

verus! {

// The verifier does not look at this module, and says of these states
// nothing: `arbitrary` is some value, unknown which. What the two promise
// is the first row of `TRUSTED.md`.

impl<R: Region> Words for Loads<'_, R> {
    spec fn view(&self) -> Seq<u64> {
        arbitrary()
    }

    fn load(&self, at: usize) -> u64 {
        self.0.load(at)
    }
}

impl<R: Region> Words for Stores<'_, R> {
    spec fn view(&self) -> Seq<u64> {
        arbitrary()
    }

    fn load(&self, at: usize) -> u64 {
        self.0.load(at)
    }
}

impl<R: Region> crate::region::Region for Stores<'_, R> {
    spec fn rule(&self) -> spec_fn(Seq<u64>) -> bool {
        arbitrary()
    }

    /// Nothing: no proof reaches the code here, so none asks what the
    /// store keeps beside the words.
    type Rest = ();

    spec fn rest(&self) -> Self::Rest {
        arbitrary()
    }

    fn store(&mut self, at: usize, value: u64) {
        self.0.store(at, value);
    }
}

} // verus!

/// The maps in a region: see the [module documentation](self).
#[derive(Debug, Clone, Copy)]
pub struct Maps(proved::Maps);

impl Maps {
    /// The words every map takes in the region, for a volume of `blocks`
    /// blocks.
    pub fn words(blocks: u64) -> usize {
        proved::Maps::words(blocks)
    }

    /// The maps of a volume of `blocks` blocks, from word `base` of the
    /// region on.
    pub fn new(base: u32, blocks: u64) -> Self {
        Self(proved::Maps::new(base, blocks))
    }

    /// `region` to read from: it must hold the maps.
    fn loads<'a, R: Region>(&self, region: &'a R) -> Loads<'a, R> {
        debug_assert!(self.0.end() <= region.words(), "the region holds the maps");
        Loads(region)
    }

    /// `region` to store into: it must hold the maps.
    fn stores<'a, R: Region>(&self, region: &'a mut R) -> Stores<'a, R> {
        debug_assert!(self.0.end() <= region.words(), "the region holds the maps");
        Stores(region)
    }

    /// Whether block `block` is in map `map`.
    pub(super) fn contains(&self, region: &impl Region, map: usize, block: u64) -> bool {
        self.0.contains(&self.loads(region), map, block)
    }

    /// Put block `block` in map `map`.
    pub fn insert(&self, region: &mut impl Region, map: usize, block: u64) {
        self.0.insert(&mut self.stores(region), map, block);
    }

    /// Put blocks `first..first + count` in map `map`. For a map nothing
    /// names yet (a state being begun, M2.3).
    pub fn insert_range(&self, region: &mut impl Region, map: usize, first: u64, count: u64) {
        self.0
            .insert_range(&mut self.stores(region), map, first, count);
    }

    /// The words set in any of `maps`, in order: a word `w` holds blocks
    /// `64 w .. 64 w + 64`.
    pub fn set_words(&self, region: &impl Region, maps: &[usize]) -> Vec<usize> {
        let mut words: Vec<usize> = maps
            .iter()
            .flat_map(|&map| self.noted_words(region, map))
            .filter(|&word| self.union(region, maps, word) != 0)
            .collect();
        words.sort_unstable();
        words.dedup();
        words
    }

    /// Word `word` of `maps` as one map.
    fn union(&self, region: &impl Region, maps: &[usize], word: usize) -> u64 {
        maps.iter()
            .fold(0, |acc, &map| acc | self.word(region, map, word))
    }

    /// The words of map `map` that its summary says may be set.
    pub fn noted_words(&self, region: &impl Region, map: usize) -> Vec<usize> {
        self.0.noted_words(&self.loads(region), map)
    }

    /// Move every block of map `from` into map `to`: a death leaves the
    /// union whole, and `from` is empty after.
    pub(super) fn move_into(&self, region: &mut impl Region, from: usize, to: usize) {
        self.0.move_into(&mut self.stores(region), from, to);
    }

    /// Clear map `map`.
    pub(super) fn clear(&self, region: &mut impl Region, map: usize) {
        self.0.clear(&mut self.stores(region), map);
    }

    /// Word `word` of map `map`: blocks `64 word .. 64 word + 64`.
    pub(super) fn word(&self, region: &impl Region, map: usize, word: usize) -> u64 {
        self.0.word(&self.loads(region), map, word)
    }

    /// Store `value` as word `word` of map `map` (the discard plane's
    /// masking, `state/discard.rs`).
    pub fn put_word(&self, region: &mut impl Region, map: usize, word: usize, value: u64) {
        self.0.put_word(&mut self.stores(region), map, word, value);
    }

    /// Take blocks `first..first + count` out of map `map` (the discard
    /// plane's clearing by a write, `state/discard.rs`).
    pub fn remove_range(&self, region: &mut impl Region, map: usize, first: u64, count: u64) {
        self.0
            .remove_range(&mut self.stores(region), map, first, count);
    }

    /// Move the words `words` of map `from` into map `to`, then clear
    /// `from`'s summary: [`Maps::move_into`] walking the words given
    /// rather than `from`'s own summary (the discard plane's, whose
    /// defect walks the changed blocks' summary instead).
    pub(super) fn move_words(
        &self,
        region: &mut impl Region,
        from: usize,
        to: usize,
        words: &[usize],
    ) {
        self.0.move_words(&mut self.stores(region), from, to, words);
    }

    /// Clear the words `words` of map `map`, then its summary:
    /// [`Maps::clear`] walking the words given.
    pub(super) fn clear_words(&self, region: &mut impl Region, map: usize, words: &[usize]) {
        self.0.clear_words(&mut self.stores(region), map, words);
    }

    /// What a pass over map `map` costs, in words visited.
    pub fn weight(&self, region: &impl Region, map: usize) -> u64 {
        let region = self.loads(region);
        (0..self.0.summary_words())
            .map(|i| u64::from(self.0.summary_word(&region, map, i).count_ones()))
            .sum()
    }

    /// The blocks in any of `maps` from block `from` on, in order, at
    /// most `limit` of them (at least one); and the block after them in
    /// the maps, or `None` where there is none. A pass visits only the
    /// summary from `from` on and the words it names, until the limit.
    pub fn blocks_from(
        &self,
        region: &impl Region,
        maps: &[usize],
        from: u64,
        limit: usize,
    ) -> (Vec<u64>, Option<u64>) {
        let mut blocks = Vec::new();
        let first_word = (from / 64) as usize;
        let loads = self.loads(region);
        for i in first_word / 64..self.0.summary_words() {
            let mut summary = maps
                .iter()
                .fold(0, |acc, &map| acc | self.0.summary_word(&loads, map, i));
            if i == first_word / 64 {
                summary &= u64::MAX << (first_word % 64);
            }
            while summary != 0 {
                let word = i * 64 + summary.trailing_zeros() as usize;
                summary &= summary - 1;
                let mut bits = self.union(region, maps, word);
                if word == first_word {
                    bits &= u64::MAX << (from % 64);
                }
                while bits != 0 {
                    let block = word as u64 * 64 + u64::from(bits.trailing_zeros());
                    bits &= bits - 1;
                    if block >= self.0.blocks() {
                        return (blocks, None);
                    }
                    if blocks.len() >= limit.max(1) {
                        return (blocks, Some(block));
                    }
                    blocks.push(block);
                }
            }
        }
        (blocks, None)
    }

    /// The first block in any of `maps` in `from..until`, or `None`
    /// where there is none. A look visits the summary over the range
    /// only, and of the words it names those up to the first block: a
    /// slice bounds each look for a run's end so, and the slices of a
    /// cut read the summary once over (F4 of the review of #125).
    pub fn first_in(
        &self,
        region: &impl Region,
        maps: &[usize],
        from: u64,
        until: u64,
    ) -> Option<u64> {
        self.0.first_in(&self.loads(region), maps, from, until)
    }

    /// The blocks in any of `maps`, in order.
    pub fn blocks(&self, region: &impl Region, maps: &[usize]) -> Vec<u64> {
        let mut words: Vec<usize> = maps
            .iter()
            .flat_map(|&map| self.noted_words(region, map))
            .collect();
        words.sort_unstable();
        words.dedup();
        let mut blocks = Vec::new();
        for word in words {
            let mut bits = self.union(region, maps, word);
            while bits != 0 {
                let block = word as u64 * 64 + u64::from(bits.trailing_zeros());
                if block < self.0.blocks() {
                    blocks.push(block);
                }
                bits &= bits - 1;
            }
        }
        blocks
    }
}
