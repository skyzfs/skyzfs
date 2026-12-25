//! The intent map's own rules, without a store: its format and its
//! trust. What it holds durable at each step is proved, and no longer
//! tested here (`skyzfs_proved::intent::spec`; FIP-0001 §6, stage 2).

use super::proved::format::seal;
use super::*;

const ID: [u8; 16] = [7; 16];
const T1: [u8; 16] = [1; 16];
const T2: [u8; 16] = [2; 16];

/// A volume of 1000 regions of 64 blocks, the last one short.
fn shape() -> Shape {
    Shape {
        identity: ID,
        region_blocks: 64,
        blocks: 999 * 64 + 10,
    }
}

/// A file as `map`'s pending writes leave it, over `file`.
fn write_out(map: &mut IntentMap, file: &mut Vec<u8>) {
    let len = map.shape().file_len() as usize;
    if file.len() < len {
        file.resize(len, 0);
    }
    for (at, image) in map.write_begin() {
        file[at as usize..at as usize + PAGE].copy_from_slice(&image);
    }
}

/// `map` written out whole and synced.
fn settled(map: &mut IntentMap) -> Vec<u8> {
    let mut file = Vec::new();
    write_out(map, &mut file);
    sync(map, true);
    file
}

/// A whole sync of `map`'s file, which ends well or not.
fn sync(map: &mut IntentMap, ok: bool) {
    let token = map.sync_begin().expect("no sync runs");
    map.synced(token, ok);
}

const BASE: Base = Base {
    state: [5; 16],
    number: 3,
    group: 30,
};

#[test]
fn a_shape_counts_its_regions_and_pages() {
    let shape = shape();
    assert_eq!(shape.regions(), 1000);
    assert_eq!(shape.bit_pages(), 1);
    assert_eq!(shape.file_len(), 2 * PAGE as u64);
    assert_eq!(shape.blocks_of(999), (999 * 64, 10));
    assert_eq!(shape.regions_of(0, 1), 0..1);
    assert_eq!(shape.regions_of(63, 2), 0..2);
    assert_eq!(shape.regions_of(64, 64), 1..2);
    assert_eq!(shape.regions_of(5, 0), 0..0);
    // A range past the volume's end touches what lies within it.
    assert_eq!(shape.regions_of(999 * 64, 1000), 999..1000);
    let large = Shape {
        identity: ID,
        region_blocks: 64,
        blocks: 64 * (PER_PAGE + 1),
    };
    assert_eq!(large.bit_pages(), 2);
}

/// A new map names every region, and what it writes reads back as it
/// was: the bits, the token and the base.
#[test]
fn a_map_reads_back_as_written() {
    let mut map = IntentMap::new(shape(), T1, Mutants::default());
    assert_eq!(map.named().len(), 1000, "a new map names every region");
    let mut file = settled(&mut map);
    map.commit(BASE);
    write_out(&mut map, &mut file);
    let cleared = map.clear(|first, _| first == 5 * 64);
    assert_eq!(cleared, 999);
    write_out(&mut map, &mut file);
    let read = IntentMap::read(&file, shape(), Mutants::default()).expect("whole");
    assert_eq!(read.named(), [5]);
    assert_eq!(read.base(), Some(BASE));
    assert_eq!(read.trust(Some(T1)), Ok(()));
}

/// A page torn by a power cut, or one of another place, is seen, and
/// so are another format, volume or shape. The defect that takes a torn
/// bit page up as it reads: `torn-page-trusted.patch` in
/// `skyzfs-proved`.
#[test]
fn a_map_that_is_not_whole_or_not_this_volumes_is_not_taken_up() {
    let mut map = IntentMap::new(shape(), T1, Mutants::default());
    let file = settled(&mut map);
    let read = |bytes: &[u8], shape: Shape| {
        IntentMap::read(bytes, shape, Mutants::default()).map(|m| m.named().len())
    };
    assert_eq!(read(&file, shape()), Ok(1000));
    for (at, why) in [(20, Distrust::Torn(0)), (PAGE + 100, Distrust::Torn(1))] {
        let mut torn = file.clone();
        torn[at] ^= 1;
        assert_eq!(read(&torn, shape()), Err(why));
    }
    let mut moved = file.clone();
    moved[PAGE..PAGE + 8].copy_from_slice(&2u64.to_le_bytes());
    seal(&mut moved[PAGE..2 * PAGE]);
    assert_eq!(read(&moved, shape()), Err(Distrust::Torn(1)));
    let mut magic = file.clone();
    magic[0] ^= 1;
    assert_eq!(read(&magic, shape()), Err(Distrust::Format));
    let mut version = file.clone();
    version[8] = 9;
    seal(&mut version[..PAGE]);
    assert_eq!(read(&version, shape()), Err(Distrust::Version(9)));
    // Version 1's base named no cut state (M2.4): it is read no more,
    // and refused for its version before its checksum is looked at.
    version[8] = 1;
    seal(&mut version[..PAGE]);
    assert_eq!(read(&version, shape()), Err(Distrust::Version(1)));
    version[20] ^= 1;
    assert_eq!(read(&version, shape()), Err(Distrust::Version(1)));
    let other = |change: &dyn Fn(&mut Shape)| {
        let mut shape = shape();
        change(&mut shape);
        read(&file, shape)
    };
    assert_eq!(other(&|s| s.identity = [8; 16]), Err(Distrust::Identity));
    assert_eq!(other(&|s| s.region_blocks = 128), Err(Distrust::Shape));
    assert_eq!(other(&|s| s.blocks += 64), Err(Distrust::Shape));
    assert_eq!(read(&file[..PAGE], shape()), Err(Distrust::Shape));
    assert_eq!(read(&file[..100], shape()), Err(Distrust::Format));
}

/// A map is taken up only by the start after the one that kept it, and
/// only with a base. The defect that asks for no token:
/// `token-unchecked.patch` in `skyzfs-proved`.
#[test]
fn a_map_is_trusted_only_under_its_token_and_with_a_base() {
    let mut map = IntentMap::new(shape(), T1, Mutants::default());
    assert_eq!(map.trust(Some(T1)), Err(Distrust::NoBase));
    map.commit(BASE);
    assert_eq!(map.trust(Some(T1)), Ok(()));
    assert_eq!(map.trust(Some(T2)), Err(Distrust::Token));
    assert_eq!(map.trust(None), Err(Distrust::Token));
    map.kept_by(T2);
    assert_eq!(map.trust(Some(T2)), Ok(()));
    let mut file = Vec::new();
    write_out(&mut map, &mut file);
    let read = IntentMap::read(&file, shape(), Mutants::default()).expect("whole");
    assert_eq!(read.trust(Some(T2)), Ok(()));
}

/// A file written over as the map changes names the regions that the
/// map named at its last write, and no other: one cleared since an
/// earlier write is gone, and one set again is there. That a bit covers
/// a write only once a sync of its page has ended is proved
/// (`skyzfs_proved::intent::spec`); what the bytes hold is not.
#[test]
fn a_file_written_again_names_what_the_map_named_last() {
    let mut map = IntentMap::new(shape(), T1, Mutants::default());
    let mut file = settled(&mut map);
    map.commit(BASE);
    write_out(&mut map, &mut file);
    map.clear(|_, _| false);
    map.set(4 * 64, 1);
    // This write does not reach the file: the next one of the page names
    // region 4 as well.
    map.write_begin();
    sync(&mut map, true);
    map.set(5 * 64 + 3, 70);
    write_out(&mut map, &mut file);
    sync(&mut map, false);
    map.set(5 * 64, 1);
    write_out(&mut map, &mut file);
    sync(&mut map, true);
    map.set(0, 1);
    write_out(&mut map, &mut file);
    let read = IntentMap::read(&file, shape(), Mutants::default()).expect("whole");
    assert_eq!(read.named(), [0, 4, 5, 6]);
}

/// The defect lets every write begin: here with a map of which nothing
/// is durable. `the_model_test_notices_each_defect_of_the_map` plants it.
#[test]
fn the_defect_lets_a_write_begin_that_no_bit_covers() {
    let defect = IntentMap::new(shape(), T1, Mutants(Mutants::INTENT_WRITE_UNCOVERED));
    assert!(defect.covers(0, 1));
}

/// A start that keeps a map it took up writes its header with its own
/// token, so that the start after it finds that token.
#[test]
fn a_map_kept_by_a_start_has_its_header_written_with_the_new_token() {
    let mut map = IntentMap::new(shape(), T1, Mutants::default());
    let mut file = settled(&mut map);
    map.commit(BASE);
    write_out(&mut map, &mut file);
    let mut taken = IntentMap::read(&file, shape(), Mutants::default()).expect("whole");
    assert_eq!(taken.trust(Some(T1)), Ok(()));
    assert!(!taken.has_dirty());
    taken.kept_by(T2);
    write_out(&mut taken, &mut file);
    let again = IntentMap::read(&file, shape(), Mutants::default()).expect("whole");
    assert_eq!(again.trust(Some(T2)), Ok(()));
    assert_eq!(again.trust(Some(T1)), Err(Distrust::Token));
}

/// A token is compared whole: one that differs in its last byte alone
/// is another start's.
#[test]
fn a_token_that_differs_in_its_last_byte_is_another_starts() {
    let mut map = IntentMap::new(shape(), T1, Mutants::default());
    settled(&mut map);
    map.commit(BASE);
    let mut other = T1;
    other[15] ^= 1;
    assert_eq!(map.trust(Some(other)), Err(Distrust::Token));
    assert_eq!(map.trust(Some(T1)), Ok(()));
}

/// The functions here pass on to the proved map what they are given, and
/// give back what it answers: no theorem speaks of them. A sync that
/// failed is told as one that failed, and the regions of a second page
/// are listed, counted, cleared, set and written.
#[test]
fn a_failed_sync_and_a_second_page_get_through_to_the_proved_map() {
    let shape = Shape {
        identity: ID,
        region_blocks: 64,
        blocks: 64 * (PER_PAGE + 1),
    };
    let mut map = IntentMap::new(shape, T1, Mutants::default());
    assert_eq!(map.named_count(), PER_PAGE + 1);
    let last = |first: u64, _: u64| first == PER_PAGE * 64;
    map.clear(last);
    assert_eq!(map.named(), [PER_PAGE]);
    assert_eq!(map.named_count(), 1);
    map.write_begin();
    sync(&mut map, false);
    assert!(!map.covers(PER_PAGE * 64, 1), "the sync failed");
    map.clear(|_, _| false);
    assert_eq!(map.named_count(), 0);
    map.set(PER_PAGE * 64, 1);
    let at: Vec<u64> = map.write_begin().iter().map(|(at, _)| *at).collect();
    assert!(
        at.contains(&(2 * PAGE as u64)),
        "the second bit page: {at:?}"
    );
    sync(&mut map, true);
    assert!(map.covers(PER_PAGE * 64, 1));
}
