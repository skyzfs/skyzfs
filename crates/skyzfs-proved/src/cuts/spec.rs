//! What a held cut reads: the theorem of FIP-0001's stage 2, apart from
//! the model of the writes (`model.rs`) and the proofs (`rule.rs`,
//! `proof.rs`).
//!
//! It states §2.1 of `docs/fip-0001-stage2-model.md`, "the note" from
//! here on: after a death at any store, and in the middle of any write,
//! every held cut reads as the volume was at its instant. The code is
//! `skyzfs-local`'s `inplace/state.rs`, which has not moved here yet, so
//! this speaks of values and not of words (`cuts.rs` says what that
//! leaves out).
//!
//! # How to read it
//!
//! [`State`] is everything there is at one moment: the region, the two
//! files, the discards in memory, and the past. The past is there for the
//! statement alone: what the volume was at each instant.
//!
//! The theorem's conclusion is `State::held_cuts_read_right`, at the end,
//! and between two operations `State::at_rest` too. The first has four
//! parts, and the last of them is made of two things: which answers
//! `CutState::read` may give (`State::answers`, the code's rule) and
//! what an answer has to mean (`State::right`, the table of the note).
//!
//! **What it takes for granted is here as well**: what a state may begin
//! as (`begun`), and what the store sees to before a step beside the cut
//! state (`State::allowed`). Whoever approves the theorem approves those.
//! The theorem itself, `held_cuts_always_read_right` at the end of
//! `proof.rs`, puts them together with the model:
//!
//! > for each state that is `begun`, and after any operations, each cut
//! > off by a death at any step or not: `held_cuts_read_right`; and
//! > `at_rest`, while a process lives.
//!
//! Every whole number is a block. A block past the end of a volume is one
//! that nothing changes.

use vstd::prelude::*;

verus! {

/// What a block holds. Two contents are the same or not, and nothing
/// else is asked of one.
pub type Content = int;

/// The content of a block of zeros.
pub open spec fn zeros() -> Content {
    0
}

// ---- the region ----

/// Where a held cut stands.
pub ghost enum Phase {
    Flushing,
    Waiting,
    Uploading,
}

/// A held cut's entry in the region. Number 0 is no cut.
pub ghost struct Cut {
    pub number: nat,
    /// Its map is the changes in the epochs after `lo` up to `number`.
    pub lo: nat,
    /// Its map, and the one that it is taking over.
    pub first: int,
    pub also: Option<int>,
    pub phase: Phase,
}

/// A record: slot `i` of the copies file holds the content that `block`
/// had for the cuts from `lo` up to, not including, `hi`. Two words, and
/// without a block it is none.
pub ghost struct Record {
    pub block: Option<int>,
    pub lo: nat,
    pub hi: nat,
}

/// The hole set: none, one that a cut can read by, or one that was
/// dropped.
pub ghost enum Holes {
    None,
    Held(ISet<int>),
    Dropped,
}

/// The region: what a death of the daemon leaves as the last store left
/// it.
pub ghost struct Region {
    /// The count of cuts and the open map: one word, so one store.
    pub count: nat,
    pub open: int,
    /// The map that the open map is taking over.
    pub also: Option<int>,
    /// The `lo` of the next cut. It counts only while no cut is held.
    pub open_lo: nat,
    /// The epoch in which the whole volume counts as changed; 0: none.
    pub whole: nat,
    /// `most_held` entries.
    pub cuts: Seq<Cut>,
    /// `map_count` maps of changed blocks.
    pub maps: Seq<ISet<int>>,
    pub records: Seq<Record>,
    pub holes: Holes,
}

/// `HELD`: the most cuts that are held at once.
pub open spec fn most_held() -> int { 3 }

/// `MAPS`: one for each of them, and the open one.
pub open spec fn map_count() -> int { 4 }

impl Region {
    /// Entry `i` is a held cut: it has a number that was counted.
    pub open spec fn held(self, i: int) -> bool {
        0 <= i < most_held() && 0 < self.cuts[i].number <= self.count
    }

    /// Whether block `b` is in map `m`.
    pub open spec fn has(self, m: int, b: int) -> bool {
        self.maps[m].contains(b)
    }

    /// Whether `b` is in the map that these two parts make up.
    pub open spec fn in_parts(self, first: int, also: Option<int>, b: int) -> bool {
        self.has(first, b) || (also matches Some(m) && self.has(m, b))
    }

    /// Whether `b` is in cut `i`'s map.
    pub open spec fn in_cut(self, i: int, b: int) -> bool {
        self.in_parts(self.cuts[i].first, self.cuts[i].also, b)
    }

    /// Whether `b` is in the open map.
    pub open spec fn in_open(self, b: int) -> bool {
        self.in_parts(self.open, self.also, b)
    }

    /// Whether the maps say that `b` changed after cut `i`'s instant: the
    /// open map or a newer cut's holds it.
    pub open spec fn after(self, i: int, b: int) -> bool {
        self.in_open(b)
            || exists|j: int| #[trigger] self.held(j) && self.cuts[j].number > self.cuts[i].number
                && self.in_cut(j, b)
    }

    /// Whether the whole volume counts as changed in cut `i`'s epochs.
    pub open spec fn is_whole(self, i: int) -> bool {
        self.cuts[i].lo < self.whole <= self.cuts[i].number
    }

    /// Whether record `r` holds `b` for the cut with this number.
    pub open spec fn records_for(self, r: int, b: int, number: nat) -> bool {
        &&& 0 <= r < self.records.len()
        &&& self.records[r].block == Some(b)
        &&& self.records[r].lo <= number < self.records[r].hi
    }

    /// Whether some record does.
    pub open spec fn covered(self, i: int, b: int) -> bool {
        exists|r: int| #[trigger] self.records_for(r, b, self.cuts[i].number)
    }

    /// Whether `b` lay in a hole of the image when the state began.
    pub open spec fn in_hole(self, b: int) -> bool {
        self.holes matches Holes::Held(set) && set.contains(b)
    }
}

// ---- the files and the past ----

/// What the region does not hold and a death leaves too.
pub ghost struct Files {
    /// The image. **A block that a write may be changing has no content
    /// here**, so no statement can rest on it (the note, §1.3).
    pub image: IMap<int, Content>,
    /// The copies file, by slot. A write that was cut off leaves anything.
    pub copies: spec_fn(int) -> Content,
    /// The blocks present in the image: all of them, on a `complete`
    /// volume (the note, §1.4).
    pub present: ISet<int>,
    /// What an absent block holds: the committed cut that a `cache`
    /// volume is built on.
    pub base: spec_fn(int) -> Content,
}

impl Files {
    /// What the volume holds at `b`: none only for a present block that is
    /// being written.
    pub open spec fn now(self, b: int) -> Option<Content> {
        if !self.present.contains(b) {
            Some((self.base)(b))
        } else if self.image.dom().contains(b) {
            Some(self.image[b])
        } else {
            None
        }
    }
}

/// What the volume was at one moment, and which blocks were free then:
/// discarded, and not written since.
pub ghost struct Instant {
    pub content: spec_fn(int) -> Content,
    pub free: ISet<int>,
}

/// What the volume has been.
pub ghost struct Past {
    /// Each cut's instant, by its number, those of cuts long gone too.
    /// Instant 0, if it is known, is what the state began on.
    pub at: IMap<nat, Instant>,
    /// The blocks that are free now.
    pub free: ISet<int>,
    /// The last cut that was released, or 0.
    pub released: nat,
}

/// Everything, at one moment.
pub ghost struct State {
    /// Whether the volume is a `cache` one.
    pub cache: bool,
    pub region: Region,
    pub files: Files,
    /// The discarded blocks noted in each map: in memory only, so a death
    /// leaves none.
    pub discards: Seq<ISet<int>>,
    pub past: Past,
}

// ---- what `CutState::read` answers ----

/// `Read` of `state.rs`.
pub ghost enum Answer {
    Unchanged,
    Image,
    Copy(int),
    Zero,
}

impl State {
    /// `counts_every_block`: a whole cut holds every block of a `complete`
    /// volume. On a `cache` volume it holds those of its map.
    pub open spec fn counts_every_block(self, i: int) -> bool {
        !self.cache && self.region.is_whole(i)
    }

    /// `hole_of`: a block that this cut reads as zeros, if its map does
    /// not hold it.
    pub open spec fn hole_of(self, i: int, b: int) -> bool {
        self.region.cuts[i].lo == 0 && self.counts_every_block(i) && self.region.in_hole(b)
    }

    /// `reads_content`: whether cut `i` holds what `b` held, and not that
    /// it is a hole or as before.
    pub open spec fn reads(self, i: int, b: int) -> bool {
        self.region.in_cut(i, b) || (self.counts_every_block(i) && !self.hole_of(i, b))
    }

    /// Whether cut `i`'s map holds `b` as discarded.
    pub open spec fn discarded_in(self, i: int, b: int) -> bool {
        let cut = self.region.cuts[i];
        self.discards[cut.first].contains(b) || (cut.also matches Some(m) && self.discards[m].contains(b))
    }

    /// `CutState::read`: `a` is an answer that cut `i` may give for `b`.
    /// Where more than one record fits, the code takes the first that it
    /// finds, so each of them has to be right.
    pub open spec fn answers(self, i: int, b: int, a: Answer) -> bool {
        if self.discarded_in(i, b) {
            a == Answer::Zero
        } else if !self.region.in_cut(i, b) && !self.counts_every_block(i) {
            a == Answer::Unchanged
        } else if !self.region.in_cut(i, b) && self.hole_of(i, b) {
            a == Answer::Zero
        } else if self.region.after(i, b) && self.region.covered(i, b) {
            a matches Answer::Copy(r) && self.region.records_for(r, b, self.region.cuts[i].number)
        } else {
            a == Answer::Image
        }
    }
}

// ---- what an answer has to mean (the note, §2.1) ----

impl State {
    /// The volume at cut `i`'s instant.
    pub open spec fn instant(self, i: int) -> Instant {
        self.past.at[self.region.cuts[i].number]
    }

    /// `b` was the same at every instant from cut `i`'s `lo` up to the
    /// cut, those of abandoned cuts too; and if it was free at one of
    /// them, it was still free at the cut's.
    pub open spec fn unchanged(self, i: int, b: int) -> bool {
        forall|m: nat| #[trigger] self.past.at.dom().contains(m)
            && self.region.cuts[i].lo <= m <= self.region.cuts[i].number ==> {
            &&& (self.past.at[m].content)(b) == (self.instant(i).content)(b)
            &&& self.past.at[m].free.contains(b) ==> self.instant(i).free.contains(b)
        }
    }

    /// `b` held at cut `i`'s instant what the base holds.
    pub open spec fn as_the_base(self, i: int, b: int) -> bool {
        (self.instant(i).content)(b) == (self.files.base)(b)
    }

    /// The table of the note, §2.1: answer `a` of cut `i` for `b` is
    /// right.
    pub open spec fn right(self, i: int, b: int, a: Answer) -> bool {
        match a {
            // The image holds it now, and nothing is writing there.
            Answer::Image if self.files.present.contains(b) =>
                self.files.image.dom().contains(b) && self.files.image[b] == (self.instant(i).content)(b),
            // The reader leaves an absent block out (A16). That is right,
            // since it did not change.
            Answer::Image => self.unchanged(i, b) && self.as_the_base(i, b),
            Answer::Copy(slot) => (self.files.copies)(slot) == (self.instant(i).content)(b),
            // Zeros will do for a block that the guest had given up.
            Answer::Zero => (self.instant(i).content)(b) == zeros() || self.instant(i).free.contains(b),
            // The upload is a difference, and this one is left out of it. So
            // there is something that it is a difference from: the base, for
            // a cut of a `cache` volume that counts the whole of it, and else
            // the instant `lo`.
            Answer::Unchanged => {
                &&& self.unchanged(i, b)
                &&& if self.region.is_whole(i) {
                    self.as_the_base(i, b)
                } else {
                    self.past.at.dom().contains(self.region.cuts[i].lo)
                }
            },
        }
    }
}

// ---- what the theorem takes for granted: what a state begins as ----

/// **What a state may begin as** (`begin_with` and `begin_present`, the
/// note's §2.3), once its last store is made. A start begins one where it
/// does not trust the last: after a reboot, for one.
///
/// Blocks may be free then. A cut of a `complete` volume is uploaded with
/// zeros for a block that was discarded, and the image keeps the block's
/// old bytes, after a reboot too. Instant 0 is the volume at that cut, with
/// those bytes, and has the block as free: that is how the cut may hold
/// something else there. The start does not know which blocks are free, and
/// nothing here says that it does.
///
/// On a `cache` volume none is free: its state notes no discard. Where a
/// demotion left a block with bytes that the newest committed cut does not
/// have, the block is in the open map.
pub open spec fn begun(s: State) -> bool {
    let r = s.region;
    // No cut, no record, and no map but the open one has a block.
    &&& r.count == 0 && r.also == None::<int> && r.open_lo == 0 && r.open == 0
    &&& r.cuts.len() == most_held() && r.maps.len() == map_count() && s.discards.len() == map_count()
    &&& forall|i: int| 0 <= i < most_held() ==> (#[trigger] r.cuts[i]).number == 0
    &&& forall|m: int, b: int| 0 < m < map_count() ==> !#[trigger] r.has(m, b)
    &&& forall|m: int| 0 <= m < map_count() ==> #[trigger] s.discards[m] == ISet::<int>::empty()
    &&& forall|k: int| 0 <= k < r.records.len() ==> (#[trigger] r.records[k]).block == None::<int>
    &&& s.past.released == 0
    &&& s.cache ==> s.past.free == ISet::<int>::empty()
    // The files hold what they hold, and nothing is being written.
    &&& s.files.image.dom() == ISet::<int>::full()
    &&& !s.cache ==> s.files.present == ISet::<int>::full()
    // What it is given is true (A10):
    &&& if r.whole == 0 {
        // the open map has the blocks that may differ from the newest
        // committed cut, which is then instant 0. Another block was not
        // written since: it holds the same, and is still free if it was;
        &&& r.holes == Holes::None
        &&& s.past.at.dom() == ISet::new(|m: nat| m == 0)
        &&& s.cache ==> s.past.at[0].free == ISet::<int>::empty()
        &&& forall|b: int| !#[trigger] r.in_open(b) ==> {
            &&& s.files.now(b) == Some((s.past.at[0].content)(b))
            &&& s.past.at[0].free.contains(b) ==> s.past.free.contains(b)
        }
        &&& forall|b: int| #[trigger] r.in_open(b) ==> s.files.present.contains(b)
    } else {
        // or nothing is known, and the whole volume counts as changed: on a
        // `complete` volume with its holes, on a `cache` one with its
        // present blocks in the open map.
        &&& r.whole == 1
        &&& s.past.at.dom() == ISet::<nat>::empty()
        &&& s.cache ==> r.holes == Holes::None
            && forall|b: int| #[trigger] r.in_open(b) == s.files.present.contains(b)
        &&& !s.cache ==> forall|b: int| !#[trigger] r.in_open(b)
        &&& forall|b: int| #[trigger] r.in_hole(b) ==> s.files.now(b) == Some(zeros())
    }
}

// ---- what the theorem takes for granted: what can happen, in any order ----

/// An operation of the cut state, or a step of the store beside it.
pub ghost enum Op {
    /// A write or a write of zeros is about to begin.
    Change { from: int, end: int },
    Discard { from: int, end: int },
    Freeze,
    Flushed(int),
    FlushFailed(int),
    Release,
    /// The one being uploaded is abandoned, or the oldest at the bound.
    Abandon,
    AbandonAll,
    /// `cache` volumes: writes have ended, and their blocks are marked
    /// present.
    Marked(ISet<int>),
    /// Absent blocks are filled from the base, and marked.
    Filled(ISet<int>),
    /// Blocks are marked absent, and then their place is a hole.
    Evicted(ISet<int>),
    /// The base is another committed cut.
    BaseMoved(spec_fn(int) -> Content),
    /// The volume is `complete` from here on.
    Promoted,
    /// The pool was rewound (C6).
    DiscardsCleared,
    /// Nothing, but the process may die.
    Idle,
}

impl State {
    /// **What the store sees to before a step beside the cut state**: the
    /// assumptions of the note, §3.2. The theorem says nothing of a store
    /// that breaks one: in the model such a step does not happen.
    pub open spec fn allowed(self, op: Op) -> bool {
        match op {
            // A7, A14: a write that ended was allowed by `change`, in this
            // epoch.
            Op::Marked(blocks) => self.cache
                && forall|b: int| #[trigger] blocks.contains(b) ==> !self.files.image.dom().contains(b),
            // A8. A block that a write may be changing stays without a
            // content (`World::doing`).
            Op::Filled(blocks) => self.cache
                && forall|b: int| #[trigger] blocks.contains(b) ==> !self.files.present.contains(b),
            // A13, of an eviction: the base holds the block, and no map that
            // counts names it.
            Op::Evicted(blocks) => self.cache && forall|b: int| #[trigger] blocks.contains(b) ==> {
                &&& self.files.now(b) == Some((self.files.base)(b))
                &&& !self.region.in_open(b)
                &&& forall|i: int| #[trigger] self.region.held(i) ==> !self.region.in_cut(i, b)
            },
            // A13, of a move of the base. It changes the content of
            Op::BaseMoved(base) => self.cache && forall|b: int| (#[trigger] base(b)) != (self.files.base)(b) ==> {
                // no absent block,
                &&& self.files.present.contains(b)
                // **and of none that a whole cut leaves to the base**: a held
                // one, or the one that the next freeze makes.
                &&& forall|i: int| #[trigger] self.region.held(i) && self.region.is_whole(i)
                    ==> self.region.in_cut(i, b)
                &&& self.region.none_held() && self.region.whole > self.region.open_lo
                    ==> self.region.in_open(b)
            },
            // A17: every block is present, and `whole_held` names no cut.
            Op::Promoted => {
                &&& self.cache && self.files.present == ISet::<int>::full()
                &&& forall|i: int| #[trigger] self.region.held(i)
                    ==> !self.region.is_whole(i) && self.region.whole <= self.region.cuts[i].number
            },
            _ => true,
        }
    }
}

// ---- the theorem ----

impl State {
    /// Cut `i` is taking over the map of the older cut `j`, which is still
    /// held: the time between two stores of `CutState::give`.
    pub open spec fn takes(self, i: int, j: int) -> bool {
        self.region.held(j) && self.region.cuts[i].also == Some(self.region.cuts[j].first)
    }

    /// Cut `j` is the held cut before cut `i`.
    pub open spec fn is_before(self, j: int, i: int) -> bool {
        &&& self.region.held(j) && self.region.cuts[j].number < self.region.cuts[i].number
        &&& forall|k: int| #[trigger] self.region.held(k) && self.region.cuts[k].number < self.region.cuts[i].number
            ==> self.region.cuts[k].number <= self.region.cuts[j].number
    }

    /// **The chain.** A held cut's `lo` is the number of the held cut
    /// before it, and the oldest one's is the last cut that was released,
    /// or 0. While a cut takes over the map of the one before, it has that
    /// one's `lo` already: it is a difference from there, and the other cut
    /// is about to go. **Only a death leaves that to be seen**, and only
    /// until the next start is done: `at_rest` rules it out.
    pub open spec fn chained(self) -> bool {
        &&& forall|i: int, j: int| #[trigger] self.region.held(i) && #[trigger] self.is_before(j, i) ==>
            self.region.cuts[i].lo == if self.takes(i, j) {
                self.region.cuts[j].lo
            } else {
                self.region.cuts[j].number
            }
        &&& forall|i: int| #[trigger] self.region.held(i) && (forall|j: int| !#[trigger] self.is_before(j, i))
            ==> self.region.cuts[i].lo == self.past.released
        &&& (forall|i: int| !#[trigger] self.region.held(i)) ==> self.region.open_lo == self.past.released
    }

    /// No taking is under way, so the chain is without its exception
    /// (`takes` names nothing). The theorem has it between two operations,
    /// and after a start.
    pub open spec fn at_rest(self) -> bool {
        &&& self.region.also == None::<int>
        &&& forall|i: int| #[trigger] self.region.held(i) ==> self.region.cuts[i].also == None::<int>
    }

    /// **The theorem**, of one moment.
    pub open spec fn held_cuts_read_right(self) -> bool {
        // Every instant since the state began is known, so that
        // `unchanged` passes over none.
        &&& forall|m: nat| 1 <= m <= self.region.count ==> #[trigger] self.past.at.dom().contains(m)
        // A number names one held cut.
        &&& forall|i: int, j: int| #[trigger] self.region.held(i) && #[trigger] self.region.held(j) && i != j
            ==> self.region.cuts[i].number != self.region.cuts[j].number
        &&& self.chained()
        // Every held cut reads, block by block, as the volume was at its
        // instant.
        &&& forall|i: int, b: int, a: Answer| #[trigger] self.region.held(i) && #[trigger] self.answers(i, b, a)
            ==> self.right(i, b, a)
    }
}

} // verus!
