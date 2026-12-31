//! The proofs of what `spec`(super::spec) states: steps that the
//! functions in `intent.rs` call, and what holds in the middle of their
//! loops. Nothing here needs a review as a statement; the verifier
//! checks all of it.

use vstd::prelude::*;
#[cfg(verus_keep_ghost)]
use vstd::{
    arithmetic::{div_mod::*, mul::*},
    bits::nat_count_ones,
};

use super::{spec::State, IntentMap, Shape};
#[cfg(verus_keep_ghost)]
use super::{spec::*, Base, SyncToken, Write, PAGE, PER_PAGE, WORDS_PER_PAGE};
#[cfg(verus_keep_ghost)]
use crate::maps::spec::bit;

verus! {

pub(super) proof fn rounded_up(all: int, of: int)
    requires 0 <= all, 0 < of,
    ensures
        all / of + (if all % of == 0 { 0int } else { 1 }) == (all + of - 1) / of,
        0 <= (all + of - 1) / of <= all,
{
    lemma_fundamental_div_mod(all, of);
    let (q, m) = (all / of, all % of);
    lemma_div_pos_is_pos(all, of);
    assert(q <= of * q && (of > 1 && q > 0 ==> q < of * q)) by (nonlinear_arith) requires 0 <= q, 0 < of;
    if m == 0 {
        assert(all + of - 1 == q * of + (of - 1)) by (nonlinear_arith) requires all == of * q;
        lemma_fundamental_div_mod_converse(all + of - 1, of, q, of - 1);
    } else {
        assert(all + of - 1 == (q + 1) * of + (m - 1)) by (nonlinear_arith) requires all == of * q + m;
        lemma_fundamental_div_mod_converse(all + of - 1, of, q + 1, m - 1);
    }
}

// Regions and blocks.
impl Shape {
    pub(super) proof fn region_inside(&self, r: int)
        requires self.region_blocks > 0, 0 <= r < self.region_count(),
        ensures 0 <= r * self.region_blocks < self.blocks,
    {
        let of = self.region_blocks as int;
        lemma_fundamental_div_mod(self.blocks + of - 1, of);
        lemma_mul_inequality(r + 1, self.region_count(), of);
        lemma_mul_is_distributive_add_other_way(of, r, 1);
        lemma_mul_nonnegative(r, of);
        lemma_mul_is_commutative(of, self.region_count());
    }

    pub(super) proof fn touched_between(&self, first: int, count: int, end: int)
        requires
            self.region_blocks > 0, 0 <= first, 0 <= count,
            end == if first + count < self.blocks { first + count } else { self.blocks as int },
        ensures
            count == 0 || first >= end ==> forall|r: int| !#[trigger] self.touched(first, count).contains(r),
            count > 0 && first < end ==> {
                &&& 0 <= first / (self.region_blocks as int) <= (end - 1) / (self.region_blocks as int) < self.region_count()
                &&& forall|r: int| #[trigger] self.touched(first, count).contains(r)
                    <==> first / (self.region_blocks as int) <= r <= (end - 1) / (self.region_blocks as int)
            },
    {
        let of = self.region_blocks as int;
        if count > 0 && first < end {
            lemma_div_is_ordered(first, end - 1, of);
            lemma_div_pos_is_pos(first, of);
            lemma_div_is_ordered(end - 1 + of, self.blocks + of - 1, of);
            lemma_div_plus_one(end - 1, of);
            assert forall|r: int| first / of <= r <= (end - 1) / of implies #[trigger] self.touched(first, count).contains(r) by {
                lemma_fundamental_div_mod(first, of);
                lemma_fundamental_div_mod(end - 1, of);
                if r == first / of {
                    assert(self.touched(first, count).contains(first / of));
                } else {
                    lemma_mul_inequality(first / of + 1, r, of);
                    lemma_mul_inequality(r, (end - 1) / of, of);
                    lemma_mul_is_distributive_add_other_way(of, first / of, 1);
                    lemma_mul_is_commutative(of, first / of);
                    lemma_mul_is_commutative(of, (end - 1) / of);
                    lemma_div_by_multiple(r, of);
                    let b = r * of;
                    assert(first <= b < first + count && 0 <= b < self.blocks && b / of == r);
                }
            }
            assert forall|r: int| #[trigger] self.touched(first, count).contains(r) implies first / of <= r <= (end - 1) / of by {
                let b = choose|b: int| first <= b < first + count && 0 <= b < self.blocks && #[trigger] (b / of) == r;
                lemma_div_is_ordered(first, b, of);
                lemma_div_is_ordered(b, end - 1, of);
            }
        }
    }

    /// The file's length is far from the end of a `u64`.
    pub(super) proof fn few_pages(&self)
        requires self.region_blocks > 0,
        ensures 0 <= self.region_count(), 0 <= self.page_count(), (self.page_count() + 1) * PAGE < u64::MAX,
    {
        rounded_up(self.blocks as int, self.region_blocks as int);
    }

    /// Region `r` has a place in the vectors of bits.
    pub(super) proof fn has_place(&self, r: int)
        requires self.region_blocks > 0, 0 <= r < self.region_count(),
        ensures 1 <= page_of(r) <= self.page_count(), 0 <= word_of(r) < self.page_count() * WORDS_PER_PAGE,
    {
    }
}

// Bits.

pub(super) proof fn none_set(bits: Seq<u64>)
    requires forall|i: int| 0 <= i < bits.len() ==> #[trigger] bits[i] == 0,
    ensures regions_in(bits) == ISet::<int>::empty(), regions_in(bits) == ISet::new(|r: int| 0 <= r < 0),
{
    assert forall|r: int| !#[trigger] regions_in(bits).contains(r) by {
        let k = bit_of(r) as u64;
        assert(0u64 & (1u64 << k) == 0) by (bit_vector);
    }
    assert(regions_in(bits) =~= ISet::empty());
    assert(regions_in(bits) =~= ISet::new(|r: int| 0 <= r < 0));
}

pub(super) proof fn put_bit(bits: Seq<u64>, r: int)
    requires 0 <= r, word_of(r) < bits.len(),
    ensures regions_in(bits.update(word_of(r), bits[word_of(r)] | (1u64 << (bit_of(r) as u64)))) == regions_in(bits).insert(r),
{
    let (w, k) = (bits[word_of(r)], bit_of(r) as u64);
    let n = bits.update(word_of(r), w | (1u64 << k));
    assert forall|s: int| #[trigger] regions_in(n).contains(s) == regions_in(bits).insert(r).contains(s) by {
        let j = bit_of(s) as u64;
        assert((w | (1u64 << k)) & (1u64 << j) != 0 <==> w & (1u64 << j) != 0 || j == k) by (bit_vector) requires j < 64, k < 64;
    }
    assert(regions_in(n) =~= regions_in(bits).insert(r));
}

pub(super) proof fn take_bit(bits: Seq<u64>, r: int)
    requires 0 <= r, word_of(r) < bits.len(),
    ensures regions_in(bits.update(word_of(r), bits[word_of(r)] & !(1u64 << (bit_of(r) as u64)))) == regions_in(bits).remove(r),
{
    let (w, k) = (bits[word_of(r)], bit_of(r) as u64);
    let n = bits.update(word_of(r), w & !(1u64 << k));
    assert forall|s: int| #[trigger] regions_in(n).contains(s) == regions_in(bits).remove(r).contains(s) by {
        let j = bit_of(s) as u64;
        assert((w & !(1u64 << k)) & (1u64 << j) != 0 <==> w & (1u64 << j) != 0 && j != k) by (bit_vector) requires j < 64, k < 64;
    }
    assert(regions_in(n) =~= regions_in(bits).remove(r));
}

// Counting.

pub(super) proof fn tally_none(regions: ISet<int>, from: int, to: int)
    requires forall|r: int| from <= r < to ==> !regions.contains(r),
    ensures tally(regions, from, to) == 0,
    decreases to - from,
{
    if from < to {
        tally_none(regions, from, to - 1);
    }
}

/// Nothing is counted from `to` on.
pub(crate) proof fn tally_past(regions: ISet<int>, from: int, to: int, end: int)
    requires from <= to <= end, forall|r: int| to <= r < end ==> !regions.contains(r),
    ensures tally(regions, from, end) == tally(regions, from, to),
    decreases end - to,
{
    if to < end {
        tally_past(regions, from, to, end - 1);
    }
}

/// Where every region is named, all are counted.
pub(super) proof fn tally_all(regions: ISet<int>, from: int, to: int)
    requires from <= to, forall|r: int| from <= r < to ==> regions.contains(r),
    ensures tally(regions, from, to) == to - from,
    decreases to - from,
{
    if from < to {
        tally_all(regions, from, to - 1);
    }
}

/// One more region counts once, and not at all if it is named already.
pub(super) proof fn tally_insert(regions: ISet<int>, r: int, to: int)
    requires 0 <= r < to,
    ensures
        tally(regions.insert(r), 0, to) == tally(regions, 0, to) + if regions.contains(r) { 0nat } else { 1 },
        tally(regions.insert(r), 0, to) <= to,
{
    let more = regions.insert(r);
    tally_same(regions, more, 0, r);
    tally_same(regions, more, r + 1, to);
    tally_join(regions, 0, r + 1, to);
    tally_join(more, 0, r + 1, to);
    tally_most(more, 0, to);
}

/// Regions `from..to`.
pub open spec fn between(from: int, to: int) -> ISet<int> {
    ISet::new(|r: int| from <= r < to)
}

/// One more region adds its page.
pub(super) proof fn pages_insert(regions: ISet<int>, r: int)
    ensures pages_of(regions.insert(r)) == pages_of(regions).insert(page_of(r)),
{
    let more = regions.insert(r);
    assert forall|p: int| #[trigger] pages_of(regions).insert(page_of(r)).contains(p) implies pages_of(more).contains(p) by {
        if p == page_of(r) {
            assert(more.contains(r));
        } else {
            let s = choose|s: int| #[trigger] regions.contains(s) && page_of(s) == p;
            assert(more.contains(s));
        }
    }
    assert forall|p: int| #[trigger] pages_of(more).contains(p) implies pages_of(regions).insert(page_of(r)).contains(p) by {
        let s = choose|s: int| #[trigger] more.contains(s) && page_of(s) == p;
        assert(s == r || regions.contains(s));
    }
    assert(pages_of(more) =~= pages_of(regions).insert(page_of(r)));
}

pub(crate) proof fn tally_same(a: ISet<int>, b: ISet<int>, from: int, to: int)
    requires forall|r: int| from <= r < to ==> a.contains(r) == b.contains(r),
    ensures tally(a, from, to) == tally(b, from, to),
    decreases to - from,
{
    if from < to {
        tally_same(a, b, from, to - 1);
    }
}

pub(crate) proof fn tally_join(regions: ISet<int>, from: int, mid: int, to: int)
    requires from <= mid <= to,
    ensures tally(regions, from, to) == tally(regions, from, mid) + tally(regions, mid, to),
    decreases to - mid,
{
    if mid < to {
        tally_join(regions, from, mid, to - 1);
    }
}

/// The set bits of `w` from bit `k` on are those of `w >> k`.
pub(crate) proof fn ones_from(w: u64, regions: ISet<int>, first: int, k: int)
    requires 0 <= k <= 64, forall|i: int| 0 <= i < 64 ==> #[trigger] regions.contains(first + i) == bit(w, i),
    ensures tally(regions, first + k, first + 64) == if k < 64 { nat_count_ones((w >> (k as u64)) as nat) } else { 0 },
    decreases 64 - k,
{
    if k < 64 {
        ones_from(w, regions, first, k + 1);
        tally_join(regions, first + k, first + k + 1, first + 64);
        let j = k as u64;
        let x = w >> j;
        assert(x % 2 == if w & (1u64 << j) != 0 { 1u64 } else { 0 } && (j < 63 ==> x / 2 == w >> ((j + 1) as u64)) && (j == 63 ==> x < 2)) by (bit_vector)
            requires j < 64, x == w >> j;
        assert(regions.contains(first + k) == bit(w, k));
        assert(tally(regions, first + k, first + k) == 0);
        assert(tally(regions, first + k, first + k + 1) == if bit(w, k) { 1nat } else { 0 });
        assert(nat_count_ones(x as nat) == (x % 2) as nat + nat_count_ones((x / 2) as nat));
        if k == 63 {
            assert(nat_count_ones(0) == 0);
        }
    }
}

/// The 64 regions from `r` on, whose bit is a word's first, lie in that
/// word. By itself, since the solver sometimes gives up on it among the
/// facts that `tally_word` has.
proof fn same_word(r: int, i: int)
    requires 0 <= r, r % (PER_PAGE as int) % 64 == 0, r % (PER_PAGE as int) + 64 <= PER_PAGE, 0 <= i < 64,
    ensures word_of(r + i) == word_of(r), bit_of(r + i) == i,
{
    let of = PER_PAGE as int;
    lemma_fundamental_div_mod(r, of);
    lemma_fundamental_div_mod_converse(r + i, of, r / of, r % of + i);
}

/// A whole word's regions are counted by its set bits.
pub(super) proof fn tally_word(bits: Seq<u64>, r: int)
    requires 0 <= r, r % (PER_PAGE as int) % 64 == 0, r % (PER_PAGE as int) + 64 <= PER_PAGE, word_of(r) < bits.len(),
    ensures
        tally(regions_in(bits), 0, r + 64) == tally(regions_in(bits), 0, r) + nat_count_ones(bits[word_of(r)] as nat),
        nat_count_ones(bits[word_of(r)] as nat) <= 64,
{
    let w = bits[word_of(r)];
    assert forall|i: int| 0 <= i < 64 implies #[trigger] regions_in(bits).contains(r + i) == bit(w, i) by {
        same_word(r, i);
    }
    ones_from(w, regions_in(bits), r, 0);
    assert(w >> 0u64 == w) by (bit_vector);
    tally_join(regions_in(bits), 0, r, r + 64);
    tally_most(regions_in(bits), r, r + 64);
}

pub(crate) proof fn tally_most(regions: ISet<int>, from: int, to: int)
    requires from <= to,
    ensures tally(regions, from, to) <= to - from,
    decreases to - from,
{
    if from < to {
        tally_most(regions, from, to - 1);
    }
}

// The middle of loops.
impl IntentMap {
    /// Every field but those that a write or a sync's end changes.
    pub(super) open(super) spec fn otherwise(&self, old: &IntentMap) -> bool {
        &&& self.shape == old.shape && self.token == old.token && self.base == old.base && self.bits == old.bits
        &&& self.running == old.running && self.begun == old.begun
    }

    /// The pages before `page` are written.
    pub(super) open(super) spec fn written_until(&self, old: &IntentMap, page: int) -> bool {
        let done = |p: int| p < page && old.dirty[p];
        &&& self.otherwise(old)
        &&& forall|p: int| 0 <= p < self.dirty.len() ==> #[trigger] self.dirty[p] == (p >= page && old.dirty[p])
        &&& forall|i: int| 0 <= i < self.durable.len() ==> #[trigger] self.durable[i]
            == if done(i / (WORDS_PER_PAGE as int) + 1) { old.durable[i] & old.bits[i] } else { old.durable[i] }
        &&& forall|p: int| 0 <= p < self.unsynced.len() ==> if done(p + 1) {
            (#[trigger] self.unsynced[p]) matches Some(words)
                && words@ == old.bits@.subrange(p * WORDS_PER_PAGE, p * WORDS_PER_PAGE + WORDS_PER_PAGE)
        } else {
            self.unsynced[p] == old.unsynced[p]
        }
        &&& forall|p: int| 0 <= p < self.syncing.len() ==> if done(p + 1) && old.syncing[p] is Some {
            (#[trigger] self.syncing[p]) matches Some(words) && words.len() == WORDS_PER_PAGE
                && forall|i: int| 0 <= i < WORDS_PER_PAGE ==> #[trigger] words[i] == old.syncing[p]->0[i] & old.bits[p * WORDS_PER_PAGE + i]
        } else {
            self.syncing[p] == old.syncing[p]
        }
    }

    /// The records of the first `page` pages are used.
    pub(super) open(super) spec fn synced_until(&self, old: &IntentMap, page: int, ok: bool) -> bool {
        &&& self.otherwise(old) && self.dirty == old.dirty && self.unsynced == old.unsynced
        &&& forall|p: int| 0 <= p < self.syncing.len() ==> #[trigger] self.syncing[p] == if p < page { None } else { old.syncing[p] }
        &&& forall|i: int| 0 <= i < self.durable.len() ==> #[trigger] self.durable[i]
            == if ok && i / (WORDS_PER_PAGE as int) < page && old.syncing[i / (WORDS_PER_PAGE as int)] is Some {
                old.durable[i] | old.syncing[i / (WORDS_PER_PAGE as int)]->0[i % (WORDS_PER_PAGE as int)]
            } else {
                old.durable[i]
            }
    }

    /// Whether a region of page `page` is in the record of the sync.
    pub(super) proof fn recorded_on(&self, page: int)
        requires self.wf(), 1 <= page <= self.syncing.len(),
        ensures pages_of(regions_recorded(self.syncing@)).contains(page) <==> self.syncing[page - 1] is Some
            && exists|k: int| 0 <= k < PER_PAGE && #[trigger] bit(self.syncing[page - 1]->0[k / 64], k % 64),
    {
        let regions = regions_recorded(self.syncing@);
        if let Some(words) = self.syncing[page - 1] {
            if exists|k: int| 0 <= k < PER_PAGE && #[trigger] bit(words[k / 64], k % 64) {
                let k = choose|k: int| 0 <= k < PER_PAGE && #[trigger] bit(words[k / 64], k % 64);
                let r = (page - 1) * PER_PAGE + k;
                assert(page_of(r) == page && r % (PER_PAGE as int) == k);
                assert(regions.contains(r));
            }
        }
        if pages_of(regions).contains(page) {
            let r = choose|r: int| #[trigger] regions.contains(r) && page_of(r) == page;
            let k = r % (PER_PAGE as int);
            assert(bit(self.syncing[page - 1]->0[k / 64], k % 64));
        }
    }
}

/// `and` keeps the bits that both words have, and `or` those that one has.
pub(super) proof fn and_or()
    ensures
        forall|a: u64, b: u64, i: int| 0 <= i < 64 ==> #[trigger] bit(a & b, i) == (bit(a, i) && bit(b, i)),
        forall|a: u64, b: u64, i: int| 0 <= i < 64 ==> #[trigger] bit(a | b, i) == (bit(a, i) || bit(b, i)),
{
    assert forall|a: u64, b: u64, i: int| 0 <= i < 64 implies #[trigger] bit(a & b, i) == (bit(a, i) && bit(b, i)) by {
        let k = i as u64;
        assert((a & b) & (1u64 << k) != 0 <==> a & (1u64 << k) != 0 && b & (1u64 << k) != 0) by (bit_vector);
    }
    assert forall|a: u64, b: u64, i: int| 0 <= i < 64 implies #[trigger] bit(a | b, i) == (bit(a, i) || bit(b, i)) by {
        let k = i as u64;
        assert((a | b) & (1u64 << k) != 0 <==> a & (1u64 << k) != 0 || b & (1u64 << k) != 0) by (bit_vector);
    }
}

impl State {
    pub(super) open(super) spec fn writes_until(self, pages: Seq<int>, writes: Seq<Write>, page: int) -> bool {
        &&& pages.len() == writes.len()
        &&& forall|i: int, j: int| 0 <= i < j < pages.len() ==> pages[i] < pages[j]
        &&& forall|p: int| self.dirty.contains(p) && p < page <==> #[trigger] pages.contains(p)
        &&& forall|i: int| 0 <= i < pages.len() ==> self.is_write(#[trigger] pages[i], writes[i])
    }

    /// One more page is written.
    pub(super) proof fn one_more(self, pages: Seq<int>, writes: Seq<Write>, page: int, write: Write)
        requires self.writes_until(pages, writes, page), self.dirty.contains(page), self.is_write(page, write),
        ensures self.writes_until(pages.push(page), writes.push(write), page + 1),
    {
        let more = pages.push(page);
        assert forall|p: int| #[trigger] more.contains(p) <==> pages.contains(p) || p == page by {
            if pages.contains(p) {
                assert(more[pages.index_of(p)] == p);
            }
            assert(more[pages.len() as int] == page);
        }
        assert forall|i: int| 0 <= i < pages.len() implies #[trigger] pages[i] < page by {
            assert(pages.contains(pages[i]));
        }
    }
}

// The theorems.

/// What holds between a map and its file after any calls.
spec fn holds(w: World) -> bool {
    let World { map, disk } = w;
    &&& w.safe()
    &&& forall|p: int| 0 <= #[trigger] (disk.sure)(p) <= (disk.log)(p).len()
    &&& forall|m: Seq<u8>, i: int, p: int| (disk.syncs)(m, i) is Some ==> 0 <= #[trigger] ((disk.syncs)(m, i)->0)(p) <= (disk.log)(p).len()
    &&& forall|r: int| #[trigger] map.unsynced.contains(r) ==> (disk.fresh)(page_of(r)) && (disk.log)(page_of(r)).len() > 0
        && (disk.log)(page_of(r)).last().contains(r)
    &&& map.syncing matches Some(s) ==> (disk.syncs)(map.token, map.begun) is Some && disk.synced(map.token, map.begun).keeps(s)
}

/// A disk that is sure of more writes keeps what it kept.
proof fn more_sure(a: Disk, b: Disk, regions: ISet<int>)
    requires a.log == b.log, a.keeps(regions), forall|p: int| 0 <= #[trigger] (a.sure)(p) <= (b.sure)(p),
    ensures b.keeps(regions),
{
    assert forall|r: int, left: ISet<int>| regions.contains(r) && #[trigger] b.may_hold(page_of(r), left) implies #[trigger] left.contains(r) by {
        assert((a.sure)(page_of(r)) <= (b.sure)(page_of(r)));
        assert(a.may_hold(page_of(r), left));
    }
}

proof fn holds_after(w: World, steps: Seq<Step>)
    requires holds(w),
    ensures holds(w.after(steps)),
    decreases steps.len(),
{
    if steps.len() > 0 {
        holds_after(w, steps.drop_last());
        holds_step(w.after(steps.drop_last()), steps.last());
    }
}

proof fn holds_step(w: World, step: Step)
    requires holds(w),
    ensures holds(w.step(step)),
{
    let n = w.step(step);
    let (map, disk) = (w.map, w.disk);
    match step {
        Step::WriteBegin => {
            assert forall|p: int| map.dirty.contains(p) implies (#[trigger] (n.disk.log)(p)).drop_last() == (disk.log)(p) by {
                assert((n.disk.log)(p).drop_last() =~= (disk.log)(p));
            }
            write_is_safe(w, disk.sure, map.durable);
            assert((Disk { sure: disk.sure, ..n.disk }) == n.disk);
            if map.syncing is Some {
                let then = disk.synced(map.token, map.begun);
                assert(Disk { sure: then.sure, ..disk } == then);
                write_is_safe(w, then.sure, map.syncing->0);
                assert(n.disk.synced(map.token, map.begun).sure =~= then.sure);
                assert(Disk { sure: then.sure, ..n.disk } == n.disk.synced(map.token, map.begun));
            }
        },
        Step::SyncBegin => {
            if map.may_sync() {
                more_sure(disk, n.disk, map.durable);
                let then = n.disk.synced(map.token, map.begun + 1);
                assert forall|r: int, left: ISet<int>| map.unsynced.contains(r) && #[trigger] then.may_hold(page_of(r), left)
                    implies #[trigger] left.contains(r) by {
                    let log = (disk.log)(page_of(r));
                    assert((then.sure)(page_of(r)) == log.len());
                    let i = choose|i: int| log.len() - 1 <= i < log.len() && #[trigger] log[i] == left;
                    assert(log[i] == log.last());
                }
            }
        },
        Step::Synced { token, ok } => {
            if ok {
                more_sure(disk, n.disk, map.durable);
                if map.syncing is Some {
                    let then = disk.synced(map.token, map.begun);
                    more_sure(then, n.disk.synced(map.token, map.begun), map.syncing->0);
                    if map.ends(token) {
                        assert(n.disk == then);
                    }
                }
            }
        },
        _ => {},
    }
}

/// A write keeps what the disk is sure to name, whichever of the writes
/// before it a sync has covered.
proof fn write_is_safe(w: World, sure: spec_fn(int) -> int, regions: ISet<int>)
    requires
        forall|p: int| 0 <= #[trigger] sure(p) <= (w.disk.log)(p).len(),
        (Disk { sure, ..w.disk }).keeps(regions),
    ensures (Disk { sure, ..w.step(Step::WriteBegin).disk }).keeps(w.map.narrowed(regions)),
{
    let n = w.step(Step::WriteBegin);
    let (a, b) = (Disk { sure, ..w.disk }, Disk { sure, ..n.disk });
    assert forall|r: int, left: ISet<int>| w.map.narrowed(regions).contains(r) && #[trigger] b.may_hold(page_of(r), left)
        implies #[trigger] left.contains(r) by {
        let p = page_of(r);
        assert(regions.contains(r));
        if !a.may_hold(p, left) {
            let (before, after) = ((w.disk.log)(p), (n.disk.log)(p));
            let i = choose|i: int| sure(p) - 1 <= i < after.len() && #[trigger] after[i] == left;
            assert(i < before.len() ==> (a.log)(p)[i] == left);
            assert(i == before.len() && w.map.dirty.contains(p));
            assert(left.contains(r));
        }
    }
}

pub(super) proof fn safe_after(shape: Shape, token: [u8; 16], base: Option<Base>, bits: ISet<int>, steps: Seq<Step>)
    ensures
        World::new(shape, token).after(steps).safe(),
        World::found(shape, token, base, bits).after(steps).safe(),
{
    holds_after(World::new(shape, token), steps);
    holds_after(World::found(shape, token, base, bits), steps);
}

pub(super) proof fn round(map: State, first: int, count: int, token: SyncToken)
    requires map.may_sync(), map.set(first, count).written().sync_begun().ends(token),
    ensures map.set(first, count).written().sync_begun().synced(token, true).covers(first, count),
{
    let touched = map.shape.touched(first, count);
    let after = map.set(first, count);
    assert forall|r: int| #[trigger] touched.contains(r) && !map.durable.contains(r) implies after.dirty.contains(page_of(r)) by {
        assert(touched.difference(map.durable).contains(r));
    }
}

} // verus!
