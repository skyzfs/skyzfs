//! The plants of this crate (the formats plan's §4.2): each set in
//! turn, and the check the plan names must fail under it. The same
//! checks pass with no plant set (their own tests), so each failure here
//! is the plant's.

use super::flags::check_each_flag_bit_refused;
use super::sealed::{
    check_a_lineages_clones_do_not_share_objects, check_sref2_seq_rules,
    check_ssnp2_names_its_snapshot_and_volume, check_szmn_is_held_to_its_row,
    check_trailing_refused, check_version_matrix,
};
use super::superblock3::{
    check_slot_changes_touch_one_position, check_ssup3_every_bit_is_under_the_mac,
    check_ssup3_parse_bounds_run_no_kdf, check_the_volume_is_the_readers_ssup3,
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

/// P-F1 `flags-ignored`, caught by F-T3: a flag bit on a plain object.
#[test]
fn pf1_flags_ignored_is_caught_by_f_t3() {
    caught(
        Plant::FlagsIgnored,
        check_each_flag_bit_refused,
        "Commit v2 with flags 0x0001",
    );
}

/// P-F2 `version-at-most`, caught by F-T5: an SREF v1 under the sealed
/// decoder reaches the crypto and is `Crypt`, not `PlainWhereSealed`.
#[test]
fn pf2_version_at_most_is_caught_by_f_t5() {
    caught(
        Plant::VersionAtMost,
        check_version_matrix,
        "R2 SREF v1: Err(Crypt(Auth(Object)))",
    );
}

/// P-F3 `sb-mac-short`, caught by F-T7: a bit of a position flipped
/// verifies.
#[test]
fn pf3_sb_mac_short_is_caught_by_f_t7() {
    caught(
        Plant::SbMacShort,
        check_ssup3_every_bit_is_under_the_mac,
        "byte 101 bit 0 flipped verifies",
    );
}

/// P-F4 `sb-mac-body-volume`, caught by F-T8: X's superblock read as Y
/// passes its MAC and is refused only after it.
#[test]
fn pf4_sb_mac_body_volume_is_caught_by_f_t8() {
    caught(
        Plant::SbMacBodyVolume,
        check_the_volume_is_the_readers_ssup3,
        "X as Y: Err(Mismatch",
    );
}

/// P-F5 `sb-empty-position-loose`, caught by F-T6: an empty position
/// with a byte set, MACed again by the key's holder, parses and unlocks.
#[test]
fn pf5_sb_empty_position_loose_is_caught_by_f_t6() {
    caught(
        Plant::SbEmptyPositionLoose,
        check_ssup3_parse_bounds_run_no_kdf,
        "empty position 2, byte 1 set",
    );
}

/// P-F6 `sb-length-loose`, caught by F-T6: an object of 1132 bytes is
/// not refused at the parse, and runs a KDF (one MACed over its first
/// 1100 bytes by the key's holder would unlock).
#[test]
fn pf6_sb_length_loose_is_caught_by_f_t6() {
    caught(
        Plant::SbLengthLoose,
        check_ssup3_parse_bounds_run_no_kdf,
        "1132 bytes: Err(Crypt(DoesNotOpen))",
    );
}

/// P-F7 `sealed-trailing-ok`, caught by F-T9.
#[test]
fn pf7_sealed_trailing_ok_is_caught_by_f_t9() {
    caught(
        Plant::SealedTrailingOk,
        check_trailing_refused,
        "SREF v2: Ok(",
    );
}

/// P-F8 `manifest-snap-unchecked`, caught by F-T10.
#[test]
fn pf8_manifest_snap_unchecked_is_caught_by_f_t10() {
    caught(
        Plant::ManifestSnapUnchecked,
        check_ssnp2_names_its_snapshot_and_volume,
        "A's manifest at B's key: Ok(",
    );
}

/// P-F9 `zfs-manifest-row-unchecked`, caught by F-T11.
#[test]
fn pf9_zfs_manifest_row_unchecked_is_caught_by_f_t11() {
    caught(
        Plant::ZfsManifestRowUnchecked,
        check_szmn_is_held_to_its_row,
        "a row with another hash: Ok(",
    );
}

/// P-F11 `sealed-under-lineage`, caught by F-T12.
#[test]
fn pf11_sealed_under_lineage_is_caught_by_f_t12() {
    caught(
        Plant::SealedUnderLineage,
        check_a_lineages_clones_do_not_share_objects,
        "C1's refs at C2: Ok(",
    );
}

/// P-F12 `slot-change-compacts`, caught by F-T14: a removal at 0 moves
/// the slot at 1.
#[test]
fn pf12_slot_change_compacts_is_caught_by_f_t14() {
    caught(
        Plant::SlotChangeCompacts,
        check_slot_changes_touch_one_position,
        "remove 0: position 1 changed by a change at 0",
    );
}

/// P-F13 `generation-kept`, caught by F-T14.
#[test]
fn pf13_generation_kept_is_caught_by_f_t14() {
    caught(
        Plant::GenerationKept,
        check_slot_changes_touch_one_position,
        "add at 2: generation 1",
    );
}

/// P-F14 `seq-wraps`, caught by F-T13.
#[test]
fn pf14_seq_wraps_is_caught_by_f_t13() {
    caught(
        Plant::SeqWraps,
        check_sref2_seq_rules,
        "next_seq at u64::MAX: Ok(0)",
    );
}
