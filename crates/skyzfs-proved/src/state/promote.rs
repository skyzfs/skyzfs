//! The promotion of a `cache` volume to `complete`, what the cut state does
//! of it (rules P66 to P70; A17 and A18 are its caller's, `hydrate.rs` in
//! `skyzfs-local`).

use super::*;
#[cfg(verus_keep_ghost)]
use super::{lemmas::*, spec::*, steps::*, stores::*};

verus! {

impl<R: Region> CutState<R> {
    /// Whether the next cut, made now, would hold the whole volume. Not
    /// the same as that anything may have changed since some cut before
    /// ([`CutState::changed_after`]), which a whole cut still held makes
    /// true too, with the next one a delta onto it.
    pub fn next_is_whole(&self) -> (whole: bool)
        requires self.laid_out(),
        ensures whole == (lo_after(self.region_in(self.words())) < self.region_in(self.words()).whole),
    {
        self.whole() > self.next_lo()
    }

    /// The held cut that counts the whole volume, if one is held (the
    /// first, where more do), or the newest held where only the open
    /// epoch does; `None` where neither does, or no cut is held. While
    /// one is, a `cache` volume's state must not be taken up as a
    /// `complete` one's: that cut leaves the blocks outside its map to
    /// its base, no copy of them was made, and it would read them from
    /// the image (`CutState::counts_every_block`; the promotion waits
    /// for it, `hydrate.rs`).
    pub fn whole_held(&self) -> (named: Option<u64>)
        requires self.laid_out(),
        ensures self.waits_for(named),
    {
        let ghost r = self.region_in(self.words());
        let holds = self.holds();
        proof { ends_of_list(holds@, r); }
        let mut j: usize = 0;
        while j < holds.len()
            invariant
                self.laid_out(), r == self.region_in(self.words()), lists_cuts(holds@, r), j <= holds.len(),
                forall|k: int| 0 <= k < j ==> !r.is_whole((#[trigger] holds@[k]).entry as int),
            decreases holds.len() - j,
        {
            assert(holds@[j as int].is_cut(r));
            if self.is_whole(&holds[j]) {
                proof { first_of_list(holds@, r, j as int); self.is_the_one(holds@[j as int].number, holds@[j as int].entry as int); }
                return Some(holds[j].number);
            }
            j += 1;
        }
        proof { none_of_list(holds@, r); }
        if !holds.is_empty() && self.next_is_whole() {
            proof { self.is_the_one(holds@.last().number, holds@.last().entry as int); }
            Some(holds[holds.len() - 1].number)
        } else {
            proof { lists_all(holds@, r); }
            None
        }
    }

    /// With no cut held and the whole volume counted as changed in the
    /// open epoch, put every block in the open map: the next cut then
    /// holds every block by its map, whether the state is a `cache`
    /// volume's or is taken up as a `complete` one's, and every write
    /// after its instant copies what it reads. Every block must be
    /// present. Nothing else is changed: with a cut held, a bit set here
    /// would keep a later write from making that cut's copy. A death in
    /// between leaves a superset of the changes.
    pub fn hold_every_block_if_whole(&mut self)
        requires old(self).ready(), old(self).summed(old(self).words()), old(self).may_fill(),
        ensures final(self).filled(old(self)),
    {
        let holds = self.holds();
        proof { ends_of_list(holds@, self.region_in(self.words())); lists_all(holds@, self.region_in(self.words())); }
        if holds.is_empty() && self.next_is_whole() {
            let open = self.open().first;
            proof {
                use_type_invariant(&self.maps.0);
                maps_fit(self);
                let m = maps_of(self.blocks as int);
                assert forall|v: Seq<u64>| #[trigger] m.inserting_range(self.words(), v, open as int, 0, self.blocks as int) implies (self.region.rule())(v) by { self.fills(v); }
            }
            self.maps.0.insert_range(&mut self.region, open, 0, self.blocks);
            proof { old(self).fills(self.words()); }
        }
        proof { old(self).fill_rests(self); }
    }

    /// Whether a cut of this state that counts the whole volume is known
    /// to hold every block, and not only those of its map: what the
    /// region says of it, whoever kept it (the module's "The image's
    /// holes"). False for every state of version 2, which has no word
    /// for it.
    pub fn whole_cuts_vouched(&self) -> (vouched: bool)
        requires self.laid_out(),
        ensures vouched == self.is_vouched(),
    {
        match self.holes_base {
            Some(base) => self.load(base) != 0,
            None => false,
        }
    }

    /// Say in the region that a cut that counts the whole volume holds
    /// every block (`vouched`: the state of a `complete` volume, and of a
    /// `cache` one about to be promoted), or that it holds those of its
    /// map (a `cache` volume's). At most one store, and none in a state
    /// of version 2.
    pub fn vouch_whole_cuts(&mut self, vouched: bool)
        requires old(self).laid_out(), old(self).may_vouch(vouched),
        ensures final(self).said(old(self), vouched),
    {
        if let Some(base) = self.holes_base {
            let word = self.load(base);
            if vouched && word == 0 {
                self.region.store(base, NO_HOLES_VOUCHED);
            } else if !vouched && word == NO_HOLES_VOUCHED {
                self.region.store(base, 0);
            }
        }
        proof { use_type_invariant(&self.maps.0); old(self).said_so(self, vouched); }
    }
}

} // verus!
