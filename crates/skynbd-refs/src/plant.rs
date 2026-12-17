//! Plants (the engine plan's §5.2): mutations of this crate, each of
//! which a named test must catch. Only a test build of this crate can set
//! one, for the thread it runs on (`tests::plants`); in any other build
//! [`planted`] is `false` and the branches it guards are compiled out.

/// A plant of step e1, by the plan's number and name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Plant {
    /// P-E1 `refs-seq-kept`: a write seals the `seq` it read (0 where
    /// there was no object). Caught by E-T2.
    SeqKept,
    /// P-E2 `refs-seq-restarts`: every write seals `seq` 1. Caught by
    /// E-T2.
    SeqRestarts,
    /// P-E3 `refs-auth-as-backend`: a refs object that is refused, a tag
    /// that fails included, is `RefError::Backend`. Caught by E-T4.
    AuthAsBackend,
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
