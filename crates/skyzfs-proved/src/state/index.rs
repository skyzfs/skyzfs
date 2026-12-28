//! Where each block's records are: the cut state's index in memory.
//!
//! A change asks for every block that it copies whether a record of it is
//! there already, and a reader of a held cut asks which. The records lie in
//! the region by their slot, so this says which slots have one of a block.
//! A start makes it again from the region.
//!
//! It is a hash table of our own, in three vectors, and not a map of the
//! standard library: the verifier has no specification of `BTreeMap::entry`,
//! and one that we wrote would be assumed. The slots of a bucket are a chain:
//! its first is in `heads`, and the one after a slot in `next`, both by the
//! slot plus one, with 0 for none. The block is not kept here. A bucket may
//! have slots of other blocks too, so who walks a chain looks at the record.
//! `used` has a bit for each slot that has a record, for a pass over them all
//! in the order of the slots.
//!
//! # What it costs
//!
//! Two words for a slot, and a bit; a page of it takes memory once a record
//! of it was there. Between one and two slots go to a bucket when all are
//! used. The multiplier comes from the state's name, which is random, so no
//! order of blocks makes long chains but by chance. It is not the name as it
//! is: a multiplier with a pattern in it (`5a5a...`, as a test's name has)
//! sends most blocks to a few buckets.

use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
use {
    super::{proof::set_bit, spec::*},
    crate::maps::proof::no_bits,
};

verus! {

/// The index: see the [module documentation](self).
pub struct Index {
    /// The multiplier, and how far a product is shifted: which bucket a
    /// block has.
    mix: u64,
    shift: u32,
    heads: Vec<usize>,
    next: Vec<usize>,
    used: Vec<u64>,
    /// For the proof: the block of each slot's record, and each bucket's
    /// chain.
    #[allow(dead_code, reason = "the proofs read them")]
    blocks: Ghost<Seq<Option<u64>>>,
    #[allow(dead_code, reason = "the proofs read them")]
    chains: Ghost<Seq<Seq<int>>>,
}

/// Slot `chain[i]` plus one, or 0 past the end.
pub open spec fn link(chain: Seq<int>, i: int) -> int {
    if i < chain.len() { chain[i] + 1 } else { 0 }
}

impl Index {
    /// The block of the record in each slot, if it has one.
    pub closed spec fn view(&self) -> Seq<Option<u64>> {
        self.blocks@
    }

    spec fn bucket(&self, block: u64) -> int {
        ((vstd::wrapping::u64_specs::wrapping_mul(block, self.mix) >> self.shift) & ((self.heads.len() - 1) as u64)) as int
    }

    /// The slots that a walk for `block` comes to, in order.
    pub closed spec fn chain(&self, block: u64) -> Seq<int> {
        self.chains@[self.bucket(block)]
    }

    /// Slot `i` of bucket `h` has a record of a block of that bucket, and
    /// leads to the next.
    spec fn linked(&self, h: int, i: int) -> bool {
        let (chain, slot) = (self.chains@[h], self.chains@[h][i]);
        &&& 0 <= slot < self@.len()
        &&& self@[slot] matches Some(block) && self.bucket(block) == h
        &&& self.next@[slot] == link(chain, i + 1)
    }

    /// Whether everything in it fits together.
    pub closed spec fn wf(&self) -> bool {
        &&& usize::BITS == 64 && self.shift < 64
        &&& 0 < self.heads.len() == self.chains@.len()
        &&& self.next.len() == self@.len() < usize::MAX
        &&& self.used.len() == (self@.len() + 63) / 64
        &&& forall|h: int| 0 <= h < self.heads.len() ==> #[trigger] self.heads@[h] == link(self.chains@[h], 0)
        &&& forall|h: int, i: int| 0 <= h < self.heads.len() && 0 <= i < self.chains@[h].len() ==> #[trigger] self.linked(h, i)
        &&& forall|h: int| 0 <= h < self.heads.len() ==> (#[trigger] self.chains@[h]).no_duplicates()
        &&& forall|slot: int| 0 <= slot < self@.len() ==>
            (#[trigger] self@[slot] matches Some(block) ==> self.chains@[self.bucket(block)].contains(slot))
        &&& forall|slot: int| 0 <= slot < self@.len() ==> #[trigger] has_bit(self.used@, slot) == self@[slot] is Some
    }

    /// The index of `capacity` slots with no record. `seed` is a random
    /// number.
    pub(super) fn new(capacity: usize, seed: u64) -> (index: Self)
        requires usize::BITS == 64, capacity < usize::MAX,
        ensures index.wf(), index@ == Seq::new(capacity as nat, |i: int| None::<u64>),
    {
        let (mut buckets, mut shift): (usize, u32) = (2, 63);
        while buckets <= capacity / 2 && shift > 1
            invariant buckets == 2 || 2 < buckets <= capacity, shift < 64,
            decreases shift,
        {
            buckets *= 2;
            shift -= 1;
        }
        proof { no_bits(); }
        Self {
            // 2^64 by the golden ratio, which is odd.
            mix: (seed ^ (seed >> 32)).wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1,
            shift,
            heads: vec![0; buckets],
            next: vec![0; capacity],
            used: vec![0; capacity / 64 + if capacity.is_multiple_of(64) { 0 } else { 1 }],
            blocks: Ghost(Seq::new(capacity as nat, |i: int| None)),
            chains: Ghost(Seq::new(buckets as nat, |h: int| Seq::empty())),
        }
    }

    fn bucket_of(&self, block: u64) -> (bucket: usize)
        requires self.wf(),
        ensures bucket == self.bucket(block), bucket < self.heads.len(),
    {
        let (hash, last) = (block.wrapping_mul(self.mix) >> self.shift, (self.heads.len() - 1) as u64);
        proof { assert(hash & last <= last) by (bit_vector); }
        (hash & last) as usize
    }

    /// The first slot of a walk for `block`, plus one: 0 where there is none.
    pub(super) fn first(&self, block: u64) -> (slot: usize)
        requires self.wf(),
        ensures slot == link(self.chain(block), 0),
    {
        self.heads[self.bucket_of(block)]
    }

    /// The slot after `slot`, likewise, on a walk that is at its `i`th.
    pub(super) fn after(&self, slot: usize, Ghost(block): Ghost<u64>, Ghost(i): Ghost<int>) -> (next: usize)
        requires self.wf(), 0 <= i < self.chain(block).len(), self.chain(block)[i] == slot,
        ensures next == link(self.chain(block), i + 1),
    {
        proof { self.bucket_fits(block); assert(self.linked(self.bucket(block), i)); }
        self.next[slot]
    }

    /// The slots `64 i..64 i + 64` that have a record, a bit each.
    pub(super) fn used_in(&self, i: usize) -> (slots: u64)
        requires self.wf(), i < (self@.len() + 63) / 64,
        ensures forall|slot: int| 64 * i <= slot < 64 * i + 64 && slot < self@.len()
            ==> crate::maps::spec::bit(slots, slot - 64 * i) == #[trigger] self@[slot] is Some,
    {
        proof {
            assert forall|slot: int| 64 * i <= slot < 64 * i + 64 && slot < self@.len()
                implies crate::maps::spec::bit(self.used@[i as int], slot - 64 * i) == #[trigger] self@[slot] is Some by {
                assert(has_bit(self.used@, slot) == self@[slot] is Some);
            }
        }
        self.used[i]
    }

    /// Whether slot `slot` has a record.
    pub(super) fn is_used(&self, slot: usize) -> (used: bool)
        requires self.wf(), slot < self@.len(),
        ensures used == self@[slot as int] is Some,
    {
        let (word, k) = (self.used[slot / 64], (slot % 64) as u64);
        proof {
            assert(has_bit(self.used@, slot as int) == self@[slot as int] is Some);
            assert((word >> k) & 1 == 1 <==> word & (1u64 << k) != 0) by (bit_vector) requires k < 64;
        }
        (word >> k) & 1 == 1
    }

    /// Slot `slot` has a record of `block` now.
    pub(super) fn add(&mut self, slot: usize, block: u64)
        requires old(self).wf(), slot < old(self)@.len(), old(self)@[slot as int] is None,
        ensures final(self).wf(), final(self)@ == old(self)@.update(slot as int, Some(block)),
    {
        let h = self.bucket_of(block);
        let ghost old_self = *self;
        let first = self.heads[h];
        self.next.set(slot, first);
        self.heads.set(h, slot + 1);
        let at = slot / 64;
        let word = self.used[at];
        proof { set_bit(self.used@, slot as int); }
        self.used.set(at, word | (1u64 << (slot as u64 % 64)));
        proof {
            let chain = seq![slot as int] + self.chains@[h as int];
            self.blocks@ = self.blocks@.update(slot as int, Some(block));
            self.chains@ = self.chains@.update(h as int, chain);
            added(old_self, *self, slot as int, block);
        }
    }

    /// Slot `slot`, which had a record of `block`, has none now.
    pub(super) fn remove(&mut self, slot: usize, block: u64)
        requires old(self).wf(), slot < old(self)@.len(), old(self)@[slot as int] == Some(block),
        ensures final(self).wf(), final(self)@ == old(self)@.update(slot as int, None),
    {
        let h = self.bucket_of(block);
        let ghost (old_self, chain) = (*self, self.chains@[h as int]);
        let ghost mut i: int = 0;
        let mut at = self.heads[h];
        // The slot before it plus one, or 0.
        let mut before: usize = 0;
        proof { assert(chain.contains(slot as int)); }
        while at != slot + 1
            invariant
                self.wf(), *self == old_self, h < self.heads.len(), chain == self.chains@[h as int], chain.contains(slot as int),
                slot < self@.len(), 0 <= i <= chain.len(), at == link(chain, i), before == if i == 0 { 0 } else { chain[i - 1] + 1 },
                forall|j: int| 0 <= j < i ==> #[trigger] chain[j] != slot,
            ensures at == slot + 1,
            decreases chain.len() - i,
        {
            proof { assert(i < chain.len() && self.linked(h as int, i)); }
            before = at;
            at = self.next[at - 1];
            proof { i = i + 1; }
        }
        proof {
            assert(self.linked(h as int, i) && chain[i] == slot);
            if i > 0 { assert(self.linked(h as int, i - 1)); }
        }
        let after = self.next[slot];
        if before == 0 {
            self.heads.set(h, after);
        } else {
            self.next.set(before - 1, after);
        }
        let at = slot / 64;
        let word = self.used[at];
        proof { clear_bit(self.used@, slot as int); }
        self.used.set(at, word & !(1u64 << (slot as u64 % 64)));
        proof {
            self.blocks@ = self.blocks@.update(slot as int, None);
            self.chains@ = self.chains@.update(h as int, chain.remove(i));
            removed(old_self, *self, slot as int, h as int, i);
        }
    }

    proof fn bucket_fits(&self, block: u64)
        requires self.wf(),
        ensures 0 <= self.bucket(block) < self.heads.len(),
    {
        let (hash, last) = (vstd::wrapping::u64_specs::wrapping_mul(block, self.mix) >> self.shift, (self.heads.len() - 1) as u64);
        assert(hash & last <= last) by (bit_vector);
    }

    /// A walk for `block` comes to every slot that has a record of it, and
    /// each slot that it comes to has a record.
    pub(super) proof fn walk_finds(&self, block: u64)
        requires self.wf(),
        ensures
            forall|slot: int| 0 <= slot < self@.len() && #[trigger] self@[slot] == Some(block) ==> self.chain(block).contains(slot),
            forall|i: int| 0 <= i < self.chain(block).len() ==>
                0 <= #[trigger] self.chain(block)[i] < self@.len() && self@[self.chain(block)[i]] is Some,
            self.chain(block).no_duplicates(),
    {
        self.bucket_fits(block);
        assert forall|i: int| 0 <= i < self.chain(block).len() implies
            0 <= #[trigger] self.chain(block)[i] < self@.len() && self@[self.chain(block)[i]] is Some by {
            assert(self.linked(self.bucket(block), i));
        }
    }
}

/// Bit `c` is cleared, and no other changes.
proof fn clear_bit(bits: Seq<u64>, c: int)
    requires 0 <= c < 64 * bits.len(),
    ensures forall|d: int| 0 <= d < 64 * bits.len() ==>
        #[trigger] has_bit(bits.update(c / 64, bits[c / 64] & !(1u64 << ((c % 64) as u64))), d) == (has_bit(bits, d) && d != c),
{
    let (w, r) = (bits[c / 64], (c % 64) as u64);
    assert forall|d: int| 0 <= d < 64 * bits.len() implies
        #[trigger] has_bit(bits.update(c / 64, w & !(1u64 << r)), d) == (has_bit(bits, d) && d != c) by {
        let k = (d % 64) as u64;
        assert((w & !(1u64 << r)) & (1u64 << k) != 0 <==> w & (1u64 << k) != 0 && k != r) by (bit_vector) requires k < 64, r < 64;
    }
}

proof fn added(old_self: Index, new: Index, slot: int, block: u64)
    requires
        old_self.wf(), 0 <= slot < old_self@.len(), old_self@[slot] is None, new.mix == old_self.mix, new.shift == old_self.shift,
        new.blocks@ == old_self.blocks@.update(slot, Some(block)), new.heads.len() == old_self.heads.len(),
        ({
            let h = old_self.bucket(block);
            &&& 0 <= h < old_self.heads.len()
            &&& new.chains@ == old_self.chains@.update(h, seq![slot] + old_self.chains@[h])
            &&& new.heads@ == old_self.heads@.update(h, (slot + 1) as usize)
            &&& new.next@ == old_self.next@.update(slot, old_self.heads@[h])
        }),
        new.used@.len() == old_self.used@.len(),
        forall|d: int| 0 <= d < 64 * new.used@.len() ==> #[trigger] has_bit(new.used@, d) == (has_bit(old_self.used@, d) || d == slot),
    ensures new.wf(),
{
    let h = old_self.bucket(block);
    let (old_chain, chain) = (old_self.chains@[h], new.chains@[h]);
    assert forall|b: u64| #[trigger] new.bucket(b) == old_self.bucket(b) by {}
    assert forall|g: int, i: int| 0 <= g < new.heads.len() && 0 <= i < new.chains@[g].len() implies #[trigger] new.linked(g, i) by {
        if g == h {
            if i > 0 { assert(old_self.linked(h, i - 1) && chain[i] == old_chain[i - 1]); }
        } else {
            assert(old_self.linked(g, i));
        }
    }
    assert forall|g: int| 0 <= g < new.heads.len() implies (#[trigger] new.chains@[g]).no_duplicates() by {
        assert(old_self.chains@[g].no_duplicates());
        if g == h {
            assert forall|i: int| 0 <= i < old_chain.len() implies #[trigger] old_chain[i] != slot by { assert(old_self.linked(h, i)); }
        }
    }
    assert forall|s: int| 0 <= s < new@.len() implies
        (#[trigger] new@[s] matches Some(b) ==> new.chains@[new.bucket(b)].contains(s)) by {
        if s == slot {
            assert(chain[0] == slot);
        } else if new@[s] is Some {
            let g = old_self.bucket(new@[s]->0);
            old_self.bucket_fits(new@[s]->0);
            assert(old_self@[s] is Some);
            let i = choose|i: int| 0 <= i < old_self.chains@[g].len() && old_self.chains@[g][i] == s;
            if g == h { assert(chain[i + 1] == s); }
        }
    }
    assert forall|s: int| 0 <= s < new@.len() implies #[trigger] has_bit(new.used@, s) == new@[s] is Some by {
        assert(has_bit(old_self.used@, s) == old_self@[s] is Some);
    }
}

proof fn removed(old_self: Index, new: Index, slot: int, h: int, i: int)
    requires
        old_self.wf(), 0 <= slot < old_self@.len(), new.mix == old_self.mix, new.shift == old_self.shift,
        0 <= h < old_self.heads.len(), 0 <= i < old_self.chains@[h].len(), old_self.chains@[h][i] == slot,
        new.blocks@ == old_self.blocks@.update(slot, None),
        new.chains@ == old_self.chains@.update(h, old_self.chains@[h].remove(i)),
        if i == 0 {
            new.next@ == old_self.next@ && new.heads@ == old_self.heads@.update(h, old_self.next@[slot])
        } else {
            new.heads@ == old_self.heads@ && new.next@ == old_self.next@.update(old_self.chains@[h][i - 1], old_self.next@[slot])
        },
        new.used@.len() == old_self.used@.len(),
        forall|d: int| 0 <= d < 64 * new.used@.len() ==> #[trigger] has_bit(new.used@, d) == (has_bit(old_self.used@, d) && d != slot),
    ensures new.wf(),
{
    let (old_chain, chain) = (old_self.chains@[h], new.chains@[h]);
    assert(old_self.linked(h, i));
    assert(old_chain.no_duplicates());
    if i > 0 { assert(old_self.linked(h, i - 1)); }
    assert forall|b: u64| #[trigger] new.bucket(b) == old_self.bucket(b) by {}
    assert forall|g: int, k: int| 0 <= g < new.heads.len() && 0 <= k < new.chains@[g].len() implies #[trigger] new.linked(g, k) by {
        if g == h {
            let was = if k < i { k } else { k + 1 };
            assert(old_self.linked(h, was) && chain[k] == old_chain[was]);
        } else {
            assert(old_self.linked(g, k));
        }
    }
    assert forall|g: int| 0 <= g < new.heads.len() implies #[trigger] new.heads@[g] == link(new.chains@[g], 0) by {
        assert(old_self.heads@[g] == link(old_self.chains@[g], 0));
    }
    assert forall|g: int| 0 <= g < new.heads.len() implies (#[trigger] new.chains@[g]).no_duplicates() by {
        assert(old_self.chains@[g].no_duplicates());
    }
    assert forall|s: int| 0 <= s < new@.len() implies
        (#[trigger] new@[s] matches Some(b) ==> new.chains@[new.bucket(b)].contains(s)) by {
        if new@[s] is Some {
            let g = old_self.bucket(new@[s]->0);
            old_self.bucket_fits(new@[s]->0);
            assert(old_self@[s] is Some);
            let k = choose|k: int| 0 <= k < old_self.chains@[g].len() && old_self.chains@[g][k] == s;
            if g == h {
                if k < i { assert(chain[k] == s); } else { assert(chain[k - 1] == s); }
            }
        }
    }
    assert forall|s: int| 0 <= s < new@.len() implies #[trigger] has_bit(new.used@, s) == new@[s] is Some by {
        assert(has_bit(old_self.used@, s) == old_self@[s] is Some);
    }
}

} // verus!
