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
    /// P-F2 `version-at-most`: a sealed decoder takes any version up to
    /// its own, as `unframe` does. Caught by F-T5.
    VersionAtMost,
    /// P-F3 `sb-mac-short`: SSUP v3's MAC over bytes [0, 99), the fixed
    /// fields, and not the positions. Caught by F-T7.
    #[allow(dead_code)] // set by step d4's code, not built yet
    SbMacShort,
    /// P-F4 `sb-mac-body-volume`: SSUP v3's MAC key's volume id read from
    /// offset 8 of the object in place of the reader's own. Caught by
    /// F-T8.
    #[allow(dead_code)] // set by step d4's code, not built yet
    SbMacBodyVolume,
    /// P-F5 `sb-empty-position-loose`: an empty position's 124 bytes
    /// after its kind not checked by the parse. Caught by F-T6.
    #[allow(dead_code)] // set by step d4's code, not built yet
    SbEmptyPositionLoose,
    /// P-F6 `sb-length-loose`: the parse takes the fixed fields and the
    /// last 32 bytes as the MAC whatever the length (from 1131 up).
    /// Caught by F-T6.
    #[allow(dead_code)] // set by step d4's code, not built yet
    SbLengthLoose,
    /// P-F7 `sealed-trailing-ok`: a sealed body decoded with
    /// `postcard::from_bytes`, which ignores bytes after it. Caught by
    /// F-T9.
    SealedTrailingOk,
    /// P-F8 `manifest-snap-unchecked`: SSNP v2's `snap_id` not compared
    /// with the one asked. Caught by F-T10.
    ManifestSnapUnchecked,
    /// P-F9 `zfs-manifest-row-unchecked`: `SZMN`'s hash not compared with
    /// its row's. Caught by F-T11.
    ZfsManifestRowUnchecked,
    /// P-F11 `sealed-under-lineage`: sealed objects keyed and bound to the
    /// lineage id in place of the reader's volume id. Caught by F-T12.
    SealedUnderLineage,
    /// P-F12 `slot-change-compacts`: `change_slot` removing position k
    /// moves the later positions down by one (P23 at the format). Caught
    /// by F-T14.
    #[allow(dead_code)] // set by step d4's code, not built yet
    SlotChangeCompacts,
    /// P-F13 `generation-kept`: `change_slot` keeps the generation.
    /// Caught by F-T14.
    #[allow(dead_code)] // set by step d4's code, not built yet
    GenerationKept,
    /// P-F14 `seq-wraps`: `next_seq` with `wrapping_add`. Caught by F-T13.
    SeqWraps,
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
