use super::*;

const ID: [u8; 16] = *b"a present volume";
const BOOT: [u8; 16] = *b"the first boot..";
const LATER: [u8; 16] = *b"a later boot....";

/// A volume of 300 chunks and a short last one: seven pages of slots.
fn shape() -> Shape {
    Shape::for_volume(ID, 299 * CHUNK_BLOCKS + 10)
}

/// The file as `writes` leave it, from zeros.
fn file(shape: Shape, writes: &[(u64, Buf)]) -> Vec<u8> {
    let mut bytes = vec![0; shape.file_len() as usize];
    put(&mut bytes, writes);
    bytes
}

fn put(bytes: &mut [u8], writes: &[(u64, Buf)]) {
    for (at, image) in writes {
        bytes[*at as usize..*at as usize + PAGE].copy_from_slice(image);
    }
}

fn present(map: &PresentMap) -> Vec<u64> {
    (0..map.shape().blocks)
        .filter(|&b| map.is_present(b))
        .collect()
}

#[test]
fn the_shape_is_a_slot_for_each_chunk_until_m3_8() {
    let shape = shape();
    assert_eq!(SLOTS_PER_PAGE, 50);
    assert_eq!(shape.chunks(), 300);
    assert_eq!(shape.slots, 300);
    assert_eq!(shape.slot_pages(), 6);
    assert_eq!(shape.file_len(), 7 * 3 * 4096);
}

#[test]
fn a_new_map_is_written_whole_once_and_read_back_empty() {
    let shape = shape();
    let mut map = PresentMap::new(shape, BOOT, Mutants::default());
    let writes = map.write_begin();
    assert_eq!(writes.len() as u64, shape.pages());
    // The first copy of each page.
    for (p, (at, _)) in writes.iter().enumerate() {
        assert_eq!(*at, p as u64 * COPIES * PAGE as u64);
    }
    assert!(!map.has_dirty());
    let read = PresentMap::read(&file(shape, &writes), shape, Mutants::default()).unwrap();
    assert_eq!(read.boot(), BOOT);
    assert_eq!(read.base(), None);
    assert!(present(&read).is_empty());
    assert_eq!(read.figures(), (0, 0));
}

#[test]
fn marks_are_read_back_and_runs_split_by_presence() {
    let shape = shape();
    let mut map = PresentMap::new(shape, BOOT, Mutants::default());
    let mut bytes = file(shape, &map.write_begin());
    assert_eq!(map.mark(250, 20), Ok(true));
    assert_eq!(
        map.mark(255, 3),
        Ok(false),
        "present blocks keep their marks"
    );
    assert_eq!(map.mark(299 * CHUNK_BLOCKS + 8, 100), Ok(true));
    let writes = map.write_begin();
    // Chunks 0 and 1 share page 1; chunk 299 is on page 6.
    let pages: Vec<u64> = writes
        .iter()
        .map(|(at, _)| at / PAGE as u64 / COPIES)
        .collect();
    assert_eq!(pages, vec![1, 6]);
    put(&mut bytes, &writes);
    let read = PresentMap::read(&bytes, shape, Mutants::default()).unwrap();
    let end = shape.blocks;
    let mut expected: Vec<u64> = (250..270).collect();
    expected.extend(end - 2..end);
    assert_eq!(present(&read), expected);
    assert_eq!(
        read.runs(240, 40),
        vec![(240, 10, false), (250, 20, true), (270, 10, false)]
    );
    assert_eq!(
        read.runs(end - 4, 10),
        vec![(end - 4, 2, false), (end - 2, 2, true)]
    );
    assert!(read.all_present(252, 18));
    assert!(!read.all_present(249, 2));
    assert_eq!(read.figures(), (22, 3));
}

#[test]
fn the_same_boot_keeps_tentative_marks_and_another_drops_them() {
    let shape = shape();
    let mut map = PresentMap::new(shape, BOOT, Mutants::default());
    let mut bytes = file(shape, &map.write_begin());
    map.mark(0, 8).unwrap();
    let firming = map.firm_begin();
    map.firm(firming);
    put(&mut bytes, &map.write_begin());
    // Written again while present, blocks 4 to 7 keep their firm mark
    // only, and nothing is to write.
    assert_eq!(map.mark(4, 4), Ok(false));
    assert!(!map.has_dirty());
    map.mark(10, 2).unwrap();
    map.mark(CHUNK_BLOCKS * 5, 3).unwrap();
    put(&mut bytes, &map.write_begin());

    let mut same = PresentMap::read(&bytes, shape, Mutants::default()).unwrap();
    assert_eq!(same.take_up(BOOT), TakeUp::SameBoot);
    assert_eq!(present(&same).len(), 13);
    assert!(same.has_tentative());
    let firming = same.firm_begin();
    same.firm(firming);
    assert!(!same.has_tentative());
    assert_eq!(present(&same).len(), 13);

    let mut other = PresentMap::read(&bytes, shape, Mutants::default()).unwrap();
    let runs = other.take_up(LATER);
    assert_eq!(
        runs,
        TakeUp::OtherBoot(vec![(10, 2), (CHUNK_BLOCKS * 5, 3)])
    );
    assert_eq!(present(&other), (0..8).collect::<Vec<_>>());
    assert_eq!(other.boot(), LATER);
    // Chunk 5's slot is free again, and written so.
    assert_eq!(other.figures(), (8, 1));
    put(&mut bytes, &other.write_begin());
    let again = PresentMap::read(&bytes, shape, Mutants::default()).unwrap();
    assert_eq!(again.boot(), LATER);
    assert_eq!(present(&again), (0..8).collect::<Vec<_>>());
    assert!(!again.has_tentative());
}

#[test]
fn a_take_up_names_its_boot_in_the_header() {
    let shape = shape();
    for (mutants, named) in [
        (Mutants::default(), true),
        (Mutants(Mutants::PRESENT_BOOT_UNRECORDED), false),
    ] {
        let mut map = PresentMap::new(shape, BOOT, mutants);
        let mut bytes = file(shape, &map.write_begin());
        let mut later = PresentMap::read(&bytes, shape, mutants).unwrap();
        later.take_up(LATER);
        put(&mut bytes, &later.write_begin());
        let read = PresentMap::read(&bytes, shape, Mutants::default()).unwrap();
        assert_eq!(read.boot() == LATER, named, "{mutants:?}");
    }
}

#[test]
fn tentative_marks_are_dropped_in_another_boot_unless_trusted() {
    let shape = shape();
    for (mutants, kept) in [
        (Mutants::default(), false),
        (Mutants(Mutants::PRESENT_TENTATIVE_TRUSTED), true),
    ] {
        let mut map = PresentMap::new(shape, BOOT, mutants);
        map.mark(3, 1).unwrap();
        let bytes = file(shape, &map.write_begin());
        let mut read = PresentMap::read(&bytes, shape, mutants).unwrap();
        read.take_up(LATER);
        assert_eq!(read.is_present(3), kept, "{mutants:?}");
    }
}

#[test]
fn a_sync_of_the_image_makes_firm_only_what_was_tentative_when_it_began() {
    let shape = shape();
    for (mutants, firmed) in [
        (Mutants::default(), false),
        (Mutants(Mutants::PRESENT_FIRM_UNSNAPPED), true),
    ] {
        let mut map = PresentMap::new(shape, BOOT, mutants);
        map.mark(0, 1).unwrap();
        let firming = map.firm_begin();
        assert!(!firming.is_empty());
        // Written while the image's sync runs.
        map.mark(1, 1).unwrap();
        map.firm(firming);
        let bytes = file(shape, &map.write_begin());
        let mut read = PresentMap::read(&bytes, shape, Mutants::default()).unwrap();
        read.take_up(LATER);
        assert!(read.is_present(0));
        assert_eq!(read.is_present(1), firmed, "{mutants:?}");
    }
    let map = PresentMap::new(shape, BOOT, Mutants::default());
    assert!(map.firm_begin().is_empty(), "a flush with no new marks");
}

#[test]
fn a_mark_writes_its_page_unless_the_mutant_says_not() {
    let shape = shape();
    for (mutants, written) in [
        (Mutants::default(), true),
        (Mutants(Mutants::PRESENT_MARK_UNWRITTEN), false),
    ] {
        let mut map = PresentMap::new(shape, BOOT, mutants);
        let mut bytes = file(shape, &map.write_begin());
        map.mark(60 * CHUNK_BLOCKS, 1).unwrap();
        put(&mut bytes, &map.write_begin());
        let read = PresentMap::read(&bytes, shape, Mutants::default()).unwrap();
        assert_eq!(read.is_present(60 * CHUNK_BLOCKS), written, "{mutants:?}");
    }
}

#[test]
fn a_full_table_marks_nothing() {
    let shape = Shape {
        identity: ID,
        blocks: 10 * CHUNK_BLOCKS,
        slots: 2,
    };
    let mut map = PresentMap::new(shape, BOOT, Mutants::default());
    let mut bytes = file(shape, &map.write_begin());
    assert_eq!(map.mark(0, 1), Ok(true));
    put(&mut bytes, &map.write_begin());
    // Chunks 3 and 4: one slot is free, two are needed.
    assert_eq!(
        map.mark(3 * CHUNK_BLOCKS, 2 * CHUNK_BLOCKS),
        Err(Full { chunk: 4 })
    );
    assert!(!map.has_dirty());
    assert_eq!(present(&map), vec![0]);
    // Chunk 3 alone fits, in the first free slot (its own place is
    // past the table).
    assert_eq!(map.mark(3 * CHUNK_BLOCKS, 1), Ok(true));
    assert_eq!(map.mark(4 * CHUNK_BLOCKS, 1), Err(Full { chunk: 4 }));
    // Marks in chunks that have a slot go on.
    assert_eq!(map.mark(1, 1), Ok(true));
    put(&mut bytes, &map.write_begin());
    let read = PresentMap::read(&bytes, shape, Mutants::default()).unwrap();
    assert_eq!(present(&read), vec![0, 1, 3 * CHUNK_BLOCKS]);
}

#[test]
fn the_reader_takes_the_newest_whole_copy() {
    let shape = shape();
    let mut map = PresentMap::new(shape, BOOT, Mutants::default());
    let mut bytes = file(shape, &map.write_begin());
    map.sync_begin();
    map.synced(true);
    map.mark(0, 1).unwrap();
    let first = map.write_begin();
    put(&mut bytes, &first);
    map.mark(1, 1).unwrap();
    let second = map.write_begin();
    assert_ne!(first[0].0, second[0].0, "another copy");
    put(&mut bytes, &second);
    let read = PresentMap::read(&bytes, shape, Mutants::default()).unwrap();
    assert_eq!(present(&read), vec![0, 1]);
    // The newest torn: the one before it.
    let mut torn = bytes.clone();
    let at = second[0].0 as usize;
    // Its checksum alone: a torn page whose content reads as a whole
    // one's.
    torn[at + SUM_AT..at + PAGE]
        .iter_mut()
        .for_each(|b| *b ^= 0xff);
    let read = PresentMap::read(&torn, shape, Mutants::default()).unwrap();
    assert_eq!(present(&read), vec![0]);
    // Trusted torn, a page's checksum is not looked at.
    let trusting = PresentMap::read(&torn, shape, Mutants(Mutants::PRESENT_TORN_TRUSTED));
    assert!(trusting.is_ok_and(|m| m.is_present(1)));
    // A whole copy written for another page is not this page's.
    let mut moved = bytes.clone();
    let from = second[0].0 as usize;
    let to = 2 * COPIES as usize * PAGE + 2 * PAGE;
    let page = moved[from..from + PAGE].to_vec();
    moved[to..to + PAGE].copy_from_slice(&page);
    let read = PresentMap::read(&moved, shape, Mutants::default()).unwrap();
    assert_eq!(present(&read), vec![0, 1]);
}

#[test]
fn a_page_no_copy_of_which_is_whole_refuses_the_start() {
    let shape = shape();
    let mut map = PresentMap::new(shape, BOOT, Mutants::default());
    let mut bytes = file(shape, &map.write_begin());
    let page = 3;
    for c in 0..COPIES {
        let at = ((page * COPIES + c) as usize) * PAGE;
        bytes[at + 100] ^= 1;
    }
    assert_eq!(
        PresentMap::read(&bytes, shape, Mutants::default()).unwrap_err(),
        Unreadable::Torn(3)
    );
}

#[test]
fn another_version_identity_or_shape_is_refused() {
    let shape = shape();
    let mut map = PresentMap::new(shape, BOOT, Mutants::default());
    let bytes = file(shape, &map.write_begin());
    assert_eq!(
        PresentMap::read(&bytes[..PAGE], shape, Mutants::default()).unwrap_err(),
        Unreadable::Missing
    );
    let mut longer = bytes.clone();
    longer.extend_from_slice(&[0; PAGE]);
    assert_eq!(
        PresentMap::read(&longer, shape, Mutants::default()).unwrap_err(),
        Unreadable::Shape
    );
    // The version is read before the checksum.
    let mut version = bytes.clone();
    version[24..28].copy_from_slice(&7u32.to_le_bytes());
    assert_eq!(
        PresentMap::read(&version, shape, Mutants::default()).unwrap_err(),
        Unreadable::Version(7)
    );
    let other = Shape {
        identity: *b"another volume..",
        ..shape
    };
    assert_eq!(
        PresentMap::read(&bytes, other, Mutants::default()).unwrap_err(),
        Unreadable::Identity
    );
    let fewer = Shape {
        slots: shape.slots - 1,
        ..shape
    };
    let mut map = PresentMap::new(fewer, BOOT, Mutants::default());
    let bytes = file(fewer, &map.write_begin());
    let mut padded = bytes.clone();
    padded.resize(shape.file_len() as usize, 0);
    // Same length, another table size.
    assert_eq!(fewer.file_len(), shape.file_len());
    assert_eq!(
        PresentMap::read(&padded, shape, Mutants::default()).unwrap_err(),
        Unreadable::Shape
    );
}

#[test]
fn content_no_write_makes_is_refused() {
    let shape = shape();
    type Corrupt = (&'static str, fn(&mut Slot));
    let cases: [Corrupt; 4] = [
        ("flags, which this version sets none of", |s| s.flags = 1),
        ("past the volume", |s| s.chunk = 300),
        ("marks past the end", |s| {
            s.chunk = 299;
            s.firm[0] = 1 << 10;
        }),
        ("free with marks", |s| {
            s.chunk = FREE;
            s.firm[0] = 1;
        }),
    ];
    for (name, damage) in cases {
        let mut map = PresentMap::new(shape, BOOT, Mutants::default());
        map.mark(0, 1).unwrap();
        let index = map.by_chunk[&0];
        damage(&mut map.slots[index]);
        let bytes = file(shape, &map.write_begin());
        assert!(
            matches!(
                PresentMap::read(&bytes, shape, Mutants::default()),
                Err(Unreadable::Format(_))
            ),
            "{name}"
        );
    }
    // Two slots for one chunk.
    let mut map = PresentMap::new(shape, BOOT, Mutants::default());
    map.mark(0, 1).unwrap();
    map.slots[1] = map.slots[0];
    let bytes = file(shape, &map.write_begin());
    assert!(matches!(
        PresentMap::read(&bytes, shape, Mutants::default()),
        Err(Unreadable::Format(_))
    ));
}

/// Bytes version 2 leaves zero, in the header, after a page's last
/// slot, and in the slots past the table on its last page, are refused
/// in every copy of their page (nit 4 of #198's review): a later
/// version may give them a meaning.
#[test]
fn bytes_this_version_leaves_zero_are_refused() {
    // 300 slots fill six pages; 10 leave most of one page past the
    // table.
    for shape in [shape(), Shape::for_volume(ID, 10 * CHUNK_BLOCKS)] {
        let mut map = PresentMap::new(shape, BOOT, Mutants::default());
        map.mark(0, 1).unwrap();
        let bytes = file(shape, &map.write_begin());
        PresentMap::read(&bytes, shape, Mutants::default()).unwrap();
        let used_on_last = shape.slots - (shape.slot_pages() - 1) * SLOTS_PER_PAGE;
        let past_table = BODY_AT + used_on_last as usize * SLOT_BYTES;
        let mut places = vec![
            (0, 28),
            (0, 82),
            (0, 88),
            (0, 119),
            (0, 120),
            (0, 151),
            (0, 152),
            (0, SUM_AT - 1),
            (
                1,
                BODY_AT + SLOTS_PER_PAGE.min(shape.slots) as usize * SLOT_BYTES,
            ),
            (1, SUM_AT - 1),
            (shape.slot_pages(), past_table),
        ];
        if past_table + SLOT_BYTES < SUM_AT {
            // The chunk word of a slot past the table.
            places.push((shape.slot_pages(), past_table + SLOT_BYTES));
        }
        for (page, at) in places {
            let mut damaged = bytes.clone();
            for c in 0..COPIES {
                let from = ((page * COPIES + c) as usize) * PAGE;
                let copy = &mut damaged[from..from + PAGE];
                copy[at] = 1;
                seal(copy);
            }
            assert!(
                matches!(
                    PresentMap::read(&damaged, shape, Mutants::default()),
                    Err(Unreadable::Format(_))
                ),
                "{} slots, byte {at} of page {page}",
                shape.slots
            );
        }
        // With a base named, its 32 bytes are read and the rest still
        // refused.
        map.set_base([0xcd; 32]);
        let mut based = bytes.clone();
        put(&mut based, &map.write_begin());
        PresentMap::read(&based, shape, Mutants::default()).unwrap();
        for at in [120, 151, 152] {
            let mut damaged = based.clone();
            for c in 0..COPIES {
                let copy = &mut damaged[c as usize * PAGE..(c as usize + 1) * PAGE];
                copy[at] = 1;
                seal(copy);
            }
            assert!(
                matches!(
                    PresentMap::read(&damaged, shape, Mutants::default()),
                    Err(Unreadable::Format(_))
                ),
                "byte {at} with a base and no pending cut"
            );
        }
    }
}

/// Set `at` to `value` in every copy of the header, sealed again.
fn damage_header(bytes: &mut [u8], at: usize, value: &[u8]) {
    for c in 0..COPIES as usize {
        let copy = &mut bytes[c * PAGE..(c + 1) * PAGE];
        copy[at..at + value.len()].copy_from_slice(value);
        seal(copy);
    }
}

const CUT: PendingCut = PendingCut {
    cut: CommittedCut {
        state: [0x5a; 16],
        number: 7,
        group: 0x0102_0304_0506_0708,
    },
    token: Some(*b"0123456789abcdef"),
};

/// M3.1c: the pending cut is written in the header and read back, and
/// the commit's arrival makes it the base and clears it, with the
/// header alone to write.
#[test]
fn the_pending_cut_is_carried_in_the_header_and_cleared_by_the_advance() {
    let shape = shape();
    let mut map = PresentMap::new(shape, BOOT, Mutants::default());
    map.mark(0, 1).unwrap();
    let mut bytes = file(shape, &map.write_begin());
    map.set_base([0xab; 32]);
    map.set_pending(CUT);
    let writes = map.write_begin_header();
    assert_eq!(writes.len(), 1, "the header alone");
    assert!(!map.header_dirty());
    put(&mut bytes, &writes);
    let read = PresentMap::read(&bytes, shape, Mutants::default()).unwrap();
    assert_eq!(read.base(), Some([0xab; 32]));
    assert_eq!(read.pending(), Some(CUT));
    assert_eq!(present(&read), vec![0], "the marks are kept");
    map.advance([0xef; 32]);
    assert!(map.header_dirty());
    put(&mut bytes, &map.write_begin_header());
    let read = PresentMap::read(&bytes, shape, Mutants::default()).unwrap();
    assert_eq!(read.base(), Some([0xef; 32]));
    assert_eq!(read.pending(), None);
    // Nothing to write, nothing written.
    assert!(map.write_begin_header().is_empty());
}

/// M3.1c: a file of version 1 is read as one that names no pending cut,
/// and refused where its pending flag is not zero; a flag that is
/// neither 0 nor 1 is refused in version 2.
#[test]
fn version_1_is_read_with_no_pending_cut_and_a_bad_flag_is_refused() {
    let shape = shape();
    let mut map = PresentMap::new(shape, BOOT, Mutants::default());
    map.set_base([0xab; 32]);
    let bytes = file(shape, &map.write_begin());
    let mut old = bytes.clone();
    damage_header(&mut old, 24, &VERSION_NO_PENDING.to_le_bytes());
    let read = PresentMap::read(&old, shape, Mutants::default()).unwrap();
    assert_eq!(read.base(), Some([0xab; 32]));
    assert_eq!(read.pending(), None);
    let mut flagged = old.clone();
    damage_header(&mut flagged, 81, &[1]);
    assert!(matches!(
        PresentMap::read(&flagged, shape, Mutants::default()),
        Err(Unreadable::Format(_))
    ));
    let mut two = bytes.clone();
    damage_header(&mut two, 81, &[2]);
    assert!(matches!(
        PresentMap::read(&two, shape, Mutants::default()),
        Err(Unreadable::Format(_))
    ));
}

/// S1 of #207's review: the pending cut's token is written at bytes
/// 152..168 with its flag at 82, and the cut where the module docs say;
/// the version is 3.
#[test]
fn the_pending_cuts_token_is_laid_out_as_documented() {
    let shape = shape();
    let mut map = PresentMap::new(shape, BOOT, Mutants::default());
    let mut bytes = file(shape, &map.write_begin());
    map.set_base([0xab; 32]);
    map.set_pending(CUT);
    put(&mut bytes, &map.write_begin_header());
    let read = PresentMap::read(&bytes, shape, Mutants::default()).unwrap();
    // The header's newest copy is the one read.
    let header = (0..COPIES as usize)
        .map(|c| &bytes[c * PAGE..(c + 1) * PAGE])
        .max_by_key(|copy| u64::from_le_bytes(copy[8..16].try_into().unwrap()))
        .unwrap();
    assert_eq!(&header[24..28], &3u32.to_le_bytes());
    assert_eq!((header[81], header[82]), (1, 1));
    assert_eq!(&header[120..136], &[0x5a; 16]);
    assert_eq!(&header[136..144], &7u64.to_le_bytes());
    assert_eq!(&header[144..152], &0x0102_0304_0506_0708u64.to_le_bytes());
    assert_eq!(&header[152..168], b"0123456789abcdef");
    assert!(header[168..SUM_AT].iter().all(|&b| b == 0));
    assert_eq!(read.pending(), Some(CUT));
    // A pending cut with no token writes neither flag nor bytes.
    let untokened = PendingCut { token: None, ..CUT };
    map.set_pending(untokened);
    put(&mut bytes, &map.write_begin_header());
    let read = PresentMap::read(&bytes, shape, Mutants::default()).unwrap();
    assert_eq!(read.pending(), Some(untokened));
}

/// S1 of #207's review: a file of version 2 is read as one whose pending
/// cut has no token, and refused where its token flag is not zero; a
/// token flag with no pending cut, or that is neither 0 nor 1, is
/// refused, and so are token bytes with no flag.
#[test]
fn version_2_is_read_with_no_token_and_a_stray_token_is_refused() {
    let shape = shape();
    let mut map = PresentMap::new(shape, BOOT, Mutants::default());
    map.set_base([0xab; 32]);
    map.set_pending(PendingCut { token: None, ..CUT });
    let bytes = file(shape, &map.write_begin());
    let mut old = bytes.clone();
    damage_header(&mut old, 24, &VERSION_NO_TOKEN.to_le_bytes());
    let read = PresentMap::read(&old, shape, Mutants::default()).unwrap();
    assert_eq!(read.pending(), Some(PendingCut { token: None, ..CUT }));
    let refused = |bytes: &[u8], what: &str| {
        assert!(
            matches!(
                PresentMap::read(bytes, shape, Mutants::default()),
                Err(Unreadable::Format(_))
            ),
            "{what}"
        );
    };
    let mut flagged = old.clone();
    damage_header(&mut flagged, 82, &[1]);
    refused(&flagged, "a token flag in version 2");
    let mut two = bytes.clone();
    damage_header(&mut two, 82, &[2]);
    refused(&two, "a token flag of 2");
    let mut stray = bytes.clone();
    damage_header(&mut stray, 160, &[1]);
    refused(&stray, "token bytes with no flag");
    let mut alone = PresentMap::new(shape, BOOT, Mutants::default());
    alone.set_base([0xab; 32]);
    let mut alone = file(shape, &alone.write_begin());
    damage_header(&mut alone, 82, &[1]);
    refused(&alone, "a token flag with no pending cut");
    let mut past = bytes.clone();
    damage_header(&mut past, 168, &[1]);
    refused(&past, "a byte past the token");
}

#[test]
fn the_base_is_carried_in_the_header() {
    let shape = shape();
    let mut map = PresentMap::new(shape, BOOT, Mutants::default());
    let mut bytes = file(shape, &map.write_begin());
    map.set_base([0xab; 32]);
    let writes = map.write_begin();
    assert_eq!(writes.len(), 1);
    put(&mut bytes, &writes);
    let read = PresentMap::read(&bytes, shape, Mutants::default()).unwrap();
    assert_eq!(read.base(), Some([0xab; 32]));
}

/// The lead's trace on N1's two copies: a write of a page while the
/// sync that covers its previous write runs. With two copies it goes
/// over the covered one, and a power cut that tears it after the sync
/// has ended leaves only the version before: the firm marks a flush
/// was completed on are lost.
#[test]
fn a_write_during_a_sync_never_goes_over_the_copy_it_covers() {
    let shape = shape();
    for (mutants, kept) in [
        (Mutants::default(), true),
        (Mutants(Mutants::PRESENT_TWO_COPIES), false),
    ] {
        let mut map = PresentMap::new(shape, BOOT, mutants);
        let mut bytes = file(shape, &map.write_begin());
        map.sync_begin();
        map.synced(true);
        // A write, and a flush: the image synced, the marks firm, the
        // map's sync begun.
        map.mark(0, 1).unwrap();
        put(&mut bytes, &map.write_begin());
        let firming = map.firm_begin();
        map.firm(firming);
        put(&mut bytes, &map.write_begin());
        map.sync_begin();
        // A write while the map's sync runs, to the same page.
        map.mark(1, 1).unwrap();
        let during = map.write_begin();
        // The sync ends: the flush completes on block 0's firm mark.
        map.synced(true);
        // A power cut tears the write made during the sync.
        let mut torn = bytes.clone();
        put(&mut torn, &during);
        let at = during[0].0 as usize;
        torn[at + 512..at + 1024].fill(0);
        let mut read = PresentMap::read(&torn, shape, Mutants::default()).unwrap();
        read.take_up(LATER);
        assert_eq!(read.is_present(0), kept, "{mutants:?}");
    }
}

#[test]
fn copies_are_chosen_around_the_synced_and_the_covered_one() {
    let shape = shape();
    let mut map = PresentMap::new(shape, BOOT, Mutants::default());
    let copy = |writes: Vec<(u64, Buf)>| writes[0].0 / PAGE as u64 % COPIES;
    let mark = |map: &mut PresentMap, block| {
        map.mark(block, 1).unwrap();
        copy(map.write_begin())
    };
    // Page 1 is new: copy 0, then copy 1 (not the last written), and
    // the sync covers copy 1.
    assert_eq!(copy(map.write_begin()), 0);
    assert_eq!(mark(&mut map, 0), 1);
    map.sync_begin();
    // Not 1 (covered); 0 and 2 by turns, never the one last written.
    assert_eq!(mark(&mut map, 1), 0);
    assert_eq!(mark(&mut map, 2), 2);
    assert_eq!(mark(&mut map, 3), 0);
    map.synced(true);
    // Synced: 1. Last: 0. Left: 2.
    assert_eq!(mark(&mut map, 4), 2);
    assert_eq!(mark(&mut map, 5), 0);
}

/// A sync covers only the pages handed out before it began, and a page
/// left dirty is not recorded as synced by it: the header that
/// [`PresentMap::write_begin_slots`] leaves out keeps its synced copy
/// through the slots' sync, and its writes after it never go over that
/// copy (finding 2 of #202's review, on A). Handed out before the
/// slots' sync, as the store did before #202, the header would be
/// recorded synced at a copy not yet written, and its next write but
/// one would go over the copy that holds its newest synced version.
/// The store's own order (`write_present`) is not seen by any test:
/// both orders leave the same file and record once the header's sync
/// has ended.
#[test]
fn a_sync_covers_only_the_pages_handed_out_before_it() {
    let shape = shape();
    let header_copy = |writes: &[(u64, Buf)]| {
        writes
            .iter()
            .find(|(at, _)| *at < COPIES * PAGE as u64)
            .map(|(at, _)| at / PAGE as u64)
    };
    for slots_first in [true, false] {
        let mut map = PresentMap::new(shape, BOOT, Mutants::default());
        map.write_begin();
        map.sync_begin();
        map.synced(true);
        map.set_base([1; 32]);
        map.mark(0, 1).unwrap();
        let first = if slots_first {
            let slots = map.write_begin_slots();
            assert_eq!(header_copy(&slots), None, "the header stays out");
            assert!(map.header_dirty());
            map.sync_begin();
            map.synced(true);
            map.write_begin()
        } else {
            let all = map.write_begin();
            map.sync_begin();
            map.synced(true);
            all
        };
        assert_eq!(header_copy(&first), Some(1), "slots first {slots_first}");
        map.set_base([2; 32]);
        let next = header_copy(&map.write_begin());
        let expected = if slots_first { 2 } else { 0 };
        assert_eq!(next, Some(expected), "slots first {slots_first}");
    }
}

const APPROVED: Approved = Approved {
    head: [0x4e; 32],
    row: Some(ApprovedRow {
        cut: CommittedCut {
            state: [0x77; 16],
            number: 9,
            group: 90,
        },
        commit: Some([0x99; 32]),
        token: Some(*b"another's token."),
    }),
};

/// The newest copy of the header in `bytes`.
fn newest_header(bytes: &[u8]) -> &[u8] {
    (0..COPIES as usize)
        .map(|c| &bytes[c * PAGE..(c + 1) * PAGE])
        .max_by_key(|copy| u64::from_le_bytes(copy[8..16].try_into().unwrap()))
        .unwrap()
}

/// M3.8 Q8: a rebase's mark is written as version 4, laid out as the
/// module docs say, and read back with its approved head and row; with
/// the mark cleared the header is version 3 again.
#[test]
fn a_rebase_mark_is_version_4_and_laid_out_as_documented() {
    let shape = shape();
    let mut map = PresentMap::new(shape, BOOT, Mutants::default());
    map.set_base([0xab; 32]);
    let mut bytes = file(shape, &map.write_begin());
    for mark in [RebaseMark::Begun(APPROVED), RebaseMark::Rebased(APPROVED)] {
        map.set_rebase_mark(Some(mark));
        put(&mut bytes, &map.write_begin_header());
        let header = newest_header(&bytes);
        assert_eq!(&header[24..28], &4u32.to_le_bytes());
        assert_eq!(header[83], mark.code());
        assert_eq!((header[84], header[85], header[86]), (1, 1, 1));
        assert_eq!(&header[168..200], &[0x4e; 32]);
        assert_eq!(&header[200..216], &[0x77; 16]);
        assert_eq!(&header[216..224], &9u64.to_le_bytes());
        assert_eq!(&header[224..232], &90u64.to_le_bytes());
        assert_eq!(&header[232..264], &[0x99; 32]);
        assert_eq!(&header[264..280], b"another's token.");
        assert!(header[280..SUM_AT].iter().all(|&b| b == 0));
        let read = PresentMap::read(&bytes, shape, Mutants::default()).unwrap();
        assert_eq!(read.rebase_mark(), Some(mark));
    }
    // A row with no commit and no token, and no row.
    for row in [
        APPROVED.row.map(|row| ApprovedRow {
            commit: None,
            token: None,
            ..row
        }),
        None,
    ] {
        let mark = RebaseMark::Rebased(Approved { row, ..APPROVED });
        map.set_rebase_mark(Some(mark));
        put(&mut bytes, &map.write_begin_header());
        let read = PresentMap::read(&bytes, shape, Mutants::default()).unwrap();
        assert_eq!(read.rebase_mark(), Some(mark));
    }
    map.advance([0xef; 32]);
    put(&mut bytes, &map.write_begin_header());
    assert_eq!(&newest_header(&bytes)[24..28], &3u32.to_le_bytes());
    let read = PresentMap::read(&bytes, shape, Mutants::default()).unwrap();
    assert_eq!(read.rebase_mark(), None);
}

/// A version 4 header with no mark, a mark of another value, a flag that
/// is not 0 or 1, and bytes past what the mark names, are refused; and
/// a mark's byte in version 3.
#[test]
fn a_rebase_mark_no_write_makes_is_refused() {
    let shape = shape();
    let mut map = PresentMap::new(shape, BOOT, Mutants::default());
    map.set_base([0xab; 32]);
    let plain = file(shape, &map.write_begin());
    map.set_rebase_mark(Some(RebaseMark::Rebased(Approved {
        row: None,
        ..APPROVED
    })));
    let mut marked = plain.clone();
    put(&mut marked, &map.write_begin_header());
    PresentMap::read(&marked, shape, Mutants::default()).unwrap();
    let refused = |bytes: &[u8], what: &str| {
        assert!(
            matches!(
                PresentMap::read(bytes, shape, Mutants::default()),
                Err(Unreadable::Format(_))
            ),
            "{what}"
        );
    };
    let damaged = |base: &[u8], at: usize, value: u8| {
        let mut bytes = base.to_vec();
        damage_header(&mut bytes, at, &[value]);
        bytes
    };
    refused(&damaged(&marked, 83, 0), "version 4 with no mark");
    refused(&damaged(&marked, 83, 3), "a mark of 3");
    refused(&damaged(&marked, 84, 2), "a row flag of 2");
    refused(&damaged(&marked, 85, 1), "a commit with no row");
    refused(&damaged(&marked, 87, 1), "byte 87");
    refused(&damaged(&marked, 210, 1), "row bytes with no row");
    refused(&damaged(&marked, 300, 1), "past the mark");
    refused(&damaged(&plain, 83, 1), "a mark in version 3");
    refused(&damaged(&plain, 170, 1), "a head in version 3");
}

/// A daemon from before M3.8 Q8 reads versions 1 to 3 only, and refuses
/// a version 4 header found on any copy of page 0, not only the newest
/// (`read`'s first loop): so the older copies keep it out for about two
/// header writes after the mark is cleared. This errs safe and is kept
/// on purpose; this test pins it, so that nobody "fixes" it.
#[test]
fn a_reader_of_versions_1_to_3_refuses_a_version_4_header_on_any_copy() {
    let old = [VERSION_NO_PENDING, VERSION_NO_TOKEN, VERSION];
    let shape = shape();
    let mut map = PresentMap::new(shape, BOOT, Mutants::default());
    map.set_base([0xab; 32]);
    let mut bytes = file(shape, &map.write_begin());
    PresentMap::read_versions(&bytes, shape, Mutants::default(), &old).unwrap();
    map.set_rebase_mark(Some(RebaseMark::Rebased(APPROVED)));
    put(&mut bytes, &map.write_begin_header());
    assert_eq!(
        PresentMap::read_versions(&bytes, shape, Mutants::default(), &old).unwrap_err(),
        Unreadable::Version(4),
        "the newest copy is version 4"
    );
    // The advance clears the mark: the newest copy is version 3, an
    // older one still version 4.
    map.advance([0xef; 32]);
    put(&mut bytes, &map.write_begin_header());
    assert_eq!(&newest_header(&bytes)[24..28], &3u32.to_le_bytes());
    PresentMap::read(&bytes, shape, Mutants::default()).unwrap();
    assert_eq!(
        PresentMap::read_versions(&bytes, shape, Mutants::default(), &old).unwrap_err(),
        Unreadable::Version(4),
        "an older copy is version 4"
    );
    // Two more writes of the header, and none is.
    for _ in 0..2 {
        map.set_base([0xef; 32]);
        put(&mut bytes, &map.write_begin_header());
    }
    PresentMap::read_versions(&bytes, shape, Mutants::default(), &old).unwrap();
}
