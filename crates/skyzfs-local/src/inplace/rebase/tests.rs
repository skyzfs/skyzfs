use super::*;

fn a_record() -> Record {
    Record {
        identity: *b"a rebased volume",
        mode: Mode::Discard,
        old_base: [0xc0; 32],
        old_pending: Some(PendingCut {
            cut: CommittedCut {
                state: [0x5a; 16],
                number: 4,
                group: 40,
            },
            token: Some(*b"the pending tokn"),
        }),
        approved: Approved {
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
        },
        stated: Stated::Agent,
        start: None,
    }
}

/// Every field is read back as written, with and without what is
/// optional, and the layout is the documented one.
#[test]
fn a_record_is_read_back_as_written() {
    let full = a_record();
    let bytes = full.encode();
    assert_eq!(&bytes[0..8], b"SKZREBAS");
    assert_eq!(&bytes[112..144], &[0x4e; 32]);
    assert_eq!((bytes[12], bytes[13]), (1, 1));
    assert_eq!(Record::decode(&bytes), Ok(full));
    let mut bare = full;
    bare.old_pending = None;
    bare.approved.row = None;
    bare.stated = Stated::Operator;
    assert_eq!(Record::decode(&bare.encode()), Ok(bare));
    let mut no_token = full;
    if let Some(row) = &mut no_token.approved.row {
        row.token = None;
        row.commit = None;
    }
    if let Some(pending) = &mut no_token.old_pending {
        pending.token = None;
    }
    assert_eq!(Record::decode(&no_token.encode()), Ok(no_token));
}

/// Anything no write makes is refused: another length, magic, version,
/// mode or statement, a flag that is not 0 or 1, bytes it leaves zero,
/// a checksum that does not hold.
#[test]
fn a_record_no_write_makes_is_refused() {
    let mut bare = a_record();
    bare.old_pending = None;
    bare.approved.row = None;
    let bytes = bare.encode();
    let sealed = |mut b: Vec<u8>| {
        let sum = crc32c::crc32c(&b[..RECORD_LEN - 4]);
        b[RECORD_LEN - 4..].copy_from_slice(&sum.to_le_bytes());
        b
    };
    assert!(Record::decode(&bytes[..RECORD_LEN - 1]).is_err());
    let mut torn = bytes.clone();
    torn[20] ^= 1;
    assert!(Record::decode(&torn).is_err(), "the checksum");
    for (at, value) in [
        (0, b'X'),
        (8, 2),
        (12, 2),
        (13, 3),
        (14, 2),
        (15, 1),
        (70, 1),
        (144, 2),
        (145, 1),
        (147, 1),
        (200, 1),
    ] {
        let mut damaged = bytes.clone();
        damaged[at] = value;
        assert!(
            Record::decode(&sealed(damaged)).is_err(),
            "byte {at} = {value}"
        );
    }
}

#[test]
fn a_step_is_named_as_the_hook_takes_it() {
    for step in Step::ALL {
        assert_eq!(Step::named(step.name()), Some(step));
    }
    assert_eq!(Step::named("pin"), None);
}

fn a_keep_record() -> Record {
    Record {
        mode: Mode::Keep,
        start: Some(*b"the start token."),
        ..a_record()
    }
}

/// A keep's record is version 2, 248 bytes, the start token at 228..244;
/// a discard's is still version 1, 232 bytes. This reader reads both,
/// with and without a token.
#[test]
fn a_keep_record_is_version_2_and_both_versions_are_read() {
    let keep = a_keep_record();
    let bytes = keep.encode();
    assert_eq!(bytes.len(), RECORD_LEN_KEEP);
    assert_eq!(&bytes[8..12], &2u32.to_le_bytes());
    assert_eq!(bytes[12], 2);
    assert_eq!(&bytes[228..244], b"the start token.");
    assert_eq!(Record::decode(&bytes), Ok(keep));
    let no_token = Record {
        start: None,
        ..keep
    };
    assert_eq!(Record::decode(&no_token.encode()), Ok(no_token));
    let discard = a_record();
    assert_eq!(discard.encode().len(), RECORD_LEN);
    assert_eq!(Record::decode(&discard.encode()), Ok(discard));
}

/// A reader of version 1 alone (a daemon from before M3.10) refuses a
/// keep's record on its length, in the words the plan names; a version
/// 2 record of mode 1 and a version 1 record of mode 2 are refused, and
/// so is a byte of the version 1 part that a keep leaves zero.
#[test]
fn a_version_1_reader_refuses_a_keep_record_and_mismatches_are_refused() {
    let bytes = a_keep_record().encode();
    assert_eq!(
        Record::decode_versions(&bytes, &[1]),
        Err("248 bytes, and a record is 232".to_string())
    );
    let reseal = |mut b: Vec<u8>| {
        let len = b.len();
        let sum = crc32c::crc32c(&b[..len - 4]);
        b[len - 4..].copy_from_slice(&sum.to_le_bytes());
        b
    };
    let mut mode_1 = bytes.clone();
    mode_1[12] = 1;
    assert!(
        Record::decode(&reseal(mode_1)).is_err(),
        "version 2, mode 1"
    );
    let mut mode_2 = a_record().encode();
    mode_2[12] = 2;
    assert!(
        Record::decode(&reseal(mode_2)).is_err(),
        "version 1, mode 2"
    );
    let mut version_1 = bytes.clone();
    version_1[8] = 1;
    assert!(
        Record::decode(&reseal(version_1)).is_err(),
        "version 1, 248 bytes"
    );
    let mut zero = bytes.clone();
    zero[147] = 1;
    assert!(Record::decode(&reseal(zero)).is_err(), "byte 147");
    let mut torn = bytes;
    torn[230] ^= 1;
    assert!(
        Record::decode(&torn).is_err(),
        "the checksum covers the token"
    );
}

/// Every kill point is named as the hook takes it, `fetch:N` and
/// `batch:N` too, and each occurs in the mode it is listed for.
#[test]
fn a_point_is_named_as_the_hook_takes_it() {
    for step in Step::ALL.into_iter().chain(Step::KEEP).chain(Step::ABORT) {
        assert_eq!(Point::named(step.name()), Some(Point::Step(step)));
    }
    assert_eq!(Point::named("fetch:3"), Some(Point::Fetch(3)));
    assert_eq!(Point::named("batch:1"), Some(Point::Batch(1)));
    for bad in ["fetch:0", "fetch:", "batch:x", "pin", "fetch"] {
        assert_eq!(Point::named(bad), None, "{bad}");
    }
    assert!(Point::Fetch(1).occurs_in(Mode::Keep, false));
    assert!(!Point::Fetch(1).occurs_in(Mode::Discard, false));
    assert!(!Point::Step(Step::Slots).occurs_in(Mode::Keep, false));
    assert!(!Point::Step(Step::Copies).occurs_in(Mode::Discard, false));
    assert!(Point::Step(Step::Abort).occurs_in(Mode::Keep, true));
    assert!(!Point::Step(Step::Begun).occurs_in(Mode::Keep, true));
}
