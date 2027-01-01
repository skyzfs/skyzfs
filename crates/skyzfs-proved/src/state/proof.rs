//! The proofs of what [`spec`](super::spec) states of the cut state.
//! Nothing here but the first section needs a review as a statement; the
//! verifier checks all of it.

use super::*;
#[cfg(verus_keep_ghost)]
use crate::{
    cuts::{
        proof::{change_steps_keep, free_steps_keep},
        spec as theorem,
    },
    intent::{proof::*, spec::tally},
    maps::proof::*,
    maps::spec::{bit, range_mask, words_of as map_words},
};

verus! {

// ---- what follows from the specification ----

/// **P1: the parts of the region lie one after the other**, and end inside
/// it: the header, the four maps, the records, the hole set, and the
/// imports' note.
proof fn parts_lie_apart(version: int, blocks: int, records: int)
    requires usize::BITS == 64, 0 <= blocks <= MOST, 0 <= records <= MOST,
    ensures
        // The header's words, one after the other: the names have two each.
        at::MAGIC < at::VERSION < at::BLOCKS < at::RECORDS < at::BOOT,
        at::BOOT + 2 <= at::IDENTITY, at::IDENTITY + 2 <= at::START, at::START + 2 <= at::COUNT,
        at::COUNT < at::OPEN_LO < at::WHOLE < at::ABANDONED < at::OPEN_ALSO < at::MARK_SEL < at::MARK,
        at::MARK + 2 * STATE_WORDS <= at::NEWEST_SEL < at::NEWEST,
        at::NEWEST + 2 * STATE_WORDS <= at::CUTS,
        forall|i: int, j: int| 0 <= i < j < HELD ==> #[trigger] cut_at(i) + CUT_WORDS <= #[trigger] cut_at(j),
        cut_at(HELD as int) <= at::STATE_ID, at::STATE_ID + 2 <= at::HEADER,
        forall|m: int, n: int| 0 <= m < n < MAPS ==>
            #[trigger] maps_of(blocks).at(m, maps_of(blocks).stride()) <= #[trigger] maps_of(blocks).at(n, 0),
        maps_of(blocks).wf(), maps_of(blocks).at(0, 0) == at::HEADER, maps_of(blocks).at(MAPS as int, 0) == record_at(blocks, 0),
        forall|i: int, j: int| 0 <= i < j <= records ==> #[trigger] record_at(blocks, i) + 2 <= #[trigger] record_at(blocks, j),
        record_at(blocks, records) <= words_needed(version, blocks, records) <= usize::MAX,
        // The hole set's two words and its bits, and the note after them.
        version >= 3 ==> record_at(blocks, records) + HOLE_HEADER + set_words_of(blocks) <= note_at(blocks, records) <= words_needed(version, blocks, records),
        version >= 4 ==> note_at(blocks, records) + NOTE_WORDS <= words_needed(version, blocks, records),
{
    let m = maps_of(blocks);
    assert forall|a: int, b: int| 0 <= a < b < MAPS implies #[trigger] m.at(a, m.stride()) <= #[trigger] m.at(b, 0) by {
        assert(a * m.stride() + m.stride() <= b * m.stride()) by (nonlinear_arith) requires a < b, m.stride() >= 0;
    }
}

/// A state that was just begun has no note: its words are zeros, so the
/// bit that says a daemon keeps one is not set.
proof fn begun_has_no_note(v: Seq<u64>, g: Given)
    requires usize::BITS == 64, begun(v, g), 0 <= g.blocks < MOST, 0 <= g.records <= MOST, g.version >= 4,
    ensures forall|k: int| note_at(g.blocks, g.records) <= k < note_at(g.blocks, g.records) + NOTE_WORDS ==> #[trigger] v[k] == 0,
{
    parts_lie_apart(g.version, g.blocks, g.records);
}

/// **P47: a start takes up what was just begun**, for the owner that it
/// was begun for, by all the bytes that say whose it is.
proof fn begun_is_taken_up(v: Seq<u64>, size: u64, g: Given, owner: Owner)
    requires
        usize::BITS == 64, begun(v, g), g.blocks == size as int / 4096, 0 <= g.records <= MOST, 2 <= g.version <= 4,
    ensures refusal(v, size, owner) is None <==> owner == g.owner,
{
    assert(count_of(0) == 0) by (bit_vector);
    if refusal(v, size, owner) is None {
        same_id(owner.volume@, g.owner.volume@);
        same_id(owner.boot@, g.owner.boot@);
        same_id(owner.start@, g.owner.start@);
        assert(owner.volume@ =~= g.owner.volume@ && owner.boot@ =~= g.owner.boot@ && owner.start@ =~= g.owner.start@);
        assert(owner.volume == g.owner.volume && owner.boot == g.owner.boot && owner.start == g.owner.start);
    }
}

/// **What a begin leaves is what the theorem of the held cuts begins
/// with** ([`theorem::begun`]), where what the begin was given is true
/// (A10), as the store sees to: `s` is everything at that moment, and its
/// region is the one that lies in the words.
proof fn begun_as_the_theorem_asks(v: Seq<u64>, g: Given, s: theorem::State)
    requires
        usize::BITS == 64, begun(v, g), 0 <= g.blocks < MOST, 0 <= g.records <= MOST, 2 <= g.version <= 4,
        s.region == region_of(v, g.version, g.blocks, g.records),
        // In memory: no discard. A start knows of no cut.
        s.discards == Seq::new(4, |m: int| ISet::<int>::empty()), s.past.released == 0,
        s.cache ==> s.past.free == ISet::<int>::empty(),
        // Nothing is being written, and a `complete` volume has every block.
        s.files.image.dom() == ISet::<int>::full(), !s.cache ==> s.files.present == ISet::<int>::full(),
        // A `cache` volume is begun by `begin_present`, or from an intent map.
        g.present ==> s.cache && g.changed is Some, s.cache ==> g.changed is Some,
        if g.whole() {
            &&& s.past.at.dom() == ISet::<nat>::empty()
            &&& s.cache ==> forall|b: int| #[trigger] s.files.present.contains(b) == in_ranges(g.blocks, g.ranges(), b)
            &&& g.has_set() ==> forall|b: int| 0 <= b < g.blocks && #[trigger] is_hole(g.blocks, g.holes->0, b / 16)
                ==> s.files.now(b) == Some(theorem::zeros())
        } else {
            &&& s.past.at.dom() == ISet::new(|m: nat| m == 0)
            &&& s.cache ==> s.past.at[0].free == ISet::<int>::empty()
            &&& forall|b: int| !#[trigger] in_ranges(g.blocks, g.ranges(), b) ==> {
                &&& s.files.now(b) == Some((s.past.at[0].content)(b))
                &&& s.past.at[0].free.contains(b) ==> s.past.free.contains(b)
            }
            &&& forall|b: int| #[trigger] in_ranges(g.blocks, g.ranges(), b) ==> s.files.present.contains(b)
        },
    ensures theorem::begun(s),
{
    let (r, m, set) = (s.region, maps_of(g.blocks), record_at(g.blocks, g.records));
    assert(count_of(0) == 0 && open_of(0) == 0) by (bit_vector);
    parts_lie_apart(g.version, g.blocks, g.records);
    no_bits();
    assert forall|n: int, b: int| 0 < n < 4 implies !#[trigger] r.has(n, b) by {
        if 0 <= b < g.blocks {
            assert(m.at(0, m.stride()) <= m.at(n, 0));
            assert(m.at(n, m.stride()) <= m.at(4, 0)) by (nonlinear_arith) requires n < 4, m.stride() >= 0, m.at(n, m.stride()) == m.base + n * m.stride() + m.stride(), m.at(4, 0) == m.base + 4 * m.stride();
        }
    }
    assert forall|b: int| #[trigger] r.in_open(b) == in_ranges(g.blocks, g.ranges(), b) by {
        if 0 <= b < g.blocks { assert(m.has(v, 0, b) == in_ranges(g.blocks, g.ranges(), b)); }
    }
    assert forall|k: int| 0 <= k < r.records.len() implies (#[trigger] r.records[k]).block == None::<int> by {
        assert(record_at(g.blocks, k) + 2 <= set);
    }
    assert forall|b: int| !#[trigger] in_ranges(g.blocks, g.ranges(), b) implies !r.in_open(b) by {}
    if g.has_set() {
        let bits = v.subrange(set + 2, set + 2 + set_words_of(g.blocks));
        assert forall|b: int| #[trigger] r.in_hole(b) implies s.files.now(b) == Some(theorem::zeros()) by {
            assert(has_bit(bits, b / 16) == is_hole(g.blocks, g.holes->0, b / 16));
        }
    }
}

/// **After a begin the index and the free slots are as the region has the
/// records** (P10): there are none.
proof fn begun_is_indexed<R: Region>(state: &CutState<R>, g: Given, bound: u64)
    requires
        usize::BITS == 64, begun(state.words(), g), 0 <= g.blocks < MOST, 0 <= g.records <= MOST, 2 <= g.version <= 4,
        state.as_new(g.version, g.blocks, g.records, bound),
    ensures state.indexed(),
{
    parts_lie_apart(g.version, g.blocks, g.records);
    let free = state.free_records@;
    assert forall|i: int| 0 <= i < g.records implies #[trigger] free.contains(i as usize) by { assert(free[g.records - 1 - i] == i as usize); }
}

// ---- a change, for the theorem ----

/// **What a part of a change needs of the region is what the theorem's rule
/// gives** (P1 to P12): where the state and the files at its beginning are
/// `s`, a state at rest that keeps the rule, then so is every step of the
/// part, a death between any two of its stores or in the middle of a write
/// of copies included. The region may therefore be held to the rule of the
/// theorem.
pub(super) proof fn a_change_keeps_the_rule<R: Region>(state: &CutState<R>, v0: Seq<u64>, s: theorem::State, from: int, to: int,
    v: Seq<u64>, f: theorem::Files, fail: int, slot: spec_fn(int) -> int, reached: spec_fn(int) -> nat)
    requires
        s.rule(), s.rest() && s.noted_right(), s.region == state.region_in(v0), s.cache == state.is_cache(),
        state.changing(v0, s.files, from, to, v, f, fail, slot, reached),
    ensures (theorem::State { region: state.region_in(v), files: f, ..s }).rule(),
{
    let t = state.seen(v0);
    if v != v0 {
        assert forall|b: int| #[trigger] t.planned(from, to, b) && b < fail implies f.present.contains(b)
            && (f.image.dom().contains(b) ==> (f.copies)(slot(b)) == f.image[b]) by {
            assert(is_of_image(f, b, (f.copies)(slot(b))));
        }
    }
    change_steps_keep(s, t, f, state.region_in(v), from, to, fail, slot, |b: int| 0nat, reached);
}

/// The calls of a part whose blocks 5 and 8 get copies in the slots 0 and 1:
/// `reads` and `writes` say for each of the four how it went, or that it was
/// not made.
spec fn calls_of(read5: Option<bool>, write5: Option<bool>, read8: Option<bool>, write8: Option<bool>) -> Seq<Call> {
    let call = |write: bool, first: int, went: Option<bool>| match went {
        Some(ok) => seq![Call { write, first, count: 1, ok }],
        None => Seq::empty(),
    };
    call(false, 5, read5) + call(true, 0, write5) + call(false, 8, read8) + call(true, 1, write8)
}

spec fn five_and_eight() -> ISet<int> {
    ISet::new(|b: int| b == 5 || b == 8)
}

spec fn slot_of_five_and_eight() -> spec_fn(int) -> int {
    |b: int| if b == 5 { 0 } else { 1 }
}

/// **A part that left out a run did not do what is asked** (P38, P58), be it
/// that it says that it is done, or that a later copy could not be made; and
/// whatever the slot held before.
proof fn a_run_left_out_is_refused()
    ensures
        !copied_up_to(five_and_eight(), slot_of_five_and_eight(), calls_of(None, None, None, None), 9),
        !copied_up_to(five_and_eight(), slot_of_five_and_eight(), calls_of(None, None, Some(true), Some(true)), 9),
        !copied_up_to(five_and_eight(), slot_of_five_and_eight(), calls_of(Some(true), Some(true), None, None), 9),
        !stopped_at(five_and_eight(), slot_of_five_and_eight(), calls_of(None, None, Some(false), None), 8),
        !stopped_at(five_and_eight(), slot_of_five_and_eight(), calls_of(None, None, Some(true), Some(false)), 8),
{
    let (blocks, slot, yes) = (five_and_eight(), slot_of_five_and_eight(), Some(true));
    assert(blocks.contains(5) && blocks.contains(8));
    let nothing = calls_of(None, None, None, None);
    assert(nothing =~= Seq::empty());
    assert(!is_copied(nothing, 5));
    let later = calls_of(None, None, yes, yes);
    assert(later =~= seq![Call { write: false, first: 8, count: 1, ok: true }, Call { write: true, first: 1, count: 1, ok: true }]);
    assert(!is_copied(later, 5));
    let earlier = calls_of(yes, yes, None, None);
    assert(earlier =~= seq![Call { write: false, first: 5, count: 1, ok: true }, Call { write: true, first: 0, count: 1, ok: true }]);
    assert(!is_copied(earlier, 8));
    let no_read = calls_of(None, None, Some(false), None);
    assert(no_read =~= seq![Call { write: false, first: 8, count: 1, ok: false }]);
    assert(no_read.take(0) =~= nothing);
    let no_write = calls_of(None, None, yes, Some(false));
    assert(no_write =~= seq![Call { write: false, first: 8, count: 1, ok: true }, Call { write: true, first: 1, count: 1, ok: false }]);
    assert(no_write.take(0) =~= nothing);
}

/// **Nor did one that read a run and did not write it**, with nothing that
/// failed.
proof fn a_read_with_no_write_is_refused()
    ensures
        !copied_up_to(five_and_eight(), slot_of_five_and_eight(), calls_of(Some(true), Some(true), Some(true), None), 9),
        !stopped_at(five_and_eight(), slot_of_five_and_eight(), calls_of(Some(true), Some(true), Some(true), None), 8),
{
    let calls = calls_of(Some(true), Some(true), Some(true), None);
    assert(calls.len() == 3 && calls.last().ok);
}

/// All of it is, and so is all of it up to a write that failed.
proof fn every_run_copied_is_right()
    ensures
        copied_up_to(five_and_eight(), slot_of_five_and_eight(), calls_of(Some(true), Some(true), Some(true), Some(true)), 9),
        stopped_at(five_and_eight(), slot_of_five_and_eight(), calls_of(Some(true), Some(true), Some(true), Some(false)), 8),
{
    let (blocks, slot, yes) = (five_and_eight(), slot_of_five_and_eight(), Some(true));
    let (all, but_one, first) = (calls_of(yes, yes, yes, yes), calls_of(yes, yes, yes, Some(false)), calls_of(yes, yes, None, None));
    let read = |block: int| Call { write: false, first: block, count: 1, ok: true };
    let write = |slot: int, ok: bool| Call { write: true, first: slot, count: 1, ok };
    assert(first =~= seq![read(5), write(0, true)]);
    assert(all =~= seq![read(5), write(0, true), read(8), write(1, true)]);
    assert(but_one =~= seq![read(5), write(0, true), read(8), write(1, false)]);
    assert(but_one.take(2) =~= first);
    assert(is_in_copy(first, 0, 5) && is_in_copy(all, 0, 5) && is_in_copy(all, 1, 8));
}

/// The same of a pass that frees the records that no cut needs (P56).
proof fn a_pass_keeps_the_rule<R: Region>(state: &CutState<R>, v0: Seq<u64>, s: theorem::State, v: Seq<u64>, reached: spec_fn(int) -> nat)
    requires
        s.rule(), s.region == state.region_in(v0), s.cache == state.is_cache(), state.freeing(v0, v, reached),
    ensures (theorem::State { region: state.region_in(v), ..s }).rule(),
{
    free_steps_keep(s, state.seen(v0), reached);
}

// ---- the reads of a cut, for the theorem ----

/// **P30, P32, P64: what [`CutState::read`] answers for a held cut is right**
/// (the note, §2.1), between any two operations.
proof fn a_read_is_right<R: Region>(state: &CutState<R>, s: theorem::State, number: u64, e: int, b: int, read: Read)
    requires
        state.rests(s), is_numbered(state.region_in(state.words()), number, e),
        state.looks().answers(e, b, read.it()),
    ensures s.right(e, b, read.it()),
{
    crate::cuts::stores::rule_reads_right(s);
    assert(s.region.held(e) && s.answers(e, b, read.it()));
}

// ---- a discard, for the theorem ----

/// **P34: a discard is of the open map alone.** Each held cut has the discards
/// that it had, and the open map those of the range more. So the cut that the
/// next freeze makes is the first to have them.
proof fn a_discard_is_of_the_open_map<R: Region>(state: &CutState<R>, now: &CutState<R>, s: theorem::State, first: int, count: int, noted: int, e: int, b: int)
    requires state.rests(s), now.noted_more(state, first, count, noted), 0 <= first,
    ensures
        s.region.held(e) ==> now.looks().discarded_in(e, b) == state.looks().discarded_in(e, b),
        now.noted_open(b) == (state.noted_open(b) || (!state.is_cache() && first <= b < state.end_of(first, count))),
{
    assert(s.region.entry_right(e));
}

/// **P35, P36: what a held cut has as discarded was free at its instant**, also
/// where the cut took over the map of an older one: a discard from before a
/// write into the block is not among them. And a map that nothing names has
/// none, so none comes to the next cut with it.
proof fn what_is_noted_was_free<R: Region>(state: &CutState<R>, s: theorem::State, e: int, b: int, m: int)
    requires state.rests(s),
    ensures
        s.region.held(e) && state.looks().discarded_in(e, b) ==> s.instant(e).free.contains(b),
        state.noted_open(b) ==> s.past.free.contains(b),
        0 <= m < MAPS && !s.region.named(m) ==> state.noted_discards()[m] == ISet::<int>::empty(),
{
    let r = s.region;
    assert(s.free_in(r.open, r.also, s.past.free, b));
    if r.held(e) { assert(r.entry_right(e) && s.free_in(r.cuts[e].first, r.cuts[e].also, s.instant(e).free, b)); }
    if 0 <= m < MAPS && !r.named(m) { assert(s.clean(m)); }
}

// ---- a promotion, for the theorem ----

/// **P67: a death while the open map is being filled** finds the rule of the
/// theorem kept. So the region may be held to it (`may_fill`).
proof fn a_fill_keeps_the_rule<R: Region>(state: &CutState<R>, s: theorem::State, v: Seq<u64>, reached: spec_fn(int) -> nat)
    requires state.rests(s), state.is_to_fill(), state.filling(v, reached),
    ensures (theorem::State { region: state.region_in(v), ..s }).rule(),
{
    super::lemmas::fill_keeps(s, ISet::new(|b: int| 0 <= b < state.blocks), reached);
}

/// **P70: a fill changes the open map alone.** Whatever `filled` admits, every
/// word of the region that is not one of the open map's is as it was: those of
/// the other maps too, and their summaries, which the theorem does not see.
proof fn a_fill_changes_the_open_map_alone<R: Region>(state: &CutState<R>, now: &CutState<R>, k: int)
    requires now.filled(state), 0 <= k < state.words().len(),
        !maps_of(state.blocks as int).in_map(state.region_in(state.words()).open, k),
    ensures now.words()[k] == state.words()[k],
{
}

/// **P68: the policy may change here.** With every block present, no cut that
/// the promotion waits for, and the open map filled if it was to be, the state
/// keeps the rule as a `complete` volume's as well as a `cache` one's (`t` and
/// `c`), with nothing left to do. Each held cut gives the same answers either
/// way, and reads the same content, which is what decides whether it needs a
/// copy. And where the next cut counts the whole volume, it has every block of
/// it by its map. That this stays so is the theorem's part: it holds of a
/// `complete` volume from `c` on (`Op::Promoted` of the model).
proof fn the_kind_may_change<R: Region>(state: &CutState<R>, now: &CutState<R>, s: theorem::State, i: int, b: int, a: theorem::Answer)
    requires state.rests(s), s.files.present == ISet::<int>::full(), state.waits_for(None), now.filled(state),
    ensures ({
        let r = now.region_in(now.words());
        let (t, c) = (theorem::State { cache: true, region: r, ..s }, theorem::State { cache: false, region: r, ..s });
        &&& c.rule() && c.rest() && c.noted_right() && nothing_left(c)
        &&& r.held(i) ==> t.answers(i, b, a) == c.answers(i, b, a) && t.reads(i, b) == c.reads(i, b)
        &&& lo_after(r) < r.whole && 0 <= b < now.blocks ==> r.in_open(b)
    }),
{
    hide(theorem::State::rule);
    let r = now.region_in(now.words());
    let (u, c) = (theorem::State { region: r, ..s }, theorem::State { cache: false, region: r, ..s });
    assert(now.rests(u));
    assert forall|i: int| #[trigger] r.held(i) implies !r.is_whole(i) by { assert(s.region.held(i)); }
    crate::cuts::proof::rest_is_calm(u);
    crate::cuts::proof::told_complete(u);
    crate::cuts::proof::only_told(u, c);
    crate::cuts::proof::calm_rests(c);
    assert forall|k: int| 0 <= k < r.records.len() && r.records[k].block is Some implies #[trigger] c.needed(k, c.cache) by { assert(u.needed(k, u.cache)); }
}

/// **P31: a slice says of each of its blocks what [`CutState::read`]
/// answers**: `Image` or `Copy` of one to read, `Zero` of one in a run of
/// zeros or of discards, and `Unchanged` of one that it does not name.
proof fn a_slice_says_what_a_read_answers<R: Region>(state: &CutState<R>, e: int, from: int, limit: usize, slice: Slice, b: int, read: Read)
    requires
        state.is_slice(e, from, limit, slice), 0 <= from <= b < (match slice.next { Some(next) => next as int, None => state.volume() }),
        state.looks().answers(e, b, read.it()),
    ensures
        slice.blocks@.contains(b as u64) <==> read is Image || read is Copy,
        in_runs(slice.zeroes@, b) || in_runs(slice.discards@, b) <==> read is Zero,
{
    let s = state.looks();
    assert(to_read(s, e).contains(b) <==> read is Image || read is Copy);
    if slice.blocks@.contains(b as u64) {
        assert(slice.blocks@[slice.blocks@.index_of(b as u64)] == b);
    }
}

/// **P43, in part: whether zeros, or "as before", is right for a block does
/// not depend on when it is asked**, while the cut's entry, its instant, the
/// base and whether it is whole are as they were (`s` at one turn, `t` at a
/// later one). That they are so from one slice to the next, whatever is done
/// in between, is assumed here and not proved: so this alone does not say that
/// slices of different turns add up to the cut.
proof fn slices_of_two_turns_are_of_one_cut(s: theorem::State, t: theorem::State, e: int, b: int)
    requires
        s.region.cuts[e] == t.region.cuts[e], s.past.at == t.past.at, s.files.base == t.files.base,
        s.region.is_whole(e) == t.region.is_whole(e),
    ensures
        s.right(e, b, theorem::Answer::Zero) == t.right(e, b, theorem::Answer::Zero),
        s.right(e, b, theorem::Answer::Unchanged) == t.right(e, b, theorem::Answer::Unchanged),
{
}

/// **P33, P62: a block in no word that [`CutState::changed_after`] names
/// holds what it held at the cut's instant**, for each held cut, so also for
/// the one that was just uploaded, which the store asks of.
proof fn a_word_not_named_did_not_change<R: Region>(state: &CutState<R>, s: theorem::State, number: u64, e: int, words: Seq<usize>, b: int)
    requires
        state.rests(s), is_numbered(state.region_in(state.words()), number, e), 0 <= b < state.volume(),
        lists_words(changed_since(state.region_in(state.words()), number), words), !words.contains((b / 64) as usize),
    ensures s.files.now(b) == Some((s.instant(e).content)(b)),
{
    let r = s.region;
    assert(!changed_since(r, number).contains(b));
    crate::cuts::stores::rule_reads_right(s);
    lists::same_now(s, e, b);
}

// ---- the steps of the functions ----

/// A word of a region that holds no state, other than the magic's, can be
/// stored.
pub(super) proof fn no_state_updated(len: nat)
    ensures forall|v: Seq<u64>, k: int, x: u64| #![trigger no_state(len, v), v.update(k, x)]
        no_state(len, v) && k != at::MAGIC ==> no_state(len, v.update(k, x)),
{
}

/// The maps from the header on are those that the layout names.
pub(super) proof fn is_maps_of(maps: crate::maps::Maps, blocks: int)
    requires usize::BITS == 64, maps.wf(), maps.made(at::HEADER as int, blocks), 0 <= blocks < MOST,
    ensures maps == maps_of(blocks), maps_of(blocks).wf(), maps_of(blocks).at(MAPS as int, 0) == record_at(blocks, 0),
{
}

/// Where every word of map 0 is zero, it has no block.
pub(super) proof fn nothing_open(v: Seq<u64>, blocks: int)
    requires usize::BITS == 64, 0 <= blocks < MOST, record_at(blocks, 0) <= v.len(), forall|k: int| at::HEADER <= k < record_at(blocks, 0) ==> #[trigger] v[k] == 0,
    ensures opens_with(v, blocks, Seq::empty()),
{
    no_bits();
    parts_lie_apart(2, blocks, 0);
}

/// Range `j` was put in map 0, after those before it.
pub(super) proof fn range_opened(v: Seq<u64>, n: Seq<u64>, blocks: int, ranges: Seq<(u64, u64)>, j: int)
    requires
        usize::BITS == 64, 0 <= blocks < MOST, 0 <= j < ranges.len(), maps_of(blocks).wf(), opens_with(v, blocks, ranges.take(j)),
        maps_of(blocks).inserted_range(v, n, 0, ranges[j].0 as int, maps_of(blocks).up_to(ranges[j].0 + ranges[j].1)),
    ensures opens_with(n, blocks, ranges.take(j + 1)),
{
    let (m, first, end) = (maps_of(blocks), ranges[j].0 as int, maps_of(blocks).up_to(ranges[j].0 + ranges[j].1));
    assert forall|b: int| 0 <= b < 64 * m.bits implies #[trigger] m.has(n, 0, b) == in_ranges(blocks, ranges.take(j + 1), b) by {
        assert(m.has(n, 0, b) == (m.has(v, 0, b) || first <= b < end));
        assert(m.has(v, 0, b) == in_ranges(blocks, ranges.take(j), b));
        if in_ranges(blocks, ranges.take(j), b) {
            let k = choose|k: int| 0 <= k < j && (#[trigger] ranges.take(j)[k]).0 <= b < ranges.take(j)[k].0 + ranges.take(j)[k].1;
            assert(ranges.take(j + 1)[k] == ranges.take(j)[k]);
        }
        if in_ranges(blocks, ranges.take(j + 1), b) && !(first <= b < end) {
            let k = choose|k: int| 0 <= k < j + 1 && (#[trigger] ranges.take(j + 1)[k]).0 <= b < ranges.take(j + 1)[k].0 + ranges.take(j + 1)[k].1;
            assert(ranges.take(j + 1)[k] == ranges.take(j)[k]);
        }
        if first <= b < end { assert(ranges.take(j + 1)[j] == ranges[j]); }
    }
    assert(forall|x: u64, y: u64| #[trigger] (x | y) != 0 <==> x != 0 || y != 0) by (bit_vector);
    assert forall|i: int| 0 <= i < 64 * m.summary implies
        #[trigger] m.names(n, 0, i) == (i < m.bits && m.word_of(n, 0, i) != 0) by {
        assert(m.names(v, 0, i) == (i < m.bits && m.word_of(v, 0, i) != 0));
        assert(m.names(n, 0, i) == (m.names(v, 0, i) || range_mask(i, first, end) != 0));
        if i < m.bits { assert(m.word_of(n, 0, i) == m.word_of(v, 0, i) | range_mask(i, first, end)); }
    }
}

/// Map 0 is as it was where no word of it changed.
pub(super) proof fn open_kept(v: Seq<u64>, n: Seq<u64>, blocks: int, ranges: Seq<(u64, u64)>)
    requires
        usize::BITS == 64, 0 <= blocks < MOST, opens_with(v, blocks, ranges),
        forall|k: int| at::HEADER <= k < at::HEADER + maps_of(blocks).stride() ==> #[trigger] n[k] == v[k],
    ensures opens_with(n, blocks, ranges),
{
    let m = maps_of(blocks);
    parts_lie_apart(2, blocks, 0);
    assert forall|b: int| 0 <= b < 64 * m.bits implies #[trigger] m.has(n, 0, b) == in_ranges(blocks, ranges, b) by {
        assert(m.has(v, 0, b) == in_ranges(blocks, ranges, b));
    }
    assert forall|i: int| 0 <= i < 64 * m.summary implies
        #[trigger] m.names(n, 0, i) == (i < m.bits && m.word_of(n, 0, i) != 0) by {
        assert(m.names(v, 0, i) == (i < m.bits && m.word_of(v, 0, i) != 0));
    }
}

/// Bit `c` is set, and no other changes.
pub(super) proof fn set_bit(bits: Seq<u64>, c: int)
    requires 0 <= c < 64 * bits.len(),
    ensures forall|d: int| 0 <= d < 64 * bits.len() ==>
        #[trigger] has_bit(bits.update(c / 64, bits[c / 64] | (1u64 << ((c % 64) as u64))), d) == (has_bit(bits, d) || d == c),
{
    let (w, r) = (bits[c / 64], (c % 64) as u64);
    assert forall|d: int| 0 <= d < 64 * bits.len() implies
        #[trigger] has_bit(bits.update(c / 64, w | (1u64 << r)), d) == (has_bit(bits, d) || d == c) by {
        let k = (d % 64) as u64;
        assert((w | (1u64 << r)) & (1u64 << k) != 0 <==> w & (1u64 << k) != 0 || k == r) by (bit_vector) requires k < 64, r < 64;
    }
}

/// The chunks `from..to` are those that range `j` holds, all of them.
pub(super) proof fn hole_added(before: Seq<u64>, bits: Seq<u64>, blocks: int, holes: Seq<(u64, u64)>, j: int, from: int, to: int)
    requires
        0 <= blocks <= MOST, 0 <= j < holes.len(), names_holes(before, blocks, holes.take(j)), bits.len() == before.len(),
        from == (holes[j].0 + 15) / 16, from <= to,
        forall|c: int| from <= c < to ==> #[trigger] hole_chunk(blocks, holes[j], c),
        !hole_chunk(blocks, holes[j], to),
        forall|c: int| 0 <= c < 64 * bits.len() ==> #[trigger] has_bit(bits, c) == (has_bit(before, c) || from <= c < to),
    ensures names_holes(bits, blocks, holes.take(j + 1)),
{
    assert forall|c: int| 0 <= c < 64 * bits.len() implies #[trigger] has_bit(bits, c) == is_hole(blocks, holes.take(j + 1), c) by {
        assert(has_bit(before, c) == is_hole(blocks, holes.take(j), c));
        assert(hole_chunk(blocks, holes[j], c) == (from <= c < to));
        if is_hole(blocks, holes.take(j), c) {
            let k = choose|k: int| 0 <= k < j && hole_chunk(blocks, #[trigger] holes.take(j)[k], c);
            assert(holes.take(j + 1)[k] == holes.take(j)[k]);
        }
        if from <= c < to { assert(holes.take(j + 1)[j] == holes[j]); }
        if is_hole(blocks, holes.take(j + 1), c) && !(from <= c < to) {
            let k = choose|k: int| 0 <= k < j + 1 && hole_chunk(blocks, #[trigger] holes.take(j + 1)[k], c);
            assert(holes.take(j + 1)[k] == holes.take(j)[k]);
        }
    }
}

/// The chunks that word `i` names are as many as its set bits.
pub(super) proof fn count_word(bits: Seq<u64>, blocks: int, holes: Seq<(u64, u64)>, i: int)
    requires 0 <= i < bits.len(), names_holes(bits, blocks, holes),
    ensures ({
        let named = ISet::new(|c: int| is_hole(blocks, holes, c));
        &&& tally(named, 0, 64 * (i + 1)) == tally(named, 0, 64 * i) + bits[i].count_ones()
        &&& bits[i].count_ones() <= 64
    }),
{
    let (named, w) = (ISet::new(|c: int| is_hole(blocks, holes, c)), bits[i]);
    assert forall|k: int| 0 <= k < 64 implies #[trigger] named.contains(64 * i + k) == bit(w, k) by {
        assert(has_bit(bits, 64 * i + k) == is_hole(blocks, holes, 64 * i + k));
    }
    ones_from(w, named, 64 * i, 0);
    assert(w >> 0u64 == w) by (bit_vector);
    tally_join(named, 0, 64 * i, 64 * i + 64);
    tally_most(named, 64 * i, 64 * i + 64);
}

// ---- packed words ----

pub(super) proof fn pack_parts(first: u64, also: u64, lo: u64)
    requires first <= 0xff, also <= 0xff, lo < 0x1_0000_0000_0000,
    ensures ({
        let word = first | (also << 8);
        let whole = word | (lo << 16);
        &&& word < 0x1_0000 && word & 0xff == first && (word >> 8) & 0xff == also
        &&& whole & 0xff == first && (whole >> 8) & 0xff == also && whole >> 16 == lo && whole & 0xffff == word
    }),
{
    assert(({
        let word = first | (also << 8);
        let whole = word | (lo << 16);
        &&& word < 0x1_0000 && word & 0xff == first && (word >> 8) & 0xff == also
        &&& whole & 0xff == first && (whole >> 8) & 0xff == also && whole >> 16 == lo && whole & 0xffff == word
    })) by (bit_vector) requires first <= 0xff, also <= 0xff, lo < 0x1_0000_0000_0000;
}

pub(super) proof fn count_fits(word: u64)
    ensures count_of(word) <= 0xff_ffff_ffff_ffff,
{
    assert(word & 0xff_ffff_ffff_ffff <= 0xff_ffff_ffff_ffff) by (bit_vector);
}

/// Byte `k` of a word, the lowest first.
pub(super) open spec fn byte_of(word: u64, k: int) -> u8 {
    (word >> ((8 * k) as u64)) as u8
}

/// The eight bytes of a word make it up again.
pub(super) proof fn bytes_joined(word: u64, id: Seq<u8>, at: int)
    requires 0 <= at, at + 8 <= id.len(), forall|k: int| at <= k < at + 8 ==> #[trigger] id[k] == byte_of(word, k - at),
    ensures le_word(id, at) == word,
{
    assert(id[at] == byte_of(word, 0) && id[at + 1] == byte_of(word, 1) && id[at + 2] == byte_of(word, 2)
        && id[at + 3] == byte_of(word, 3) && id[at + 4] == byte_of(word, 4) && id[at + 5] == byte_of(word, 5)
        && id[at + 6] == byte_of(word, 6) && id[at + 7] == byte_of(word, 7));
    assert((word >> 0) as u8 as u64 | ((word >> 8) as u8 as u64) << 8 | ((word >> 16) as u8 as u64) << 16
        | ((word >> 24) as u8 as u64) << 24 | ((word >> 32) as u8 as u64) << 32 | ((word >> 40) as u8 as u64) << 40
        | ((word >> 48) as u8 as u64) << 48 | ((word >> 56) as u8 as u64) << 56 == word) by (bit_vector);
}

/// Words that are the same come from the same bytes.
proof fn same_bytes(a: Seq<u8>, b: Seq<u8>, at: int)
    requires 0 <= at, at + 8 <= a.len(), at + 8 <= b.len(), le_word(a, at) == le_word(b, at),
    ensures forall|k: int| at <= k < at + 8 ==> a[k] == b[k],
{
    let (a0, a1, a2, a3, a4, a5, a6, a7) = (a[at], a[at + 1], a[at + 2], a[at + 3], a[at + 4], a[at + 5], a[at + 6], a[at + 7]);
    let (b0, b1, b2, b3, b4, b5, b6, b7) = (b[at], b[at + 1], b[at + 2], b[at + 3], b[at + 4], b[at + 5], b[at + 6], b[at + 7]);
    assert(a0 == b0 && a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4 && a5 == b5 && a6 == b6 && a7 == b7) by (bit_vector)
        requires
            a0 as u64 | (a1 as u64) << 8 | (a2 as u64) << 16 | (a3 as u64) << 24
                | (a4 as u64) << 32 | (a5 as u64) << 40 | (a6 as u64) << 48 | (a7 as u64) << 56
            == b0 as u64 | (b1 as u64) << 8 | (b2 as u64) << 16 | (b3 as u64) << 24
                | (b4 as u64) << 32 | (b5 as u64) << 40 | (b6 as u64) << 48 | (b7 as u64) << 56;
}

proof fn same_id(a: Seq<u8>, b: Seq<u8>)
    requires a.len() == 16, b.len() == 16, id_word(a, 0) == id_word(b, 0), id_word(a, 1) == id_word(b, 1),
    ensures a =~= b,
{
    same_bytes(a, b, 0);
    same_bytes(a, b, 8);
}

} // verus!
