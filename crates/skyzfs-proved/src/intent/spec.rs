//! What the intent map does: the specification, apart from its proofs
//! (`proof.rs`) and from the code (`intent.rs`).
//!
//! It states design §5.2 (`docs/skyzfs-design.md`), "An intent map for
//! the other case": a write into a region begins only once the region's
//! bit is on the disk for certain.
//!
//! # How to read it
//!
//! `State` is the whole value of a map, as sets of regions over all its
//! pages. Each function that changes a map has one function here that
//! gives the whole value after the call, by the fields that change and
//! `..self` for all the others: `State::set`, `State::written`,
//! `State::sync_begun`, ... The code is proved to do exactly that
//! (the `ensures` lines in `intent.rs`).
//!
//! That these are the right functions is what the theorems at the end
//! say, the first of any sequence of calls:
//!
//! - **safety** (`durable_is_on_the_disk`): whatever a power cut leaves
//!   of the map's file, it names every region whose bit counts as durable;
//! - **progress** (`a_round_makes_durable`): a range that is set,
//!   written and synced is covered;
//! - **two maps** (`swapped_ends_change_nothing`): the end of a sync,
//!   given to another map, changes nothing there.
//!
//! What the disk may hold after a power cut is said by `Disk`, which
//! keeps its own account: which writes each sync of the file covers, and
//! which syncs ended well. It never asks the map, so a map that takes the
//! end of one sync for that of another does not pass for safe. That a
//! disk does no worse than `Disk` says is assumed (`TRUSTED.md`).

use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
use super::{proof, Holds, Write, PAGE, PER_PAGE, WORDS_PER_PAGE};
use super::{Base, IntentMap, Shape, SyncToken};
#[cfg(verus_keep_ghost)]
use crate::maps::spec::bit;

verus! {

/// The bit page of region `r`. Page 0 is the header.
pub open spec fn page_of(r: int) -> int {
    r / (PER_PAGE as int) + 1
}

/// The bit pages of some regions.
pub open spec fn pages_of(regions: ISet<int>) -> ISet<int> {
    ISet::new(|p: int| exists|r: int| #[trigger] regions.contains(r) && page_of(r) == p)
}

/// How many of the regions `from..to` are in `regions`.
pub open spec fn tally(regions: ISet<int>, from: int, to: int) -> nat
    decreases to - from,
{
    if from >= to { 0 } else { tally(regions, from, to - 1) + if regions.contains(to - 1) { 1nat } else { 0 } }
}

// Regions of the volume. Design §5.2: the unit is a region, not a block.
impl Shape {
    pub open spec fn region_count(&self) -> int {
        (self.blocks + self.region_blocks - 1) / (self.region_blocks as int)
    }

    pub open spec fn page_count(&self) -> int {
        (self.region_count() + PER_PAGE - 1) / (PER_PAGE as int)
    }

    /// The regions that a block of `first..first + count` lies in, of the
    /// blocks that the volume has.
    pub open spec fn touched(&self, first: int, count: int) -> ISet<int> {
        ISet::new(|r: int| exists|b: int|
            first <= b < first + count && 0 <= b < self.blocks && #[trigger] (b / (self.region_blocks as int)) == r)
    }

    /// The blocks of region `r`, as `(first, count)`. The last region may
    /// be short, and one that the volume does not have has none.
    pub open spec fn region_at(&self, r: int) -> (u64, u64) {
        let first = r * self.region_blocks;
        if r >= self.region_count() {
            (self.blocks, 0)
        } else if self.region_blocks <= self.blocks - first {
            (first as u64, self.region_blocks)
        } else {
            (first as u64, (self.blocks - first) as u64)
        }
    }
}

// How a map's bits lie in memory.

/// The word of region `r`'s bit in a vector of bits.
pub open spec fn word_of(r: int) -> int {
    r / (PER_PAGE as int) * WORDS_PER_PAGE + r % (PER_PAGE as int) / 64
}

/// The bit of region `r` in its word.
pub open spec fn bit_of(r: int) -> int {
    r % (PER_PAGE as int) % 64
}

/// The regions that a vector of bits names. Some of them may lie past
/// the volume's last region: a page has room for more.
pub open spec fn regions_in(bits: Seq<u64>) -> ISet<int> {
    ISet::new(|r: int| 0 <= r && word_of(r) < bits.len() && bit(bits[word_of(r)], bit_of(r)))
}

/// The regions that the words of page `page` name.
pub open spec fn regions_on(page: int, words: Seq<u64>) -> ISet<int> {
    ISet::new(|r: int| 0 <= r && page_of(r) == page && bit(words[r % (PER_PAGE as int) / 64], bit_of(r)))
}

/// The regions that some pages' records name, bit page `p` at `p - 1`.
pub open spec fn regions_recorded(records: Seq<Option<Vec<u64>>>) -> ISet<int> {
    ISet::new(|r: int| 0 <= r && page_of(r) <= records.len()
        && (records[page_of(r) - 1] matches Some(words) && regions_on(page_of(r), words@).contains(r)))
}

/// The pages that are marked.
pub open spec fn marked(pages: Seq<bool>) -> ISet<int> {
    ISet::new(|p: int| 0 <= p < pages.len() && pages[p])
}

/// The whole value of a map.
#[verifier::ext_equal]
pub ghost struct State {
    pub shape: Shape,
    /// The start token that it is kept under.
    pub token: Seq<u8>,
    /// The newest cut committed.
    pub base: Option<Base>,
    /// The regions named: those that may differ from the base.
    pub bits: ISet<int>,
    /// The regions whose bit the disk holds for certain.
    pub durable: ISet<int>,
    /// The pages to be written; 0 is the header.
    pub dirty: ISet<int>,
    /// The regions named in the newest write of a page written since the
    /// last sync began.
    pub unsynced: ISet<int>,
    /// While a sync runs: the regions that it makes durable if it ends
    /// well. They are named in a write that it covers, and in every write
    /// of their page since.
    pub syncing: Option<ISet<int>>,
    /// How many syncs have begun.
    pub begun: int,
}

/// The value of a map, all of it: a field added to `IntentMap` does not
/// compile here before this says what it means. The number of regions
/// named is no part of it: it follows from `bits` (`wf`).
impl View for IntentMap {
    type V = State;

    open(super) spec fn view(&self) -> State {
        let IntentMap { shape, token, base, bits, tallied: _, durable, dirty, unsynced, syncing, running, begun } = *self;
        State {
            shape,
            token: token@,
            base,
            bits: regions_in(bits@),
            durable: regions_in(durable@),
            dirty: marked(dirty@),
            unsynced: regions_recorded(unsynced@),
            syncing: if running { Some(regions_recorded(syncing@)) } else { None },
            begun: begun as int,
        }
    }
}

impl IntentMap {
    /// What every map has: room for the bits of each region of its volume,
    /// a record for each page, no record of a sync that has ended, and the
    /// right count of the regions named.
    pub open(super) spec fn wf(&self) -> bool {
        let pages = self.shape.page_count();
        &&& usize::BITS == 64
        &&& self.shape.region_blocks > 0
        &&& self.bits.len() == pages * WORDS_PER_PAGE
        &&& self.tallied == tally(regions_in(self.bits@), 0, self.shape.region_count())
        &&& self.durable.len() == pages * WORDS_PER_PAGE
        &&& self.dirty.len() == pages + 1
        &&& whole_records(self.unsynced@, pages)
        &&& whole_records(self.syncing@, pages)
        &&& !self.running ==> forall|p: int| 0 <= p < pages ==> #[trigger] self.syncing[p] is None
    }
}

/// There is a place for each page, and a record has a page's words.
pub open spec fn whole_records(records: Seq<Option<Vec<u64>>>, pages: int) -> bool {
    &&& records.len() == pages
    &&& forall|p: int| 0 <= p < pages && #[trigger] records[p] is Some ==> records[p]->0.len() == WORDS_PER_PAGE
}

impl SyncToken {
    pub open(super) spec fn map(&self) -> Seq<u8> {
        self.map@
    }

    pub open(super) spec fn id(&self) -> int {
        self.id as int
    }
}

// What each function does.
impl State {
    /// `IntentMap::new`: every region of the volume named, none durable,
    /// every page to be written.
    pub open spec fn new(shape: Shape, token: [u8; 16]) -> State {
        State {
            shape,
            token: token@,
            base: None,
            bits: ISet::new(|r: int| 0 <= r < shape.region_count()),
            durable: ISet::empty(),
            dirty: ISet::new(|p: int| 0 <= p <= shape.page_count()),
            unsynced: ISet::empty(),
            syncing: None,
            begun: 0,
        }
    }

    /// `IntentMap::found`: what the file names is named and durable, and
    /// nothing is to be written.
    pub open spec fn found(shape: Shape, token: [u8; 16], base: Option<Base>, bits: ISet<int>) -> State {
        State {
            shape,
            token: token@,
            base,
            bits,
            durable: bits,
            dirty: ISet::empty(),
            unsynced: ISet::empty(),
            syncing: None,
            begun: 0,
        }
    }

    /// `IntentMap::kept_by`: under another token. A sync that runs is over
    /// and made nothing durable; the pages of what it covered are to be
    /// written again, and the header.
    pub open spec fn kept_by(self, token: Seq<u8>) -> State {
        State {
            token,
            dirty: self.dirty.insert(0).union(pages_of(if self.syncing is Some { self.syncing->0 } else { ISet::empty() })),
            syncing: None,
            ..self
        }
    }

    /// `IntentMap::commit`: another base, and the header to be written.
    pub open spec fn committed(self, base: Base) -> State {
        State { base: Some(base), dirty: self.dirty.insert(0), ..self }
    }

    /// `IntentMap::covers`: every region that the blocks touch is named,
    /// and its bit durable.
    pub open spec fn covers(self, first: int, count: int) -> bool {
        self.shape.touched(first, count).subset_of(self.bits.intersect(self.durable))
    }

    /// `IntentMap::set`: the regions that the blocks touch are named, and
    /// the page of each whose bit is not durable is to be written.
    pub open spec fn set(self, first: int, count: int) -> State {
        let touched = self.shape.touched(first, count);
        State { bits: self.bits.union(touched), dirty: self.dirty.union(pages_of(touched.difference(self.durable))), ..self }
    }

    /// `IntentMap::clear`, where it clears `gone`: their pages are to be
    /// written. They stay durable until they are.
    pub open spec fn cleared(self, gone: ISet<int>) -> State {
        State { bits: self.bits.difference(gone), dirty: self.dirty.union(pages_of(gone)), ..self }
    }

    /// The regions of `regions`, less those of a page to be written that
    /// are no longer named: what that page's write leaves of them.
    pub open spec fn narrowed(self, regions: ISet<int>) -> ISet<int> {
        ISet::new(|r: int| regions.contains(r) && (self.dirty.contains(page_of(r)) ==> self.bits.contains(r)))
    }

    /// `IntentMap::write_begin`: each page to be written is written as the
    /// map is now, and none is left. A bit that a write clears is no
    /// longer durable, nor is it for the sync under way.
    pub open spec fn written(self) -> State {
        State {
            durable: self.narrowed(self.durable),
            syncing: match self.syncing { Some(regions) => Some(self.narrowed(regions)), None => None },
            unsynced: ISet::new(|r: int| if self.dirty.contains(page_of(r)) { self.bits.contains(r) } else { self.unsynced.contains(r) }),
            dirty: ISet::empty(),
            ..self
        }
    }

    /// Whether `write` is the one of page `page`: at that page's place,
    /// and with what the map says of it.
    pub open spec fn is_write(self, page: int, write: Write) -> bool {
        &&& write.at == page * PAGE
        &&& match write.holds {
            Holds::Header { shape, token, base } => page == 0 && shape == self.shape && token@ == self.token && base == self.base,
            Holds::Bits { page: number, words } => page > 0 && number == page && words.len() == WORDS_PER_PAGE
                && regions_on(page, words@) == self.bits.intersect(ISet::new(|r: int| page_of(r) == page)),
        }
    }

    /// `IntentMap::write_begin` gives one write for each page to be
    /// written, in the order of the pages.
    pub open spec fn writes(self, writes: Seq<Write>) -> bool {
        exists|pages: Seq<int>| {
            &&& pages.len() == writes.len()
            &&& forall|i: int, j: int| 0 <= i < j < pages.len() ==> pages[i] < pages[j]
            &&& forall|p: int| self.dirty.contains(p) <==> #[trigger] pages.contains(p)
            &&& forall|i: int| 0 <= i < pages.len() ==> self.is_write(#[trigger] pages[i], writes[i])
        }
    }

    /// `IntentMap::sync_begin`: refused while a sync runs, since the end of
    /// the first would make the second's bits durable (and once the
    /// numbers of syncs are used up).
    pub open spec fn may_sync(self) -> bool {
        self.syncing is None && self.begun < u64::MAX
    }

    /// `IntentMap::sync_begin`, where it is not refused: the sync covers
    /// what was written since the last one began.
    pub open spec fn sync_begun(self) -> State {
        State { syncing: Some(self.unsynced), unsynced: ISet::empty(), begun: self.begun + 1, ..self }
    }

    /// Whether `token` is that of this map's sync under way.
    pub open spec fn ends(self, token: SyncToken) -> bool {
        self.syncing is Some && token.map() == self.token && token.id() == self.begun
    }

    /// `IntentMap::synced`: the sync of `token` has ended, and if it went
    /// well, what it covered is durable. The token of any other sync, or
    /// of another map, changes nothing.
    pub open spec fn synced(self, token: SyncToken, ok: bool) -> State {
        if !self.ends(token) {
            self
        } else if ok {
            State { durable: self.durable.union(self.syncing->0), syncing: None, ..self }
        } else {
            State { syncing: None, ..self }
        }
    }
}

// The disk.

/// For each bit page, how many of its writes.
pub type Counts = spec_fn(int) -> int;

/// The file of a map as the disk has it: the writes of its bit pages, and
/// what the syncs of it cover. What the map believes of them has no part
/// in it.
///
/// After a sync that failed, the next one that ends well covers only the
/// pages written since the failed one began: Linux may drop what it could
/// not write, and then report the next sync as good. One case is left out:
/// the loss of a page written **while** the failed sync ran may be
/// reported with that sync alone, and here the next one covers it. The
/// store may sync the map again after a failed sync, but it begins no
/// write then, so nothing rests on it (`TRUSTED.md`).
pub ghost struct Disk {
    /// For each bit page, the regions that each write of it named, in
    /// order.
    pub log: spec_fn(int) -> Seq<ISet<int>>,
    /// For each bit page, how many of its writes a power cut can no longer
    /// take back: the last of them, or a later write, is there.
    pub sure: Counts,
    /// Whether each bit page was written since the last sync began.
    pub fresh: spec_fn(int) -> bool,
    /// For each sync of the file that has begun, by the two parts of its
    /// token: what `sure` is at least, once that sync has ended well.
    pub syncs: spec_fn(Seq<u8>, int) -> Option<Counts>,
}

impl Disk {
    /// Each page of `pages` is written, and names those of `bits` that lie
    /// in it.
    pub open spec fn written(self, pages: ISet<int>, bits: ISet<int>) -> Disk {
        Disk {
            log: |p: int| if pages.contains(p) {
                (self.log)(p).push(bits.intersect(ISet::new(|r: int| page_of(r) == p)))
            } else {
                (self.log)(p)
            },
            fresh: |p: int| pages.contains(p) || (self.fresh)(p),
            ..self
        }
    }

    /// A sync of the file begins, that of the token `map` and `id`. It
    /// covers every write so far of a page written since the last sync
    /// began, and of any other page only what is sure already.
    pub open spec fn sync_begun(self, map: Seq<u8>, id: int) -> Disk {
        let covered = |p: int| if (self.fresh)(p) { (self.log)(p).len() as int } else { (self.sure)(p) };
        Disk {
            fresh: |p: int| false,
            syncs: |m: Seq<u8>, i: int| if m == map && i == id { Some(covered) } else { (self.syncs)(m, i) },
            ..self
        }
    }

    /// The sync of the token `map` and `id` has ended well. It makes sure
    /// what it covered when it began, and no more.
    pub open spec fn synced(self, map: Seq<u8>, id: int) -> Disk {
        match (self.syncs)(map, id) {
            Some(covered) => Disk { sure: |p: int| if covered(p) > (self.sure)(p) { covered(p) } else { (self.sure)(p) }, ..self },
            None => self,
        }
    }

    /// What a power cut may leave of page `page`, if it is whole: the
    /// newest write that a sync covered, or any later one. Before the
    /// first sync, anything. (That a page that is not whole is seen to be
    /// so is the page format's.)
    pub open spec fn may_hold(self, page: int, regions: ISet<int>) -> bool {
        ||| (self.sure)(page) == 0
        ||| exists|i: int| (self.sure)(page) - 1 <= i < (self.log)(page).len() && #[trigger] (self.log)(page)[i] == regions
    }

    /// Whatever a power cut leaves of a page names those of `regions` that
    /// lie in it.
    pub open spec fn keeps(self, regions: ISet<int>) -> bool {
        forall|r: int, left: ISet<int>| regions.contains(r) && #[trigger] self.may_hold(page_of(r), left) ==> #[trigger] left.contains(r)
    }
}

/// A map and its file.
pub ghost struct World {
    pub map: State,
    pub disk: Disk,
}

/// One call of a function that changes a map, and what it means for the
/// file.
pub ghost enum Step {
    KeptBy { under: Seq<u8> },
    Commit { base: Base },
    Set { first: int, count: int },
    Clear { gone: ISet<int> },
    WriteBegin,
    SyncBegin,
    Synced { token: SyncToken, ok: bool },
}

impl World {
    /// A map just begun, whose file may hold anything.
    pub open spec fn new(shape: Shape, token: [u8; 16]) -> World {
        World {
            map: State::new(shape, token),
            disk: Disk { log: |p: int| Seq::empty(), sure: |p: int| 0, fresh: |p: int| false, syncs: |m: Seq<u8>, i: int| None },
        }
    }

    /// A map found in a file, which is synced.
    pub open spec fn found(shape: Shape, token: [u8; 16], base: Option<Base>, bits: ISet<int>) -> World {
        World {
            map: State::found(shape, token, base, bits),
            disk: Disk {
                log: |p: int| seq![bits.intersect(ISet::new(|r: int| page_of(r) == p))],
                sure: |p: int| 1,
                fresh: |p: int| false,
                syncs: |m: Seq<u8>, i: int| None,
            },
        }
    }

    pub open spec fn step(self, step: Step) -> World {
        let World { map, disk } = self;
        match step {
            Step::KeptBy { under } => World { map: map.kept_by(under), ..self },
            Step::Commit { base } => World { map: map.committed(base), ..self },
            Step::Set { first, count } => World { map: map.set(first, count), ..self },
            Step::Clear { gone } => World { map: map.cleared(gone), ..self },
            // A write of each page to be written, after the earlier ones.
            Step::WriteBegin => World { map: map.written(), disk: disk.written(map.dirty, map.bits) },
            // A sync of the file begins, unless the map refuses it.
            Step::SyncBegin => if map.may_sync() {
                World { map: map.sync_begun(), disk: disk.sync_begun(map.token, map.begun + 1) }
            } else {
                self
            },
            // The sync of the file that the token stands for has ended:
            // any that has begun, whether or not the map still waits for it.
            Step::Synced { token, ok } => World {
                map: map.synced(token, ok),
                disk: if ok { disk.synced(token.map(), token.id()) } else { disk },
            },
        }
    }

    pub open spec fn after(self, steps: Seq<Step>) -> World
        decreases steps.len(),
    {
        if steps.len() == 0 { self } else { self.after(steps.drop_last()).step(steps.last()) }
    }

    /// Whatever a power cut leaves of the file names each region whose bit
    /// the map counts as durable.
    pub open spec fn safe(self) -> bool {
        self.disk.keeps(self.map.durable)
    }
}

/// **Safety** (design §5.2, "Set before written"). After any sequence of
/// calls, a bit counted as durable is in whatever a power cut leaves of
/// the map's file.
pub proof fn durable_is_on_the_disk(shape: Shape, token: [u8; 16], base: Option<Base>, bits: ISet<int>, steps: Seq<Step>)
    ensures
        World::new(shape, token).after(steps).safe(),
        World::found(shape, token, base, bits).after(steps).safe(),
{
    proof::safe_after(shape, token, base, bits, steps);
}

/// **Progress** (design §5.2: a write waits until the bit is written and
/// synced, and no longer). Where no sync runs, blocks that are set,
/// written and synced are covered.
pub proof fn a_round_makes_durable(map: State, first: int, count: int, token: SyncToken)
    requires
        map.may_sync(),
        map.set(first, count).written().sync_begun().ends(token),
    ensures map.set(first, count).written().sync_begun().synced(token, true).covers(first, count),
{
    proof::round(map, first, count, token);
}

/// The ends of two maps' syncs, each given to the other map, change
/// neither (FIP-0001 §4.2).
pub proof fn swapped_ends_change_nothing(a: State, b: State, of_a: SyncToken, of_b: SyncToken, ok: bool)
    requires a.ends(of_a), b.ends(of_b), a.token != b.token,
    ensures a.synced(of_b, ok) == a, b.synced(of_a, ok) == b,
{
}

} // verus!
