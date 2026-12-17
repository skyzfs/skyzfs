//! The plants of step e1 (the engine plan's §5.2): each set in turn, and
//! the check the plan names must fail under it, with the failure named
//! here. The same checks pass with no plant set (their own tests), so
//! each failure here is the plant's.

use super::sealed::{
    check_a_refs_tag_failure_is_not_a_store_error, check_seq_rises_at_every_write,
};
use crate::plant::{plant, Plant};

/// Run `check` with `which` planted: it must fail, and with the failure
/// named by `expect` (a part of its message), so that each plant's reason
/// stays pinned and not any failure will do.
fn caught(which: Plant, check: fn() -> Result<(), String>, expect: &str) {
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

/// P-E1 `refs-seq-kept`, caught by E-T2: the first write seals the `seq`
/// it read, 0, which the format refuses to write: a write that cannot be
/// made, `RefError::Encode` (not `Format`, since the review of #339).
#[test]
fn pe1_refs_seq_kept_is_caught_by_e_t2() {
    caught(
        Plant::SeqKept,
        check_seq_rises_at_every_write,
        "create head: Encode(Field { magic: [83, 82, 69, 70], what: \"seq is 0\" })",
    );
}

/// P-E2 `refs-seq-restarts`, caught by E-T2: the second write seals 1
/// again.
#[test]
fn pe2_refs_seq_restarts_is_caught_by_e_t2() {
    caught(
        Plant::SeqRestarts,
        check_seq_rises_at_every_write,
        "advance head: seq 1, want 2",
    );
}

/// P-E3 `refs-auth-as-backend`, caught by E-T4: a refs object that fails
/// its tag reads as the store's error.
#[test]
fn pe3_refs_auth_as_backend_is_caught_by_e_t4() {
    caught(
        Plant::AuthAsBackend,
        check_a_refs_tag_failure_is_not_a_store_error,
        "flipped byte: Err(Backend(",
    );
}
