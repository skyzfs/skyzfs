//! Plants (the engine plan's §5.2): mutations of this crate, each of
//! which a named test must catch. Only a test build of this crate can set
//! one, for the thread it runs on (`tests::plants`); in any other build
//! [`planted`] is `false` and the branches it guards are compiled out.

/// A plant of step e2, by the plan's number and name. Not built: no
/// branch of the crate looks at one yet.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Plant {
    /// P5 `act-before-mac` (the engine's half): an open reads `head`
    /// from the refs store before its superblock is checked. Caught by
    /// E-T5.
    ActBeforeMac,
    /// P8 `trust-bucket-scheme` (the engine's half): the superblock's
    /// decoder chosen by the version `sb/0` holds, not by the config: a
    /// plain one is decoded plain under a key. Caught by E-T6.
    TrustBucketScheme,
    /// P9 `unconditional-sb` (the engine's half): `create_volume` runs
    /// on a sealed config and PUTs `sb/0`. Caught by E-T7.
    UnconditionalSb,
    /// P21 `mixed-chain`: a plain base under an encrypted clone accepted
    /// (its superblock refused as plain where sealed is taken). Caught by
    /// E-T8.
    MixedChain,
    /// P-E4 `base-sb-unread`: the base chain reads no base's `sb/0` on a
    /// sealed config. Caught by E-T8.
    BaseSbUnread,
    /// P-E5 `tuning-drops-key`: [`crate::EngineConfig::tuning`] returns
    /// a plain config. Caught by E-T6.
    TuningDropsKey,
    /// P-E14 `refs-store-unchecked`: the comparison of the refs store's
    /// expectation with the config's removed, at every site. Caught by
    /// E-T6.
    RefsStoreUnchecked,
}

#[cfg(test)]
thread_local! {
    static PLANTED: std::cell::Cell<Option<Plant>> = const { std::cell::Cell::new(None) };
}

/// Whether `plant` is set on this thread.
#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn planted(plant: Plant) -> bool {
    PLANTED.with(|p| p.get() == Some(plant))
}

/// Whether `plant` is set: never, outside this crate's tests.
#[cfg(not(test))]
#[allow(dead_code)]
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
