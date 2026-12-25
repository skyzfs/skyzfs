//! The model does something: a cut is frozen, the block that it needs is
//! overwritten, and the process dies. The cut is held then and reads the
//! copy. A model in which every cut goes, or nothing happens, keeps the
//! theorem too, and would fail here.

#[cfg(verus_keep_ghost)]
use super::{model::*, spec::*};
use vstd::prelude::*;

verus! {

/// A `complete` volume with room for one copy, begun with block 0 in the
/// open map.
spec fn first_state() -> State {
    let none = ISet::<int>::empty();
    let cut = Cut { number: 0, lo: 0, first: 0, also: None, phase: Phase::Flushing };
    State {
        cache: false,
        region: Region {
            count: 0,
            open: 0,
            also: None,
            open_lo: 0,
            whole: 0,
            cuts: seq![cut, cut, cut],
            maps: seq![ISet::new(|b: int| b == 0), none, none, none],
            records: seq![Record { block: None, lo: 0, hi: 0 }],
            holes: Holes::None,
        },
        files: Files { image: IMap::total(|b: int| 7), copies: |r: int| 0, present: ISet::full(),
            base: |b: int| 0 },
        discards: seq![none, none, none, none],
        past: Past { at: IMap::new(|m: nat| m == 0, |m: nat| Instant { content: |b: int| 7, free: none }),
            free: none, released: 0 },
    }
}

/// Nothing fails, and the process makes this many steps.
spec fn all_well(steps: nat) -> Fate {
    Fate {
        steps,
        first_is_larger: |n: nat| false,
        reached: |x: int| 0,
        torn: |r: int| 0,
        written: |b: int| 0,
        bound_takes: |n: nat, from: int| 0,
        copy_fails: |n: nat, from: int| None,
        slot: |n: nat, from: int, b: int| 0,
        planned_lo: |n: nat, from: int, b: int| 0,
    }
}

spec fn frozen_region() -> Region {
    let r = first_state().region;
    Region {
        count: 1,
        open: 1,
        cuts: r.cuts.update(0, Cut { number: 1, lo: 0, first: 0, also: None, phase: Phase::Flushing }),
        ..r
    }
}

proof fn frozen(w: World)
    requires w.state == first_state(), !w.dead, w.steps == 10,
    ensures
        !w.freeze().dead, w.freeze().steps == 6, w.freeze().fate == w.fate,
        w.freeze().region() == frozen_region(),
        w.freeze().state == (State { region: frozen_region(), past: w.freeze().state.past, ..first_state() }),
{
    let r = first_state().region;
    assert(forall|i: int| !#[trigger] r.held(i));
    let w0 = w.settled();
    assert(w0.state.files.image =~= first_state().files.image);
    assert(r.named(0) && !r.named(1));
    let w2 = w.freeze();
    assert(w2.region().cuts =~= frozen_region().cuts);
}

/// The first cut and its block 0, once the block is overwritten.
spec fn reads_the_copy(s: State) -> bool {
    &&& s.region.held(0) && s.region.cuts[0].number == 1
    &&& s.region.in_open(0) && s.region.records_for(0, 0, 1) && 0 <= s.region.cuts[0].first < map_count()
        && s.region.cuts[0].also is None
    &&& s.answers(0, 0, Answer::Copy(0))
    &&& (s.files.copies)(0) == 7
}

/// Block 0 is the one that needs a copy, and slot 0 is free for it.
proof fn one_is_planned(s: State, slot: spec_fn(int) -> int)
    requires s.region == frozen_region(), !s.cache, slot(0) == 0,
    ensures
        s.planned(0, 1, 0), forall|b: int| #[trigger] s.planned(0, 1, b) ==> b == 0,
        s.slots_free(0, 1, slot), s.copied_to(0, 1, slot, 0) == Some(0int), s.wanted(0, 0) == Some(1nat),
        !s.region.in_open(0),
{
    let r = frozen_region();
    assert(r.has(0, 0) && !r.has(1, 0));
    assert(r.is_newest(|i: int| r.in_cut(i, 0), 0));
    assert(s.planned(0, 1, 0));
}

/// The one part of the change, up to its bits: the copy and its record are
/// made.
proof fn copied_and_recorded(w: World, slot: spec_fn(int) -> int, lo: spec_fn(int) -> nat)
    requires
        w.region() == frozen_region(), !w.state.cache, !w.dead, w.steps == 10, w.state.files.image[0] == 7,
        slot(0) == 0, lo(0) == 0,
    ensures ({
        let w1 = w.write_copies(0, 1, 1, slot);
        let s1 = w1.state;
        let w2 = w1.pass(s1.recording(0, 1, 1, slot, lo, done()),
            s1.recording(0, 1, 1, slot, lo, w1.fate.reached));
        &&& !w2.dead && w2.steps == 8 && w2.fate == w.fate && (w2.state.files.copies)(0) == 7
        &&& w2.region() == (Region { records: w2.region().records, ..frozen_region() })
        &&& w2.region().records_for(0, 0, 1)
        &&& w2.state == (State {
            region: w2.region(),
            files: Files { copies: w2.state.files.copies, ..w.state.files },
            ..w.state
        })
    }),
{
    hide(State::planned);
    hide(State::slots_free);
    hide(State::copied_to);
    hide(State::wanted);
    let w1 = w.write_copies(0, 1, 1, slot);
    one_is_planned(w.state, slot);
    one_is_planned(w1.state, slot);
}

/// The change's one part, and what is in the region and the copies then.
proof fn one_part(w: World)
    requires
        !w.dead, w.steps == 10, w.fate == all_well(10), w.region() == frozen_region(), !w.state.cache,
        w.state.files.image[0] == 7, w.state.files.present == ISet::<int>::full(),
    ensures ({
        let (w2, next) = w.part(0, 1);
        &&& next == 1 && !w2.dead && w2.steps == 7
        &&& w2.region().records_for(0, 0, 1) && (w2.state.files.copies)(0) == 7
        &&& w2.region() == (Region { records: w2.region().records, maps: w2.region().maps,
            ..frozen_region() })
        &&& w2.region().maps.len() == map_count() && w2.region().has(0, 0) && w2.region().has(1, 0)
        &&& w2.state.cache == w.state.cache
        &&& w2.state.discards == w.clear_written(0, 1).state.discards
    }),
{
    hide(State::planned);
    hide(State::slots_free);
    hide(State::recording);
    hide(World::write_copies);
    reveal(World::part);
    let slot = |b: int| (w.fate.slot)(w.steps, 0, b);
    let lo = |b: int| (w.fate.planned_lo)(w.steps, 0, b);
    one_is_planned(w.state, slot);
    copied_and_recorded(w, slot, lo);
    let slots = w.state.slots_free(0, 1, slot);
    let fails = |b: int| w.state.planned(0, 1, b)
        && (!slots || !w.state.files.present.contains(b) || (w.fate.copy_fails)(w.steps, 0) == Some(b));
    assert(first_with(fails, 0, 1) == 1) by {
        assert(!fails(0));
        reveal_with_fuel(first_with, 2);
    }
    let w1 = w.write_copies(0, 1, 1, slot);
    let s1 = w1.state;
    let w2 = w1.pass(s1.recording(0, 1, 1, slot, lo, done()),
        s1.recording(0, 1, 1, slot, lo, w1.fate.reached));
    assert(w.abandon_oldest(0) == w);
    assert(w.part(0, 1) == w2.part_end(0, 1, 1));
    assert(!w2.region().in_open(0));
}

proof fn overwritten(w: World)
    requires
        !w.dead, w.steps == 10, w.fate == all_well(10), w.region() == frozen_region(),
        w.state == (State { region: frozen_region(), past: w.state.past, ..first_state() }),
    ensures !w.change(0, 1).dead, w.change(0, 1).steps == 7, reads_the_copy(w.change(0, 1).state),
{
    let w0 = w.clear_written(0, 1);
    one_part(w0);
    let (w1, next) = w0.part(0, 1);
    assert(w0.parts(0, 1) == w1) by { reveal_with_fuel(World::parts, 2); }
    let s = w.change(0, 1).state;
    assert(s.region == w1.region());
    assert(s.region.cuts[0].number == 1);
    assert(s.region.records_for(0, 0, 1));
    assert(s.region.covered(0, 0));
}

proof fn first_is_begun()
    ensures begun(first_state()),
{
    let s = first_state();
    let r = s.region;
    assert(s.files.image.dom() =~= ISet::<int>::full());
    assert(s.past.at.dom() =~= ISet::new(|m: nat| m == 0));
    assert forall|m: int, b: int| 0 < m < map_count() implies !#[trigger] r.has(m, b) by {
        assert(m == 1 || m == 2 || m == 3);
    }
    assert forall|m: int| 0 <= m < map_count() implies #[trigger] s.discards[m] == ISet::<int>::empty() by {
        assert(m == 0 || m == 1 || m == 2 || m == 3);
    }
    assert forall|i: int| 0 <= i < most_held() implies (#[trigger] r.cuts[i]).number == 0 by {
        assert(i == 0 || i == 1 || i == 2);
    }
}

/// The same volume after a reboot, where block 1 had been discarded: the
/// newest committed cut has it as free, and so it is still, and the image
/// has its old bytes.
spec fn first_state_with_a_discard() -> State {
    let s = first_state();
    let free = ISet::new(|b: int| b == 1);
    State {
        past: Past { at: IMap::new(|m: nat| m == 0, |m: nat| Instant { content: |b: int| 7, free }), free,
            ..s.past },
        ..s
    }
}

proof fn a_discard_before_a_reboot_is_begun_with()
    ensures ({
        let s = first_state_with_a_discard();
        begun(s) && !s.region.in_open(1) && s.past.at[0].free.contains(1) && s.files.now(1) == Some(7int)
    }),
{
    first_is_begun();
    let s = first_state_with_a_discard();
    assert(s.past.at.dom() =~= ISet::new(|m: nat| m == 0));
    assert forall|b: int| !#[trigger] s.region.in_open(b) implies
        s.files.now(b) == Some((s.past.at[0].content)(b)) by {
        assert(!first_state().region.in_open(b));
    }
}

/// The process dies between two operations.
proof fn dead_then(m: Moment)
    requires m.alive, reads_the_copy(m.state),
    ensures ({
        let end = next(m, Event { op: Op::Idle, fate: all_well(0) });
        !end.alive && reads_the_copy(end.state)
    }),
{
    let end = next(m, Event { op: Op::Idle, fate: all_well(0) });
    assert(end.state.region == m.state.region);
    assert(end.state.reads(0, 0) == m.state.reads(0, 0));
}

spec fn freezes() -> Event {
    Event { op: Op::Freeze, fate: all_well(10) }
}

spec fn overwrites() -> Event {
    Event { op: Op::Change { from: 0, end: 1 }, fate: all_well(10) }
}

spec fn dies() -> Event {
    Event { op: Op::Idle, fate: all_well(0) }
}

proof fn two_operations()
    ensures ({
        let m = next(next(Moment { state: first_state(), alive: true }, freezes()), overwrites());
        m.alive && reads_the_copy(m.state)
    }),
{
    hide(World::freeze);
    hide(World::change);
    hide(reads_the_copy);
    let s = first_state();
    let w = World { state: s, dead: false, steps: 10, fate: all_well(10) };
    frozen(w);
    let m = next(Moment { state: s, alive: true }, freezes());
    assert(m == Moment { state: w.freeze().state, alive: true });
    let w2 = World { state: m.state, dead: false, steps: 10, fate: all_well(10) };
    overwritten(w2);
    assert(next(m, overwrites()) == Moment { state: w2.change(0, 1).state, alive: true });
}

/// Freeze, overwrite, die.
proof fn a_cut_is_held_and_reads_the_copy()
    ensures
        begun(first_state()),
        !after(first_state(), seq![freezes(), overwrites(), dies()]).alive,
        reads_the_copy(after(first_state(), seq![freezes(), overwrites(), dies()]).state),
{
    hide(begun);
    hide(next);
    hide(reads_the_copy);
    hide(first_state);
    first_is_begun();
    two_operations();
    let s = first_state();
    let events = seq![freezes(), overwrites(), dies()];
    assert(events.drop_last() =~= seq![freezes(), overwrites()]);
    assert(seq![freezes(), overwrites()].drop_last() =~= seq![freezes()]);
    assert(seq![freezes()].drop_last() =~= Seq::<Event>::empty());
    reveal_with_fuel(after, 4);
    dead_then(after(s, seq![freezes(), overwrites()]));
}

}
