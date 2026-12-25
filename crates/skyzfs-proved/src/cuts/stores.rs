//! Each store of the model keeps the rule (`rule.rs`), and the rule gives
//! the theorem at once.

#[cfg(verus_keep_ghost)]
use super::{model::*, rule::*, spec::*};
use vstd::prelude::*;

verus! {

pub open(super) spec fn no_discards(s: State) -> bool {
    s.discards.len() == map_count() && forall|m: int| 0 <= m < map_count()
        ==> #[trigger] s.discards[m] == ISet::<int>::empty()
}

/// The answers of one cut for one block.
pub(super) proof fn answer_right(s: State, i: int, b: int, a: Answer)
    requires s.rule(), s.rest() && s.noted_right() || no_discards(s), s.region.held(i), s.answers(i, b, a),
    ensures s.right(i, b, a),
{
    let r = s.region;
    assert(s.cut_right(i, b));
    assert(r.entry_right(i));
    if s.discarded_in(i, b) {
        if s.noted_right() {
            assert(s.free_in(r.cuts[i].first, r.cuts[i].also, s.instant(i).free, b));
        }
    } else if s.reads(i, b) {
        assert(s.carries(i, b));
        if !r.after(i, b) || !r.covered(i, b) {
            if r.after_by_another(i, b) {
                assert(r.after(i, b)) by {
                    if !r.in_open(b) {
                        let j = choose|j: int| #[trigger] r.held(j) && r.cuts[j].number > r.cuts[i].number
                            && (r.has(r.cuts[j].first, b) || r.changed_by(i, r.cuts[j].also, b));
                        assert(r.in_cut(j, b));
                    }
                }
            }
        } else {
            let k = a->Copy_0;
            assert(s.record_right(k, i));
        }
    }
}

/// The rule, with the discards that are noted right, gives the theorem.
pub(super) proof fn rule_reads_right(s: State)
    requires s.rule(), s.rest() && s.noted_right() || no_discards(s),
    ensures s.held_cuts_read_right(),
{
    let r = s.region;
    assert forall|i: int, j: int| #[trigger] r.held(i) && #[trigger] r.held(j) && i != j
        implies r.cuts[i].number != r.cuts[j].number by {
        assert(r.entries_right(i, j));
    }
    assert forall|i: int, j: int| #[trigger] r.held(i) && #[trigger] s.is_before(j, i) implies
        r.cuts[i].lo == if s.takes(i, j) { r.cuts[j].lo } else { r.cuts[j].number } by {
        assert(r.entries_right(j, i));
        assert(r.next_to(j, i));
    }
    assert forall|i: int| #[trigger] r.held(i) && (forall|j: int| !#[trigger] s.is_before(j, i))
        implies r.cuts[i].lo == s.past.released by {
        lemma_before(s, i);
        assert(r.is_oldest(i));
    }
    assert forall|i: int, b: int, a: Answer| #[trigger] r.held(i) && #[trigger] s.answers(i, b, a)
        implies s.right(i, b, a) by {
        answer_right(s, i, b, a);
    }
}

/// A held cut is the oldest, or there is one before it.
pub(super) proof fn lemma_before(s: State, i: int)
    requires s.region.held(i), forall|j: int| !#[trigger] s.is_before(j, i),
    ensures s.region.is_oldest(i),
{
    let r = s.region;
    if !r.is_oldest(i) {
        let p = |j: int| r.cuts[j].number < r.cuts[i].number;
        lemma_newest(r, p);
        let k = choose|k: int| #[trigger] r.held(k) && r.cuts[k].number < r.cuts[i].number;
        assert(p(k));
        assert(s.is_before(r.newest(p)->0, i));
    }
}

/// `newest` finds one if there is one.
pub(super) proof fn lemma_newest(r: Region, p: spec_fn(int) -> bool)
    ensures
        match r.newest(p) {
            Some(i) => r.is_newest(p, i),
            None => forall|i: int| #[trigger] r.held(i) ==> !p(i),
        },
{
    if r.newest(p) is None {
        assert forall|i: int| #[trigger] r.held(i) implies !p(i) by {
            if p(i) {
                assert(i == 0 || i == 1 || i == 2);
                let q0 = r.held(0) && p(0);
                let q1 = r.held(1) && p(1);
                let q2 = r.held(2) && p(2);
                assert(!r.is_newest(p, 0) && !r.is_newest(p, 1) && !r.is_newest(p, 2));
                if q0 && (!q1 || r.cuts[1].number <= r.cuts[0].number)
                    && (!q2 || r.cuts[2].number <= r.cuts[0].number) {
                    assert(r.is_newest(p, 0));
                }
                else if q1 && (!q0 || r.cuts[0].number <= r.cuts[1].number)
                    && (!q2 || r.cuts[2].number <= r.cuts[1].number) { assert(r.is_newest(p, 1)); }
                else { assert(r.is_newest(p, 2)); }
            }
        }
    }
}

// ---- a store that changes no answer ----

/// Two regions in which the same cuts are held, with the same maps, and the
/// same maps say what changed after them.
pub open(super) spec fn same_view(r: Region, r2: Region) -> bool {
    &&& r2.count == r.count && r2.whole == r.whole && r2.records == r.records && r2.holes == r.holes
    &&& forall|i: int| #[trigger] r2.held(i) == r.held(i)
    &&& forall|i: int| #[trigger] r.held(i) ==> r2.cuts[i].number == r.cuts[i].number
        && r2.cuts[i].lo == r.cuts[i].lo
    &&& forall|i: int, b: int| r.held(i) ==> #[trigger] r2.in_cut(i, b) == r.in_cut(i, b)
    &&& forall|b: int| #[trigger] r2.in_open(b) == r.in_open(b)
    &&& forall|i: int, b: int| r.held(i) ==> #[trigger] r2.after_by_another(i, b) == r.after_by_another(i, b)
    &&& r.none_held() ==> r2.open_lo == r.open_lo
}

pub open(super) spec fn with_region(s: State, r: Region) -> State {
    State { region: r, ..s }
}

pub(super) proof fn same_view_keeps(s: State, s2: State)
    requires
        s.rule(), same_view(s.region, s2.region), s2.region.shape(),
        s2.cache == s.cache, s2.files == s.files, s2.past == s.past,
    ensures s2.rule(),
{
    let r = s.region;
    let r2 = s2.region;
    assert forall|i: int| #[trigger] r2.held(i) && r2.is_oldest(i)
        implies r2.cuts[i].lo == s2.past.released by {
        assert(r.held(i));
        assert(r.is_oldest(i)) by {
            assert forall|j: int| #[trigger] r.held(j) implies r.cuts[i].number <= r.cuts[j].number by {
                assert(r2.held(j));
            }
        }
    }
    assert(r2.none_held() ==> r.none_held()) by {
        if r2.none_held() { assert forall|i: int| !#[trigger] r.held(i) by { assert(!r2.held(i)); } }
    }
    assert(s2.past_right()) by {
        assert forall|i: int| #[trigger] r2.held(i) implies s2.past.released <= r2.cuts[i].lo by {
            assert(r.held(i));
        }
    }
    assert forall|i: int, b: int| #[trigger] s2.cut_right(i, b) by {
        assert(s.cut_right(i, b));
        if r2.held(i) {
            assert(r.held(i));
            assert(r2.in_cut(i, b) == r.in_cut(i, b));
            assert(r2.after_by_another(i, b) == r.after_by_another(i, b));
            assert(r2.covered(i, b) == r.covered(i, b)) by {
                assert forall|k: int| #[trigger] r2.records_for(k, b, r2.cuts[i].number) == r.records_for(k,
                    b, r.cuts[i].number) by {}
                if r.covered(i, b) {
                    let k = choose|k: int| #[trigger] r.records_for(k, b, r.cuts[i].number);
                    assert(r2.records_for(k, b, r2.cuts[i].number));
                }
            }
            assert(s2.carries(i, b) ==> s.carries(i, b)) by {
                if s2.carries(i, b) {
                    let k = choose|k: int| #[trigger] r2.held(k) && r2.cuts[k].number <= r2.cuts[i].number
                        && s2.reads(k, b);
                    assert(r.held(k));
                    assert(r2.in_cut(k, b) == r.in_cut(k, b));
                    assert(s.reads(k, b));
                }
            }
        }
    }
    assert forall|b: int| #[trigger] s2.open_right(b) by {
        assert(s.open_right(b));
        assert(r2.in_open(b) == r.in_open(b));
        assert forall|m: nat| #[trigger] s2.past.at.dom().contains(m) && s2.recent(m) implies s.recent(m) by {
            assert forall|i: int| #[trigger] r.held(i) implies r.cuts[i].number <= m by {
                assert(r2.held(i));
            }
        }
    }
    assert forall|k: int, i: int| #[trigger] s2.record_right(k, i) by {
        assert(s.record_right(k, i));
        if r2.held(i) {
            assert(r.held(i));
            let b = r.records[k].block->0;
            assert(r2.after_by_another(i, b) == r.after_by_another(i, b));
        }
    }
    assert forall|k: int, i: int, j: int| #[trigger] s2.record_begins(k, i, j) by {
        assert(s.record_begins(k, i, j));
        let record = r.records[k];
        if 0 <= k < r.records.len() && record.block is Some && r2.held(i) && r2.held(j)
            && r2.cuts[i].number < record.lo <= r2.cuts[j].number < record.hi {
            assert(r.held(i) && r.held(j));
            let m = choose|m: int| #[trigger] r.held(m) && record.lo <= r.cuts[m].number <= r.cuts[j].number
                && r.in_cut(m, record.block->0);
            assert(r2.held(m) && r2.in_cut(m, record.block->0));
        }
    }
}


// ---- a map is taken over ----

/// No cut and no open map is taking one over.
pub open(super) spec fn no_taking(r: Region) -> bool {
    r.also == None::<int> && forall|i: int| #[trigger] r.held(i) ==> r.cuts[i].also == None::<int>
}

/// The entry before `i`, or none if `i` is the oldest.
pub(super) proof fn before_or_oldest(r: Region, i: int) -> (p: Option<int>)
    requires r.held(i), r.shape(),
    ensures match p {
        Some(p) => r.held(p) && r.next_to(p, i) && p != i,
        None => r.is_oldest(i),
    },
{
    let p = |j: int| r.cuts[j].number < r.cuts[i].number;
    lemma_newest(r, p);
    match r.newest(p) {
        Some(k) => {
            assert forall|j: int| #[trigger] r.held(j) implies r.cuts[j].number <= r.cuts[k].number
                || r.cuts[i].number <= r.cuts[j].number by {
                if p(j) {}
            }
            Some(k)
        },
        None => None,
    }
}

/// The store that makes `h` the heir of the cut before it.
pub(super) proof fn take_cut(s: State, d: int, h: int)
    requires s.rule(), no_taking(s.region), s.region.held(d), s.region.held(h), s.region.next_to(d, h),
    ensures with_region(s, s.region.taking(Heir::Cut(h), s.region.cuts[d].first, s.region.cuts[d].lo)).rule(),
{
    let r = s.region;
    let r2 = r.taking(Heir::Cut(h), r.cuts[d].first, r.cuts[d].lo);
    let s2 = with_region(s, r2);
    assert(r.entries_right(d, h) && r.entry_right(d) && r.entry_right(h));
    assert(r2.cuts[h].lo == r.cuts[d].lo);
    assert forall|i: int| #[trigger] r2.held(i) == r.held(i) by {}
    assert forall|i: int| 0 <= i < most_held() && i != h implies r2.cuts[i] == r.cuts[i] by {}
    assert(r2.shape()) by {
        assert forall|i: int| #[trigger] r2.entry_right(i) by {
            assert(r.entry_right(i));
            assert(r.entries_right(i, d));
        }
        assert forall|i: int, j: int| #[trigger] r2.entries_right(i, j) by {
            assert(r.entries_right(i, j) && r.entries_right(j, i));
            assert(r.entries_right(i, d) && r.entries_right(d, i));
            assert(r2.next_to(i, j) == r.next_to(i, j)) by {
                if r2.next_to(i, j) {
                    assert forall|k: int| #[trigger] r.held(k) implies r.cuts[k].number <= r.cuts[i].number
                        || r.cuts[j].number <= r.cuts[k].number by {
                        assert(r2.held(k));
                    }
                }
                if r.next_to(i, j) {
                    assert forall|k: int| #[trigger] r2.held(k) implies r2.cuts[k].number <= r2.cuts[i].number
                        || r2.cuts[j].number <= r2.cuts[k].number by {
                        assert(r.held(k));
                    }
                }
            }
        }
    }
    recent_same(s, s2);
    assert(s2.past_right()) by {
        assert forall|i: int| #[trigger] r2.held(i) && r2.is_oldest(i)
            implies r2.cuts[i].lo == s2.past.released by {
            assert(r.held(i));
            assert(r.is_oldest(i)) by {
                assert forall|j: int| #[trigger] r.held(j) implies r.cuts[i].number <= r.cuts[j].number by {
                    assert(r2.held(j));
                }
            }
            assert(i != h) by { assert(r2.held(d)); }
        }
        assert forall|i: int| #[trigger] r2.held(i) implies s2.past.released <= r2.cuts[i].lo by {
            assert(r.held(i));
        }
    }
    assert forall|i: int, b: int| r.held(i)
        implies #[trigger] r2.after_by_another(i, b) == r.after_by_another(i, b) by {
        after_with_cut(r, r2, h, d, i, b);
    }
    assert forall|i: int, b: int| #[trigger] s2.cut_right(i, b) by {
        assert(s.cut_right(i, b) && s.cut_right(d, b));
        if r2.held(i) {
            assert(r.held(i));
            assert(r2.after_by_another(i, b) == r.after_by_another(i, b));
            covered_same(r, r2, i, b);
            if s2.carries(i, b) && !s.carries(i, b) {
                let k = choose|k: int| #[trigger] r2.held(k) && r2.cuts[k].number <= r2.cuts[i].number
                    && s2.reads(k, b);
                assert(r.held(k));
                if k == h { assert(s.reads(d, b) || s.reads(h, b)); } else { assert(s.reads(k, b)); }
                assert(false);
            }
            if i == h {
                assert(s.past.at.dom().contains(r.cuts[d].number));
                assert(s.unchanged(h, b) ==> (s.instant(d).content)(b) == (s.instant(h).content)(b));
            }
        }
    }
    assert forall|b: int| #[trigger] s2.open_right(b) by {
        assert(s.open_right(b));
        assert(r2.in_open(b) == r.in_open(b));
        assert(!r2.none_held()) by { assert(r2.held(h)); }
    }
    records_same(s, s2);
}

/// `h` names one more map, that of `d`: no other cut sees a difference.
pub(super) proof fn after_with_cut(r: Region, r2: Region, h: int, d: int, i: int, b: int)
    requires
        r.shape(), no_taking(r), r.held(d), r.held(h), r.next_to(d, h), r.held(i),
        r2 == r.taking(Heir::Cut(h), r.cuts[d].first, r.cuts[d].lo),
    ensures r2.after_by_another(i, b) == r.after_by_another(i, b),
{
    assert(r.entries_right(d, h) && r.entries_right(i, d) && r.entries_right(i, h));
    if r.after_by_another(i, b) && !r.has(r.open, b) {
        let j = choose|j: int| #[trigger] r.held(j) && r.cuts[j].number > r.cuts[i].number
            && (r.has(r.cuts[j].first, b) || r.changed_by(i, r.cuts[j].also, b));
        assert(r2.held(j) && r2.has(r2.cuts[j].first, b));
    }
    if r2.after_by_another(i, b) && !r2.has(r2.open, b) {
        let j = choose|j: int| #[trigger] r2.held(j) && r2.cuts[j].number > r2.cuts[i].number
            && (r2.has(r2.cuts[j].first, b) || r2.changed_by(i, r2.cuts[j].also, b));
        assert(r.held(j));
        if j == h && !r.has(r.cuts[h].first, b) {
            assert(r.has(r.cuts[d].first, b) && i != d);
            assert(r.cuts[d].number > r.cuts[i].number);
        }
    }
}

/// `covered` is about the records and the cut's number alone.
pub(super) proof fn covered_same(r: Region, r2: Region, i: int, b: int)
    requires r2.records == r.records, r2.cuts[i].number == r.cuts[i].number,
    ensures r2.covered(i, b) == r.covered(i, b),
{
    assert forall|k: int| #[trigger] r2.records_for(k, b, r2.cuts[i].number) == r.records_for(k, b,
        r.cuts[i].number) by {}
    if r.covered(i, b) {
        let k = choose|k: int| #[trigger] r.records_for(k, b, r.cuts[i].number);
        assert(r2.records_for(k, b, r2.cuts[i].number));
    }
}

/// The same instants are recent while the same cuts are held.
pub(super) proof fn recent_same(s: State, s2: State)
    requires
        s2.past.released == s.past.released, s2.region.count == s.region.count,
        forall|i: int| #[trigger] s2.region.held(i) == s.region.held(i),
        forall|i: int| #[trigger] s.region.held(i) ==> s2.region.cuts[i].number == s.region.cuts[i].number,
    ensures forall|m: nat| #[trigger] s2.recent(m) == s.recent(m),
        s2.region.none_held() == s.region.none_held(),
{
    assert forall|m: nat| #[trigger] s2.recent(m) == s.recent(m) by {
        if s2.recent(m) {
            assert forall|i: int| #[trigger] s.region.held(i) implies s.region.cuts[i].number <= m by {
                assert(s2.region.held(i));
            }
        }
        if s.recent(m) {
            assert forall|i: int| #[trigger] s2.region.held(i) implies s2.region.cuts[i].number <= m by {
                assert(s.region.held(i));
            }
        }
    }
    if s2.region.none_held() {
        assert forall|i: int| !#[trigger] s.region.held(i) by { assert(!s2.region.held(i)); }
    }
    if s.region.none_held() {
        assert forall|i: int| !#[trigger] s2.region.held(i) by { assert(!s.region.held(i)); }
    }
}

/// The records are right while the same cuts are held and no map loses a
/// block.
pub(super) proof fn records_same(s: State, s2: State)
    requires
        s.rule(), s2.region.records == s.region.records, s2.files.copies == s.files.copies,
        s2.past.at == s.past.at,
        forall|i: int| #[trigger] s2.region.held(i) == s.region.held(i),
        forall|i: int| #[trigger] s.region.held(i) ==> s2.region.cuts[i].number == s.region.cuts[i].number,
        forall|i: int, b: int| s.region.held(i) && s.region.in_cut(i, b)
            ==> #[trigger] s2.region.in_cut(i, b),
        forall|i: int, b: int| s.region.held(i) && s.region.after_by_another(i, b)
            ==> #[trigger] s2.region.after_by_another(i, b),
    ensures
        forall|k: int, i: int| #[trigger] s2.record_right(k, i),
        forall|k: int, i: int, j: int| #[trigger] s2.record_begins(k, i, j),
{
    let r = s.region;
    let r2 = s2.region;
    assert forall|k: int, i: int| #[trigger] s2.record_right(k, i) by {
        assert(s.record_right(k, i));
        if r2.held(i) {
            assert(r.held(i));
            let b = r.records[k].block->0;
            assert(r.after_by_another(i, b) ==> r2.after_by_another(i, b));
        }
    }
    assert forall|k: int, i: int, j: int| #[trigger] s2.record_begins(k, i, j) by {
        assert(s.record_begins(k, i, j));
        let record = r.records[k];
        if 0 <= k < r.records.len() && record.block is Some && r2.held(i) && r2.held(j)
            && r2.cuts[i].number < record.lo <= r2.cuts[j].number < record.hi {
            assert(r.held(i) && r.held(j));
            let m = choose|m: int| #[trigger] r.held(m) && record.lo <= r.cuts[m].number <= r.cuts[j].number
                && r.in_cut(m, record.block->0);
            assert(r2.held(m) && r2.in_cut(m, record.block->0));
        }
    }
}

/// The store that makes the open map the heir of the newest cut.
pub(super) proof fn take_open(s: State, d: int)
    requires
        s.rule(), no_taking(s.region), s.region.held(d), s.region.is_last(d),
        s.region.only(d) ==> s.region.open_lo == s.region.cuts[d].lo,
    ensures with_region(s, s.region.taking(Heir::Open, s.region.cuts[d].first, s.region.cuts[d].lo)).rule(),
{
    let r = s.region;
    let r2 = r.taking(Heir::Open, r.cuts[d].first, r.cuts[d].lo);
    let s2 = with_region(s, r2);
    assert forall|i: int| #[trigger] r2.held(i) == r.held(i) by {}
    assert(r2.shape()) by {
        assert forall|j: int| #[trigger] r2.held(j) && r2.also == Some(r2.cuts[j].first) implies
            r2.is_last(j) && (r2.only(j) ==> r2.open_lo == r2.cuts[j].lo) by {
            assert(r.entries_right(j, d));
            assert(j == d);
            assert forall|k: int| #[trigger] r2.held(k) implies r2.cuts[k].number <= r2.cuts[d].number by {
                assert(r.held(k));
            }
            if r2.only(d) {
                assert forall|k: int| #[trigger] r.held(k) implies k == d by { assert(r2.held(k)); }
            }
        }
        assert forall|i: int| #[trigger] r2.entry_right(i) by {
            assert(r.entry_right(i));
            assert(r.held(i) ==> r.cuts[i].also is None);
        }
        assert(r.entry_right(d));
        assert forall|i: int, j: int| #[trigger] r2.entries_right(i, j) by {
            assert(r.entries_right(i, j));
            if r.held(i) && r.held(j) { next_to_same(r, r2, i, j); }
        }
    }
    assert forall|i: int, b: int| r.held(i)
        implies #[trigger] r2.after_by_another(i, b) == r.after_by_another(i, b) by {
        assert(r.entries_right(i, d));
        if r.after_by_another(i, b) && !r.has(r.open, b) {
            let j = choose|j: int| #[trigger] r.held(j) && r.cuts[j].number > r.cuts[i].number
                && (r.has(r.cuts[j].first, b) || r.changed_by(i, r.cuts[j].also, b));
            assert(r2.held(j) && r2.has(r2.cuts[j].first, b));
        }
        if r2.after_by_another(i, b) && !r2.has(r2.open, b) {
            if r2.changed_by(i, r2.also, b) {
                assert(r.held(d) && r.cuts[d].number > r.cuts[i].number && r.has(r.cuts[d].first, b));
            } else {
                let j = choose|j: int| #[trigger] r2.held(j) && r2.cuts[j].number > r2.cuts[i].number
                    && (r2.has(r2.cuts[j].first, b) || r2.changed_by(i, r2.cuts[j].also, b));
                assert(r.held(j) && r.has(r.cuts[j].first, b));
            }
        }
    }
    cuts_same(s, s2);
    recent_same(s, s2);
    assert forall|b: int| #[trigger] s2.open_right(b) by { assert(s.open_right(b)); }
    records_same(s, s2);
    past_same(s, s2);
}

pub(super) proof fn next_to_same(r: Region, r2: Region, i: int, j: int)
    requires
        forall|i: int| #[trigger] r2.held(i) == r.held(i),
        forall|i: int| #[trigger] r.held(i) ==> r2.cuts[i].number == r.cuts[i].number,
        r.held(i), r.held(j),
    ensures r2.next_to(i, j) == r.next_to(i, j),
{
    if r2.next_to(i, j) {
        assert forall|k: int| #[trigger] r.held(k) implies r.cuts[k].number <= r.cuts[i].number
            || r.cuts[j].number <= r.cuts[k].number by {
            assert(r2.held(k));
        }
    }
    if r.next_to(i, j) {
        assert forall|k: int| #[trigger] r2.held(k) implies r2.cuts[k].number <= r2.cuts[i].number
            || r2.cuts[j].number <= r2.cuts[k].number by {
            assert(r.held(k));
        }
    }
}

/// Everything that `cut_right` speaks of is the same.
pub(super) proof fn cuts_same(s: State, s2: State)
    requires
        s.rule(), s2.cache == s.cache, s2.files == s.files, s2.past == s.past,
        s2.region.records == s.region.records, s2.region.whole == s.region.whole,
        s2.region.holes == s.region.holes,
        forall|i: int| #[trigger] s2.region.held(i) ==> s.region.held(i),
        forall|i: int| #[trigger] s2.region.held(i) ==> s2.region.cuts[i].number == s.region.cuts[i].number
            && s2.region.cuts[i].lo == s.region.cuts[i].lo,
        forall|i: int, b: int| s2.region.held(i)
            ==> #[trigger] s2.region.in_cut(i, b) == s.region.in_cut(i, b),
        forall|i: int, b: int| s2.region.held(i)
            ==> #[trigger] s2.region.after_by_another(i, b) == s.region.after_by_another(i, b),
    ensures forall|i: int, b: int| #[trigger] s2.cut_right(i, b),
{
    let r = s.region;
    let r2 = s2.region;
    assert forall|i: int, b: int| #[trigger] s2.cut_right(i, b) by {
        assert(s.cut_right(i, b));
        if r2.held(i) {
            assert(r2.in_cut(i, b) == r.in_cut(i, b));
            assert(r2.after_by_another(i, b) == r.after_by_another(i, b));
            covered_same(r, r2, i, b);
            if s2.carries(i, b) {
                let k = choose|k: int| #[trigger] r2.held(k) && r2.cuts[k].number <= r2.cuts[i].number
                    && s2.reads(k, b);
                assert(r2.in_cut(k, b) == r.in_cut(k, b));
                assert(r.held(k) && s.reads(k, b));
            }
        }
    }
}

pub(super) proof fn past_same(s: State, s2: State)
    requires
        s.rule(), s2.cache == s.cache, s2.files.present == s.files.present, s2.past == s.past,
        s2.region.records == s.region.records, s2.region.whole == s.region.whole,
        s2.region.holes == s.region.holes, s2.region.count == s.region.count,
        s.region.none_held() ==> s2.region.open_lo == s.region.open_lo,
        forall|i: int| #[trigger] s2.region.held(i) == s.region.held(i),
        forall|i: int| #[trigger] s.region.held(i) ==> s2.region.cuts[i].number == s.region.cuts[i].number
            && s2.region.cuts[i].lo == s.region.cuts[i].lo,
    ensures s2.past_right(),
{
    let r = s.region;
    let r2 = s2.region;
    recent_same(s, s2);
    assert forall|i: int| #[trigger] r2.held(i) && r2.is_oldest(i)
        implies r2.cuts[i].lo == s2.past.released by {
        assert(r.held(i));
        assert(r.is_oldest(i)) by {
            assert forall|j: int| #[trigger] r.held(j) implies r.cuts[i].number <= r.cuts[j].number by {
                assert(r2.held(j));
            }
        }
    }
    assert forall|i: int| #[trigger] r2.held(i) implies s2.past.released <= r2.cuts[i].lo by {
        assert(r.held(i));
    }
}


/// `heir` names the map of the held cut `d` as the part that it is taking.
pub open(super) spec fn names(r: Region, heir: Heir, d: int) -> bool {
    &&& heir matches Heir::Cut(h) ==> r.held(h)
    &&& r.held(d) && r.also_of(heir) == Some(r.cuts[d].first)
}

/// What a taking says of the donor and its heir.
pub(super) proof fn donor_facts(r: Region, d: int, heir: Heir)
    requires r.shape(), names(r, heir, d),
    ensures
        r.cuts[d].also is None,
        match heir {
            Heir::Cut(h) => r.held(h) && h != d && r.next_to(d, h) && r.cuts[h].lo == r.cuts[d].lo
                && r.also is None,
            Heir::Open => r.is_last(d) && (r.only(d) ==> r.open_lo == r.cuts[d].lo),
        },
        forall|i: int| #[trigger] r.held(i) ==> r.cuts[i].first != r.open
            && (r.cuts[i].also is Some ==> heir == Heir::Cut(i)),
        forall|i: int| #[trigger] r.held(i) && i != d ==> r.cuts[i].first != r.cuts[d].first
            && r.cuts[i].number != r.cuts[d].number,
{
    assert(r.entry_right(d));
    if heir is Cut {
        let h = heir->Cut_0;
        assert(r.entry_right(h) && r.entries_right(d, h) && r.takes_from(h, d));
    }
    assert forall|i: int| #[trigger] r.held(i) implies r.cuts[i].first != r.open
        && (r.cuts[i].also is Some ==> heir == Heir::Cut(i)) by {
        assert(r.entry_right(i));
        if heir is Cut { assert(r.entries_right(i, heir->Cut_0)); }
    }
    assert forall|i: int| #[trigger] r.held(i) && i != d implies r.cuts[i].first != r.cuts[d].first
        && r.cuts[i].number != r.cuts[d].number by {
        assert(r.entries_right(i, d));
    }
}

/// Without the donor, two cuts are next to each other that were, or it was
/// between them.
pub(super) proof fn drop_next(r: Region, d: int, heir: Heir, i: int, j: int)
    requires r.shape(), names(r, heir, d), r.held(i), r.held(j), i != d, j != d,
    ensures
        r.next_to(i, j) ==> r.without_cut(d).next_to(i, j),
        r.without_cut(d).next_to(i, j) ==> r.next_to(i, j) || (heir == Heir::Cut(j) && r.next_to(i, d)),
{
    let r2 = r.without_cut(d);
    donor_facts(r, d, heir);
    assert(r.entries_right(i, d) && r.entries_right(j, d));
    if r.next_to(i, j) {
        assert forall|k: int| #[trigger] r2.held(k) implies r2.cuts[k].number <= r2.cuts[i].number
            || r2.cuts[j].number <= r2.cuts[k].number by {
            assert(r.held(k));
        }
    }
    if r2.next_to(i, j) && !r.next_to(i, j) {
        assert(r.cuts[i].number < r.cuts[d].number < r.cuts[j].number) by {
            let k = choose|k: int| #[trigger] r.held(k)
                && !(r.cuts[k].number <= r.cuts[i].number || r.cuts[j].number <= r.cuts[k].number);
            if k != d { assert(r2.held(k)); }
        }
        let h = heir->Cut_0;
        assert(heir is Cut);
        assert(r2.held(h));
        assert(r.entries_right(j, h));
        assert(j == h);
        assert forall|k: int| #[trigger] r.held(k) implies r.cuts[k].number <= r.cuts[i].number
            || r.cuts[d].number <= r.cuts[k].number by {
            if k != d { assert(r2.held(k)); }
        }
    }
}

pub(super) proof fn drop_shape(r: Region, d: int, heir: Heir)
    requires r.shape(), names(r, heir, d),
    ensures r.without_cut(d).shape(),
{
    let r2 = r.without_cut(d);
    donor_facts(r, d, heir);
    assert forall|i: int| #[trigger] r2.held(i) == (r.held(i) && i != d) by {}
    assert forall|i: int| #[trigger] r2.entry_right(i) by { assert(r.entry_right(i)); }
    assert forall|i: int, j: int| #[trigger] r2.entries_right(i, j) by {
        assert(r.entries_right(i, j));
        if r2.held(i) && r2.held(j) && i != j {
            assert(r.entries_right(i, d));
            drop_next(r, d, heir, i, j);
            assert(r2.takes_from(j, i) == r.takes_from(j, i));
        }
    }
}

pub(super) proof fn drop_past(s: State, d: int, heir: Heir)
    requires s.rule(), names(s.region, heir, d),
    ensures with_region(s, s.region.without_cut(d)).past_right(),
{
    let r = s.region;
    let r2 = r.without_cut(d);
    donor_facts(r, d, heir);
    assert forall|i: int| #[trigger] r2.held(i) == (r.held(i) && i != d) by {}
    let h = heir->Cut_0;
    assert forall|i: int| #[trigger] r2.held(i) && r2.is_oldest(i)
        implies r2.cuts[i].lo == s.past.released by {
        if !r.is_oldest(i) {
            let k0 = choose|k: int| #[trigger] r.held(k) && r.cuts[k].number < r.cuts[i].number;
            assert(k0 == d) by { if k0 != d { assert(r2.held(k0)); } }
            assert(r.is_oldest(d)) by {
                assert forall|k: int| #[trigger] r.held(k) implies r.cuts[d].number <= r.cuts[k].number by {
                    if k != d { assert(r2.held(k)); }
                }
            }
            assert(heir is Cut);
            assert(r2.held(h));
            assert(r.entries_right(i, h));
            assert(i == h);
        }
    }
    if r2.none_held() {
        assert(r.only(d)) by {
            assert forall|k: int| #[trigger] r.held(k) implies k == d by { assert(!r2.held(k)); }
        }
        assert(r.is_oldest(d));
        assert(heir is Open) by { if heir is Cut { assert(r2.held(h)); } }
    }
    assert forall|i: int| #[trigger] r2.held(i) implies s.past.released <= r2.cuts[i].lo by {
        assert(r.held(i));
    }
}

/// The heir names the donor's map, so every older cut still sees it.
pub(super) proof fn drop_after(r: Region, d: int, heir: Heir, i: int, b: int)
    requires r.shape(), names(r, heir, d), r.held(i), i != d,
    ensures r.without_cut(d).after_by_another(i, b) == r.after_by_another(i, b),
{
    let r2 = r.without_cut(d);
    donor_facts(r, d, heir);
    let h = heir->Cut_0;
    if r.after_by_another(i, b) && !r.has(r.open, b) && !r.changed_by(i, r.also, b) {
        let j = choose|j: int| #[trigger] r.held(j) && r.cuts[j].number > r.cuts[i].number
            && (r.has(r.cuts[j].first, b) || r.changed_by(i, r.cuts[j].also, b));
        if j != d {
            assert(r2.held(j));
        } else if heir is Cut {
            assert(r2.held(h) && r2.changed_by(i, r2.cuts[h].also, b));
        } else {
            assert(r2.changed_by(i, r2.also, b));
        }
    }
    if r2.after_by_another(i, b) && !r2.has(r2.open, b) && !r2.changed_by(i, r2.also, b) {
        let j = choose|j: int| #[trigger] r2.held(j) && r2.cuts[j].number > r2.cuts[i].number
            && (r2.has(r2.cuts[j].first, b) || r2.changed_by(i, r2.cuts[j].also, b));
        assert(r.held(j));
    }
}

pub(super) proof fn drop_open(s: State, d: int, heir: Heir, b: int)
    requires s.rule(), names(s.region, heir, d),
    ensures with_region(s, s.region.without_cut(d)).open_right(b),
{
    let r = s.region;
    let r2 = r.without_cut(d);
    let s2 = with_region(s, r2);
    donor_facts(r, d, heir);
    let h = heir->Cut_0;
    assert(s.open_right(b) && s.cut_right(d, b));
    assert(r2.in_open(b) == r.in_open(b));
    if heir is Cut {
        assert(r2.held(h));
        assert forall|m: nat| s2.recent(m) implies #[trigger] s.recent(m) by {
            assert forall|i: int| #[trigger] r.held(i) implies r.cuts[i].number <= m by {
                if i != d { assert(r2.held(i)); }
            }
        }
    } else {
        // What the donor's map does not name did not change in its epochs,
        // so the instants from its `lo` on count as recent now.
        assert(r.in_cut(d, b) ==> r.in_open(b));
        assert(s.past.released <= r.cuts[d].lo);
        assert(r.entry_right(d));
        assert(s.recent(r.cuts[d].number));
        assert(s.past.at.dom().contains(r.cuts[d].number));
        let p = before_or_oldest(r, d);
        if p is Some { assert(r2.held(p->0)); assert(r.entries_right(p->0, d)); }
        if !r.in_open(b) || !s.files.present.contains(b) {
            assert forall|m: nat| #[trigger] s2.past.at.dom().contains(m) && s2.recent(m) implies
                s2.files.now(b) == Some((s2.past.at[m].content)(b))
                    && (s2.past.at[m].free.contains(b) ==> s2.past.free.contains(b)) by {
                if m >= r.cuts[d].number {
                    assert(s.recent(m));
                } else {
                    assert(r.cuts[d].lo <= m);
                }
            }
        }
        if r2.none_held() {
            assert(r.only(d)) by {
                assert forall|k: int| #[trigger] r.held(k) implies k == d by { assert(!r2.held(k)); }
            }
            assert(r.is_oldest(d));
        }
    }
}

pub(super) proof fn drop_records(s: State, d: int, heir: Heir)
    requires s.rule(), names(s.region, heir, d),
    ensures
        forall|k: int, i: int| #[trigger] with_region(s, s.region.without_cut(d)).record_right(k, i),
        forall|k: int, i: int,
        j: int| #[trigger] with_region(s, s.region.without_cut(d)).record_begins(k, i, j),
{
    let r = s.region;
    let r2 = r.without_cut(d);
    let s2 = with_region(s, r2);
    donor_facts(r, d, heir);
    let h = heir->Cut_0;
    assert forall|k: int, i: int| #[trigger] s2.record_right(k, i) by {
        assert(s.record_right(k, i));
        if r2.held(i) { drop_after(r, d, heir, i, r.records[k].block->0); }
    }
    assert forall|k: int, i: int, j: int| #[trigger] s2.record_begins(k, i, j) by {
        assert(s.record_begins(k, i, j));
        let record = r.records[k];
        if 0 <= k < r.records.len() && record.block is Some && r2.held(i) && r2.held(j)
            && r2.cuts[i].number < record.lo <= r2.cuts[j].number < record.hi {
            assert(r.held(i) && r.held(j));
            let m = choose|m: int| #[trigger] r.held(m) && record.lo <= r.cuts[m].number <= r.cuts[j].number
                && r.in_cut(m, record.block->0);
            if m != d {
                assert(r2.held(m) && r2.in_cut(m, record.block->0));
            } else {
                assert(r.entries_right(d, j));
                assert(heir is Cut);
                assert(r2.held(h) && r2.in_cut(h, record.block->0));
            }
        }
    }
}

/// The store that lets a donor go, once its heir names its map.
pub(super) proof fn drop_donor(s: State, d: int, heir: Heir)
    requires s.rule(), names(s.region, heir, d),
    ensures with_region(s, s.region.without_cut(d)).rule(),
{
    let r = s.region;
    let r2 = r.without_cut(d);
    let s2 = with_region(s, r2);
    drop_shape(r, d, heir);
    drop_past(s, d, heir);
    drop_records(s, d, heir);
    assert forall|i: int, b: int| r2.held(i)
        implies #[trigger] r2.after_by_another(i, b) == r.after_by_another(i, b) by {
        drop_after(r, d, heir, i, b);
    }
    assert forall|i: int, b: int| r2.held(i) implies #[trigger] r2.in_cut(i, b) == r.in_cut(i, b) by {}
    cuts_same(s, s2);
    assert forall|b: int| #[trigger] s2.open_right(b) by { drop_open(s, d, heir, b); }
}

/// The store that lets the oldest cut go when it is uploaded: nobody takes
/// its map.
pub(super) proof fn drop_released(s: State, d: int, s2: State)
    requires
        s.rule(), no_taking(s.region), s.region.held(d), s.region.is_oldest(d),
        s.region.only(d) ==> s.region.open_lo == s.region.cuts[d].number,
        s2 == (State { region: s.region.without_cut(d),
            past: Past { released: s.region.cuts[d].number, ..s.past }, ..s }),
    ensures s2.rule(),
{
    let r = s.region;
    let r2 = s2.region;
    assert(r.entry_right(d));
    assert forall|i: int| #[trigger] r2.held(i) == (r.held(i) && i != d) by {}
    assert forall|i: int, j: int| r2.held(i) && r2.held(j) && #[trigger] r2.next_to(i, j)
        implies r.next_to(i, j) by {
        assert(r.entries_right(i, d));
        assert forall|k: int| #[trigger] r.held(k) implies r.cuts[k].number <= r.cuts[i].number
            || r.cuts[j].number <= r.cuts[k].number by {
            if k != d { assert(r2.held(k)); }
        }
    }
    assert(r2.shape()) by {
        assert forall|i: int| #[trigger] r2.entry_right(i) by { assert(r.entry_right(i)); }
        assert forall|i: int, j: int| #[trigger] r2.entries_right(i, j) by {
            assert(r.entries_right(i, j) && r.entries_right(j, i));
            assert(r.held(i) ==> r.cuts[i].also is None);
            assert(r.held(j) ==> r.cuts[j].also is None);
        }
    }
    assert forall|i: int| #[trigger] r2.held(i) implies s2.past.released <= r2.cuts[i].lo by {
        assert(r.entries_right(d, i));
        assert(r.held(i) && r.cuts[i].also is None);
    }
    assert forall|i: int| #[trigger] r2.held(i) && r2.is_oldest(i)
        implies r2.cuts[i].lo == s2.past.released by {
        assert(r.entries_right(d, i));
        assert(r.next_to(d, i)) by {
            assert forall|k: int| #[trigger] r.held(k) implies r.cuts[k].number <= r.cuts[d].number
                || r.cuts[i].number <= r.cuts[k].number by {
                if k != d { assert(r2.held(k)); }
            }
        }
        assert(r.cuts[i].also is None);
    }
    if r2.none_held() {
        assert(r.only(d)) by {
            assert forall|k: int| #[trigger] r.held(k) implies k == d by { assert(!r2.held(k)); }
        }
    }
    assert(s2.past_right());
    assert forall|i: int, b: int| r2.held(i)
        implies #[trigger] r2.after_by_another(i, b) == r.after_by_another(i, b) by {
        assert(r.entries_right(i, d));
        if r.after_by_another(i, b) && !r.has(r.open, b) {
            let j = choose|j: int| #[trigger] r.held(j) && r.cuts[j].number > r.cuts[i].number
                && (r.has(r.cuts[j].first, b) || r.changed_by(i, r.cuts[j].also, b));
            assert(r2.held(j));
        }
        if r2.after_by_another(i, b) && !r2.has(r2.open, b) {
            let j = choose|j: int| #[trigger] r2.held(j) && r2.cuts[j].number > r2.cuts[i].number
                && (r2.has(r2.cuts[j].first, b) || r2.changed_by(i, r2.cuts[j].also, b));
            assert(r.held(j));
        }
    }
    let mid = with_region(s, r2);
    assert forall|i: int, b: int| r2.held(i) implies #[trigger] r2.in_cut(i, b) == r.in_cut(i, b) by {}
    cuts_same(s, mid);
    assert forall|i: int, b: int| #[trigger] s2.cut_right(i, b) by {
        assert(mid.cut_right(i, b));
        if s2.carries(i, b) {
            let k = choose|k: int| #[trigger] r2.held(k) && r2.cuts[k].number <= r2.cuts[i].number
                && s2.reads(k, b);
            assert(mid.reads(k, b));
        }
    }
    assert forall|b: int| #[trigger] s2.open_right(b) by {
        assert(s.open_right(b));
        assert(r2.in_open(b) == r.in_open(b));
        assert forall|m: nat| s2.recent(m) implies #[trigger] s.recent(m) by {
            assert forall|i: int| #[trigger] r.held(i) implies r.cuts[i].number <= m by {
                if i != d { assert(r2.held(i)); }
            }
            assert(s.past.released <= r.cuts[d].lo);
        }
    }
    assert forall|k: int, i: int| #[trigger] s2.record_right(k, i) by {
        assert(s.record_right(k, i));
        if r2.held(i) {
            let b = r.records[k].block->0;
            assert(r2.after_by_another(i, b) == r.after_by_another(i, b));
        }
    }
    assert forall|k: int, i: int, j: int| #[trigger] s2.record_begins(k, i, j) by {
        assert(s.record_begins(k, i, j));
        let record = r.records[k];
        if 0 <= k < r.records.len() && record.block is Some && r2.held(i) && r2.held(j)
            && r2.cuts[i].number < record.lo <= r2.cuts[j].number < record.hi {
            assert(r.held(i) && r.held(j));
            let m = choose|m: int| #[trigger] r.held(m) && record.lo <= r.cuts[m].number <= r.cuts[j].number
                && r.in_cut(m, record.block->0);
            assert(m != d) by { assert(r.entries_right(d, i)); }
            assert(r2.held(m) && r2.in_cut(m, record.block->0));
        }
    }
}


// ---- a taking is finished ----

/// `heir` has two parts, and the second is named by nothing else: the donor
/// is gone.
pub open(super) spec fn taken(r: Region, heir: Heir, a: int) -> bool {
    &&& heir matches Heir::Cut(h) ==> r.held(h)
    &&& r.also_of(heir) == Some(a) && a != r.first_of(heir)
    &&& forall|i: int| #[trigger] r.held(i) ==> r.cuts[i].first != a
}

/// The maps of the other cuts are not `heir`'s.
pub(super) proof fn taken_facts(r: Region, heir: Heir, a: int)
    requires r.shape(), taken(r, heir, a),
    ensures
        0 <= a < map_count(), 0 <= r.first_of(heir) < map_count(),
        heir is Cut ==> r.also is None && a != r.open && r.first_of(heir) != r.open,
        forall|i: int| #[trigger] r.held(i) && heir != Heir::Cut(i) ==>
            r.cuts[i].also is None && r.cuts[i].first != a && r.cuts[i].first != r.first_of(heir)
                && 0 <= r.cuts[i].first < map_count(),
        forall|i: int| #[trigger] r.held(i) ==> r.cuts[i].first != r.open,
{
    if heir is Cut { assert(r.entry_right(heir->Cut_0)); }
    assert forall|i: int| #[trigger] r.held(i) implies r.cuts[i].first != r.open && (heir != Heir::Cut(i) ==>
        r.cuts[i].also is None && r.cuts[i].first != a && r.cuts[i].first != r.first_of(heir)
            && 0 <= r.cuts[i].first < map_count()) by {
        assert(r.entry_right(i));
        if heir is Cut { assert(r.entries_right(i, heir->Cut_0)); }
    }
}

/// `r2` has the same entries and names, and other blocks in its maps.
pub(super) proof fn shape_of_maps(r: Region, r2: Region)
    requires r.shape(), r2 == (Region { maps: r2.maps, ..r }), r2.maps.len() == map_count(),
    ensures r2.shape(),
{
    assert forall|i: int| #[trigger] r2.held(i) == r.held(i) by {}
    assert forall|i: int| #[trigger] r2.entry_right(i) by { assert(r.entry_right(i)); }
    assert forall|i: int, j: int| #[trigger] r2.entries_right(i, j) by {
        assert(r.entries_right(i, j));
        if r.held(i) && r.held(j) { next_to_same(r, r2, i, j); }
    }
    assert forall|j: int| #[trigger] r2.held(j) && r2.also == Some(r2.cuts[j].first) implies
        r2.is_last(j) && (r2.only(j) ==> r2.open_lo == r2.cuts[j].lo) by {
        assert(r.held(j));
        assert forall|k: int| #[trigger] r2.held(k) implies r2.cuts[k].number <= r2.cuts[j].number by {
            assert(r.held(k));
        }
        if r2.only(j) { assert forall|k: int| #[trigger] r.held(k) implies k == j by { assert(r2.held(k)); } }
    }
}

/// Any part of the move leaves every map what it was: the two parts are one
/// map.
pub(super) proof fn move_keeps(s: State, heir: Heir, a: int, from: int, to: int, reached: spec_fn(int) -> nat)
    requires
        s.rule(), taken(s.region, heir, a),
        (from == a && to == s.region.first_of(heir)) || (to == a && from == s.region.first_of(heir)),
    ensures with_region(s, s.region.moving(from, to, reached)).rule(),
        same_view(s.region, s.region.moving(from, to, reached)),
{
    let r = s.region;
    let r2 = r.moving(from, to, reached);
    taken_facts(r, heir, a);
    shape_of_maps(r, r2);
    assert forall|m: int, b: int| 0 <= m < map_count() && m != from && m != to
        implies #[trigger] r2.has(m, b) == r.has(m, b) by {}
    assert forall|b: int| #[trigger] r2.has(from, b) || r2.has(to, b) <==> r.has(from, b)
        || r.has(to, b) by {}
    assert(taken(r2, heir, a)) by {
        assert forall|i: int| #[trigger] r2.held(i) implies r2.cuts[i].first != a by { assert(r.held(i)); }
    }
    assert(same_view(r, r2)) by {
        assert forall|i: int, b: int| r.held(i) implies #[trigger] r2.in_cut(i, b) == r.in_cut(i, b) by {
            assert(r2.has(from, b) || r2.has(to, b) <==> r.has(from, b) || r.has(to, b));
        }
        assert forall|b: int| #[trigger] r2.in_open(b) == r.in_open(b) by {
            assert(r2.has(from, b) || r2.has(to, b) <==> r.has(from, b) || r.has(to, b));
        }
        assert forall|i: int, b: int| r.held(i)
            implies #[trigger] r2.after_by_another(i, b) == r.after_by_another(i, b) by {
            assert(r2.has(from, b) || r2.has(to, b) <==> r.has(from, b) || r.has(to, b));
            assert(r2.held(i));
            after_same(r, r2, heir, a, i, b);
            after_same(r2, r, heir, a, i, b);
        }
    }
    same_view_keeps(s, with_region(s, r2));
}

pub(super) proof fn after_same(r: Region, r2: Region, heir: Heir, a: int, i: int, b: int)
    requires
        r.shape(), r2.shape(), r2.cuts == r.cuts, r2.open == r.open, r2.also == r.also, r2.count == r.count,
        taken(r, heir, a), r.held(i),
        forall|m: int, b: int| 0 <= m < map_count() && m != a && m != r.first_of(heir)
            ==> #[trigger] r2.has(m, b) == r.has(m, b),
        r2.has(a, b) || r2.has(r.first_of(heir), b) <==> r.has(a, b) || r.has(r.first_of(heir), b),
    ensures r.after_by_another(i, b) ==> r2.after_by_another(i, b),
{
    taken_facts(r, heir, a);
    if !r.after_by_another(i, b) { return; }
    if r.has(r.open, b) || r.changed_by(i, r.also, b) {
        assert(heir is Cut ==> r2.has(r.open, b));
        assert(r.cuts[i].first != a);
    } else {
        let j = choose|j: int| #[trigger] r.held(j) && r.cuts[j].number > r.cuts[i].number
            && (r.has(r.cuts[j].first, b) || r.changed_by(i, r.cuts[j].also, b));
        assert(r2.held(j));
        assert(r.cuts[i].first != a);
        if heir == Heir::Cut(j) {
            assert(r2.has(r2.cuts[j].first, b) || r2.changed_by(i, r2.cuts[j].also, b));
        } else {
            assert(r2.has(r2.cuts[j].first, b));
        }
    }
}

/// The larger part is named alone. For the open map this is `also == a`
/// going, with `a` empty or the first part's own.
pub(super) proof fn name_cut_keeps(s: State, h: int, a: int, large: int)
    requires
        s.rule(), taken(s.region, Heir::Cut(h), a),
        (large == a && s.region.maps[s.region.cuts[h].first] == ISet::<int>::empty())
            || (large == s.region.cuts[h].first && s.region.maps[a] == ISet::<int>::empty()),
    ensures with_region(s,
        s.region.with_cut(h, Cut { first: large, also: None, ..s.region.cuts[h] })).rule(),
            same_view(s.region, s.region.with_cut(h, Cut { first: large, also: None, ..s.region.cuts[h] })),
{
    let r = s.region;
    let r2 = r.with_cut(h, Cut { first: large, also: None, ..r.cuts[h] });
    taken_facts(r, Heir::Cut(h), a);
    assert forall|i: int| #[trigger] r2.held(i) == r.held(i) by {}
    assert(r2.shape()) by {
        assert forall|i: int| #[trigger] r2.entry_right(i) by {
            assert(r.entry_right(i) && r.entry_right(h));
        }
        assert forall|i: int, j: int| #[trigger] r2.entries_right(i, j) by {
            assert(r.entries_right(i, j));
            if r.held(i) && r.held(j) { next_to_same(r, r2, i, j); }
        }
    }
    assert(same_view(r, r2)) by {
        assert forall|i: int, b: int| r.held(i) implies #[trigger] r2.in_cut(i, b) == r.in_cut(i, b) by {}
        assert forall|i: int, b: int| r.held(i)
            implies #[trigger] r2.after_by_another(i, b) == r.after_by_another(i, b) by {
            if r.after_by_another(i, b) && !r.has(r.open, b) {
                let j = choose|j: int| #[trigger] r.held(j) && r.cuts[j].number > r.cuts[i].number
                    && (r.has(r.cuts[j].first, b) || r.changed_by(i, r.cuts[j].also, b));
                assert(r2.held(j) && r2.has(r2.cuts[j].first, b));
            }
            if r2.after_by_another(i, b) && !r2.has(r2.open, b) {
                let j = choose|j: int| #[trigger] r2.held(j) && r2.cuts[j].number > r2.cuts[i].number
                    && (r2.has(r2.cuts[j].first, b) || r2.changed_by(i, r2.cuts[j].also, b));
                assert(r.held(j) && (r.has(r.cuts[j].first, b) || r.changed_by(i, r.cuts[j].also, b)));
            }
        }
    }
    same_view_keeps(s, with_region(s, r2));
}

/// The open map names the larger part `m` first as both.
pub(super) proof fn name_open_keeps(s: State, m: int)
    requires s.rule(), taken(s.region, Heir::Open, m), s.region.maps[s.region.open] == ISet::<int>::empty(),
    ensures with_region(s, Region { open: m, ..s.region }).rule(),
        same_view(s.region, Region { open: m, ..s.region }),
{
    let r = s.region;
    let r2 = Region { open: m, ..r };
    taken_facts(r, Heir::Open, m);
    assert forall|i: int| #[trigger] r2.held(i) == r.held(i) by {}
    assert(r2.shape()) by {
        assert forall|i: int| #[trigger] r2.entry_right(i) by { assert(r.entry_right(i)); }
        assert forall|i: int, j: int| #[trigger] r2.entries_right(i, j) by {
            assert(r.entries_right(i, j));
            if r.held(i) && r.held(j) { next_to_same(r, r2, i, j); }
        }
    }
    assert(same_view(r, r2)) by {
        assert forall|i: int, b: int| r.held(i)
            implies #[trigger] r2.after_by_another(i, b) == r.after_by_another(i, b) by {
            after_named(r, r2, i, b);
        }
    }
    same_view_keeps(s, with_region(s, r2));
}

/// Only how the open map is named differs.
pub(super) proof fn after_named(r: Region, r2: Region, i: int, b: int)
    requires
        r2.cuts == r.cuts, r2.maps == r.maps, r2.count == r.count,
        (r2.has(r2.open, b) || r2.changed_by(i, r2.also, b)) == (r.has(r.open, b)
            || r.changed_by(i, r.also, b)),
    ensures r2.after_by_another(i, b) == r.after_by_another(i, b),
{
    if r.after_by_another(i, b) && !(r.has(r.open, b) || r.changed_by(i, r.also, b)) {
        let j = choose|j: int| #[trigger] r.held(j) && r.cuts[j].number > r.cuts[i].number
            && (r.has(r.cuts[j].first, b) || r.changed_by(i, r.cuts[j].also, b));
        assert(r2.held(j) && r2.changed_by(i, r2.cuts[j].also, b) == r.changed_by(i, r.cuts[j].also, b));
    }
    if r2.after_by_another(i, b) && !(r2.has(r2.open, b) || r2.changed_by(i, r2.also, b)) {
        let j = choose|j: int| #[trigger] r2.held(j) && r2.cuts[j].number > r2.cuts[i].number
            && (r2.has(r2.cuts[j].first, b) || r2.changed_by(i, r2.cuts[j].also, b));
        assert(r.held(j) && r2.changed_by(i, r2.cuts[j].also, b) == r.changed_by(i, r.cuts[j].also, b));
    }
}

/// The second part of the open map goes: it is empty, or the first.
pub(super) proof fn unname_open_keeps(s: State)
    requires
        s.rule(), s.region.also matches Some(m)
            && (m == s.region.open
                || (taken(s.region, Heir::Open, m) && s.region.maps[m] == ISet::<int>::empty())),
    ensures with_region(s, Region { also: None, ..s.region }).rule(),
        same_view(s.region, Region { also: None, ..s.region }),
{
    let r = s.region;
    let r2 = Region { also: None, ..r };
    assert forall|i: int| #[trigger] r2.held(i) == r.held(i) by {}
    assert(r2.shape()) by {
        assert forall|i: int| #[trigger] r2.entry_right(i) by { assert(r.entry_right(i)); }
        assert forall|i: int, j: int| #[trigger] r2.entries_right(i, j) by {
            assert(r.entries_right(i, j));
            if r.held(i) && r.held(j) { next_to_same(r, r2, i, j); }
        }
    }
    assert(same_view(r, r2)) by {
        assert forall|i: int, b: int| r.held(i)
            implies #[trigger] r2.after_by_another(i, b) == r.after_by_another(i, b) by {
            after_named(r, r2, i, b);
        }
    }
    same_view_keeps(s, with_region(s, r2));
}

// ---- stores that no answer depends on ----

/// The words of an entry that is no held cut, and stays none; the phase of
/// one that is.
pub(super) proof fn entry_keeps(s: State, e: int, cut: Cut)
    requires
        s.rule(), 0 <= e < most_held(),
        s.region.held(e) ==> cut == (Cut { phase: cut.phase, ..s.region.cuts[e] })
            && forall|i: int| #[trigger] s.region.held(i) ==>
            (s.region.cuts[i].number < cut.number ==> older(s.region.cuts[i].phase, cut.phase))
            && (cut.number < s.region.cuts[i].number ==> older(cut.phase, s.region.cuts[i].phase)),
        !s.region.held(e) ==> cut.number == 0 || cut.number > s.region.count,
    ensures with_region(s, s.region.with_cut(e, cut)).rule(),
{
    let r = s.region;
    let r2 = r.with_cut(e, cut);
    assert forall|i: int| #[trigger] r2.held(i) == r.held(i) by {}
    assert(r2.shape()) by {
        assert forall|i: int| #[trigger] r2.entry_right(i) by { assert(r.entry_right(i)); }
        assert forall|i: int, j: int| #[trigger] r2.entries_right(i, j) by {
            assert(r.entries_right(i, j));
            if r.held(i) && r.held(j) { next_to_same(r, r2, i, j); }
        }
        assert forall|j: int| #[trigger] r2.held(j) && r2.also == Some(r2.cuts[j].first) implies
            r2.is_last(j) && (r2.only(j) ==> r2.open_lo == r2.cuts[j].lo) by {
            assert(r.held(j));
            assert forall|k: int| #[trigger] r2.held(k) implies r2.cuts[k].number <= r2.cuts[j].number by {
                assert(r.held(k));
            }
            if r2.only(j) {
                assert forall|k: int| #[trigger] r.held(k) implies k == j by { assert(r2.held(k)); }
            }
        }
    }
    assert(same_view(r, r2)) by {
        assert forall|i: int, b: int| r.held(i) implies #[trigger] r2.in_cut(i, b) == r.in_cut(i, b) by {}
        assert forall|i: int, b: int| r.held(i)
            implies #[trigger] r2.after_by_another(i, b) == r.after_by_another(i, b) by {
            if r.after_by_another(i, b) && !(r.has(r.open, b) || r.changed_by(i, r.also, b)) {
                let j = choose|j: int| #[trigger] r.held(j) && r.cuts[j].number > r.cuts[i].number
                    && (r.has(r.cuts[j].first, b) || r.changed_by(i, r.cuts[j].also, b));
                assert(r2.held(j)
                    && r2.changed_by(i, r2.cuts[j].also, b) == r.changed_by(i, r.cuts[j].also, b));
            }
            if r2.after_by_another(i, b) && !(r2.has(r2.open, b) || r2.changed_by(i, r2.also, b)) {
                let j = choose|j: int| #[trigger] r2.held(j) && r2.cuts[j].number > r2.cuts[i].number
                    && (r2.has(r2.cuts[j].first, b) || r2.changed_by(i, r2.cuts[j].also, b));
                assert(r.held(j)
                    && r2.changed_by(i, r2.cuts[j].also, b) == r.changed_by(i, r.cuts[j].also, b));
            }
        }
    }
    same_view_keeps(s, with_region(s, r2));
}

/// The open map's own `lo`, while a cut is held.
pub(super) proof fn open_lo_keeps(s: State, lo: nat)
    requires s.rule(), s.region.also is None, !s.region.none_held(),
    ensures with_region(s, Region { open_lo: lo, ..s.region }).rule(),
        same_view(s.region, Region { open_lo: lo, ..s.region }),
{
    let r = s.region;
    let r2 = Region { open_lo: lo, ..r };
    assert forall|i: int| #[trigger] r2.held(i) == r.held(i) by {}
    assert(r2.shape()) by {
        assert forall|i: int| #[trigger] r2.entry_right(i) by { assert(r.entry_right(i)); }
        assert forall|i: int, j: int| #[trigger] r2.entries_right(i, j) by {
            assert(r.entries_right(i, j));
            if r.held(i) && r.held(j) { next_to_same(r, r2, i, j); }
        }
    }
    assert(same_view(r, r2)) by {
        assert forall|i: int, b: int| r.held(i)
            implies #[trigger] r2.after_by_another(i, b) == r.after_by_another(i, b) by {
            after_named(r, r2, i, b);
        }
    }
    same_view_keeps(s, with_region(s, r2));
}

/// Any part of the clearing of a map that nothing names.
pub(super) proof fn clear_keeps(s: State, m: int, reached: spec_fn(int) -> nat)
    requires s.rule(), 0 <= m < map_count(), !s.region.named(m),
    ensures with_region(s, s.region.clearing(m, reached)).rule(),
        same_view(s.region, s.region.clearing(m, reached)),
{
    let r = s.region;
    let r2 = r.clearing(m, reached);
    shape_of_maps(r, r2);
    assert forall|n: int, b: int| 0 <= n < map_count() && n != m
        implies #[trigger] r2.has(n, b) == r.has(n, b) by {}
    assert(same_view(r, r2)) by {
        assert forall|i: int, b: int| r.held(i) implies #[trigger] r2.in_cut(i, b) == r.in_cut(i, b) by {
            assert(r.entry_right(i));
        }
        assert forall|i: int, b: int| r.held(i)
            implies #[trigger] r2.after_by_another(i, b) == r.after_by_another(i, b) by {
            assert(r2.has(r.open, b) == r.has(r.open, b));
            assert(r2.changed_by(i, r.also, b) == r.changed_by(i, r.also, b));
            assert forall|j: int| #[trigger] r.held(j)
                implies r2.has(r.cuts[j].first, b) == r.has(r.cuts[j].first, b)
                && r2.changed_by(i, r.cuts[j].also, b) == r.changed_by(i, r.cuts[j].also, b) by {
                    assert(r.entry_right(j));
                }
            if r.after_by_another(i, b) && !(r.has(r.open, b) || r.changed_by(i, r.also, b)) {
                let j = choose|j: int| #[trigger] r.held(j) && r.cuts[j].number > r.cuts[i].number
                    && (r.has(r.cuts[j].first, b) || r.changed_by(i, r.cuts[j].also, b));
                assert(r2.held(j));
            }
            if r2.after_by_another(i, b) && !(r2.has(r2.open, b) || r2.changed_by(i, r2.also, b)) {
                let j = choose|j: int| #[trigger] r2.held(j) && r2.cuts[j].number > r2.cuts[i].number
                    && (r2.has(r2.cuts[j].first, b) || r2.changed_by(i, r2.cuts[j].also, b));
                assert(r.held(j));
            }
        }
    }
    same_view_keeps(s, with_region(s, r2));
}


// ---- a change ----

/// The bits of `blocks`: each may be set once every cut that carries the
/// block has it in a copy.
pub open(super) spec fn may_set(s: State, b: int) -> bool {
    s.region.in_open(b) || forall|i: int| #[trigger] s.region.held(i) && s.carries(i, b)
        ==> s.region.covered(i, b)
}

pub(super) proof fn bits_keep(s: State, blocks: ISet<int>, reached: spec_fn(int) -> nat)
    requires s.rule(), s.region.also is None, forall|b: int| #[trigger] blocks.contains(b) ==> may_set(s, b),
    ensures with_region(s, s.region.setting(blocks, reached)).rule(),
{
    let r = s.region;
    let r2 = r.setting(blocks, reached);
    let s2 = with_region(s, r2);
    shape_of_maps(r, r2);
    assert forall|i: int| #[trigger] r2.held(i) == r.held(i) by {}
    assert forall|n: int, b: int| 0 <= n < map_count() && n != r.open
        implies #[trigger] r2.has(n, b) == r.has(n, b) by {}
    assert forall|b: int| r2.has(r.open, b) implies #[trigger] r.has(r.open, b) || blocks.contains(b) by {}
    assert forall|b: int| r.has(r.open, b) implies #[trigger] r2.has(r.open, b) by {}
    assert forall|i: int, b: int| r.held(i) implies #[trigger] r2.in_cut(i, b) == r.in_cut(i, b) by {
        assert(r.entry_right(i));
    }
    assert forall|i: int, b: int| r.held(i) implies
        #[trigger] r2.after_by_another(i, b) == (r.after_by_another(i, b) || r2.has(r.open, b)) by {
        assert forall|j: int| #[trigger] r.held(j)
            implies r2.has(r.cuts[j].first, b) == r.has(r.cuts[j].first, b)
            && r2.changed_by(i, r.cuts[j].also, b) == r.changed_by(i, r.cuts[j].also, b) by {
                assert(r.entry_right(j));
            }
        if r.after_by_another(i, b) && !r.has(r.open, b) {
            let j = choose|j: int| #[trigger] r.held(j) && r.cuts[j].number > r.cuts[i].number
                && (r.has(r.cuts[j].first, b) || r.changed_by(i, r.cuts[j].also, b));
            assert(r2.held(j));
        }
        if r2.after_by_another(i, b) && !r2.has(r2.open, b) {
            let j = choose|j: int| #[trigger] r2.held(j) && r2.cuts[j].number > r2.cuts[i].number
                && (r2.has(r2.cuts[j].first, b) || r2.changed_by(i, r2.cuts[j].also, b));
            assert(r.held(j));
        }
    }
    past_same(s, s2);
    recent_same(s, s2);
    records_same(s, s2);
    assert forall|i: int, b: int| #[trigger] s2.cut_right(i, b) by {
        assert(s.cut_right(i, b));
        if r2.held(i) {
            assert(r2.in_cut(i, b) == r.in_cut(i, b));
            assert(r2.after_by_another(i, b) == (r.after_by_another(i, b) || r2.has(r.open, b)));
            covered_same(r, r2, i, b);
            if s2.carries(i, b) {
                let k = choose|k: int| #[trigger] r2.held(k) && r2.cuts[k].number <= r2.cuts[i].number
                    && s2.reads(k, b);
                assert(r2.in_cut(k, b) == r.in_cut(k, b));
                assert(r.held(k) && s.reads(k, b));
                assert(s.carries(i, b));
                if r2.has(r.open, b) && !r.has(r.open, b) { assert(may_set(s, b)); }
            }
        }
    }
    assert forall|b: int| #[trigger] s2.open_right(b) by {
        assert(s.open_right(b));
        assert(r.in_open(b) ==> r2.in_open(b));
    }
}

/// Slots that no record names may hold anything.
pub(super) proof fn copies_keep(s: State, copies: spec_fn(int) -> Content)
    requires
        s.rule(),
        forall|k: int| 0 <= k < s.region.records.len() && (#[trigger] s.region.records[k]).block is Some
            ==> copies(k) == (s.files.copies)(k),
    ensures (State { files: Files { copies, ..s.files }, ..s }).rule(),
{
    let r = s.region;
    let s2 = State { files: Files { copies, ..s.files }, ..s };
    assert forall|i: int, b: int| #[trigger] s2.cut_right(i, b) by {
        assert(s.cut_right(i, b));
        if s2.carries(i, b) {
            let k = choose|k: int| #[trigger] r.held(k) && r.cuts[k].number <= r.cuts[i].number
                && s2.reads(k, b);
            assert(s.reads(k, b));
        }
    }
    recent_same(s, s2);
    assert forall|b: int| #[trigger] s2.open_right(b) by { assert(s.open_right(b)); }
    assert forall|k: int, i: int| #[trigger] s2.record_right(k, i) by { assert(s.record_right(k, i)); }
    assert forall|k: int, i: int, j: int| #[trigger] s2.record_begins(k, i, j) by {
        assert(s.record_begins(k, i, j));
    }
}

/// A new record in slot `k`, of what `b` holds now, is right for every held
/// cut.
pub open(super) spec fn record_fits(s: State, k: int, record: Record) -> bool {
    let r = s.region;
    let b = record.block->0;
    &&& record.lo < record.hi && record.hi == r.count + 1
    &&& forall|i: int| #[trigger] r.held(i) ==> if record.lo <= r.cuts[i].number {
        (s.files.copies)(k) == (s.instant(i).content)(b)
    } else {
        r.after_by_another(i, b)
    }
    &&& forall|i: int, j: int| #[trigger] r.held(i) && #[trigger] r.held(j)
        && r.cuts[i].number < record.lo <= r.cuts[j].number ==>
        exists|m: int| #[trigger] r.held(m) && record.lo <= r.cuts[m].number <= r.cuts[j].number
            && r.in_cut(m, b)
}

pub(super) proof fn records_keep(s: State, records: Seq<Record>)
    requires
        s.rule(), records.len() == s.region.records.len(),
        forall|k: int| 0 <= k < records.len() ==> #[trigger] records[k] == s.region.records[k]
            || (s.region.records[k].block is None
                && (records[k].block is None || record_fits(s, k, records[k]))),
    ensures with_region(s, Region { records, ..s.region }).rule(),
{
    let r = s.region;
    let r2 = Region { records, ..r };
    let s2 = with_region(s, r2);
    assert forall|i: int| #[trigger] r2.held(i) == r.held(i) by {}
    shape_of_records(r, r2);
    assert forall|i: int, b: int| r.held(i)
        implies #[trigger] r2.after_by_another(i, b) == r.after_by_another(i, b) by {
        after_named(r, r2, i, b);
    }
    recent_same(s, s2);
    assert(s2.past_right()) by {
        assert forall|i: int| #[trigger] r2.held(i) && r2.is_oldest(i)
            implies r2.cuts[i].lo == s2.past.released by {
            assert(r.is_oldest(i)) by {
                assert forall|j: int| #[trigger] r.held(j) implies r.cuts[i].number <= r.cuts[j].number by {
                    assert(r2.held(j));
                }
            }
        }
        assert forall|i: int| #[trigger] r2.held(i) implies s2.past.released <= r2.cuts[i].lo by {
            assert(r.held(i));
        }
    }
    assert forall|i: int, b: int| #[trigger] s2.cut_right(i, b) by {
        assert(s.cut_right(i, b));
        if r2.held(i) {
            assert(r2.after_by_another(i, b) == r.after_by_another(i, b));
            if s2.carries(i, b) {
                let k = choose|k: int| #[trigger] r2.held(k) && r2.cuts[k].number <= r2.cuts[i].number
                    && s2.reads(k, b);
                assert(r.held(k) && s.reads(k, b));
            }
            if r.covered(i, b) {
                let k = choose|k: int| #[trigger] r.records_for(k, b, r.cuts[i].number);
                assert(records[k] == r.records[k]);
                assert(r2.records_for(k, b, r2.cuts[i].number));
            }
        }
    }
    assert forall|b: int| #[trigger] s2.open_right(b) by { assert(s.open_right(b)); }
    assert forall|k: int, i: int| #[trigger] s2.record_right(k, i) by {
        assert(s.record_right(k, i));
        if 0 <= k < records.len() && records[k].block is Some && r2.held(i) {
            assert(r.held(i));
            let b = records[k].block->0;
            assert(r2.after_by_another(i, b) == r.after_by_another(i, b));
            assert(records[k] == r.records[k] || record_fits(s, k, records[k]));
        }
    }
    assert forall|k: int, i: int, j: int| #[trigger] s2.record_begins(k, i, j) by {
        assert(s.record_begins(k, i, j));
        let record = records[k];
        if 0 <= k < records.len() && record.block is Some && r2.held(i) && r2.held(j)
            && r2.cuts[i].number < record.lo <= r2.cuts[j].number < record.hi {
            assert(r.held(i) && r.held(j));
            assert(records[k] == r.records[k] || record_fits(s, k, records[k]));
            let m = choose|m: int| #[trigger] r.held(m) && record.lo <= r.cuts[m].number <= r.cuts[j].number
                && r.in_cut(m, record.block->0);
            assert(r2.held(m) && r2.in_cut(m, record.block->0));
        }
    }
}

pub(super) proof fn shape_of_records(r: Region, r2: Region)
    requires r.shape(), r2 == (Region { records: r2.records, holes: r2.holes, ..r }),
    ensures r2.shape(),
{
    assert forall|i: int| #[trigger] r2.held(i) == r.held(i) by {}
    assert forall|i: int| #[trigger] r2.entry_right(i) by { assert(r.entry_right(i)); }
    assert forall|i: int, j: int| #[trigger] r2.entries_right(i, j) by {
        assert(r.entries_right(i, j));
        if r.held(i) && r.held(j) { next_to_same(r, r2, i, j); }
    }
    assert forall|j: int| #[trigger] r2.held(j) && r2.also == Some(r2.cuts[j].first) implies
        r2.is_last(j) && (r2.only(j) ==> r2.open_lo == r2.cuts[j].lo) by {
        assert(r.held(j));
        assert forall|k: int| #[trigger] r2.held(k) implies r2.cuts[k].number <= r2.cuts[j].number by {
            assert(r.held(k));
        }
        if r2.only(j) { assert forall|k: int| #[trigger] r.held(k) implies k == j by { assert(r2.held(k)); } }
    }
}

/// Records that no held cut needs go, in any order and as far as it gets.
/// `told` is what the cut state believes of the volume: a start frees
/// fewer.
pub(super) proof fn free_keeps(s: State, told: bool, reached: spec_fn(int) -> nat)
    requires s.rule(), told ==> s.cache,
    ensures with_region(s, s.freeing(told, reached)).rule(),
{
    let r = s.region;
    let r2 = s.freeing(told, reached);
    let s2 = with_region(s, r2);
    let t = State { cache: told, ..s };
    assert forall|i: int| #[trigger] r2.held(i) == r.held(i) by {}
    shape_of_records(r, r2);
    assert forall|k: int| 0 <= k < r.records.len() && (#[trigger] r2.records[k]).block is Some
        implies r2.records[k] == r.records[k] by {}
    assert forall|i: int, b: int| r.held(i)
        implies #[trigger] r2.after_by_another(i, b) == r.after_by_another(i, b) by {
        after_named(r, r2, i, b);
    }
    recent_same(s, s2);
    assert(s2.past_right()) by {
        assert forall|i: int| #[trigger] r2.held(i) && r2.is_oldest(i)
            implies r2.cuts[i].lo == s2.past.released by {
            assert(r.is_oldest(i)) by {
                assert forall|j: int| #[trigger] r.held(j) implies r.cuts[i].number <= r.cuts[j].number by {
                    assert(r2.held(j));
                }
            }
        }
        assert forall|i: int| #[trigger] r2.held(i) implies s2.past.released <= r2.cuts[i].lo by {
            assert(r.held(i));
        }
    }
    assert forall|i: int, b: int| #[trigger] s2.cut_right(i, b) by {
        assert(s.cut_right(i, b));
        if r2.held(i) {
            assert(r2.after_by_another(i, b) == r.after_by_another(i, b));
            if s2.carries(i, b) {
                let k = choose|k: int| #[trigger] r2.held(k) && r2.cuts[k].number <= r2.cuts[i].number
                    && s2.reads(k, b);
                assert(r.held(k) && s.reads(k, b));
                if r.covered(i, b) {
                    let q = needed_by_newest(s, told, i, b);
                    assert(r2.records[q] == r.records[q]);
                    assert(r2.records_for(q, b, r2.cuts[i].number));
                }
            }
        }
    }
    assert forall|b: int| #[trigger] s2.open_right(b) by { assert(s.open_right(b)); }
    assert forall|k: int, i: int| #[trigger] s2.record_right(k, i) by {
        assert(s.record_right(k, i));
        if 0 <= k < r.records.len() && r2.held(i) {
            let b = r.records[k].block->0;
            assert(r2.after_by_another(i, b) == r.after_by_another(i, b));
            assert(r2.records[k].block is Some ==> r2.records[k] == r.records[k]);
        }
    }
    assert forall|k: int, i: int, j: int| #[trigger] s2.record_begins(k, i, j) by {
        assert(s.record_begins(k, i, j));
        let record = r2.records[k];
        if 0 <= k < r2.records.len() && record.block is Some && r2.held(i) && r2.held(j)
            && r2.cuts[i].number < record.lo <= r2.cuts[j].number < record.hi {
            assert(r.held(i) && r.held(j) && record == r.records[k]);
            let m = choose|m: int| #[trigger] r.held(m) && record.lo <= r.cuts[m].number <= r.cuts[j].number
                && r.in_cut(m, record.block->0);
            assert(r2.held(m) && r2.in_cut(m, record.block->0));
        }
    }
}

/// A record that has `b` for cut `i` is needed, if `i` or an older cut
/// reads `b`: the newest of those is in the record's epochs too.
pub(super) proof fn needed_by_newest(s: State, told: bool, i: int, b: int) -> (q: int)
    requires s.rule(), told ==> s.cache, s.region.held(i), s.carries(i, b), s.region.covered(i, b),
    ensures s.region.records_for(q, b, s.region.cuts[i].number), s.needed(q, told),
{
    let r = s.region;
    let t = State { cache: told, ..s };
    let q = choose|k: int| #[trigger] r.records_for(k, b, r.cuts[i].number);
    let p = |j: int| r.cuts[j].number <= r.cuts[i].number && s.reads(j, b);
    lemma_newest(r, p);
    let c = choose|k: int| #[trigger] r.held(k) && r.cuts[k].number <= r.cuts[i].number && s.reads(k, b);
    assert(p(c));
    let k = r.newest(p)->0;
    if r.cuts[k].number < r.records[q].lo {
        assert(s.record_begins(q, k, i));
        let m = choose|m: int| #[trigger] r.held(m) && r.records[q].lo <= r.cuts[m].number <= r.cuts[i].number
            && r.in_cut(m, b);
        assert(p(m));
    }
    assert(t.reads(k, b));
    assert(r.records_for(q, r.records[q].block->0, r.cuts[k].number));
    q
}

/// The threads may write `blocks` from here on.
pub(super) proof fn out_keeps(s: State, blocks: ISet<int>)
    requires s.rule(), s.region.also is None, forall|b: int| #[trigger] blocks.contains(b)
        ==> s.region.in_open(b),
    ensures
        (State { files: Files { image: s.files.image.remove_keys(blocks), ..s.files },
            past: Past { free: s.past.free.difference(blocks), ..s.past }, ..s }).rule(),
{
    let r = s.region;
    let s2 = State { files: Files { image: s.files.image.remove_keys(blocks), ..s.files },
        past: Past { free: s.past.free.difference(blocks), ..s.past }, ..s };
    recent_same(s, s2);
    assert(s2.past_right()) by {
        if s.cache { assert(s2.past.free =~= ISet::<int>::empty()); }
    }
    assert forall|i: int, b: int| #[trigger] s2.cut_right(i, b) by {
        assert(s.cut_right(i, b));
        if s2.carries(i, b) {
            let k = choose|k: int| #[trigger] r.held(k) && r.cuts[k].number <= r.cuts[i].number
                && s2.reads(k, b);
            assert(s.reads(k, b));
        }
        if blocks.contains(b) { assert(r.in_open(b)); }
    }
    assert forall|b: int| #[trigger] s2.open_right(b) by {
        assert(s.open_right(b));
        if blocks.contains(b) { assert(r.in_open(b)); }
    }
    assert forall|k: int, i: int| #[trigger] s2.record_right(k, i) by { assert(s.record_right(k, i)); }
    assert forall|k: int, i: int, j: int| #[trigger] s2.record_begins(k, i, j) by {
        assert(s.record_begins(k, i, j));
    }
}


// ---- a cut is made ----

/// The entry that `freeze` wrote for the cut that it is about to count.
pub open(super) spec fn written(r: Region, e: int) -> bool {
    let cut = r.cuts[e];
    &&& 0 <= e < most_held() && cut.number == r.count + 1 && cut.first == r.open && cut.also is None
        && cut.phase is Flushing
    &&& match r.newest(|i: int| true) { Some(i) => cut.lo == r.cuts[i].number, None => cut.lo == r.open_lo }
}

/// The store of the count: `s2` has one cut more, and its instant.
pub(super) proof fn count_keeps(w: World, e: int, clean: int)
    requires
        !w.dead, w.steps > 0,
        w.state.rule(), no_taking(w.state.region), written(w.state.region, e),
        // No other entry was left with this number, and no flush is under
        // way.
        forall|i: int| 0 <= i < most_held() && i != e
            ==> (#[trigger] w.state.region.cuts[i]).number <= w.state.region.count,
        forall|i: int| #[trigger] w.state.region.held(i) ==> !(w.state.region.cuts[i].phase is Flushing),
        // The map that becomes the open one is clean.
        0 <= clean < map_count(), !w.state.region.named(clean),
        w.state.region.maps[clean] == ISet::<int>::empty(),
        // No write of the image is under way (A6).
        w.state.files.image.dom() == ISet::<int>::full(),
    ensures w.count(w.state.region.count + 1, clean).state.rule(),
{
    let s = w.state;
    let s2 = w.count(s.region.count + 1, clean).state;
    let r = s.region;
    let r2 = s2.region;
    let p = |i: int| true;
    lemma_newest(r, p);
    let lo = r.cuts[e].lo;
    assert forall|i: int| #[trigger] r2.held(i) == (r.held(i) || i == e) by {}
    assert forall|i: int| #[trigger] r.held(i) implies r.cuts[i].number <= lo && r.cuts[i].first != r.open
        && i != e && s.past.released <= lo by {
        assert(p(i));
        assert(r.entry_right(r.newest(p)->0));
        assert(r.entry_right(i));
    }
    assert(s.past.released <= lo <= r.count);
    assert(r2.shape()) by {
        assert forall|i: int| #[trigger] r2.entry_right(i) by {
            assert(r.entry_right(i));
            if r2.held(i) && i != e { assert(r.cuts[i].also is None); }
        }
        assert forall|i: int, j: int| #[trigger] r2.entries_right(i, j) by {
            assert(r.entries_right(i, j));
            if r2.held(i) && r2.held(j) && i != j {
                if i != e && j != e {
                    if r2.next_to(i, j) {
                        assert(r.next_to(i, j)) by {
                            assert forall|k: int| #[trigger] r.held(k)
                                implies r.cuts[k].number <= r.cuts[i].number
                                    || r.cuts[j].number <= r.cuts[k].number by {
                                assert(r2.held(k));
                            }
                        }
                    }
                } else if j == e {
                    assert(r.held(i));
                    if r2.next_to(i, j) {
                        let n = r.newest(p)->0;
                        assert(r2.held(n));
                        assert(r.entries_right(i, n));
                    }
                }
            }
        }
    }
    assert(s2.past_right()) by {
        assert forall|i: int| #[trigger] r2.held(i) && r2.is_oldest(i)
            implies r2.cuts[i].lo == s2.past.released by {
            if i != e {
                assert(r.is_oldest(i)) by {
                    assert forall|j: int| #[trigger] r.held(j)
                        implies r.cuts[i].number <= r.cuts[j].number by {
                        assert(r2.held(j));
                    }
                }
            } else {
                assert(r.none_held()) by {
                    assert forall|j: int| !#[trigger] r.held(j) by { if r.held(j) { assert(r2.held(j)); } }
                }
            }
        }
        assert(r2.held(e));
        assert forall|m: nat| 1 <= m <= r2.count implies #[trigger] s2.past.at.dom().contains(m) by {
            if m <= r.count { assert(s.past.at.dom().contains(m)); }
        }
    }
    assert forall|b: int| !#[trigger] r2.has(clean, b) by {}
    assert forall|i: int, b: int| r.held(i)
        implies #[trigger] r2.after_by_another(i, b) == r.after_by_another(i, b) by {
        count_after(r, r2, e, clean, i, b);
    }
    assert forall|b: int| !#[trigger] r2.after_by_another(e, b) by {
        if r2.after_by_another(e, b) {
            let j = choose|j: int| #[trigger] r2.held(j) && r2.cuts[j].number > r2.cuts[e].number
                && (r2.has(r2.cuts[j].first, b) || r2.changed_by(e, r2.cuts[j].also, b));
            assert(r.held(j));
        }
    }
    assert forall|i: int, b: int| #[trigger] s2.cut_right(i, b) by {
        assert(s.cut_right(i, b));
        if r2.held(i) {
            if i != e {
                assert(r.held(i));
                assert(r2.after_by_another(i, b) == r.after_by_another(i, b));
                assert(r2.in_cut(i, b) == r.in_cut(i, b));
                covered_same(r, r2, i, b);
                if s2.carries(i, b) {
                    let k = choose|k: int| #[trigger] r2.held(k) && r2.cuts[k].number <= r2.cuts[i].number
                        && s2.reads(k, b);
                    assert(k != e);
                    assert(r2.in_cut(k, b) == r.in_cut(k, b));
                    assert(r.held(k) && s.reads(k, b));
                }
            } else {
                count_new(w, e, clean, b);
            }
        }
    }
    assert forall|b: int| #[trigger] s2.open_right(b) by {
        assert(!r2.has(clean, b));
        assert(r2.held(e));
        assert forall|m: nat| #[trigger] s2.past.at.dom().contains(m) && s2.recent(m)
            implies m == r2.count by {
            assert(r2.held(e));
        }
    }
    assert forall|k: int, i: int| #[trigger] s2.record_right(k, i) by {
        assert(s.record_right(k, i));
        assert(0 <= k < r.records.len() && r.records[k].block is Some
            ==> r.records[k].lo < r.records[k].hi <= r.count + 1);
        if r2.held(i) && i != e {
            let b = r.records[k].block->0;
            assert(r2.after_by_another(i, b) == r.after_by_another(i, b));
        }
    }
    assert forall|k: int, i: int, j: int| #[trigger] s2.record_begins(k, i, j) by {
        assert(s.record_begins(k, i, j));
        let record = r.records[k];
        if 0 <= k < r.records.len() && record.block is Some && r2.held(i) && r2.held(j)
            && r2.cuts[i].number < record.lo <= r2.cuts[j].number < record.hi {
            assert(r.held(i) && r.held(j));
            let m = choose|m: int| #[trigger] r.held(m) && record.lo <= r.cuts[m].number <= r.cuts[j].number
                && r.in_cut(m, record.block->0);
            assert(r2.held(m) && r2.in_cut(m, record.block->0));
        }
    }
}

/// The map that was open is the new cut's: an older cut still sees it.
pub(super) proof fn count_after(r: Region, r2: Region, e: int, clean: int, i: int, b: int)
    requires
        r.shape(), no_taking(r), written(r, e), !r.held(e), r.held(i), r.cuts[i].first != r.open,
        r2 == (Region { count: r.count + 1, open: clean, ..r }),
        forall|i: int| #[trigger] r2.held(i) == (r.held(i) || i == e),
        !r2.has(clean, b),
    ensures r2.after_by_another(i, b) == r.after_by_another(i, b),
{
    if r.after_by_another(i, b) {
        if r.has(r.open, b) {
            assert(r2.held(e) && r2.has(r2.cuts[e].first, b));
        } else {
            let j = choose|j: int| #[trigger] r.held(j) && r.cuts[j].number > r.cuts[i].number
                && (r.has(r.cuts[j].first, b) || r.changed_by(i, r.cuts[j].also, b));
            assert(r2.held(j));
        }
    }
    if r2.after_by_another(i, b) {
        let j = choose|j: int| #[trigger] r2.held(j) && r2.cuts[j].number > r2.cuts[i].number
            && (r2.has(r2.cuts[j].first, b) || r2.changed_by(i, r2.cuts[j].also, b));
        if j != e { assert(r.held(j)); }
    }
}

/// The new cut, at one block.
pub(super) proof fn count_new(w: World, e: int, clean: int, b: int)
    requires
        !w.dead, w.steps > 0, w.state.rule(), no_taking(w.state.region), written(w.state.region, e),
        !w.state.region.held(e),
        w.state.files.image.dom() == ISet::<int>::full(),
        w.state.past.released <= w.state.region.cuts[e].lo <= w.state.region.count,
        forall|i: int| #[trigger] w.state.region.held(i)
            ==> w.state.region.cuts[i].number <= w.state.region.cuts[e].lo,
        !w.count(w.state.region.count + 1, clean).state.region.after_by_another(e, b),
        w.count(w.state.region.count + 1, clean).state.region.held(e),
    ensures w.count(w.state.region.count + 1, clean).state.cut_right(e, b),
{
    let s = w.state;
    let s2 = w.count(s.region.count + 1, clean).state;
    let r = s.region;
    let r2 = s2.region;
    assert(s.open_right(b));
    assert(r2.in_cut(e, b) == r.in_open(b));
    assert(s.files.image.dom().contains(b));
    assert(s2.files.now(b) == Some((s2.instant(e).content)(b)));
    let lo = r.cuts[e].lo;
    lemma_newest(r, |i: int| true);
    if !r.in_open(b) || !s.files.present.contains(b) {
        assert forall|m: nat| lo <= m <= r2.count && #[trigger] s2.past.at.dom().contains(m) implies
            (s2.past.at[m].content)(b) == (s2.instant(e).content)(b)
                && (s2.past.at[m].free.contains(b) ==> s2.instant(e).free.contains(b)) by {
            if m <= r.count {
                assert(s.past.at.dom().contains(m));
                assert(s.recent(m));
            }
        }
    }
    let n = r.newest(|i: int| true);
    if n is Some { assert(r.entry_right(n->0)); } else { assert(r.none_held()); }
}

// ---- the rest ----

/// The whole volume counts as changed, with no cut held.
pub(super) proof fn whole_keeps(s: State)
    requires
        s.rule(), s.region.none_held(), s.region.also is None,
        s.cache ==> forall|b: int| #[trigger] s.files.present.contains(b) ==> s.region.in_open(b),
    ensures with_region(s, Region { whole: s.region.count + 1, ..s.region }).rule(),
{
    let r = s.region;
    let r2 = Region { whole: r.count + 1, ..r };
    let s2 = with_region(s, r2);
    assert forall|i: int| !#[trigger] r2.held(i) by { assert(!r.held(i)); }
    recent_same(s, s2);
    assert(r2.shape());
    assert forall|b: int| #[trigger] s2.open_right(b) by {
        assert(s.open_right(b));
        assert(r2.in_open(b) == r.in_open(b));
    }
    assert forall|i: int, b: int| #[trigger] s2.cut_right(i, b) by {}
    assert forall|k: int, i: int| #[trigger] s2.record_right(k, i) by {}
    assert forall|k: int, i: int, j: int| #[trigger] s2.record_begins(k, i, j) by {}
}

/// The hole set goes once no cut with `lo` 0 is held or can come.
pub(super) proof fn holes_keep(s: State)
    requires
        s.rule(), forall|i: int| #[trigger] s.region.held(i) ==> s.region.cuts[i].lo != 0,
        !(s.region.none_held() && s.region.open_lo == 0),
    ensures with_region(s, Region { holes: Holes::Dropped, ..s.region }).rule(),
{
    let r = s.region;
    let r2 = Region { holes: Holes::Dropped, ..r };
    let s2 = with_region(s, r2);
    assert forall|i: int| #[trigger] r2.held(i) == r.held(i) by {}
    shape_of_records(r, r2);
    assert forall|i: int, b: int| r.held(i)
        implies #[trigger] r2.after_by_another(i, b) == r.after_by_another(i, b) by {
        after_named(r, r2, i, b);
    }
    recent_same(s, s2);
    records_same(s, s2);
    assert(s2.past_right()) by {
        assert forall|i: int| #[trigger] r2.held(i) && r2.is_oldest(i)
            implies r2.cuts[i].lo == s2.past.released by {
            assert(r.is_oldest(i)) by {
                assert forall|j: int| #[trigger] r.held(j) implies r.cuts[i].number <= r.cuts[j].number by {
                    assert(r2.held(j));
                }
            }
        }
        assert forall|i: int| #[trigger] r2.held(i) implies s2.past.released <= r2.cuts[i].lo by {
            assert(r.held(i));
        }
    }
    assert forall|i: int, b: int| #[trigger] s2.cut_right(i, b) by {
        assert(s.cut_right(i, b));
        if r2.held(i) {
            assert(r2.after_by_another(i, b) == r.after_by_another(i, b));
            covered_same(r, r2, i, b);
            if s2.carries(i, b) {
                let k = choose|k: int| #[trigger] r2.held(k) && r2.cuts[k].number <= r2.cuts[i].number
                    && s2.reads(k, b);
                assert(r.held(k) && s.reads(k, b));
            }
        }
    }
    assert forall|b: int| #[trigger] s2.open_right(b) by { assert(s.open_right(b)); }
}

/// Only the files change, and only where nothing rests on them: at a block
/// that is being written or that the open map has. A block that goes absent
/// is in no map that counts, and the base stays as it is where a cut leaves
/// a block to it.
pub open(super) spec fn files_allowed(s: State, files: Files) -> bool {
    let r = s.region;
    &&& files.copies == s.files.copies
    &&& !s.cache ==> files.present == s.files.present
    &&& forall|b: int| #[trigger] files.now(b) == s.files.now(b) || s.files.now(b) is None || r.has(r.open, b)
    &&& forall|b: int| r.in_open(b) || #[trigger] files.image.dom().contains(b)
    &&& forall|b: int| #[trigger] files.present.contains(b) || !s.files.present.contains(b)
        || (!r.in_open(b) && forall|i: int| #[trigger] r.held(i) ==> !r.in_cut(i, b))
    &&& forall|b: int| (#[trigger] (files.base)(b)) != (s.files.base)(b) ==> {
        &&& files.present.contains(b)
        &&& forall|i: int| #[trigger] r.held(i) && r.is_whole(i) ==> r.in_cut(i, b)
        &&& r.none_held() && r.whole > r.open_lo ==> r.in_open(b)
    }
}

pub(super) proof fn files_keep(s: State, files: Files)
    requires s.rule(), files_allowed(s, files),
    ensures (State { files, ..s }).rule(),
{
    let r = s.region;
    let s2 = State { files, ..s };
    recent_same(s, s2);
    assert forall|i: int, b: int| #[trigger] s2.cut_right(i, b) by {
        assert(s.cut_right(i, b));
        assert(files.now(b) == s.files.now(b) || s.files.now(b) is None || r.has(r.open, b));
        assert(files.present.contains(b) || !s.files.present.contains(b)
            || (!r.in_open(b) && forall|i: int| #[trigger] r.held(i) ==> !r.in_cut(i, b)));
        assert((files.base)(b) != (s.files.base)(b) ==> files.present.contains(b));
        if s2.carries(i, b) {
            let k = choose|k: int| #[trigger] r.held(k) && r.cuts[k].number <= r.cuts[i].number
                && s2.reads(k, b);
            assert(s.reads(k, b));
        }
    }
    assert forall|b: int| #[trigger] s2.open_right(b) by {
        assert(s.open_right(b));
        assert(r.in_open(b) || files.image.dom().contains(b));
        assert(files.now(b) == s.files.now(b) || s.files.now(b) is None || r.has(r.open, b));
        assert(files.present.contains(b) || !s.files.present.contains(b) || !r.in_open(b));
        assert((files.base)(b) != (s.files.base)(b) ==> files.present.contains(b));
    }
    assert forall|k: int, i: int| #[trigger] s2.record_right(k, i) by { assert(s.record_right(k, i)); }
    assert forall|k: int, i: int, j: int| #[trigger] s2.record_begins(k, i, j) by {
        assert(s.record_begins(k, i, j));
    }
}

/// More blocks are free, on a volume that notes it.
pub(super) proof fn discard_keeps(s: State, free: ISet<int>)
    requires s.rule(), !s.cache, forall|b: int| #[trigger] s.past.free.contains(b) ==> free.contains(b),
    ensures (State { past: Past { free, ..s.past }, ..s }).rule(),
{
    let r = s.region;
    let s2 = State { past: Past { free, ..s.past }, ..s };
    recent_same(s, s2);
    assert forall|i: int, b: int| #[trigger] s2.cut_right(i, b) by {
        assert(s.cut_right(i, b));
        if s2.carries(i, b) {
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

/// The discards are in memory: the rule does not speak of them.
pub(super) proof fn discards_keep(s: State, discards: Seq<ISet<int>>)
    requires s.rule(),
    ensures (State { discards, ..s }).rule(),
{
    same_view_keeps(s, State { discards, ..s });
}

/// What a state may begin as.
pub(super) proof fn begun_right(s: State)
    requires begun(s),
    ensures s.rule(), s.rest(), s.noted_right(),
{
    let r = s.region;
    assert forall|i: int| !#[trigger] r.held(i) by {
        if 0 <= i < most_held() { assert(r.cuts[i].number == 0); }
    }
    assert forall|b: int| r.in_open(b) == #[trigger] r.has(0, b) by {}
    assert(s.past.free == ISet::<int>::empty());
    assert forall|b: int| #[trigger] s.open_right(b) by {
        if r.whole == 0 {
            assert(r.in_open(b) ==> s.files.present.contains(b));
            assert(!r.in_open(b) ==> s.files.now(b) == Some((s.past.at[0].content)(b)));
        }
        if s.files.present.contains(b) && r.in_hole(b) {}
    }
    assert forall|i: int, b: int| #[trigger] s.cut_right(i, b) by {}
    assert forall|k: int, i: int| #[trigger] s.record_right(k, i) by {}
    assert forall|k: int, i: int, j: int| #[trigger] s.record_begins(k, i, j) by {}
    assert(r.shape());
    assert(s.past_right());
    assert forall|m: int| 0 <= m < map_count() && !#[trigger] r.named(m) implies s.clean(m) by {
        assert(m != 0);
        assert forall|b: int| !r.maps[m].contains(b) by { assert(!r.has(m, b)); }
        assert(r.maps[m] =~= ISet::<int>::empty());
        assert(s.discards[m] == ISet::<int>::empty());
    }
    assert forall|b: int| #[trigger] s.free_in(r.open, r.also, s.past.free, b) by {
        assert(s.discards[0] == ISet::<int>::empty());
    }
}


pub(super) proof fn same_view_after(r: Region, r2: Region, r3: Region)
    requires same_view(r, r2), same_view(r2, r3),
    ensures same_view(r, r3),
{
    assert forall|i: int| #[trigger] r3.held(i) == r.held(i) by { assert(r2.held(i) == r.held(i)); }
    assert forall|i: int| #[trigger] r.held(i) implies r3.cuts[i].number == r.cuts[i].number
        && r3.cuts[i].lo == r.cuts[i].lo by {
        assert(r2.held(i));
    }
    assert forall|i: int, b: int| r.held(i) implies #[trigger] r3.in_cut(i, b) == r.in_cut(i, b) by {
        assert(r2.held(i));
        assert(r2.in_cut(i, b) == r.in_cut(i, b));
    }
    assert forall|b: int| #[trigger] r3.in_open(b) == r.in_open(b) by {
        assert(r2.in_open(b) == r.in_open(b));
    }
    assert forall|i: int, b: int| r.held(i)
        implies #[trigger] r3.after_by_another(i, b) == r.after_by_another(i, b) by {
        assert(r2.held(i));
        assert(r2.after_by_another(i, b) == r.after_by_another(i, b));
    }
    if r.none_held() { assert forall|i: int| !#[trigger] r2.held(i) by { assert(!r.held(i)); } }
}

}
