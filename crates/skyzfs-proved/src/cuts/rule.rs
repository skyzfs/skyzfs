//! The rule of the region: what every store of the model leaves, and so
//! what a death leaves. It is the invariant that proves the theorem
//! (`spec.rs`), and what a `store` of the real module will have to keep.
//!
//! `State::rule` is of any moment, in the middle of a taking or of a
//! repair too. `State::rest` is what holds besides between two
//! operations, and `State::noted_right` is about the discards, which a
//! death takes away.
//!
//! The parts, and where they come from (the note, §2.2):
//!
//! - **the shape**: which maps the open map and the held cuts name. No map
//!   is named twice but in a taking whose donor is still held, there is one
//!   taking at a time, and it is from a cut to the next one or, for the
//!   newest, to the open map;
//! - **the chain** of the `lo`s, with the same exception;
//! - **the source** (`State::cut_right`): where a cut finds a block. If
//!   another map says that the block changed after the cut, a record has
//!   it. If none does, the image has it. "Another map" leaves out the
//!   cut's own, which its heir names too while it takes it over. This is
//!   what makes `read`'s last line right, "the cut reads what the block
//!   holds now";
//! - **the difference**: a block outside a cut's map did not change since
//!   its `lo`, nor did an absent block inside it;
//! - **the records**: each has the right content for *every* held cut in
//!   its epochs, whether that cut reads the block or not. An heir begins to
//!   read blocks that it did not have before.

use super::spec::{Region, State};
#[cfg(verus_keep_ghost)]
use super::{model::*, spec::*};
use vstd::prelude::*;

verus! {

impl Region {
    /// Cut `i` takes over the map of `j`, which is still held.
    pub open spec fn takes_from(self, i: int, j: int) -> bool {
        self.held(j) && self.cuts[i].also == Some(self.cuts[j].first)
    }

    /// No held cut is between `j` and `i`.
    pub open spec fn next_to(self, j: int, i: int) -> bool {
        &&& self.cuts[j].number < self.cuts[i].number
        &&& forall|k: int| #[trigger] self.held(k) ==> self.cuts[k].number <= self.cuts[j].number
            || self.cuts[i].number <= self.cuts[k].number
    }

    /// No held cut is newer than `j`.
    pub open spec fn is_last(self, j: int) -> bool {
        forall|k: int| #[trigger] self.held(k) ==> self.cuts[k].number <= self.cuts[j].number
    }

    /// What one held cut's entry has to be.
    pub open spec fn entry_right(self, i: int) -> bool {
        self.held(i) ==> {
            let cut = self.cuts[i];
            &&& 0 <= cut.first < map_count() && cut.first != self.open
            &&& cut.lo < cut.number
            &&& self.whole <= cut.number
            &&& cut.also matches Some(m) ==> 0 <= m < map_count() && m != cut.first && m != self.open
                && self.also is None
        }
    }

    /// What two held cuts have to be to each other.
    pub open spec fn entries_right(self, i: int, j: int) -> bool {
        self.held(i) && self.held(j) && i != j ==> {
            &&& self.cuts[i].number != self.cuts[j].number
            &&& self.cuts[i].first != self.cuts[j].first
            &&& self.cuts[i].also is None || self.cuts[j].also is None
            &&& self.cuts[i].number < self.cuts[j].number ==> older(self.cuts[i].phase, self.cuts[j].phase)
            // The chain.
            &&& self.cuts[i].number < self.cuts[j].number ==> if self.takes_from(j, i) {
                self.next_to(i, j) && self.cuts[j].lo == self.cuts[i].lo
            } else {
                self.cuts[i].number <= self.cuts[j].lo
                    && (self.next_to(i, j) ==> self.cuts[j].lo == self.cuts[i].number)
            }
            &&& self.takes_from(j, i) ==> self.cuts[i].number < self.cuts[j].number
        }
    }

    pub open spec fn shape(self) -> bool {
        &&& self.cuts.len() == most_held() && self.maps.len() == map_count()
        &&& 0 <= self.open < map_count()
        &&& self.whole <= self.count + 1
        &&& self.also matches Some(m) ==> 0 <= m < map_count()
        // The donor of a taking by the open map is the newest cut.
        &&& forall|j: int| #[trigger] self.held(j) && self.also == Some(self.cuts[j].first) ==>
            self.is_last(j) && (self.only(j) ==> self.open_lo == self.cuts[j].lo)
        &&& forall|i: int| #[trigger] self.entry_right(i)
        &&& forall|i: int, j: int| #[trigger] self.entries_right(i, j)
    }

    /// Whether a map that is not cut `i`'s own says that `b` changed after
    /// it.
    pub open spec fn changed_by(self, i: int, m: Option<int>, b: int) -> bool {
        m matches Some(m) && m != self.cuts[i].first && self.has(m, b)
    }

    pub open spec fn after_by_another(self, i: int, b: int) -> bool {
        ||| self.has(self.open, b) || self.changed_by(i, self.also, b)
        ||| exists|j: int| #[trigger] self.held(j) && self.cuts[j].number > self.cuts[i].number
            && (self.has(self.cuts[j].first, b) || self.changed_by(i, self.cuts[j].also, b))
    }
}

/// The phases of two held cuts, the first the older.
pub open spec fn older(a: Phase, b: Phase) -> bool {
    match a {
        Phase::Uploading => !(b is Uploading),
        Phase::Waiting => b is Flushing,
        Phase::Flushing => false,
    }
}

impl State {
    /// Cut `i`, or an older one that a cut could still get its map from,
    /// reads `b`: then what `b` held at `i`'s instant is needed.
    pub open spec fn carries(self, i: int, b: int) -> bool {
        exists|k: int| #[trigger] self.region.held(k)
            && self.region.cuts[k].number <= self.region.cuts[i].number && self.reads(k, b)
    }

    /// The image has what `b` held at `i`'s instant; or `b` is absent, and
    /// the base has it.
    pub open spec fn in_place(self, i: int, b: int) -> bool {
        self.files.now(b) == Some((self.instant(i).content)(b))
    }

    /// Cut `i` and block `b`.
    pub open spec fn cut_right(self, i: int, b: int) -> bool {
        self.region.held(i) ==> {
            let r = self.region;
            let absent = !self.files.present.contains(b);
            &&& self.carries(i, b)
                ==> if r.after_by_another(i, b) { r.covered(i, b) } else { self.in_place(i, b) }
            &&& !r.in_cut(i, b) || absent ==> self.unchanged(i, b)
            &&& absent && r.in_cut(i, b) ==> self.as_the_base(i, b)
            &&& self.cache && r.is_whole(i) && !r.in_cut(i, b) ==> self.as_the_base(i, b)
            &&& r.cuts[i].lo == 0 && r.in_hole(b) && !r.in_cut(i, b)
                ==> (self.instant(i).content)(b) == zeros()
        }
    }

    /// Record `k` and cut `i`.
    pub open spec fn record_right(self, k: int, i: int) -> bool {
        let r = self.region;
        let record = r.records[k];
        0 <= k < r.records.len() && record.block is Some && r.held(i) ==> {
            &&& record.lo <= r.cuts[i].number < record.hi
                ==> (self.files.copies)(k) == (self.instant(i).content)(record.block->0)
            // An older cut has a record of its own.
            &&& r.cuts[i].number < record.lo ==> r.after_by_another(i, record.block->0)
        }
    }

    /// Record `k` begins with the epochs of a cut that holds its block: if
    /// it is for `j` and not for the older `i`, such a cut is still there.
    pub open spec fn record_begins(self, k: int, i: int, j: int) -> bool {
        let r = self.region;
        let record = r.records[k];
        0 <= k < r.records.len() && record.block is Some && r.held(i) && r.held(j)
            && r.cuts[i].number < record.lo <= r.cuts[j].number < record.hi
            ==> exists|m: int| #[trigger] r.held(m) && record.lo <= r.cuts[m].number <= r.cuts[j].number
                && r.in_cut(m, record.block->0)
    }

    /// Instant `m` is not before any held cut's, nor before the last that
    /// was released: the open map has what changed since.
    pub open spec fn recent(self, m: nat) -> bool {
        &&& self.past.released <= m <= self.region.count
        &&& forall|i: int| #[trigger] self.region.held(i) ==> self.region.cuts[i].number <= m
    }

    /// The volume now is, at `b`, as it was at each recent instant.
    pub open spec fn unchanged_since(self, b: int) -> bool {
        forall|m: nat| #[trigger] self.past.at.dom().contains(m) && self.recent(m) ==> {
            &&& self.files.now(b) == Some((self.past.at[m].content)(b))
            &&& self.past.at[m].free.contains(b) ==> self.past.free.contains(b)
        }
    }

    /// The open map and block `b`.
    pub open spec fn open_right(self, b: int) -> bool {
        let r = self.region;
        let absent = !self.files.present.contains(b);
        // The threads write only what `change` put in the open map.
        &&& !r.in_open(b) ==> self.files.image.dom().contains(b)
        &&& !r.in_open(b) || absent ==> self.unchanged_since(b)
        &&& self.cache && r.none_held() && r.whole > self.past.released && !r.in_open(b)
            ==> self.files.now(b) == Some((self.files.base)(b))
        &&& r.none_held() && self.past.released == 0 && r.in_hole(b) && !r.in_open(b)
            ==> self.files.now(b) == Some(zeros())
    }

    /// What there is besides.
    pub open spec fn past_right(self) -> bool {
        let r = self.region;
        &&& forall|m: nat| 1 <= m <= r.count ==> #[trigger] self.past.at.dom().contains(m)
        &&& forall|m: nat| #[trigger] self.past.at.dom().contains(m) ==> m <= r.count
        &&& self.past.released <= r.count
        // With nothing known at first, the whole volume counts as changed.
        &&& !self.past.at.dom().contains(0) ==> r.whole >= 1
        &&& forall|i: int| #[trigger] r.held(i) ==> self.past.released <= r.cuts[i].lo
        &&& forall|i: int| #[trigger] r.held(i) && r.is_oldest(i) ==> r.cuts[i].lo == self.past.released
        &&& r.none_held() ==> r.open_lo == self.past.released
        &&& forall|k: int| 0 <= k < r.records.len() && (#[trigger] r.records[k]).block is Some ==>
            r.records[k].lo < r.records[k].hi <= r.count + 1
        &&& !self.cache ==> self.files.present == ISet::<int>::full()
        // A `cache` volume's state notes no discard, and has no holes.
        &&& self.cache ==> !(r.holes is Held) && self.past.free == ISet::<int>::empty()
            && forall|m: nat| #[trigger] self.past.at.dom().contains(m)
                ==> self.past.at[m].free == ISet::<int>::empty()
    }

    /// **The rule.**
    pub open spec fn rule(self) -> bool {
        &&& self.region.shape()
        &&& self.past_right()
        &&& forall|i: int, b: int| #[trigger] self.cut_right(i, b)
        &&& forall|b: int| #[trigger] self.open_right(b)
        &&& forall|k: int, i: int| #[trigger] self.record_right(k, i)
        &&& forall|k: int, i: int, j: int| #[trigger] self.record_begins(k, i, j)
    }

    /// Between two operations: nothing is half done, and a map that nothing
    /// names is clean.
    pub open spec fn rest(self) -> bool {
        let r = self.region;
        &&& self.at_rest()
        &&& forall|i: int| 0 <= i < most_held() ==> (#[trigger] r.cuts[i]).number <= r.count
        &&& forall|m: int| 0 <= m < map_count() && !#[trigger] r.named(m) ==> self.clean(m)
    }

    pub open spec fn clean(self, m: int) -> bool {
        self.region.maps[m] == ISet::<int>::empty() && self.discards[m] == ISet::<int>::empty()
    }

    /// A map in two parts, and its discards: those of the second count where
    /// the first has no change.
    pub open spec fn free_in(self, first: int, also: Option<int>, free: ISet<int>, b: int) -> bool {
        &&& self.discards[first].contains(b) ==> free.contains(b)
        &&& also matches Some(m) ==> self.discards[m].contains(b) && !self.region.has(first, b)
            ==> free.contains(b)
    }

    /// Each block that is noted as discarded was free, at its cut's instant
    /// or, in the open map, now.
    pub open spec fn noted_right(self) -> bool {
        let r = self.region;
        &&& self.discards.len() == map_count()
        &&& forall|b: int| #[trigger] self.free_in(r.open, r.also, self.past.free, b)
        &&& forall|i: int, b: int| r.held(i)
            ==> #[trigger] self.free_in(r.cuts[i].first, r.cuts[i].also, self.instant(i).free, b)
    }
}

} // verus!
