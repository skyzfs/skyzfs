//! The plants of tests 1, 2, 3, 5 and 6 (the note's §9.2): each set in
//! turn, and the check the note names must fail under it. The same
//! checks pass with no plant set (the tests of `frames`, `objects` and
//! `slots`), so each failure here is the plant's.

use super::frames::{
    check_boundaries, check_frames_differ, check_moved, check_namespaces_differ, check_swap,
};
use super::objects::check_two_seals;
use super::slots::{
    check_bounds_before_kdf, check_empty_passphrase_makes_no_slot, check_slot_check_first,
};
use crate::plant::{plant, Plant};

/// Run `check` with `which` planted: it must fail.
fn caught(which: Plant, check: fn() -> Result<(), String>) {
    let planted = plant(which);
    let got = check();
    drop(planted);
    match got {
        Err(why) => eprintln!("{which:?} caught: {why}"),
        Ok(()) => panic!("{which:?} was not caught"),
    }
}

/// P1 `nonce-zero`, caught by test 3: two frames of equal plaintext.
#[test]
fn p1_nonce_zero_is_caught_by_test_3() {
    caught(Plant::NonceZero, check_frames_differ);
}

/// P2 `aad-no-index`, caught by test 2: two frames swapped.
#[test]
fn p2_aad_no_index_is_caught_by_test_2() {
    caught(Plant::AadNoIndex, check_swap);
}

/// P3 `key-no-namespace`, caught by test 3: one segment id and
/// plaintext in two namespaces gives equal bodies. Not by test 2 or 12:
/// the associated data still fails a moved frame's tag (review K4).
#[test]
fn p3_key_no_namespace_is_caught_by_test_3() {
    caught(Plant::KeyNoNamespace, check_namespaces_differ);
    let planted = plant(Plant::KeyNoNamespace);
    let moved = check_moved();
    drop(planted);
    assert_eq!(moved, Ok(()), "test 2 does not see P3, as the note says");
}

/// P4 `last-frame-flag`, caught by test 1: a segment of a multiple of F.
#[test]
fn p4_last_frame_flag_is_caught_by_test_1() {
    caught(Plant::LastFrameFlag, check_boundaries);
}

/// P6 `kdf-before-bounds`, caught by test 6: the KDF runs on parameters
/// out of bounds.
#[test]
fn p6_kdf_before_bounds_is_caught_by_test_6() {
    caught(Plant::KdfBeforeBounds, check_bounds_before_kdf);
}

/// P7 `wrap-not-committing`, caught by test 6: a slot whose check
/// differs opens.
#[test]
fn p7_wrap_not_committing_is_caught_by_test_6() {
    caught(Plant::WrapNotCommitting, check_slot_check_first);
}

/// P20 `trial-key-ids`, caught by test 2: a frame of another key id
/// must fail, not open on a retry.
#[test]
fn p20_trial_key_ids_is_caught_by_test_2() {
    caught(Plant::TrialKeyIds, check_moved);
}

/// P22 `obj-fixed-salt`, caught by test 5: two seals of one body.
#[test]
fn p22_obj_fixed_salt_is_caught_by_test_5() {
    caught(Plant::ObjFixedSalt, check_two_seals);
}

/// P-F10 `empty-passphrase-slot`, caught by
/// `an_empty_passphrase_makes_no_slot`.
#[test]
fn p_f10_empty_passphrase_slot_is_caught() {
    caught(
        Plant::EmptyPassphraseSlot,
        check_empty_passphrase_makes_no_slot,
    );
}
