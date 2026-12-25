//! The proved intent map as any other crate builds and calls it, with
//! the specifications and the proofs erased. The page format has no
//! proof, so what a map of several pages is on the disk is held here
//! ("the page format" of the module `format`). The rest holds the build
//! with the stable compiler to what is proved, on a few states and
//! through the public API alone.

use skyzfs_proved::intent::{Base, IntentMap, Shape, PAGE, PER_PAGE, WORDS_PER_PAGE};

const T1: [u8; 16] = [1; 16];
const T2: [u8; 16] = [2; 16];
const BASE: Base = Base {
    state: [9; 16],
    number: 3,
    group: 70,
};
/// The blocks of a region.
const REGION: u64 = 64;

/// A volume of `regions` regions.
fn shape(regions: u64) -> Shape {
    Shape {
        identity: [7; 16],
        region_blocks: REGION,
        blocks: regions * REGION,
    }
}

/// Write the pages that are to be written into `file`: where they were
/// written.
fn write_out(map: &mut IntentMap, file: &mut Vec<u8>) -> Vec<u64> {
    file.resize(map.shape().file_len() as usize, 0);
    let mut written = Vec::new();
    for write in map.write_begin() {
        let at = write.at as usize;
        let mut image = [0; PAGE];
        write.image_into(&mut image);
        file[at..at + PAGE].copy_from_slice(&image);
        written.push(write.at);
    }
    written
}

fn write_and_sync(map: &mut IntentMap, file: &mut Vec<u8>) {
    write_out(map, file);
    let token = map.sync_begin().expect("no sync runs");
    map.synced(token, true);
}

/// A map of `regions` regions that names those of `named` alone, written
/// and synced, and its file.
fn naming(regions: u64, named: &[u64]) -> (IntentMap, Vec<u8>) {
    let mut map = IntentMap::new(shape(regions), T1);
    let mut file = Vec::new();
    map.commit(BASE);
    map.clear(|first, count| {
        assert_eq!(count, REGION);
        named.contains(&(first / REGION))
    });
    write_and_sync(&mut map, &mut file);
    (map, file)
}

/// The regions about the end of a page, and of the page's last word,
/// which is half there: the last bit of the last whole word, and the
/// first and the last bit of the half word, in each of two full pages,
/// and two in a third.
fn at_the_edges() -> Vec<u64> {
    let page = |p: u64| {
        [0, 63, 64, PER_PAGE - 33, PER_PAGE - 32, PER_PAGE - 1].map(|bit| p * PER_PAGE + bit)
    };
    [
        page(0).as_slice(),
        &page(1),
        &[2 * PER_PAGE, 2 * PER_PAGE + 4],
    ]
    .concat()
}

/// A map of more than one page reads back as it was written: every bit
/// of every page, the half word at a page's end included. Each region
/// alone, so that none stands in for another.
#[test]
fn a_map_of_several_pages_reads_back_to_the_last_bit_of_each() {
    let regions = 2 * PER_PAGE + 5;
    let edges = at_the_edges();
    for named in edges
        .iter()
        .map(std::slice::from_ref)
        .chain([edges.as_slice()])
    {
        let (map, file) = naming(regions, named);
        assert_eq!(map.named(), named);
        let read = IntentMap::read(&file, shape(regions)).expect("whole");
        assert_eq!(read.named(), named);
        assert_eq!(read.named_count(), named.len() as u64);
        assert_eq!(read.base(), Some(BASE));
        assert_eq!(read.trust(Some(T1)), Ok(()));
        for &region in named {
            assert!(read.covers(region * REGION, REGION), "{region}: durable");
        }
    }
}

/// Where each bit lies in the file, in bytes: what an older daemon wrote,
/// a newer one reads. Region `r`'s is bit `r % 32,672` of page
/// `r / 32,672 + 1`, after the eight bytes of the page's number.
#[test]
fn a_regions_bit_lies_where_the_format_says() {
    let regions = 2 * PER_PAGE + 5;
    for region in at_the_edges() {
        let (_, file) = naming(regions, &[region]);
        let (page, bit) = (region / 32_672 + 1, region % 32_672);
        let mut expected = vec![0; 3 * 4096];
        for p in 1..=3 {
            let at = (p - 1) * 4096;
            expected[at..at + 8].copy_from_slice(&(p as u64).to_le_bytes());
        }
        expected[((page - 1) * 4096 + 8 + bit / 8) as usize] = 1 << (bit % 8);
        let mut bits = file[4096..].to_vec();
        for sum in bits.chunks_mut(4096) {
            let crc = crc32c::crc32c(&sum[..4092]).to_le_bytes();
            assert_eq!(sum[4092..], crc, "region {region}: the checksum");
            sum[4092..].fill(0);
        }
        assert!(bits == expected, "region {region}");
    }
}

/// Only the pages that changed are written, each at its own place, and
/// what is set in one of them is durable once a sync of it has ended,
/// whichever page it is.
#[test]
fn a_page_is_written_where_it_belongs_and_made_durable_by_its_sync() {
    let (mut map, mut file) = naming(2 * PER_PAGE + 5, &[]);
    for (page, region) in [(1, PER_PAGE - 1), (2, PER_PAGE), (3, 2 * PER_PAGE + 4)] {
        let first = region * REGION;
        assert!(!map.covers(first, 1));
        assert_eq!(map.unnamed_of(first, 1), 1);
        map.set(first, 1);
        assert!(!map.covers(first, 1), "not written");
        assert_eq!(write_out(&mut map, &mut file), [page * PAGE as u64]);
        let token = map.sync_begin().expect("no sync runs");
        assert!(!map.covers(first, 1), "not synced");
        map.synced(token, true);
        assert!(map.covers(first, 1));
        assert_eq!(map.unnamed_of(first, 1), 0);
        map.set(first, 1);
        assert!(!map.has_dirty(), "set and durable: nothing to write");
    }
}

/// One sync runs at a time: a second is refused, and changes nothing.
#[test]
fn a_second_sync_is_refused_while_one_runs() {
    let (mut map, mut file) = naming(10, &[]);
    map.set(0, 1);
    write_out(&mut map, &mut file);
    let first = map.sync_begin().expect("no sync runs");
    map.set(REGION, 1);
    write_out(&mut map, &mut file);
    assert!(map.sync_begin().is_none());
    map.synced(first, true);
    assert!(map.covers(0, 1));
    assert!(
        !map.covers(REGION, 1),
        "written after the sync that ran began"
    );
    let second = map.sync_begin().expect("that sync has ended");
    map.synced(second, true);
    assert!(map.covers(REGION, 1), "the refusal lost its page's record");
    // A sync that covers no page is one all the same.
    let empty = map.sync_begin().expect("no sync runs");
    assert!(map.sync_begin().is_none());
    map.synced(empty, true);
    assert!(map.sync_begin().is_some());
}

/// The end of another map's sync, of the same number, ends none here,
/// whichever byte of their tokens differs.
#[test]
fn the_end_of_another_maps_sync_changes_nothing() {
    for byte in 0..16 {
        let mut other_token = T1;
        other_token[byte] ^= 1;
        let mut maps = [T1, other_token].map(|token| {
            let mut map = IntentMap::new(shape(10), token);
            write_out(&mut map, &mut Vec::new());
            map
        });
        let [ours, theirs] = &mut maps;
        let token = ours.sync_begin().expect("no sync runs");
        let foreign = theirs.sync_begin().expect("no sync runs");
        ours.synced(foreign, true);
        assert!(!ours.covers(0, 1), "byte {byte}: made durable");
        assert!(ours.sync_begin().is_none(), "byte {byte}: ended");
        ours.synced(token, true);
        assert!(ours.covers(0, 10 * REGION));
    }
}

/// A map kept by another start while a sync of it runs: that sync ends,
/// and makes nothing durable, its token ends no later one, and the next
/// sync writes what it covered again.
#[test]
fn a_map_kept_by_another_start_forgets_the_sync_under_way() {
    let (mut map, mut file) = naming(10, &[]);
    map.set(0, 1);
    write_out(&mut map, &mut file);
    let old = map.sync_begin().expect("no sync runs");
    map.kept_by(T2);
    assert!(!map.covers(0, 1));
    assert_eq!(write_out(&mut map, &mut file), [0, PAGE as u64]);
    let new = map.sync_begin().expect("the old sync runs no more");
    map.synced(old, true);
    assert!(!map.covers(0, 1), "the old token ended the new sync");
    map.synced(new, true);
    assert!(map.covers(0, 1));
}

/// A bit past the volume's last region, which a file can hold, names no
/// region: it is neither listed nor counted.
#[test]
fn a_bit_past_the_last_region_is_not_counted() {
    use skyzfs_proved::intent::format::seal;
    let (_, mut file) = naming(10, &[3]);
    file[PAGE + 8 + 1] |= 0b100; // Region 10.
    file[PAGE + 8 + 12] = 1; // Region 96.
    seal(&mut file[PAGE..]);
    let read = IntentMap::read(&file, shape(10)).expect("whole");
    assert_eq!(read.named(), [3]);
    assert_eq!(read.named_count(), 1);
}

/// What the map counts, held against the list, which is made from the
/// bits anew at each call.
fn counted(map: &IntentMap) -> u64 {
    let listed = map.named().len() as u64;
    assert_eq!(map.named_count(), listed, "the count and the list");
    listed
}

/// The count is kept, not taken from the bits when it is asked for, so
/// every call that changes a map has to leave it right: a region named
/// twice, or cleared twice, counts once. The volume has two bit pages,
/// and its last region is short.
#[test]
fn the_count_follows_every_call() {
    let regions = PER_PAGE + 70;
    let short = Shape {
        blocks: regions * REGION - 3,
        ..shape(regions)
    };
    let last = (regions - 1) * REGION;
    let mut map = IntentMap::new(short, T1);
    assert_eq!(counted(&map), regions);
    map.set(0, short.blocks);
    assert_eq!(counted(&map), regions, "all of them named already");
    map.commit(BASE);
    assert_eq!(counted(&map), regions);
    assert_eq!(map.clear(|first, _| first == last), regions - 1);
    assert_eq!(counted(&map), 1, "the short region alone");
    for _ in 0..2 {
        map.set(last, 1);
        assert_eq!(counted(&map), 1, "named already");
    }
    // Two regions, about the end of the first page, and one of them again.
    for _ in 0..2 {
        map.set(PER_PAGE * REGION - 1, 2);
        assert_eq!(counted(&map), 3);
    }
    // Four, of which two are named already; and then none.
    map.set((PER_PAGE - 2) * REGION, 4 * REGION);
    assert_eq!(counted(&map), 5);
    map.set(short.blocks, 100);
    map.set(5, 0);
    assert_eq!(counted(&map), 5, "no region touched");
    for cleared in [1, 0] {
        assert_eq!(map.clear(|first, _| first != last), cleared);
        assert_eq!(counted(&map), 4, "the short region is gone, once");
    }
    map.set(last, 100);
    assert_eq!(counted(&map), 5, "named again");
    // No other call changes it.
    write_out(&mut map, &mut Vec::new());
    assert_eq!(counted(&map), 5);
    let token = map.sync_begin().expect("no sync runs");
    assert_eq!(counted(&map), 5);
    map.clear(|first, _| first == last);
    map.kept_by(T2);
    assert_eq!(counted(&map), 1);
    map.synced(token, true);
    write_and_sync(&mut map, &mut Vec::new());
    assert_eq!(counted(&map), 1);
    assert_eq!(map.clear(|_, _| false), 1);
    assert_eq!(counted(&map), 0);
}

/// A map made from words that are all ones, those past the volume's last
/// region and past a page's last bit among them, counts the volume's
/// regions alone, and goes on doing so. For volumes whose last region
/// lies at the start, at the end and in the middle of a word, and at a
/// page's end.
#[test]
fn bits_past_the_last_region_stay_out_of_the_count() {
    for regions in [
        1,
        10,
        64,
        65,
        PER_PAGE - 32,
        PER_PAGE - 1,
        PER_PAGE,
        PER_PAGE + 1,
        2 * PER_PAGE + 100,
    ] {
        let short = Shape {
            blocks: regions * REGION - 3,
            ..shape(regions)
        };
        let ones = vec![u64::MAX; short.bit_pages() as usize * WORDS_PER_PAGE];
        let mut map = IntentMap::found(short, T1, Some(BASE), ones).expect("the right length");
        assert_eq!(counted(&map), regions);
        let last = (regions - 1) * REGION;
        map.set(last, 2 * REGION);
        assert_eq!(counted(&map), regions, "{regions}: past the end");
        assert_eq!(map.clear(|first, _| first != last), 1);
        assert_eq!(counted(&map), regions - 1, "{regions}: the last cleared");
        assert_eq!(map.clear(|_, _| false), regions - 1);
        assert_eq!(counted(&map), 0, "{regions}: all cleared");
        map.set(last, 2 * REGION);
        assert_eq!(counted(&map), 1, "{regions}: the last alone");
    }
}
