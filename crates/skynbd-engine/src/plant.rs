//! Plants (the engine plan's §5.2): mutations of this crate, each of
//! which a named test must catch. Only a test build of this crate can set
//! one, for the thread it runs on (`tests::plants`); in any other build
//! [`planted`] is `false` and the branches it guards are compiled out.

/// A plant of steps e2 to e6, by the plan's number and name.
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
    /// P11 `plaintext-seg-meta`: a segment's `SegmentMeta` over its
    /// plaintext, not the bytes stored. Caught by E-T11.
    PlaintextSegMeta,
    /// P15 `seg-put-overwrite`: an encrypted volume's segments PUT with
    /// `put`, not `IfNoneMatch`. Caught by E-T13.
    SegPutOverwrite,
    /// P-E6 `seg-412-taken`: a segment's 412 taken as landed, without
    /// reading the object back. Caught by E-T13 (the reused id is
    /// committed).
    Seg412Taken,
    /// P-E7 `frames-fetched-twice`: cold ranges of one segment that share
    /// a frame fetched apart. Caught by E-T14.
    FramesFetchedTwice,
    /// P-E8 `read-not-widened`: the plaintext range GET as stored offsets.
    /// Caught by E-T10.
    ReadNotWidened,
    /// P-E9 `namespace-own`: a segment's frames opened under the reader's
    /// own volume, not the namespace it was found in. Caught by E-T15.
    NamespaceOwn,
    /// P-E10 `clone-sb-copied`: the clone's `sb/0` the source's bytes,
    /// MAC included. Caught by E-T16.
    CloneSbCopied,
    /// P12 `rebuild-allowed`: `rebuild_refs` and `recover_head` go on
    /// past an encrypted volume's superblock. Caught by E-T19 (a head
    /// adopted by listing, into an SREF v1).
    RebuildAllowed,
    /// P13 `emap-taken` (the encrypted half): a sealed open takes its
    /// commit's emap where `use_emap` says so. Caught by E-T17.
    EmapTaken,
    /// P14 `cas-allowed`: a read of an encrypted volume GETs a CAS piece
    /// as a plain one. Caught by E-T18.
    CasAllowed,
    /// P-E11 `manifest-plain`: `snapshot_alias` writes SSNP v1 on a
    /// sealed config. Caught by E-T20.
    ManifestPlain,
    /// P-E12 `old-gc-allowed`: `Engine::gc` runs on a sealed config.
    /// Caught by E-T21.
    OldGcAllowed,
    /// P-E13 `crypto-by-kind-off`: the meter's crypto function counts a
    /// plain volume's bytes (as an encrypted one's of 64 KiB frames), and
    /// 56 for an SSNP, an SZMN's envelope. Caught by E-T22.
    CryptoByKindOff,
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
