//! The proved maps as any other crate builds and calls them, with the
//! specifications and the proofs erased. What the functions do is
//! proved; these tests hold the build with the stable compiler to it on
//! a few states, against a model, and through the public API alone.

use std::collections::BTreeSet;

use skyzfs_proved::maps::{Maps, MAPS};
use skyzfs_proved::region::{any_state, Ghost, Perm, Region, Words};

/// Three words of a map's bits, the last not full.
const BLOCKS: u64 = 150;
/// A word before the maps and one after them, which nothing may touch.
const BASE: u32 = 1;
const FENCE: u64 = 0xfe7ce;

/// Plain words, which count the stores.
struct Plain {
    words: Vec<u64>,
    stores: usize,
}

impl Words for Plain {
    fn load(&self, at: usize) -> u64 {
        self.words[at]
    }
}

impl Region for Plain {
    fn store(&mut self, at: usize, value: u64, _: Ghost<Perm>) {
        self.words[at] = value;
        self.stores += 1;
    }
}

fn fresh() -> (Maps, Plain) {
    let maps = Maps::new(BASE, BLOCKS);
    assert_eq!(maps.end(), BASE as usize + Maps::words(BLOCKS));
    let mut words = vec![0; maps.end() + 1];
    words[0] = FENCE;
    words[maps.end()] = FENCE;
    (maps, Plain { words, stores: 0 })
}

fn blocks(maps: &Maps, region: &Plain, map: usize) -> BTreeSet<u64> {
    assert_eq!(region.words[0], FENCE);
    assert_eq!(region.words[maps.end()], FENCE);
    let named = maps.noted_words(region, map);
    let found: BTreeSet<u64> = (0..BLOCKS)
        .filter(|&block| maps.contains(region, map, block))
        .collect();
    assert!(
        found.iter().all(|b| named.contains(&((b / 64) as usize))),
        "the summary misses a word that is set"
    );
    let mut first = Vec::new();
    let mut from = 0;
    while let Some(block) = maps.first_in(region, &[map], from, BLOCKS) {
        first.push(block);
        from = block + 1;
    }
    assert_eq!(first, found.iter().copied().collect::<Vec<_>>());
    found
}

#[test]
fn a_map_holds_what_was_put_in_it_and_not_taken_out() {
    let (maps, mut region) = fresh();
    let mut model = BTreeSet::new();
    for (first, count, add) in [
        (3u64, 1, true),
        (60, 70, true),
        (100, 40, false),
        (149, 5, true),
        (64, 64, false),
        (0, u64::MAX, true),
        (1, 148, false),
        (10, 0, true),
        (200, 9, true),
    ] {
        let range = first..BLOCKS.min(first.saturating_add(count));
        if add {
            maps.insert_range(&mut region, 2, first, count, any_state());
            model.extend(range);
        } else {
            maps.remove_range(&mut region, 2, first, count, any_state());
            model.retain(|block| !range.contains(block));
        }
        assert_eq!(blocks(&maps, &region, 2), model);
    }
    maps.put_word(&mut region, 2, 1, 0b101, any_state());
    assert_eq!(maps.word(&region, 2, 1), 0b101);
    assert_eq!(blocks(&maps, &region, 2), BTreeSet::from([0, 64, 66, 149]));
    maps.clear(&mut region, 2, any_state());
    assert_eq!(blocks(&maps, &region, 2), BTreeSet::new());
    assert_eq!(maps.summary_word(&region, 2, 0), 0);
}

#[test]
fn a_move_gives_the_target_both_and_leaves_the_source_empty() {
    let (maps, mut region) = fresh();
    for (map, block) in [(0, 1), (0, 70), (3, 70), (3, 71), (3, 140), (1, 9)] {
        maps.insert(&mut region, map, block, any_state());
    }
    maps.move_into(&mut region, 3, 0, any_state());
    assert_eq!(blocks(&maps, &region, 0), BTreeSet::from([1, 70, 71, 140]));
    assert_eq!(blocks(&maps, &region, 3), BTreeSet::new());
    assert_eq!(blocks(&maps, &region, 1), BTreeSet::from([9]));

    // Words given that miss one lose it from the summary, not from the
    // map: the caller's to see to.
    maps.move_words(&mut region, 0, 1, &[2, 1, 2, 77], any_state());
    assert_eq!(blocks(&maps, &region, 1), BTreeSet::from([9, 70, 71, 140]));
    assert!(maps.contains(&region, 0, 1));
    assert!(maps.noted_words(&region, 0).is_empty());
}

/// A map moved into itself is as it was, and so is everything where a
/// map, a block or a word is out of range: not one store is made.
#[test]
fn a_move_into_itself_and_what_is_out_of_range_change_nothing() {
    let (maps, mut region) = fresh();
    for block in [0, 63, 64, 149] {
        maps.insert(&mut region, 1, block, any_state());
    }
    let (words, stores) = (region.words.clone(), region.stores);
    let r = &mut region;
    maps.move_into(r, 1, 1, any_state());
    maps.move_words(r, 1, 1, &[0, 1], any_state());
    maps.insert(r, 1, 0, any_state());
    maps.insert(r, 1, BLOCKS, any_state());
    maps.insert(r, 1, u64::MAX, any_state());
    maps.insert_range(r, 1, BLOCKS, 1, any_state());
    maps.remove_range(r, 1, u64::MAX, u64::MAX, any_state());
    maps.put_word(r, 1, 3, 1, any_state());
    for out in [MAPS, usize::MAX] {
        maps.insert(r, out, 0, any_state());
        maps.insert_range(r, out, 0, 9, any_state());
        maps.remove_range(r, out, 0, 9, any_state());
        maps.put_word(r, out, 0, 1, any_state());
        maps.move_into(r, 1, out, any_state());
        maps.move_into(r, out, 1, any_state());
        maps.clear(r, out, any_state());
        maps.clear_words(r, out, &[0], any_state());
        assert!(!maps.contains(r, out, 0));
        assert!(maps.noted_words(r, out).is_empty());
        assert_eq!(maps.word(r, out, 0), 0);
        assert_eq!(maps.first_in(r, &[out], 0, BLOCKS), None);
    }
    assert!(!maps.contains(r, 1, BLOCKS));
    assert_eq!(maps.word(r, 1, 3), 0);
    assert_eq!((region.words, region.stores), (words, stores));
}
