//! The held cuts as the cut state goes by them, the records, and a part of
//! a change: which blocks need a copy, their copies, the records of those,
//! and the blocks' bits. All of it is proved: `spec.rs` has what, under
//! "the state in memory", "the records that no cut needs" and "a part of a
//! change".

use super::*;
#[cfg(verus_keep_ghost)]
use super::{index::link, steps::*};
#[cfg(verus_keep_ghost)]
use crate::{
    cuts::{model::done, spec as theorem},
    maps::spec::bit,
};

verus! {

/// A held cut, by what the cut state goes by: where it lies, and its map.
/// `HeldCut` has the pool's state besides.
#[derive(Debug, Clone, Copy)]
pub(super) struct Held {
    pub(super) number: u64,
    pub(super) lo: u64,
    pub(super) phase: Phase,
    pub(super) entry: usize,
    pub(super) parts: Parts,
}

/// A record, as read from the region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Record {
    pub(super) block: u64,
    pub(super) lo: u64,
    pub(super) hi: u64,
}

/// A copy a change makes: block `block`'s content now, recorded for the
/// epochs from `lo` up to the open one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Planned {
    pub(super) block: u64,
    pub(super) lo: u64,
}

/// How a part of a change went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    /// Every block of it is copied where a cut needs it, and is in the open
    /// map.
    Done,
    /// Nothing was done: a block needs a copy, and with those before it in
    /// the part every slot under the bound is in use. The oldest cut has to
    /// go.
    AtBound,
    /// The copy of this block could not be made. What is before it is done.
    /// The cuts that need it have to go, and then its bit is to be set.
    Failed(u64),
}

// ---- the held cuts ----

impl<R: Region> CutState<R> {
    /// The held cut in `entry`, if there is one.
    pub(super) fn held_at(&self, entry: usize) -> (held: Option<Held>)
        requires self.laid_out(), entry < HELD,
        ensures match held {
            Some(held) => held.is_cut(self.region_in(self.words())) && held.entry == entry,
            None => !self.region_in(self.words()).held(entry as int),
        },
    {
        let base = cut_base(entry);
        let number = self.load(base);
        if number == 0 || number > self.count() {
            return None;
        }
        let map = self.load(base + 1);
        Some(Held { number, lo: map >> LO_SHIFT, phase: Phase::of(self.load(base + 2)), entry, parts: Parts::of(map) })
    }

    /// The held cuts, oldest first.
    pub(super) fn holds(&self) -> (held: Vec<Held>)
        requires self.laid_out(),
        ensures lists_cuts(held@, self.region_in(self.words())), held.len() <= HELD,
    {
        let ghost r = self.region_in(self.words());
        let mut held: Vec<Held> = Vec::with_capacity(HELD);
        let mut entry: usize = 0;
        while entry < HELD
            invariant self.laid_out(), r == self.region_in(self.words()), entry <= HELD, held.len() <= entry, lists_below(held@, r, entry as int),
            decreases HELD - entry,
        {
            if let Some(cut) = self.held_at(entry) {
                let mut at = held.len();
                while at > 0 && held[at - 1].number > cut.number
                    invariant at <= held.len(), forall|j: int| at <= j < held.len() ==> (#[trigger] held[j]).number > cut.number,
                    ensures at > 0 ==> held[at - 1].number <= cut.number,
                    decreases at,
                {
                    at -= 1;
                }
                proof { cut_listed(held@, r, at as int, cut); }
                held.insert(at, cut);
            }
            entry += 1;
        }
        held
    }

    // ---- what a held cut reads ----

    /// Whether `block` is in the map that `parts` make up.
    pub(super) fn in_parts(&self, parts: Parts, block: u64) -> (is_in: bool)
        requires self.laid_out(), parts.first < MAPS, parts.also matches Some(also) ==> also < MAPS,
        ensures is_in == self.region_in(self.words()).in_parts(parts.first as int,
            match parts.also { Some(also) => Some(also as int), None => None }, block as int),
    {
        proof { use_type_invariant(&self.maps.0); maps_fit(self); }
        let maps = &self.maps.0;
        maps.contains(&self.region, parts.first, block) || match parts.also {
            Some(also) => maps.contains(&self.region, also, block),
            None => false,
        }
    }

    /// Whether the whole volume counts as changed in `cut`'s epochs.
    pub(super) fn is_whole(&self, cut: &Held) -> (whole: bool)
        requires self.laid_out(),
        ensures whole == (cut.lo < self.region_in(self.words()).whole <= cut.number),
    {
        let whole = self.whole();
        cut.lo < whole && whole <= cut.number
    }

    /// Whether `cut` holds every block of the volume, and not only those
    /// of its map: it counts the whole volume, and the state is not a
    /// `cache` volume's, whose such cut holds the present blocks its map
    /// was given (M3.1c).
    pub(super) fn counts_every_block(&self, cut: &Held) -> (every: bool)
        requires self.laid_out(),
        ensures every == (!self.is_cache() && cut.lo < self.region_in(self.words()).whole <= cut.number),
    {
        !self.present_only && self.is_whole(cut)
    }

    /// What the hole set is.
    pub(super) fn holes(&self) -> (holes: Holes)
        requires self.laid_out(),
        ensures match self.region_in(self.words()).holes {
            theorem::Holes::None => holes is None,
            theorem::Holes::Held(_) => holes is Held,
            theorem::Holes::Dropped => holes is Dropped,
        },
    {
        match self.holes_base {
            Some(base) => Holes::of(self.load(base)),
            None => Holes::None,
        }
    }

    /// Whether `block` lay in a hole chunk of the image when the state
    /// began, while the set holds.
    pub(super) fn in_hole(&self, block: u64) -> (is_in: bool)
        requires self.laid_out(),
        ensures is_in == self.region_in(self.words()).in_hole(block as int),
    {
        let Some(base) = self.holes_base else {
            return false;
        };
        if block >= self.blocks || !matches!(self.holes(), Holes::Held) {
            return false;
        }
        let chunk = block / HOLE_BLOCKS;
        let word = self.load(base + HOLE_HEADER + (chunk / 64) as usize);
        proof {
            let k = (chunk % 64) as u64;
            assert((word >> k) & 1 == 1 <==> word & (1u64 << k) != 0) by (bit_vector) requires k < 64;
            assert(self.words().subrange(base + 2, base + 2 + set_words_of(self.blocks as int))[chunk as int / 64] == word);
        }
        (word >> (chunk % 64)) & 1 == 1
    }

    /// Whether `cut` reads `block` as zeros where its map does not hold it:
    /// it holds every block of the volume from the state's beginning (its
    /// `lo` is 0), and the block lay in a hole then. A cut whose `lo` is not
    /// 0 reads the blocks outside its map from the image it is uploaded
    /// onto, or from the image, and never so.
    pub(super) fn hole_of(&self, cut: &Held, block: u64) -> (hole: bool)
        requires self.laid_out(), cut.is_cut(self.region_in(self.words())),
        ensures hole == self.seen(self.words()).hole_of(cut.entry as int, block as int),
    {
        cut.lo == 0 && self.counts_every_block(cut) && self.in_hole(block)
    }

    /// Whether `held` reads `block`'s content: its map holds the block,
    /// or the whole volume counts as changed in its epochs and the
    /// block is no hole it reads as zeros.
    pub(super) fn reads_content(&self, held: &Held, block: u64) -> (reads: bool)
        requires self.laid_out(), held.is_cut(self.region_in(self.words())), self.region_in(self.words()).shape(),
        ensures reads == self.seen(self.words()).reads(held.entry as int, block as int),
    {
        proof { assert(self.region_in(self.words()).entry_right(held.entry as int)); }
        self.in_parts(held.parts, block) || (self.counts_every_block(held) && !self.hole_of(held, block))
    }

    // ---- the records ----

    /// The record in slot `index`, if there is one.
    pub(super) fn record(&self, index: usize) -> (record: Option<Record>)
        requires self.laid_out(), index < self.capacity,
        ensures ({
            let there = self.region_in(self.words()).records[index as int];
            match record {
                Some(record) => there.block == Some(record.block as int) && record.lo == there.lo && record.hi == there.hi,
                None => there.block is None,
            }
        }),
    {
        let base = self.record_base(index);
        let block = self.load(base);
        if block == 0 {
            return None;
        }
        let epochs = self.load(base + 1);
        Some(Record { block: block - 1, lo: epochs & 0xffff_ffff, hi: epochs >> 32 })
    }

    /// Make the index in memory from the region: where the records are, and
    /// which slots are free, the lowest first to be taken.
    pub(super) fn index(&mut self)
        requires old(self).laid_out(),
        ensures final(self).laid_out(), final(self).indexed(), final(self).words() == old(self).words(), final(self).as_it_was(old(self)),
            final(self).over_region() == old(self).over_region(),
    {
        let mut by_block = Index::new(self.capacity, self.load(at::STATE_ID));
        let ghost (blocks, v) = (self.blocks as int, self.words());
        let mut slot: usize = 0;
        while slot < self.capacity
            invariant
                self.laid_out(), slot <= self.capacity, by_block.wf(), by_block@.len() == self.capacity,
                blocks == self.blocks, v == self.words(),
                forall|i: int| slot <= i < self.capacity ==> #[trigger] by_block@[i] is None,
                forall|i: int| 0 <= i < slot ==> (#[trigger] by_block@[i] is None <==> v[record_at(blocks, i)] == 0),
                forall|i: int| 0 <= i < slot ==>
                    (#[trigger] by_block@[i] matches Some(block) ==> v[record_at(blocks, i)] == block + 1),
            decreases self.capacity - slot,
        {
            if let Some(record) = self.record(slot) {
                by_block.add(slot, record.block);
            }
            slot += 1;
        }
        let mut free: Vec<usize> = Vec::with_capacity(self.capacity);
        while slot > 0
            invariant
                slot <= self.capacity == by_block@.len(), by_block.wf(), free@.no_duplicates(),
                forall|j: int| 0 <= j < free.len() ==> slot <= #[trigger] free[j] < self.capacity && by_block@[free[j] as int] is None,
                forall|i: int| slot <= i < self.capacity && #[trigger] by_block@[i] is None ==> free@.contains(i as usize),
            decreases slot,
        {
            slot -= 1;
            let ghost before = free@;
            if !by_block.is_used(slot) {
                free.push(slot);
            }
            proof {
                assert(by_block@[slot as int] is None ==> free@[free@.len() - 1] == slot);
                assert forall|i: int| slot <= i < self.capacity && #[trigger] by_block@[i] is None implies free@.contains(i as usize) by {
                    if i != slot {
                        let j = choose|j: int| 0 <= j < before.len() && before[j] == i as usize;
                        assert(free@[j] == i as usize);
                    }
                }
            }
        }
        self.by_block = by_block;
        self.free_records = free;
    }

    /// Whether a held cut reads `record`: one whose number lies in its
    /// epochs and whose map holds its block.
    fn needed(&self, record: &Record, holds: &[Held], Ghost(index): Ghost<int>) -> (needed: bool)
        requires
            self.laid_out(), self.region_in(self.words()).shape(), lists_cuts(holds@, self.region_in(self.words())),
            0 <= index < self.capacity,
            ({
                let there = self.region_in(self.words()).records[index];
                there.block == Some(record.block as int) && record.lo == there.lo && record.hi == there.hi
            }),
        ensures needed == self.seen(self.words()).needed(index, self.is_cache()),
    {
        let ghost (s, r) = (self.seen(self.words()), self.region_in(self.words()));
        let mut j: usize = 0;
        while j < holds.len()
            invariant
                self.laid_out(), r == self.region_in(self.words()), s == self.seen(self.words()), r.shape(), lists_cuts(holds@, r), j <= holds.len(),
                0 <= index < self.capacity, r.records[index].block == Some(record.block as int),
                record.lo == r.records[index].lo, record.hi == r.records[index].hi,
                forall|i: int| 0 <= i < j ==> !(record.lo <= (#[trigger] holds[i]).number < record.hi
                    && s.reads(holds[i].entry as int, record.block as int)),
            decreases holds.len() - j,
        {
            let held = &holds[j];
            if record.lo <= held.number && held.number < record.hi && self.reads_content(held, record.block) {
                proof {
                    let i = held.entry as int;
                    assert(r.held(i) && r.records_for(index, record.block as int, r.cuts[i].number) && s.reads(i, record.block as int));
                }
                return true;
            }
            j += 1;
        }
        false
    }

    /// Free the records no held cut needs, by one store each. From the last
    /// slot down, so that the lowest free ones are taken first.
    pub(super) fn free_unneeded(&mut self)
        requires
            old(self).ready(),
            forall|v: Seq<u64>, reached: spec_fn(int) -> nat| #[trigger] old(self).freeing(old(self).words(), v, reached)
                ==> (old(self).over_region().rule())(v),
        ensures
            final(self).ready(), final(self).as_it_was(old(self)), final(self).beside_same(old(self)),
            old(self).freeing(old(self).words(), final(self).words(), done()),
    {
        let holds = self.holds();
        let ghost (first, v0) = (*self, self.words());
        let mut i: usize = self.capacity / 64 + if self.capacity.is_multiple_of(64) { 0 } else { 1 };
        proof { self.nothing_freed(64 * i); }
        while i > 0
            invariant
                self.ready(), self.as_it_was(old(self)), self.beside_same(old(self)),
                first == *old(self), first.ready(), v0 == first.words(), lists_cuts(holds@, first.region_in(v0)),
                64 * i < self.capacity + 64,
                forall|v: Seq<u64>, reached: spec_fn(int) -> nat| #[trigger] first.freeing(v0, v, reached)
                    ==> (first.over_region().rule())(v),
                first.freeing(v0, self.words(), from_on(64 * i)),
            decreases i,
        {
            i -= 1;
            let used = self.by_block.used_in(i);
            let mut k: usize = 64;
            while k > 0 && used << (64 - k) != 0
                invariant
                    self.ready(), self.as_it_was(old(self)), self.beside_same(old(self)),
                    first == *old(self), first.ready(), v0 == first.words(), lists_cuts(holds@, first.region_in(v0)),
                    64 * i < self.capacity, k <= 64,
                    forall|v: Seq<u64>, reached: spec_fn(int) -> nat| #[trigger] first.freeing(v0, v, reached)
                        ==> (first.over_region().rule())(v),
                    first.freeing(v0, self.words(), from_on(64 * i + k)),
                    forall|slot: int| 64 * i <= slot < 64 * i + k && slot < self.capacity
                        ==> bit(used, slot - 64 * i) == #[trigger] self.by_block@[slot] is Some,
                ensures k > 0 ==> used << (64 - k) == 0,
                decreases k,
            {
                k -= 1;
                proof { bit_there(used, k as u64); }
                if (used >> k) & 1 == 1 && 64 * i + k < self.capacity {
                    self.free_if_unneeded(64 * i + k, &holds, Ghost(first));
                } else {
                    proof { first.none_freed(self, 64 * i + k, 64 * i + k + 1); }
                }
            }
            proof {
                if k > 0 { none_there(used, k as u64); }
                first.none_freed(self, 64 * i, 64 * i + k);
            }
        }
        proof { all_freed(first.seen(v0)); }
    }

    /// Free the record in `slot`, unless a held cut needs it: a step of
    /// [`CutState::free_unneeded`], which began with `first`.
    fn free_if_unneeded(&mut self, slot: usize, holds: &[Held], Ghost(first): Ghost<Self>)
        requires
            old(self).ready(), old(self).as_it_was(&first), first.ready(), slot < old(self).capacity,
            old(self).by_block@[slot as int] is Some, lists_cuts(holds@, first.region_in(first.words())),
            old(self).over_region().rule() == first.over_region().rule(),
            forall|v: Seq<u64>, reached: spec_fn(int) -> nat| #[trigger] first.freeing(first.words(), v, reached)
                ==> (first.over_region().rule())(v),
            first.freeing(first.words(), old(self).words(), from_on(slot + 1)),
        ensures
            final(self).ready(), final(self).as_it_was(&first), final(self).beside_same(old(self)),
            first.freeing(first.words(), final(self).words(), from_on(slot as int)),
            forall|i: int| 0 <= i < final(self).capacity && i != slot ==> #[trigger] final(self).by_block@[i] == old(self).by_block@[i],
    {
        let ghost v = self.words();
        let Some(record) = self.record(slot) else {
            return;
        };
        proof { lists_alike(holds@, first.region_in(first.words()), self.region_in(v)); }
        if self.needed(&record, holds, Ghost(slot as int)) {
            proof { first.kept(self, slot as int); }
            return;
        }
        proof { first.freed(self, slot as int); }
        self.free_record(slot, record.block);
    }

    /// The record of `block` in `slot` is none any more: one store, of the
    /// word with the block.
    pub(super) fn free_record(&mut self, slot: usize, block: u64)
        requires
            old(self).ready(), slot < old(self).capacity, old(self).by_block@[slot as int] == Some(block),
            (old(self).over_region().rule())(old(self).words().update(record_at(old(self).blocks as int, slot as int), 0)),
        ensures
            final(self).ready(), final(self).as_it_was(old(self)), final(self).beside_same(old(self)),
            final(self).words() == old(self).words().update(record_at(old(self).blocks as int, slot as int), 0),
            final(self).by_block@ == old(self).by_block@.update(slot as int, None),
    {
        let base = self.record_base(slot);
        self.region.store(base, 0);
        self.by_block.remove(slot, block);
        let ghost (records, free) = (self.by_block@, self.free_records@);
        self.free_records.push(slot);
        proof {
            old(self).record_changed(self.words(), slot as int);
            old(self).still_shaped(self.words());
            slot_freed(old(self).by_block@, free, slot);
        }
    }

    // ---- a record of a block ----

    /// The slot of a record that holds `block` for the cut with this
    /// number, if there is one.
    pub(super) fn record_for(&self, block: u64, number: u64) -> (slot: Option<usize>)
        requires self.laid_out(), self.indexed(),
        ensures match slot {
            Some(slot) => self.region_in(self.words()).records_for(slot as int, block as int, number as nat),
            None => forall|k: int| !#[trigger] self.region_in(self.words()).records_for(k, block as int, number as nat),
        },
    {
        let ghost (r, chain) = (self.region_in(self.words()), self.by_block.chain(block));
        let ghost mut i: int = 0;
        proof { self.by_block.walk_finds(block); }
        let mut at = self.by_block.first(block);
        while at != 0
            invariant
                self.laid_out(), self.indexed(), r == self.region_in(self.words()), chain == self.by_block.chain(block),
                0 <= i <= chain.len(), at == link(chain, i),
                forall|j: int| 0 <= j < chain.len() ==> 0 <= #[trigger] chain[j] < self.capacity,
                forall|j: int| 0 <= j < i ==> !r.records_for(#[trigger] chain[j], block as int, number as nat),
            decreases chain.len() - i,
        {
            let slot = at - 1;
            if let Some(record) = self.record(slot) {
                if record.block == block && record.lo <= number && number < record.hi {
                    return Some(slot);
                }
            }
            at = self.by_block.after(slot, Ghost(block), Ghost(i));
            proof { i = i + 1; }
        }
        proof {
            assert forall|k: int| !#[trigger] r.records_for(k, block as int, number as nat) by {
                if r.records_for(k, block as int, number as nat) {
                    assert(self.by_block@[k] == Some(block));
                    let j = choose|j: int| 0 <= j < chain.len() && chain[j] == k;
                    assert(!r.records_for(chain[j], block as int, number as nat));
                }
            }
        }
        None
    }

    /// Whether `block` has a record up to the open epoch, `epoch`: this
    /// change, begun by an instance that died before the block's bit, or by
    /// this one, has its copy already.
    fn recorded(&self, block: u64, epoch: u64) -> (recorded: bool)
        requires self.laid_out(), self.indexed(),
        ensures recorded == has_copy(self.region_in(self.words()), block as int, epoch as nat),
    {
        let ghost (r, chain) = (self.region_in(self.words()), self.by_block.chain(block));
        let ghost mut i: int = 0;
        proof { self.by_block.walk_finds(block); }
        let mut at = self.by_block.first(block);
        while at != 0
            invariant
                self.laid_out(), self.indexed(), r == self.region_in(self.words()), chain == self.by_block.chain(block),
                0 <= i <= chain.len(), at == link(chain, i),
                forall|j: int| 0 <= j < chain.len() ==> 0 <= #[trigger] chain[j] < self.capacity,
                forall|j: int| 0 <= j < i ==> !((#[trigger] r.records[chain[j]]).block == Some(block as int) && r.records[chain[j]].hi == epoch),
            decreases chain.len() - i,
        {
            let slot = at - 1;
            if let Some(record) = self.record(slot) {
                if record.block == block && record.hi == epoch {
                    proof { assert(r.records[slot as int].block == Some(block as int)); }
                    return true;
                }
            }
            at = self.by_block.after(slot, Ghost(block), Ghost(i));
            proof { i = i + 1; }
        }
        proof {
            if has_copy(r, block as int, epoch as nat) {
                let k = choose|k: int| 0 <= k < r.records.len() && (#[trigger] r.records[k]).block == Some(block as int) && r.records[k].hi == epoch;
                assert(self.by_block@[k] == Some(block));
                let j = choose|j: int| 0 <= j < chain.len() && chain[j] == k;
                assert(r.records[chain[j]] == r.records[k]);
            }
        }
        false
    }

    // ---- the plan ----

    /// The `lo` of a record of the block's content now, if a held cut
    /// reads that content: the newest held cut whose map holds the block
    /// wrote it after its own `lo`; with none, it dates from before
    /// every held cut, and a held cut reads it only if the whole volume
    /// counts as changed in its epochs, and the block is not a hole
    /// that the cut reads as zeros (M2.4e).
    fn wanted(&self, holds: &[Held], block: u64) -> (lo: Option<u64>)
        requires self.ready(), lists_cuts(holds@, self.region_in(self.words())),
        ensures
            match lo { Some(lo) => Some(lo as nat), None => None } == self.seen(self.words()).wanted(block as int, 0),
            lo matches Some(lo) ==> lo <= 0xffff_ffff,
    {
        let ghost (s, r) = (self.seen(self.words()), self.region_in(self.words()));
        let mut j = holds.len();
        while j > 0
            invariant
                self.ready(), r == self.region_in(self.words()), s == self.seen(self.words()), lists_cuts(holds@, r), j <= holds.len(),
                forall|i: int| j <= i < holds.len() ==> !r.in_cut((#[trigger] holds[i]).entry as int, block as int),
            decreases j,
        {
            j -= 1;
            proof { assert(r.entry_right(holds[j as int].entry as int)); }
            if self.in_parts(holds[j].parts, block) {
                proof { newest_wants(s, holds@, j as int, block as int); }
                return Some(holds[j].lo + 1);
            }
        }
        while j < holds.len()
            invariant
                self.ready(), r == self.region_in(self.words()), s == self.seen(self.words()), lists_cuts(holds@, r), j <= holds.len(),
                forall|i: int| 0 <= i < holds.len() ==> !r.in_cut((#[trigger] holds[i]).entry as int, block as int),
                forall|i: int| 0 <= i < j ==> !s.reads((#[trigger] holds[i]).entry as int, block as int),
            decreases holds.len() - j,
        {
            if self.reads_content(&holds[j], block) {
                proof { some_wants(s, holds@, j as int, block as int); }
                return Some(0);
            }
            j += 1;
        }
        proof { none_wants(s, holds@, block as int); }
        None
    }

    /// The copies that the blocks from `from` to `to` need, in the order of
    /// the blocks. A block in the open map changed already since the newest
    /// cut's instant, and no cut reads what it holds now. One with a record
    /// made for this change, by an instance that died before the block's
    /// bit, needs none either. `None` where the slots left under the bound
    /// are too few.
    fn plan(&self, from: u64, to: u64) -> (copies: Option<Vec<Planned>>)
        requires self.ready(), from <= to,
        ensures match copies {
            Some(copies) => plans(self.seen(self.words()), copies@, from as int, to as int, to as int)
                && (copies.len() > 0 ==> copies.len() <= self.room()),
            None => exists|blocks: Seq<int>| self.crowded(from as int, to as int, blocks),
        },
    {
        let mut copies: Vec<Planned> = Vec::new();
        let holds = self.holds();
        let ghost s = self.seen(self.words());
        if holds.is_empty() {
            // No cut is held, so none reads anything.
            proof { none_planned(s, holds@); }
            return Some(copies);
        }
        let (open, epoch) = (self.open(), self.epoch());
        let slots = (self.bound / BLOCK_SIZE) as usize;
        let slots = if slots < self.capacity { slots } else { self.capacity };
        proof { free_fit(self.by_block@, self.free_records@); }
        let used = self.capacity - self.free_records.len();
        let mut block = from;
        while block < to
            invariant
                self.ready(), s == self.seen(self.words()), lists_cuts(holds@, s.region), from <= block <= to,
                open.first == s.region.open, s.region.also == match open.also { Some(also) => Some(also as int), None => None },
                open.first < MAPS, open.also matches Some(also) ==> also < MAPS,
                epoch == s.region.count + 1, used == self.capacity - self.free_records.len(), slots - used == self.room(),
                plans(s, copies@, from as int, to as int, block as int), copies.len() > 0 ==> copies.len() <= slots - used,
            decreases to - block,
        {
            let lo = if self.in_parts(open, block) || self.recorded(block, epoch) { None } else { self.wanted(&holds, block) };
            match lo {
                None => proof { plan_grows(s, copies@, from as int, to as int, block, None); },
                Some(lo) => {
                    let copy = Planned { block, lo };
                    proof { plan_grows(s, copies@, from as int, to as int, block, Some(copy)); }
                    copies.push(copy);
                    if used >= slots || copies.len() > slots - used {
                        proof { too_many(self, copies@, from as int, to as int); }
                        return None;
                    }
                },
            }
            block += 1;
        }
        Some(copies)
    }

    /// Put the free slots that are taken next, `count` of them, in order,
    /// the lowest last: the copies get their slots in the order of their
    /// blocks. So consecutive blocks go to consecutive slots where the free
    /// slots allow it, and are copied in one run. They are nearly in order
    /// most of the time.
    fn order_free(&mut self, count: usize)
        requires old(self).ready(), count <= old(self).free_records.len(),
        ensures
            final(self).ready(), final(self).as_it_was(old(self)), final(self).over_region() == old(self).over_region(),
            final(self).by_block == old(self).by_block, final(self).free_records.len() == old(self).free_records.len(),
            falls(final(self).free_records@, final(self).free_records.len() - count, final(self).free_records.len() as int,
                final(self).free_records.len() as int),
    {
        let end = self.free_records.len();
        let mut i = end - count;
        let start = i;
        while i < end
            invariant
                self.ready(), self.as_it_was(old(self)), self.over_region() == old(self).over_region(), self.by_block == old(self).by_block,
                self.free_records.len() == old(self).free_records.len() == end, start <= i <= end,
                start == end - count, falls(self.free_records@, start as int, i as int, i as int),
            decreases end - i,
        {
            let mut j = i;
            while j > start && self.free_records[j - 1] < self.free_records[j]
                invariant
                    self.ready(), self.as_it_was(old(self)), self.over_region() == old(self).over_region(), self.by_block == old(self).by_block,
                    self.free_records.len() == old(self).free_records.len() == end, start <= j <= i < end,
                    falls(self.free_records@, start as int, i + 1, j as int),
                ensures start <= j <= i, j == start || self.free_records[j - 1] >= self.free_records[j as int],
                decreases j,
            {
                let (a, b) = (self.free_records[j - 1], self.free_records[j]);
                proof {
                    swapped(self.by_block@, self.free_records@, j - 1);
                    falls_on(self.free_records@, start as int, i + 1, j as int);
                }
                self.free_records.set(j - 1, b);
                self.free_records.set(j, a);
                j -= 1;
            }
            proof { falls_all(self.free_records@, start as int, i + 1, j as int); }
            i += 1;
        }
    }

    // ---- the records and the bits ----

    /// The free slot that is taken next has the record of `block` now, for
    /// the epochs that `epochs` packs. They are stored before the block,
    /// which makes it a record.
    fn make_record(&mut self, slot: usize, block: u64, epochs: u64)
        requires
            old(self).ready(), old(self).free_records.len() > 0, slot == old(self).free_records@.last(), block < old(self).blocks,
            ({
                let base = record_at(old(self).blocks as int, slot as int);
                let v1 = old(self).words().update(base + 1, epochs);
                let v2 = v1.update(base, (block + 1) as u64);
                &&& (old(self).over_region().rule())(v1) && (old(self).over_region().rule())(v2)
                &&& old(self).region_in(v2) == (theorem::Region { records: old(self).region_in(v2).records, ..old(self).region_in(old(self).words()) })
            }),
        ensures
            final(self).ready(), final(self).as_it_was(old(self)), final(self).beside_same(old(self)),
            final(self).words() == old(self).words().update(record_at(old(self).blocks as int, slot as int) + 1, epochs)
                .update(record_at(old(self).blocks as int, slot as int), (block + 1) as u64),
            final(self).free_records@ == old(self).free_records@.drop_last(),
    {
        let base = self.record_base(slot);
        self.region.store(base + 1, epochs);
        self.region.store(base, block + 1);
        let _ = self.free_records.pop();
        self.by_block.add(slot, block);
        proof {
            old(self).still_shaped(self.words());
            slot_taken(old(self).by_block@, old(self).free_records@, block);
        }
    }

    /// Record the first `made` of `copies`: each takes the free slot that
    /// its copy lies in.
    fn record_copies(&mut self, copies: &[Planned], made: usize, Ghost(from): Ghost<int>, Ghost(to): Ghost<int>, Ghost(fail): Ghost<int>)
        requires
            old(self).ready(), plans(old(self).seen(old(self).words()), copies@, from, to, to), copies.len() <= old(self).free_records.len(),
            made <= copies.len(), from <= fail <= to <= old(self).blocks, fail == if made < copies.len() { copies[made as int].block as int } else { to },
            forall|v: Seq<u64>, reached: spec_fn(int) -> nat|
                #[trigger] old(self).recording(copies@, old(self).words(), from, to, v, fail, reached) ==> (old(self).over_region().rule())(v),
        ensures
            final(self).ready(), final(self).as_it_was(old(self)), final(self).beside_same(old(self)),
            old(self).recording(copies@, old(self).words(), from, to, final(self).words(), fail, done()),
            final(self).free_records.len() == old(self).free_records.len() - made,
    {
        hide(CutState::recording);
        hide(CutState::recorded_to);
        hide(CutState::framed);
        let epoch = self.epoch();
        let ghost (first, v0) = (*self, self.words());
        let mut i: usize = 0;
        proof { first.none_recorded(copies@, from, to, fail); }
        while i < made
            invariant
                i <= made, made <= copies.len(), copies.len() <= first.free_records.len(), from <= fail <= to <= first.blocks,
                fail == if made < copies.len() { copies[made as int].block as int } else { to },
                first == *old(self), first.ready(), v0 == first.words(), plans(first.seen(v0), copies@, from, to, to),
                epoch == first.region_in(v0).count + 1,
                self.ready(), self.as_it_was(&first), self.beside_same(&first),
                self.free_records@ == first.free_records@.take(first.free_records.len() - i),
                forall|v: Seq<u64>, reached: spec_fn(int) -> nat|
                    #[trigger] first.recording(copies@, v0, from, to, v, fail, reached) ==> (first.over_region().rule())(v),
                first.recording(copies@, v0, from, to, self.words(), fail, first.recorded_to(copies@, i as int, 0)),
            decreases made - i,
        {
            let (block, lo) = (copies[i].block, copies[i].lo);
            let slot = self.free_records[self.free_records.len() - 1];
            proof { first.record_stores(self, copies@, from, to, fail, i as int, lo | (epoch << 32)); }
            self.make_record(slot, block, lo | (epoch << 32));
            proof { assert(self.free_records@ =~= first.free_records@.take(first.free_records.len() - i - 1)); }
            i += 1;
        }
        proof { first.all_recorded(copies@, from, to, fail, made as int); }
    }

    /// Set the bit of each block from `from` to `to` that is not in the
    /// open map, in its first part.
    pub(super) fn set_bits(&mut self, from: u64, to: u64)
        requires
            old(self).ready(), to <= old(self).blocks,
            forall|v: Seq<u64>, reached: spec_fn(int) -> nat| #[trigger] old(self).setting(old(self).words(), v, from as int, to as int, reached)
                ==> (old(self).over_region().rule())(v),
        ensures
            final(self).ready(), final(self).as_it_was(old(self)), final(self).beside_same(old(self)),
            old(self).setting(old(self).words(), final(self).words(), from as int, to as int, done()),
            final(self).free_records == old(self).free_records, final(self).by_block == old(self).by_block,
    {
        let open = self.open();
        let ghost (first, v0) = (*self, self.words());
        proof { first.none_set(from as int, to as int); }
        let mut block = from;
        while block < to
            invariant
                first == *old(self), first.ready(), v0 == first.words(), from <= block, block <= to || block == from, to <= first.blocks,
                open.first == first.region_in(v0).open, first.region_in(v0).also == match open.also { Some(also) => Some(also as int), None => None },
                open.first < MAPS, open.also matches Some(also) ==> also < MAPS,
                self.ready(), self.as_it_was(&first), self.beside_same(&first),
                self.free_records == first.free_records, self.by_block == first.by_block,
                forall|v: Seq<u64>, reached: spec_fn(int) -> nat| #[trigger] first.setting(v0, v, from as int, to as int, reached)
                    ==> (first.over_region().rule())(v),
                first.setting(v0, self.words(), from as int, to as int, below(block as int)),
            decreases to - block,
        {
            if !self.in_parts(open, block) {
                let ghost before = *self;
                proof { maps_fit(self); first.bit_stores(self, from as int, to as int, block as int); }
                self.maps.0.insert(&mut self.region, open.first, block);
                proof { first.bit_stored(&before, self, from as int, to as int, block as int); }
            } else {
                proof { first.bit_skipped(self, from as int, to as int, block as int); }
            }
            block += 1;
        }
        proof { first.all_set(self, from as int, to as int, block as int); }
    }
}

// ---- the copies, and a part of a change ----

impl<R: Region> CutState<R> {
    /// The length of the run that begins with copy `at`: how many copies
    /// from there on are consecutive in block and in slot, all of them.
    fn run(&self, copies: &[Planned], at: usize) -> (n: usize)
        requires at < copies.len() <= self.free_records.len(), rises(copies@),
        ensures
            is_run(copies@, self.free_records@, at as int, n as int),
            at + n < copies.len() ==> !joined(copies@, self.free_records@, at + n - 1),
    {
        let free = self.free_records.len();
        let (block, slot) = (copies[at].block, self.free_records[free - 1 - at]);
        let mut n: usize = 1;
        while at + n < copies.len() && copies[at + n].block - block == n as u64 && self.free_records[free - 1 - at - n] >= slot
            && self.free_records[free - 1 - at - n] - slot == n
            invariant
                is_run(copies@, self.free_records@, at as int, n as int), rises(copies@), free == self.free_records.len(),
                block == copies[at as int].block, slot == self.free_records[free - 1 - at],
            decreases copies.len() - n,
        {
            n += 1;
        }
        n
    }

    /// Make the copies, each into the free slot that it takes, a run at a
    /// time: a run is consecutive in block and in slot, and is one read of
    /// the image and one write of the copies file. At the first that fails,
    /// stop: nothing after it is read or written. How many copies are made
    /// whole: those before the run that failed.
    fn make_copies<Io: ?Sized>(&mut self, copies: &[Planned], io: &mut Io) -> (made: usize) where R: Medium<Io>
        requires
            old(self).ready(), copies.len() <= old(self).free_records.len(), rises(copies@),
            forall|now: spec_fn(int) -> Content| #[trigger] only_taken(old(self).free_records@, copies.len() as int, old(self).files().copies, now)
                ==> (old(self).over_region().rest().allows)(Files { copies: now, ..old(self).files() }, old(self).words()),
        ensures
            made <= copies.len(), final(self).ready(), final(self).words() == old(self).words(),
            final(self).same_but_files(old(self)),
            only_taken(old(self).free_records@, copies.len() as int, old(self).files().copies, final(self).files().copies),
            made_whole(copies@, old(self).free_records@, made as int, final(self).files()),
            R::calls(old(io)).is_prefix_of(R::calls(final(io))),
            if made < copies.len() {
                stopped_at(blocks_of(copies@), slots_of(copies@, old(self).free_records@), more(R::calls(old(io)), R::calls(final(io))),
                    copies[made as int].block as int)
            } else {
                called_for(copies@, old(self).free_records@, made as int, more(R::calls(old(io)), R::calls(final(io))))
            },
    {
        let ghost (first, f0, earlier) = (*self, self.files(), R::calls(io));
        let ghost mut calls: Seq<Call> = Seq::empty();
        let free = self.free_records.len();
        let mut at: usize = 0;
        while at < copies.len()
            invariant
                first == *old(self), f0 == first.files(), free == first.free_records.len(), first.ready(),
                copies.len() <= free, at <= copies.len(), rises(copies@),
                forall|now: spec_fn(int) -> Content| #[trigger] only_taken(first.free_records@, copies.len() as int, f0.copies, now)
                    ==> (first.over_region().rest().allows)(Files { copies: now, ..f0 }, first.words()),
                self.ready(), self.words() == first.words(), self.same_but_files(&first),
                only_taken(first.free_records@, copies.len() as int, f0.copies, self.files().copies),
                made_whole(copies@, first.free_records@, at as int, self.files()),
                earlier == R::calls(old(io)), R::calls(io) =~= earlier + calls, called_for(copies@, first.free_records@, at as int, calls),
            decreases copies.len() - at,
        {
            let (block, slot) = (copies[at].block, self.free_records[free - 1 - at]);
            let n = self.run(copies, at);
            proof {
                assert(more(earlier, R::calls(io)) =~= calls);
                slot_is(copies@, first.free_records@, at as int);
                called_up_to(copies@, first.free_records@, at as int, calls, block as int);
            }
            // A slot past the copies file's reach: no copy.
            if slot > u32::MAX as usize {
                return at;
            }
            let mut buf = self.region.buf(n);
            let ok = self.region.read_image(io, block, &mut buf);
            let ghost read = Call { write: false, first: block as int, count: n as int, ok };
            proof {
                run_called(copies@, first.free_records@, at as int, n as int, calls, read, Call { write: true, first: slot as int, ..read });
                assert(more(earlier, R::calls(io)) =~= calls.push(read));
            }
            if !ok {
                return at;
            }
            let ghost before = *self;
            proof { run_taken(first.free_records@, copies.len() as int, f0.copies, before.files().copies, at as int, n as int, slot as int); }
            let ok = self.region.write_copies(io, slot as u32, &buf);
            proof { run_made(copies@, first.free_records@, at as int, n as int, before.files(), self.files(), R::holds(&buf), ok); }
            proof {
                let write = Call { write: true, first: slot as int, count: n as int, ok };
                run_called(copies@, first.free_records@, at as int, n as int, calls, read, write);
                calls = calls.push(read).push(write);
                assert(more(earlier, R::calls(io)) =~= calls);
            }
            if !ok {
                return at;
            }
            at += n;
        }
        proof { assert(more(earlier, R::calls(io)) =~= calls); }
        at
    }

    /// A part of a change, of blocks `from..to`: plan, copy, record, bits.
    /// The caller goes on by what it returns ([`Step`]).
    pub(super) fn change_part<Io: ?Sized>(&mut self, from: u64, to: u64, io: &mut Io) -> (step: Step) where R: Medium<Io>
        requires
            old(self).ready(), from <= to <= old(self).blocks,
            forall|v: Seq<u64>, f: Files, fail: int, slot: spec_fn(int) -> int, reached: spec_fn(int) -> nat|
                #[trigger] old(self).changing(old(self).words(), old(self).files(), from as int, to as int, v, f, fail, slot, reached)
                    ==> (old(self).over_region().rest().allows)(f, v),
        ensures
            final(self).ready(), R::calls(old(io)).is_prefix_of(R::calls(final(io))), step is AtBound || old(self).fits(from as int, to as int),
            match step {
                Step::AtBound => *final(self) == *old(self)
                    && R::calls(final(io)) == R::calls(old(io))
                    && exists|blocks: Seq<int>| old(self).crowded(from as int, to as int, blocks),
                Step::Done => final(self).went_on(old(self), from as int, to as int, to as int, more(R::calls(old(io)), R::calls(final(io)))),
                Step::Failed(block) => final(self).went_on(old(self), from as int, to as int, block as int, more(R::calls(old(io)), R::calls(final(io))))
                    && old(self).seen(old(self).words()).planned(from as int, to as int, block as int),
            },
    {
        let Some(copies) = self.plan(from, to) else {
            return Step::AtBound;
        };
        proof {
            free_fit(self.by_block@, self.free_records@);
            all_fit(self, copies@, from as int, to as int);
        }
        self.order_free(copies.len());
        let ghost first = *self;
        proof { old(self).while_copying(&first, copies@, first.files(), from as int, to as int); }
        self.carry_out(&copies, from, to, io, Ghost(*old(self)))
    }

    /// Copy, record and set the bits, as planned by `before`, whose free
    /// slots are in order now.
    fn carry_out<Io: ?Sized>(&mut self, copies: &[Planned], from: u64, to: u64, io: &mut Io, Ghost(before): Ghost<Self>) -> (step: Step)
        where R: Medium<Io>
        requires
            old(self).ready(), old(self).as_it_was(&before), old(self).words() == before.words(),
            old(self).over_region().rest() == before.over_region().rest(), old(self).free_records.len() == before.free_records.len(),
            from <= to <= before.blocks, copies.len() <= old(self).free_records.len(), copies.len() > 0 ==> copies.len() <= before.room(),
            plans(old(self).seen(old(self).words()), copies@, from as int, to as int, to as int),
            falls(old(self).free_records@, old(self).free_records.len() - copies.len(), old(self).free_records.len() as int,
                old(self).free_records.len() as int),
            forall|v: Seq<u64>, f: Files, fail: int, slot: spec_fn(int) -> int, reached: spec_fn(int) -> nat|
                #[trigger] before.changing(before.words(), before.files(), from as int, to as int, v, f, fail, slot, reached)
                    ==> (before.over_region().rest().allows)(f, v),
        ensures
            final(self).ready(), R::calls(old(io)).is_prefix_of(R::calls(final(io))),
            match step {
                Step::AtBound => false,
                Step::Done => final(self).went_on(&before, from as int, to as int, to as int, more(R::calls(old(io)), R::calls(final(io)))),
                Step::Failed(block) => final(self).went_on(&before, from as int, to as int, block as int, more(R::calls(old(io)), R::calls(final(io))))
                    && before.seen(before.words()).planned(from as int, to as int, block as int),
            },
    {
        let ghost first = *self;
        let ghost (f0, a, z, slot) = (before.files(), from as int, to as int, slots_of(copies@, first.free_records@));
        proof {
            before.while_copying(&first, copies@, f0, a, z);
            assert(first.files() == f0);
        }
        let ghost calls = R::calls(io);
        let made = self.make_copies(copies, io);
        let fail = if made < copies.len() { copies[made].block } else { to };
        let ghost (copied, f) = (*self, self.files());
        proof {
            self.region.rule_is();
            before.while_recording(&first, copies@, f0, f, a, z, made as int, fail as int);
            copied.same_recording(&first, copies@, a, z, fail as int);
        }
        self.record_copies(copies, made, Ghost(a), Ghost(z), Ghost(fail as int));
        let ghost recorded = *self;
        proof {
            self.region.rule_is();
            assert(before.changing(before.words(), f0, a, z, recorded.words(), f, fail as int, slot, done()));
            before.while_setting(&first, &recorded, copies@, f0, f, a, z, fail as int);
        }
        self.set_bits(from, fail);
        proof {
            assert(before.changed(before.words(), f0, a, z, self.words(), self.files(), fail as int, slot));
            slots_rise(copies@, first.free_records@);
            assert(blocks_of(copies@) =~= ISet::new(|b: int| before.seen(before.words()).planned(a, z, b)));
            if made == copies.len() {
                called_up_to(copies@, first.free_records@, made as int, more(calls, R::calls(io)), z);
            }
            assert(before.called(a, z, fail as int, slot, more(calls, R::calls(io))));
        }
        if made < copies.len() { Step::Failed(fail) } else { Step::Done }
    }
}

} // verus!
