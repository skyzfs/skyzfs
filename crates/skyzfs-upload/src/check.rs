//! The check before each cut (the lead's Q1, Q5 and Q6 of M2.4b, decided
//! 2026-11-17): what head's row and head's commit say of the cut being
//! uploaded.

use skynbd_types::CommitHash;
use skyzfs_local::inplace::Approved;

use crate::local::{CacheBase, Uploadable};
use crate::row::Row;

/// How a cut is uploaded, which the status shows for each (Q6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// The cut holds what changed since the cut the intent map names as
    /// committed, and is uploaded onto it: the row names that cut.
    Delta,
    /// The cut holds the whole volume: the first of a cut state begun
    /// with nothing known, or the first after a mismatch. It needs no
    /// base.
    Whole,
}

/// Why the row or head does not hold what the held cuts were made
/// against, which the status shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mismatch {
    /// A cut that holds part of the volume, and no row: nothing it could
    /// be a change of is in object storage.
    NoRow,
    /// The row names another cut than the one the intent map names as
    /// committed: another state's, or another number of the same state.
    /// Among these, a cut of the same state with a higher number than the
    /// map's (left only by a power cut between a commit and the map's
    /// header reaching the disk) is a mismatch too (the lead's Q8, open).
    NotTheBase,
    /// Head's commit is not the row's: not the commit the row names, or
    /// one with a group where there is no row. Something other than this
    /// uploader moved head (an operator's rollback, another writer), and
    /// the uploader does not move it on its own (Q5). Under a row of
    /// version 1, head moved where its group is not the row's.
    HeadMoved,
    /// A cut of part of the volume, and a row of version 1 (written by a
    /// daemon from before F1) that names its base, with head's group the
    /// row's: the delta would have gone up before F1, but the row names no
    /// commit, so head is not known to be the commit the base went up as
    /// (N3 of the review of #134; the lead's decision, 2026-11-24). This
    /// is the first delta after an upgrade. It is refused as any mismatch
    /// is, and the next cut goes up whole and writes version 2. Where
    /// head's group is not the row's, head moved, and the mismatch is
    /// [`Mismatch::HeadMoved`], as before F1.
    RowV1,
    /// The row cannot be read (`row::RowError`): it is not overwritten.
    Unreadable,
}

impl Mismatch {
    /// The reason in a few words, for the status.
    pub fn said(self) -> &'static str {
        match self {
            Mismatch::NoRow => "no row",
            Mismatch::NotTheBase => "the row names another cut",
            Mismatch::HeadMoved => "head's commit is not the row's",
            Mismatch::RowV1 => "the row names no commit",
            Mismatch::Unreadable => "the row cannot be read",
        }
    }
}

/// What the check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The row names the cut being uploaded: its commit had landed before
    /// the daemon let it go. Let it go, and upload nothing.
    Committed,
    /// Upload the cut, by this rule.
    Upload(Rule),
    /// Abandon every held cut, so that the next cut holds the whole
    /// volume.
    Mismatch(Mismatch),
}

/// The check of `cut`, the cut being uploaded, against head's row as
/// read and head's commit, `head`, and its group, `head_group` (`None`
/// for a commit with no group), in this order:
///
/// 1. the row names the cut (its state, number and group): it is
///    committed, whatever commit the row names;
/// 2. a cut that holds the whole volume is uploaded when head's commit is
///    the row's, whatever cut the row names, or, with no row, when head's
///    commit has no group; or, on a `cache` volume an operator rebased
///    (M3.8 Q8), when head is the base and the head the operator approved,
///    and the row is the row approved with it ([`approved_row`]), whatever
///    cut it names;
/// 3. a cut that holds part of the volume is uploaded when the row names
///    the cut the intent map names as committed, and head's commit is the
///    row's;
/// 4. else a mismatch, and a row that cannot be read is always one.
///
/// Head's commit is the row's where it is the commit the row names (F1
/// of the review of #122). A row of version 1 names no commit, and the
/// check reads it as the lead decided (2026-11-19):
/// a whole cut, which holds every block and builds on nothing, is
/// uploaded onto it where head's group is the row's, as every row was
/// judged before F1, and its commit writes a row of version 2; a cut of
/// part of the volume is never put onto it, for its delta would rest on
/// a history the row does not name ([`Mismatch::RowV1`] where head's
/// group is the row's, [`Mismatch::HeadMoved`] where it is not), and the
/// held cuts are abandoned so that the next goes up whole.
pub fn judge(cut: &Uploadable, row: &Row, head: CommitHash, head_group: Option<u64>) -> Verdict {
    judge_with(cut, row, head, head_group, JudgeMutants::default())
}

/// Defects [`judge`]'s rebase rule is not to have, each a bit a test
/// plants to see that some test catches it (M3.8 Q8).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct JudgeMutants(pub(crate) u8);

impl JudgeMutants {
    /// The row read is not compared with the approved row.
    pub(crate) const ROW_NOT_COMPARED: u8 = 1 << 0;
    /// Head is not compared with the approved head.
    pub(crate) const HEAD_NOT_COMPARED: u8 = 1 << 1;
    /// Head need not be the base (the descent `Base`).
    pub(crate) const BASE_NOT_REQUIRED: u8 = 1 << 2;
    /// The rule takes a cut of part of the volume too.
    pub(crate) const ANY_CUT: u8 = 1 << 3;

    fn has(self, bit: u8) -> bool {
        self.0 & bit != 0
    }
}

/// Whether `row`, as read, is the row an operator's rebase approved,
/// `approved` (M3.8 Q8): both absent, or both naming the same cut, the
/// same commit and the same token. An unreadable row is no row approved.
pub fn approved_row(row: &Row, approved: &Approved) -> bool {
    match (row, approved.row) {
        (Row::Absent, None) => true,
        (Row::Named(named), Some(approved)) => {
            named.cut == approved.cut
                && named.commit == approved.commit
                && named.token == approved.token
        }
        _ => false,
    }
}

/// Whether the rebase's narrow whole rule takes `cut` (M3.8 Q8, finding
/// 2): a `cache` volume whose header is marked "rebased", head its base
/// and the approved head, and the row the approved row.
fn rebase_rule(cut: &Uploadable, row: &Row, head: CommitHash, mutants: JudgeMutants) -> bool {
    let Some(cache) = cut.cache else {
        return false;
    };
    let Some(approved) = cache.rebased else {
        return false;
    };
    (cut.whole || mutants.has(JudgeMutants::ANY_CUT))
        && (head == cache.base || mutants.has(JudgeMutants::BASE_NOT_REQUIRED))
        && (head == approved.head || mutants.has(JudgeMutants::HEAD_NOT_COMPARED))
        && (approved_row(row, &approved) || mutants.has(JudgeMutants::ROW_NOT_COMPARED))
}

/// [`judge`], with `mutants` planted.
pub(crate) fn judge_with(
    cut: &Uploadable,
    row: &Row,
    head: CommitHash,
    head_group: Option<u64>,
    mutants: JudgeMutants,
) -> Verdict {
    let named = match row {
        Row::Unreadable(_) => return Verdict::Mismatch(Mismatch::Unreadable),
        Row::Absent => None,
        Row::Named(named) => Some(*named),
    };
    if named.map(|named| named.cut) == Some(cut.row()) {
        return Verdict::Committed;
    }
    // Whether head's commit is the row's: by the commit the row names, or,
    // for a row of version 1, by its group alone.
    let head_is_the_rows = match named {
        None => head_group.is_none(),
        Some(named) => match named.commit {
            Some(commit) => commit == head,
            None => head_group == Some(named.cut.group),
        },
    };
    if rebase_rule(cut, row, head, mutants) {
        return Verdict::Upload(Rule::Whole);
    }
    if cut.whole {
        return if head_is_the_rows {
            Verdict::Upload(Rule::Whole)
        } else {
            Verdict::Mismatch(Mismatch::HeadMoved)
        };
    }
    match named {
        None => Verdict::Mismatch(Mismatch::NoRow),
        Some(named) if Some(named.cut) != cut.base => Verdict::Mismatch(Mismatch::NotTheBase),
        // A row of version 1 whose group is head's: only the commit it
        // does not name stands between the cut and a delta (N3).
        Some(named) if named.commit.is_none() && head_is_the_rows => {
            Verdict::Mismatch(Mismatch::RowV1)
        }
        Some(named) if named.commit != Some(head) => Verdict::Mismatch(Mismatch::HeadMoved),
        Some(_) => Verdict::Upload(Rule::Delta),
    }
}

/// Whether head descends from a `cache` volume's base, exactly (M3.1c,
/// the lead's ruling after the review's vet, comment 213052078 on
/// b557b740): what makes a cut of its present blocks, committed onto
/// head, the volume. The absent blocks of a `cache` volume hold its
/// base's content; a cut of it holds present blocks only and goes onto
/// head, so head's absent blocks must be the base's, which holds only
/// where head was made from this image's own history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Descent {
    /// Head is the base.
    Base,
    /// Head is the commit of the cut the present map records as pending
    /// onto the base: the row names that cut, its token, and head as its
    /// commit, and head's parent is the base. Its commit landed and the base was not
    /// advanced to it (a death, or a failed write, between the head swap
    /// and the base's sync). The base is advanced to head before
    /// anything else.
    Pending(CommitHash),
    /// Neither: head was not made from this image's history as the
    /// present map knows it (another writer, an operator's rollback, a
    /// node restored from an older snapshot of its disk, a copied
    /// volume). Uploads and eviction stop, with the reason.
    None,
}

/// How head, `head`, whose parent is `head_parent` (`None` for a commit
/// with none), stands to `cache`, the present map's base and pending
/// cut, under head's row as read ([`Descent`]). No history is read: the
/// pending cut, recorded and synced before each head swap, is what
/// names the one commit that may stand between the base and head.
///
/// The row's token must be the pending cut's (S1 of #207's review): the
/// cut's identity alone is shared by another live instance of the
/// volume, which recorded the same cut and swapped its own commit in. A
/// pending cut with no token (recorded by a daemon before the token)
/// matches only a row with none.
pub fn descent(
    cache: &CacheBase,
    row: &Row,
    head: CommitHash,
    head_parent: Option<CommitHash>,
) -> Descent {
    if head == cache.base {
        return Descent::Base;
    }
    let Some(pending) = cache.pending else {
        return Descent::None;
    };
    match row {
        Row::Named(named)
            if named.cut == pending.cut
                && named.token == pending.token
                && named.commit == Some(head)
                && head_parent == Some(cache.base) =>
        {
            Descent::Pending(head)
        }
        _ => Descent::None,
    }
}

#[cfg(test)]
mod tests {
    use skyzfs_local::inplace::{ApprovedRow, CommittedCut, PendingCut};

    use super::*;
    use crate::row::{Named, RowError};

    const STATE: [u8; 16] = *b"the cut state...";
    const OLD: [u8; 16] = *b"an older state..";

    const BASE: CommittedCut = CommittedCut {
        state: STATE,
        number: 4,
        group: 40,
    };

    /// Cut 5 of group 50, onto the base cut 4 of group 40.
    fn delta() -> Uploadable {
        Uploadable {
            state: STATE,
            number: 5,
            group: 50,
            whole: false,
            itself: true,
            base: Some(BASE),
            cache: None,
            rewound: 0,
            rewind_drops: 0,
        }
    }

    fn whole() -> Uploadable {
        Uploadable {
            whole: true,
            ..delta()
        }
    }

    /// The commit of the cut of group `group` in these tests.
    fn commit_of(group: u64) -> CommitHash {
        [group as u8; 32]
    }

    /// Head at the commit of the cut of group `group`: the row's, where
    /// the row names that cut.
    fn head(group: u64) -> (CommitHash, Option<u64>) {
        (commit_of(group), Some(group))
    }

    /// Head at another commit with group `group`: another writer's, or a
    /// rollback to a snapshot of another cut with that group (n1 and n2
    /// of the review of #122).
    fn other(group: u64) -> (CommitHash, Option<u64>) {
        ([group as u8 ^ 0xff; 32], Some(group))
    }

    /// Head at a commit with no group.
    const NO_GROUP: (CommitHash, Option<u64>) = ([0xee; 32], None);

    /// A row of version 2 that names the cut and its commit.
    fn named(state: [u8; 16], number: u64, group: u64) -> Row {
        Row::Named(Named {
            cut: CommittedCut {
                state,
                number,
                group,
            },
            commit: Some(commit_of(group)),
            token: None,
        })
    }

    /// A row of version 1, which names no commit.
    fn named_v1(state: [u8; 16], number: u64, group: u64) -> Row {
        Row::Named(Named {
            cut: CommittedCut {
                state,
                number,
                group,
            },
            commit: None,
            token: None,
        })
    }

    fn judged(cut: &Uploadable, row: &Row, (commit, group): (CommitHash, Option<u64>)) -> Verdict {
        judge(cut, row, commit, group)
    }

    /// (a) first: a row that names the cut is its commit, whatever head
    /// says, whether the cut is whole or not, and whatever commit the row
    /// names.
    #[test]
    fn a_row_naming_the_cut_being_uploaded_says_it_is_committed() {
        for cut in [delta(), whole()] {
            for at in [head(50), head(40), other(50), NO_GROUP] {
                for row in [named(STATE, 5, 50), named_v1(STATE, 5, 50)] {
                    assert_eq!(
                        judged(&cut, &row, at),
                        Verdict::Committed,
                        "{cut:?}, {row:?}, head {at:?}"
                    );
                }
            }
        }
    }

    /// The row names the cut by its state, its number and its group; one
    /// that differs in any of them is not the cut.
    #[test]
    fn a_row_differing_from_the_cut_in_anything_is_not_its_commit() {
        for row in [named(OLD, 5, 50), named(STATE, 6, 50), named(STATE, 5, 51)] {
            assert_ne!(
                judged(&delta(), &row, head(50)),
                Verdict::Committed,
                "{row:?}"
            );
            assert_ne!(
                judged(&whole(), &row, head(50)),
                Verdict::Committed,
                "{row:?}"
            );
        }
    }

    #[test]
    fn a_cut_of_part_of_the_volume_is_uploaded_onto_the_base_the_row_names() {
        assert_eq!(
            judged(&delta(), &named(STATE, 4, 40), head(40)),
            Verdict::Upload(Rule::Delta)
        );
        // The base made by another state: a start that did not take up
        // the cut state counts what the intent map names against it.
        let other_base = Uploadable {
            base: Some(CommittedCut {
                state: OLD,
                number: 9,
                group: 30,
            }),
            ..delta()
        };
        assert_eq!(
            judged(&other_base, &named(OLD, 9, 30), head(30)),
            Verdict::Upload(Rule::Delta)
        );
    }

    #[test]
    fn a_cut_of_part_of_the_volume_against_another_row_is_a_mismatch() {
        let cases = [
            (Row::Absent, NO_GROUP, Mismatch::NoRow),
            (Row::Absent, head(40), Mismatch::NoRow),
            (named(OLD, 4, 40), head(40), Mismatch::NotTheBase),
            (named(STATE, 3, 30), head(30), Mismatch::NotTheBase),
            // Q8: our own later cut that the map does not name.
            (named(STATE, 6, 60), head(60), Mismatch::NotTheBase),
            (named(STATE, 4, 40), head(41), Mismatch::HeadMoved),
            (named(STATE, 4, 40), NO_GROUP, Mismatch::HeadMoved),
            // n2 of the review of #122: head at another commit of the
            // row's group.
            (named(STATE, 4, 40), other(40), Mismatch::HeadMoved),
            // A row of version 1 names no commit: no delta onto it. Where
            // head's group is the row's, that is all that stands in the
            // way (N3 of the review of #134); where it is not, head moved.
            (named_v1(STATE, 4, 40), head(40), Mismatch::RowV1),
            (named_v1(STATE, 4, 40), other(40), Mismatch::RowV1),
            (named_v1(STATE, 4, 40), head(41), Mismatch::HeadMoved),
            (named_v1(STATE, 4, 40), NO_GROUP, Mismatch::HeadMoved),
            (named_v1(OLD, 4, 40), head(40), Mismatch::NotTheBase),
        ];
        for (row, at, why) in cases {
            assert_eq!(
                judged(&delta(), &row, at),
                Verdict::Mismatch(why),
                "{row:?}, head {at:?}"
            );
        }
        let no_base = Uploadable {
            base: None,
            ..delta()
        };
        assert_eq!(
            judged(&no_base, &named(STATE, 4, 40), head(40)),
            Verdict::Mismatch(Mismatch::NotTheBase)
        );
    }

    /// Q6: a whole cut needs no base. It is uploaded when head's commit is
    /// the row's whatever the row names, and with no row when head's
    /// commit has no group. Under a row of version 1, head's commit is
    /// the row's where its group is.
    #[test]
    fn a_whole_cut_is_uploaded_onto_the_rows_commit_whatever_the_row_names() {
        for row in [named(STATE, 4, 40), named(OLD, 9, 40), named(STATE, 7, 40)] {
            assert_eq!(
                judged(&whole(), &row, head(40)),
                Verdict::Upload(Rule::Whole),
                "{row:?}"
            );
        }
        for at in [head(40), other(40)] {
            assert_eq!(
                judged(&whole(), &named_v1(STATE, 4, 40), at),
                Verdict::Upload(Rule::Whole),
                "a row of version 1, head {at:?}"
            );
        }
        assert_eq!(
            judged(&whole(), &Row::Absent, NO_GROUP),
            Verdict::Upload(Rule::Whole)
        );
        let no_base = Uploadable {
            base: None,
            ..whole()
        };
        assert_eq!(
            judged(&no_base, &Row::Absent, NO_GROUP),
            Verdict::Upload(Rule::Whole)
        );
    }

    #[test]
    fn a_whole_cut_onto_a_head_that_is_not_the_rows_is_a_mismatch() {
        let cases = [
            (named(STATE, 4, 40), head(41)),
            (named(STATE, 4, 40), NO_GROUP),
            // n2's case under a whole cut.
            (named(STATE, 4, 40), other(40)),
            (Row::Absent, head(1)),
            (named_v1(STATE, 4, 40), head(41)),
            (named_v1(STATE, 4, 40), NO_GROUP),
        ];
        for (row, at) in cases {
            assert_eq!(
                judged(&whole(), &row, at),
                Verdict::Mismatch(Mismatch::HeadMoved),
                "{row:?}, head {at:?}"
            );
        }
    }

    #[test]
    fn a_row_that_cannot_be_read_is_always_a_mismatch() {
        let row = Row::Unreadable(RowError::Version(4));
        for cut in [delta(), whole()] {
            for at in [head(40), head(50), other(40), NO_GROUP] {
                assert_eq!(
                    judged(&cut, &row, at),
                    Verdict::Mismatch(Mismatch::Unreadable)
                );
            }
        }
    }

    /// M3.1c: head descends from a `cache` volume's base where it is the
    /// base, or the row's commit of the pending cut with the base as its
    /// parent; nothing else does, whatever the row.
    #[test]
    fn head_descends_from_the_base_only_as_its_pending_cut_says() {
        let base = commit_of(40);
        let next = commit_of(50);
        let pending = CommittedCut {
            state: STATE,
            number: 5,
            group: 50,
        };
        const TOKEN: [u8; 16] = *b"the pending tokn";
        let with = CacheBase {
            base,
            pending: Some(PendingCut {
                cut: pending,
                token: Some(TOKEN),
            }),
            rebased: None,
        };
        let without = CacheBase {
            base,
            pending: None,
            rebased: None,
        };
        let row_with = |cut: CommittedCut, commit: Option<CommitHash>, token: Option<[u8; 16]>| {
            Row::Named(Named { cut, commit, token })
        };
        let row =
            |cut: CommittedCut, commit: Option<CommitHash>| row_with(cut, commit, Some(TOKEN));
        let other_cut = CommittedCut {
            number: 6,
            ..pending
        };
        // Head is the base, whatever the row and the pending cut.
        for cache in [with, without] {
            for r in [Row::Absent, row(BASE, Some(base)), row(pending, Some(next))] {
                assert_eq!(descent(&cache, &r, base, None), Descent::Base);
            }
        }
        // The pending cut's commit, onto the base.
        assert_eq!(
            descent(&with, &row(pending, Some(next)), next, Some(base)),
            Descent::Pending(next)
        );
        let none = [
            // No cut pending.
            (without, row(pending, Some(next)), next, Some(base)),
            // Another cut named.
            (with, row(other_cut, Some(next)), next, Some(base)),
            // The row names another commit as the cut's: head moved.
            (with, row(pending, Some(commit_of(60))), next, Some(base)),
            // A row of version 1 names no commit.
            (with, row(pending, None), next, Some(base)),
            // Another token: another instance's swap of the same cut.
            (
                with,
                row_with(pending, Some(next), Some(*b"another instance")),
                next,
                Some(base),
            ),
            // No token: a complete volume's row, or one of before it.
            (with, row_with(pending, Some(next), None), next, Some(base)),
            // Head's parent is not the base: two commits, or another
            // history.
            (with, row(pending, Some(next)), next, Some(commit_of(45))),
            (with, row(pending, Some(next)), next, None),
            (with, Row::Absent, next, Some(base)),
            (
                with,
                Row::Unreadable(RowError::Version(4)),
                next,
                Some(base),
            ),
        ];
        for (cache, r, head, parent) in none {
            assert_eq!(
                descent(&cache, &r, head, parent),
                Descent::None,
                "{cache:?} {r:?} {parent:?}"
            );
        }
        // A pending cut recorded with no token (present map version 2)
        // matches a row with none, and not one with a token.
        let untokened = CacheBase {
            base,
            pending: Some(PendingCut {
                cut: pending,
                token: None,
            }),
            rebased: None,
        };
        assert_eq!(
            descent(
                &untokened,
                &row_with(pending, Some(next), None),
                next,
                Some(base)
            ),
            Descent::Pending(next)
        );
        assert_eq!(
            descent(&untokened, &row(pending, Some(next)), next, Some(base)),
            Descent::None
        );
    }

    /// M3.8 Q8's narrow whole rule: the first whole cut after a discard
    /// goes up where head is the base and the approved head, and the row
    /// is the approved row, whatever cut it names; with another row,
    /// another head, a cut of part of the volume, or no mark, the rules
    /// are as before. Each of the rule's three conditions, and its
    /// limit to a whole cut, is held by a test that its mutant fails.
    #[test]
    fn a_rebased_volume_uploads_its_whole_cut_onto_the_approved_head_and_row_only() {
        // Head H, which an operator's rollback made of an older cut's
        // snapshot: its group is 30, and the row still names cut 4 with
        // its commit (not H).
        let h: CommitHash = [0x4e; 32];
        let h_group = Some(30);
        let r = Named {
            cut: BASE,
            commit: Some(commit_of(40)),
            token: Some(*b"the old token..."),
        };
        let approved_r = Approved {
            head: h,
            row: Some(ApprovedRow {
                cut: r.cut,
                commit: r.commit,
                token: r.token,
            }),
        };
        let cache = |base: CommitHash, rebased: Option<Approved>| {
            Some(CacheBase {
                base,
                pending: None,
                rebased,
            })
        };
        // The first cut of a new state: whole, onto nothing.
        let first = |c| Uploadable {
            base: None,
            cache: c,
            ..whole()
        };
        let rebased = first(cache(h, Some(approved_r)));
        let row_r = Row::Named(r);
        let all = JudgeMutants::default();
        let verdict = |cut: &Uploadable, row: &Row, head, mutants| {
            judge_with(cut, row, head, h_group, mutants)
        };
        let upload = Verdict::Upload(Rule::Whole);
        let moved = Verdict::Mismatch(Mismatch::HeadMoved);
        // With the mark and the row R.
        assert_eq!(verdict(&rebased, &row_r, h, all), upload);
        // Absent where the approval read none, with head's group.
        let approved_none = Approved { head: h, row: None };
        let absent = first(cache(h, Some(approved_none)));
        assert_eq!(verdict(&absent, &Row::Absent, h, all), upload);
        assert_eq!(verdict(&absent, &row_r, h, all), moved);
        assert_eq!(verdict(&rebased, &Row::Absent, h, all), moved);
        // Without the mark, today's rule: head is not the row's commit.
        let unmarked = first(cache(h, None));
        assert_eq!(verdict(&unmarked, &row_r, h, all), moved);
        // Another row: the first commit landed (the re-vet's sequence:
        // its advance lost, head rolled back to H), or a row that differs
        // from R in its cut, its commit or its token.
        let landed = Named {
            cut: CommittedCut {
                state: STATE,
                number: 1,
                group: 50,
            },
            commit: Some(commit_of(50)),
            token: Some(*b"the first token."),
        };
        let others = [
            landed,
            Named {
                cut: CommittedCut { number: 3, ..r.cut },
                ..r
            },
            Named {
                commit: Some(commit_of(41)),
                ..r
            },
            Named { token: None, ..r },
        ];
        for other in others {
            let row = Row::Named(other);
            assert_eq!(verdict(&rebased, &row, h, all), moved, "{other:?}");
            let caught = JudgeMutants(JudgeMutants::ROW_NOT_COMPARED);
            assert_eq!(verdict(&rebased, &row, h, caught), upload, "{other:?}");
        }
        // An unreadable row stays a mismatch, mutant or not.
        let unreadable = Row::Unreadable(RowError::Version(4));
        for mutants in [all, JudgeMutants(JudgeMutants::ROW_NOT_COMPARED)] {
            assert_eq!(
                verdict(&rebased, &unreadable, h, mutants),
                Verdict::Mismatch(Mismatch::Unreadable)
            );
        }
        // Head is not the base: it moved after the approval (which the
        // driver stops at, as no descent, before it judges).
        let elsewhere = [0x51; 32];
        assert_eq!(verdict(&rebased, &row_r, elsewhere, all), moved);
        let caught =
            JudgeMutants(JudgeMutants::BASE_NOT_REQUIRED | JudgeMutants::HEAD_NOT_COMPARED);
        assert_eq!(verdict(&rebased, &row_r, elsewhere, caught), upload);
        // Head is the base and not the approved head: a map whose base
        // moved on and kept the mark.
        let moved_on = first(cache(elsewhere, Some(approved_r)));
        assert_eq!(verdict(&moved_on, &row_r, elsewhere, all), moved);
        let caught = JudgeMutants(JudgeMutants::HEAD_NOT_COMPARED);
        assert_eq!(verdict(&moved_on, &row_r, elsewhere, caught), upload);
        // The approved head and not the base: an approval the base never
        // took.
        let not_taken = first(cache(elsewhere, Some(approved_r)));
        assert_eq!(verdict(&not_taken, &row_r, h, all), moved);
        let caught = JudgeMutants(JudgeMutants::BASE_NOT_REQUIRED);
        assert_eq!(verdict(&not_taken, &row_r, h, caught), upload);
        // A cut of part of the volume keeps today's rules.
        let part = Uploadable {
            whole: false,
            ..rebased
        };
        assert_eq!(
            verdict(&part, &row_r, h, all),
            Verdict::Mismatch(Mismatch::NotTheBase)
        );
        let caught = JudgeMutants(JudgeMutants::ANY_CUT);
        assert_eq!(verdict(&part, &row_r, h, caught), upload);
        // A row naming the cut is still its commit first.
        let named_cut = Row::Named(Named {
            cut: rebased.row(),
            ..r
        });
        assert_eq!(verdict(&rebased, &named_cut, h, all), Verdict::Committed);
    }
}
