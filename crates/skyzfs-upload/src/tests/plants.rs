//! The plants of step f4 (the daemon plan's §5.2): each set in turn, and
//! the check the plan names must fail under it, with the failure named
//! here. The same checks pass with no plant set (their own tests), so each
//! failure here is the plant's.

use crate::mark::tests::{
    check_a_commits_reply_lost, check_a_foreign_mark, check_a_fork_past_the_mark,
    check_a_kill_between_s_prime_and_the_publish, check_a_refusal_is_sticky,
    check_accept_refs_proves_the_key, check_accept_refs_while_the_mark_moves, check_below_the_mark,
    check_commits_since_the_mark, check_no_verdict_records_nothing, check_pins_are_not_the_rows,
    check_same_seq_another_body, check_undone_publish_and_retire, Lost,
};
use crate::plant::{plant, Plant};

use super::held::{check_a_refusal_holds_the_uploads, check_writes_held_at_the_bound};
use super::sweep::{
    check_a_failed_mark_write_then_the_same_publish, check_a_failed_walk_in_the_start_window,
    check_a_fork_in_the_start_window, check_a_late_publish_after_the_next_rows_write,
    check_a_late_reply_keeps_the_newer_mark, check_a_renewal_during_a_commits_read,
    check_a_renewal_during_the_sweeps_read, check_a_reply_already_read_keeps_s_prime,
    check_a_restart_on_a_dropped_publish, check_a_write_on_the_marks_version_keeps_s_prime,
    check_accept_refs_on_a_dropped_publish, check_no_verdict_at_the_sweep_records_nothing,
    check_pins_are_not_the_rows_at_the_sweep, check_the_mark_is_written_before_the_first_delete,
};

/// Run `check` with `which` planted: it must fail, and with the failure
/// named by `expect` (a part of its message), so that each plant's reason
/// stays pinned and not any failure will do.
fn caught(which: Plant, check: impl FnOnce() -> Result<(), String>, expect: &str) {
    let planted = plant(which);
    let got = check();
    drop(planted);
    match got {
        Err(why) => {
            assert!(
                why.contains(expect),
                "{which:?} failed, but not as expected ({expect:?}): {why}"
            );
            eprintln!("{which:?} caught: {why}");
        }
        Ok(()) => panic!("{which:?} was not caught"),
    }
}

/// P27 `mark-memory-only`, caught by D-T14 (a): no file, so nothing of
/// the refusal is on disk, and a restart has no mark.
#[test]
fn p27_mark_memory_only_is_caught_by_d_t14_a() {
    caught(
        Plant::MarkMemoryOnly,
        check_below_the_mark,
        "no refs.mark on disk",
    );
}

/// P30 `mark-seq-only`, caught by D-T14 (b): the fork is admitted.
#[test]
fn p30_mark_seq_only_is_caught_by_d_t14_b() {
    caught(
        Plant::MarkSeqOnly,
        check_a_fork_past_the_mark,
        "a renewal on the fork: Ok(()), not refused by rule 3",
    );
}

/// P30 at a start, caught by D-T14 (h): 257 commits taken as descending.
#[test]
fn p30_mark_seq_only_is_caught_by_d_t14_h() {
    caught(
        Plant::MarkSeqOnly,
        || check_commits_since_the_mark(super::super::mark::WALK_LIMIT + 1, false),
        "257 commits: Passed",
    );
}

/// P31 `mark-same-seq-any-body`, caught by D-T14 (c).
#[test]
fn p31_mark_same_seq_any_body_is_caught_by_d_t14_c() {
    caught(
        Plant::MarkSameSeqAnyBody,
        check_same_seq_another_body,
        "a renewal on the other body: Ok(()), not refused by rule 2",
    );
}

/// P32 `mark-no-rows`, caught by D-T14 (d).
#[test]
fn p32_mark_no_rows_is_caught_by_d_t14_d() {
    caught(
        Plant::MarkNoRows,
        check_undone_publish_and_retire,
        "a renewal on the undone publish: Ok(()), not refused by rule 4",
    );
}

/// P33 `refusal-not-sticky`, caught by D-T14 (e).
#[test]
fn p33_refusal_not_sticky_is_caught_by_d_t14_e() {
    caught(
        Plant::RefusalNotSticky,
        check_a_refusal_is_sticky,
        "a renewal on the good version after the refusal: Ok(())",
    );
}

/// P34 `refusal-stops-serve`, caught by D-T14 (f): the uploads stop for
/// good, and do not come back after `accept-refs`.
#[test]
fn p34_refusal_stops_serve_is_caught_by_d_t14_f() {
    caught(
        Plant::RefusalStopsServe,
        check_a_refusal_holds_the_uploads,
        "the uploads after the refusal: Stopped(",
    );
}

/// P35 `mark-foreign-kept` (the clone's half), caught by D-T14 (g).
#[test]
fn p35_mark_foreign_kept_is_caught_by_d_t14_g() {
    caught(
        Plant::MarkForeignKept,
        check_a_foreign_mark,
        "another volume: create kept it: Ok(Own)",
    );
}

/// P38 `refusal-on-store-error`, caught by D-T14 (i).
#[test]
fn p38_refusal_on_store_error_is_caught_by_d_t14_i() {
    caught(
        Plant::RefusalOnStoreError,
        check_no_verdict_records_nothing,
        "backend error: connection reset: a refusal recorded",
    );
}

/// P39 `inflight-not-settled`, caught by D-T14 (d), the publish landed:
/// the start reads a version past the one S′ was admitted on. Where it did
/// not land, the start reads that version, and S′ is rightly kept there
/// (P-G9).
#[test]
fn p39_inflight_not_settled_is_caught_by_d_t14_d() {
    caught(
        Plant::InflightNotSettled,
        || check_a_kill_between_s_prime_and_the_publish(true),
        "not settled at the start: inflight Some(",
    );
}

/// P40 `rows-digest-has-pins`, caught by D-T14 (j).
#[test]
fn p40_rows_digest_has_pins_is_caught_by_d_t14_j() {
    caught(
        Plant::RowsDigestHasPins,
        check_pins_are_not_the_rows,
        "node A's write after node B's pin: refs version refused by this node's mark: \
         refs refused: rule 4",
    );
}

/// P-D7 `refusal-says-no-check`, caught by D-T14 (f): the writes go into
/// the reserve.
#[test]
fn p_d7_refusal_says_no_check_is_caught_by_d_t14_f() {
    caught(
        Plant::RefusalSaysNoCheck,
        check_writes_held_at_the_bound,
        "a write past the bound was not held",
    );
}

/// P-D11 `inflight-commit-not-accepted`, caught by D-T14 (k): the renewal
/// after the lost reply refused by rule 3, and a refusal recorded.
#[test]
fn p_d11_inflight_commit_not_accepted_is_caught_by_d_t14_k() {
    caught(
        Plant::InflightCommitNotAccepted,
        || check_a_commits_reply_lost(Lost::Applied),
        "the renewal after the lost reply: refs version refused by this node's mark: \
         refs refused: rule 3",
    );
}

/// P-D12 `accept-mac-unchecked`, caught by D-T14 (l).
#[test]
fn p_d12_accept_mac_unchecked_is_caught_by_d_t14_l() {
    caught(
        Plant::AcceptMacUnchecked,
        check_accept_refs_proves_the_key,
        "a wrong key's answer: Ok(())",
    );
}

/// P-D13 `accept-challenge-reused`, caught by D-T14 (l).
#[test]
fn p_d13_accept_challenge_reused_is_caught_by_d_t14_l() {
    caught(
        Plant::AcceptChallengeReused,
        check_accept_refs_proves_the_key,
        "the right answer sent twice: Ok(())",
    );
}

/// P-D14 `accept-over-a-moving-mark`, caught by D-T14 (l), the mark
/// moving: the answer puts the mark back over a commit that landed.
#[test]
fn p_d14_accept_over_a_moving_mark_is_caught_by_d_t14_l() {
    caught(
        Plant::AcceptOverAMovingMark,
        check_accept_refs_while_the_mark_moves,
        "an answer over a commit that landed: Ok(())",
    );
}

/// P38 `refusal-on-store-error`, the sweep's half (M4.5g), caught by test
/// 17 (i) at the sweep: a store error on the refs GET of the sweep's check
/// recorded as a refusal.
#[test]
fn p38_refusal_on_store_error_is_caught_at_the_sweep() {
    caught(
        Plant::RefusalOnStoreError,
        check_no_verdict_at_the_sweep_records_nothing,
        "backend error: connection reset: a refusal recorded",
    );
}

/// P40 `rows-digest-has-pins`, the sweep's half (M4.5g), caught by test
/// 17 (j) at the sweep: node B's pin refused by rule 4 at the sweep's
/// check.
#[test]
fn p40_rows_digest_has_pins_is_caught_at_the_sweep() {
    caught(
        Plant::RowsDigestHasPins,
        check_pins_are_not_the_rows_at_the_sweep,
        "the sweep after node B's pin: Some(Refused(\"refs refused: rule 4",
    );
}

/// P-G1 `sweep-mark-unwritten` (M4.5g), caught by test 14 at the sweep's
/// check: `refs.mark` on disk at the sweep's first DELETE is behind the
/// version swept.
#[test]
fn p_g1_sweep_mark_unwritten_is_caught_by_test_14() {
    caught(
        Plant::SweepMarkUnwritten,
        check_the_mark_is_written_before_the_first_delete,
        "the mark on disk at the first DELETE: seq Some(",
    );
}

/// P-G3 `moved-mark-refused` (M4.5g, B1), caught at the sweep: a renewal
/// that lands during the sweep's read has the version read refused by
/// rule 1.
#[test]
fn p_g3_moved_mark_refused_is_caught_at_the_sweep() {
    caught(
        Plant::MovedMarkRefused,
        check_a_renewal_during_the_sweeps_read,
        "a renewal during the sweep's read: the sweep Some(Refused(\"refs refused: rule 1",
    );
}

/// P-G3 `moved-mark-refused` (M4.5g, B1), caught on the write path: a
/// renewal that lands during a commit's read has the commit refused by
/// rule 1.
#[test]
fn p_g3_moved_mark_refused_is_caught_on_the_write_path() {
    caught(
        Plant::MovedMarkRefused,
        check_a_renewal_during_a_commits_read,
        "a renewal during a commit's read: node A's commit: refs: refs version refused by \
         this node's mark: refs refused: rule 1",
    );
}

/// P-G4 `late-reply-taken` (M4.5g, B1), caught by the late reply's test:
/// node A's renewal, whose reply comes after a sweep wrote node B's newer
/// version to the mark, takes the mark back to its own.
#[test]
fn p_g4_late_reply_taken_is_caught() {
    caught(
        Plant::LateReplyTaken,
        check_a_late_reply_keeps_the_newer_mark,
        "a renewal whose reply is late: the mark in memory at seq",
    );
}

/// P-G5 `observed-reply-taken` (M4.5g, B1), caught by the test of a reply
/// that comes after a publish read its version: node A's renewal's reply
/// clears the publish's S′.
#[test]
fn p_g5_observed_reply_taken_is_caught() {
    caught(
        Plant::ObservedReplyTaken,
        check_a_reply_already_read_keeps_s_prime,
        "a renewal whose reply comes after a publish read its version: the mark in memory at \
         seq",
    );
}

/// P-G6 `unchanged-write-settles` (M4.5g, B1), caught by the test of a
/// renewal made on the version a publish read: the renewal's admission
/// clears the publish's S′, and its retry on the publish's version is
/// refused by rule 4.
#[test]
fn p_g6_unchanged_write_settles_is_caught() {
    caught(
        Plant::UnchangedWriteSettles,
        check_a_write_on_the_marks_version_keeps_s_prime,
        "a renewal made on the version a publish read: node A's renewal: refs version refused \
         by this node's mark: refs refused: rule 4 (rows)",
    );
}

/// P-G7 `unsaved-s-prime-trusted` (M4.5g, B1), caught by the test of a
/// failed write of the mark, then the same publish: the publish made again
/// finds its S′ in memory, writes nothing and sends its PUT, and a start
/// on the mark reopened at its held reply refuses the bucket's version by
/// rule 4.
#[test]
fn p_g7_unsaved_s_prime_trusted_is_caught() {
    caught(
        Plant::UnsavedSPrimeTrusted,
        check_a_failed_mark_write_then_the_same_publish,
        "a start on the mark reopened at the held reply: refused by rule 4 at seq 2",
    );
}

/// P-G8 `different-change-admitted` (M4.5g, N1), caught by the N1 test: the
/// second publish, made on the version the first was admitted on while the
/// first's outcome is not seen, replaces its S′; the first lands, and the
/// second's retry on its version is refused by rule 4.
#[test]
fn p_g8_different_change_admitted_is_caught() {
    caught(
        Plant::DifferentChangeAdmitted,
        check_a_late_publish_after_the_next_rows_write,
        "p2 made on the version p1 was admitted on: Err(Refused(\"refs refused: rule 4 (rows) at \
         seq 2",
    );
}

/// P-G9 `start-settles-unchanged` (M4.5g, the review of #364, thread
/// 4991587837), caught by the test of a restart on a dropped publish: the
/// start reads the version the publish was admitted on and clears its S′;
/// the publish lands between the lease's read and its PUT, and the take's
/// retry on the publish's version is refused by rule 4.
#[test]
fn p_g9_start_settles_unchanged_is_caught() {
    caught(
        Plant::StartSettlesUnchanged,
        || check_a_restart_on_a_dropped_publish(true),
        "the lease's take: None(\"refs version refused by this node's mark: refs refused: rule 4 \
         (rows) at seq 2",
    );
}

/// P-G9 at a serving daemon's `accept-refs` of the version a dropped
/// publish was admitted on: S′ cleared by the answer.
#[test]
fn p_g9_start_settles_unchanged_is_caught_at_accept_refs() {
    caught(
        Plant::StartSettlesUnchanged,
        check_accept_refs_on_a_dropped_publish,
        "S′ in memory is not a1's after the accept of seq 1",
    );
}

/// P-G10 `rewalk-any-head` (M4.5g, H′ across a kill; the lead's ruling,
/// option 2), caught by the test of a fork in the start's window: the
/// start's check made again after the window's no verdict takes the fork's
/// head without the walk, and the lease is taken on it.
#[test]
fn p_g10_rewalk_any_head_is_caught() {
    caught(
        Plant::RewalkAnyHead,
        check_a_fork_in_the_start_window,
        "a fork in the start's window: the lease's take after the start's check made again: \
         Held",
    );
}

/// P-G11 `start-passed-kept` (M4.5g, the review of #364, thread
/// 4992101824), caught by the test of a failed walk in the start's window,
/// through the chain: the mark's check made again fails its walk on the
/// store, the keeper keeps the chain as passed and the chain does not ask
/// again, so no check is made once the store answers and the take is
/// refused by the disarmed guard.
#[test]
fn p_g11_start_passed_kept_is_caught() {
    caught(
        Plant::StartPassedKept,
        check_a_failed_walk_in_the_start_window,
        "keep 3, the store answering again: None(\"refs version refused by this node's mark: \
         the refs mark has not accepted a version yet",
    );
}
