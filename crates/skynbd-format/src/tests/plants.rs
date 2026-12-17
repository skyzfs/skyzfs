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

/// P-F1 `flags-ignored`, caught by F-T3: a flag bit on a plain object.
#[test]
fn pf1_flags_ignored_is_caught_by_f_t3() {
    caught(Plant::FlagsIgnored, check_each_flag_bit_refused);
}

/// P-F2 `version-at-most`, caught by F-T5: an SREF v1 under the sealed
/// decoder reaches the crypto and is `Crypt`, not `PlainWhereSealed`.
#[test]
fn pf2_version_at_most_is_caught_by_f_t5() {
    caught(Plant::VersionAtMost, check_version_matrix);
}

/// P-F7 `sealed-trailing-ok`, caught by F-T9.
#[test]
fn pf7_sealed_trailing_ok_is_caught_by_f_t9() {
    caught(Plant::SealedTrailingOk, check_trailing_refused);
}

/// P-F8 `manifest-snap-unchecked`, caught by F-T10.
#[test]
fn pf8_manifest_snap_unchecked_is_caught_by_f_t10() {
    caught(
        Plant::ManifestSnapUnchecked,
        check_ssnp2_names_its_snapshot_and_volume,
    );
}

/// P-F9 `zfs-manifest-row-unchecked`, caught by F-T11.
#[test]
fn pf9_zfs_manifest_row_unchecked_is_caught_by_f_t11() {
    caught(
        Plant::ZfsManifestRowUnchecked,
        check_szmn_is_held_to_its_row,
    );
}

/// P-F11 `sealed-under-lineage`, caught by F-T12.
#[test]
fn pf11_sealed_under_lineage_is_caught_by_f_t12() {
    caught(
        Plant::SealedUnderLineage,
        check_a_lineages_clones_do_not_share_objects,
    );
}

/// P-F14 `seq-wraps`, caught by F-T13.
#[test]
fn pf14_seq_wraps_is_caught_by_f_t13() {
    caught(Plant::SeqWraps, check_sref2_seq_rules);
}
