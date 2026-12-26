//! A map is taken over (`finish`, `give`): this keeps the rule at every
//! store, and leaves no taking behind if the process lives.

#[cfg(verus_keep_ghost)]
use super::{model::*, rule::*, spec::*, stores::*};
use vstd::prelude::*;

verus! {

// ---- what holds while the process lives ----

/// Every map that nothing names is clean.
pub open(super) spec fn tidy(s: State) -> bool {
    forall|m: int| 0 <= m < map_count() && !#[trigger] s.region.named(m) ==> s.clean(m)
}

/// No entry is written and not counted.
pub open(super) spec fn counted(r: Region) -> bool {
    forall|i: int| 0 <= i < most_held() ==> (#[trigger] r.cuts[i]).number <= r.count
}

/// What is the same after an operation that only lets cuts go: which cuts
/// are held may be fewer.
pub open(super) spec fn kept(s: State, s2: State) -> bool {
    &&& s2.cache == s.cache && s2.files == s.files && s2.past == s.past
    &&& s2.region.count == s.region.count && s2.region.whole == s.region.whole
}

// ---- a taking is finished ----

/// `finish` may be called for `heir`: if it has two parts, the donor is
/// gone.
pub open(super) spec fn ready(r: Region, heir: Heir) -> bool {
    &&& heir matches Heir::Cut(h) ==> r.held(h)
    &&& r.also_of(heir) matches Some(a) ==> (heir is Open && a == r.open) || taken(r, heir, a)
}

/// The entries but for the names of `heir`'s maps.
pub open(super) spec fn same_but(r: Region, r2: Region, heir: Heir) -> bool {
    &&& r2.records == r.records && r2.holes == r.holes && r2.open_lo == r.open_lo
        && r2.cuts.len() == r.cuts.len()
    &&& heir is Cut ==> r2.open == r.open && r2.also == r.also
    &&& forall|i: int| 0 <= i < most_held() ==> {
        &&& heir != Heir::Cut(i) ==> #[trigger] r2.cuts[i] == r.cuts[i]
        &&& r2.cuts[i].number == r.cuts[i].number && r2.cuts[i].lo == r.cuts[i].lo
            && r2.cuts[i].phase == r.cuts[i].phase
    }
}

/// What `finish` leaves, if the process lives.
pub open(super) spec fn finished(w: World, w2: World, heir: Heir) -> bool {
    let r = w.region();
    let r2 = w2.region();
    &&& kept(w.state, w2.state) && same_but(r, r2, heir) && same_view(r, r2)
    &&& w2.state.noted_right() && r2.also_of(heir) is None
    &&& r.also_of(heir) is Some ==> no_taking(r2)
    &&& tidy(w.state) ==> tidy(w2.state)
    &&& heir is Cut ==> w2.state.discards[r2.open] == w.state.discards[r.open]
    &&& forall|b: int| #[trigger] w2.state.discards[r2.open].contains(b)
        ==> w.state.discards[r.open].contains(b) || !r.has(r.open, b)
}

/// All that the parts of a taking say is free is free.
pub(super) proof fn free_together(s: State, first: int, a: int, free: ISet<int>, b: int)
    requires s.free_in(first, Some(a), free, b),
    ensures s.discards[first].contains(b) || (s.discards[a].contains(b) && !s.region.has(first, b))
        ==> free.contains(b),
{
}

/// The moves of `finish`: the discards, then the blocks.
pub(super) proof fn moved_keeps(w: World, heir: Heir, a: int, small: int, large: int)
    requires
        w.state.rule(), !w.dead, taken(w.region(), heir, a), w.state.noted_right(),
        (small == a && large == w.region().first_of(heir))
            || (large == a && small == w.region().first_of(heir)),
    ensures ({
        let w2 = w.take_discards(w.region().first_of(heir), a, small, large).move_into(small, large);
        &&& w2.state.rule()
        &&& !w2.dead ==> {
            &&& w2.region() == w.region().moving(small, large, done()) && same_view(w.region(), w2.region())
            &&& kept(w.state, w2.state)
            &&& w2.state.clean(small) && w2.state.discards.len() == map_count()
            &&& forall|m: int| 0 <= m < map_count() && m != small && m != large ==>
                w2.state.discards[m] == w.state.discards[m]
                    && #[trigger] w2.region().maps[m] == w.region().maps[m]
            &&& forall|b: int| #[trigger] w2.state.discards[large].contains(b) ==>
                w.state.discards[w.region().first_of(heir)].contains(b)
                    || (w.state.discards[a].contains(b) && !w.region().has(w.region().first_of(heir), b))
        }
    }),
{
    let r = w.region();
    let first = r.first_of(heir);
    taken_facts(r, heir, a);
    let w1 = w.take_discards(first, a, small, large);
    discards_keep(w.state, w1.state.discards);
    move_keeps(w1.state, heir, a, small, large, done());
    move_keeps(w1.state, heir, a, small, large, w.fate.reached);
    let w2 = w1.move_into(small, large);
    if !w2.dead {
        assert(w2.region().maps[small] =~= ISet::<int>::empty());
    }
}

/// The larger part is named alone, by one store or by two.
pub(super) proof fn name_larger(w2: World, heir: Heir, a: int, small: int, large: int)
    requires
        w2.state.rule(), !w2.dead, taken(w2.region(), heir, a),
        w2.region().maps[small] == ISet::<int>::empty(),
        (small == a && large == w2.region().first_of(heir))
            || (large == a && small == w2.region().first_of(heir)),
    ensures ({
        let r2 = w2.region();
        let w3 = w2.set_first(heir, large);
        &&& w3.state.rule()
        &&& !w3.dead ==> {
            &&& same_view(r2, w3.region()) && w3.state == (State { region: w3.region(), ..w2.state })
            &&& w3.region() == match heir {
                Heir::Cut(h) => r2.with_cut(h, Cut { first: large, also: None, ..r2.cuts[h] }),
                Heir::Open => Region { open: large, also: None, ..r2 },
            }
        }
    }),
{
    let r2 = w2.region();
    let w3 = w2.set_first(heir, large);
    match heir {
        Heir::Cut(h) => { name_cut_keeps(w2.state, h, a, large); },
        Heir::Open => {
            if large == r2.open {
                unname_open_keeps(w2.state);
            } else {
                name_open_keeps(w2.state, a);
                let m = w2.store(Region { open: a, ..r2 });
                if !m.dead {
                    unname_open_keeps(m.state);
                    if !w3.dead { same_view_after(r2, m.region(), w3.region()); }
                }
            }
        },
    }
}

pub(super) proof fn finish_two(w: World, heir: Heir, a: int)
    requires w.state.rule(), !w.dead, taken(w.region(), heir, a), w.state.noted_right(),
    ensures w.finish(heir).state.rule(), !w.finish(heir).dead ==> finished(w, w.finish(heir), heir),
{
    let r = w.region();
    let first = r.first_of(heir);
    taken_facts(r, heir, a);
    let (small, large) = if (w.fate.first_is_larger)(w.steps) { (a, first) } else { (first, a) };
    moved_keeps(w, heir, a, small, large);
    let w2 = w.take_discards(first, a, small, large).move_into(small, large);
    let w3 = w2.set_first(heir, large);
    assert(w3 == w.finish(heir));
    if !w2.dead {
        let r2 = w2.region();
        assert(taken(r2, heir, a)) by {
            assert forall|i: int| #[trigger] r2.held(i) implies r2.cuts[i].first != a by {
                assert(r.held(i));
            }
        }
        name_larger(w2, heir, a, small, large);
        if !w3.dead {
            same_view_after(r, r2, w3.region());
            finished_right(w, w2, w3, heir, a, small, large);
        }
    }
}

/// What the names and the discards are once `large` is named alone.
pub(super) proof fn finished_right(w: World, w2: World, w3: World, heir: Heir, a: int, small: int, large: int)
    requires
        w.state.rule(), taken(w.region(), heir, a), w.state.noted_right(),
        (small == a && large == w.region().first_of(heir))
            || (large == a && small == w.region().first_of(heir)),
        w2.region() == w.region().moving(small, large, done()), kept(w.state, w2.state),
        w2.state.clean(small),
        w2.state.discards.len() == map_count(),
        forall|m: int| 0 <= m < map_count() && m != small && m != large ==>
            w2.state.discards[m] == w.state.discards[m]
                && #[trigger] w2.region().maps[m] == w.region().maps[m],
        forall|b: int| #[trigger] w2.state.discards[large].contains(b) ==>
            w.state.discards[w.region().first_of(heir)].contains(b)
                || (w.state.discards[a].contains(b) && !w.region().has(w.region().first_of(heir), b)),
        same_view(w.region(), w3.region()),
        w3.state == (State { region: w3.region(), ..w2.state }),
        w3.region() == match heir {
            Heir::Cut(h) => w2.region().with_cut(h, Cut { first: large, also: None, ..w2.region().cuts[h] }),
            Heir::Open => Region { open: large, also: None, ..w2.region() },
        },
    ensures finished(w, w3, heir),
{
    let r = w.region();
    let r3 = w3.region();
    let s = w.state;
    let s3 = w3.state;
    taken_facts(r, heir, a);
    let first = r.first_of(heir);
    assert(no_taking(r3)) by {
        assert forall|i: int| #[trigger] r3.held(i) implies r3.cuts[i].also is None by { assert(r.held(i)); }
    }
    assert forall|m: int| 0 <= m < map_count() && m != small && m != large
        implies #[trigger] s3.discards[m] == s.discards[m] by {
        assert(w2.region().maps[m] == r.maps[m]);
    }
    assert(s3.noted_right()) by {
        assert forall|b: int| #[trigger] s3.free_in(r3.open, r3.also, s3.past.free, b) by {
            assert(s.free_in(r.open, r.also, s.past.free, b));
            assert(heir is Open ==> r3.open == large);
            assert(w2.state.discards[large].contains(b) ==>
                s.discards[first].contains(b) || (s.discards[a].contains(b) && !r.has(first, b)));
        }
        assert forall|i: int, b: int| r3.held(i)
            implies #[trigger] s3.free_in(r3.cuts[i].first, r3.cuts[i].also, s3.instant(i).free, b) by {
            assert(r.held(i));
            assert(s.free_in(r.cuts[i].first, r.cuts[i].also, s.instant(i).free, b));
            assert(r.entry_right(i));
            assert(s3.instant(i) == s.instant(i));
            assert(w2.state.discards[large].contains(b) ==>
                s.discards[first].contains(b) || (s.discards[a].contains(b) && !r.has(first, b)));
        }
    }
    if tidy(s) {
        assert forall|m: int| 0 <= m < map_count() && !#[trigger] r3.named(m) implies s3.clean(m) by {
            if m != small {
                assert(m != large) by { if heir is Cut { assert(r3.held(heir->Cut_0)); } }
                if r.named(m) {
                    if r.open == m { assert(r3.open == m); }
                    if r.also == Some(m) { assert(heir is Open); }
                    let i = choose|i: int| #[trigger] r.held(i)
                        && (r.cuts[i].first == m || r.cuts[i].also == Some(m));
                    assert(r3.held(i));
                }
                assert(s.clean(m));
                assert(w2.region().maps[m] == r.maps[m]);
            }
        }
    }
}

pub(super) proof fn finish_keeps(w: World, heir: Heir)
    requires w.state.rule(), !w.dead ==> ready(w.region(), heir) && w.state.noted_right(),
    ensures
        w.finish(heir).state.rule(),
        w.dead || w.region().also_of(heir) is None ==> w.finish(heir) == w,
        !w.finish(heir).dead ==> !w.dead && finished(w, w.finish(heir), heir),
{
    let r = w.region();
    if !w.dead && r.also_of(heir) is Some {
        let a = r.also_of(heir)->0;
        if a == r.first_of(heir) {
            assert(heir is Cut ==> r.entry_right(heir->Cut_0));
            finish_same(w);
        } else {
            finish_two(w, heir, a);
        }
    }
}

/// A death came between the two stores that name the open map's larger
/// part.
pub(super) proof fn finish_same(w: World)
    requires w.state.rule(), !w.dead, w.region().also == Some(w.region().open), w.state.noted_right(),
    ensures w.finish(Heir::Open).state.rule(), !w.finish(Heir::Open).dead
        ==> finished(w, w.finish(Heir::Open), Heir::Open),
{
    let r = w.region();
    let w3 = w.finish(Heir::Open);
    unname_open_keeps(w.state);
    if !w3.dead {
        let r3 = w3.region();
        assert(no_taking(r3)) by {
            assert forall|i: int| #[trigger] r3.held(i) implies r3.cuts[i].also is None by {
                assert(r.held(i));
                assert(r.entry_right(i));
            }
        }
        assert(w3.state.noted_right()) by {
            assert forall|b: int| #[trigger] w3.state.free_in(r3.open, r3.also, w3.state.past.free, b) by {
                assert(w.state.free_in(r.open, r.also, w.state.past.free, b));
            }
            assert forall|i: int, b: int| r3.held(i)
                implies #[trigger] w3.state.free_in(r3.cuts[i].first, r3.cuts[i].also,
                    w3.state.instant(i).free, b) by {
                assert(r.held(i));
                assert(w.state.free_in(r.cuts[i].first, r.cuts[i].also, w.state.instant(i).free, b));
            }
        }
        if tidy(w.state) {
            assert forall|m: int| 0 <= m < map_count() && !#[trigger] r3.named(m)
                implies w3.state.clean(m) by {
                if r.named(m) && r.open != m {
                    let i = choose|i: int| #[trigger] r.held(i)
                        && (r.cuts[i].first == m || r.cuts[i].also == Some(m));
                    assert(r3.held(i));
                }
            }
        }
    }
}


// ---- a map is given ----

/// Who may give a map to whom: the cut before an heir to it, or the newest
/// cut to the open map. Or a death left a taking, which goes on.
pub open(super) spec fn may_give(r: Region, d: int, heir: Heir) -> bool {
    &&& r.held(d)
    &&& names(r, heir, d) || (no_taking(r) && match heir {
        Heir::Cut(h) => r.held(h) && r.next_to(d, h),
        Heir::Open => r.is_last(d),
    })
}

/// What `give` leaves, if the process lives.
pub open(super) spec fn given(w: World, w2: World, d: int, heir: Heir) -> bool {
    let r = w.region();
    let r2 = w2.region();
    &&& kept(w.state, w2.state) && r2.records == r.records && r2.holes == r.holes
    &&& w2.state.noted_right() && no_taking(r2)
    &&& tidy(w.state) ==> tidy(w2.state)
    &&& forall|i: int| 0 <= i < most_held() ==>
        (#[trigger] r2.cuts[i]).number == (if i == d { 0 } else { r.cuts[i].number })
            && r2.cuts[i].phase == r.cuts[i].phase
    &&& forall|i: int| #[trigger] r.held(i) && i != d && heir != Heir::Cut(i)
        ==> r2.cuts[i].lo == r.cuts[i].lo
    &&& forall|i: int, b: int| r.held(i) && i != d && heir != Heir::Cut(i)
        ==> #[trigger] r2.in_cut(i, b) == r.in_cut(i, b)
    &&& forall|b: int| #[trigger] r2.in_open(b) == (r.in_open(b) || (heir is Open && r.in_cut(d, b)))
    &&& forall|b: int| #[trigger] w2.state.discards[r2.open].contains(b)
        ==> w.state.discards[r.open].contains(b) || !r.has(r.open, b)
}

/// What the store that names the donor's map leaves.
pub open(super) spec fn donor_named(w: World, w1: World, d: int, heir: Heir) -> bool {
    let r = w.region();
    let r1 = w1.region();
    &&& kept(w.state, w1.state) && r1.records == r.records && r1.holes == r.holes
        && w1.state.discards == w.state.discards
    &&& r1.maps == r.maps && r1.open == r.open
    &&& w1.state.noted_right() && names(r1, heir, d)
    &&& forall|i: int| 0 <= i < most_held() ==> {
        &&& (#[trigger] r1.cuts[i]).number == r.cuts[i].number && r1.cuts[i].phase == r.cuts[i].phase
            && r1.cuts[i].first == r.cuts[i].first
        &&& heir != Heir::Cut(i) ==> r1.cuts[i] == r.cuts[i]
    }
    &&& heir is Cut ==> r1.also == r.also
}

pub(super) proof fn name_donor_keeps(w: World, d: int, heir: Heir)
    requires w.state.rule(), !w.dead, may_give(w.region(), d, heir), w.state.noted_right(),
    ensures
        w.name_donor(d, heir).state.rule(),
        !w.name_donor(d, heir).dead ==> donor_named(w, w.name_donor(d, heir), d, heir),
{
    let r = w.region();
    let s = w.state;
    assert(r.entry_right(d));
    if names(r, heir, d) {
        donor_facts(r, d, heir);
        assert(w.name_donor(d, heir) == w);
    } else {
        let lo = r.cuts[d].lo;
        let m = if heir is Open && r.only(d) { w.store(Region { open_lo: lo, ..r }) } else { w };
        open_lo_keeps(s, lo);
        let w1 = m.store(m.region().taking(heir, r.cuts[d].first, lo));
        assert(w1 == w.name_donor(d, heir));
        if !m.dead {
            let rm = m.region();
            assert(no_taking(rm)) by {
                assert forall|i: int| #[trigger] rm.held(i) implies rm.cuts[i].also is None by {
                    assert(r.held(i));
                }
            }
            assert(rm.held(d));
            match heir {
                Heir::Cut(h) => {
                    take_cut(m.state, d, h);
                    assert(s.cut_right(h, 0));
                    if !w1.dead { take_cut_noted(s, d, h); }
                },
                Heir::Open => {
                    assert(rm.is_last(d)) by {
                        assert forall|k: int| #[trigger] rm.held(k)
                            implies rm.cuts[k].number <= rm.cuts[d].number by {
                            assert(r.held(k));
                        }
                    }
                    assert(rm.only(d) ==> r.only(d)) by {
                        if rm.only(d) {
                            assert forall|k: int| #[trigger] r.held(k) implies k == d by {
                                assert(rm.held(k));
                            }
                        }
                    }
                    take_open(m.state, d);
                    if !w1.dead { take_open_noted(s, w1.state, d); }
                },
            }
        }
    }
}

/// A donor's discard stands for a block that its heir did not change, and
/// such a block was free at the heir's instant too.
pub(super) proof fn take_cut_noted(s: State, d: int, h: int)
    requires s.rule(), s.noted_right(), no_taking(s.region), s.region.held(d), s.region.held(h),
        s.region.next_to(d, h),
    ensures with_region(s,
        s.region.taking(Heir::Cut(h), s.region.cuts[d].first, s.region.cuts[d].lo)).noted_right(),
{
    let r = s.region;
    let r2 = r.taking(Heir::Cut(h), r.cuts[d].first, r.cuts[d].lo);
    let s2 = with_region(s, r2);
    assert forall|b: int| #[trigger] s2.free_in(r2.open, r2.also, s2.past.free, b) by {
        assert(s.free_in(r.open, r.also, s.past.free, b));
    }
    assert forall|i: int, b: int| r2.held(i)
        implies #[trigger] s2.free_in(r2.cuts[i].first, r2.cuts[i].also, s2.instant(i).free, b) by {
        assert(r.held(i));
        assert(s.free_in(r.cuts[i].first, r.cuts[i].also, s.instant(i).free, b));
        if i == h {
            assert(s.free_in(r.cuts[d].first, r.cuts[d].also, s.instant(d).free, b));
            assert(s.cut_right(h, b));
            assert(r.entries_right(d, h) && r.entry_right(d));
            assert(s.past.at.dom().contains(r.cuts[d].number));
        }
    }
}

pub(super) proof fn take_open_noted(s: State, s2: State, d: int)
    requires
        s.rule(), s.noted_right(), no_taking(s.region), s.region.held(d), s.region.is_last(d),
        s2.region.cuts == s.region.cuts, s2.region.count == s.region.count, s2.region.maps == s.region.maps,
        s2.region.open == s.region.open,
        s2.region.also == Some(s.region.cuts[d].first), s2.discards == s.discards, s2.past == s.past,
    ensures s2.noted_right(),
{
    let r = s.region;
    let r2 = s2.region;
    assert forall|b: int| #[trigger] s2.free_in(r2.open, r2.also, s2.past.free, b) by {
        assert(s.free_in(r.open, r.also, s.past.free, b));
        assert(s.free_in(r.cuts[d].first, r.cuts[d].also, s.instant(d).free, b));
        assert(s.open_right(b));
        assert(r.entry_right(d));
        assert(s.past.at.dom().contains(r.cuts[d].number));
        assert(s.past.released <= r.cuts[d].lo);
        assert(s.recent(r.cuts[d].number));
    }
    assert forall|i: int, b: int| r2.held(i)
        implies #[trigger] s2.free_in(r2.cuts[i].first, r2.cuts[i].also, s2.instant(i).free, b) by {
        assert(r.held(i));
        assert(s.free_in(r.cuts[i].first, r.cuts[i].also, s.instant(i).free, b));
    }
}

/// The donor is gone.
pub(super) proof fn donor_gone(s: State, d: int, heir: Heir)
    requires s.rule(), s.noted_right(), names(s.region, heir, d),
    ensures ({
        let s2 = with_region(s, s.region.without_cut(d));
        s2.rule() && s2.noted_right() && ready(s2.region, heir) && s2.region.also_of(heir) is Some
            && (tidy(s) ==> tidy(s2))
    }),
{
    let r = s.region;
    let r2 = r.without_cut(d);
    let s2 = with_region(s, r2);
    drop_donor(s, d, heir);
    donor_facts(r, d, heir);
    assert(r.entry_right(d));
    let a = r.cuts[d].first;
    assert(taken(r2, heir, a)) by {
        assert forall|i: int| #[trigger] r2.held(i) implies r2.cuts[i].first != a by { assert(r.held(i)); }
        if heir is Cut { assert(r2.held(heir->Cut_0)); }
    }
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
            if r.named(m) && r.open != m && r.also != Some(m) {
                let i = choose|i: int| #[trigger] r.held(i)
                    && (r.cuts[i].first == m || r.cuts[i].also == Some(m));
                if i == d {
                    if heir is Cut { assert(r2.held(heir->Cut_0)); }
                } else {
                    assert(r2.held(i));
                }
            }
        }
    }
}

/// A dead process does nothing.
pub(super) proof fn give_dead(w: World, d: int, heir: Heir)
    requires w.dead,
    ensures w.give(d, heir) == w,
{
    assert(forall|heir: Heir| #[trigger] w.finish(heir) == w);
}

pub(super) proof fn give_keeps(w: World, d: int, heir: Heir)
    requires w.state.rule(), !w.dead ==> may_give(w.region(), d, heir) && w.state.noted_right(),
    ensures
        w.give(d, heir).state.rule(),
        w.dead ==> w.give(d, heir) == w,
        !w.give(d, heir).dead ==> !w.dead && given(w, w.give(d, heir), d, heir),
{
    hide(World::finish);
    hide(World::name_donor);
    hide(State::rule);
    hide(State::noted_right);
    hide(given);
    hide(finished);
    hide(tidy);
    hide(may_give);
    if w.dead {
        give_dead(w, d, heir);
    } else {
        name_donor_keeps(w, d, heir);
        let w1 = w.name_donor(d, heir);
        let w2 = w1.store(w1.region().without_cut(d));
        let w3 = w2.finish(heir);
        if w1.dead {
            assert(w2 == w1);
            finish_keeps(w2, heir);
        } else {
            donor_gone(w1.state, d, heir);
            finish_keeps(w2, heir);
            if !w3.dead {
                right_length(w1.state);
                give_done(w, w1, w2, w3, d, heir);
            }
        }
    }
}

proof fn right_length(s: State)
    requires s.rule(),
    ensures s.region.cuts.len() == most_held(),
{
}

pub(super) proof fn give_done(w: World, w1: World, w2: World, w3: World, d: int, heir: Heir)
    requires
        w.state.rule(), may_give(w.region(), d, heir), donor_named(w, w1, d, heir),
        w2.state == with_region(w1.state, w1.region().without_cut(d)), finished(w2, w3, heir),
        w2.region().also_of(heir) is Some,
        tidy(w1.state) ==> tidy(w2.state), w1.region().cuts.len() == most_held(),
    ensures given(w, w3, d, heir),
{
    let r = w.region();
    let r1 = w1.region();
    let r2 = w2.region();
    let r3 = w3.region();
    assert(r.entry_right(d));
    if names(r, heir, d) { donor_facts(r, d, heir); }
    assert forall|i: int| 0 <= i < most_held() implies
        (#[trigger] r3.cuts[i]).number == (if i == d { 0 } else { r.cuts[i].number })
            && r3.cuts[i].phase == r.cuts[i].phase by {
        assert(r2.cuts[i].number == (if i == d { 0 } else { r1.cuts[i].number }));
    }
    assert forall|i: int| #[trigger] r.held(i) && i != d && heir != Heir::Cut(i)
        implies r3.cuts[i].lo == r.cuts[i].lo by {
        assert(r2.cuts[i] == r1.cuts[i]);
    }
    assert forall|i: int, b: int| r.held(i) && i != d && heir != Heir::Cut(i)
        implies #[trigger] r3.in_cut(i, b) == r.in_cut(i, b) by {
        assert(r2.cuts[i] == r.cuts[i]);
        assert(r2.held(i));
        assert(r3.in_cut(i, b) == r2.in_cut(i, b));
    }
    assert forall|b: int| #[trigger] r3.in_open(b) == (r.in_open(b) || (heir is Open && r.in_cut(d, b))) by {
        assert(r3.in_open(b) == r2.in_open(b));
        assert(r.cuts[d].also is None);
    }
    if tidy(w.state) {
        assert forall|m: int| 0 <= m < map_count() && !#[trigger] r1.named(m) implies w1.state.clean(m) by {
            if r.named(m) && r.open != m && r.also != Some(m) {
                let i = choose|i: int| #[trigger] r.held(i)
                    && (r.cuts[i].first == m || r.cuts[i].also == Some(m));
                assert(r1.held(i));
                if heir == Heir::Cut(i) {
                    assert(names(r, heir, d) ==> r.cuts[i].also == Some(r.cuts[d].first));
                }
            }
        }
    }
}

}
