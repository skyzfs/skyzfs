//! The plants of step f1 (the plan's §5.2): each set in turn, and the
//! check the plan names must fail under it, with the failure named here.
//! The same checks pass with no plant set (their own tests), so each
//! failure here is the plant's.

use super::lock::{check_the_lock_is_made_for_its_owner_alone, check_what_the_lock_refuses};
use super::recovery::check_a_leftover_new_file_is_not_reused;
use super::source::{
    check_an_empty_passphrase_is_refused_before_the_lock, check_the_buffer_is_sized_once,
};
use super::unlock::check_the_slots_tried;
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

/// P37 `kdf-lock-open`, caught by D-T3: the lock file is made 0644, and a
/// link at the lock file's name is followed and taken.
#[test]
fn p37_kdf_lock_open_is_caught_by_d_t3() {
    caught(
        Plant::KdfLockOpen,
        check_the_lock_is_made_for_its_owner_alone,
        "the lock file was made with mode 644",
    );
    #[cfg(unix)]
    caught(
        Plant::KdfLockOpen,
        check_what_the_lock_refuses,
        "file-link: taken",
    );
    #[cfg(not(unix))]
    let _ = check_what_the_lock_refuses;
}

/// P-D1 `passphrase-vec-grows`, caught by D-T1: the buffer a file is read
/// into grows from nothing during the read.
#[test]
fn p_d1_passphrase_vec_grows_is_caught_by_d_t1() {
    caught(
        Plant::PassphraseVecGrows,
        check_the_buffer_is_sized_once,
        "a file: the buffer's capacity changed during the read: 0 before",
    );
}

/// P-D2 `empty-before-strip`, caught by D-T1: a file of `\n` passes the
/// empty check, is stripped to nothing, and unlocks a stub slot under the
/// lock.
#[test]
fn p_d2_empty_before_strip_is_caught_by_d_t1() {
    caught(
        Plant::EmptyBeforeStrip,
        check_an_empty_passphrase_is_refused_before_the_lock,
        "a file of \\n read as a passphrase: 1 KDF run(s), the lock file made, unlocked",
    );
}

/// P-D4 `slot-hint-ignored`, caught by D-T2: `--slot 7` runs eight KDFs.
#[test]
fn p_d4_slot_hint_ignored_is_caught_by_d_t2() {
    caught(
        Plant::SlotHintIgnored,
        check_the_slots_tried,
        "--slot 7: 8 KDF runs",
    );
}

/// The review of step f1's finding, which has no number of the plan's:
/// `write_replacing` writing into a leftover `name.new` as it is, caught
/// by the files' check (`sb.copy` keeps the leftover's mode 644).
#[cfg(unix)]
#[test]
fn new_file_reused_is_caught_by_the_files_check() {
    caught(
        Plant::NewFileReused,
        check_a_leftover_new_file_is_not_reused,
        "a leftover of mode 644: sb.copy has mode 644",
    );
}
