//! Imports, told by what they read (design §5.2, "An import that goes
//! back is known by what it reads").
//!
//! The numbers of the pool's groups cannot show every import that takes
//! the pool back to an earlier state (`cuts.rs`, "What the groups'
//! numbers do not show"). The import's own reads can. An import reads every slot of the
//! uberblock rings in all four labels (*a pass*), then the root block of
//! the state it opens, and only then writes outside the labels. No cache
//! of ZFS's answers that read, since its cache is keyed anew at each
//! import. (By the source of OpenZFS 2.4.1; in 35 request logs of rig
//! runs all 23 imports read so.)
//!
//! # The rule, as the store keeps it
//!
//! - **A pass** is over once a read has covered every block of the four
//!   rings since the last pass, or since the note began. A read counts
//!   when the store receives it, whether or not it succeeds.
//! - **Each pass is judged by itself**, by the first request after it that
//!   reaches outside the labels:
//!   - a read of exactly one copy of the newest state's root block
//!     ([`skyzfs_uberblock::State::root_copies`]): the pool goes on;
//!   - R1, one of a state's root block that is in the rings and is not
//!     the newest: the pool goes back;
//!   - R2, any other read: the pool may go back to a state that only its
//!     log device still holds, so it counts as going back;
//!   - a write or a write-zeroes: no import, but a tool that reads the
//!     labels, such as `zdb -l`, on a pool that is live. A pass with
//!     nothing after it is none either. A discard says nothing (the
//!     conservative reading: an import discards nothing before it reads).
//!
//!   **The newest state** is the last one written, as the cut state kept
//!   it or as this store saw it, or the one an import would open by the
//!   rings where the cut state is lost. It is asked first: ZFS uses freed
//!   addresses again, and where two states had their root at one address,
//!   the block there is that of the one written last.
//! - **Going back is judged at the next state's first uberblock**, before
//!   it is written (`CutRule::begins_a_rewind`), and it is so where any
//!   pass since the state before went back, whatever other passes said, or
//!   where one of these holds:
//!   - R3, there is nothing to judge by: no pass of an import has been
//!     judged on a device this store's daemon made; or the device was
//!     taken over with no note, because the cut state was not taken up or
//!     a daemon from before the note kept it. Not where the rings are
//!     known to hold no uberblock: that is a new pool;
//!   - R4, the uberblock's checkpoint field is set: only an import that
//!     rewinds to a checkpoint writes that, after it has read the newest
//!     root.
//! - **What follows is what a rewind does** (`InPlace::blocks_to_name`):
//!   every held cut goes, the next cut holds the whole volume, and the
//!   publish mark moves to it.
//! - **From the read that shows the pool going back until that
//!   uberblock**, a cut counted does not open as itself
//!   ([`Imports::went_back`]), so no publish is given it. It can be made
//!   in an import, of a mark left from before: the import may have written
//!   over blocks of the mark's group, and the volume is then whole in
//!   neither history. A publish that waits goes on waiting. The cut
//!   of that uberblock refuses it `rewound`; where none follows, as after `zdb -e -t` on an
//!   exported pool, it ends at its own deadline (`Request::expiry` in
//!   `skyzfs-upload`), as it would with no cut coming.
//!
//! # The note
//!
//! What was read since the newest state is kept in the cut state
//! ([`skyzfs_proved::state::CutState::set_note`]), stored when the read is
//! received and so before it is answered: a daemon killed after an
//! import's read leaves it to the next. A read the kernel hands over again
//! changes nothing. A new note begins once the next state's first
//! uberblock is applied, and that is stored after the uberblock's mark: a
//! death in between costs one whole cut more and misses nothing.
//!
//! A device made anew begins its passes anew, but what the note says of
//! going back stays: no state has been written since.
//!
//! Once the uberblock is written, the note need not say that a rewind has
//! begun: the cut state says that the next cut is whole, and a start takes
//! that for one (`InPlace::rewind_begun_before`).
//!
//! # Limits
//!
//! - A `cache` volume whose rings were absent at the start, with its cut
//!   state lost (a volume restored a moment ago is one): the start does
//!   not know what they hold (`InPlace::read_rings`), so the first import
//!   counts as going back. It costs little there: the cut state counts
//!   every present block as changed already.
//! - A cut state of version 2, or one with no room for the note, keeps
//!   none: each take-over of it costs one whole cut until a state is begun
//!   anew.
//! - A state whose root block is in a gang block counts as not known.
//! - Multihost, which the product does not use (design §6.2): a stale
//!   uberblock counts as the last one written.
//! - The rest are the design's ("What this does not cover").

use skyzfs_blk::BLOCK_SIZE;
use skyzfs_proved::state::NOTE_WORDS;
use skyzfs_uberblock::{Labels, State, Uberblock, View, LABELS, RING_SIZE};

/// Defects of these rules, for the tests; the rigs plant the first
/// (`serve --plant no-import-check`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ImportMutants(pub(crate) u32);

impl ImportMutants {
    /// No import is judged: the groups' numbers alone tell a rewind, as
    /// before these rules.
    pub(crate) const UNJUDGED: u32 = 1 << 0;
    /// R1 is missing: an older state's root counts as the pool going on.
    pub(crate) const OLDER_IGNORED: u32 = 1 << 1;
    /// R2 is missing: a read of no state's root counts as the pool going
    /// on.
    pub(crate) const OTHER_IGNORED: u32 = 1 << 2;
    /// R3 is missing where the device was made by this daemon.
    pub(crate) const MADE_IGNORED: u32 = 1 << 3;
    /// R3 is missing where the device was taken over with no note.
    pub(crate) const UNNOTED_IGNORED: u32 = 1 << 4;
    /// R4 is missing.
    pub(crate) const CHECKPOINT_IGNORED: u32 = 1 << 5;
    /// The note is in memory only.
    pub(crate) const NOTE_NOT_STORED: u32 = 1 << 6;
    /// Any read of a ring is a pass.
    pub(crate) const PASS_IN_PART: u32 = 1 << 7;
    /// A read that overlaps a root block counts as one of it.
    pub(crate) const ROOT_BY_OVERLAP: u32 = 1 << 8;
    /// A write after a pass leaves the pass to be judged by a later read.
    pub(crate) const WRITE_PASSED_OVER: u32 = 1 << 9;
    /// A pass that reads the newest root takes back what an earlier one
    /// said.
    pub(crate) const LATER_PASS_FORGIVES: u32 = 1 << 10;
    /// Where two states had a root at one address, a read is of the older.
    pub(crate) const OLDER_FIRST: u32 = 1 << 11;
    /// A cut counted while the pool goes back can carry a publish.
    pub(crate) const CUT_CARRIES: u32 = 1 << 12;
    /// The rings are not looked at for R3: a new pool's first uberblock
    /// counts as an import that went back.
    pub(crate) const NEW_POOL_COUNTED: u32 = 1 << 13;

    pub(crate) fn has(self, flag: u32) -> bool {
        self.0 & flag != 0
    }
}

/// The flags of the note's first word. 0: a daemon that keeps the note
/// has seen no pass and nothing going back since the newest state.
mod flag {
    /// A pass is over, and nothing outside the labels has followed it.
    pub(super) const PASS: u64 = 1 << 0;
    /// A pass went back to an older state (R1).
    pub(super) const OLDER: u64 = 1 << 1;
    /// A pass was followed by a read of no known state's root (R2).
    pub(super) const OTHER: u64 = 1 << 2;
    /// The device is one that a daemon made, and no pass of an import has
    /// been judged on it (R3).
    pub(super) const MADE: u64 = 1 << 3;
    /// The device was taken over with no note (R3).
    pub(super) const UNNOTED: u64 = 1 << 4;
}

/// The note's bits, one a block of a ring, in the labels' order.
const RING_BLOCKS: usize = (RING_SIZE / BLOCK_SIZE) as usize;
/// No block of the rings read.
const NONE_READ: [u64; NOTE_WORDS - 1] = [0; NOTE_WORDS - 1];
const _: () = assert!(LABELS * RING_BLOCKS == (NOTE_WORDS - 1) * 64);

/// Why the state that an uberblock names counts as one an import went back
/// for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Why {
    pub(crate) older: bool,
    pub(crate) other: bool,
    pub(crate) unseen: bool,
    pub(crate) checkpoint: bool,
}

impl Why {
    pub(crate) fn any(self) -> bool {
        self != Self::default()
    }

    /// What `serve` says of a state of group `group` for which an import
    /// went back.
    pub(crate) fn sentence(self, group: u64) -> String {
        let reasons = [
            (
                self.older,
                "an import read the root block of an older state",
            ),
            (
                self.other,
                "an import read a block that is no known state's root",
            ),
            (
                self.unseen,
                "this daemon saw no import on this device, or took the device over with no note \
                 of one (the cut state was lost, or an older daemon kept it)",
            ),
            (self.checkpoint, "it is of a rewind to a checkpoint"),
        ];
        let why: Vec<&str> = reasons
            .into_iter()
            .filter_map(|(so, reason)| so.then_some(reason))
            .collect();
        format!(
            "warning: the pool may have gone back to an earlier state before group {group}: {}. \
             Every held cut is dropped, the next cut holds the whole volume, and a publish that \
             waits is refused",
            why.join("; ")
        )
    }
}

/// The states whose first uberblock counted as following an import that
/// went back, since the start, by why (a state can count under more than
/// one).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImportFigures {
    /// An import read the root block of an older state (R1).
    pub older: u64,
    /// One read a block that is no known state's root (R2).
    pub other: u64,
    /// There was nothing to judge by (R3).
    pub unseen: u64,
    /// The uberblock was of a rewind to a checkpoint (R4).
    pub checkpoint: u64,
}

impl ImportFigures {
    pub(crate) fn add(&mut self, why: Why) {
        self.older += u64::from(why.older);
        self.other += u64::from(why.other);
        self.unseen += u64::from(why.unseen);
        self.checkpoint += u64::from(why.checkpoint);
    }
}

/// The rule's state: see the [module documentation](self).
#[derive(Debug, Default)]
pub(crate) struct Imports {
    /// Whether the store holds cuts: nothing is judged where it holds
    /// none.
    on: bool,
    mutants: ImportMutants,
    /// The note's flags.
    word: u64,
    /// The blocks of the rings read since the last pass.
    read: [u64; NOTE_WORDS - 1],
    /// The note has changed since it was last taken.
    changed: bool,
    /// The last state written, where it is known.
    newest: Option<State>,
}

impl Imports {
    /// Begin, on a store that holds cuts: with the note of the cut state
    /// that was taken up, if it had one; on a device that was taken over
    /// or made; `newest` is the last state written, as the cut state has
    /// it.
    pub(crate) fn begin(
        &mut self,
        kept: Option<[u64; NOTE_WORDS]>,
        taken_over: bool,
        newest: Option<State>,
    ) {
        self.on = true;
        self.newest = newest;
        self.changed = true;
        let [word, read @ ..] = kept.unwrap_or([flag::UNNOTED, 0, 0]);
        if taken_over {
            self.word = word;
            self.read = read;
        } else {
            // What the instance before did not note is of the device that
            // is gone, unless that one was taken over with no note itself.
            let kept_flags = match kept {
                Some(_) => word & !(flag::PASS | flag::MADE),
                None => 0,
            };
            self.word = kept_flags | flag::MADE;
            self.read = NONE_READ;
        }
    }

    /// Plant defects, in place of those before.
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn plant(&mut self, mutants: ImportMutants) {
        self.mutants = mutants;
    }

    /// The defects planted.
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn planted(&self) -> ImportMutants {
        self.mutants
    }

    /// As if an import had made its pass and read the newest state's root:
    /// for the tests whose store has no pool that is imported.
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn as_if_imported(&mut self) {
        self.word = 0;
        self.read = NONE_READ;
        self.changed = true;
    }

    /// The note, where it has changed since it was last taken: what the
    /// cut state is to hold before the request that changed it is
    /// answered.
    pub(crate) fn take_note(&mut self) -> Option<[u64; NOTE_WORDS]> {
        let changed = std::mem::take(&mut self.changed);
        let [first, second] = self.read;
        (changed && !self.mutants.has(ImportMutants::NOTE_NOT_STORED))
            .then_some([self.word, first, second])
    }

    /// A pass has shown the pool going back, and no state has been written
    /// since: a cut counted now is not known to be whole.
    pub(crate) fn went_back(&self) -> bool {
        let off = ImportMutants::CUT_CARRIES | ImportMutants::UNJUDGED;
        self.word & (flag::OLDER | flag::OTHER) != 0 && !self.mutants.has(off)
    }

    /// The store received a read of `len` bytes at `offset`.
    pub(crate) fn read(&mut self, labels: &Labels, view: &View, offset: u64, len: u64) {
        if !self.on {
            return;
        }
        if self.word & flag::PASS != 0 && labels.reaches_outside(offset, len) {
            self.judge(view, offset, len);
        }
        let end = offset.saturating_add(len);
        for ring in labels.rings() {
            let (from, to) = (offset.max(ring.start), end.min(ring.end()));
            if from < to {
                let block = |at: u64| ring.label * RING_BLOCKS + (at / BLOCK_SIZE) as usize;
                for bit in block(from - ring.start)..=block(to - 1 - ring.start) {
                    self.read[bit / 64] |= 1 << (bit % 64);
                }
                self.changed = true;
            }
        }
        let whole = self.read.iter().all(|&word| word == u64::MAX);
        let in_part = self.mutants.has(ImportMutants::PASS_IN_PART)
            && self.read.iter().any(|&word| word != 0);
        if whole || in_part {
            self.word |= flag::PASS;
            self.read = NONE_READ;
        }
    }

    /// The first read outside the labels after a pass.
    fn judge(&mut self, view: &View, offset: u64, len: u64) {
        let newest = self.newest.or_else(|| view.opens());
        let of = |state: &State| {
            state.root_copies(BLOCK_SIZE).any(|(at, length)| {
                if self.mutants.has(ImportMutants::ROOT_BY_OVERLAP) {
                    offset < at + length && at < offset.saturating_add(len)
                } else {
                    (at, length) == (offset, len)
                }
            })
        };
        let on = newest.as_ref().is_some_and(of);
        let older = view
            .uberblocks()
            .any(|held| Some(held.state) != newest && of(&held.state));
        let older_first = self.mutants.has(ImportMutants::OLDER_FIRST);
        let went = if on && !(older_first && older) {
            if self.mutants.has(ImportMutants::LATER_PASS_FORGIVES) {
                self.word &= !(flag::OLDER | flag::OTHER);
            }
            0
        } else if older {
            flag::OLDER
        } else {
            flag::OTHER
        };
        self.word = (self.word & !(flag::PASS | flag::MADE)) | went;
        self.changed = true;
    }

    /// The store received a write or a write-zeroes of `len` bytes at
    /// `offset`.
    pub(crate) fn write(&mut self, labels: &Labels, offset: u64, len: u64) {
        if self.word & flag::PASS != 0
            && labels.reaches_outside(offset, len)
            && !self.mutants.has(ImportMutants::WRITE_PASSED_OVER)
        {
            self.word &= !flag::PASS;
            self.changed = true;
        }
    }

    /// Why the state that `uberblock` names, which is not the newest,
    /// counts as one an import went back for; `view` is the rings as they
    /// are before it is written.
    pub(crate) fn why(&self, view: &View, uberblock: &Uberblock) -> Why {
        let has = |defect| self.mutants.has(defect);
        if !self.on || has(ImportMutants::UNJUDGED) {
            return Why::default();
        }
        let made = self.word & flag::MADE != 0 && !has(ImportMutants::MADE_IGNORED);
        let unnoted = self.word & flag::UNNOTED != 0 && !has(ImportMutants::UNNOTED_IGNORED);
        let a_pool_was_there = || {
            !view.is_known()
                || view.uberblocks().any(Uberblock::counts)
                || has(ImportMutants::NEW_POOL_COUNTED)
        };
        Why {
            older: self.word & flag::OLDER != 0 && !has(ImportMutants::OLDER_IGNORED),
            other: self.word & flag::OTHER != 0 && !has(ImportMutants::OTHER_IGNORED),
            unseen: (made || unnoted) && a_pool_was_there(),
            checkpoint: uberblock.checkpoint != 0 && !has(ImportMutants::CHECKPOINT_IGNORED),
        }
    }

    /// `state`'s first uberblock is applied: it is the newest, and a new
    /// note begins, unless the old one is to be kept: where it says that an
    /// import went back and the store did not see that before the write
    /// began. The read came while the write was under way, which no
    /// import's does, and the state after this one is then the one that
    /// counts.
    pub(crate) fn written(&mut self, state: State, keep: bool) {
        self.newest = Some(state);
        if !keep {
            self.changed |= (self.word, self.read) != (0, NONE_READ);
            self.word = 0;
            self.read = NONE_READ;
        }
    }
}
