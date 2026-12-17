//! Plants (the formats plan's §4.2, P-F1 to P-F14): mutations of this
//! crate, each of which a named test must catch. Only a test build of
//! this crate can set one, for the thread it runs on (`tests::plants`);
//! in any other build [`planted`] is `false` and the branches it guards
//! are compiled out. The same pattern as `skyzfs-crypt`'s `plant.rs`.

/// A plant of this crate, by the plan's number and name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Plant {
    /// P-F1 `flags-ignored`: the plain decoders ignore the frame's flags
    /// again, as before M4.5d. Caught by F-T3.
    FlagsIgnored,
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
