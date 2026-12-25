//! The model of the writes: what the cut state, the threads that write
//! the image and a death do to a [`State`], store by store.
//!
//! It is a specification and has no code that runs. Each function here is
//! named after the one of `skyzfs-local`'s `inplace/state.rs` that it
//! stands for, and makes that one's stores in its order. **So this file is
//! to be read beside `state.rs`: a difference between the two is a
//! difference that no proof sees.** `cuts.rs` lists those that are known.
//!
//! # A death
//!
//! A [`World`] is a state and the process that works on it. [`Fate`] says
//! beforehand how many steps the process makes before it dies, and what
//! everything that the code does not decide turns out to be. A step after
//! the death changes nothing, as with `MemRegion::die_at` in the tests of
//! `state.rs`. The theorem is proved for every fate, so for a death before
//! and after each step of each function, those of a start among them.
//!
//! A step is one of three things:
//!
//! - **one store** of a word (`World::store`);
//! - **a pass** (`World::pass`): many stores that set or clear bits, or
//!   make or free records. A death in one leaves *any* part of them done,
//!   so their order does not matter to the proof but for what a function
//!   here says of it (`moving`, `recording`);
//! - **a write of the copies** (`World::write_copies`). A death in one
//!   leaves anything in its slots, and so does a failure.

#[cfg(verus_keep_ghost)]
use super::spec::*;
use super::spec::{Content, Region, State};
use vstd::prelude::*;

verus! {

/// What the code does not decide. The first argument of most is the number
/// of steps left, so that each call can turn out in its own way.
pub ghost struct Fate {
    /// The steps that the process makes before it dies.
    pub steps: nat,
    /// `finish`: whether the part that a map had is the larger, and not the
    /// one that it takes.
    pub first_is_larger: spec_fn(nat) -> bool,
    /// Which bits and records a pass has got to when the process dies in
    /// it: by block or slot, 0 for untouched.
    pub reached: spec_fn(int) -> nat,
    /// What a slot holds after a write that failed or was cut off.
    pub torn: spec_fn(int) -> Content,
    /// What a block holds that was being written, once no write is: when
    /// a cut is frozen, or after a death.
    pub written: spec_fn(int) -> Content,
    /// The part of a change that begins at a block (the second argument):
    /// how many of the oldest cuts go at the bound,
    pub bound_takes: spec_fn(nat, int) -> nat,
    /// at which block a copy fails, if one does,
    pub copy_fails: spec_fn(nat, int) -> Option<int>,
    /// and which slot, and which `lo` planned before the bound took a cut,
    /// each block gets (the third argument).
    pub slot: spec_fn(nat, int, int) -> int,
    pub planned_lo: spec_fn(nat, int, int) -> nat,
}

/// A state, and the process that works on it.
pub ghost struct World {
    pub state: State,
    pub dead: bool,
    pub steps: nat,
    pub fate: Fate,
}

/// Who takes over a map: a held cut, by its entry, or the open map.
pub ghost enum Heir {
    Cut(int),
    Open,
}

// ---- steps ----

impl World {
    /// The process dies here, if its steps are used up: the step is not
    /// made, or no more of it than `partly`.
    pub open spec fn step(self, whole: State, partly: State) -> World {
        if self.dead {
            self
        } else if self.steps == 0 {
            World { state: partly, dead: true, ..self }
        } else {
            World { state: whole, steps: (self.steps - 1) as nat, ..self }
        }
    }

    /// One store: `region` is the region with one word changed.
    pub open spec fn store(self, region: Region) -> World {
        self.step(State { region, ..self.state }, self.state)
    }

    /// Many stores: a death leaves `partly`.
    pub open spec fn pass(self, whole: Region, partly: Region) -> World {
        self.step(State { region: whole, ..self.state }, State { region: partly, ..self.state })
    }

    /// A change of the memory alone. It is no step, and a dead process does
    /// not make it.
    pub open spec fn note(self, discards: Seq<ISet<int>>) -> World {
        if self.dead { self } else { World { state: State { discards, ..self.state }, ..self } }
    }

    pub open spec fn region(self) -> Region {
        self.state.region
    }
}

// ---- looking ----

impl Region {
    /// Entry `i` is a held cut with `p`, and none that has it is newer.
    pub open spec fn is_newest(self, p: spec_fn(int) -> bool, i: int) -> bool {
        &&& self.held(i) && p(i)
        &&& forall|j: int| #[trigger] self.held(j) && p(j) ==> self.cuts[j].number <= self.cuts[i].number
    }

    /// The newest held cut with `p`.
    pub open spec fn newest(self, p: spec_fn(int) -> bool) -> Option<int> {
        if self.is_newest(p, 0) {
            Some(0int)
        } else if self.is_newest(p, 1) {
            Some(1int)
        } else if self.is_newest(p, 2) {
            Some(2int)
        } else {
            None
        }
    }

    /// The oldest held cut.
    pub open spec fn is_oldest(self, i: int) -> bool {
        self.held(i) && forall|j: int| #[trigger] self.held(j) ==> self.cuts[i].number <= self.cuts[j].number
    }

    pub open spec fn oldest(self) -> Option<int> {
        if self.is_oldest(0) {
            Some(0int)
        } else if self.is_oldest(1) {
            Some(1int)
        } else if self.is_oldest(2) {
            Some(2int)
        } else {
            None
        }
    }

    /// The held cut in this phase.
    pub open spec fn in_phase(self, phase: Phase) -> Option<int> {
        self.newest(|i: int| self.cuts[i].phase == phase)
    }

    /// The newest held cut that is older than cut `i`: the one before it.
    pub open spec fn before(self, i: int) -> Option<int> {
        self.newest(|j: int| self.cuts[j].number < self.cuts[i].number)
    }

    pub open spec fn none_held(self) -> bool {
        forall|i: int| !#[trigger] self.held(i)
    }

    /// Only cut `i` is held.
    pub open spec fn only(self, i: int) -> bool {
        forall|j: int| #[trigger] self.held(j) ==> j == i
    }

    /// `owned`: whether the open map or a held cut names map `m`.
    pub open spec fn named(self, m: int) -> bool {
        ||| self.open == m || self.also == Some(m)
        ||| exists|i: int| #[trigger] self.held(i) && (self.cuts[i].first == m || self.cuts[i].also == Some(m))
    }

    /// `free_map`: one that nothing names.
    pub open spec fn free_map(self) -> int {
        if !self.named(0) { 0 } else if !self.named(1) { 1 } else if !self.named(2) { 2 } else { 3 }
    }

    /// An entry without a held cut.
    pub open spec fn free_entry(self) -> int {
        if !self.held(0) { 0 } else if !self.held(1) { 1 } else { 2 }
    }

    pub open spec fn first_of(self, heir: Heir) -> int {
        match heir { Heir::Cut(i) => self.cuts[i].first, Heir::Open => self.open }
    }

    pub open spec fn also_of(self, heir: Heir) -> Option<int> {
        match heir { Heir::Cut(i) => self.cuts[i].also, Heir::Open => self.also }
    }
}

// ---- single stores ----

impl Region {
    pub open spec fn with_cut(self, i: int, cut: Cut) -> Region {
        Region { cuts: self.cuts.update(i, cut), ..self }
    }

    /// `set_phase`.
    pub open spec fn with_phase(self, i: int, phase: Phase) -> Region {
        self.with_cut(i, Cut { phase, ..self.cuts[i] })
    }

    /// `drop_cut`: the entry's number is 0, and its other words stay.
    pub open spec fn without_cut(self, i: int) -> Region {
        self.with_cut(i, Cut { number: 0, ..self.cuts[i] })
    }

    /// The store that begins a taking: `heir` names map `m` as its second
    /// part. A cut's `lo` is in the same word.
    pub open spec fn taking(self, heir: Heir, m: int, lo: nat) -> Region {
        match heir {
            Heir::Cut(i) => self.with_cut(i, Cut {
                also: Some(m),
                lo: if lo < self.cuts[i].lo { lo } else { self.cuts[i].lo },
                ..self.cuts[i]
            }),
            Heir::Open => Region { also: Some(m), ..self },
        }
    }
}

impl World {
    /// `set_parts` with one part. The open map's first part is in the word
    /// of the count, so there it can take two stores.
    pub open spec fn set_first(self, heir: Heir, m: int) -> World {
        let r = self.region();
        match heir {
            Heir::Cut(i) => self.store(r.with_cut(i, Cut { first: m, also: None, ..r.cuts[i] })),
            Heir::Open => {
                let w = if r.open == m { self } else { self.store(Region { open: m, ..r }) };
                w.store(Region { also: None, ..w.region() })
            },
        }
    }
}

// ---- passes ----

impl Region {
    /// `maps.move_into`, as far as `reached` says for each block of `from`:
    /// 0 untouched, 1 in both maps, 2 and more in `to` alone. So a block is
    /// in `to` before it is gone from `from` (proved of the code, stage 1).
    pub open spec fn moving(self, from: int, to: int, reached: spec_fn(int) -> nat) -> Region {
        Region {
            maps: self.maps
                .update(to, self.maps[to].union(ISet::new(|b: int| self.has(from, b) && reached(b) >= 1)))
                .update(from, ISet::new(|b: int| self.has(from, b) && reached(b) < 2)),
            ..self
        }
    }

    /// `maps.clear`.
    pub open spec fn clearing(self, m: int, reached: spec_fn(int) -> nat) -> Region {
        Region { maps: self.maps.update(m, ISet::new(|b: int| self.has(m, b) && reached(b) == 0)), ..self }
    }

    /// `maps.insert` and `maps.insert_range` into the open map's first
    /// part, for the blocks in `blocks`.
    pub open spec fn setting(self, blocks: ISet<int>, reached: spec_fn(int) -> nat) -> Region {
        Region {
            maps: self.maps.update(
                self.open,
                self.maps[self.open].union(ISet::new(|b: int| blocks.contains(b) && reached(b) >= 1)),
            ),
            ..self
        }
    }
}

/// A pass that is done.
pub open spec fn done() -> spec_fn(int) -> nat {
    |b: int| 2nat
}

impl World {
    pub open spec fn move_into(self, from: int, to: int) -> World {
        self.pass(self.region().moving(from, to, done()), self.region().moving(from, to, self.fate.reached))
    }

    /// `let_go`: map `m` is cleared if nothing names it, its discards
    /// first.
    pub open spec fn let_go(self, m: int) -> World {
        if self.region().named(m) {
            self
        } else {
            self.note(self.state.discards.update(m, ISet::empty()))
                .pass(self.region().clearing(m, done()), self.region().clearing(m, self.fate.reached))
        }
    }

    pub open spec fn set_bits(self, blocks: ISet<int>) -> World {
        self.pass(self.region().setting(blocks, done()), self.region().setting(blocks, self.fate.reached))
    }
}

// ---- the records ----

impl State {
    /// `needed`: a held cut whose number is in record `r`'s epochs reads
    /// its block. `told` is whether the cut state knows that the volume is
    /// a `cache` one: a start tells it only after the repair.
    pub open spec fn needed(self, r: int, told: bool) -> bool {
        let s = State { cache: told, ..self };
        exists|i: int| #[trigger] self.region.held(i) && self.region.records[r].block is Some
            && self.region.records_for(r, self.region.records[r].block->0, self.region.cuts[i].number)
            && s.reads(i, self.region.records[r].block->0)
    }

    /// `free_unneeded`, for the records that `reached` names: one store
    /// each, of the word with the block.
    pub open spec fn freeing(self, told: bool, reached: spec_fn(int) -> nat) -> Region {
        Region {
            records: Seq::new(self.region.records.len(), |r: int|
                if !self.needed(r, told) && reached(r) >= 1 {
                    Record { block: None, ..self.region.records[r] }
                } else {
                    self.region.records[r]
                }),
            ..self.region
        }
    }
}

impl World {
    pub open spec fn free_unneeded(self, told: bool) -> World {
        self.pass(self.state.freeing(told, done()), self.state.freeing(told, self.fate.reached))
    }

    /// `drop_unneeded_holes`.
    pub open spec fn drop_unneeded_holes(self) -> World {
        let r = self.region();
        let needed = (exists|i: int| #[trigger] r.held(i) && r.cuts[i].lo == 0)
            || (r.none_held() && r.open_lo == 0);
        if r.holes is Held && !needed { self.store(Region { holes: Holes::Dropped, ..r }) } else { self }
    }
}

// ---- a map is taken over ----

impl World {
    /// `take_discards` and `move_discards`: `also`'s discards that `first`'s
    /// changes leave, and all of `first`'s, are in `large`.
    pub open spec fn take_discards(self, first: int, also: int, small: int, large: int) -> World {
        let d = self.state.discards;
        let both = d[first].union(ISet::new(|b: int| d[also].contains(b) && !self.region().has(first, b)));
        self.note(d.update(large, both).update(small, ISet::empty()))
    }

    /// `finish`: a taking is finished. The smaller part is moved into the
    /// larger, and then the larger is named alone.
    pub open spec fn finish(self, heir: Heir) -> World {
        let first = self.region().first_of(heir);
        match self.region().also_of(heir) {
            None => self,
            Some(also) => if also == first {
                self.set_first(heir, first)
            } else {
                let first_is_larger = (self.fate.first_is_larger)(self.steps);
                let (small, large) = if first_is_larger { (also, first) } else { (first, also) };
                let moved = self.take_discards(first, also, small, large).move_into(small, large);
                // The open map names the larger as both parts first.
                moved.set_first(heir, large)
            },
        }
    }

    /// `give`: held cut `donor` gives its map to `heir` and is let go.
    pub open spec fn give(self, donor: int, heir: Heir) -> World {
        let w = self.name_donor(donor, heir);
        w.store(w.region().without_cut(donor)).finish(heir)
    }

    /// The first half of it: up to the store that names the donor's map as
    /// the second part of the heir's.
    pub open spec fn name_donor(self, donor: int, heir: Heir) -> World {
        let w = self.finish(Heir::Cut(donor));
        let map = w.region().cuts[donor].first;
        let lo = w.region().cuts[donor].lo;
        if w.region().also_of(heir) == Some(map) {
            // A start goes on with a taking that a death left.
            w
        } else {
            let w = w.finish(heir);
            let w = if heir is Open && w.region().only(donor) {
                w.store(Region { open_lo: lo, ..w.region() })
            } else {
                w
            };
            w.store(w.region().taking(heir, map, lo))
        }
    }
}

// ---- what happens to cuts ----

impl World {
    /// `freeze`. No write of the image is under way (A6), so each block
    /// that was being written holds something now, and that is the volume.
    pub open spec fn freeze(self) -> World {
        let w = self.settled();
        // A cut whose flush is under way gives way.
        let w = match w.region().in_phase(Phase::Flushing) {
            Some(i) => w.give(i, Heir::Open).free_unneeded(w.state.cache),
            None => w,
        };
        w.new_cut()
    }

    /// The rest of it, once no cut is in its flush. The entry is written
    /// first, word by word, and is no cut yet.
    pub open spec fn new_cut(self) -> World {
        let r = self.region();
        let number = r.count + 1;
        let lo = match r.newest(|i: int| true) { Some(i) => r.cuts[i].number, None => r.open_lo };
        let entry = r.free_entry();
        let clean = r.free_map();
        let w = self.store(r.with_cut(entry, Cut { number, ..r.cuts[entry] }));
        let named = Cut { first: r.open, also: None, lo, ..w.region().cuts[entry] };
        let w = w.store(w.region().with_cut(entry, named));
        let w = w.store(w.region().with_phase(entry, Phase::Flushing));
        w.count(number, clean)
    }

    /// The store that makes the cut: the count, with the clean map as the
    /// open one. The cut's instant is this store.
    pub open spec fn count(self, number: nat, clean: int) -> World {
        let s = self.state;
        let now = Instant { content: |b: int| s.files.now(b)->0, free: s.past.free };
        self.step(
            State {
                region: Region { count: number, open: clean, ..s.region },
                past: Past { at: s.past.at.insert(number, now), ..s.past },
                ..s
            },
            s,
        )
    }

    /// `flushed`: cut `i`'s flush has completed. For `told` see
    /// `State::needed`.
    pub open spec fn flushed(self, i: int, told: bool) -> World {
        let r = self.region();
        if !r.held(i) || !(r.cuts[i].phase is Flushing) {
            self
        } else {
            match r.in_phase(Phase::Waiting) {
                Some(waiting) => {
                    let w = self.give(waiting, Heir::Cut(i));
                    w.store(w.region().with_phase(i, Phase::Waiting)).free_unneeded(told)
                },
                None => if r.in_phase(Phase::Uploading) is None {
                    self.store(r.with_phase(i, Phase::Uploading))
                } else {
                    self.store(r.with_phase(i, Phase::Waiting))
                },
            }
        }
    }

    /// `flush_failed`. No newer cut is held (the note, P22), so the open
    /// map is the heir.
    pub open spec fn flush_failed(self, i: int) -> World {
        if self.region().held(i) && self.region().cuts[i].phase is Flushing {
            self.give(i, Heir::Open).free_unneeded(self.state.cache)
        } else {
            self
        }
    }

    /// `release`: the cut that is being uploaded is, and the one that waits
    /// is next. The oldest cut's map goes to nobody.
    pub open spec fn release(self) -> World {
        match self.region().in_phase(Phase::Uploading) {
            None => self,
            Some(i) => {
                let r = self.region();
                let number = r.cuts[i].number;
                let w = if r.only(i) { self.store(Region { open_lo: number, ..r }) } else { self };
                let s = w.state;
                let w = w.step(
                    State { region: s.region.without_cut(i), past: Past { released: number, ..s.past }, ..s },
                    s,
                );
                let w = w.let_go(r.cuts[i].first);
                let w = match r.in_phase(Phase::Waiting) {
                    Some(j) => w.store(w.region().with_phase(j, Phase::Uploading)),
                    None => w,
                };
                w.free_unneeded(self.state.cache).drop_unneeded_holes()
            },
        }
    }

    /// `abandon`: the oldest cut goes. If it was being uploaded, its map
    /// goes to the one that waits, or else to the one in its flush; if
    /// not, to the next one; and to the open map if there is none.
    pub open spec fn abandon(self) -> World {
        let r = self.region();
        match r.oldest() {
            None => self,
            Some(i) => {
                let waiting = r.in_phase(Phase::Waiting);
                let heir = if r.cuts[i].phase is Uploading {
                    match (waiting, r.in_phase(Phase::Flushing)) {
                        (Some(j), _) => Heir::Cut(j),
                        (None, Some(j)) => Heir::Cut(j),
                        (None, None) => Heir::Open,
                    }
                } else {
                    let rest = r.without_cut(i);
                    match rest.oldest() { Some(j) => Heir::Cut(j), None => Heir::Open }
                };
                let w = self.give(i, heir);
                let w = if r.cuts[i].phase is Uploading && waiting is Some {
                    w.store(w.region().with_phase(waiting->0, Phase::Uploading))
                } else {
                    w
                };
                w.free_unneeded(self.state.cache)
            },
        }
    }

    /// `abandon`, `n` times: the bound.
    pub open spec fn abandon_oldest(self, n: nat) -> World
        decreases n,
    {
        if n == 0 { self } else { self.abandon().abandon_oldest((n - 1) as nat) }
    }

    /// `abandon_all` and `abandon_all_present`: every cut goes, every
    /// discard, and then the whole volume counts as changed. On a `cache`
    /// volume the open map has every present block first.
    pub open spec fn abandon_all(self) -> World {
        let w = self.abandon_oldest(most_held() as nat);
        let w = w.note(Seq::new(map_count() as nat, |m: int| ISet::empty()));
        let w = if w.state.cache { w.set_bits(w.state.files.present) } else { w };
        w.store(Region { whole: w.region().count + 1, ..w.region() })
    }
}

// ---- a change ----

impl State {
    /// `wanted`: whether a held cut needs what `b` holds now, and since
    /// which epoch it holds it. `guess` stands for a `lo` that was planned
    /// before the bound took a cut: later, but not after the cut that
    /// needs it.
    pub open spec fn wanted(self, b: int, guess: nat) -> Option<nat> {
        let r = self.region;
        match r.newest(|i: int| r.in_cut(i, b)) {
            Some(i) => Some(if r.cuts[i].lo < guess <= r.cuts[i].number { guess } else { r.cuts[i].lo + 1 }),
            None => if exists|i: int| #[trigger] r.held(i) && self.reads(i, b) { Some(0nat) } else { None },
        }
    }

    /// `plan`: the blocks of a part of a change that get a copy. One that
    /// changed in this epoch already does not, nor one that got its record
    /// from a process that died before it could set the bit.
    pub open spec fn planned(self, from: int, to: int, b: int) -> bool {
        let r = self.region;
        &&& from <= b < to
        &&& !r.in_open(b)
        &&& !exists|k: int| 0 <= k < r.records.len() && (#[trigger] r.records[k]).block == Some(b)
            && r.records[k].hi == r.count + 1
        &&& self.wanted(b, 0) is Some
    }

    /// Each planned block has a slot of its own that no record names.
    pub open spec fn slots_free(self, from: int, to: int, slot: spec_fn(int) -> int) -> bool {
        &&& forall|b: int| #[trigger] self.planned(from, to, b) ==>
            0 <= slot(b) < self.region.records.len() && self.region.records[slot(b)].block is None
        &&& forall|b: int, c: int| #[trigger] self.planned(from, to, b) && #[trigger] self.planned(from, to, c)
            && b != c ==> slot(b) != slot(c)
    }

    /// Whether slot `r` is planned for a block below `fail`, and the block.
    pub open spec fn copied_to(self, from: int, to: int, slot: spec_fn(int) -> int, r: int) -> Option<int> {
        if exists|b: int| #[trigger] self.planned(from, to, b) && slot(b) == r {
            Some(choose|b: int| #[trigger] self.planned(from, to, b) && slot(b) == r)
        } else {
            None
        }
    }

    /// `record_plan`: the records of the copies below `fail`, as far as
    /// `reached` says for each slot. **The cuts are stored first, then the
    /// block**, which makes it a record.
    pub open spec fn recording(
        self,
        from: int,
        to: int,
        fail: int,
        slot: spec_fn(int) -> int,
        lo: spec_fn(int) -> nat,
        reached: spec_fn(int) -> nat,
    ) -> Region {
        Region {
            records: Seq::new(self.region.records.len(), |r: int| {
                let old = self.region.records[r];
                match self.copied_to(from, to, slot, r) {
                    Some(b) if b < fail && reached(r) >= 1 => Record {
                        block: if reached(r) >= 2 { Some(b) } else { old.block },
                        lo: self.wanted(b, lo(b))->0,
                        hi: self.region.count + 1,
                    },
                    _ => old,
                }
            }),
            ..self.region
        }
    }
}

/// The first number in `from..to` with `p`, or `to`.
pub open spec fn first_with(p: spec_fn(int) -> bool, from: int, to: int) -> int
    decreases to - from,
{
    if from >= to { to } else if p(from) { from } else { first_with(p, from + 1, to) }
}

/// `RUN_BLOCKS`: the blocks of one part of a change, at most.
pub open spec fn run_blocks() -> int { 256 }

impl World {
    /// `Plan::copy`: what the image holds, into each planned slot. The
    /// slots of the copies from `fail` on may hold anything, and so may all
    /// of them after a death.
    pub open spec fn write_copies(self, from: int, to: int, fail: int, slot: spec_fn(int) -> int) -> World {
        let s = self.state;
        let holds = |upto: int| Files {
            copies: |r: int| match s.copied_to(from, to, slot, r) {
                Some(b) => if b < upto { s.files.image[b] } else { (self.fate.torn)(r) },
                None => (s.files.copies)(r),
            },
            ..s.files
        };
        self.step(State { files: holds(fail), ..s }, State { files: holds(from), ..s })
    }

    /// `abandon_needing`: a copy of `b` could not be made. The cut that
    /// needs it goes, and every newer one, the newest first.
    pub open spec fn abandon_needing(self, b: int) -> World {
        let r = self.region();
        let needing = match r.newest(|i: int| r.in_cut(i, b)) {
            Some(i) => Some(i),
            None => r.newest(|i: int| self.state.reads(i, b)),
        };
        match needing {
            None => self,
            Some(i) =>
                self.abandon_down_to(r.cuts[i].number, most_held() as nat).free_unneeded(self.state.cache),
        }
    }

    /// The newest cut goes, to the open map, while its number is not below
    /// `number`.
    pub open spec fn abandon_down_to(self, number: nat, n: nat) -> World
        decreases n,
    {
        match self.region().newest(|i: int| true) {
            Some(i) if n > 0 && self.region().cuts[i].number >= number =>
                self.give(i, Heir::Open).abandon_down_to(number, (n - 1) as nat),
            _ => self,
        }
    }

    /// `clear_written`: a write wins over the discards before it.
    pub open spec fn clear_written(self, from: int, to: int) -> World {
        let r = self.region();
        let written = ISet::new(|b: int| from <= b < to);
        let d = self.state.discards.update(r.open, self.state.discards[r.open].difference(written));
        self.note(match r.also { Some(m) => d.update(m, d[m].difference(written)), None => d })
    }

    /// One part of a change, `from..to`: plan, copy, record, bits. The
    /// world after it, and where the change goes on.
    #[verifier::opaque]
    pub open spec fn part(self, from: int, to: int) -> (World, int) {
        let w = self.abandon_oldest((self.fate.bound_takes)(self.steps, from));
        let slot = |b: int| (self.fate.slot)(self.steps, from, b);
        let lo = |b: int| (self.fate.planned_lo)(self.steps, from, b);
        let s = w.state;
        // Where a copy fails. The read of an absent block always does
        // (A15), and with no slots there is no write.
        let slots = s.slots_free(from, to, slot);
        let fails = |b: int| s.planned(from, to, b)
            && (!slots || !s.files.present.contains(b)
                || (self.fate.copy_fails)(self.steps, from) == Some(b));
        let fail = first_with(fails, from, to);
        let w = if slots { w.write_copies(from, to, fail, slot) } else { w };
        let w = if slots {
            w.pass(
                w.state.recording(from, to, fail, slot, lo, done()),
                w.state.recording(from, to, fail, slot, lo, self.fate.reached),
            )
        } else {
            w
        };
        w.part_end(from, to, fail)
    }

    /// `set_bits`, of the blocks from `a` to `z` that are not in the open
    /// map.
    pub open spec fn new_bits(self, a: int, z: int) -> World {
        self.set_bits(ISet::new(|b: int| a <= b < z && !self.region().in_open(b)))
    }

    /// The end of `record_plan`: the bits, and the cuts that need the block
    /// whose copy failed.
    pub open spec fn part_end(self, from: int, to: int, fail: int) -> (World, int) {
        let w = self.new_bits(from, fail);
        if fail == to {
            (w.clear_written(from, to), to)
        } else {
            // The cuts that need the block go before its bit is set.
            let w = w.abandon_needing(fail).new_bits(fail, fail + 1);
            (w.clear_written(from, fail + 1), fail + 1)
        }
    }

    pub open spec fn parts(self, from: int, end: int) -> World
        decreases end - from,
    {
        if from >= end {
            self
        } else {
            let to = if from + run_blocks() < end { from + run_blocks() } else { end };
            let (w, next) = self.part(from, to);
            // It always goes on (`part_keeps`).
            if from < next <= to { w.parts(next, end) } else { w }
        }
    }

    /// `change`: blocks `from..end` are about to be written. **From its
    /// return on the threads may write them**, so the image's content there
    /// leaves the model.
    pub open spec fn change(self, from: int, end: int) -> World {
        let w = self.clear_written(from, end).parts(from, end);
        if w.dead {
            w
        } else {
            let written = ISet::new(|b: int| from <= b < end);
            let s = w.state;
            World {
                state: State {
                    files: Files { image: s.files.image.remove_keys(written), ..s.files },
                    past: Past { free: s.past.free.difference(written), ..s.past },
                    ..s
                },
                ..w
            }
        }
    }

    /// `discard`: nothing changes but what is noted, in memory. The state
    /// of a `cache` volume notes none.
    pub open spec fn discard(self, from: int, end: int) -> World {
        if self.dead || self.state.cache {
            self
        } else {
            let s = self.state;
            let blocks = ISet::new(|b: int| from <= b < end);
            World {
                state: State {
                    discards: s.discards.update(s.region.open, s.discards[s.region.open].union(blocks)),
                    past: Past { free: s.past.free.union(blocks), ..s.past },
                    ..s
                },
                ..self
            }
        }
    }

    /// No write is under way: the image holds something everywhere.
    pub open spec fn settled(self) -> World {
        let s = self.state;
        World {
            state: State {
                files: Files {
                    image: IMap::total(|b: int| if s.files.image.dom().contains(b) { s.files.image[b] } else { (self.fate.written)(b) }),
                    ..s.files
                },
                ..s
            },
            ..self
        }
    }
}

// ---- a start ----

impl World {
    /// The first step of `settle`: an entry that was not counted is none.
    pub open spec fn forget_uncounted(self, i: int) -> World {
        if self.region().cuts[i].number > self.region().count {
            self.store(self.region().without_cut(i))
        } else {
            self
        }
    }

    /// The taking that a death left, if it left one with the donor still
    /// held: the donor and its heir. There is at most one (`rule.rs`), so
    /// the loop of `settle` turns once.
    pub open spec fn left_taking(self) -> Option<(int, Heir)> {
        let r = self.region();
        let donor = |heir: Heir| r.newest(|i: int| r.also_of(heir) == Some(r.cuts[i].first));
        if r.also is Some && donor(Heir::Open) is Some {
            Some((donor(Heir::Open)->0, Heir::Open))
        } else if r.held(0) && r.cuts[0].also is Some && donor(Heir::Cut(0)) is Some {
            Some((donor(Heir::Cut(0))->0, Heir::Cut(0)))
        } else if r.held(1) && r.cuts[1].also is Some && donor(Heir::Cut(1)) is Some {
            Some((donor(Heir::Cut(1))->0, Heir::Cut(1)))
        } else if r.held(2) && r.cuts[2].also is Some && donor(Heir::Cut(2)) is Some {
            Some((donor(Heir::Cut(2))->0, Heir::Cut(2)))
        } else {
            None
        }
    }

    /// `finish`, for a cut that is held.
    pub open spec fn finish_held(self, i: int) -> World {
        if self.region().held(i) { self.finish(Heir::Cut(i)) } else { self }
    }

    /// `settle`, its first part: no entry is uncounted, and no map is in
    /// two parts.
    pub open spec fn settle_takings(self) -> World {
        let w = self.forget_uncounted(0).forget_uncounted(1).forget_uncounted(2);
        let w = match w.left_taking() { Some((donor, heir)) => w.give(donor, heir), None => w };
        w.finish_held(0).finish_held(1).finish_held(2).finish(Heir::Open)
    }

    /// `settle`: a start finishes what a death interrupted. A cut whose
    /// flush was under way takes the start's sync as its flush. The store
    /// tells the cut state only afterwards that the volume is a `cache`
    /// one, so until then it counts as a `complete` one's.
    pub open spec fn settle(self) -> World {
        let w = self.settle_takings();
        let w = match w.region().in_phase(Phase::Flushing) { Some(i) => w.flushed(i, false), None => w };
        let r = w.region();
        let w = match r.in_phase(Phase::Waiting) {
            Some(i) if r.in_phase(Phase::Uploading) is None => w.store(r.with_phase(i, Phase::Uploading)),
            _ => w,
        };
        w.let_go(0).let_go(1).let_go(2).let_go(3).free_unneeded(false).drop_unneeded_holes()
    }

    /// A start, by a new process with a fate of its own: `view`, then
    /// `take_up`.
    pub open spec fn start(state: State, fate: Fate) -> World {
        World { state, dead: false, steps: fate.steps, fate }.settle()
    }

    /// What a death leaves: the discards are gone, and a block that was
    /// being written holds anything.
    pub open spec fn died(self) -> State {
        State { discards: Seq::new(map_count() as nat, |m: int| ISet::empty()), ..self.settled().state }
    }
}

// ---- what can happen, in any order ----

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
    /// What the store sees to before a step beside the cut state: the
    /// assumptions of the note, §3.2. A step that breaks its own does not
    /// happen in the model.
    pub open spec fn allowed(self, op: Op) -> bool {
        match op {
            // A7, A14: a write that ended was allowed by `change`, in this
            // epoch.
            Op::Marked(blocks) => self.cache
                && forall|b: int| #[trigger] blocks.contains(b) ==> !self.files.image.dom().contains(b),
            // A8. A block that a write may be changing stays without a
            // content (`doing`).
            Op::Filled(blocks) => self.cache
                && forall|b: int| #[trigger] blocks.contains(b) ==> !self.files.present.contains(b),
            // A13: the base holds the block, and no map that counts names it.
            Op::Evicted(blocks) => self.cache && forall|b: int| #[trigger] blocks.contains(b) ==> {
                &&& self.files.now(b) == Some((self.files.base)(b))
                &&& !self.region.in_open(b)
                &&& forall|i: int| #[trigger] self.region.held(i) ==> !self.region.in_cut(i, b)
            },
            // A13, and one thing more: a move of the base changes no absent
            // block, **nor one that a whole cut leaves to the base**, held or
            // still open (`cuts.rs`, "What the note does not say").
            Op::BaseMoved(base) => self.cache && forall|b: int| (#[trigger] base(b)) != (self.files.base)(b) ==> {
                &&& self.files.present.contains(b)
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

impl World {
    /// `hold_every_block_if_whole`, and then the volume's file says
    /// `complete`. The cut state is told so at the next start; here it
    /// knows at once (`cuts.rs`).
    pub open spec fn promote(self) -> World {
        let r = self.region();
        let w = if r.none_held() && r.whole > r.open_lo { self.set_bits(ISet::full()) } else { self };
        w.step(State { cache: false, ..w.state }, w.state)
    }

    /// The operation, done or cut off by a death.
    pub open spec fn doing(self, op: Op) -> World {
        let s = self.state;
        let f = s.files;
        let with = |files: Files| World { state: State { files, ..s }, ..self };
        if !s.allowed(op) {
            self
        } else {
            match op {
                Op::Change { from, end } => self.change(from, end),
                Op::Discard { from, end } => self.discard(from, end),
                Op::Freeze => self.freeze(),
                Op::Flushed(i) => self.flushed(i, s.cache),
                Op::FlushFailed(i) => self.flush_failed(i),
                Op::Release => self.release(),
                Op::Abandon => self.abandon(),
                Op::AbandonAll => self.abandon_all(),
                Op::Marked(blocks) => with(Files { present: f.present.union(blocks), ..f }),
                Op::Filled(blocks) => with(Files {
                    present: f.present.union(blocks),
                    image: f.image.union_prefer_right(
                        IMap::new(|b: int| blocks.contains(b) && f.image.dom().contains(b), |b: int| (f.base)(b)),
                    ),
                    ..f
                }),
                Op::Evicted(blocks) => with(Files {
                    present: f.present.difference(blocks),
                    image: f.image.union_prefer_right(IMap::new(|b: int| blocks.contains(b), self.fate.written)),
                    ..f
                }),
                Op::BaseMoved(base) => with(Files { base, ..f }),
                Op::Promoted => self.promote(),
                Op::DiscardsCleared => self.note(Seq::new(map_count() as nat, |m: int| ISet::empty())),
                Op::Idle => self,
            }
        }
    }
}

/// What a state may begin as (`begin_with` and `begin_present`, the note's
/// §2.3), once its last store is made.
pub open spec fn begun(s: State) -> bool {
    let r = s.region;
    // No cut, no record, and no map but the open one has a block.
    &&& r.count == 0 && r.also == None::<int> && r.open_lo == 0 && r.open == 0
    &&& r.cuts.len() == most_held() && r.maps.len() == map_count() && s.discards.len() == map_count()
    &&& forall|i: int| 0 <= i < most_held() ==> (#[trigger] r.cuts[i]).number == 0
    &&& forall|m: int, b: int| 0 < m < map_count() ==> !#[trigger] r.has(m, b)
    &&& forall|m: int| 0 <= m < map_count() ==> #[trigger] s.discards[m] == ISet::<int>::empty()
    &&& forall|k: int| 0 <= k < r.records.len() ==> (#[trigger] r.records[k]).block == None::<int>
    &&& s.past.released == 0 && s.past.free == ISet::<int>::empty()
    // The files hold what they hold, and nothing is being written.
    &&& s.files.image.dom() == ISet::<int>::full()
    &&& !s.cache ==> s.files.present == ISet::<int>::full()
    // What it is given is true (A10):
    &&& if r.whole == 0 {
        // the blocks that may differ from the newest committed cut, which is
        // then instant 0;
        &&& r.holes == Holes::None
        &&& s.past.at.dom() == ISet::new(|m: nat| m == 0)
        &&& s.past.at[0].free == ISet::<int>::empty()
        &&& forall|b: int| !#[trigger] r.in_open(b) ==> s.files.now(b) == Some((s.past.at[0].content)(b))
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

/// One operation and its fate. After a death the next one is a start,
/// whatever `op` says.
pub ghost struct Event {
    pub op: Op,
    pub fate: Fate,
}

/// The state, and whether a process works on it.
pub ghost struct Moment {
    pub state: State,
    pub alive: bool,
}

pub open spec fn next(m: Moment, event: Event) -> Moment {
    let w = if m.alive {
        World { state: m.state, dead: false, steps: event.fate.steps, fate: event.fate }.doing(event.op)
    } else {
        World::start(m.state, event.fate)
    };
    // The step that is not made any more, if the process still lives, is
    // the death between two operations.
    if w.dead || w.steps == 0 {
        Moment { state: w.died(), alive: false }
    } else {
        Moment { state: w.state, alive: true }
    }
}

/// What has become of `state` after `events`, in this order.
pub open spec fn after(state: State, events: Seq<Event>) -> Moment
    decreases events.len(),
{
    if events.len() == 0 {
        Moment { state, alive: true }
    } else {
        next(after(state, events.drop_last()), events.last())
    }
}

} // verus!
