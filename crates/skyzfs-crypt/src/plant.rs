//! Plants (the note's §9.2): mutations of this crate, each of which a
//! named test must catch. Only a test build of this crate can set one,
//! for the thread it runs on (`tests::plants`); in any other build
//! [`planted`] is `false` and the branches it guards are compiled out.

/// A plant of this crate's steps, by the note's number and name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Plant {
    /// P1 `nonce-zero`: every frame's nonce 0. Caught by test 3.
    NonceZero,
    /// P2 `aad-no-index`: the frame index out of the nonce and the
    /// associated data. Caught by test 2 (a swap).
    AadNoIndex,
    /// P3 `key-no-namespace`: the namespace volume id out of the segment
    /// key, kept in the associated data. Caught by test 3.
    KeyNoNamespace,
    /// P4 `last-frame-flag`: D8's flag kept, set by the reader as "short
    /// frame". Caught by test 1 (a segment of a multiple of F).
    LastFrameFlag,
    /// P6 `kdf-before-bounds`: Argon2id run on unbounded parameters.
    /// Caught by test 6.
    KdfBeforeBounds,
    /// P7 `wrap-not-committing`: the slot's check skipped. Caught by
    /// test 6.
    WrapNotCommitting,
    /// P20 `trial-key-ids`: a failed frame tried again under other key
    /// ids. Caught by test 2.
    TrialKeyIds,
    /// P22 `obj-fixed-salt`: a sealed object's salt fixed. Caught by
    /// test 5.
    ObjFixedSalt,
    /// P-F10 `empty-passphrase-slot`: `make_passphrase_slot` without its
    /// empty check. Caught by `an_empty_passphrase_makes_no_slot`.
    EmptyPassphraseSlot,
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
