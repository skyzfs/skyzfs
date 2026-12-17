//! The plants of this crate (the formats plan's §4.2): each set in
//! turn, and the check the plan names must fail under it. The same
//! checks pass with no plant set (their own tests), so each failure here
//! is the plant's.

use super::flags::check_each_flag_bit_refused;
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
