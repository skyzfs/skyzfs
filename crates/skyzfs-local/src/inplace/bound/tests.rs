use super::*;

const MIB: u64 = 1 << 20;

/// The floor is three times the parameter, rounded up to whole 4 MiB
/// regions: a byte under a multiple of 4 MiB rounds up to it, a
/// multiple is itself, a byte over goes to the next; no parameter gives
/// no floor; and a parameter too large saturates, not wraps.
#[test]
fn the_floor_is_three_times_the_parameter_rounded_up_to_whole_regions() {
    // 3 × D lands just under, on and just over a multiple of 4 MiB.
    let on = 4 * 1024 * MIB; // 4 GiB: 3 × D is 12 GiB, a whole number of regions.
    assert_eq!(floor(on), 12 * 1024 * MIB);
    assert_eq!(floor(4 * MIB), 12 * MIB);
    // 3 × (4 MiB - 1) = 12 MiB - 3: rounds up to 12 MiB.
    assert_eq!(floor(4 * MIB - 1), 12 * MIB);
    // 3 × (4 MiB + 1) = 12 MiB + 3: rounds up to 16 MiB.
    assert_eq!(floor(4 * MIB + 1), 16 * MIB);
    // One byte is one region.
    assert_eq!(floor(1), 4 * MIB);
    // 3 × 1365 MiB = 4095 MiB: rounds up to 4096 MiB, not down to 4092.
    assert_eq!(floor(1365 * MIB), 4096 * MIB);
    // A parameter of zero: no floor.
    assert_eq!(floor(0), 0);
    assert_eq!(floor(u64::MAX), u64::MAX);
    assert_eq!(floor(u64::MAX / 2), u64::MAX);
    // Always a whole number of regions, never under 3 × D.
    for d in [7, 4095, 1 << 30, 3_333_333_333, 6_442_450_944] {
        let f = floor(d);
        assert_eq!(f % FLOOR_REGION, 0, "{d}");
        assert!(f >= 3 * d && f - 3 * d < FLOOR_REGION, "{d}: {f}");
    }
}

/// Each term of the least bound, and their sum: the labels (1 MiB), the
/// copies' bound (`state::default_bound` of the size), the state (the
/// present map's file, the intent map's in regions of 4 MiB, and the
/// small files) and the floor.
#[test]
fn the_least_bound_is_the_labels_the_copies_the_state_and_the_floor() {
    let size = 64 * 1024 * MIB;
    let d = 4 * 1024 * MIB;
    let terms = least(size, d);
    let blocks = size / BLOCK_SIZE;
    let present = present::Shape::for_volume([0; 16], blocks).file_len();
    let intent = intent::Shape {
        identity: [0; 16],
        region_blocks: (4 * MIB) / BLOCK_SIZE,
        blocks,
    }
    .file_len();
    assert_eq!(terms.labels, MIB);
    assert_eq!(terms.copies, state::default_bound(size));
    assert_eq!(terms.copies, 256 * MIB);
    assert_eq!(terms.state, present + intent + SMALL_FILES);
    assert_eq!(terms.floor, floor(d));
    assert_eq!(terms.floor, 12 * 1024 * MIB);
    // The figures worked out by hand for 64 GiB: 65 536 chunks in slots
    // of 80 bytes, 50 to a page, 1311 pages and the header, three copies
    // of each 4 KiB page; 16 384 regions of 4 MiB, one bit page and the
    // header; sixteen small files of 4 KiB.
    assert_eq!(present, 1312 * 3 * 4096);
    assert_eq!(intent, 2 * 4096);
    assert_eq!(terms.state, 16_195_584);
    assert_eq!(terms.total(), 13_170_581_504);
    assert_eq!(
        terms.total(),
        terms.labels + terms.copies + terms.state + terms.floor
    );
    // A large volume: the copies' bound is 1/256 of it.
    let big = least(1 << 40, 0);
    assert_eq!(big.copies, (1 << 40) / 256);
    assert_eq!(big.floor, 0);
    assert_eq!(big.total(), big.labels + big.copies + big.state);
    // Each term moves the total by itself.
    assert!(least(size, d + FLOOR_REGION).total() > terms.total());
    assert!(least(2 * size, d).state > terms.state);
    // No wrap.
    assert_eq!(least(size, u64::MAX).total(), u64::MAX);
}
