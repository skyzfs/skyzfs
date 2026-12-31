//! What a held cut reads, block by block and in the lists that its upload
//! goes by; the words that changed after a cut; and the figures for the
//! status. All of it is proved: `spec.rs` has what, under "what a held cut
//! reads, and the lists of it".

use super::*;
use crate::maps::{from_on, take_lowest};
#[cfg(verus_keep_ghost)]
use {
    super::{lists::*, steps::*, stores::*},
    crate::cuts::spec as theorem,
};

verus! {

impl Parts {
    /// Its maps, one or two.
    pub(super) fn list(self) -> (maps: Vec<usize>)
        ensures maps@ == self.maps(),
    {
        let mut maps: Vec<usize> = Vec::with_capacity(2);
        maps.push(self.first);
        if let Some(also) = self.also {
            maps.push(also);
        }
        maps
    }
}

impl<R: Region> CutState<R> {
    /// The words of the maps that hold changes after held cut
    /// `number`'s instant (the open map's, and every newer held cut's):
    /// a word `w` holds blocks `64 w .. 64 w + 64`. `None` where the
    /// whole volume counts as changed after it. A superset is safe for
    /// what asks (the intent map keeps a bit it might have cleared).
    pub fn changed_after(&self, number: u64) -> (words: Option<Vec<usize>>)
        requires self.laid_out(), self.summed(self.words()),
        ensures ({
            let r = self.region_in(self.words());
            match words {
                Some(words) => r.whole <= number && lists_words(changed_since(r, number), words@),
                None => r.whole > number || exists|m: int| #[trigger] newer_has(r, number, m) && m >= MAPS,
            }
        }),
    {
        if self.whole() > number {
            return None;
        }
        let ghost r = self.region_in(self.words());
        let open = self.open();
        let mut maps = open.list();
        let holds = self.holds();
        proof { parts_listed(open); }
        let mut j: usize = 0;
        while j < holds.len()
            invariant
                self.laid_out(), r == self.region_in(self.words()), lists_cuts(holds@, r), j <= holds.len(),
                forall|m: usize| #[trigger] maps@.contains(m) == newer_below(r, holds@, number, j as int, m as int),
            decreases holds.len() - j,
        {
            let ghost before = maps@;
            if holds[j].number > number {
                let mut more = holds[j].parts.list();
                maps.append(&mut more);
            }
            proof { newer_goes_on(r, holds@, number, j as int, before, maps@); }
            j += 1;
        }
        // A map out of range is a damaged state: the safe answer is
        // that anything may have changed (the review of #105).
        let mut j: usize = 0;
        while j < maps.len()
            invariant
                r == self.region_in(self.words()), lists_cuts(holds@, r), j <= maps.len(), forall|i: int| 0 <= i < j ==> #[trigger] maps@[i] < MAPS,
                forall|m: usize| #[trigger] maps@.contains(m) == newer_below(r, holds@, number, holds.len() as int, m as int),
            decreases maps.len() - j,
        {
            if maps[j] >= MAPS {
                proof { assert(maps@.contains(maps@[j as int])); newer_listed(r, holds@, number); }
                return None;
            }
            j += 1;
        }
        proof { use_type_invariant(&self.maps.0); maps_fit(self); newer_found(self, holds@, number, maps@); }
        Some(self.maps.set_words(&self.region, &maps))
    }

    // ---- the hole set (M2.4e) ----

    /// The end of the run of hole chunks that holds `block`, in blocks,
    /// looked for no further than `stop`: `block` itself where its chunk is
    /// no hole, and `stop` where the run goes on to it.
    /// [`CutState::zero_run_end`] gives it a stop no further than the next
    /// block of the cut's map, so a slice reads the hole set up to there and
    /// no further (Codex on #125).
    fn hole_run_end(&self, block: u64, stop: u64) -> (end: u64)
        requires self.laid_out(), block <= stop <= self.blocks,
        ensures ({
            let r = self.region_in(self.words());
            block <= end <= stop && (forall|b: int| block <= b < end ==> #[trigger] r.in_hole(b)) && (end < stop ==> !r.in_hole(end as int))
        }),
    {
        let Some(base) = self.holes_base else {
            return block;
        };
        if !self.in_hole(block) || stop <= block {
            return block;
        }
        // The chunks up to the one that holds the block before `stop`.
        let last = (stop - 1) / HOLE_BLOCKS + 1;
        let mut chunk = block / HOLE_BLOCKS;
        proof { in_chunks(self); }
        while chunk < last
            invariant
                self.laid_out(), self.holes_base == Some(base), block < stop <= self.blocks, last == (stop - 1) / 16 + 1,
                block / 16 <= chunk < last + 64, forall|c: int| block / 16 <= c < chunk ==> #[trigger] self.chunk_set(c), self.chunk_set(block as int / 16),
            ensures chunk < last ==> !self.chunk_set(chunk as int),
            decreases last + 64 - chunk,
        {
            // The chunks of this word, from `chunk` on, that are no holes.
            let word = chunk / 64;
            let load = self.load(base + HOLE_HEADER + word as usize);
            let none = from_on(!load, word, chunk);
            let next = if none != 0 { take_lowest(none).0 as u64 } else { 64 };
            proof { no_bits(); holes_of_word(self, base, chunk as int, load, none, next as int); }
            chunk = 64 * word + next;
            if next < 64 {
                break;
            }
        }
        let end = chunk * HOLE_BLOCKS;
        if end < stop { end } else { stop }
    }

    /// The end of the run of zeros that begins at `block`, a block of a
    /// hole chunk outside the map `maps` make up: the end of the run of
    /// hole chunks that holds it, or the next block of the map, which
    /// comes first. It looks [`RUN_LOOK`] blocks at a time, in the map
    /// and the hole set together, so a run reads each over its own
    /// length and one stretch more, wherever the map's next block lies,
    /// and the slices of a cut read them once over. A look for the next
    /// block of the map to the volume's end, once a slice (the code at
    /// `af7b524`), made the slices of a sparse volume quadratic: about
    /// two minutes at a TiB on the queue thread (F4 of the review of
    /// #125).
    fn zero_run_end(&self, maps: &[usize], block: u64) -> (end: u64)
        requires self.laid_out(), block < self.blocks,
        ensures ({
            let r = self.region_in(self.words());
            let found = found_in(self.maps.inner(), self.words(), maps@);
            &&& block <= end <= self.blocks && forall|b: int| block <= b < end ==> #[trigger] r.in_hole(b)
            &&& forall|b: int| block <= b < end ==> !#[trigger] found.contains(b)
            &&& end < self.blocks ==> !r.in_hole(end as int) || found.contains(end as int)
        }),
    {
        let ghost (r, found) = (self.region_in(self.words()), found_in(self.maps.inner(), self.words(), maps@));
        proof { use_type_invariant(&self.maps.0); maps_fit(self); }
        let mut from = block;
        loop
            invariant
                self.laid_out(), self.maps.inner().fits(self.words().len()), block <= from < self.blocks,
                r == self.region_in(self.words()), found == found_in(self.maps.inner(), self.words(), maps@),
                forall|b: int| block <= b < from ==> #[trigger] r.in_hole(b), forall|b: int| block <= b < from ==> !#[trigger] found.contains(b),
            decreases self.blocks - from,
        {
            let stretch = stretch_end(from, self.blocks);
            let stop = match self.maps.first_in(&self.region, maps, from, stretch) {
                Some(next) => next,
                None => stretch,
            };
            let end = self.hole_run_end(from, stop);
            if end < stretch || stretch >= self.blocks {
                return end;
            }
            from = stretch;
        }
    }

    // ---- figures ----

    /// The bytes the copies take.
    fn copied(&self) -> (bytes: u64)
        requires self.laid_out(), self.free_records.len() <= self.capacity,
        ensures bytes == least((self.capacity - self.free_records.len()) * 4096, u64::MAX as int),
    {
        ((self.capacity - self.free_records.len()) as u64).saturating_mul(BLOCK_SIZE)
    }

    /// The bound in force: the one given, within the room for records.
    fn bound(&self) -> (bytes: u64)
        requires self.laid_out(),
        ensures bytes == least(self.bound as int, self.capacity * 4096),
    {
        let room = (self.capacity as u64).saturating_mul(BLOCK_SIZE);
        if self.bound < room { self.bound } else { room }
    }

    /// The cuts abandoned, at the bound or for a copy that could not be
    /// made.
    pub(super) fn abandoned(&self) -> (count: u64)
        requires self.laid_out(),
        ensures count == count_of(self.words()[at::ABANDONED as int]),
    {
        self.load(at::ABANDONED) & COUNT_MASK
    }

    /// The figures for the status.
    pub fn figures(&self) -> (figures: Figures)
        requires self.ready(),
        ensures figures_of(self, figures),
    {
        let holds = self.holds();
        proof { free_fit(self.by_block@, self.free_records@); all_counted(holds@, self.region_in(self.words())); }
        Figures {
            held: holds.len() as u64,
            copied: self.copied(),
            bound: self.bound(),
            abandoned: self.abandoned(),
            replaced: self.replaced,
            holes: self.holes(),
            hole_chunks: match self.holes_base { Some(base) => self.load(base + 1), None => 0 },
        }
    }

    // ---- reading a held cut ----

    /// What held cut `number` reads for `block`, or `None` if no such
    /// cut is held.
    pub fn read(&self, number: u64, block: u64) -> (read: Option<Read>)
        requires self.ready(), self.plane_fits(), self.in_reach(),
        ensures match read {
            Some(read) => exists|e: int| #[trigger] is_numbered(self.region_in(self.words()), number, e) && self.looks().answers(e, block as int, read.it()),
            None => forall|e: int| !#[trigger] is_numbered(self.region_in(self.words()), number, e),
        },
    {
        let cut = self.hold(number)?;
        let ghost (r, e) = (self.region_in(self.words()), cut.entry as int);
        proof { assert(is_numbered(r, number, e) && r.entry_right(e)); }
        // Discarded in the cut's epochs and not written after (M4.2).
        if self.discarded_in(cut.parts, block) {
            return Some(Read::Zero);
        }
        if !self.in_parts(cut.parts, block) {
            if !self.counts_every_block(&cut) {
                return Some(Read::Unchanged);
            }
            if self.hole_of(&cut, block) {
                return Some(Read::Zero);
            }
        }
        if !self.changed_since(&cut, block) {
            return Some(Read::Image);
        }
        // The copy whose epochs hold the cut's number. With none, the
        // cut reads what the block holds now. That is right while a
        // later cut takes this cut's map, between the heir naming it and
        // this cut going: the heir's part that makes the block look
        // changed is this cut's own map, and the block did not change
        // after this cut's instant. A reader beside the daemon (M2.4)
        // must not take that for an error. Otherwise a defect lost the
        // copy, which the tests see.
        Some(match self.record_for(block, number) {
            Some(slot) => Read::Copy(slot as u32),
            None => Read::Image,
        })
    }

    /// Whether a map says that `block` changed after the instant of `cut`:
    /// the open one, or a newer held cut's.
    fn changed_since(&self, cut: &Held, block: u64) -> (changed: bool)
        requires self.laid_out(), self.region_in(self.words()).shape(), cut.is_cut(self.region_in(self.words())),
        ensures changed == self.region_in(self.words()).after(cut.entry as int, block as int),
    {
        let ghost r = self.region_in(self.words());
        if self.in_parts(self.open(), block) {
            return true;
        }
        let holds = self.holds();
        let mut j: usize = 0;
        while j < holds.len()
            invariant
                self.laid_out(), r == self.region_in(self.words()), r.shape(), lists_cuts(holds@, r), j <= holds.len(), cut.is_cut(r),
                forall|i: int| 0 <= i < j ==> !((#[trigger] holds[i]).number > cut.number && r.in_cut(holds[i].entry as int, block as int)),
            decreases holds.len() - j,
        {
            proof { assert(holds[j as int].is_cut(r) && r.entry_right(holds[j as int].entry as int)); }
            if holds[j].number > cut.number && self.in_parts(holds[j].parts, block) {
                return true;
            }
            j += 1;
        }
        false
    }

    /// The blocks in held cut `number`'s map from block `from` on, in
    /// order, at most `limit` of them (at least one), and the block of
    /// the map after them (`None`: the map ends with them); `None` if no
    /// such cut is held. The map of the cut being uploaded does not
    /// change while it is held, since it is the oldest: no cut gives it
    /// a map (M2.4 reads it so, a slice at a time). The map here is what
    /// the upload carries: the blocks changed in the cut's epochs and
    /// those it holds as discarded (`C` union `D`, M4.2).
    pub fn map_from(&self, number: u64, from: u64, limit: usize) -> (list: Option<(Vec<u64>, Option<u64>)>)
        requires self.listable(),
        ensures match list {
            Some(list) => exists|e: int| #[trigger] is_numbered(self.region_in(self.words()), number, e)
                && lists_first(self.carried(e), from as int, self.volume(), limit, (list.0@, list.1)),
            None => forall|e: int| !#[trigger] is_numbered(self.region_in(self.words()), number, e),
        },
    {
        let cut = self.hold(number)?;
        proof { assert(is_numbered(self.region_in(self.words()), number, cut.entry as int)); }
        Some(self.carried_from(&cut, from, limit))
    }

    /// The same of `cut`.
    fn carried_from(&self, cut: &Held, from: u64, limit: usize) -> (list: (Vec<u64>, Option<u64>))
        requires self.listable(), cut.is_cut(self.region_in(self.words())),
        ensures lists_first(self.carried(cut.entry as int), from as int, self.blocks as int, limit, (list.0@, list.1)),
    {
        let ghost set = self.carried(cut.entry as int);
        proof { use_type_invariant(&self.dmaps.0); cut_found(self, cut); }
        if self.counts_every_block(cut) {
            return every_block(from, self.blocks, limit, Ghost(set));
        }
        let maps = cut.parts.list();
        match &self.discards {
            Some(plane) => self.with_discarded(plane, &maps, from, limit),
            None => self.maps.blocks_from(&self.region, &maps, from, limit),
        }
    }

    /// A slice of held cut `number` from block `from` on: the blocks to
    /// read, at most `limit` of them (at least one), and the runs of
    /// blocks that read as zeros ([`Read::Zero`]), at most
    /// [`SLICE_ZERO_RUNS`]; `None` if no such cut is held. A cut that
    /// reads no hole as zeros has no runs, and its blocks are those of
    /// [`CutState::map_from`]. A run ends at the next block of the
    /// cut's map, which is read. The cut being uploaded reads the same
    /// whatever the queue does between two slices: its map does not
    /// change while it is held, and the hole set does not change while
    /// a cut reads by it. A slice reads the cut's map and the hole set
    /// over its own blocks and a stretch more, so the slices of a cut
    /// read them once over (F4 of the review of #125).
    ///
    /// The blocks the cut holds as discarded (M4.2) are taken out of
    /// those to read and named as runs of their own
    /// ([`Slice::discards`]); each counts in `limit` as a block read
    /// would.
    pub fn slice_from(&self, number: u64, from: u64, limit: usize) -> (slice: Option<Slice>)
        requires self.listable(),
        ensures match slice {
            Some(slice) => exists|e: int| #[trigger] is_numbered(self.region_in(self.words()), number, e) && self.is_slice(e, from as int, limit, slice),
            None => forall|e: int| !#[trigger] is_numbered(self.region_in(self.words()), number, e),
        },
    {
        let cut = self.hold(number)?;
        proof { assert(is_numbered(self.region_in(self.words()), number, cut.entry as int)); }
        Some(if cut.lo == 0 && self.counts_every_block(&cut) && matches!(self.holes(), Holes::Held) {
            self.slice_with_holes(&cut, from, limit)
        } else {
            self.slice_of_map(&cut, from, limit)
        })
    }

    /// A slice of a cut that reads no hole as zeros.
    fn slice_of_map(&self, cut: &Held, from: u64, limit: usize) -> (slice: Slice)
        requires
            self.listable(), cut.is_cut(self.region_in(self.words())), forall|b: int| !#[trigger] self.looks().hole_of(cut.entry as int, b),
        ensures self.is_slice(cut.entry as int, from as int, limit, slice),
    {
        let ghost (s, e) = (self.looks(), cut.entry as int);
        let (blocks, next) = self.carried_from(cut, from, limit);
        let mut slice = Slice { blocks: Vec::new(), zeroes: Vec::new(), next, discards: Vec::new(), discard_saved: 0 };
        proof { nothing_sliced(s, e, from as int, slice); }
        let ghost upto = match next { Some(next) => next as int, None => self.blocks as int };
        let ghost mut at = from as int;
        let mut j: usize = 0;
        while j < blocks.len()
            invariant
                self.listable(), cut.is_cut(self.region_in(self.words())), s == self.looks(), e == cut.entry, from <= at, j <= blocks.len(),
                forall|b: int| !#[trigger] s.hole_of(e, b), at == if j == 0 { from as int } else { blocks[j - 1] + 1 },
                lists(self.carried(e), blocks@, from as int, upto), upto <= self.blocks,
                slices(s, e, from as int, at, slice), slice.zeroes.len() == 0, slice.next == next,
                slice.blocks.len() + blocks_in(slice.discards@, from as int, at) == j,
            decreases blocks.len() - j,
        {
            proof { slice_goes_on(self, e, from as int, at, slice, blocks@, j as int, upto); }
            self.name_block(cut, blocks[j], &mut slice, Ghost(from as int));
            proof { at = blocks[j as int] + 1; }
            j += 1;
        }
        proof { slice_goes_on(self, e, from as int, at, slice, blocks@, j as int, upto); }
        slice
    }

    /// A slice of a cut that does.
    fn slice_with_holes(&self, cut: &Held, from: u64, limit: usize) -> (slice: Slice)
        requires
            self.listable(), cut.is_cut(self.region_in(self.words())), cut.lo == 0, self.looks().counts_every_block(cut.entry as int),
        ensures self.is_slice(cut.entry as int, from as int, limit, slice),
    {
        let ghost (s, e) = (self.looks(), cut.entry as int);
        proof { use_type_invariant(&self.dmaps.0); cut_found(self, cut); assert(self.region_in(self.words()).entry_right(e)); }
        let maps = cut.parts.list();
        let limit = if limit == 0 { 1 } else { limit };
        let mut slice = Slice { blocks: Vec::new(), zeroes: Vec::new(), next: None, discards: Vec::new(), discard_saved: 0 };
        proof { nothing_sliced(s, e, from as int, slice); }
        let mut block = from;
        // The blocks to read and those discarded: a slice is one turn of the
        // queue's thread, whatever the range discarded.
        let mut named: usize = 0;
        while block < self.blocks && named < limit && slice.zeroes.len() < SLICE_ZERO_RUNS
            invariant
                self.listable(), cut.is_cut(self.region_in(self.words())), cut.lo == 0, s == self.looks(), e == cut.entry, s.counts_every_block(e),
                self.region_in(self.words()).entry_right(e), maps@ == cut.parts.maps(),
                forall|b: int| #[trigger] found_in(self.maps.inner(), self.words(), maps@).contains(b) == self.region_in(self.words()).in_cut(e, b),
                from <= block, block <= self.blocks || block == from, named <= limit, slice.zeroes.len() <= 256, slice.next is None,
                block == from ==> named == 0 && slice.zeroes.len() == 0,
                slices(s, e, from as int, block as int, slice), named == slice.blocks.len() + blocks_in(slice.discards@, from as int, block as int),
                forall|j: int| 0 <= j < slice.zeroes.len() ==> self.is_whole_run_of_zeros(e, #[trigger] slice.zeroes@[j]),
            decreases self.blocks - block,
        {
            if !self.in_hole(block) || self.in_parts(cut.parts, block) || self.discarded_in(cut.parts, block) {
                self.name_block(cut, block, &mut slice, Ghost(from as int));
                named += 1;
                block += 1;
            } else {
                let end = self.zero_run_end(&maps, block);
                let ghost before = slice;
                slice.zeroes.push((block, end - block));
                proof {
                    assert forall|b: int| block <= b < end implies !#[trigger] self.region_in(self.words()).in_cut(e, b) by {
                        assert(!found_in(self.maps.inner(), self.words(), maps@).contains(b));
                    }
                    zeros_sliced(self, e, from as int, block, end, before, slice);
                }
                block = end;
            }
        }
        if block < self.blocks {
            slice.next = Some(block);
        }
        proof { if block > self.blocks { slice_skips(s, e, from as int, from as int, self.blocks as int, slice); } }
        slice
    }

    /// `block` goes into `slice`, of `cut`: among the discarded blocks if the
    /// cut holds it as discarded, and else among those to read. A discarded
    /// one counts as saved where the cut's map holds it as changed too, or the
    /// cut counts every block.
    fn name_block(&self, cut: &Held, block: u64, slice: &mut Slice, Ghost(from): Ghost<int>)
        requires
            self.ready(), self.plane_fits(), cut.is_cut(self.region_in(self.words())), 0 <= from <= block < self.blocks,
            slices(self.looks(), cut.entry as int, from, block as int, *old(slice)),
            self.looks().discarded_in(cut.entry as int, block as int) || self.looks().reads(cut.entry as int, block as int),
        ensures
            slices(self.looks(), cut.entry as int, from, block + 1, *final(slice)),
            final(slice).zeroes == old(slice).zeroes, final(slice).next == old(slice).next,
            final(slice).blocks.len() + blocks_in(final(slice).discards@, from, block + 1) == old(slice).blocks.len() + blocks_in(old(slice).discards@, from, block as int) + 1,
    {
        let ghost (s, e, before) = (self.looks(), cut.entry as int, *slice);
        proof { assert(self.region_in(self.words()).entry_right(e)); }
        if !self.discarded_in(cut.parts, block) {
            slice.blocks.push(block);
            proof { read_sliced(s, e, from, block, before, *slice); }
            return;
        }
        let saved = self.in_parts(cut.parts, block) || self.counts_every_block(cut);
        proof { saved_fits(s, e, from, block as int, before); }
        if saved {
            slice.discard_saved += 1;
        }
        let runs = slice.discards.len();
        if runs > 0 && slice.discards[runs - 1].0 + slice.discards[runs - 1].1 == block {
            let (first, count) = slice.discards[runs - 1];
            slice.discards.set(runs - 1, (first, count + 1));
        } else {
            slice.discards.push((block, 1));
        }
        proof { discard_sliced(s, e, from, block, before, *slice); }
    }

    /// The blocks in held cut `number`'s map, in order.
    pub fn map(&self, number: u64) -> (blocks: Vec<u64>)
        requires self.listable(),
        ensures
            forall|e: int| #[trigger] is_numbered(self.region_in(self.words()), number, e) ==> lists(self.holds_blocks(e), blocks@, 0, self.volume()),
            (forall|e: int| !#[trigger] is_numbered(self.region_in(self.words()), number, e)) ==> blocks.len() == 0,
    {
        let cut = match self.hold(number) {
            Some(cut) => cut,
            None => return Vec::new(),
        };
        proof {
            use_type_invariant(&self.dmaps.0);
            numbers_differ(self.region_in(self.words()));
            cut_found(self, &cut);
            assert(is_numbered(self.region_in(self.words()), number, cut.entry as int));
        }
        if self.counts_every_block(&cut) {
            let list = every_block(0, self.blocks, usize::MAX, Ghost(self.holds_blocks(cut.entry as int)));
            proof { if let Some(next) = list.1 { list_is_short(list.0@, 0, next as int); } }
            return list.0;
        }
        self.maps.blocks(&self.region, &cut.parts.list())
    }
}

/// The end of the stretch of [`RUN_LOOK`] blocks that `from` lies in, or of the
/// volume of `blocks`.
pub(super) fn stretch_end(from: u64, blocks: u64) -> (end: u64)
    requires from < blocks,
    ensures from < end <= blocks, end % 64 == 0 || end == blocks,
{
    let left = RUN_LOOK - from % RUN_LOOK;
    if left < blocks - from { from + left } else { blocks }
}

/// The first blocks from `from` on, where every one of the `blocks` is asked
/// for.
fn every_block(from: u64, blocks: u64, limit: usize, Ghost(set): Ghost<ISet<int>>) -> (list: (Vec<u64>, Option<u64>))
    requires forall|b: int| #[trigger] set.contains(b) == (0 <= b < blocks),
    ensures lists_first(set, from as int, blocks as int, limit, (list.0@, list.1)),
{
    let mut list: Vec<u64> = Vec::new();
    let mut block = from;
    while block < blocks && (list.is_empty() || list.len() < limit)
        invariant
            forall|b: int| #[trigger] set.contains(b) == (0 <= b < blocks), from <= block, block <= blocks || block == from,
            list.len() <= at_most(limit), block == from ==> list.len() == 0, lists(set, list@, from as int, block as int),
        decreases blocks - block,
    {
        proof { list_goes_on(set, list@, from as int, block as int, block); }
        list.push(block);
        block += 1;
    }
    (list, if block < blocks { Some(block) } else { None })
}

} // verus!
