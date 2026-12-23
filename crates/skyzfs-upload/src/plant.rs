//! Plants (the daemon plan's §5.2): mutations of this crate, each of
//! which a named test must catch. Only a test build of this crate can set
//! one, for the thread it runs on (`tests::plants`); in any other build
//! [`planted`] is `false` and the branches it guards are compiled out, so
//! that no plant is reachable from a build that serves data.

/// A plant of steps f3 and f4 and of M4.5g, by its number and name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Plant {
    /// P-D6 `reused-id-retried`: the driver keeps its engine and its
    /// stage after a reused segment id, as before M4.5f. Caught by D-T15.
    ReusedIdRetried,
    /// P27 `mark-memory-only`: `refs.mark` never written. Caught by
    /// D-T14 (a).
    MarkMemoryOnly,
    /// P30 `mark-seq-only`: rule 3 skipped. Caught by D-T14 (b).
    MarkSeqOnly,
    /// P31 `mark-same-seq-any-body`: rule 2 skipped. Caught by D-T14 (c).
    MarkSameSeqAnyBody,
    /// P32 `mark-no-rows`: rule 4 skipped. Caught by D-T14 (d).
    MarkNoRows,
    /// P33 `refusal-not-sticky`: a refusal held in memory only and not
    /// applied to the next version. Caught by D-T14 (e).
    RefusalNotSticky,
    /// P34 `refusal-stops-serve`: a refusal ends the uploads as a failure
    /// does, for good. Caught by D-T14 (f).
    RefusalStopsServe,
    /// P35 `mark-foreign-kept` (the clone's half): `create` and `clone`
    /// keep another volume's mark. Caught by D-T14 (g).
    MarkForeignKept,
    /// P38 `refusal-on-store-error`: a store error, a timeout or a commit
    /// not found in the start's check recorded as a refusal. Caught by
    /// D-T14 (i).
    RefusalOnStoreError,
    /// P39 `inflight-not-settled`: a start accepts S or S′ and leaves S′
    /// in the mark, also on a version past the one S′ was admitted on.
    /// Caught by D-T14 (d), the publish landed.
    InflightNotSettled,
    /// P40 `rows-digest-has-pins`: the rows digest covers the pins and
    /// the `skyzfs/pin/` rows. Caught by D-T14 (j).
    RowsDigestHasPins,
    /// P-D7 `refusal-says-no-check`: a refusal tells the store that no
    /// check is to come. Caught by D-T14 (f).
    RefusalSaysNoCheck,
    /// P-D11 `inflight-commit-not-accepted`: no commit is entered into H′
    /// before its PUT. Caught by D-T14 (k).
    InflightCommitNotAccepted,
    /// P-D12 `accept-mac-unchecked`: an `accept-refs` answer is taken
    /// without its MAC checked. Caught by D-T14 (l).
    AcceptMacUnchecked,
    /// P-D13 `accept-challenge-reused`: a challenge kept after its
    /// answer. Caught by D-T14 (l).
    AcceptChallengeReused,
    /// P-D14 `accept-over-a-moving-mark`: an answer writes the mark from
    /// V whatever the mark became since the begin, and empties H′, as
    /// first built. Caught by D-T14 (l), the mark moving.
    AcceptOverAMovingMark,
    /// P-G1 `sweep-mark-unwritten` (M4.5g): the sweep's check moves the
    /// mark in memory and does not write `refs.mark` before the sweep's
    /// DELETEs. Caught by the encryption note's test 14 (the mark on disk
    /// at the first DELETE).
    SweepMarkUnwritten,
    /// P-G3 `moved-mark-refused` (M4.5g, B1): the mark's `seq` before a
    /// read is not used, so that a version this daemon's own write moved
    /// the mark past during the read is refused by rule 1, as first built.
    /// Caught by B1's tests, at the sweep and on the write path.
    MovedMarkRefused,
    /// P-G4 `late-reply-taken` (M4.5g, B1): a write's completion older
    /// than the mark replaces it, as first built. Caught by B1's late
    /// reply test (the mark in memory and on disk taken back).
    LateReplyTaken,
    /// P-G5 `observed-reply-taken` (M4.5g, B1): a write's completion at
    /// the mark's `seq` and body, a version the mark already observed,
    /// settles S′, as first built. Caught by the test of a reply that
    /// comes after a publish read its version (the publish's S′ cleared).
    ObservedReplyTaken,
    /// P-G6 `unchanged-write-settles` (M4.5g, B1): a write that leaves
    /// the snapshot rows as they are, made on the version the mark holds,
    /// clears the S′ of another write whose outcome is not seen, as first
    /// built. Caught by the test of a renewal made on the version a
    /// publish read (its retry refused by rule 4).
    UnchangedWriteSettles,
    /// P-G7 `unsaved-s-prime-trusted` (M4.5g, B1): a write that changes
    /// the snapshot rows writes the mark only where its S′ differs from
    /// the mark's in memory, as first built, so an S′ whose write failed
    /// is taken as saved. Caught by the test of a failed write of the
    /// mark, then the same publish (a start at its held reply refused by
    /// rule 4).
    UnsavedSPrimeTrusted,
    /// P-G8 `different-change-admitted` (M4.5g, N1): another change of the
    /// snapshot rows, made on the version an unresolved S′ was admitted
    /// on, is admitted and replaces S′, as first built. Caught by the N1
    /// test (the second publish's retry refused by rule 4).
    DifferentChangeAdmitted,
    /// P-G9 `start-settles-unchanged` (M4.5g, the review of #364, thread
    /// 4991587837): a start's check, and `accept-refs`, that read the very
    /// version an unresolved S′ was admitted on settle S′ all the same, as
    /// first built ([`crate::mark::MarkFile::accepting`]). Caught by the
    /// test of a restart on a dropped publish (the lease's take refused by
    /// rule 4 once the publish lands between its read and its PUT).
    StartSettlesUnchanged,
    /// P-G10 `rewalk-any-head` (M4.5g, H′ across a kill; the lead's ruling,
    /// option 2): the start's check made again after a no verdict in the
    /// start's window accepts the version read without the walk, so any
    /// head past the start's is taken (option 3, rejected). Caught by the
    /// test of a fork in the start's window (the fork accepted and the
    /// lease taken on it).
    RewalkAnyHead,
    /// P-G11 `start-passed-kept` (M4.5g, the review of #364, thread
    /// 4992101824): the keeper keeps its start check as passed while the
    /// check made again runs, so a check made again that does not pass is
    /// made again only where it still asks, as first built; a chain no
    /// longer counts the mark's check as passed and does not ask. Caught by
    /// the test of a failed walk in the start's window (the lease never
    /// taken once the store answers again).
    StartPassedKept,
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
