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
    let sealed = |mut b: [u8; RECORD_LEN]| {
        let sum = crc32c::crc32c(&b[..RECORD_LEN - 4]);
        b[RECORD_LEN - 4..].copy_from_slice(&sum.to_le_bytes());
        b
    };
    assert!(Record::decode(&bytes[..RECORD_LEN - 1]).is_err());
    let mut torn = bytes;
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
        let mut damaged = bytes;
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
