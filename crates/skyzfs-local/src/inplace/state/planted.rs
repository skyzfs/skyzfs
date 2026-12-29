//! Defects of the cut state that are planted around it, not in it: each
//! does to what the cut state is given, or to what it stores, what the
//! defect would do inside. The tests plant them, and nothing of this is in
//! a daemon without `test-hooks`. Those that have to be inside, or that
//! need the cut state's own functions, are in
//! [`skyzfs_proved::state::planted`].

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::proved::{maps::Maps, CUT_WORDS, HELD, MAPS, NO_MAP, OPEN_SHIFT};
use super::{at, words_of, Mutants, Owner, Region, MAGIC, OLDEST_READ};

/// Where the number of the open map lies in the word of the count.
const OPEN_MAP: u64 = 0xff << OPEN_SHIFT;

/// Under [`Mutants::COPY_UNRECORDED`], the records of copies are kept here,
/// in memory, and not in the region: a later instance does not know of
/// them.
#[derive(Debug, Default)]
pub(super) struct Unrecorded {
    on: bool,
    /// The records' words that were stored, by word.
    words: BTreeMap<usize, u64>,
}

impl Unrecorded {
    pub(super) fn new(mutants: Mutants) -> Self {
        Self {
            on: mutants.has(Mutants::COPY_UNRECORDED),
            words: BTreeMap::new(),
        }
    }

    /// The word at `at`, if it was kept from the region.
    pub(super) fn load(&self, at: usize) -> Option<u64> {
        self.words.get(&at).copied()
    }

    /// Whether the store of `value` at `at` is kept from `region`: one of a
    /// record's word, once the region holds a state. What a begin stores
    /// before that is no record.
    pub(super) fn store(&mut self, region: &impl Region, at: usize, value: u64) -> bool {
        // A state of the oldest version ends with its records.
        let kept = self.on && region.load(at::MAGIC) == MAGIC && {
            let blocks = region.load(at::BLOCKS);
            let end = |records: u64| words_of(OLDEST_READ, blocks, records as usize);
            (end(0)..end(region.load(at::RECORDS))).contains(&at)
        };
        if kept {
            self.words.insert(at, value);
        }
        kept
    }
}

/// Under [`Mutants::COUNT_UNCHECKED`], the count of cuts reads as 0 while a
/// start checks the state, so whatever stands there is taken up; the open
/// map's number, in the same word, reads as it is. After the check the count
/// does too.
#[derive(Debug, Default)]
pub(super) struct Uncounted(Arc<AtomicBool>);

/// The check that [`Uncounted`] is kept from.
#[must_use]
pub(super) struct Check(Arc<AtomicBool>);

impl Uncounted {
    /// The check begins.
    pub(super) fn during_check(&self, mutants: Mutants) -> Check {
        self.0
            .store(mutants.has(Mutants::COUNT_UNCHECKED), Ordering::SeqCst);
        Check(Arc::clone(&self.0))
    }

    /// What a load at `at` gives, where `word` stands there.
    pub(super) fn load(&self, at: usize, word: u64) -> u64 {
        if at == at::COUNT && self.0.load(Ordering::SeqCst) {
            word & OPEN_MAP
        } else {
            word
        }
    }
}

impl Check {
    /// The check is over.
    pub(super) fn over(self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Under [`Mutants::FREEZE_SPLIT`], a freeze stores the count before the cut
/// that it counts: the stores into the cut's words are kept back until the
/// count comes, and made after it, in their order.
#[derive(Debug, Default)]
pub(super) struct Split {
    on: bool,
    /// The words of the held cut being written, from its number on.
    cut: Range<usize>,
    kept: Vec<(usize, u64)>,
}

impl Split {
    pub(super) fn new(mutants: Mutants) -> Self {
        Self {
            on: mutants.has(Mutants::FREEZE_SPLIT),
            ..Self::default()
        }
    }

    /// The word at `at`, if its store is kept back.
    pub(super) fn load(&self, at: usize) -> Option<u64> {
        let kept = self.kept.iter().rev().find(|kept| kept.0 == at);
        kept.map(|kept| kept.1)
    }

    /// The stores to make in the place of that of `value` at `at`.
    pub(super) fn store(
        &mut self,
        region: &impl Region,
        at: usize,
        value: u64,
    ) -> Vec<(usize, u64)> {
        if self.on && region.load(at::MAGIC) == MAGIC {
            // Only a freeze stores a number that is not 0.
            if value != 0 && (0..HELD).any(|entry| at == at::CUTS + entry * CUT_WORDS) {
                self.cut = at..at + CUT_WORDS;
            }
            if self.cut.contains(&at) {
                self.kept.push((at, value));
                return Vec::new();
            }
            if at == at::COUNT {
                self.cut = 0..0;
                let mut stores = vec![(at, value)];
                stores.append(&mut self.kept);
                return stores;
            }
        }
        vec![(at, value)]
    }
}

/// Whether a store of `value` at `at` is one that
/// [`Mutants::MAP_NOT_CLEARED`] leaves out: it clears a word of a map that
/// nothing names, once `region` holds a state.
pub(super) fn left_uncleared(
    mutants: Mutants,
    region: &impl Region,
    at: usize,
    value: u64,
) -> bool {
    if !mutants.has(Mutants::MAP_NOT_CLEARED) || value != 0 || region.load(at::MAGIC) != MAGIC {
        return false;
    }
    let words = Maps::words(region.load(at::BLOCKS));
    let Some(map) = at.checked_sub(at::HEADER).map(|at| at / words) else {
        return false;
    };
    let mut named = vec![
        region.load(at::COUNT) >> OPEN_SHIFT,
        region.load(at::OPEN_ALSO),
    ];
    for cut in (0..HELD).map(|entry| at::CUTS + entry * CUT_WORDS) {
        if region.load(cut) != 0 {
            let parts = region.load(cut + 1);
            named.extend([parts & NO_MAP, parts >> 8 & NO_MAP]);
        }
    }
    map < MAPS && !named.contains(&(map as u64))
}

/// The owner that a state is checked against: `owner`, or as the state in
/// `region` says of itself where a defect leaves that unchecked
/// ([`Mutants::IDENTITY_UNCHECKED`], [`Mutants::BOOT_UNCHECKED`],
/// [`Mutants::START_UNCHECKED`]).
pub(super) fn owner_taken(region: &impl Region, owner: Owner, mutants: Mutants) -> Owner {
    let of = |unchecked: u128, at: usize, asked: [u8; 16]| {
        if !mutants.has(unchecked) {
            return asked;
        }
        let mut found = [0; 16];
        let (eights, _) = found.as_chunks_mut::<8>();
        for (i, eight) in eights.iter_mut().enumerate() {
            *eight = region.load(at + i).to_le_bytes();
        }
        found
    };
    Owner {
        volume: of(Mutants::IDENTITY_UNCHECKED, at::IDENTITY, owner.volume),
        boot: of(Mutants::BOOT_UNCHECKED, at::BOOT, owner.boot),
        start: of(Mutants::START_UNCHECKED, at::START, owner.start),
    }
}
