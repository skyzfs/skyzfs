//! The proofs of `records.rs`: what one store does to the region as the
//! theorem has it, and what holds in the middle of its loops. Nothing here
//! needs a review as a statement; the verifier checks all of it.

#[cfg(verus_keep_ghost)]
use super::records::*;
use super::*;
#[cfg(verus_keep_ghost)]
use crate::{
    cuts::{
        model::done,
        proof::needed_alike,
        spec::{self as theorem, Content, Files, State},
        stores::{shape_of_maps, shape_of_records},
    },
    maps::{proof::*, spec::bit},
};

verus! {

/// A pass that is done with the slots below `k`.
pub(super) open(super) spec fn below(k: int) -> spec_fn(int) -> nat {
    |r: int| if r < k { 2 } else { 0 }
}

/// A pass that goes down, and is done with the slots from `k` on.
pub(super) open(super) spec fn from_on(k: int) -> spec_fn(int) -> nat {
    |r: int| if r >= k { 2 } else { 0 }
}

// ---- one store ----

/// What `contains` asks for.
pub(super) proof fn maps_fit<R: Region>(state: &CutState<R>)
    requires state.laid_out(), state.maps.inner().wf(),
    ensures
        state.maps.inner() == maps_of(state.blocks as int), maps_of(state.blocks as int).wf(),
        maps_of(state.blocks as int).fits(state.words().len()),
        maps_of(state.blocks as int).at(MAPS as int, 0) == record_at(state.blocks as int, 0),
{
    is_maps_of(state.maps.inner(), state.blocks as int);
}

impl<R: Region> CutState<R> {
    /// Where only words of the records changed, only the records did.
    pub(super) proof fn only_records(&self, v0: Seq<u64>, v: Seq<u64>)
        requires
            self.laid_out(), self.maps.inner().wf(), v0.len() == self.words().len(), v.len() == v0.len(),
            forall|k: int| 0 <= k < v.len() && !(record_at(self.blocks as int, 0) <= k < record_at(self.blocks as int, self.capacity as int))
                ==> #[trigger] v[k] == v0[k],
        ensures
            self.framed(v0, v),
            self.region_in(v) == (theorem::Region { records: self.region_in(v).records, ..self.region_in(v0) }),
    {
        maps_fit(self);
        let (m, r0, r) = (maps_of(self.blocks as int), self.region_in(v0), self.region_in(v));
        let set = record_at(self.blocks as int, self.capacity as int);
        assert forall|n: int, at: int| 0 <= n < MAPS && 0 <= at < m.stride() implies #[trigger] v[m.at(n, at)] == v0[m.at(n, at)] by {
            in_maps(m, n, at);
        }
        assert forall|n: int| 0 <= n < MAPS implies #[trigger] self.maps.inner().keeps_noted(v0, v, n) by {
            assert forall|i: int| 0 <= i < m.bits && m.noted(v0, n, i) && #[trigger] m.word_of(v, n, i) != 0 implies m.names(v, n, i) by {
                assert(v[m.at(n, m.summary + i)] == v0[m.at(n, m.summary + i)] && v[m.at(n, i / 64)] == v0[m.at(n, i / 64)]);
            }
        }
        assert forall|n: int| 0 <= n < 4 implies #[trigger] r.maps[n] == r0.maps[n] by {
            assert forall|b: int| 0 <= b < self.blocks implies m.has(v, n, b) == m.has(v0, n, b) by {
                assert(v[m.at(n, m.summary + b / 64)] == v0[m.at(n, m.summary + b / 64)]);
            }
            assert(r.maps[n] =~= r0.maps[n]);
        }
        assert(r.maps =~= r0.maps);
        assert(r.cuts =~= r0.cuts);
        if self.holes_base is Some {
            assert(v.subrange(set + 2, set + 2 + set_words_of(self.blocks as int))
                =~= v0.subrange(set + 2, set + 2 + set_words_of(self.blocks as int)));
        }
    }

    /// The words of the record in `slot` changed: no other record did.
    pub(super) proof fn record_changed(&self, v: Seq<u64>, slot: int)
        requires
            self.laid_out(), self.maps.inner().wf(), v.len() == self.words().len(), 0 <= slot < self.capacity,
            forall|k: int| 0 <= k < v.len() && !(record_at(self.blocks as int, slot) <= k < record_at(self.blocks as int, slot) + 2)
                ==> #[trigger] v[k] == self.words()[k],
        ensures
            self.framed(self.words(), v),
            self.region_in(v) == (theorem::Region {
                records: self.region_in(self.words()).records.update(slot, record_of(v, self.blocks as int, slot)),
                ..self.region_in(self.words())
            }),
            forall|i: int| 0 <= i < self.capacity && i != slot ==> v[#[trigger] record_at(self.blocks as int, i)] == self.words()[record_at(self.blocks as int, i)],
    {
        self.only_records(self.words(), v);
        assert(self.region_in(v).records =~= self.region_in(self.words()).records.update(slot, record_of(v, self.blocks as int, slot)));
    }

    /// The shape rests on neither the records nor the blocks in the maps.
    pub(super) proof fn still_shaped(&self, v: Seq<u64>)
        requires
            self.region_in(self.words()).shape(), self.region_in(v).maps.len() == 4,
            self.region_in(v) == (theorem::Region {
                records: self.region_in(v).records, maps: self.region_in(v).maps, ..self.region_in(self.words()) }),
        ensures self.region_in(v).shape(),
    {
        shape_alike(self.region_in(self.words()), self.region_in(v));
    }
}

pub(super) proof fn in_maps(m: crate::maps::Maps, n: int, at: int)
    requires m.wf(), 0 <= n < MAPS, 0 <= at < m.stride(),
    ensures m.at(0, 0) <= m.at(n, at) < m.at(MAPS as int, 0),
{
    assert(0 <= n * m.stride() && n * m.stride() + m.stride() <= MAPS * m.stride()) by (nonlinear_arith)
        requires 0 <= n < MAPS, m.stride() >= 0;
}

pub(super) proof fn shape_alike(r: theorem::Region, r2: theorem::Region)
    requires r.shape(), r2.maps.len() == 4, r2 == (theorem::Region { records: r2.records, maps: r2.maps, ..r }),
    ensures r2.shape(),
{
    let r1 = theorem::Region { maps: r2.maps, ..r };
    shape_of_maps(r, r1);
    shape_of_records(r1, r2);
}

pub(super) proof fn lists_alike(held: Seq<Held>, r: theorem::Region, r2: theorem::Region)
    requires lists_cuts(held, r), r2 == (theorem::Region { records: r2.records, maps: r2.maps, ..r }),
    ensures lists_cuts(held, r2),
{
    assert forall|j: int| 0 <= j < held.len() implies (#[trigger] held[j]).is_cut(r2) by { assert(held[j].is_cut(r)); }
    assert forall|e: int| #[trigger] r2.held(e) implies exists|j: int| 0 <= j < held.len() && (#[trigger] held[j]).entry == e by {
        assert(r.held(e));
    }
}

/// The cuts that were found in the entries below `entry`.
pub(super) open(super) spec fn lists_below(held: Seq<Held>, r: theorem::Region, entry: int) -> bool {
    &&& forall|j: int| 0 <= j < held.len() ==> (#[trigger] held[j]).is_cut(r) && held[j].entry < entry
    &&& forall|i: int, j: int| 0 <= i < j < held.len() ==>
        (#[trigger] held[i]).number <= (#[trigger] held[j]).number && held[i].entry != held[j].entry
    &&& forall|e: int| #[trigger] r.held(e) && e < entry ==> exists|j: int| 0 <= j < held.len() && (#[trigger] held[j]).entry == e
}

/// The next one is put where its number belongs.
pub(super) proof fn cut_listed(held: Seq<Held>, r: theorem::Region, at: int, cut: Held)
    requires
        lists_below(held, r, cut.entry as int), cut.is_cut(r), 0 <= at <= held.len(),
        forall|j: int| at <= j < held.len() ==> (#[trigger] held[j]).number > cut.number,
        at > 0 ==> held[at - 1].number <= cut.number,
    ensures lists_below(held.insert(at, cut), r, cut.entry + 1),
{
    let held2 = held.insert(at, cut);
    let was = |j: int| if j < at { j } else { j - 1 };
    assert forall|j: int| 0 <= j < held2.len() && j != at implies #[trigger] held2[j] == held[was(j)] by {}
    assert(held2[at] == cut);
    assert forall|i: int, j: int| 0 <= i < j < held2.len() implies
        (#[trigger] held2[i]).number <= (#[trigger] held2[j]).number && held2[i].entry != held2[j].entry by {
        if j == at {
            assert(held2[i] == held[i]);
            if i < at - 1 { assert(held[i].number <= held[at - 1].number); }
        } else if i == at {
            assert(held2[j] == held[j - 1]);
        } else {
            assert(held2[i] == held[was(i)] && held2[j] == held[was(j)]);
        }
    }
    assert forall|e: int| #[trigger] r.held(e) && e < cut.entry + 1 implies exists|j: int| 0 <= j < held2.len() && (#[trigger] held2[j]).entry == e by {
        if e == cut.entry {
            assert(held2[at].entry == e);
        } else {
            let j = choose|j: int| 0 <= j < held.len() && (#[trigger] held[j]).entry == e;
            assert(held2[if j < at { j } else { j + 1 }] == held[j]);
        }
    }
}

// ---- the index and the free slots ----

/// A slot whose record went is free.
pub(super) proof fn slot_freed(records: Seq<Option<u64>>, free: Seq<usize>, slot: usize)
    requires are_free(records, free), slot < records.len(), records[slot as int] is Some,
    ensures are_free(records.update(slot as int, None), free.push(slot)),
{
    let (records2, free2) = (records.update(slot as int, None), free.push(slot));
    assert(free2[free.len() as int] == slot);
    assert forall|i: int| 0 <= i < records2.len() && #[trigger] records2[i] is None implies free2.contains(i as usize) by {
        if i != slot {
            assert(records[i] is None);
            let j = choose|j: int| 0 <= j < free.len() && free[j] == i as usize;
            assert(free2[j] == i as usize);
        }
    }
}

// ---- a pass that frees records ----

/// It went down to the first slot: the pass is done.
pub(super) proof fn all_freed(s: theorem::State)
    ensures s.freeing(s.cache, from_on(0)) == s.freeing(s.cache, done()),
{
    assert(s.freeing(s.cache, from_on(0)).records =~= s.freeing(s.cache, done()).records);
}

impl<R: Region> CutState<R> {
    pub(super) proof fn nothing_freed(&self, k: int)
        requires self.laid_out(), self.maps.inner().wf(), k >= self.capacity,
        ensures self.freeing(self.words(), self.words(), from_on(k)),
    {
        self.only_records(self.words(), self.words());
        let s = self.seen(self.words());
        assert(s.freeing(self.is_cache(), from_on(k)).records =~= s.region.records);
    }

    /// In the slots from `a` up to `z` is no record to free.
    pub(super) proof fn none_freed(&self, now: &Self, a: int, z: int)
        requires
            self.ready(), now.ready(), now.as_it_was(self), self.freeing(self.words(), now.words(), from_on(z)), 0 <= a <= z,
            forall|i: int| a <= i < z && i < self.capacity ==> #[trigger] now.by_block@[i] is None,
        ensures self.freeing(self.words(), now.words(), from_on(a)),
    {
        let (s, r2) = (self.seen(self.words()), now.region_in(now.words()));
        assert forall|i: int| 0 <= i < self.capacity implies #[trigger] s.freeing(s.cache, from_on(a)).records[i] == r2.records[i] by {
            if a <= i < z { assert(now.by_block@[i] is None); }
        }
        assert(s.freeing(s.cache, from_on(a)).records =~= r2.records);
    }

    /// The record in `slot` stays, since a held cut needs it.
    pub(super) proof fn kept(&self, now: &Self, slot: int)
        requires
            self.ready(), now.ready(), now.as_it_was(self), self.freeing(self.words(), now.words(), from_on(slot + 1)), 0 <= slot < self.capacity,
            now.seen(now.words()).needed(slot, now.is_cache()),
        ensures self.freeing(self.words(), now.words(), from_on(slot)),
    {
        let s = self.seen(self.words());
        needed_alike(s, now.seen(now.words()), slot);
        assert(s.freeing(s.cache, from_on(slot)).records =~= s.freeing(s.cache, from_on(slot + 1)).records);
    }

    /// It goes, since none does.
    pub(super) proof fn freed(&self, now: &Self, slot: int)
        requires
            self.ready(), now.ready(), now.as_it_was(self), self.freeing(self.words(), now.words(), from_on(slot + 1)), 0 <= slot < self.capacity,
            now.by_block@[slot] is Some, !now.seen(now.words()).needed(slot, now.is_cache()),
        ensures self.freeing(self.words(), now.words().update(record_at(self.blocks as int, slot), 0), from_on(slot)),
    {
        let (s, v) = (self.seen(self.words()), now.words().update(record_at(self.blocks as int, slot), 0));
        needed_alike(s, now.seen(now.words()), slot);
        now.record_changed(v, slot);
        assert(s.freeing(s.cache, from_on(slot)).records =~= now.region_in(v).records);
        self.framed_on(self.words(), now.words(), v);
    }

    pub(super) proof fn framed_on(&self, v0: Seq<u64>, v1: Seq<u64>, v: Seq<u64>)
        requires self.framed(v0, v1), self.framed(v1, v),
        ensures self.framed(v0, v),
    {
        let m = self.maps.inner();
        assert forall|n: int| 0 <= n < MAPS implies #[trigger] m.keeps_noted(v0, v, n) by {
            assert(m.keeps_noted(v0, v1, n) && m.keeps_noted(v1, v, n));
        }
    }
}

// ---- the plan ----

/// Whether a record up to the epoch `epoch` has `b` already.
pub(super) open(super) spec fn has_copy(r: theorem::Region, b: int, epoch: nat) -> bool {
    exists|k: int| 0 <= k < r.records.len() && (#[trigger] r.records[k]).block == Some(b) && r.records[k].hi == epoch
}

pub(super) open(super) spec fn rises(copies: Seq<Planned>) -> bool {
    forall|i: int, j: int| 0 <= i < j < copies.len() ==> (#[trigger] copies[i]).block < (#[trigger] copies[j]).block
}

/// The blocks of `from..to` below `upto` that need a copy are these.
pub(super) open(super) spec fn plans(s: theorem::State, copies: Seq<Planned>, from: int, to: int, upto: int) -> bool {
    &&& rises(copies)
    &&& forall|i: int| 0 <= i < copies.len() ==> s.planned(from, to, (#[trigger] copies[i]).block as int) && copies[i].block < upto
        && s.wanted(copies[i].block as int, 0) == Some(copies[i].lo as nat) && copies[i].lo <= 0xffff_ffff
    &&& forall|b: int| #[trigger] s.planned(from, to, b) && b < upto ==> exists|i: int| 0 <= i < copies.len() && (#[trigger] copies[i]).block == b
}

/// The newest held cut that has the block says since when it holds it.
pub(super) proof fn newest_wants(s: theorem::State, holds: Seq<Held>, j: int, b: int)
    requires
        s.region.shape(), lists_cuts(holds, s.region), 0 <= j < holds.len(), s.region.in_cut(holds[j].entry as int, b),
        forall|i: int| j < i < holds.len() ==> !s.region.in_cut((#[trigger] holds[i]).entry as int, b),
    ensures s.wanted(b, 0) == Some((holds[j].lo + 1) as nat), holds[j].lo < holds[j].number,
{
    let (r, e) = (s.region, holds[j].entry as int);
    let p = |i: int| r.in_cut(i, b);
    assert(holds[j].is_cut(r) && r.entry_right(e));
    assert forall|k: int| #[trigger] r.held(k) && p(k) implies r.cuts[k].number <= r.cuts[e].number by {
        let i = choose|i: int| 0 <= i < holds.len() && (#[trigger] holds[i]).entry == k;
        assert(holds[i].is_cut(r));
    }
    assert(r.is_newest(p, e));
    assert forall|k: int| r.is_newest(p, k) implies k == e by {
        assert(r.entries_right(k, e));
    }
    assert(r.newest(p) == Some(e));
}

proof fn none_newest(s: theorem::State, holds: Seq<Held>, b: int)
    requires lists_cuts(holds, s.region), forall|i: int| 0 <= i < holds.len() ==> !s.region.in_cut((#[trigger] holds[i]).entry as int, b),
    ensures s.region.newest(|i: int| s.region.in_cut(i, b)) is None,
{
    let r = s.region;
    let p = |i: int| r.in_cut(i, b);
    assert forall|k: int| !r.is_newest(p, k) by {
        if r.held(k) { let i = choose|i: int| 0 <= i < holds.len() && (#[trigger] holds[i]).entry == k; assert(!p(k)); }
    }
}

pub(super) proof fn some_wants(s: theorem::State, holds: Seq<Held>, j: int, b: int)
    requires
        lists_cuts(holds, s.region), forall|i: int| 0 <= i < holds.len() ==> !s.region.in_cut((#[trigger] holds[i]).entry as int, b),
        0 <= j < holds.len(), s.reads(holds[j].entry as int, b),
    ensures s.wanted(b, 0) == Some(0nat),
{
    none_newest(s, holds, b);
    assert(holds[j].is_cut(s.region));
    assert(s.region.held(holds[j].entry as int) && s.reads(holds[j].entry as int, b));
}

pub(super) proof fn none_wants(s: theorem::State, holds: Seq<Held>, b: int)
    requires
        lists_cuts(holds, s.region), forall|i: int| 0 <= i < holds.len() ==> !s.region.in_cut((#[trigger] holds[i]).entry as int, b),
        forall|i: int| 0 <= i < holds.len() ==> !s.reads((#[trigger] holds[i]).entry as int, b),
    ensures s.wanted(b, 0) is None,
{
    none_newest(s, holds, b);
    assert forall|i: int| !(#[trigger] s.region.held(i) && s.reads(i, b)) by {
        if s.region.held(i) { let k = choose|k: int| 0 <= k < holds.len() && (#[trigger] holds[k]).entry == i; assert(!s.reads(holds[k].entry as int, b)); }
    }
}

pub(super) proof fn none_planned(s: theorem::State, holds: Seq<Held>)
    requires lists_cuts(holds, s.region), holds.len() == 0,
    ensures forall|from: int, to: int, b: int| !#[trigger] s.planned(from, to, b),
{
    assert forall|b: int| s.wanted(b, 0) is None by { none_wants(s, holds, b); }
}

/// The plan goes on past `block`, with a copy of it or without.
pub(super) proof fn plan_grows(s: theorem::State, copies: Seq<Planned>, from: int, to: int, block: u64, copy: Option<Planned>)
    requires
        plans(s, copies, from, to, block as int), from <= block < to,
        match copy {
            Some(copy) => copy.block == block && s.planned(from, to, block as int) && s.wanted(block as int, 0) == Some(copy.lo as nat)
                && copy.lo <= 0xffff_ffff,
            None => !s.planned(from, to, block as int),
        },
    ensures plans(s, match copy { Some(copy) => copies.push(copy), None => copies }, from, to, block + 1),
{
    hide(State::planned);
    hide(State::wanted);
    let copies2 = match copy { Some(copy) => copies.push(copy), None => copies };
    assert forall|i: int| 0 <= i < copies.len() implies #[trigger] copies2[i] == copies[i] by {}
    assert forall|b: int| #[trigger] s.planned(from, to, b) && b < block + 1 implies exists|i: int| 0 <= i < copies2.len() && (#[trigger] copies2[i]).block == b by {
        if b == block {
            assert(copies2[copies.len() as int].block == b);
        } else {
            let i = choose|i: int| 0 <= i < copies.len() && (#[trigger] copies[i]).block == b;
            assert(copies2[i].block == b);
        }
    }
}

/// One more copy than there are slots left.
pub(super) proof fn too_many<R: Region>(state: &CutState<R>, copies: Seq<Planned>, from: int, to: int)
    requires
        rises(copies), copies.len() > 0, copies.len() > state.room(),
        forall|i: int| 0 <= i < copies.len() ==> state.seen(state.words()).planned(from, to, (#[trigger] copies[i]).block as int),
    ensures exists|blocks: Seq<int>| state.crowded(from, to, blocks),
{
    let blocks = Seq::new(copies.len(), |i: int| copies[i].block as int);
    assert(state.crowded(from, to, blocks));
}

/// No more copies than that, and they are all that are needed.
pub(super) proof fn all_fit<R: Region>(state: &CutState<R>, copies: Seq<Planned>, from: int, to: int)
    requires plans(state.seen(state.words()), copies, from, to, to), copies.len() > 0 ==> copies.len() <= state.room(),
    ensures state.fits(from, to),
{
    let s = state.seen(state.words());
    let all = Seq::new(copies.len(), |i: int| copies[i].block as int);
    assert forall|blocks: Seq<int>| !#[trigger] state.crowded(from, to, blocks) by {
        if state.crowded(from, to, blocks) {
            assert forall|b: int| #[trigger] blocks.to_set().contains(b) implies all.to_set().contains(b) by {
                let j = choose|j: int| 0 <= j < blocks.len() && blocks[j] == b;
                assert(s.planned(from, to, blocks[j]));
                let i = choose|i: int| 0 <= i < copies.len() && (#[trigger] copies[i]).block == b;
                assert(all[i] == b);
            }
            blocks.unique_seq_to_set();
            all.lemma_cardinality_of_set();
            vstd::set_lib::lemma_len_subset(blocks.to_set(), all.to_set());
        }
    }
}

// ---- the free slots ----

/// There are no more free slots than slots.
pub(super) proof fn free_fit(records: Seq<Option<u64>>, free: Seq<usize>)
    requires are_free(records, free),
    ensures free.len() <= records.len(),
{
    let named = free.map_values(|slot: usize| slot as int);
    let all = vstd::set_lib::set_int_range(0, records.len() as int);
    vstd::set_lib::lemma_int_range(0, records.len() as int);
    assert(named.no_duplicates());
    named.unique_seq_to_set();
    assert(named.to_set().subset_of(all));
    vstd::set_lib::lemma_len_subset(named.to_set(), all);
}

/// Two free slots change places.
pub(super) proof fn swapped(records: Seq<Option<u64>>, free: Seq<usize>, j: int)
    requires are_free(records, free), 0 <= j, j + 1 < free.len(),
    ensures are_free(records, free.update(j, free[j + 1]).update(j + 1, free[j])),
{
    let free2 = free.update(j, free[j + 1]).update(j + 1, free[j]);
    let was = |k: int| if k == j { j + 1 } else if k == j + 1 { j } else { k };
    assert forall|k: int| 0 <= k < free.len() implies #[trigger] free2[k] == free[was(k)] by {}
    assert forall|i: int| 0 <= i < records.len() && #[trigger] records[i] is None implies free2.contains(i as usize) by {
        let k = choose|k: int| 0 <= k < free.len() && free[k] == i as usize;
        assert(free2[was(k)] == i as usize);
    }
}

/// The last free slot has a record now.
pub(super) proof fn slot_taken(records: Seq<Option<u64>>, free: Seq<usize>, block: u64)
    requires are_free(records, free), free.len() > 0, records.len() <= usize::MAX,
    ensures are_free(records.update(free.last() as int, Some(block)), free.drop_last()),
{
    let (slot, free2) = (free.last(), free.drop_last());
    let records2 = records.update(slot as int, Some(block));
    assert forall|i: int| 0 <= i < records2.len() && #[trigger] records2[i] is None implies free2.contains(i as usize) by {
        assert(records[i] is None);
        let j = choose|j: int| 0 <= j < free.len() && free[j] == i as usize;
        assert(j != free.len() - 1);
        assert(free2[j] == i as usize);
    }
}

/// Which free slot copy `i` takes: the last is the first to be taken.
pub(super) open(super) spec fn copy_slot(free: int, i: int) -> int {
    free - 1 - i
}

/// The slot of each block that is copied.
pub(super) open(super) spec fn slots_of(copies: Seq<Planned>, free: Seq<usize>) -> spec_fn(int) -> int {
    |b: int| free[copy_slot(free.len() as int, choose|i: int| 0 <= i < copies.len() && (#[trigger] copies[i]).block == b)] as int
}

/// The slots from place `start` to `end` of `free` fall, the one at `but`
/// not compared with those before it.
pub(super) open(super) spec fn falls(free: Seq<usize>, start: int, end: int, but: int) -> bool {
    forall|a: int, b: int| start <= a < b < end && b != but ==> #[trigger] free[a] > #[trigger] free[b]
}

/// The slot at `j` goes one place down, past a lower one.
pub(super) proof fn falls_on(free: Seq<usize>, start: int, end: int, j: int)
    requires falls(free, start, end, j), 0 <= start < j < end <= free.len(), free[j - 1] < free[j],
    ensures falls(free.update(j - 1, free[j]).update(j, free[j - 1]), start, end, j - 1),
{
    let free2 = free.update(j - 1, free[j]).update(j, free[j - 1]);
    let was = |k: int| if k == j { j - 1 } else if k == j - 1 { j } else { k };
    assert forall|k: int| 0 <= k < free.len() implies #[trigger] free2[k] == free[was(k)] by {}
    assert forall|a: int, b: int| start <= a < b < end && b != j - 1 implies #[trigger] free2[a] > #[trigger] free2[b] by {
        assert(free2[a] == free[was(a)] && free2[b] == free[was(b)]);
        if !(a == j - 1 && b == j) { assert(free[was(a)] > free[was(b)]); }
    }
}

/// It is at its place.
pub(super) proof fn falls_all(free: Seq<usize>, start: int, end: int, j: int)
    requires falls(free, start, end, j), free.no_duplicates(), 0 <= start <= j < end <= free.len(), j == start || free[j - 1] >= free[j],
    ensures falls(free, start, end, end),
{
    assert forall|a: int, b: int| start <= a < b < end implies #[trigger] free[a] > #[trigger] free[b] by {
        if b == j {
            assert(free[j - 1] != free[j]);
            if a < j - 1 { assert(free[a] > free[j - 1]); }
        }
    }
}

/// The blocks of the copies.
pub(super) open(super) spec fn blocks_of(copies: Seq<Planned>) -> ISet<int> {
    ISet::new(|b: int| exists|i: int| 0 <= i < copies.len() && (#[trigger] copies[i]).block == b)
}

/// The slot of the block of copy `i`.
pub(super) proof fn slot_is(copies: Seq<Planned>, free: Seq<usize>, i: int)
    requires rises(copies), 0 <= i < copies.len(),
    ensures blocks_of(copies).contains(copies[i].block as int), slots_of(copies, free)(copies[i].block as int) == free[copy_slot(free.len() as int, i)],
{
    let k = choose|k: int| 0 <= k < copies.len() && (#[trigger] copies[k]).block == copies[i].block as int;
    assert(copies[k].block == copies[i].block);
    assert(k == i);
}

/// The slots of the copies are in the order of their blocks.
pub(super) proof fn slots_rise(copies: Seq<Planned>, free: Seq<usize>)
    requires rises(copies), copies.len() <= free.len(), falls(free, free.len() - copies.len(), free.len() as int, free.len() as int),
    ensures in_order(blocks_of(copies), slots_of(copies, free)),
{
    let (blocks, slot) = (blocks_of(copies), slots_of(copies, free));
    assert forall|b: int, c: int| #[trigger] blocks.contains(b) && #[trigger] blocks.contains(c) && b < c implies slot(b) < slot(c) by {
        let i = choose|i: int| 0 <= i < copies.len() && (#[trigger] copies[i]).block == b;
        let j = choose|j: int| 0 <= j < copies.len() && (#[trigger] copies[j]).block == c;
        assert(copies[i].block < copies[j].block);
        assert(i < j);
        slot_is(copies, free, i);
        slot_is(copies, free, j);
        assert(free[copy_slot(free.len() as int, j)] > free[copy_slot(free.len() as int, i)]);
    }
}

/// The slots of the copies are free, and no two of them the same.
pub(super) proof fn slots_fit<R: Region>(state: &CutState<R>, copies: Seq<Planned>, from: int, to: int)
    requires state.ready(), plans(state.seen(state.words()), copies, from, to, to), copies.len() <= state.free_records.len(),
    ensures ({
        let (s, free) = (state.seen(state.words()), state.free_records@);
        let slot = slots_of(copies, free);
        &&& s.slots_free(from, to, slot)
        &&& forall|i: int| 0 <= i < copies.len() ==> slot((#[trigger] copies[i]).block as int) == free[copy_slot(free.len() as int, i)]
            && s.copied_to(from, to, slot, free[copy_slot(free.len() as int, i)] as int) == Some(copies[i].block as int)
        &&& forall|k: int| (forall|i: int| 0 <= i < copies.len() ==> free[#[trigger] copy_slot(free.len() as int, i)] != k)
            ==> #[trigger] s.copied_to(from, to, slot, k) is None
    }),
{
    let (s, free) = (state.seen(state.words()), state.free_records@);
    let slot = slots_of(copies, free);
    let n = free.len() as int;
    assert forall|i: int| 0 <= i < copies.len() implies slot((#[trigger] copies[i]).block as int) == free[copy_slot(n, i)] by {
        let k = choose|k: int| 0 <= k < copies.len() && (#[trigger] copies[k]).block == copies[i].block as int;
        assert(copies[k].block == copies[i].block);
        assert(k == i);
    }
    assert forall|b: int| #[trigger] s.planned(from, to, b) implies 0 <= slot(b) < s.region.records.len() && s.region.records[slot(b)].block is None by {
        let i = choose|i: int| 0 <= i < copies.len() && (#[trigger] copies[i]).block == b;
        assert(slot(copies[i].block as int) == free[copy_slot(n, i)]);
        assert(state.by_block@[free[copy_slot(n, i)] as int] is None);
    }
    assert forall|b: int, c: int| #[trigger] s.planned(from, to, b) && #[trigger] s.planned(from, to, c) && b != c implies slot(b) != slot(c) by {
        let i = choose|i: int| 0 <= i < copies.len() && (#[trigger] copies[i]).block == b;
        let j = choose|j: int| 0 <= j < copies.len() && (#[trigger] copies[j]).block == c;
        assert(slot(copies[i].block as int) == free[copy_slot(n, i)] && slot(copies[j].block as int) == free[copy_slot(n, j)]);
    }
    assert forall|i: int| 0 <= i < copies.len() implies
        s.copied_to(from, to, slot, free[copy_slot(n, i)] as int) == Some((#[trigger] copies[i]).block as int) by {
        assert(s.planned(from, to, copies[i].block as int) && slot(copies[i].block as int) == free[copy_slot(n, i)]);
        let c = choose|c: int| #[trigger] s.planned(from, to, c) && slot(c) == free[copy_slot(n, i)];
        assert(s.planned(from, to, c) && slot(c) == free[copy_slot(n, i)]);
    }
    assert forall|k: int| (forall|i: int| 0 <= i < copies.len() ==> free[#[trigger] copy_slot(n, i)] != k)
        implies #[trigger] s.copied_to(from, to, slot, k) is None by {
        if exists|b: int| #[trigger] s.planned(from, to, b) && slot(b) == k {
            let b = choose|b: int| #[trigger] s.planned(from, to, b) && slot(b) == k;
            let i = choose|i: int| 0 <= i < copies.len() && (#[trigger] copies[i]).block == b;
            assert(free[copy_slot(n, i)] != k && slot(copies[i].block as int) == free[copy_slot(n, i)]);
        }
    }
}

// ---- the copies ----

/// Only the slots that the first `count` copies take may hold something
/// else.
pub(super) open(super) spec fn only_taken(free: Seq<usize>, count: int, copies: spec_fn(int) -> Content, now: spec_fn(int) -> Content) -> bool {
    forall|k: int| (forall|i: int| 0 <= i < count ==> free[#[trigger] copy_slot(free.len() as int, i)] != k) ==> #[trigger] now(k) == copies(k)
}

/// The first `made` copies are whole.
pub(super) open(super) spec fn made_whole(copies: Seq<Planned>, free: Seq<usize>, made: int, f: Files) -> bool {
    forall|i: int| 0 <= i < made ==>
        is_of_image(f, (#[trigger] copies[i]).block as int, (f.copies)(free[copy_slot(free.len() as int, i)] as int))
}

impl<R: Region<Rest = Beside>> CutState<R> {
    /// Nothing changed but the copies file.
    pub(super) open(super) spec fn same_but_files(&self, before: &Self) -> bool {
        &&& self.as_it_was(before) && self.by_block == before.by_block && self.free_records == before.free_records
        &&& self.over_region().rest().allows == before.over_region().rest().allows
        &&& self.files() == (Files { copies: self.files().copies, ..before.files() })
    }
}

/// A run writes only slots that copies take.
pub(super) proof fn run_taken(free: Seq<usize>, count: int, copies: spec_fn(int) -> Content, before: spec_fn(int) -> Content,
    at: int, n: int, slot: int)
    requires
        only_taken(free, count, copies, before), 0 <= at, at + n <= count <= free.len(), slot == free[copy_slot(free.len() as int, at)],
        forall|i: int| at <= i < at + n ==> free[#[trigger] copy_slot(free.len() as int, i)] == slot + (i - at),
    ensures forall|now: spec_fn(int) -> Content| #[trigger] elsewhere_same(before, now, slot, n) ==> only_taken(free, count, copies, now),
{
    assert forall|now: spec_fn(int) -> Content| #[trigger] elsewhere_same(before, now, slot, n) implies only_taken(free, count, copies, now) by {
        assert forall|k: int| (forall|i: int| 0 <= i < count ==> free[#[trigger] copy_slot(free.len() as int, i)] != k)
            implies #[trigger] now(k) == copies(k) by {
            assert(before(k) == copies(k));
            if slot <= k < slot + n { assert(free[copy_slot(free.len() as int, at + (k - slot))] == k); }
        }
    }
}

/// A run of `n` copies from copy `at` on: consecutive in block and in slot.
pub(super) open(super) spec fn is_run(copies: Seq<Planned>, free: Seq<usize>, at: int, n: int) -> bool {
    &&& 1 <= n && 0 <= at && at + n <= copies.len() <= free.len()
    &&& forall|i: int| at <= i < at + n ==> (#[trigger] copies[i]).block == copies[at].block + (i - at)
    &&& forall|i: int| at <= i < at + n ==> free[#[trigger] copy_slot(free.len() as int, i)] == free[copy_slot(free.len() as int, at)] + (i - at)
}

/// Copy `i` and the next are next to each other in block and in slot.
pub(super) open(super) spec fn joined(copies: Seq<Planned>, free: Seq<usize>, i: int) -> bool {
    &&& copies[i + 1].block == copies[i].block + 1
    &&& free[copy_slot(free.len() as int, i + 1)] == free[copy_slot(free.len() as int, i)] + 1
}

/// The block after those of the copies before `at`.
pub(super) open(super) spec fn end_of(copies: Seq<Planned>, at: int) -> int {
    if at > 0 { copies[at - 1].block + 1 } else { 0 }
}

/// The calls for the copies before `at`, a place where a run begins.
pub(super) open(super) spec fn called_for(copies: Seq<Planned>, free: Seq<usize>, at: int, calls: Seq<Call>) -> bool {
    &&& calls.len() % 2 == 0
    &&& forall|i: int| 0 <= 2 * i < calls.len() ==> #[trigger] is_copy(blocks_of(copies), slots_of(copies, free), calls, i, end_of(copies, at))
    &&& forall|j: int| 0 <= j < at ==> is_copied(calls, (#[trigger] copies[j]).block as int)
    &&& 0 < at < copies.len() ==> !joined(copies, free, at - 1)
}

/// They are for the blocks below `upto`, the block of copy `at` or, after
/// the last, any above them all.
pub(super) proof fn called_up_to(copies: Seq<Planned>, free: Seq<usize>, at: int, calls: Seq<Call>, upto: int)
    requires
        rises(copies), called_for(copies, free, at, calls), 0 <= at <= copies.len(), 0 <= upto,
        if at < copies.len() { upto == copies[at].block } else { at > 0 ==> copies[at - 1].block < upto },
    ensures copied_up_to(blocks_of(copies), slots_of(copies, free), calls, upto),
{
    if 0 < at < copies.len() { assert(copies[at - 1].block < copies[at].block); }
    assert forall|i: int| 0 <= 2 * i < calls.len() implies #[trigger] is_copy(blocks_of(copies), slots_of(copies, free), calls, i, upto) by {
        assert(is_copy(blocks_of(copies), slots_of(copies, free), calls, i, end_of(copies, at)));
    }
    assert forall|b: int| #[trigger] blocks_of(copies).contains(b) && b < upto implies is_copied(calls, b) by {
        let j = choose|j: int| 0 <= j < copies.len() && (#[trigger] copies[j]).block == b;
        if at < copies.len() {
            if j > at { assert(copies[at].block < copies[j].block); }
        }
        assert(j < at);
        assert(is_copied(calls, copies[j].block as int));
    }
}

/// A run that begins and ends where it has to is all of it.
proof fn run_is_whole(copies: Seq<Planned>, free: Seq<usize>, at: int, n: int)
    requires
        rises(copies), is_run(copies, free, at, n), at + n < copies.len() ==> !joined(copies, free, at + n - 1),
        at > 0 ==> !joined(copies, free, at - 1),
    ensures is_whole_run(blocks_of(copies), slots_of(copies, free), copies[at].block as int, n),
{
    let (blocks, slot, len) = (blocks_of(copies), slots_of(copies, free), free.len() as int);
    let b = copies[at].block as int;
    slot_is(copies, free, at);
    assert forall|c: int| b <= c < b + n implies #[trigger] blocks.contains(c) && slot(c) == slot(b) + (c - b) by {
        assert(copies[at + (c - b)].block == c);
        slot_is(copies, free, at + (c - b));
        assert(free[copy_slot(len, at + (c - b))] == free[copy_slot(len, at)] + (c - b));
    }
    assert(!(blocks.contains(b - 1) && slot(b - 1) + 1 == slot(b))) by {
        if blocks.contains(b - 1) {
            next_to(copies, at, b - 1);
            slot_is(copies, free, at - 1);
        }
    }
    assert(!(blocks.contains(b + n) && slot(b + n) == slot(b) + n)) by {
        if blocks.contains(b + n) {
            assert(copies[at + n - 1].block == b + n - 1);
            next_to(copies, at + n - 1, b + n);
            slot_is(copies, free, at + n);
            assert(free[copy_slot(len, at + n - 1)] == free[copy_slot(len, at)] + (n - 1));
        }
    }
}

/// A block of the copies next to that of copy `at` is the block of the copy
/// next to it.
proof fn next_to(copies: Seq<Planned>, at: int, b: int)
    requires rises(copies), 0 <= at < copies.len(), blocks_of(copies).contains(b), b == copies[at].block - 1 || b == copies[at].block + 1,
    ensures ({
        let i = at + (b - copies[at].block);
        0 <= i < copies.len() && copies[i].block == b
    }),
{
    let i = choose|i: int| 0 <= i < copies.len() && (#[trigger] copies[i]).block == b;
    if b < copies[at].block {
        assert(i < at) by { if i > at { assert(copies[at].block < copies[i].block); } }
        if i < at - 1 { assert(copies[i].block < copies[at - 1].block < copies[at].block); }
    } else {
        assert(i > at) by { if i < at { assert(copies[i].block < copies[at].block); } }
        if i > at + 1 { assert(copies[at].block < copies[at + 1].block < copies[i].block); }
    }
}

/// The two calls for the run of `n` copies from `at` on.
pub(super) proof fn run_called(copies: Seq<Planned>, free: Seq<usize>, at: int, n: int, calls: Seq<Call>, read: Call, write: Call)
    requires
        rises(copies), is_run(copies, free, at, n), at + n < copies.len() ==> !joined(copies, free, at + n - 1),
        called_for(copies, free, at, calls),
        read == (Call { write: false, first: copies[at].block as int, count: n, ok: read.ok }),
        write == (Call { write: true, first: free[copy_slot(free.len() as int, at)] as int, count: n, ok: write.ok }),
    ensures
        !read.ok ==> stopped_at(blocks_of(copies), slots_of(copies, free), calls.push(read), copies[at].block as int),
        read.ok && !write.ok ==> stopped_at(blocks_of(copies), slots_of(copies, free), calls.push(read).push(write), copies[at].block as int),
        read.ok && write.ok ==> called_for(copies, free, at + n, calls.push(read).push(write)),
{
    let (blocks, slot) = (blocks_of(copies), slots_of(copies, free));
    let two = calls.push(read).push(write);
    slot_is(copies, free, at);
    run_is_whole(copies, free, at, n);
    called_up_to(copies, free, at, calls, copies[at].block as int);
    assert(calls.push(read).take(calls.len() as int) =~= calls);
    assert(two.take(calls.len() as int) =~= calls);
    if read.ok && write.ok {
        let k = calls.len() as int / 2;
        assert(copies[at + n - 1].block == copies[at].block + (n - 1));
        if at > 0 { assert(copies[at - 1].block < copies[at].block); }
        assert forall|i: int| 0 <= 2 * i < two.len() implies #[trigger] is_copy(blocks, slot, two, i, end_of(copies, at + n)) by {
            if i < k {
                assert(is_copy(blocks, slot, calls, i, end_of(copies, at)));
            } else if k > 0 {
                assert(is_copy(blocks, slot, calls, k - 1, end_of(copies, at)));
            }
        }
        assert forall|j: int| 0 <= j < at + n implies is_copied(two, (#[trigger] copies[j]).block as int) by {
            if j < at {
                let i = choose|i: int| is_in_copy(calls, i, copies[j].block as int);
                assert(is_in_copy(two, i, copies[j].block as int));
            } else {
                assert(is_in_copy(two, k, copies[j].block as int));
            }
        }
    }
}

/// A run leaves the copies before it whole; one that went well is whole.
pub(super) proof fn run_made(copies: Seq<Planned>, free: Seq<usize>, at: int, n: int, f0: Files, f: Files, held: Seq<Content>, ok: bool)
    requires
        is_run(copies, free, at, n), free.no_duplicates(), made_whole(copies, free, at, f0), f == (Files { copies: f.copies, ..f0 }), held.len() == n,
        elsewhere_same(f0.copies, f.copies, free[copy_slot(free.len() as int, at)] as int, n),
        forall|i: int| 0 <= i < n ==> is_of_image(f0, copies[at].block + i, #[trigger] held[i]),
        ok ==> forall|i: int| 0 <= i < n ==> (f.copies)(free[copy_slot(free.len() as int, at)] + i) == #[trigger] held[i],
    ensures made_whole(copies, free, at, f), ok ==> made_whole(copies, free, at + n, f),
{
    let len = free.len() as int;
    let slot = free[copy_slot(len, at)];
    assert forall|i: int| 0 <= i < at implies
        is_of_image(f, (#[trigger] copies[i]).block as int, (f.copies)(free[copy_slot(len, i)] as int)) by {
        let k = free[copy_slot(len, i)] as int;
        if slot <= k < slot + n { assert(free[copy_slot(len, at + (k - slot))] == k); }
        assert((f.copies)(k) == (f0.copies)(k));
    }
    if ok {
        assert forall|i: int| at <= i < at + n implies
            is_of_image(f, (#[trigger] copies[i]).block as int, (f.copies)(free[copy_slot(len, i)] as int)) by {
            assert(is_of_image(f0, copies[at].block + (i - at), held[i - at]));
            assert(free[copy_slot(len, i)] == slot + (i - at));
        }
    }
}

// ---- the records ----

impl<R: Region> CutState<R> {
    /// Between two stores of the records of `copies` ([`theorem::State::recording`]).
    pub(super) open(super) spec fn recording(&self, copies: Seq<Planned>, v0: Seq<u64>, from: int, to: int, v: Seq<u64>, fail: int,
        reached: spec_fn(int) -> nat) -> bool
    {
        self.framed(v0, v) && self.region_in(v)
            == self.seen(v0).recording(from, to, fail, slots_of(copies, self.free_records@), |b: int| 0nat, reached)
    }

    /// The first `i` copies are recorded, and of the next one `stores`.
    pub(super) open(super) spec fn recorded_to(&self, copies: Seq<Planned>, i: int, stores: nat) -> spec_fn(int) -> nat {
        let free = self.free_records@;
        |r: int| if exists|j: int| 0 <= j < i && free[#[trigger] copy_slot(free.len() as int, j)] == r { 2 }
            else if i < copies.len() && r == free[copy_slot(free.len() as int, i)] { stores } else { 0 }
    }

    pub(super) proof fn none_recorded(&self, copies: Seq<Planned>, from: int, to: int, fail: int)
        requires self.ready(), plans(self.seen(self.words()), copies, from, to, to), copies.len() <= self.free_records.len(),
        ensures self.recording(copies, self.words(), from, to, self.words(), fail, self.recorded_to(copies, 0, 0)),
    {
        let s = self.seen(self.words());
        self.only_records(self.words(), self.words());
        assert(s.recording(from, to, fail, slots_of(copies, self.free_records@), |b: int| 0nat, self.recorded_to(copies, 0, 0)).records
            =~= s.region.records);
    }

    /// Between `i` records and `i + 1` only the next slot differs.
    proof fn next_recorded(&self, copies: Seq<Planned>, i: int)
        requires are_free(self.by_block@, self.free_records@), 0 <= i < copies.len() <= self.free_records.len(),
        ensures ({
            let slot = self.free_records[copy_slot(self.free_records.len() as int, i)] as int;
            &&& self.recorded_to(copies, i, 0)(slot) == 0 && self.recorded_to(copies, i, 1)(slot) == 1 && self.recorded_to(copies, i + 1, 0)(slot) == 2
            &&& forall|r: int| r != slot ==> #[trigger] self.recorded_to(copies, i, 1)(r) == self.recorded_to(copies, i, 0)(r)
            &&& forall|r: int| r != slot ==> #[trigger] self.recorded_to(copies, i + 1, 0)(r) == self.recorded_to(copies, i, 0)(r)
        }),
    {
        let free = self.free_records@;
        let n = free.len() as int;
        let slot = free[copy_slot(n, i)] as int;
        assert forall|j: int| 0 <= j < i implies free[#[trigger] copy_slot(n, j)] != slot by {}
        assert forall|r: int| r != slot implies #[trigger] self.recorded_to(copies, i + 1, 0)(r) == self.recorded_to(copies, i, 0)(r) by {
            if exists|j: int| 0 <= j < i && free[#[trigger] copy_slot(n, j)] == r {
                let j = choose|j: int| 0 <= j < i && free[#[trigger] copy_slot(n, j)] == r;
                assert(0 <= j < i + 1 && free[copy_slot(n, j)] == r);
            }
        }
    }

    /// One store of the record of copy `i`: `reached` says what it had
    /// before, and `after` what it has with words `v`.
    proof fn record_store(&self, now: &Self, copies: Seq<Planned>, from: int, to: int, fail: int, i: int, v: Seq<u64>,
        reached: spec_fn(int) -> nat, after: spec_fn(int) -> nat)
        requires
            self.ready(), now.ready(), now.as_it_was(self), plans(self.seen(self.words()), copies, from, to, to),
            copies.len() <= self.free_records.len(), 0 <= i < copies.len(), copies[i].block < fail,
            self.recording(copies, self.words(), from, to, now.words(), fail, reached), v.len() == now.words().len(),
            ({
                let slot = self.free_records[copy_slot(self.free_records.len() as int, i)] as int;
                let base = record_at(self.blocks as int, slot);
                let there = record_of(v, self.blocks as int, slot);
                &&& forall|k: int| 0 <= k < v.len() && !(base <= k < base + 2) ==> #[trigger] v[k] == now.words()[k]
                &&& forall|r: int| r != slot ==> #[trigger] after(r) == reached(r)
                &&& after(slot) >= 1 && there.lo == copies[i].lo && there.hi == self.region_in(self.words()).count + 1
                &&& there.block == if after(slot) >= 2 { Some(copies[i].block as int) } else { None }
            }),
        ensures
            self.recording(copies, self.words(), from, to, v, fail, after), now.framed(now.words(), v),
            now.region_in(v) == (theorem::Region { records: now.region_in(v).records, ..now.region_in(now.words()) }),
    {
        let (s, free) = (self.seen(self.words()), self.free_records@);
        let slot = free[copy_slot(free.len() as int, i)] as int;
        let at = slots_of(copies, free);
        slots_fit(self, copies, from, to);
        assert(self.by_block@[slot] is None);
        now.record_changed(v, slot);
        self.framed_on(self.words(), now.words(), v);
        assert(s.copied_to(from, to, at, slot) == Some(copies[i].block as int));
        assert(s.wanted(copies[i].block as int, 0) == Some(copies[i].lo as nat));
        let was = s.recording(from, to, fail, at, |b: int| 0nat, reached).records;
        let is = s.recording(from, to, fail, at, |b: int| 0nat, after).records;
        assert forall|r: int| 0 <= r < self.capacity implies #[trigger] is[r] == self.region_in(v).records[r] by {
            if r != slot { assert(after(r) == reached(r)); assert(is[r] == was[r]); }
        }
        assert(is =~= self.region_in(v).records);
    }

    /// The two stores of the record of copy `i`.
    pub(super) proof fn record_stores(&self, now: &Self, copies: Seq<Planned>, from: int, to: int, fail: int, i: int, epochs: u64)
        requires
            self.ready(), now.ready(), now.as_it_was(self), plans(self.seen(self.words()), copies, from, to, to),
            copies.len() <= self.free_records.len(), 0 <= i < copies.len(), copies[i].block < fail, to <= self.blocks,
            self.recording(copies, self.words(), from, to, now.words(), fail, self.recorded_to(copies, i, 0)),
            epochs == copies[i].lo | (((self.region_in(self.words()).count + 1) as u64) << 32),
        ensures ({
            let slot = self.free_records[copy_slot(self.free_records.len() as int, i)];
            let base = record_at(self.blocks as int, slot as int);
            let v1 = now.words().update(base + 1, epochs);
            let v2 = v1.update(base, (copies[i].block + 1) as u64);
            &&& self.recording(copies, self.words(), from, to, v1, fail, self.recorded_to(copies, i, 1))
            &&& self.recording(copies, self.words(), from, to, v2, fail, self.recorded_to(copies, i + 1, 0))
            &&& now.framed(now.words(), v2)
            &&& now.region_in(v2) == (theorem::Region { records: now.region_in(v2).records, ..now.region_in(now.words()) })
            &&& copies[i].block < self.blocks
        }),
    {
        let free = self.free_records@;
        let slot = free[copy_slot(free.len() as int, i)] as int;
        let base = record_at(self.blocks as int, slot);
        let v1 = now.words().update(base + 1, epochs);
        let v2 = v1.update(base, (copies[i].block + 1) as u64);
        let (lo, hi) = (copies[i].lo, (self.region_in(self.words()).count + 1) as u64);
        assert((lo | (hi << 32)) & 0xffff_ffff == lo && (lo | (hi << 32)) >> 32 == hi) by (bit_vector) requires lo <= 0xffff_ffff, hi <= 0xffff_ffff;
        self.next_recorded(copies, i);
        assert(now.words()[base] == 0) by { self.still_free(now, copies, from, to, fail, i); }
        self.record_store(now, copies, from, to, fail, i, v1, self.recorded_to(copies, i, 0), self.recorded_to(copies, i, 1));
        self.record_store(now, copies, from, to, fail, i, v2, self.recorded_to(copies, i, 0), self.recorded_to(copies, i + 1, 0));
    }

    /// The slot of copy `i` has no record before the copy's own.
    proof fn still_free(&self, now: &Self, copies: Seq<Planned>, from: int, to: int, fail: int, i: int)
        requires
            self.ready(), now.ready(), now.as_it_was(self), 0 <= i < copies.len() <= self.free_records.len(),
            self.recording(copies, self.words(), from, to, now.words(), fail, self.recorded_to(copies, i, 0)),
        ensures now.words()[record_at(self.blocks as int, self.free_records[copy_slot(self.free_records.len() as int, i)] as int)] == 0,
    {
        let slot = self.free_records[copy_slot(self.free_records.len() as int, i)] as int;
        self.next_recorded(copies, i);
        assert(self.by_block@[slot] is None);
        assert(self.region_in(self.words()).records[slot].block is None);
        assert(now.region_in(now.words()).records[slot].block is None);
    }

    /// The copies below `fail` are those that were made.
    pub(super) proof fn all_recorded(&self, copies: Seq<Planned>, from: int, to: int, fail: int, made: int)
        requires
            self.ready(), plans(self.seen(self.words()), copies, from, to, to), copies.len() <= self.free_records.len(), 0 <= made <= copies.len(),
            fail == if made < copies.len() { copies[made].block as int } else { to },
        ensures forall|v: Seq<u64>| #[trigger] self.recording(copies, self.words(), from, to, v, fail, self.recorded_to(copies, made, 0))
            ==> self.recording(copies, self.words(), from, to, v, fail, done()),
    {
        let (s, free) = (self.seen(self.words()), self.free_records@);
        let (n, at) = (free.len() as int, slots_of(copies, free));
        slots_fit(self, copies, from, to);
        let a = s.recording(from, to, fail, at, |b: int| 0nat, self.recorded_to(copies, made, 0)).records;
        let b = s.recording(from, to, fail, at, |b: int| 0nat, done()).records;
        assert forall|r: int| 0 <= r < self.capacity implies #[trigger] a[r] == b[r] by {
            if exists|i: int| 0 <= i < copies.len() && free[#[trigger] copy_slot(n, i)] == r {
                let i = choose|i: int| 0 <= i < copies.len() && free[#[trigger] copy_slot(n, i)] == r;
                assert(s.copied_to(from, to, at, r) == Some(copies[i].block as int));
                if i < made { assert(self.recorded_to(copies, made, 0)(r) == 2); }
            } else {
                assert(s.copied_to(from, to, at, r) is None);
            }
        }
        assert(a =~= b);
    }
}

// ---- the bits ----

impl<R: Region> CutState<R> {
    pub(super) proof fn none_set(&self, from: int, to: int)
        requires self.ready(),
        ensures self.setting(self.words(), self.words(), from, to, below(from)),
    {
        self.only_records(self.words(), self.words());
        let r = self.region_in(self.words());
        assert(r.maps[r.open].union(ISet::new(|b: int| unset(r, from, to).contains(b) && below(from)(b) >= 1)) =~= r.maps[r.open]);
        assert(r.setting(unset(r, from, to), below(from)).maps =~= r.maps);
    }

    /// `block` of map `open` changes from `v0` to `v`, and nothing else.
    proof fn map_changed(&self, v0: Seq<u64>, v: Seq<u64>, open: int, block: int)
        requires
            self.laid_out(), self.maps.inner().wf(), v0.len() == self.words().len(), 0 <= open < MAPS, 0 <= block < self.blocks,
            maps_of(self.blocks as int).inserting(v0, v, open, block),
        ensures
            self.framed(v0, v),
            ({
                let (r0, r) = (self.region_in(v0), self.region_in(v));
                &&& r == (theorem::Region { maps: r.maps, ..r0 }) && r.maps.len() == 4
                &&& forall|m: int| 0 <= m < 4 && m != open ==> #[trigger] r.maps[m] == r0.maps[m]
                &&& r.maps[open] == r0.maps[open] || r.maps[open] == r0.maps[open].insert(block)
            }),
            forall|k: int| 0 <= k < v.len() && !(at::HEADER <= k < record_at(self.blocks as int, 0)) ==> #[trigger] v[k] == v0[k],
    {
        maps_fit(self);
        let (m, r0, r) = (maps_of(self.blocks as int), self.region_in(v0), self.region_in(v));
        let set = record_at(self.blocks as int, self.capacity as int);
        m.layout(open);
        assert forall|k: int| 0 <= k < v.len() && !(at::HEADER <= k < record_at(self.blocks as int, 0)) implies #[trigger] v[k] == v0[k] by {
            in_maps(m, open, 0);
            assert(!m.in_map(open, k)) by {
                assert(open * m.stride() + m.stride() <= MAPS * m.stride() && 0 <= open * m.stride()) by (nonlinear_arith)
                    requires 0 <= open < MAPS, m.stride() >= 0;
            }
        }
        assert forall|n: int| 0 <= n < MAPS implies #[trigger] self.maps.inner().keeps_noted(v0, v, n) by {
            if n != open { m.other(v0, v, open, n); }
        }
        assert forall|n: int| 0 <= n < 4 && n != open implies #[trigger] r.maps[n] == r0.maps[n] by {
            m.other(v0, v, open, n);
            assert(r.maps[n] =~= r0.maps[n]);
        }
        let w = (block % 64) as u64;
        let (x0, x) = (m.word_of(v0, open, block / 64), m.word_of(v, open, block / 64));
        or_zero();
        assert forall|b: int| 0 <= b < self.blocks && b != block implies m.has(v, open, b) == m.has(v0, open, b) by {
            let k = (b % 64) as u64;
            assert(m.word_of(v, open, b / 64) == m.word_of(v, open, b / 64));
            if b / 64 == block / 64 {
                assert((x0 | (1u64 << w)) & (1u64 << k) != 0 <==> x0 & (1u64 << k) != 0) by (bit_vector) requires k < 64, w < 64, k != w;
            }
        }
        assert(m.has(v0, open, block) ==> m.has(v, open, block)) by {
            assert((x0 | (1u64 << w)) & (1u64 << w) != 0) by (bit_vector) requires w < 64;
        }
        if m.has(v, open, block) == m.has(v0, open, block) {
            assert(r.maps[open] =~= r0.maps[open]);
        } else {
            assert(r.maps[open] =~= r0.maps[open].insert(block));
        }
        assert(r.cuts =~= r0.cuts);
        assert(r.records =~= r0.records) by {
            assert forall|i: int| 0 <= i < self.capacity implies r.records[i] == r0.records[i] by {}
        }
        if self.holes_base is Some {
            assert(v.subrange(set + 2, set + 2 + set_words_of(self.blocks as int))
                =~= v0.subrange(set + 2, set + 2 + set_words_of(self.blocks as int)));
        }
    }

    /// The stores that put `block` in the open map.
    pub(super) proof fn bit_stores(&self, now: &Self, from: int, to: int, block: int)
        requires
            self.ready(), now.ready(), now.as_it_was(self), from <= block < to <= self.blocks, 0 <= block,
            self.setting(self.words(), now.words(), from, to, below(block)),
            !now.region_in(now.words()).in_open(block),
        ensures forall|v: Seq<u64>| #[trigger] maps_of(self.blocks as int).inserting(now.words(), v, self.region_in(self.words()).open, block)
            ==> now.one_bit(self, v, from, to, block),
    {
        assert forall|v: Seq<u64>| #[trigger] maps_of(self.blocks as int).inserting(now.words(), v, self.region_in(self.words()).open, block)
            implies now.one_bit(self, v, from, to, block) by {
            now.map_changed(now.words(), v, self.region_in(self.words()).open, block);
            self.framed_on(self.words(), now.words(), v);
            let (r0, r) = (self.region_in(self.words()), self.region_in(v));
            let blocks = unset(r0, from, to);
            let upto = |k: int| r0.maps[r0.open].union(ISet::new(|b: int| blocks.contains(b) && below(k)(b) >= 1));
            assert(now.region_in(now.words()).maps[r0.open] == upto(block));
            if r.maps[r0.open] == upto(block) {
                assert(r.maps =~= r0.setting(blocks, below(block)).maps);
                assert(self.setting(self.words(), v, from, to, below(block)));
            } else {
                assert(upto(block).insert(block) =~= upto(block + 1));
                assert(r.maps =~= r0.setting(blocks, below(block + 1)).maps);
                assert(self.setting(self.words(), v, from, to, below(block + 1)));
            }
        }
    }

    /// `v` is between the stores of the bit of `block`, for one that began
    /// with `first`.
    pub(super) open(super) spec fn one_bit(&self, first: &Self, v: Seq<u64>, from: int, to: int, block: int) -> bool {
        first.setting(first.words(), v, from, to, below(block)) || first.setting(first.words(), v, from, to, below(block + 1))
    }

    /// `block` is in the open map now, and was not.
    pub(super) proof fn bit_stored(&self, before: &Self, now: &Self, from: int, to: int, block: int)
        requires
            self.ready(), before.ready(), before.as_it_was(self), now.as_it_was(self), from <= block < to <= self.blocks, 0 <= block,
            self.setting(self.words(), before.words(), from, to, below(block)),
            !before.region_in(before.words()).in_open(block),
            maps_of(self.blocks as int).inserted(before.words(), now.words(), self.region_in(self.words()).open, block),
        ensures
            self.setting(self.words(), now.words(), from, to, below(block + 1)), now.region_in(now.words()).shape(),
            before.framed(before.words(), now.words()),
            now.region_in(now.words()).count == self.region_in(self.words()).count,
            forall|i: int| 0 <= i < self.capacity ==> now.words()[#[trigger] record_at(self.blocks as int, i)] == before.words()[record_at(self.blocks as int, i)],
    {
        maps_fit(before);
        let (m, open, v0, v) = (maps_of(self.blocks as int), self.region_in(self.words()).open, before.words(), now.words());
        assert(m.inserting(v0, v, open, block));
        before.map_changed(v0, v, open, block);
        self.bit_stores(before, from, to, block);
        let (r0, r1, r) = (self.region_in(self.words()), before.region_in(v0), self.region_in(v));
        assert(m.has(v, open, block)) by {
            let (x0, w) = (m.word_of(v0, open, block / 64), (block % 64) as u64);
            assert((x0 | (1u64 << w)) & (1u64 << w) != 0) by (bit_vector) requires w < 64;
            assert(m.word_of(v, open, block / 64) == x0 | (1u64 << w));
        }
        assert(r.maps[open].contains(block));
        let blocks = unset(r0, from, to);
        let upto = |k: int| r0.maps[open].union(ISet::new(|b: int| blocks.contains(b) && below(k)(b) >= 1));
        if self.setting(self.words(), v, from, to, below(block)) {
            assert(r.maps[open] == upto(block));
            assert(r1.maps[open] == upto(block));
            assert(false);
        }
        shape_alike(r1, r);
    }

    /// `block` was in the open map.
    pub(super) proof fn bit_skipped(&self, now: &Self, from: int, to: int, block: int)
        requires
            self.ready(), now.ready(), now.as_it_was(self), from <= block, self.setting(self.words(), now.words(), from, to, below(block)),
            now.region_in(now.words()).in_open(block),
        ensures self.setting(self.words(), now.words(), from, to, below(block + 1)),
    {
        let r0 = self.region_in(self.words());
        let blocks = unset(r0, from, to);
        let upto = |k: int| r0.maps[r0.open].union(ISet::new(|b: int| blocks.contains(b) && below(k)(b) >= 1));
        assert(now.region_in(now.words()).maps[r0.open] == upto(block));
        assert(upto(block) =~= upto(block + 1));
        assert(r0.setting(blocks, below(block)).maps =~= r0.setting(blocks, below(block + 1)).maps);
    }

    pub(super) proof fn all_set(&self, now: &Self, from: int, to: int, block: int)
        requires block >= to, self.setting(self.words(), now.words(), from, to, below(block)),
        ensures self.setting(self.words(), now.words(), from, to, done()),
    {
        let r0 = self.region_in(self.words());
        let blocks = unset(r0, from, to);
        assert(ISet::new(|b: int| blocks.contains(b) && below(block)(b) >= 1) =~= ISet::new(|b: int| blocks.contains(b) && done()(b) >= 1));
    }
}

// ---- a part of a change ----

impl<R: Region> CutState<R> {
    /// Only the slots of the copies differ.
    proof fn others_same(&self, copies: Seq<Planned>, f0: Files, now: spec_fn(int) -> Content, from: int, to: int)
        requires
            self.ready(), plans(self.seen(self.words()), copies, from, to, to), copies.len() <= self.free_records.len(),
            only_taken(self.free_records@, copies.len() as int, f0.copies, now),
        ensures forall|k: int| self.seen(self.words()).copied_to(from, to, slots_of(copies, self.free_records@), k) is None
            ==> #[trigger] now(k) == (f0.copies)(k),
    {
        let (s, free) = (self.seen(self.words()), self.free_records@);
        let (slot, n) = (slots_of(copies, free), free.len() as int);
        slots_fit(self, copies, from, to);
        assert forall|k: int| s.copied_to(from, to, slot, k) is None implies #[trigger] now(k) == (f0.copies)(k) by {
            assert forall|i: int| 0 <= i < copies.len() implies free[#[trigger] copy_slot(n, i)] != k by {
                assert(slot(copies[i].block as int) == free[copy_slot(n, i)]);
            }
        }
    }

    /// While the copies are made: `first` is the state with its free slots
    /// in order, and `self` the one before.
    pub(super) proof fn while_copying(&self, first: &Self, copies: Seq<Planned>, f0: Files, from: int, to: int)
        requires
            first.ready(), first.as_it_was(self), first.words() == self.words(), from <= to,
            plans(first.seen(first.words()), copies, from, to, to), copies.len() <= first.free_records.len(),
        ensures forall|now: spec_fn(int) -> Content| #[trigger] only_taken(first.free_records@, copies.len() as int, f0.copies, now)
            ==> self.changing(self.words(), f0, from, to, self.words(), Files { copies: now, ..f0 }, to,
                slots_of(copies, first.free_records@), done()),
    {
        let slot = slots_of(copies, first.free_records@);
        slots_fit(first, copies, from, to);
        first.only_records(self.words(), self.words());
        assert(self.seen(self.words()) == first.seen(self.words()));
        assert forall|now: spec_fn(int) -> Content| #[trigger] only_taken(first.free_records@, copies.len() as int, f0.copies, now)
            implies self.changing(self.words(), f0, from, to, self.words(), Files { copies: now, ..f0 }, to, slot, done()) by {
            first.others_same(copies, f0, now, from, to);
        }
    }

    /// While they are recorded.
    pub(super) proof fn while_recording(&self, first: &Self, copies: Seq<Planned>, f0: Files, f: Files, from: int, to: int, made: int, fail: int)
        requires
            first.ready(), first.as_it_was(self), first.words() == self.words(), from <= to,
            plans(first.seen(first.words()), copies, from, to, to), copies.len() <= first.free_records.len(),
            0 <= made <= copies.len(), fail == if made < copies.len() { copies[made].block as int } else { to },
            f == (Files { copies: f.copies, ..f0 }), only_taken(first.free_records@, copies.len() as int, f0.copies, f.copies),
            made_whole(copies, first.free_records@, made, f),
        ensures
            from <= fail <= to, self.copies_made(self.words(), from, to, fail, slots_of(copies, first.free_records@), f),
            forall|v: Seq<u64>, reached: spec_fn(int) -> nat| #[trigger] first.recording(copies, first.words(), from, to, v, fail, reached)
                ==> self.changing(self.words(), f0, from, to, v, f, fail, slots_of(copies, first.free_records@), reached),
    {
        let (s, free) = (first.seen(first.words()), first.free_records@);
        let slot = slots_of(copies, free);
        slots_fit(first, copies, from, to);
        assert(self.seen(self.words()) == s);
        if made < copies.len() { assert(s.planned(from, to, copies[made].block as int)); }
        assert forall|b: int| #[trigger] s.planned(from, to, b) && b < fail implies is_of_image(f, b, (f.copies)(slot(b))) by {
            let i = choose|i: int| 0 <= i < copies.len() && (#[trigger] copies[i]).block == b;
            assert(slot(copies[i].block as int) == free[copy_slot(free.len() as int, i)]);
            assert(i < made);
        }
        first.others_same(copies, f0, f.copies, from, to);
    }

    /// What a record is does not rest on the files.
    pub(super) proof fn same_recording(&self, first: &Self, copies: Seq<Planned>, from: int, to: int, fail: int)
        requires
            self.as_it_was(first), self.words() == first.words(), self.free_records == first.free_records,
        ensures forall|v: Seq<u64>, reached: spec_fn(int) -> nat| #[trigger] self.recording(copies, self.words(), from, to, v, fail, reached)
            == first.recording(copies, first.words(), from, to, v, fail, reached),
    {
    }

    /// While the bits are set: `now` has the records.
    pub(super) proof fn while_setting(&self, first: &Self, now: &Self, copies: Seq<Planned>, f0: Files, f: Files, from: int, to: int, fail: int)
        requires
            first.as_it_was(self), first.words() == self.words(), now.as_it_was(first), now.ready(),
            self.changing(self.words(), f0, from, to, self.words(), f, fail, slots_of(copies, first.free_records@), done()),
            self.copies_made(self.words(), from, to, fail, slots_of(copies, first.free_records@), f),
            first.recording(copies, first.words(), from, to, now.words(), fail, done()),
        ensures
            forall|v: Seq<u64>, reached: spec_fn(int) -> nat| #[trigger] now.setting(now.words(), v, from, fail, reached)
                ==> self.changing(self.words(), f0, from, to, v, f, fail, slots_of(copies, first.free_records@), reached),
            forall|v: Seq<u64>| #[trigger] now.setting(now.words(), v, from, fail, done())
                ==> self.changed(self.words(), f0, from, to, v, f, fail, slots_of(copies, first.free_records@)),
    {
        let slot = slots_of(copies, first.free_records@);
        let (s, r1) = (self.seen(self.words()), now.region_in(now.words()));
        assert(first.seen(first.words()) == s);
        assert(r1 == s.recording(from, to, fail, slot, |b: int| 0nat, done()));
        assert(unset(r1, from, fail) =~= unset(s.region, from, fail));
        assert forall|v: Seq<u64>, reached: spec_fn(int) -> nat| #[trigger] now.setting(now.words(), v, from, fail, reached)
            implies self.changing(self.words(), f0, from, to, v, f, fail, slot, reached)
                && self.region_in(v) == s.recording(from, to, fail, slot, |b: int| 0nat, done()).setting(unset(s.region, from, fail), reached) by {
            self.framed_on(self.words(), now.words(), v);
        }
    }
}

// ---- bits ----

pub(super) proof fn bit_there(x: u64, k: u64)
    requires k < 64,
    ensures (x >> k) & 1 == 0 || (x >> k) & 1 == 1, (x >> k) & 1 == 1 <==> bit(x, k as int),
{
    assert((x >> k) & 1 == 0 || (x >> k) & 1 == 1) by (bit_vector);
    assert((x >> k) & 1 == 1 <==> x & (1u64 << k) != 0) by (bit_vector) requires k < 64;
}

/// The bits of `x` below `k` are 0.
pub(super) proof fn none_there(x: u64, k: u64)
    requires 0 < k <= 64, x << ((64 - k) as u64) == 0,
    ensures forall|j: int| 0 <= j < k ==> !#[trigger] bit(x, j),
{
    let up = (64 - k) as u64;
    assert forall|j: int| 0 <= j < k implies !#[trigger] bit(x, j) by {
        let j = j as u64;
        assert(x & (1u64 << j) == 0) by (bit_vector) requires x << up == 0, up < 64, j < 64 - up;
    }
}

} // verus!
