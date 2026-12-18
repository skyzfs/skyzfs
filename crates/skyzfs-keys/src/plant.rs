//! Plants (the plan's §5.2): mutations of this crate, each of which a
//! named test must catch (`tests::plants`). Only a test build of this
//! crate can set one, for the thread it runs on; in any other build
//! [`planted`] is `false` and the branches it guards are compiled out.

/// A plant of step f1, by the plan's number and name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Plant {
    /// P37 `kdf-lock-open`: the lock file made 0644, opened without
    /// `O_NOFOLLOW`, and its mode not checked. Caught by D-T3.
    #[cfg_attr(not(unix), allow(dead_code))]
    KdfLockOpen,
    /// P-D1 `passphrase-vec-grows`: a source read with `read_to_end` into
    /// a growing `Vec`. Caught by D-T1 (the capacity changed).
    PassphraseVecGrows,
    /// P-D2 `empty-before-strip`: the empty check before the newline's
    /// strip. Caught by D-T1 (a file of `\n` unlocks a stub slot).
    EmptyBeforeStrip,
    /// P-D4 `slot-hint-ignored`: `--slot N` read and `Each` used. Caught
    /// by D-T2 (eight KDFs).
    SlotHintIgnored,
    /// Not one of the plan's: the review of step f1 found that
    /// `write_replacing` wrote into a leftover `name.new` as it was (its
    /// owner, its mode, its other names). This puts that back. Caught by
    /// the files' check (a leftover of mode 644 gives `sb.copy` mode 644).
    NewFileReused,
}

#[cfg(test)]
thread_local! {
    static PLANTED: std::cell::Cell<Option<Plant>> = const { std::cell::Cell::new(None) };
}

/// Whether `plant` is set on this thread.
#[cfg(test)]
pub(crate) fn planted(plant: Plant) -> bool {
    PLANTED.with(|p| p.get() == Some(plant))
}

/// Whether `plant` is set: never, outside this crate's tests.
#[cfg(not(test))]
#[inline(always)]
pub(crate) const fn planted(_: Plant) -> bool {
    false
}

/// `plant` set on this thread until the guard is dropped.
#[cfg(test)]
pub(crate) fn plant(plant: Plant) -> Planted {
    PLANTED.with(|p| p.set(Some(plant)));
    Planted
}

/// A plant set; unset on drop.
#[cfg(test)]
pub(crate) struct Planted;

#[cfg(test)]
impl Drop for Planted {
    fn drop(&mut self) {
        PLANTED.with(|p| p.set(None));
    }
}
