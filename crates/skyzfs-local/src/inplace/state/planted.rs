//! Defects of the cut state that are planted around it, not in it: each
//! does to what the cut state is given, or to what it stores, what the
//! defect would do inside. The tests plant them, and nothing of this is in
//! a daemon without `test-hooks`. Those that have to be inside are in
//! [`skyzfs_proved::state::planted`].

use std::collections::BTreeMap;

use super::{at, words_of, Mutants, Owner, Region, MAGIC, OLDEST_READ};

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
