//! Each function of the model keeps the rule, whenever the process dies,
//! and leaves it at rest if it lives. And so, by induction, the theorem.

use super::spec::Region;
#[cfg(verus_keep_ghost)]
use super::{model::*, rule::*, spec::*, stores::*, takings::*};
use vstd::prelude::*;

verus! {

// ---- what holds while the process lives ----

/// Nothing is half done, but for maps that a start has yet to clear
/// (`tidy`).
pub open(crate) spec fn calm(s: State) -> bool {
    no_taking(s.region) && counted(s.region) && s.noted_right()
}

pub open(crate) spec fn good(w: World) -> bool {
    w.state.rule() && (!w.dead ==> calm(w.state))
}

pub(crate) proof fn calm_rests(s: State)
    requires calm(s), tidy(s),
    ensures s.rest() && s.noted_right(),
{
}

pub(crate) proof fn rest_is_calm(s: State)
    requires s.rest() && s.noted_right(),
    ensures calm(s), tidy(s),
{
}

/// `s2` is `s` with cuts gone, if with any change: the open map has what
/// it had, and a discard that is new in it is of a block that it had not.
pub open(crate) spec fn fewer(s: State, s2: State) -> bool {
    &&& kept(s, s2) && s2.region.holes == s.region.holes
    &&& forall|i: int| #[trigger] s2.region.held(i) ==> s.region.held(i)
        && s2.region.cuts[i].number == s.region.cuts[i].number
    &&& forall|b: int| s.region.in_open(b) ==> #[trigger] s2.region.in_open(b)
    &&& forall|b: int| #[trigger] s2.discards[s2.region.open].contains(b)
        ==> s.discards[s.region.open].contains(b) || !s.region.in_open(b)
    &&& tidy(s) ==> tidy(s2)
}

pub(crate) proof fn fewer_after(s: State, s2: State, s3: State)
    requires fewer(s, s2), fewer(s2, s3),
    ensures fewer(s, s3),
{
    assert forall|i: int| #[trigger] s3.region.held(i) implies s.region.held(i)
        && s3.region.cuts[i].number == s.region.cuts[i].number by {
        assert(s2.region.held(i));
    }
    assert forall|b: int| s.region.in_open(b) implies #[trigger] s3.region.in_open(b) by {
        assert(s2.region.in_open(b));
    }
    assert forall|b: int| #[trigger] s3.discards[s3.region.open].contains(b)
        implies s.discards[s.region.open].contains(b) || !s.region.in_open(b) by {
        if s.region.in_open(b) { assert(s2.region.in_open(b)); }
    }
}

pub(crate) proof fn phase_found(r: Region, phase: Phase)
    ensures match r.in_phase(phase) {
        Some(i) => r.held(i) && r.cuts[i].phase == phase,
        None => forall|i: int| #[trigger] r.held(i) ==> r.cuts[i].phase != phase,
    },
{
    lemma_newest(r, |i: int| r.cuts[i].phase == phase);
}

pub(crate) proof fn oldest_found(r: Region)
    ensures match r.oldest() { Some(i) => r.is_oldest(i), None => r.none_held() },
{
    if r.oldest() is None {
        assert forall|i: int| !#[trigger] r.held(i) by {
            if r.held(i) {
                assert(!r.is_oldest(0) && !r.is_oldest(1) && !r.is_oldest(2));
                assert(i == 0 || i == 1 || i == 2);
                assert(r.held(0) || r.held(1) || r.held(2));
            }
        }
    }
}

// ---- the steps ----

pub(crate) proof fn step_give(w: World, d: int, heir: Heir)
    requires good(w), !w.dead ==> may_give(w.region(), d, heir),
    ensures
        good(w.give(d, heir)),
        !w.give(d, heir).dead ==> !w.dead && given(w, w.give(d, heir), d, heir)
            && fewer(w.state, w.give(d, heir).state),
{
    give_keeps(w, d, heir);
    let w2 = w.give(d, heir);
    if !w2.dead {
        let r = w.region();
        assert(forall|b: int| r.in_open(b) == #[trigger] r.has(r.open, b));
        assert forall|i: int| #[trigger] w2.region().held(i) implies r.held(i)
            && w2.region().cuts[i].number == r.cuts[i].number by {
            assert(w2.region().cuts[i].number == (if i == d { 0 } else { r.cuts[i].number }));
        }
        assert(counted(w2.region())) by {
            assert forall|i: int| 0 <= i < most_held()
                implies (#[trigger] w2.region().cuts[i]).number <= w2.region().count by {
                assert(r.cuts[i].number <= r.count);
            }
        }
    }
}

pub(crate) proof fn step_free(w: World, told: bool)
    requires good(w), told ==> w.state.cache,
    ensures
        good(w.free_unneeded(told)),
        !w.free_unneeded(told).dead ==> !w.dead && fewer(w.state, w.free_unneeded(told).state)
            && w.free_unneeded(told).region() == (Region { records: w.free_unneeded(told).region().records,
                ..w.region() })
            && w.free_unneeded(told).state.discards == w.state.discards,
{
    let w2 = w.free_unneeded(told);
    free_keeps(w.state, told, done());
    free_keeps(w.state, told, w.fate.reached);
    if !w2.dead {
        plain(w.state, w2.state);
    }
}

/// Only records, the holes, or a phase changed.
pub(crate) proof fn plain(s: State, s2: State)
    requires
        calm(s), s2.cache == s.cache, s2.files == s.files, s2.past == s.past, s2.discards == s.discards,
        s2.region.count == s.region.count, s2.region.whole == s.region.whole, s2.region.maps == s.region.maps,
        s2.region.open == s.region.open, s2.region.also == s.region.also,
        forall|i: int| 0 <= i < most_held()
            ==> #[trigger] s2.region.cuts[i] == (Cut { phase: s2.region.cuts[i].phase, ..s.region.cuts[i] }),
    ensures calm(s2), s2.region.holes == s.region.holes ==> fewer(s, s2), tidy(s) ==> tidy(s2),
{
    let r = s.region;
    let r2 = s2.region;
    assert forall|i: int| #[trigger] r2.held(i) == r.held(i) by {
        if 0 <= i < most_held() { assert(r2.cuts[i].number == r.cuts[i].number); }
    }
    assert forall|i: int| #[trigger] r2.held(i) implies r2.cuts[i].also is None by {
        assert(r.held(i));
        assert(r2.cuts[i].also == r.cuts[i].also);
    }
    assert forall|i: int| 0 <= i < most_held() implies (#[trigger] r2.cuts[i]).number <= r2.count by {
        assert(r.cuts[i].number <= r.count);
    }
    assert forall|b: int| #[trigger] s2.free_in(r2.open, r2.also, s2.past.free, b) by {
        assert(s.free_in(r.open, r.also, s.past.free, b));
    }
    assert forall|i: int, b: int| r2.held(i)
        implies #[trigger] s2.free_in(r2.cuts[i].first, r2.cuts[i].also, s2.instant(i).free, b) by {
        assert(r.held(i));
        assert(r2.cuts[i] == Cut { phase: r2.cuts[i].phase, ..r.cuts[i] });
        assert(s.free_in(r.cuts[i].first, r.cuts[i].also, s.instant(i).free, b));
    }
    assert forall|b: int| #[trigger] r2.in_open(b) == r.in_open(b) by {}
    assert forall|i: int| #[trigger] r2.held(i) implies r2.cuts[i].number == r.cuts[i].number by {}
    if tidy(s) {
        assert forall|m: int| 0 <= m < map_count() && !#[trigger] r2.named(m) implies s2.clean(m) by {
            if r.named(m) && r.open != m && r.also != Some(m) {
                let i = choose|i: int| #[trigger] r.held(i)
                    && (r.cuts[i].first == m || r.cuts[i].also == Some(m));
                assert(r2.held(i));
                assert(r2.cuts[i] == Cut { phase: r2.cuts[i].phase, ..r.cuts[i] });
            }
            assert(s.clean(m));
        }
    }
}

/// The phase may be the new one: it is in the order.
pub open(crate) spec fn phase_fits(r: Region, i: int, phase: Phase) -> bool {
    &&& r.held(i)
    &&& forall|j: int| #[trigger] r.held(j)
        ==> (r.cuts[j].number < r.cuts[i].number ==> older(r.cuts[j].phase, phase))
        && (r.cuts[i].number < r.cuts[j].number ==> older(phase, r.cuts[j].phase))
}

pub(crate) proof fn step_phase(w: World, i: int, phase: Phase)
    requires good(w), !w.dead ==> phase_fits(w.region(), i, phase),
    ensures ({
        let w2 = w.store(w.region().with_phase(i, phase));
        &&& good(w2)
        &&& !w2.dead ==> !w.dead && w2.region() == w.region().with_phase(i, phase) && fewer(w.state, w2.state)
            && w2.state.discards == w.state.discards
    }),
{
    let w2 = w.store(w.region().with_phase(i, phase));
    if !w.dead {
        entry_keeps(w.state, i, Cut { phase, ..w.region().cuts[i] });
        if !w2.dead { plain(w.state, w2.state); }
    }
}

// ---- cuts go ----

/// How many cuts are held.
pub open(crate) spec fn how_many(r: Region) -> nat {
    ((if r.held(0) { 1int } else { 0 }) + (if r.held(1) { 1int } else { 0 }) + (if r.held(2) { 1int } else { 0 })) as nat
}

/// `d` alone went.
pub(crate) proof fn one_less(r: Region, r2: Region, d: int)
    requires r.held(d), forall|i: int| #[trigger] r2.held(i) == (r.held(i) && i != d),
    ensures how_many(r2) + 1 == how_many(r),
{
    assert(r2.held(0) == (r.held(0) && 0 != d));
    assert(r2.held(1) == (r.held(1) && 1 != d));
    assert(r2.held(2) == (r.held(2) && 2 != d));
}

pub(crate) proof fn given_less(w: World, w2: World, d: int, heir: Heir)
    requires given(w, w2, d, heir), w.region().held(d),
    ensures how_many(w2.region()) + 1 == how_many(w.region()),
        forall|i: int| #[trigger] w2.region().held(i) == (w.region().held(i) && i != d),
{
    let r = w.region();
    let r2 = w2.region();
    assert forall|i: int| #[trigger] r2.held(i) == (r.held(i) && i != d) by {
        if 0 <= i < most_held() { assert(r2.cuts[i].number == (if i == d { 0 } else { r.cuts[i].number })); }
    }
    one_less(r, r2, d);
}

/// The heir that `abandon` finds for the oldest cut may have its map.
pub(crate) proof fn abandon_heir(r: Region, i: int) -> (heir: Heir)
    requires r.shape(), no_taking(r), r.oldest() == Some(i),
    ensures
        r.held(i), may_give(r, i, heir),
        heir == if r.cuts[i].phase is Uploading {
            match (r.in_phase(Phase::Waiting), r.in_phase(Phase::Flushing)) {
                (Some(j), _) => Heir::Cut(j),
                (None, Some(j)) => Heir::Cut(j),
                (None, None) => Heir::Open,
            }
        } else {
            match r.without_cut(i).oldest() { Some(j) => Heir::Cut(j), None => Heir::Open }
        },
{
    oldest_found(r);
    phase_found(r, Phase::Waiting);
    phase_found(r, Phase::Flushing);
    let rest = r.without_cut(i);
    oldest_found(rest);
    assert forall|j: int| #[trigger] rest.held(j) == (r.held(j) && j != i) by {}
    assert(forall|a: int, b: int| #[trigger] r.entries_right(a, b));
    if r.cuts[i].phase is Uploading {
        match (r.in_phase(Phase::Waiting), r.in_phase(Phase::Flushing)) {
            (Some(j), _) => {
                assert(r.entries_right(i, j));
                assert(r.next_to(i, j)) by {
                    assert forall|k: int| #[trigger] r.held(k) implies r.cuts[k].number <= r.cuts[i].number
                        || r.cuts[j].number <= r.cuts[k].number by {
                        assert(r.entries_right(i, k) && r.entries_right(k, j));
                    }
                }
                Heir::Cut(j)
            },
            (None, Some(j)) => {
                assert(r.entries_right(i, j));
                assert(r.next_to(i, j)) by {
                    assert forall|k: int| #[trigger] r.held(k) implies r.cuts[k].number <= r.cuts[i].number
                        || r.cuts[j].number <= r.cuts[k].number by {
                        assert(r.entries_right(i, k) && r.entries_right(k, j));
                    }
                }
                Heir::Cut(j)
            },
            (None, None) => {
                assert(r.is_last(i)) by {
                    assert forall|k: int| #[trigger] r.held(k)
                        implies r.cuts[k].number <= r.cuts[i].number by {
                        assert(r.entries_right(i, k));
                    }
                }
                Heir::Open
            },
        }
    } else {
        match rest.oldest() {
            Some(j) => {
                assert(rest.held(j));
                assert(r.entries_right(i, j));
                assert(r.next_to(i, j)) by {
                    assert forall|k: int| #[trigger] r.held(k) implies r.cuts[k].number <= r.cuts[i].number
                        || r.cuts[j].number <= r.cuts[k].number by {
                        if k != i { assert(rest.held(k)); }
                    }
                }
                Heir::Cut(j)
            },
            None => {
                assert(r.is_last(i)) by {
                    assert forall|k: int| #[trigger] r.held(k)
                        implies r.cuts[k].number <= r.cuts[i].number by {
                        assert(!rest.held(k));
                    }
                }
                Heir::Open
            },
        }
    }
}

pub(crate) proof fn abandon_keeps(w: World)
    requires good(w),
    ensures
        good(w.abandon()),
        !w.abandon().dead ==> !w.dead && fewer(w.state, w.abandon().state)
            && (how_many(w.region()) == 0 || how_many(w.abandon().region()) + 1 == how_many(w.region())),
{
    let r = w.region();
    oldest_found(r);
    if w.dead {
        abandon_dead(w);
    } else if r.oldest() is Some {
        abandon_one(w, r.oldest()->0);
    } else {
        assert(how_many(r) == 0) by { assert(!r.held(0) && !r.held(1) && !r.held(2)); }
        fewer_same(w.state);
    }
}

pub(crate) proof fn abandon_one(w: World, i: int)
    requires good(w), !w.dead, w.region().oldest() == Some(i),
    ensures
        good(w.abandon()),
        !w.abandon().dead ==> fewer(w.state, w.abandon().state)
            && how_many(w.abandon().region()) + 1 == how_many(w.region()),
{
    hide(World::give);
    hide(State::rule);
    hide(fewer);
    hide(how_many);
    let r = w.region();
    shape_of(w.state);
    let heir = abandon_heir(r, i);
    let w1 = w.give(i, heir);
    step_give(w, i, heir);
    if !w1.dead { given_less(w, w1, i, heir); }
    let waiting = r.in_phase(Phase::Waiting);
    phase_found(r, Phase::Waiting);
    let next = r.cuts[i].phase is Uploading && waiting is Some;
    let w2 = if next { w1.store(w1.region().with_phase(waiting->0, Phase::Uploading)) } else { w1 };
    if !w1.dead { shape_of(w1.state); }
    if next {
        let j = waiting->0;
        if !w1.dead { next_uploads(w, w1, i, j, heir); }
        step_phase(w1, j, Phase::Uploading);
        if !w2.dead {
            fewer_after(w.state, w1.state, w2.state);
            same_many(w1.region(), w2.region());
        }
    }
    let w3 = w2.free_unneeded(w.state.cache);
    if !w2.dead { cache_kept(w.state, w2.state); }
    if w2.dead { assert(w3 == w2); } else { step_free(w2, w.state.cache); }
    if !w3.dead {
        fewer_after(w.state, w2.state, w3.state);
        same_many(w2.region(), w3.region());
    }
}

pub(crate) proof fn shape_of(s: State)
    requires s.rule(),
    ensures s.region.shape(),
{
}

pub(crate) proof fn cache_kept(s: State, s2: State)
    requires fewer(s, s2),
    ensures s2.cache == s.cache,
{
}

/// The cut that waits is the next to be uploaded.
pub(crate) proof fn next_uploads(w: World, w1: World, i: int, j: int, heir: Heir)
    requires
        w.region().shape(), w.region().held(i), w.region().held(j), w.region().cuts[i].phase is Uploading,
        w.region().cuts[j].phase is Waiting,
        given(w, w1, i, heir),
        forall|k: int| #[trigger] w1.region().held(k) == (w.region().held(k) && k != i),
    ensures phase_fits(w1.region(), j, Phase::Uploading),
{
    let r = w.region();
    let r1 = w1.region();
    assert(j != i && r1.held(j));
    assert(r1.cuts[j].number == r.cuts[j].number && r1.cuts[j].phase == r.cuts[j].phase);
    assert forall|k: int| #[trigger] r1.held(k)
        implies (r1.cuts[k].number < r1.cuts[j].number ==> older(r1.cuts[k].phase, Phase::Uploading))
        && (r1.cuts[j].number < r1.cuts[k].number ==> older(Phase::Uploading, r1.cuts[k].phase)) by {
        assert(r.entries_right(k, j) && r.entries_right(i, k) && r.entries_right(k, i)
            && r.entries_right(j, k));
        assert(r1.cuts[k].number == r.cuts[k].number && k != i);
        assert(r1.cuts[k].phase == r.cuts[k].phase);
    }
}

pub(crate) proof fn same_many(r: Region, r2: Region)
    requires r2.count == r.count, forall|i: int| 0 <= i < most_held()
        ==> (#[trigger] r2.cuts[i]).number == r.cuts[i].number,
    ensures how_many(r2) == how_many(r), forall|i: int| #[trigger] r2.held(i) == r.held(i),
{
    assert forall|i: int| #[trigger] r2.held(i) == r.held(i) by {
        if 0 <= i < most_held() { assert(r2.cuts[i].number == r.cuts[i].number); }
    }
    assert(r2.held(0) == r.held(0) && r2.held(1) == r.held(1) && r2.held(2) == r.held(2));
}

/// A dead process does nothing.
pub(crate) proof fn abandon_dead(w: World)
    requires w.dead,
    ensures w.abandon() == w,
{
    hide(World::give);
    if w.region().oldest() is Some {
        let i = w.region().oldest()->0;
        give_dead(w, i, Heir::Open);
        assert forall|j: int| #[trigger] w.give(i, Heir::Cut(j)) == w by { give_dead(w, i, Heir::Cut(j)); }
    }
}

pub(crate) proof fn abandon_oldest_keeps(w: World, n: nat)
    requires good(w),
    ensures
        good(w.abandon_oldest(n)),
        !w.abandon_oldest(n).dead ==> !w.dead && fewer(w.state, w.abandon_oldest(n).state)
            && how_many(w.abandon_oldest(n).region()) <= (if how_many(w.region()) > n { how_many(w.region()) - n } else { 0 }),
    decreases n,
{
    if n > 0 {
        let w1 = w.abandon();
        abandon_keeps(w);
        abandon_oldest_keeps(w1, (n - 1) as nat);
        if !w.abandon_oldest(n).dead { fewer_after(w.state, w1.state, w.abandon_oldest(n).state); }
    }
}


// ---- the operations ----

/// `whole` and the bits before it, with no cut held.
pub(crate) proof fn abandon_all_keeps(w: World)
    requires good(w),
    ensures good(w.abandon_all()), !w.abandon_all().dead ==> !w.dead
        && (tidy(w.state) ==> tidy(w.abandon_all().state)),
{
    hide(World::abandon_oldest);
    hide(State::rule);
    hide(calm);
    hide(tidy);
    let w1 = w.abandon_oldest(most_held() as nat);
    abandon_oldest_keeps(w, most_held() as nat);
    if !w1.dead {
        none_left(w1.region());
        all_whole(w1);
    }
}

pub(crate) proof fn none_left(r: Region)
    requires how_many(r) == 0,
    ensures r.none_held(),
{
    assert(!r.held(0) && !r.held(1) && !r.held(2));
    assert forall|i: int| !#[trigger] r.held(i) by {
        if 0 <= i < most_held() { assert(i == 0 || i == 1 || i == 2); }
    }
}

pub(crate) proof fn all_whole(w1: World)
    requires good(w1), !w1.dead, w1.region().none_held(),
    ensures ({
        let w2 = w1.note(Seq::new(map_count() as nat, |m: int| ISet::empty()));
        let w3 = if w2.state.cache { w2.set_bits(w2.state.files.present) } else { w2 };
        let w4 = w3.store(Region { whole: w3.region().count + 1, ..w3.region() });
        good(w4) && (!w4.dead ==> (tidy(w1.state) ==> tidy(w4.state)))
    }),
{
    let none = Seq::new(map_count() as nat, |m: int| ISet::<int>::empty());
    let w2 = w1.note(none);
    discards_keep(w1.state, none);
    let w3 = if w2.state.cache { w2.set_bits(w2.state.files.present) } else { w2 };
    bits_keep(w2.state, w2.state.files.present, done());
    bits_keep(w2.state, w2.state.files.present, w2.fate.reached);
    if !w3.dead {
        let r3 = w3.region();
        assert forall|i: int| !#[trigger] r3.held(i) by { assert(!w1.region().held(i)); }
        whole_keeps(w3.state);
        let w4 = w3.store(Region { whole: r3.count + 1, ..r3 });
        assert forall|i: int| !#[trigger] w4.region().held(i) by { assert(!w1.region().held(i)); }
        if !w4.dead { emptied(w1.state, w4.state); }
    }
}

pub(crate) proof fn emptied(s: State, s2: State)
    requires
        calm(s), s.region.maps.len() == map_count(), s2.region.cuts == s.region.cuts,
        s2.region.count == s.region.count, s2.region.open == s.region.open,
        0 <= s.region.open < map_count(), s2.region.also is None, s2.region.none_held(), s.region.none_held(),
        s2.region.maps.len() == map_count(), forall|m: int| 0 <= m < map_count() && m != s.region.open
            ==> #[trigger] s2.region.maps[m] == s.region.maps[m],
        s2.discards == Seq::new(map_count() as nat, |m: int| ISet::<int>::empty()),
    ensures calm(s2), tidy(s) ==> tidy(s2),
{
    assert forall|i: int| 0 <= i < most_held()
        implies (#[trigger] s2.region.cuts[i]).number <= s2.region.count by {
        assert(s.region.cuts[i].number <= s.region.count);
    }
    if tidy(s) {
        assert forall|m: int| 0 <= m < map_count() && !#[trigger] s2.region.named(m) implies s2.clean(m) by {
            assert(!s.region.named(m));
            assert(s.clean(m));
        }
    }
}

// ---- no write is under way ----

pub(crate) proof fn settled_keeps(w: World)
    requires w.state.rule(),
    ensures w.settled().state.rule(), w.settled().state.files.image.dom() == ISet::<int>::full(), !w.dead
        && calm(w.state) ==> calm(w.settled().state),
        tidy(w.state) ==> tidy(w.settled().state), w.settled().region() == w.region(),
        w.settled().dead == w.dead,
{
    let files = w.settled().state.files;
    assert(files.image.dom() =~= ISet::<int>::full());
    assert forall|b: int| #[trigger] files.now(b) == w.state.files.now(b)
        || w.state.files.now(b) is None by {}
    files_keep(w.state, files);
    only_files(w.state, w.settled().state);
}

pub(crate) proof fn only_files(s: State, s2: State)
    requires s2 == (State { files: s2.files, ..s }),
    ensures calm(s) ==> calm(s2), tidy(s) ==> tidy(s2),
{
    if calm(s) {
        let r = s.region;
        assert forall|b: int| #[trigger] s2.free_in(r.open, r.also, s2.past.free, b) by {
            assert(s.free_in(r.open, r.also, s.past.free, b));
        }
        assert forall|i: int, b: int| r.held(i)
            implies #[trigger] s2.free_in(r.cuts[i].first, r.cuts[i].also, s2.instant(i).free, b) by {
            assert(s.free_in(r.cuts[i].first, r.cuts[i].also, s.instant(i).free, b));
        }
    }
    if tidy(s) {
        assert forall|m: int| 0 <= m < map_count() && !#[trigger] s2.region.named(m) implies s2.clean(m) by {
            assert(s.clean(m));
        }
    }
}

// ---- the flush ----

/// A cut in its flush is the newest, and its map can go to the open one.
pub(crate) proof fn flushing_is_last(r: Region, i: int)
    requires r.shape(), r.held(i), r.cuts[i].phase is Flushing,
    ensures r.is_last(i), forall|j: int| #[trigger] r.held(j) && j != i
        ==> r.cuts[j].number < r.cuts[i].number && !(r.cuts[j].phase is Flushing),
{
    assert forall|j: int| #[trigger] r.held(j) && j != i implies r.cuts[j].number < r.cuts[i].number
        && !(r.cuts[j].phase is Flushing) by {
        assert(r.entries_right(i, j) && r.entries_right(j, i));
    }
}

/// `flush_failed`, and the first part of `freeze`.
pub(crate) proof fn give_way(w: World, i: int)
    requires good(w), !w.dead ==> w.region().held(i) && w.region().cuts[i].phase is Flushing,
    ensures ({
        let w2 = w.give(i, Heir::Open).free_unneeded(w.state.cache);
        &&& good(w2)
        &&& !w2.dead ==> !w.dead && fewer(w.state, w2.state)
            && forall|j: int| #[trigger] w2.region().held(j) ==> !(w2.region().cuts[j].phase is Flushing)
    }),
{
    let r = w.region();
    if !w.dead { flushing_is_last(r, i); }
    let w1 = w.give(i, Heir::Open);
    step_give(w, i, Heir::Open);
    let w2 = w1.free_unneeded(w.state.cache);
    if w1.dead { assert(w2 == w1); } else {
        step_free(w1, w.state.cache);
        if !w2.dead {
            fewer_after(w.state, w1.state, w2.state);
            given_less(w, w1, i, Heir::Open);
            assert forall|j: int| #[trigger] w2.region().held(j)
                implies !(w2.region().cuts[j].phase is Flushing) by {
                assert(w1.region().held(j));
                assert(r.held(j) && w1.region().cuts[j].phase == r.cuts[j].phase);
            }
        }
    }
}

pub(crate) proof fn flush_failed_keeps(w: World, i: int)
    requires good(w),
    ensures good(w.flush_failed(i)), !w.flush_failed(i).dead ==> !w.dead
        && fewer(w.state, w.flush_failed(i).state),
{
    if w.region().held(i) && w.region().cuts[i].phase is Flushing { give_way(w, i); }
}

pub(crate) proof fn flushed_keeps(w: World, i: int, told: bool)
    requires good(w), told ==> w.state.cache,
    ensures good(w.flushed(i, told)), !w.flushed(i, told).dead ==> !w.dead
        && fewer(w.state, w.flushed(i, told).state),
{
    hide(World::give);
    hide(State::rule);
    hide(fewer);
    let r = w.region();
    if r.held(i) && r.cuts[i].phase is Flushing {
        shape_of(w.state);
        flushing_is_last(r, i);
        phase_found(r, Phase::Waiting);
        phase_found(r, Phase::Uploading);
        match r.in_phase(Phase::Waiting) {
            Some(d) => { flushed_over(w, i, d, told); },
            None => {
                let phase = if r.in_phase(Phase::Uploading) is None { Phase::Uploading } else { Phase::Waiting };
                step_phase(w, i, phase);
            },
        }
    } else if !w.dead {
        fewer_same(w.state);
    }
}

/// The cut that waits gives its map to the one whose flush is done.
pub(crate) proof fn flushed_over(w: World, i: int, d: int, told: bool)
    requires
        good(w), told ==> w.state.cache, w.region().held(i), w.region().cuts[i].phase is Flushing,
        w.region().held(d), w.region().cuts[d].phase is Waiting, w.region().is_last(i),
        forall|j: int| #[trigger] w.region().held(j) && j != i ==> !(w.region().cuts[j].phase is Flushing),
    ensures ({
        let w1 = w.give(d, Heir::Cut(i));
        let w3 = w1.store(w1.region().with_phase(i, Phase::Waiting)).free_unneeded(told);
        good(w3) && (!w3.dead ==> !w.dead && fewer(w.state, w3.state))
    }),
{
    hide(World::give);
    hide(State::rule);
    hide(fewer);
    let r = w.region();
    shape_of(w.state);
    let w1 = w.give(d, Heir::Cut(i));
    let w2 = w1.store(w1.region().with_phase(i, Phase::Waiting));
    waiting_before(r, d, i);
    step_give(w, d, Heir::Cut(i));
    if !w1.dead {
        given_less(w, w1, d, Heir::Cut(i));
        cache_kept(w.state, w1.state);
        now_waits(w, w1, i, d);
    }
    step_phase(w1, i, Phase::Waiting);
    if !w2.dead {
        fewer_after(w.state, w1.state, w2.state);
        step_free(w2, told);
        if !w2.free_unneeded(told).dead { fewer_after(w.state, w2.state, w2.free_unneeded(told).state); }
    }
}

pub(crate) proof fn waiting_before(r: Region, d: int, i: int)
    requires r.shape(), r.held(i), r.held(d), r.cuts[i].phase is Flushing, r.cuts[d].phase is Waiting,
        r.is_last(i),
    ensures r.next_to(d, i),
{
    assert(r.entries_right(d, i));
    assert forall|k: int| #[trigger] r.held(k) implies r.cuts[k].number <= r.cuts[d].number
        || r.cuts[i].number <= r.cuts[k].number by {
        assert(r.entries_right(d, k) && r.entries_right(k, i));
    }
}

pub(crate) proof fn now_waits(w: World, w1: World, i: int, d: int)
    requires
        w.region().shape(), w.region().held(i), w.region().held(d), i != d,
        w.region().cuts[d].phase is Waiting, w.region().is_last(i),
        forall|j: int| #[trigger] w.region().held(j) && j != i ==> !(w.region().cuts[j].phase is Flushing),
        given(w, w1, d, Heir::Cut(i)),
        forall|k: int| #[trigger] w1.region().held(k) == (w.region().held(k) && k != d),
    ensures phase_fits(w1.region(), i, Phase::Waiting),
{
    let r = w.region();
    let r1 = w1.region();
    assert(r1.held(i));
    assert(r1.cuts[i].number == r.cuts[i].number);
    assert forall|k: int| #[trigger] r1.held(k)
        implies (r1.cuts[k].number < r1.cuts[i].number ==> older(r1.cuts[k].phase, Phase::Waiting))
        && (r1.cuts[i].number < r1.cuts[k].number ==> older(Phase::Waiting, r1.cuts[k].phase)) by {
        assert(r1.cuts[k].number == r.cuts[k].number && r1.cuts[k].phase == r.cuts[k].phase);
        assert(r.held(k));
        assert(r.entries_right(k, d) && r.entries_right(d, k));
    }
}

pub(crate) proof fn fewer_same(s: State)
    ensures fewer(s, s),
{
}

// ---- a release ----

/// A map that nothing names is cleared.
pub(crate) proof fn let_go_keeps(w: World, m: int)
    requires good(w), 0 <= m < map_count(),
    ensures
        good(w.let_go(m)),
        !w.let_go(m).dead ==> {
            let w2 = w.let_go(m);
            &&& !w.dead && kept(w.state, w2.state)
            &&& w2.region() == (Region { maps: w2.region().maps, ..w.region() })
            &&& !w.region().named(m) ==> w2.state.clean(m)
            &&& forall|n: int| 0 <= n < map_count() && (n != m || w.region().named(m)) ==>
                #[trigger] w2.region().maps[n] == w.region().maps[n]
                    && w2.state.discards[n] == w.state.discards[n]
        },
{
    let r = w.region();
    if !r.named(m) && !w.dead {
        let discards = w.state.discards.update(m, ISet::empty());
        let w1 = w.note(discards);
        discards_keep(w.state, discards);
        clear_keeps(w1.state, m, done());
        clear_keeps(w1.state, m, w.fate.reached);
        let w2 = w.let_go(m);
        if !w2.dead {
            let r2 = w2.region();
            let s = w.state;
            let s2 = w2.state;
            assert(r2.maps[m] =~= ISet::<int>::empty());
            assert(forall|i: int| #[trigger] r2.held(i) == r.held(i));
            assert forall|b: int| #[trigger] s2.free_in(r2.open, r2.also, s2.past.free, b) by {
                assert(s.free_in(r.open, r.also, s.past.free, b));
            }
            assert forall|i: int, b: int| r2.held(i)
                implies #[trigger] s2.free_in(r2.cuts[i].first, r2.cuts[i].also, s2.instant(i).free, b) by {
                assert(r.held(i));
                assert(s.free_in(r.cuts[i].first, r.cuts[i].also, s.instant(i).free, b));
                assert(r.cuts[i].first != m);
            }
        }
    }
}

/// `let_go` of the last map that was not clean, if any was.
pub(crate) proof fn now_tidy(w: World, w2: World, m: int)
    requires
        !w2.dead, w2.region() == (Region { maps: w2.region().maps, ..w.region() }), !w.region().named(m)
            ==> w2.state.clean(m),
        forall|n: int| 0 <= n < map_count() && (n != m || w.region().named(m)) ==>
            #[trigger] w2.region().maps[n] == w.region().maps[n]
                && w2.state.discards[n] == w.state.discards[n],
        forall|n: int| 0 <= n < map_count() && n != m && !#[trigger] w.region().named(n) ==> w.state.clean(n),
    ensures tidy(w2.state),
{
    let r = w.region();
    let r2 = w2.region();
    assert forall|n: int| 0 <= n < map_count() && !#[trigger] r2.named(n) implies w2.state.clean(n) by {
        named_same(r, r2, n);
        if n != m { assert(w.state.clean(n)); assert(r2.maps[n] == r.maps[n]); }
    }
}

pub(crate) proof fn named_same(r: Region, r2: Region, m: int)
    requires r2.open == r.open, r2.also == r.also, r2.cuts == r.cuts, r2.count == r.count,
    ensures r2.named(m) == r.named(m),
{
    if r.named(m) && r.open != m && r.also != Some(m) {
        let i = choose|i: int| #[trigger] r.held(i) && (r.cuts[i].first == m || r.cuts[i].also == Some(m));
        assert(r2.held(i));
    }
    if r2.named(m) && r.open != m && r.also != Some(m) {
        let i = choose|i: int| #[trigger] r2.held(i) && (r2.cuts[i].first == m || r2.cuts[i].also == Some(m));
        assert(r.held(i));
    }
}

pub(crate) proof fn step_holes(w: World)
    requires good(w),
    ensures good(w.drop_unneeded_holes()), !w.drop_unneeded_holes().dead ==> !w.dead
        && (tidy(w.state) ==> tidy(w.drop_unneeded_holes().state)),
{
    let r = w.region();
    let needed = (exists|i: int| #[trigger] r.held(i) && r.cuts[i].lo == 0)
        || (r.none_held() && r.open_lo == 0);
    if r.holes is Held && !needed {
        holes_keep(w.state);
        if !w.drop_unneeded_holes().dead { plain(w.state, w.drop_unneeded_holes().state); }
    }
}

pub(crate) proof fn release_keeps(w: World)
    requires good(w), !w.dead ==> tidy(w.state),
    ensures good(w.release()), !w.release().dead ==> !w.dead && tidy(w.release().state),
{
    let r = w.region();
    phase_found(r, Phase::Uploading);
    if !w.dead && r.in_phase(Phase::Uploading) is Some {
        let i = r.in_phase(Phase::Uploading)->0;
        let number = r.cuts[i].number;
        let first = r.cuts[i].first;
        assert(forall|a: int, b: int| #[trigger] r.entries_right(a, b));
        assert(r.entry_right(i));
        assert(r.is_oldest(i)) by {
            assert forall|j: int| #[trigger] r.held(j) implies r.cuts[i].number <= r.cuts[j].number by {
                assert(r.entries_right(j, i));
            }
        }
        let w1 = if r.only(i) { w.store(Region { open_lo: number, ..r }) } else { w };
        open_lo_keeps(w.state, number);
        if !w1.dead {
            let r1 = w1.region();
            assert(forall|j: int| #[trigger] r1.held(j) == r.held(j));
            assert(r1.only(i) == r.only(i)) by {
                if r1.only(i) {
                    assert forall|j: int| #[trigger] r.held(j) implies j == i by { assert(r1.held(j)); }
                }
            }
            let s1 = w1.state;
            let s2 = State { region: r1.without_cut(i), past: Past { released: number, ..s1.past }, ..s1 };
            let w2 = w1.step(s2, s1);
            drop_released(s1, i, s2);
            if !w2.dead {
                released(w.state, s2, i);
                release_rest(w, w2, i);
            }
        }
    }
}

/// The oldest cut is gone, and only its map is left to be cleared.
pub(crate) proof fn released(s: State, s2: State, i: int)
    requires
        s.rule(), calm(s), tidy(s), s.region.held(i),
        s2.region == (Region { open_lo: s2.region.open_lo, ..s.region.without_cut(i) }),
        s2 == (State { region: s2.region, past: Past { released: s2.past.released, ..s.past }, ..s }),
    ensures
        calm(s2), forall|j: int| #[trigger] s2.region.held(j) == (s.region.held(j) && j != i),
        forall|n: int| 0 <= n < map_count() && n != s.region.cuts[i].first && !#[trigger] s2.region.named(n)
            ==> s2.clean(n),
{
    let r = s.region;
    let r2 = s2.region;
    assert forall|j: int| #[trigger] r2.held(j) == (r.held(j) && j != i) by {}
    assert forall|b: int| #[trigger] s2.free_in(r2.open, r2.also, s2.past.free, b) by {
        assert(s.free_in(r.open, r.also, s.past.free, b));
    }
    assert forall|j: int, b: int| r2.held(j)
        implies #[trigger] s2.free_in(r2.cuts[j].first, r2.cuts[j].also, s2.instant(j).free, b) by {
        assert(r.held(j));
        assert(s.free_in(r.cuts[j].first, r.cuts[j].also, s.instant(j).free, b));
    }
    assert forall|n: int| 0 <= n < map_count() && n != r.cuts[i].first && !#[trigger] r2.named(n)
        implies s2.clean(n) by {
        if r.named(n) && r.open != n {
            let j = choose|j: int| #[trigger] r.held(j)
                && (r.cuts[j].first == n || r.cuts[j].also == Some(n));
            assert(r2.held(j));
        }
        assert(s.clean(n));
    }
}

pub(crate) proof fn release_rest(w: World, w2: World, i: int)
    requires
        good(w), !w.dead, good(w2), !w2.dead, w.region().held(i), w.region().cuts[i].phase is Uploading,
        w2.state.cache == w.state.cache,
        w2.region().cuts == w.region().without_cut(i).cuts, w2.region().count == w.region().count,
        forall|j: int| #[trigger] w2.region().held(j) == (w.region().held(j) && j != i),
        forall|n: int| 0 <= n < map_count() && n != w.region().cuts[i].first
            && !#[trigger] w2.region().named(n) ==> w2.state.clean(n),
    ensures ({
        let r = w.region();
        let w3 = w2.let_go(r.cuts[i].first);
        let w4 = match r.in_phase(Phase::Waiting) {
            Some(j) => w3.store(w3.region().with_phase(j, Phase::Uploading)),
            None => w3,
        };
        let w5 = w4.free_unneeded(w.state.cache).drop_unneeded_holes();
        good(w3) && good(w4) && good(w5) && (!w5.dead ==> tidy(w5.state))
    }),
{
    let r = w.region();
    let first = r.cuts[i].first;
    assert(r.entry_right(i));
    let w3 = w2.let_go(first);
    let_go_keeps(w2, first);
    if !w3.dead { now_tidy(w2, w3, first); }
    let waiting = r.in_phase(Phase::Waiting);
    phase_found(r, Phase::Waiting);
    let w4 = match waiting { Some(j) => w3.store(w3.region().with_phase(j, Phase::Uploading)), None => w3 };
    if waiting is Some {
        let j = waiting->0;
        let r3 = w3.region();
        if !w3.dead {
            assert(phase_fits(r3, j, Phase::Uploading)) by {
                assert(w2.region().held(j) && r3.held(j));
                assert forall|k: int| #[trigger] r3.held(k)
                    implies (r3.cuts[k].number < r3.cuts[j].number
                        ==> older(r3.cuts[k].phase, Phase::Uploading))
                    && (r3.cuts[j].number < r3.cuts[k].number
                        ==> older(Phase::Uploading, r3.cuts[k].phase)) by {
                    assert(w2.region().held(k));
                    assert(r.entries_right(k, j) && r.entries_right(i, k) && r.entries_right(j, k)
                        && r.entries_right(k, i));
                }
            }
        }
        step_phase(w3, j, Phase::Uploading);
    }
    let w5 = w4.free_unneeded(w.state.cache);
    step_free(w4, w.state.cache);
    step_holes(w5);
}

// ---- a freeze ----

pub(crate) proof fn freeze_keeps(w: World)
    requires good(w), !w.dead ==> tidy(w.state),
    ensures good(w.freeze()), !w.freeze().dead ==> !w.dead && tidy(w.freeze().state),
{
    hide(World::give);
    hide(World::settled);
    hide(World::free_unneeded);
    hide(World::store);
    hide(World::count);
    hide(Region::with_cut);
    hide(Region::newest);
    hide(Region::free_entry);
    hide(Region::free_map);
    hide(Region::in_phase);
    hide(State::rule);
    hide(calm);
    hide(tidy);
    let w0 = w.settled();
    settled_keeps(w);
    phase_found(w0.region(), Phase::Flushing);
    let w1 = match w0.region().in_phase(Phase::Flushing) {
        Some(i) => w0.give(i, Heir::Open).free_unneeded(w0.state.cache),
        None => w0,
    };
    if w0.region().in_phase(Phase::Flushing) is Some {
        give_way(w0, w0.region().in_phase(Phase::Flushing)->0);
    }
    new_cut_keeps(w1);
}

pub(crate) proof fn new_cut_keeps(w1: World)
    requires
        good(w1),
        !w1.dead ==> tidy(w1.state) && w1.state.files.image.dom() == ISet::<int>::full()
            && forall|i: int| #[trigger] w1.region().held(i) ==> !(w1.region().cuts[i].phase is Flushing),
    ensures good(w1.new_cut()), !w1.new_cut().dead ==> !w1.dead && tidy(w1.new_cut().state),
{
    hide(State::rule);
    hide(tidy);
    hide(calm);
    hide(Region::newest);
    let r = w1.region();
    let e = r.free_entry();
    let clean = r.free_map();
    let number = r.count + 1;
    let lo = match r.newest(|i: int| true) { Some(i) => r.cuts[i].number, None => r.open_lo };
    if !w1.dead {
        calm_room(w1.state);
        let cut1 = Cut { number, ..r.cuts[e] };
        let cut2 = Cut { first: r.open, also: None, lo, ..cut1 };
        let cut3 = Cut { phase: Phase::Flushing, ..cut2 };
        let a = w1.store(r.with_cut(e, cut1));
        step_entry(w1, e, cut1);
        if !a.dead {
            let b = a.store(a.region().with_cut(e, cut2));
            step_entry(a, e, cut2);
            if !b.dead {
                let c = b.store(b.region().with_cut(e, cut3));
                step_entry(b, e, cut3);
                if !c.dead && c.steps > 0 {
                    ready_to_count(w1.state, c.state, e, clean);
                    count_keeps(c, e, clean);
                    counted_right(w1.state, c, e, clean);
                }
            }
        }
    }
}

pub(crate) proof fn calm_room(s: State)
    requires s.rule(), calm(s), forall|i: int| #[trigger] s.region.held(i)
        ==> !(s.region.cuts[i].phase is Flushing),
    ensures
        0 <= s.region.free_entry() < most_held(), !s.region.held(s.region.free_entry()),
        s.region.cuts.len() == most_held(),
        0 <= s.region.free_map() < map_count(), !s.region.named(s.region.free_map()),
{
    room(s.region);
}

/// With no cut in its flush there is an entry and a map to spare.
pub(crate) proof fn room(r: Region)
    requires r.shape(), no_taking(r), forall|i: int| #[trigger] r.held(i) ==> !(r.cuts[i].phase is Flushing),
    ensures 0 <= r.free_entry() < most_held(), !r.held(r.free_entry()), 0 <= r.free_map() < map_count(),
        !r.named(r.free_map()),
{
    assert(r.entries_right(0, 1) && r.entries_right(1, 0) && r.entries_right(0, 2) && r.entries_right(2, 0)
        && r.entries_right(1, 2) && r.entries_right(2, 1));
    assert(!(r.held(0) && r.held(1) && r.held(2)));
    if r.named(0) && r.named(1) && r.named(2) && r.named(3) {
        let at = |m: int, i: int| r.held(i) && r.cuts[i].first == m;
        assert forall|m: int| #[trigger] r.named(m) implies r.open == m || at(m, 0) || at(m, 1)
            || at(m, 2) by {
            if r.open != m {
                let i = choose|i: int| #[trigger] r.held(i)
                    && (r.cuts[i].first == m || r.cuts[i].also == Some(m));
                assert(i == 0 || i == 1 || i == 2);
            }
        }
        assert(r.held(0) || !r.held(0));
        assert(r.held(1) || !r.held(1));
        assert(r.held(2) || !r.held(2));
        assert(false);
    }
}

/// `freeze` writes an entry that is no cut yet, word by word.
pub(crate) proof fn step_entry(w: World, e: int, cut: Cut)
    requires
        w.state.rule(), !w.dead, 0 <= e < most_held(), !w.region().held(e), cut.number > w.region().count,
    ensures ({
        let w2 = w.store(w.region().with_cut(e, cut));
        &&& w2.state.rule()
        &&& !w2.dead ==> w2.state == with_region(w.state, w.region().with_cut(e, cut)) && !w2.region().held(e)
    }),
{
    entry_keeps(w.state, e, cut);
}

pub(crate) proof fn ready_to_count(s: State, s2: State, e: int, clean: int)
    requires
        s.rule(), calm(s), tidy(s), 0 <= e < most_held(), !s.region.held(e), 0 <= clean < map_count(),
        !s.region.named(clean),
        s2 == with_region(s, Region { cuts: s2.region.cuts, ..s.region }),
        s2.region.cuts.len() == most_held(),
        s2.region.cuts[e] == (Cut {
            number: s.region.count + 1, first: s.region.open, also: None, phase: Phase::Flushing,
            lo: match s.region.newest(|i: int| true) { Some(i) => s.region.cuts[i].number,
                None => s.region.open_lo },
        }),
        forall|i: int| 0 <= i < most_held() && i != e ==> #[trigger] s2.region.cuts[i] == s.region.cuts[i],
    ensures
        written(s2.region, e), no_taking(s2.region), !s2.region.named(clean),
        s2.region.maps[clean] == ISet::<int>::empty(),
        forall|i: int| 0 <= i < most_held() && i != e
            ==> (#[trigger] s2.region.cuts[i]).number <= s2.region.count,
        forall|i: int| #[trigger] s2.region.held(i) == s.region.held(i),
        forall|i: int| #[trigger] s2.region.held(i) ==> s2.region.cuts[i] == s.region.cuts[i],
{
    let r = s.region;
    let r2 = s2.region;
    assert forall|i: int| #[trigger] r2.held(i) == r.held(i) by {
        if 0 <= i < most_held() && i != e { assert(r2.cuts[i] == r.cuts[i]); }
    }
    assert forall|i: int| #[trigger] r2.held(i) implies r2.cuts[i] == r.cuts[i] by { assert(i != e); }
    assert forall|i: int| 0 <= i < most_held() && i != e
        implies (#[trigger] r2.cuts[i]).number <= r2.count by {
        assert(r2.cuts[i] == r.cuts[i]);
    }
    assert(s.clean(clean));
    lemma_newest(r, |i: int| true);
    lemma_newest(r2, |i: int| true);
    let n = r.newest(|i: int| true);
    let n2 = r2.newest(|i: int| true);
    assert(n is Some ==> r2.held(n->0));
    assert(n2 is Some ==> r.held(n2->0));
}

pub(crate) proof fn counted_right(s: State, w: World, e: int, clean: int)
    requires
        !w.dead, w.steps > 0, s.rule(), calm(s), tidy(s), 0 <= clean < map_count(), !s.region.named(clean),
        w.state == with_region(s, Region { cuts: w.region().cuts, ..s.region }), written(w.region(), e),
        !s.region.held(e),
        forall|i: int| 0 <= i < most_held() && i != e
            ==> (#[trigger] w.region().cuts[i]).number <= w.region().count,
        forall|i: int| #[trigger] w.region().held(i) == s.region.held(i),
        forall|i: int| #[trigger] w.region().held(i) ==> w.region().cuts[i] == s.region.cuts[i],
    ensures !w.count(w.region().count + 1, clean).dead, calm(w.count(w.region().count + 1, clean).state),
        tidy(w.count(w.region().count + 1, clean).state),
{
    let s2 = w.count(w.region().count + 1, clean).state;
    let r = s.region;
    let r2 = s2.region;
    assert(s.clean(clean));
    assert forall|i: int| #[trigger] r2.held(i) == (r.held(i) || i == e) by {
        if 0 <= i < most_held() {
            assert(w.region().held(i) == r.held(i));
            assert(w.region().cuts[i] == r2.cuts[i]);
        }
    }
    assert forall|i: int| #[trigger] r2.held(i) && i != e implies r2.cuts[i] == r.cuts[i] by {
        assert(w.region().held(i));
    }
    assert forall|b: int| #[trigger] s2.free_in(r2.open, r2.also, s2.past.free, b) by {}
    assert forall|i: int, b: int| r2.held(i)
        implies #[trigger] s2.free_in(r2.cuts[i].first, r2.cuts[i].also, s2.instant(i).free, b) by {
        if i == e {
            assert(s.free_in(r.open, r.also, s.past.free, b));
        } else {
            assert(r.held(i));
            assert(s.free_in(r.cuts[i].first, r.cuts[i].also, s.instant(i).free, b));
        }
    }
    assert forall|m: int| 0 <= m < map_count() && !#[trigger] r2.named(m) implies s2.clean(m) by {
        if r.named(m) {
            if r.open == m { assert(r2.held(e)); }
            else {
                let i = choose|i: int| #[trigger] r.held(i)
                    && (r.cuts[i].first == m || r.cuts[i].also == Some(m));
                assert(r2.held(i));
            }
        }
        assert(s.clean(m));
    }
}


// ---- a change ----

/// Blocks of a part, done: in the open map, and not noted as discarded.
pub open(crate) spec fn taken_out(s: State, b: int) -> bool {
    s.region.in_open(b) && !s.discards[s.region.open].contains(b)
}

pub(crate) proof fn first_found(p: spec_fn(int) -> bool, from: int, to: int)
    requires from <= to,
    ensures
        from <= first_with(p, from, to) <= to, first_with(p, from, to) < to ==> p(first_with(p, from, to)),
        forall|b: int| from <= b < first_with(p, from, to) ==> !#[trigger] p(b),
    decreases to - from,
{
    if from < to && !p(from) { first_found(p, from + 1, to); }
}

pub(crate) proof fn step_bits(w: World, blocks: ISet<int>)
    requires good(w), !w.dead ==> forall|b: int| #[trigger] blocks.contains(b) ==> may_set(w.state, b),
    ensures
        good(w.set_bits(blocks)),
        !w.set_bits(blocks).dead ==> !w.dead && fewer(w.state, w.set_bits(blocks).state)
            && forall|b: int| #[trigger] w.set_bits(blocks).region().in_open(b) == (w.region().in_open(b)
                || blocks.contains(b)),
{
    if !w.dead {
        bits_keep(w.state, blocks, done());
        bits_keep(w.state, blocks, w.fate.reached);
        let w2 = w.set_bits(blocks);
        if !w2.dead {
            let s = w.state;
            let s2 = w2.state;
            let r = s.region;
            let r2 = s2.region;
            assert(forall|i: int| #[trigger] r2.held(i) == r.held(i));
            assert forall|b: int| #[trigger] s2.free_in(r2.open, r2.also, s2.past.free, b) by {
                assert(s.free_in(r.open, r.also, s.past.free, b));
            }
            assert forall|i: int, b: int| r2.held(i)
                implies #[trigger] s2.free_in(r2.cuts[i].first, r2.cuts[i].also, s2.instant(i).free, b) by {
                assert(r.held(i));
                assert(s.free_in(r.cuts[i].first, r.cuts[i].also, s.instant(i).free, b));
            }
            if tidy(s) {
                assert forall|m: int| 0 <= m < map_count() && !#[trigger] r2.named(m) implies s2.clean(m) by {
                    named_same(r, r2, m);
                    assert(s.clean(m));
                }
            }
        }
    }
}

pub(crate) proof fn step_clear(w: World, from: int, to: int)
    requires good(w),
    ensures
        good(w.clear_written(from, to)),
        !w.clear_written(from, to).dead ==> !w.dead && fewer(w.state, w.clear_written(from, to).state)
            && w.clear_written(from, to).region() == w.region()
            && forall|b: int| from <= b < to
                ==> !#[trigger] w.clear_written(from, to).state.discards[w.region().open].contains(b),
{
    if !w.dead {
        let s = w.state;
        let r = s.region;
        let s2 = w.clear_written(from, to).state;
        discards_keep(s, s2.discards);
        assert forall|m: int, b: int| 0 <= m < map_count() && #[trigger] s2.discards[m].contains(b)
            implies s.discards[m].contains(b) by {}
        assert forall|b: int| #[trigger] s2.free_in(r.open, r.also, s2.past.free, b) by {
            assert(s.free_in(r.open, r.also, s.past.free, b));
        }
        assert forall|i: int, b: int| r.held(i)
            implies #[trigger] s2.free_in(r.cuts[i].first, r.cuts[i].also, s2.instant(i).free, b) by {
            assert(s.free_in(r.cuts[i].first, r.cuts[i].also, s.instant(i).free, b));
            assert(r.entry_right(i));
        }
        if tidy(s) {
            assert forall|m: int| 0 <= m < map_count() && !#[trigger] r.named(m) implies s2.clean(m) by {
                assert(s.clean(m));
                assert(m != r.open);
            }
        }
    }
}

/// What `abandon_down_to` leaves: the older cuts as they were, and what the
/// others held in the open map.
pub open(crate) spec fn older_left(s: State, s2: State) -> bool {
    &&& fewer(s, s2)
    &&& forall|i: int| #[trigger] s2.region.held(i) ==> s2.region.cuts[i].lo == s.region.cuts[i].lo
    &&& forall|i: int, b: int| s2.region.held(i)
        ==> #[trigger] s2.region.in_cut(i, b) == s.region.in_cut(i, b)
    &&& forall|i: int, b: int| s.region.held(i) && !s2.region.held(i) && #[trigger] s.region.in_cut(i, b)
        ==> s2.region.in_open(b)
}

pub(crate) proof fn older_left_after(s: State, s2: State, s3: State)
    requires older_left(s, s2), older_left(s2, s3),
    ensures older_left(s, s3),
{
    fewer_after(s, s2, s3);
    assert forall|i: int| #[trigger] s3.region.held(i)
        implies s3.region.cuts[i].lo == s.region.cuts[i].lo by {
        assert(s2.region.held(i));
    }
    assert forall|i: int, b: int| s3.region.held(i)
        implies #[trigger] s3.region.in_cut(i, b) == s.region.in_cut(i, b) by {
        assert(s2.region.held(i));
        assert(s2.region.in_cut(i, b) == s.region.in_cut(i, b));
    }
    assert forall|i: int, b: int| s.region.held(i) && !s3.region.held(i) && #[trigger] s.region.in_cut(i, b)
        implies s3.region.in_open(b) by {
        if s2.region.held(i) {
            assert(s2.region.in_cut(i, b) == s.region.in_cut(i, b));
        } else {
            assert(s2.region.in_open(b));
        }
    }
}

pub(crate) proof fn abandon_down_keeps(w: World, number: nat, n: nat)
    requires good(w), !w.dead ==> how_many(w.region()) <= n,
    ensures
        good(w.abandon_down_to(number, n)),
        !w.abandon_down_to(number, n).dead ==> !w.dead
            && older_left(w.state, w.abandon_down_to(number, n).state)
            && forall|i: int| #[trigger] w.abandon_down_to(number, n).region().held(i)
                ==> w.abandon_down_to(number, n).region().cuts[i].number < number,
    decreases n,
{
    let r = w.region();
    let p = |i: int| true;
    lemma_newest(r, p);
    let w2 = w.abandon_down_to(number, n);
    match r.newest(p) {
        Some(i) if n > 0 && r.cuts[i].number >= number => {
            let w1 = w.give(i, Heir::Open);
            assert(r.is_last(i)) by {
                assert forall|k: int| #[trigger] r.held(k) implies r.cuts[k].number <= r.cuts[i].number by {
                    assert(p(k));
                }
            }
            step_give(w, i, Heir::Open);
            if !w1.dead { given_less(w, w1, i, Heir::Open); }
            abandon_down_keeps(w1, number, (n - 1) as nat);
            if !w2.dead {
                assert(older_left(w.state, w1.state)) by {
                    assert(forall|j: int| #[trigger] w1.region().held(j) == (r.held(j) && j != i));
                    assert forall|j: int, b: int| r.held(j) && !w1.region().held(j)
                        && #[trigger] r.in_cut(j, b) implies w1.region().in_open(b) by {}
                }
                older_left_after(w.state, w1.state, w2.state);
            }
        },
        _ => {
            if !w.dead {
                fewer_same(w.state);
                assert forall|i: int| #[trigger] r.held(i) implies r.cuts[i].number < number by {
                    assert(p(i));
                    if n == 0 { assert(how_many(r) == 0); assert(!r.held(0) && !r.held(1) && !r.held(2)); }
                }
            }
        },
    }
}

/// After it no cut needs a copy of `b`.
pub(crate) proof fn abandon_needing_keeps(w: World, b: int)
    requires good(w),
    ensures
        good(w.abandon_needing(b)),
        !w.abandon_needing(b).dead ==> !w.dead && fewer(w.state, w.abandon_needing(b).state)
            && may_set(w.abandon_needing(b).state, b),
{
    let s = w.state;
    let r = w.region();
    lemma_newest(r, |i: int| r.in_cut(i, b));
    lemma_newest(r, |i: int| s.reads(i, b));
    let needing = match r.newest(|i: int| r.in_cut(i, b)) {
        Some(i) => Some(i),
        None => r.newest(|i: int| s.reads(i, b)),
    };
    match needing {
        None => { if !w.dead { fewer_same(s); } },
        Some(i) => {
            let number = r.cuts[i].number;
            let w1 = w.abandon_down_to(number, most_held() as nat);
            abandon_down_keeps(w, number, most_held() as nat);
            let w2 = w1.free_unneeded(s.cache);
            if !w1.dead { step_free(w1, s.cache); }
            if !w2.dead {
                fewer_after(s, w1.state, w2.state);
                let r1 = w1.region();
                assert(!r1.held(i));
                if r.in_cut(i, b) {
                    assert(r1.in_open(b));
                    assert(w2.region().in_open(b));
                } else {
                    assert forall|k: int| #[trigger] w2.region().held(k) && w2.state.carries(k, b)
                        implies false by {
                        let j = choose|j: int| #[trigger] w2.region().held(j)
                            && w2.region().cuts[j].number <= w2.region().cuts[k].number
                                && w2.state.reads(j, b);
                        assert(r1.held(j));
                        assert(r.held(j));
                        assert(r1.in_cut(j, b) == r.in_cut(j, b));
                        assert(w2.region().in_cut(j, b) == r1.in_cut(j, b));
                        assert(r.entry_right(j) && r.entry_right(i) && r.entries_right(j, i)
                            && r.entries_right(i, j));
                    }
                }
            }
        },
    }
}


/// A block that gets no copy needs none.
pub(crate) proof fn unplanned(s: State, from: int, to: int, b: int)
    requires s.rule(), calm(s), from <= b < to, !s.planned(from, to, b),
    ensures may_set(s, b),
{
    let r = s.region;
    lemma_newest(r, |i: int| r.in_cut(i, b));
    if !r.in_open(b) {
        assert forall|i: int| #[trigger] r.held(i) && s.carries(i, b) implies r.covered(i, b) by {
            assert(s.cut_right(i, b));
            let j = choose|j: int| #[trigger] r.held(j) && r.cuts[j].number <= r.cuts[i].number
                && s.reads(j, b);
            assert(s.wanted(b, 0) is Some);
            let k = choose|k: int| 0 <= k < r.records.len() && (#[trigger] r.records[k]).block == Some(b)
                && r.records[k].hi == r.count + 1;
            assert(s.record_right(k, i));
            if r.records[k].lo <= r.cuts[i].number { assert(r.records_for(k, b, r.cuts[i].number)); }
        }
    }
}

/// Cut `i` needs what `b` holds now, if it needs `b` and no newer cut and
/// not the open map holds it.
pub(crate) proof fn needs_now(s: State, i: int, b: int)
    requires
        s.rule(), calm(s), s.region.held(i), s.carries(i, b), !s.region.in_open(b),
        s.files.present.contains(b),
        forall|j: int| #[trigger] s.region.held(j) && s.region.cuts[j].number > s.region.cuts[i].number
            ==> !s.region.in_cut(j, b),
    ensures (s.instant(i).content)(b) == s.files.image[b],
{
    let r = s.region;
    assert(s.cut_right(i, b));
    if r.after_by_another(i, b) {
        let j = choose|j: int| #[trigger] r.held(j) && r.cuts[j].number > r.cuts[i].number
            && (r.has(r.cuts[j].first, b) || r.changed_by(i, r.cuts[j].also, b));
        assert(r.in_cut(j, b));
    }
}

/// The record of a copy: for which cuts it is, and that they need what
/// the image holds.
pub open(crate) spec fn right_copy(s: State, b: int, k: int, guess: nat) -> bool {
    &&& record_fits(s, k, Record { block: Some(b), lo: s.wanted(b, guess)->0, hi: s.region.count + 1 })
    &&& forall|i: int| #[trigger] s.region.held(i) && s.carries(i, b)
        && s.region.cuts[i].number < s.wanted(b, guess)->0 ==> s.region.covered(i, b)
}

pub(crate) proof fn planned_fits(s: State, from: int, to: int, b: int, k: int, guess: nat)
    requires s.rule(), calm(s), s.planned(from, to, b), s.files.present.contains(b),
        (s.files.copies)(k) == s.files.image[b],
    ensures right_copy(s, b, k, guess),
{
    let r = s.region;
    lemma_newest(r, |i: int| r.in_cut(i, b));
    match r.newest(|i: int| r.in_cut(i, b)) {
        Some(n) => { copy_of_changed(s, b, k, guess, n); },
        None => { copy_of_whole(s, b, k, guess); },
    }
}

/// An older cut than `n` ends where `n`'s epochs begin, or before.
pub(crate) proof fn before_its_lo(s: State, i: int, n: int)
    requires s.rule(), calm(s), s.region.held(i), s.region.held(n),
    ensures
        s.region.cuts[i].number < s.region.cuts[n].number ==> s.region.cuts[i].number <= s.region.cuts[n].lo,
        s.region.cuts[n].lo < s.region.cuts[n].number <= s.region.count, s.region.cuts[n].also is None,
{
    assert(s.region.entry_right(n) && s.region.entries_right(i, n));
}

pub(crate) proof fn older_is_covered(s: State, i: int, b: int)
    requires s.rule(), s.region.held(i), s.carries(i, b), s.region.after_by_another(i, b),
    ensures s.region.covered(i, b),
{
    assert(s.cut_right(i, b));
}

pub(crate) proof fn copy_of_changed(s: State, b: int, k: int, guess: nat, n: int)
    requires
        s.rule(), calm(s), !s.region.in_open(b), s.files.present.contains(b),
        (s.files.copies)(k) == s.files.image[b],
        s.region.newest(|i: int| s.region.in_cut(i, b)) == Some(n), s.region.held(n), s.region.in_cut(n, b),
        forall|j: int| #[trigger] s.region.held(j) && s.region.in_cut(j, b)
            ==> s.region.cuts[j].number <= s.region.cuts[n].number,
    ensures right_copy(s, b, k, guess),
{
    hide(State::rule);
    hide(calm);
    hide(Region::newest);
    let r = s.region;
    let lo = s.wanted(b, guess)->0;
    before_its_lo(s, n, n);
    assert(s.reads(n, b));
    assert(r.cuts[n].lo < lo <= r.cuts[n].number);
    assert forall|i: int| #[trigger] r.held(i) implies
        (lo <= r.cuts[i].number ==> (s.files.copies)(k) == (s.instant(i).content)(b))
            && (r.cuts[i].number < lo ==> r.after_by_another(i, b)) by {
        before_its_lo(s, i, n);
        if lo <= r.cuts[i].number {
            assert(s.carries(i, b));
            needs_now(s, i, b);
        } else {
            assert(r.has(r.cuts[n].first, b));
        }
    }
    assert forall|i: int| #[trigger] r.held(i) && s.carries(i, b) && r.cuts[i].number < lo
        implies r.covered(i, b) by {
        older_is_covered(s, i, b);
    }
    assert forall|i: int, j: int| #[trigger] r.held(i) && #[trigger] r.held(j)
        && r.cuts[i].number < lo <= r.cuts[j].number implies
        exists|m: int| #[trigger] r.held(m) && lo <= r.cuts[m].number <= r.cuts[j].number
            && r.in_cut(m, b) by {
        before_its_lo(s, j, n);
        assert(r.held(n));
    }
}

pub(crate) proof fn copy_of_whole(s: State, b: int, k: int, guess: nat)
    requires
        s.rule(), calm(s), !s.region.in_open(b), s.files.present.contains(b),
        (s.files.copies)(k) == s.files.image[b],
        s.wanted(b, guess) is Some, s.region.newest(|i: int| s.region.in_cut(i, b)) is None,
        forall|j: int| #[trigger] s.region.held(j) ==> !s.region.in_cut(j, b),
    ensures right_copy(s, b, k, guess),
{
    let r = s.region;
    let n = choose|n: int| #[trigger] r.held(n) && s.reads(n, b);
    assert(r.is_whole(n));
    assert forall|i: int| #[trigger] r.held(i) implies (s.files.copies)(k) == (s.instant(i).content)(b) by {
        assert(r.entry_right(i) && r.entries_right(i, n));
        assert(s.carries(i, b));
        needs_now(s, i, b);
    }
}

pub(crate) proof fn same_plan(s: State, s2: State, from: int, to: int, slot: spec_fn(int) -> int)
    requires s2.region == s.region, s2.cache == s.cache,
    ensures
        forall|b: int| #[trigger] s2.planned(from, to, b) == s.planned(from, to, b),
        s2.slots_free(from, to, slot) == s.slots_free(from, to, slot),
{
    let r = s.region;
    assert forall|b: int| #[trigger] s2.planned(from, to, b) == s.planned(from, to, b) by {
        assert(forall|i: int| s2.reads(i, b) == s.reads(i, b));
        if exists|i: int| #[trigger] r.held(i) && s.reads(i, b) {
            let i = choose|i: int| #[trigger] r.held(i) && s.reads(i, b);
            assert(s2.reads(i, b));
        }
        if exists|i: int| #[trigger] r.held(i) && s2.reads(i, b) {
            let i = choose|i: int| #[trigger] r.held(i) && s2.reads(i, b);
            assert(s.reads(i, b));
        }
    }
    if s.slots_free(from, to, slot) {
        assert forall|b: int| #[trigger] s2.planned(from, to, b) implies 0 <= slot(b) < r.records.len()
            && r.records[slot(b)].block is None by {
            assert(s.planned(from, to, b));
        }
        assert forall|b: int, c: int| #[trigger] s2.planned(from, to, b) && #[trigger] s2.planned(from, to, c)
            && b != c implies slot(b) != slot(c) by {
            assert(s.planned(from, to, b) && s.planned(from, to, c));
        }
    }
    if s2.slots_free(from, to, slot) {
        assert forall|b: int| #[trigger] s.planned(from, to, b) implies 0 <= slot(b) < r.records.len()
            && r.records[slot(b)].block is None by {
            assert(s2.planned(from, to, b));
        }
        assert forall|b: int, c: int| #[trigger] s.planned(from, to, b) && #[trigger] s.planned(from, to, c)
            && b != c implies slot(b) != slot(c) by {
            assert(s2.planned(from, to, b) && s2.planned(from, to, c));
        }
    }
}

/// The copies are in their slots, those below `fail`.
pub open(crate) spec fn copied(s: State, from: int, to: int, fail: int, slot: spec_fn(int) -> int) -> bool {
    forall|b: int| #[trigger] s.planned(from, to, b) && b < fail ==> s.files.present.contains(b)
        && (s.files.copies)(slot(b)) == s.files.image[b]
}

pub(crate) proof fn copies_right(w: World, from: int, to: int, fail: int, slot: spec_fn(int) -> int)
    requires
        good(w), w.state.slots_free(from, to, slot),
        forall|b: int| #[trigger] w.state.planned(from, to, b) && b < fail
            ==> w.state.files.present.contains(b),
    ensures ({
        let w2 = w.write_copies(from, to, fail, slot);
        &&& good(w2)
        &&& !w2.dead ==> !w.dead && w2.region() == w.region() && w2.state.discards == w.state.discards
            && w2.state.cache == w.state.cache && w2.state.past == w.state.past
            && w2.state.files == (Files { copies: w2.state.files.copies, ..w.state.files })
            && copied(w2.state, from, to, fail, slot) && w2.state.slots_free(from, to, slot)
                && (tidy(w.state) ==> tidy(w2.state))
    }),
{
    if !w.dead {
        let s = w.state;
        let w2 = w.write_copies(from, to, fail, slot);
        let s2 = w2.state;
        assert forall|k: int| 0 <= k < s.region.records.len()
            && (#[trigger] s.region.records[k]).block is Some
                implies (s2.files.copies)(k) == (s.files.copies)(k) by {}
        copies_keep(s, s2.files.copies);
        same_plan(s, s2, from, to, slot);
        if !w2.dead {
            only_files(s, s2);
            assert forall|b: int| #[trigger] s2.planned(from, to, b) && b < fail
                implies s2.files.present.contains(b) && (s2.files.copies)(slot(b)) == s2.files.image[b] by {
                assert(s.planned(from, to, b));
                assert(s.copied_to(from, to, slot, slot(b)) == Some(b)) by {
                    let c = choose|c: int| #[trigger] s.planned(from, to, c) && slot(c) == slot(b);
                    assert(s.planned(from, to, c) && slot(c) == slot(b));
                }
            }
        }
    }
}

pub(crate) proof fn records_right(w: World, from: int, to: int, fail: int, slot: spec_fn(int) -> int,
    lo: spec_fn(int) -> nat)
    requires good(w), !w.dead ==> w.state.slots_free(from, to, slot) && copied(w.state, from, to, fail, slot),
    ensures ({
        let w2 = w.pass(w.state.recording(from, to, fail, slot, lo, done()),
            w.state.recording(from, to, fail, slot, lo, w.fate.reached));
        &&& good(w2)
        &&& !w2.dead ==> !w.dead && fewer(w.state, w2.state) && forall|b: int| from <= b < fail && b < to
            ==> #[trigger] may_set(w2.state, b)
    }),
{
    if !w.dead {
        let s = w.state;
        recording_keeps(s, from, to, fail, slot, lo, done());
        recording_keeps(s, from, to, fail, slot, lo, w.fate.reached);
        let w2 = w.pass(s.recording(from, to, fail, slot, lo, done()),
            s.recording(from, to, fail, slot, lo, w.fate.reached));
        if !w2.dead {
            plain(s, w2.state);
            assert forall|b: int| from <= b < fail && b < to implies #[trigger] may_set(w2.state, b) by {
                recorded(s, from, to, fail, slot, lo, b);
            }
        }
    }
}

/// With its record a block's bit may be set.
pub(crate) proof fn recorded(s: State, from: int, to: int, fail: int, slot: spec_fn(int) -> int,
    lo: spec_fn(int) -> nat, b: int)
    requires s.rule(), calm(s), s.slots_free(from, to, slot), copied(s, from, to, fail, slot),
        from <= b < fail, b < to,
    ensures may_set(with_region(s, s.recording(from, to, fail, slot, lo, done())), b),
{
    if s.planned(from, to, b) {
        planned_fits(s, from, to, b, slot(b), lo(b));
        slot_of(s, from, to, slot, b);
    } else {
        unplanned(s, from, to, b);
    }
    covered_now(s, from, to, fail, slot, lo, b);
}

pub(crate) proof fn covered_now(s: State, from: int, to: int, fail: int, slot: spec_fn(int) -> int,
    lo: spec_fn(int) -> nat, b: int)
    requires
        s.slots_free(from, to, slot), from <= b < fail, b < to,
        if s.planned(from, to, b) { right_copy(s, b, slot(b), lo(b))
            && s.copied_to(from, to, slot, slot(b)) == Some(b) } else {
            may_set(s, b)
        },
    ensures may_set(with_region(s, s.recording(from, to, fail, slot, lo, done())), b),
{
    hide(State::wanted);
    let r = s.region;
    let r2 = s.recording(from, to, fail, slot, lo, done());
    let s2 = with_region(s, r2);
    assert(r2.in_open(b) == r.in_open(b));
    if !r2.in_open(b) {
        assert forall|i: int| #[trigger] r2.held(i) && s2.carries(i, b) implies r2.covered(i, b) by {
            assert(r.held(i));
            let j = choose|j: int| #[trigger] r2.held(j) && r2.cuts[j].number <= r2.cuts[i].number
                && s2.reads(j, b);
            assert(r.held(j) && s.reads(j, b));
            assert(s.carries(i, b));
            if r.covered(i, b) {
                let k = choose|k: int| #[trigger] r.records_for(k, b, r.cuts[i].number);
                slot_unused(s, from, to, slot, k);
                assert(r2.records[k] == r.records[k]);
                assert(r2.records_for(k, b, r2.cuts[i].number));
            } else {
                assert(s.planned(from, to, b));
                assert(r2.records[slot(b)] == Record { block: Some(b), lo: s.wanted(b, lo(b))->0,
                    hi: r.count + 1 });
                assert(r2.records_for(slot(b), b, r2.cuts[i].number));
            }
        }
    }
}

pub(crate) proof fn slot_unused(s: State, from: int, to: int, slot: spec_fn(int) -> int, k: int)
    requires s.slots_free(from, to, slot), 0 <= k < s.region.records.len(), s.region.records[k].block is Some,
    ensures s.copied_to(from, to, slot, k) is None,
{
    if exists|b: int| #[trigger] s.planned(from, to, b) && slot(b) == k {
        let b = choose|b: int| #[trigger] s.planned(from, to, b) && slot(b) == k;
        assert(s.planned(from, to, b));
    }
}

pub(crate) proof fn slot_of(s: State, from: int, to: int, slot: spec_fn(int) -> int, b: int)
    requires s.slots_free(from, to, slot), s.planned(from, to, b),
    ensures s.copied_to(from, to, slot, slot(b)) == Some(b),
{
    let c = choose|c: int| #[trigger] s.planned(from, to, c) && slot(c) == slot(b);
    assert(s.planned(from, to, c) && slot(c) == slot(b));
}

pub(crate) proof fn recording_keeps(s: State, from: int, to: int, fail: int, slot: spec_fn(int) -> int,
    lo: spec_fn(int) -> nat, reached: spec_fn(int) -> nat)
    requires s.rule(), calm(s), s.slots_free(from, to, slot), copied(s, from, to, fail, slot),
    ensures with_region(s, s.recording(from, to, fail, slot, lo, reached)).rule(),
{
    let r = s.region;
    let records = s.recording(from, to, fail, slot, lo, reached).records;
    assert forall|k: int| 0 <= k < records.len() implies #[trigger] records[k] == r.records[k]
        || (r.records[k].block is None && (records[k].block is None || record_fits(s, k, records[k]))) by {
        if let Some(b) = s.copied_to(from, to, slot, k) {
            let c = choose|c: int| #[trigger] s.planned(from, to, c) && slot(c) == k;
            assert(s.planned(from, to, b) && slot(b) == k);
            if b < fail { planned_fits(s, from, to, b, k, lo(b)); }
        }
    }
    records_keep(s, records);
}

// ---- what the code's own steps rest on (`crate::state`) ----

/// `t` has the region of `s` and knows as well as it whether the volume is
/// a `cache` one: then the plan of a part and what it records are the same.
/// The code looks at nothing else.
pub(crate) proof fn same_recording(s: State, t: State, from: int, to: int, fail: int, slot: spec_fn(int) -> int,
    lo: spec_fn(int) -> nat, reached: spec_fn(int) -> nat)
    requires t.region == s.region, t.cache == s.cache, s.slots_free(from, to, slot),
    ensures t.recording(from, to, fail, slot, lo, reached) == s.recording(from, to, fail, slot, lo, reached),
        forall|k: int| #[trigger] t.copied_to(from, to, slot, k) == s.copied_to(from, to, slot, k),
{
    let r = s.region;
    same_plan(s, t, from, to, slot);
    assert forall|k: int| #[trigger] t.copied_to(from, to, slot, k) == s.copied_to(from, to, slot, k) by {
        if exists|b: int| #[trigger] t.planned(from, to, b) && slot(b) == k {
            let b = choose|b: int| #[trigger] t.planned(from, to, b) && slot(b) == k;
            assert(s.planned(from, to, b) && slot(b) == k);
        }
        if exists|b: int| #[trigger] s.planned(from, to, b) && slot(b) == k {
            let b = choose|b: int| #[trigger] s.planned(from, to, b) && slot(b) == k;
            assert(t.planned(from, to, b) && slot(b) == k);
        }
        // One slot is of one block, so both choose the same.
        if s.copied_to(from, to, slot, k) is Some {
            let (b, c) = (t.copied_to(from, to, slot, k)->0, s.copied_to(from, to, slot, k)->0);
            assert(s.planned(from, to, b) && slot(b) == k && s.planned(from, to, c) && slot(c) == k);
        }
    }
    assert forall|b: int, guess: nat| #[trigger] t.wanted(b, guess) == s.wanted(b, guess) by {
        assert forall|i: int| #[trigger] t.reads(i, b) == s.reads(i, b) by {}
        if exists|i: int| #[trigger] r.held(i) && s.reads(i, b) {
            let i = choose|i: int| #[trigger] r.held(i) && s.reads(i, b);
            assert(t.region.held(i) && t.reads(i, b));
        }
        if exists|i: int| #[trigger] t.region.held(i) && t.reads(i, b) {
            let i = choose|i: int| #[trigger] t.region.held(i) && t.reads(i, b);
            assert(r.held(i) && s.reads(i, b));
        }
    }
    assert(t.recording(from, to, fail, slot, lo, reached).records =~= s.recording(from, to, fail, slot, lo, reached).records);
}

/// **A part of a change keeps the rule at each of its steps**: with files
/// `f`, and with region `r` as it is between two stores of the records, or
/// of the bits. `t` is what the code sees of `s`, the state it began with.
pub(crate) proof fn change_steps_keep(s: State, t: State, f: Files, r: Region, from: int, to: int, fail: int,
    slot: spec_fn(int) -> int, lo: spec_fn(int) -> nat, reached: spec_fn(int) -> nat)
    requires
        s.rule(), s.rest() && s.noted_right(), t.region == s.region, t.cache == s.cache,
        from <= fail <= to, t.slots_free(from, to, slot), f == (Files { copies: f.copies, ..s.files }),
        forall|k: int| t.copied_to(from, to, slot, k) is None ==> #[trigger] (f.copies)(k) == (s.files.copies)(k),
        r == s.region || {
            &&& forall|b: int| #[trigger] t.planned(from, to, b) && b < fail ==> f.present.contains(b)
                && (f.image.dom().contains(b) ==> (f.copies)(slot(b)) == f.image[b])
            &&& r == t.recording(from, to, fail, slot, lo, reached)
                || r == t.recording(from, to, fail, slot, lo, done()).setting(
                    ISet::new(|b: int| from <= b < fail && !s.region.in_open(b)), reached)
        },
    ensures (State { files: f, region: r, ..s }).rule(),
{
    rest_is_calm(s);
    let r0 = s.region;
    let s1 = State { files: f, ..s };
    same_plan(s, t, from, to, slot);
    same_plan(s, s1, from, to, slot);
    assert forall|k: int| 0 <= k < r0.records.len() && (#[trigger] r0.records[k]).block is Some
        implies (f.copies)(k) == (s.files.copies)(k) by {
        if t.copied_to(from, to, slot, k) is Some {
            let b = choose|b: int| #[trigger] t.planned(from, to, b) && slot(b) == k;
            assert(t.planned(from, to, b) && r0.records[slot(b)].block is None);
        }
    }
    copies_keep(s, f.copies);
    assert(calm(s1)) by {
        assert forall|b: int| #[trigger] s1.free_in(r0.open, r0.also, s1.past.free, b) by { assert(s.free_in(r0.open, r0.also, s.past.free, b)); }
        assert forall|i: int, b: int| r0.held(i) implies #[trigger] s1.free_in(r0.cuts[i].first, r0.cuts[i].also, s1.instant(i).free, b) by {
            assert(s.free_in(r0.cuts[i].first, r0.cuts[i].also, s.instant(i).free, b));
        }
    }
    if r != r0 {
        assert(copied(s1, from, to, fail, slot)) by {
            assert forall|b: int| #[trigger] s1.planned(from, to, b) && b < fail implies
                s1.files.present.contains(b) && (s1.files.copies)(slot(b)) == s1.files.image[b] by {
                assert(t.planned(from, to, b));
                assert(s1.open_right(b));
            }
        }
        same_recording(s1, t, from, to, fail, slot, lo, reached);
        same_recording(s1, t, from, to, fail, slot, lo, done());
        if r == t.recording(from, to, fail, slot, lo, reached) {
            recording_keeps(s1, from, to, fail, slot, lo, reached);
        } else {
            let blocks = ISet::new(|b: int| from <= b < fail && !r0.in_open(b));
            recording_keeps(s1, from, to, fail, slot, lo, done());
            let s2 = with_region(s1, s1.recording(from, to, fail, slot, lo, done()));
            assert forall|b: int| #[trigger] blocks.contains(b) implies may_set(s2, b) by {
                recorded(s1, from, to, fail, slot, lo, b);
            }
            bits_keep(s2, blocks, reached);
        }
    }
}

/// Which held cut reads a record rests on no other record.
pub(crate) proof fn needed_alike(s: State, s2: State, r: int)
    requires
        s2.cache == s.cache, s2.region == (Region { records: s2.region.records, ..s.region }),
        s2.region.records.len() == s.region.records.len(), s2.region.records[r] == s.region.records[r],
    ensures s2.needed(r, s2.cache) == s.needed(r, s.cache),
{
    let there = |s: State, i: int| s.region.held(i) && s.region.records[r].block is Some
        && s.region.records_for(r, s.region.records[r].block->0, s.region.cuts[i].number)
        && s.reads(i, s.region.records[r].block->0);
    assert forall|i: int| #[trigger] there(s, i) == there(s2, i) by {}
    if s.needed(r, s.cache) {
        let i = choose|i: int| #[trigger] s.region.held(i) && there(s, i);
        assert(s2.region.held(i) && there(s2, i));
    }
    if s2.needed(r, s2.cache) {
        let i = choose|i: int| #[trigger] s2.region.held(i) && there(s2, i);
        assert(s.region.held(i) && there(s, i));
    }
}

/// And a pass that frees records, however far it got.
pub(crate) proof fn free_steps_keep(s: State, t: State, reached: spec_fn(int) -> nat)
    requires s.rule(), t.region == s.region, t.cache == s.cache,
    ensures (State { region: t.freeing(t.cache, reached), ..s }).rule(), t.freeing(t.cache, reached) == s.freeing(s.cache, reached),
{
    free_keeps(s, s.cache, reached);
    assert forall|k: int| #[trigger] t.needed(k, t.cache) == s.needed(k, s.cache) by {
        needed_alike(s, t, k);
    }
    assert(t.freeing(t.cache, reached).records =~= s.freeing(s.cache, reached).records);
}

pub open(crate) spec fn all_may_set(s: State, from: int, to: int) -> bool {
    forall|b: int| from <= b < to ==> #[trigger] may_set(s, b)
}

/// The copies and the records of a part.
pub(crate) proof fn part_copies(w1: World, from: int, to: int, fail: int, slot: spec_fn(int) -> int,
    lo: spec_fn(int) -> nat)
    requires
        good(w1), from <= fail <= to,
        forall|b: int| #[trigger] w1.state.planned(from, to, b) && b < fail
            ==> w1.state.slots_free(from, to, slot) && w1.state.files.present.contains(b),
    ensures ({
        let slots = w1.state.slots_free(from, to, slot);
        let w2 = if slots { w1.write_copies(from, to, fail, slot) } else { w1 };
        let w3 = if slots {
            w2.pass(w2.state.recording(from, to, fail, slot, lo, done()),
                w2.state.recording(from, to, fail, slot, lo, w1.fate.reached))
        } else {
            w2
        };
        &&& good(w3)
        &&& !w3.dead ==> !w1.dead && still_out(w1.state, w3.state) && all_may_set(w3.state, from, fail)
    }),
{
    let s = w1.state;
    if s.slots_free(from, to, slot) {
        let w2 = w1.write_copies(from, to, fail, slot);
        copies_right(w1, from, to, fail, slot);
        assert(w2.fate == w1.fate);
        records_right(w2, from, to, fail, slot, lo);
        let w3 = w2.pass(w2.state.recording(from, to, fail, slot, lo, done()),
            w2.state.recording(from, to, fail, slot, lo, w2.fate.reached));
        if !w3.dead {
            fewer_out(w2.state, w3.state);
            assert forall|b: int| #[trigger] taken_out(s, b) implies taken_out(w3.state, b) by {
                assert(taken_out(w2.state, b));
            }
        }
    } else if !w1.dead {
        assert forall|b: int| from <= b < fail implies #[trigger] may_set(s, b) by {
            unplanned(s, from, to, b);
        }
    }
}

/// One part: every block of it is taken out up to where it goes on.
pub(crate) proof fn part_keeps(w: World, from: int, to: int)
    requires good(w), from < to,
    ensures ({
        let (w2, next) = w.part(from, to);
        &&& good(w2) && from < next <= to
        &&& !w2.dead ==> !w.dead && still_out(w.state, w2.state) && forall|b: int| from <= b < next
            ==> #[trigger] taken_out(w2.state, b)
    }),
{
    hide(good);
    hide(World::abandon_oldest);
    hide(World::write_copies);
    hide(State::recording);
    hide(State::wanted);
    hide(State::slots_free);
    hide(World::abandon_needing);
    hide(World::clear_written);
    hide(World::set_bits);
    hide(all_may_set);
    hide(taken_out);
    hide(fewer);
    reveal(World::part);
    let n = (w.fate.bound_takes)(w.steps, from);
    let w1 = w.abandon_oldest(n);
    abandon_oldest_keeps(w, n);
    fate_kept(w, n);
    let slot = |b: int| (w.fate.slot)(w.steps, from, b);
    let lo = |b: int| (w.fate.planned_lo)(w.steps, from, b);
    let s = w1.state;
    let slots = s.slots_free(from, to, slot);
    let fails = |b: int| s.planned(from, to, b)
        && (!slots || !s.files.present.contains(b) || (w.fate.copy_fails)(w.steps, from) == Some(b));
    let fail = first_with(fails, from, to);
    first_found(fails, from, to);
    assert forall|b: int| #[trigger] s.planned(from, to, b) && b < fail implies slots
        && s.files.present.contains(b) by {
        assert(!fails(b));
    }
    part_copies(w1, from, to, fail, slot, lo);
    let w2 = if slots { w1.write_copies(from, to, fail, slot) } else { w1 };
    let w3 = if slots {
        w2.pass(w2.state.recording(from, to, fail, slot, lo, done()),
            w2.state.recording(from, to, fail, slot, lo, w1.fate.reached))
    } else {
        w2
    };
    part_ends(w3, from, to, fail);
    let (w4, next) = w.part(from, to);
    assert((w4, next) == w3.part_end(from, to, fail));
    if !w4.dead {
        fewer_out(w.state, w1.state);
        out_after(w.state, w1.state, w3.state);
        out_after(w.state, w3.state, w4.state);
    }
}

pub(crate) proof fn out_after(s: State, s2: State, s3: State)
    requires still_out(s, s2), still_out(s2, s3),
    ensures still_out(s, s3),
{
    assert forall|b: int| #[trigger] taken_out(s, b) implies taken_out(s3, b) by { assert(taken_out(s2, b)); }
}

/// What was taken out still is.
pub open(crate) spec fn still_out(s: State, s2: State) -> bool {
    &&& s2.cache == s.cache && s2.past == s.past
    &&& s2.files == (Files { copies: s2.files.copies, ..s.files })
    &&& forall|b: int| #[trigger] taken_out(s, b) ==> taken_out(s2, b)
    &&& tidy(s) ==> tidy(s2)
}

pub(crate) proof fn fewer_out(s: State, s2: State)
    requires fewer(s, s2),
    ensures still_out(s, s2),
{
    assert forall|b: int| #[trigger] taken_out(s, b) implies taken_out(s2, b) by {
        assert(s2.region.in_open(b));
    }
}

/// The steps of a process do not change its fate.
pub(crate) proof fn fate_finish(w: World, heir: Heir)
    ensures w.finish(heir).fate == w.fate,
{
}

pub(crate) proof fn fate_give(w: World, d: int, heir: Heir)
    ensures w.give(d, heir).fate == w.fate,
{
    hide(World::finish);
    let w1 = w.finish(Heir::Cut(d));
    let w2 = w.name_donor(d, heir);
    fate_finish(w, Heir::Cut(d));
    fate_finish(w1, heir);
    fate_finish(w2.store(w2.region().without_cut(d)), heir);
}

pub(crate) proof fn fate_abandon(w: World)
    ensures w.abandon().fate == w.fate,
{
    hide(World::give);
    if w.region().oldest() is Some {
        let i = w.region().oldest()->0;
        fate_give(w, i, Heir::Open);
        assert forall|j: int| (#[trigger] w.give(i, Heir::Cut(j))).fate == w.fate by {
            fate_give(w, i, Heir::Cut(j));
        }
    }
}

pub(crate) proof fn fate_kept(w: World, n: nat)
    ensures w.abandon_oldest(n).fate == w.fate,
    decreases n,
{
    hide(World::abandon);
    if n > 0 {
        fate_abandon(w);
        fate_kept(w.abandon(), (n - 1) as nat);
    }
}

/// Bits, and then the discards of `from..z`.
pub(crate) proof fn bits_and_clear(w: World, from: int, a: int, z: int)
    requires
        good(w), from <= a <= z, !w.dead ==> forall|b: int| a <= b < z ==> #[trigger] may_set(w.state, b),
        !w.dead ==> forall|b: int| from <= b < a ==> #[trigger] w.region().in_open(b),
    ensures ({
        let w2 = w.new_bits(a, z).clear_written(from, z);
        &&& good(w2)
        &&& !w2.dead ==> !w.dead && fewer(w.state, w2.state) && forall|b: int| from <= b < z
            ==> #[trigger] taken_out(w2.state, b)
    }),
{
    let blocks = ISet::new(|b: int| a <= b < z && !w.region().in_open(b));
    let w1 = w.set_bits(blocks);
    step_bits(w, blocks);
    step_clear(w1, from, z);
    let w2 = w1.clear_written(from, z);
    if !w2.dead {
        fewer_after(w.state, w1.state, w2.state);
        assert forall|b: int| from <= b < z implies #[trigger] taken_out(w2.state, b) by {
            assert(w1.region().in_open(b) == (w.region().in_open(b) || blocks.contains(b)));
        }
    }
}

pub(crate) proof fn part_ends(w: World, from: int, to: int, fail: int)
    requires good(w), from <= fail <= to, !w.dead ==> all_may_set(w.state, from, fail),
    ensures ({
        let (w2, next) = w.part_end(from, to, fail);
        &&& good(w2)
        &&& !w2.dead ==> !w.dead && still_out(w.state, w2.state) && forall|b: int| from <= b < next
            ==> #[trigger] taken_out(w2.state, b)
    }),
{
    hide(good);
    hide(World::abandon_needing);
    hide(World::clear_written);
    hide(World::set_bits);
    hide(State::rule);
    hide(may_set);
    if fail == to {
        bits_and_clear(w, from, from, to);
        let w2 = w.new_bits(from, to).clear_written(from, to);
        if !w2.dead { fewer_out(w.state, w2.state); }
    } else {
        let blocks = ISet::new(|b: int| from <= b < fail && !w.region().in_open(b));
        let w1 = w.set_bits(blocks);
        step_bits(w, blocks);
        let wa = w1.abandon_needing(fail);
        abandon_needing_keeps(w1, fail);
        if !wa.dead {
            assert forall|b: int| from <= b < fail implies #[trigger] wa.region().in_open(b) by {
                assert(w1.region().in_open(b) == (w.region().in_open(b) || blocks.contains(b)));
            }
        }
        bits_and_clear(wa, from, fail, fail + 1);
        let w2 = wa.new_bits(fail, fail + 1).clear_written(from, fail + 1);
        if !w2.dead {
            fewer_after(w.state, w1.state, wa.state);
            fewer_after(w.state, wa.state, w2.state);
            fewer_out(w.state, w2.state);
        }
    }
}

pub(crate) proof fn parts_keep(w: World, from: int, end: int)
    requires good(w),
    ensures
        good(w.parts(from, end)),
        !w.parts(from, end).dead ==> !w.dead && still_out(w.state, w.parts(from, end).state)
            && forall|b: int| from <= b < end ==> #[trigger] taken_out(w.parts(from, end).state, b),
    decreases end - from,
{
    if from < end {
        let to = if from + run_blocks() < end { from + run_blocks() } else { end };
        part_keeps(w, from, to);
        let (w1, next) = w.part(from, to);
        parts_keep(w1, next, end);
        let w2 = w.parts(from, end);
        if !w2.dead {
            assert forall|b: int| from <= b < end implies #[trigger] taken_out(w2.state, b) by {
                if b < next { assert(taken_out(w1.state, b)); }
            }
        }
    }
}

pub(crate) proof fn change_keeps(w: World, from: int, end: int)
    requires good(w), !w.dead ==> tidy(w.state),
    ensures good(w.change(from, end)), !w.change(from, end).dead ==> !w.dead
        && tidy(w.change(from, end).state),
{
    let w0 = w.clear_written(from, end);
    step_clear(w, from, end);
    parts_keep(w0, from, end);
    let w1 = w0.parts(from, end);
    let w2 = w.change(from, end);
    if !w1.dead {
        let blocks = ISet::new(|b: int| from <= b < end);
        let s = w1.state;
        let r = s.region;
        assert forall|b: int| #[trigger] blocks.contains(b) implies r.in_open(b) by {
            assert(taken_out(s, b));
        }
        out_keeps(s, blocks);
        let s2 = w2.state;
        assert forall|b: int| #[trigger] s2.free_in(r.open, r.also, s2.past.free, b) by {
            assert(s.free_in(r.open, r.also, s.past.free, b));
            if blocks.contains(b) { assert(taken_out(s, b)); }
        }
        assert forall|i: int, b: int| r.held(i)
            implies #[trigger] s2.free_in(r.cuts[i].first, r.cuts[i].also, s2.instant(i).free, b) by {
            assert(s.free_in(r.cuts[i].first, r.cuts[i].also, s.instant(i).free, b));
        }
        assert forall|m: int| 0 <= m < map_count() && !#[trigger] r.named(m) implies s2.clean(m) by {
            assert(s.clean(m));
        }
    }
}


// ---- the steps beside the cut state ----

pub(crate) proof fn files_step(w: World, w2: World)
    requires good(w), !w.dead, tidy(w.state), !w2.dead,
        w2.state == (State { files: w2.state.files, ..w.state }), files_allowed(w.state, w2.state.files),
    ensures good(w2), tidy(w2.state),
{
    files_keep(w.state, w2.state.files);
    only_files(w.state, w2.state);
}

pub(crate) proof fn discard_rests(w: World, from: int, end: int)
    requires good(w), !w.dead, tidy(w.state),
    ensures good(w.discard(from, end)), tidy(w.discard(from, end).state),
{
    if !w.state.cache {
        let s = w.state;
        let r = s.region;
        let s2 = w.discard(from, end).state;
        discard_keeps(s, s2.past.free);
        discards_keep(State { past: s2.past, ..s }, s2.discards);
        assert forall|b: int| #[trigger] s2.free_in(r.open, r.also, s2.past.free, b) by {
            assert(s.free_in(r.open, r.also, s.past.free, b));
        }
        assert forall|i: int, b: int| r.held(i)
            implies #[trigger] s2.free_in(r.cuts[i].first, r.cuts[i].also, s2.instant(i).free, b) by {
            assert(s.free_in(r.cuts[i].first, r.cuts[i].also, s.instant(i).free, b));
            assert(r.entry_right(i));
        }
        assert forall|m: int| 0 <= m < map_count() && !#[trigger] r.named(m) implies s2.clean(m) by {
            assert(s.clean(m));
            assert(m != r.open);
        }
    }
}

pub(crate) proof fn promote_keeps(w: World)
    requires good(w), !w.dead, tidy(w.state), w.state.allowed(Op::Promoted),
    ensures good(w.promote()), !w.promote().dead ==> tidy(w.promote().state),
{
    let r = w.region();
    let on = r.none_held() && r.whole > r.open_lo;
    let w1 = if on { w.set_bits(ISet::full()) } else { w };
    if on { step_bits(w, ISet::full()); } else { fewer_same(w.state); }
    let w2 = w1.step(State { cache: false, ..w1.state }, w1.state);
    if !w2.dead {
        let s = w1.state;
        let s2 = w2.state;
        assert forall|i: int| #[trigger] s.region.held(i) implies !s.region.is_whole(i) by {
            assert(r.held(i));
        }
        told_complete(s);
        only_told(s, s2);
    }
}

/// With every block present and no whole cut held, the rule is the same
/// for a `complete` volume.
pub(crate) proof fn told_complete(s: State)
    requires
        s.rule(), calm(s), s.files.present == ISet::<int>::full(),
        forall|i: int| #[trigger] s.region.held(i) ==> !s.region.is_whole(i),
    ensures (State { cache: false, ..s }).rule(),
{
    let r = s.region;
    let s2 = State { cache: false, ..s };
    recent_same(s, s2);
    assert forall|i: int, b: int| #[trigger] s2.cut_right(i, b) by {
        assert(s.cut_right(i, b));
        if r.held(i) && s2.carries(i, b) {
            let k = choose|k: int| #[trigger] r.held(k) && r.cuts[k].number <= r.cuts[i].number
                && s2.reads(k, b);
            assert(s.reads(k, b));
        }
    }
    assert forall|b: int| #[trigger] s2.open_right(b) by { assert(s.open_right(b)); }
    assert forall|k: int, i: int| #[trigger] s2.record_right(k, i) by { assert(s.record_right(k, i)); }
    assert forall|k: int, i: int, j: int| #[trigger] s2.record_begins(k, i, j) by {
        assert(s.record_begins(k, i, j));
    }
}

pub(crate) proof fn only_told(s: State, s2: State)
    requires calm(s), tidy(s), s2 == (State { cache: s2.cache, ..s }),
    ensures calm(s2), tidy(s2),
{
    let r = s.region;
    assert forall|b: int| #[trigger] s2.free_in(r.open, r.also, s2.past.free, b) by {
        assert(s.free_in(r.open, r.also, s.past.free, b));
    }
    assert forall|i: int, b: int| r.held(i)
        implies #[trigger] s2.free_in(r.cuts[i].first, r.cuts[i].also, s2.instant(i).free, b) by {
        assert(s.free_in(r.cuts[i].first, r.cuts[i].also, s.instant(i).free, b));
    }
    assert forall|m: int| 0 <= m < map_count() && !#[trigger] r.named(m) implies s2.clean(m) by {
        assert(s.clean(m));
    }
}

pub(crate) proof fn cleared_keeps(w: World)
    requires good(w), !w.dead, tidy(w.state),
    ensures ({
        let w2 = w.note(Seq::new(map_count() as nat, |m: int| ISet::empty()));
        good(w2) && tidy(w2.state)
    }),
{
    let none = Seq::new(map_count() as nat, |m: int| ISet::<int>::empty());
    let s2 = w.note(none).state;
    discards_keep(w.state, none);
    nothing_noted(s2);
    assert forall|m: int| 0 <= m < map_count() && !#[trigger] s2.region.named(m) implies s2.clean(m) by {
        assert(w.state.clean(m));
    }
}

pub(crate) proof fn doing_keeps(w: World, op: Op)
    requires good(w), !w.dead, tidy(w.state),
    ensures good(w.doing(op)), !w.doing(op).dead ==> tidy(w.doing(op).state),
{
    let s = w.state;
    let r = s.region;
    if s.allowed(op) {
        let w2 = w.doing(op);
        match op {
            Op::Change { from, end } => { change_keeps(w, from, end); },
            Op::Discard { from, end } => { discard_rests(w, from, end); },
            Op::Freeze => { freeze_keeps(w); },
            Op::Flushed(i) => { flushed_keeps(w, i, s.cache); },
            Op::FlushFailed(i) => { flush_failed_keeps(w, i); },
            Op::Release => { release_keeps(w); },
            Op::Abandon => { abandon_keeps(w); },
            Op::AbandonAll => { abandon_all_keeps(w); },
            Op::Promoted => { promote_keeps(w); },
            Op::DiscardsCleared => { cleared_keeps(w); },
            Op::Idle => {},
            _ => {
                let files = w2.state.files;
                assert(files_allowed(s, files)) by {
                    assert(forall|b: int| #[trigger] s.open_right(b));
                    assert(forall|b: int| r.in_open(b) == #[trigger] r.has(r.open, b));
                    assert forall|b: int| #[trigger] files.now(b) == s.files.now(b) || s.files.now(b) is None
                        || r.has(r.open, b) by {
                        assert(s.open_right(b));
                    }
                    assert forall|b: int| r.in_open(b) || #[trigger] files.image.dom().contains(b) by {
                        assert(s.open_right(b));
                    }
                }
                files_step(w, w2);
            },
        }
    }
}

// ---- a start ----

/// What a start finds, and what it leaves until it has tidied.
pub(crate) proof fn forget_keeps(w: World, i: int)
    requires w.state.rule(), 0 <= i < most_held(), !w.dead ==> no_discards(w.state),
    ensures
        w.forget_uncounted(i).state.rule(),
        !w.forget_uncounted(i).dead ==> !w.dead && no_discards(w.forget_uncounted(i).state)
            && w.forget_uncounted(i).region().count == w.region().count
            && w.forget_uncounted(i).region().cuts[i].number <= w.region().count
            && forall|j: int| 0 <= j < most_held() && j != i
                ==> #[trigger] w.forget_uncounted(i).region().cuts[j] == w.region().cuts[j],
{
    if w.region().cuts[i].number > w.region().count {
        entry_keeps(w.state, i, Cut { number: 0, ..w.region().cuts[i] });
    }
}

/// With no discards they are noted right.
pub(crate) proof fn nothing_noted(s: State)
    requires s.region.shape(), no_discards(s),
    ensures s.noted_right(),
{
    let r = s.region;
    assert forall|b: int| #[trigger] s.free_in(r.open, r.also, s.past.free, b) by {}
    assert forall|i: int, b: int| r.held(i)
        implies #[trigger] s.free_in(r.cuts[i].first, r.cuts[i].also, s.instant(i).free, b) by {
        assert(r.entry_right(i));
    }
}

pub(crate) proof fn donor_found(r: Region, heir: Heir)
    ensures match r.newest(|i: int| r.also_of(heir) == Some(r.cuts[i].first)) {
        Some(d) => r.held(d) && r.also_of(heir) == Some(r.cuts[d].first),
        None => forall|i: int| #[trigger] r.held(i) ==> r.also_of(heir) != Some(r.cuts[i].first),
    },
{
    lemma_newest(r, |i: int| r.also_of(heir) == Some(r.cuts[i].first));
}

/// What a start finds of a taking: one to go on with, or none whose donor
/// is held.
pub(crate) proof fn left_found(w: World)
    requires w.region().shape(),
    ensures match w.left_taking() {
        Some((d, heir)) => names(w.region(), heir, d),
        None => ready(w.region(), Heir::Open) && forall|i: int| #[trigger] w.region().held(i)
            ==> ready(w.region(), Heir::Cut(i)),
    },
{
    let r = w.region();
    donor_found(r, Heir::Open);
    donor_found(r, Heir::Cut(0));
    donor_found(r, Heir::Cut(1));
    donor_found(r, Heir::Cut(2));
    if w.left_taking() is None {
        assert forall|i: int| #[trigger] r.held(i) implies ready(r, Heir::Cut(i)) by {
            assert(r.entry_right(i));
            assert(i == 0 || i == 1 || i == 2);
        }
    }
}

/// Half way through a start: at most one taking is left to be finished,
/// and its donor is gone.
pub open(crate) spec fn resting(w: World) -> bool {
    &&& w.state.rule()
    &&& !w.dead ==> {
        &&& counted(w.region()) && w.state.noted_right()
        &&& ready(w.region(), Heir::Open)
        &&& forall|i: int| #[trigger] w.region().held(i) ==> ready(w.region(), Heir::Cut(i))
    }
}

/// A step of the start that finishes a taking, if `heir` is there.
pub open(crate) spec fn finish_of(w: World, heir: Heir) -> World {
    match heir { Heir::Cut(i) => w.finish_held(i), Heir::Open => w.finish(Heir::Open) }
}

/// What it leaves.
pub open(crate) spec fn finished_of(w: World, w2: World, heir: Heir) -> bool {
    let r = w.region();
    let r2 = w2.region();
    &&& !w.dead && r2.held_also_none(heir)
    &&& forall|i: int| #[trigger] r2.held(i) == r.held(i)
    &&& forall|i: int| #[trigger] r.held(i) && r.cuts[i].also is None ==> r2.cuts[i].also is None
}

pub(crate) proof fn finish_rests(w: World, heir: Heir)
    requires resting(w), heir matches Heir::Cut(i) ==> 0 <= i < most_held(),
    ensures resting(finish_of(w, heir)), !finish_of(w, heir).dead
        ==> finished_of(w, finish_of(w, heir), heir),
{
    let r = w.region();
    let w2 = finish_of(w, heir);
    let on = heir matches Heir::Cut(i) ==> r.held(i);
    if on && !w.dead {
        finish_keeps(w, heir);
        if !w2.dead {
            let r2 = w2.region();
            assert forall|i: int| 0 <= i < most_held() implies (#[trigger] r2.cuts[i]).number <= r2.count by {
                assert(r2.cuts[i].number == r.cuts[i].number);
                assert(r.cuts[i].number <= r.count);
            }
            if r.also_of(heir) is Some {
                assert(no_taking(r2));
            } else {
                assert(w2 == w);
            }
        }
    }
}

impl Region {
    /// `heir` has one part, if it is a held cut or the open map.
    pub open(super) spec fn held_also_none(self, heir: Heir) -> bool {
        match heir { Heir::Cut(i) => self.held(i) ==> self.cuts[i].also is None,
            Heir::Open => self.also is None }
    }
}

/// Entries that were not counted go, and nothing is noted.
pub(crate) proof fn all_forgotten(w: World)
    requires w.state.rule(), !w.dead ==> no_discards(w.state),
    ensures ({
        let w2 = w.forget_uncounted(0).forget_uncounted(1).forget_uncounted(2);
        w2.state.rule() && (!w2.dead ==> counted(w2.region()) && w2.state.noted_right())
    }),
{
    let w0 = w.forget_uncounted(0);
    let w1 = w0.forget_uncounted(1);
    let w2 = w1.forget_uncounted(2);
    forget_keeps(w, 0);
    forget_keeps(w0, 1);
    forget_keeps(w1, 2);
    if !w2.dead {
        assert(w2.region().cuts[0] == w1.region().cuts[0] && w2.region().cuts[1] == w1.region().cuts[1]
            && w1.region().cuts[0] == w0.region().cuts[0]);
        assert forall|i: int| 0 <= i < most_held()
            implies (#[trigger] w2.region().cuts[i]).number <= w2.region().count by {
            assert(i == 0 || i == 1 || i == 2);
        }
        nothing_noted(w2.state);
    }
}

/// The taking whose donor is still held goes on.
pub(crate) proof fn left_given(w: World)
    requires w.state.rule(), !w.dead ==> counted(w.region()) && w.state.noted_right(),
    ensures resting(match w.left_taking() { Some((donor, heir)) => w.give(donor, heir), None => w }),
{
    left_found(w);
    if !w.dead && w.left_taking() is Some {
        let (d, heir) = w.left_taking()->0;
        give_keeps(w, d, heir);
        let w2 = w.give(d, heir);
        if !w2.dead {
            assert forall|i: int| 0 <= i < most_held()
                implies (#[trigger] w2.region().cuts[i]).number <= w2.region().count by {
                assert(w.region().cuts[i].number <= w.region().count);
            }
        }
    } else if w.dead && w.left_taking() is Some {
        let (d, heir) = w.left_taking()->0;
        give_keeps(w, d, heir);
    }
}

/// Then no taking is left.
pub(crate) proof fn all_finished(w: World)
    requires resting(w),
    ensures good(w.finish_held(0).finish_held(1).finish_held(2).finish(Heir::Open)),
{
    hide(State::rule);
    hide(State::noted_right);
    hide(World::finish);
    hide(World::finish_held);
    hide(ready);
    let a = finish_of(w, Heir::Cut(0));
    let b = finish_of(a, Heir::Cut(1));
    let c = finish_of(b, Heir::Cut(2));
    let e = finish_of(c, Heir::Open);
    finish_rests(w, Heir::Cut(0));
    finish_rests(a, Heir::Cut(1));
    finish_rests(b, Heir::Cut(2));
    finish_rests(c, Heir::Open);
    if !e.dead {
        assert forall|i: int| #[trigger] e.region().held(i) implies e.region().cuts[i].also is None by {
            assert(c.region().held(i) && b.region().held(i) && a.region().held(i));
            assert(i == 0 || i == 1 || i == 2);
        }
    }
}

/// `settle` up to where no taking is left.
pub(crate) proof fn takings_settled(w: World)
    requires w.state.rule(), !w.dead ==> no_discards(w.state),
    ensures good(w.settle_takings()),
{
    hide(good);
    hide(resting);
    hide(State::rule);
    hide(State::noted_right);
    hide(World::finish_held);
    hide(World::finish);
    hide(World::give);
    hide(World::left_taking);
    hide(World::forget_uncounted);
    let w2 = w.forget_uncounted(0).forget_uncounted(1).forget_uncounted(2);
    all_forgotten(w);
    left_given(w2);
    all_finished(match w2.left_taking() { Some((donor, heir)) => w2.give(donor, heir), None => w2 });
}

pub(crate) proof fn settle_keeps(w: World)
    requires w.state.rule(), !w.dead ==> no_discards(w.state),
    ensures good(w.settle()), !w.settle().dead ==> tidy(w.settle().state),
{
    takings_settled(w);
    rest_settled(w.settle_takings());
}

/// `World::next_uploads`: of the steps of a start, and of a cut given up.
pub(crate) proof fn now_uploads(w: World)
    requires good(w),
    ensures good(w.next_uploads()), !w.next_uploads().dead ==> !w.dead && fewer(w.state, w.next_uploads().state),
{
    let r = w.region();
    phase_found(r, Phase::Waiting);
    phase_found(r, Phase::Uploading);
    fewer_same(w.state);
    if r.in_phase(Phase::Waiting) is Some && r.in_phase(Phase::Uploading) is None {
        let i = r.in_phase(Phase::Waiting)->0;
        assert(phase_fits(r, i, Phase::Uploading)) by {
            assert forall|k: int| #[trigger] r.held(k)
                implies (r.cuts[k].number < r.cuts[i].number ==> older(r.cuts[k].phase, Phase::Uploading))
                    && (r.cuts[i].number < r.cuts[k].number ==> older(Phase::Uploading, r.cuts[k].phase)) by {
                assert(r.entries_right(k, i));
            }
        }
        step_phase(w, i, Phase::Uploading);
    }
}

/// A cut is given up, whichever it is.
pub(crate) proof fn given_up_keeps(w: World, i: int, heir: Heir)
    requires good(w), !w.dead, may_give(w.region(), i, heir),
    ensures
        good(w.give_up(i, heir)),
        !w.give_up(i, heir).dead ==> fewer(w.state, w.give_up(i, heir).state) && !w.give(i, heir).dead
            && !w.give(i, heir).next_uploads().dead && w.give(i, heir).next_uploads().state.cache == w.state.cache,
{
    let (w1, w2) = (w.give(i, heir), w.give(i, heir).next_uploads());
    step_give(w, i, heir);
    now_uploads(w1);
    step_free(w2, w.state.cache);
    if !w.give_up(i, heir).dead {
        fewer_after(w.state, w1.state, w2.state);
        fewer_after(w.state, w2.state, w.give_up(i, heir).state);
    }
}

proof fn give_policy(w: World, donor: int, heir: Heir)
    ensures w.give(donor, heir).state.cache == w.state.cache,
{
}

proof fn free_policy(w: World, told: bool)
    ensures w.free_unneeded(told).state.cache == w.state.cache,
{
}

proof fn flushed_policy(w: World, i: int, told: bool)
    ensures w.flushed(i, told).state.cache == w.state.cache,
{
    hide(World::give);
    hide(World::free_unneeded);
    if let Some(waiting) = w.region().in_phase(Phase::Waiting) {
        let w1 = w.give(waiting, Heir::Cut(i));
        give_policy(w, waiting, Heir::Cut(i));
        free_policy(w1.store(w1.region().with_phase(i, Phase::Waiting)), told);
    }
}

/// The rest of `settle`.
pub(crate) proof fn rest_settled(w: World)
    requires good(w),
    ensures good(w.settle_rest()), !w.settle_rest().dead ==> !w.dead && tidy(w.settle_rest().state),
{
    hide(World::flushed);
    hide(World::let_go);
    hide(World::free_unneeded);
    hide(World::next_uploads);
    hide(tidy);
    hide(good);
    let flushing = w.region().in_phase(Phase::Flushing);
    let w1 = match flushing { Some(i) => w.flushed(i, w.state.cache), None => w };
    if flushing is Some { flushed_keeps(w, flushing->0, w.state.cache); }
    now_uploads(w1);
    if flushing is Some { flushed_policy(w, flushing->0, w.state.cache); }
    assert(w1.next_uploads().state.cache == w1.state.cache) by { reveal(World::next_uploads); }
    let w2 = w1.next_uploads();
    all_let_go(w2);
    let w3 = w2.let_go(0).let_go(1).let_go(2).let_go(3);
    step_free(w3, w.state.cache);
    step_holes(w3.free_unneeded(w.state.cache));
}

/// `let_go` of every map: a start does not know which ones a death left
/// unclean.
pub(crate) proof fn all_let_go(w: World)
    requires good(w),
    ensures ({
        let w2 = w.let_go(0).let_go(1).let_go(2).let_go(3);
        good(w2) && w2.state.cache == w.state.cache && (!w2.dead ==> !w.dead && tidy(w2.state) && kept(w.state, w2.state)
            && w2.region() == (Region { maps: w2.region().maps, ..w.region() }))
    }),
{
    let a = w.let_go(0);
    let b = a.let_go(1);
    let c = b.let_go(2);
    let d = c.let_go(3);
    let_go_keeps(w, 0);
    let_go_keeps(a, 1);
    let_go_keeps(b, 2);
    let_go_keeps(c, 3);
    if !d.dead {
        assert forall|m: int| 0 <= m < map_count() && !#[trigger] d.region().named(m)
            implies d.state.clean(m) by {
            named_same(w.region(), a.region(), m);
            named_same(a.region(), b.region(), m);
            named_same(b.region(), c.region(), m);
            named_same(c.region(), d.region(), m);
            assert(m == 0 || m == 1 || m == 2 || m == 3);
            if m == 0 {
                assert(a.state.clean(0));
                assert(b.region().maps[0] == a.region().maps[0]);
                assert(b.state.clean(0));
            }
            if m <= 1 {
                assert(b.state.clean(m));
                assert(c.region().maps[m] == b.region().maps[m]);
                assert(c.state.clean(m));
            }
            if m <= 2 { assert(c.state.clean(m)); assert(d.region().maps[m] == c.region().maps[m]); }
        }
    }
}

// ---- the theorem ----

/// What holds at every moment.
pub open(crate) spec fn kept_right(m: Moment) -> bool {
    &&& m.state.rule()
    &&& if m.alive { calm(m.state) && tidy(m.state) } else { no_discards(m.state) }
}

pub(crate) proof fn next_keeps(m: Moment, event: Event)
    requires kept_right(m),
    ensures kept_right(next(m, event)),
{
    let begins = World { state: m.state, dead: false, steps: event.fate.steps, fate: event.fate };
    let w = if m.alive { begins.doing(event.op) } else { World::start(m.state, event.fate) };
    if m.alive { doing_keeps(begins, event.op); } else { settle_keeps(begins); }
    if w.dead || w.steps == 0 {
        settled_keeps(w);
        discards_keep(w.settled().state, w.died().discards);
    }
}

pub(crate) proof fn after_keeps(state: State, events: Seq<Event>)
    requires begun(state),
    ensures kept_right(after(state, events)),
    decreases events.len(),
{
    if events.len() == 0 {
        begun_right(state);
        rest_is_calm(state);
    } else {
        after_keeps(state, events.drop_last());
        next_keeps(after(state, events.drop_last()), events.last());
    }
}

/// **The theorem.** Whatever state it begins as, whatever happens in
/// whatever order, and wherever the process dies, in a start too: every
/// held cut reads as the volume was at its instant. And while a process
/// lives, no cut is half taken over between two operations: the chain's
/// exception is only what a death can leave.
pub proof fn held_cuts_always_read_right(state: State, events: Seq<Event>)
    requires begun(state),
    ensures
        after(state, events).state.held_cuts_read_right(),
        after(state, events).alive ==> after(state, events).state.at_rest(),
{
    let m = after(state, events);
    after_keeps(state, events);
    if m.alive { calm_rests(m.state); }
    rule_reads_right(m.state);
}

}
