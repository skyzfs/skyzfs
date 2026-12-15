//! The uploader's side of the cross-test of the cut's row with node B's
//! codec (`bins/skyzfs-nodeb`, `the_row_codec_is_the_uploaders`).
//!
//! Node B reads the rows the uploader writes, and writes rows the uploader
//! reads, in a codec of its own. Its test compares the two codecs byte for
//! byte. This side pins the uploader's codec against the layout written
//! out here by hand, with no call to `row::encode` in the expected bytes,
//! so that a change on either side shows as a difference from the same
//! fixed bytes and the same table of what is read:
//!
//! | version | length | read as |
//! |---|---|---|
//! | 1 | 34 | the cut, no commit, no token |
//! | 2 | 66 | the cut and the commit |
//! | 3 | 82 | the cut, the commit and the token at 66..82 |
//! | 1, 2 or 3 | any other | refused for its length |
//! | any other | any | refused for its version |
//! | none (0 or 1 byte) | | refused for its length |
//!
//! The lengths run to 100, past version 3's 82, and the versions include
//! ones whose high byte is set, so that a reader that looks at one byte of
//! the version, or reads a prefix of a longer row, differs from this table.

use skynbd_types::CommitHash;
use skyzfs_local::inplace::CommittedCut;
use skyzfs_upload::row::{
    self, Named, Row, RowError, Token, ROW_LEN, ROW_TOKEN_LEN, ROW_V1_LEN, ROW_VERSION,
    ROW_VERSION_TOKEN,
};

/// The cuts of node B's test, and one more whose fields differ in every
/// byte, so that a field read at the wrong offset or the wrong byte order
/// shows.
const CUTS: [([u8; 16], u64, u64); 5] = [
    ([0u8; 16], 0, 0),
    ([0x5e; 16], 1, 7),
    (*b"0123456789abcdef", u64::MAX, u64::MAX - 1),
    ([0xff; 16], 1 << 40, 3 << 50),
    (
        *b"state's name 16b",
        0x0102_0304_0506_0708,
        0x1112_1314_1516_1718,
    ),
];

/// The commits: all zero and all set, as node B's test has them, and one
/// of 32 distinct bytes, so that a commit read with its halves swapped or
/// its bytes reversed is not the same (S-1 of #217's review).
const COMMITS: [CommitHash; 3] = [[0u8; 32], [0xab; 32], *b"0123456789abcdefghijklmnopqrstuv"];

/// Tokens: all zero (which is a token, not its absence), all set, and one
/// whose bytes all differ.
const TOKENS: [Token; 3] = [[0u8; 16], [0xff; 16], *b"a pending token."];

/// The versions the refusal is checked for: the three that are read, the
/// ones on either side, ones whose low byte is a version that is read
/// but whose high byte is not zero, and each read version (and the next)
/// in the high byte, which is how a reader of the wrong byte order would
/// see it (S-2 of #217's review).
const VERSIONS: [u16; 15] = [
    0, 1, 2, 3, 4, 0x0100, 0x0101, 0x0102, 0x0103, 0x0200, 0x0201, 0x0300, 0x0302, 0x0400, 0xffff,
];

/// The row's bytes, laid out by hand from the module's table.
fn by_hand(
    version: u16,
    cut: &CommittedCut,
    commit: Option<&CommitHash>,
    token: Option<&Token>,
) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&version.to_le_bytes());
    b.extend_from_slice(&cut.state);
    b.extend_from_slice(&cut.number.to_le_bytes());
    b.extend_from_slice(&cut.group.to_le_bytes());
    if let Some(commit) = commit {
        b.extend_from_slice(commit);
    }
    if let Some(token) = token {
        b.extend_from_slice(token);
    }
    b
}

/// What the table says the uploader makes of a row of `version` and
/// `len` bytes: `Ok(())` where it is read.
fn expected(version: Option<u16>, len: usize) -> Result<(), RowError> {
    match version {
        None => Err(RowError::Length(len)),
        Some(1) if len == 34 => Ok(()),
        Some(2) if len == 66 => Ok(()),
        Some(3) if len == 82 => Ok(()),
        Some(1..=3) => Err(RowError::Length(len)),
        Some(v) => Err(RowError::Version(v)),
    }
}

#[test]
fn the_lengths_are_the_tables() {
    assert_eq!(
        (ROW_V1_LEN, ROW_LEN, ROW_TOKEN_LEN),
        (34, 66, 82),
        "versions 1, 2 and 3"
    );
    assert_eq!((ROW_VERSION, ROW_VERSION_TOKEN), (2, 3));
}

/// One row of each version as fixed bytes, written out in full: what node
/// B's side can hold its own codec to without this crate.
#[test]
fn a_row_of_each_version_is_these_bytes() {
    let cut = CommittedCut {
        state: *b"state's name 16b",
        number: 0x0102_0304_0506_0708,
        group: 0x1112_1314_1516_1718,
    };
    let commit: CommitHash = *b"0123456789abcdefghijklmnopqrstuv";
    let token: Token = *b"a pending token.";
    let head: [u8; 32] = [
        b's', b't', b'a', b't', b'e', b'\'', b's', b' ', b'n', b'a', b'm', b'e', b' ', b'1', b'6',
        b'b', 0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01, 0x18, 0x17, 0x16, 0x15, 0x14, 0x13,
        0x12, 0x11,
    ];
    let v1: Vec<u8> = [&[1u8, 0][..], &head].concat();
    let v2: Vec<u8> = [&[2u8, 0][..], &head, b"0123456789abcdefghijklmnopqrstuv"].concat();
    let v3: Vec<u8> = [
        &[3u8, 0][..],
        &head,
        b"0123456789abcdefghijklmnopqrstuv",
        b"a pending token.",
    ]
    .concat();
    assert_eq!((v1.len(), v2.len(), v3.len()), (34, 66, 82));

    assert_eq!(row::encode(&cut, &commit), v2);
    assert_eq!(row::encode_with(&cut, &commit, None), v2);
    assert_eq!(row::encode_with(&cut, &commit, Some(&token)), v3);

    let named = |commit, token| Named { cut, commit, token };
    assert_eq!(row::decode(&v1), Ok(named(None, None)));
    assert_eq!(row::decode(&v2), Ok(named(Some(commit), None)));
    assert_eq!(row::decode(&v3), Ok(named(Some(commit), Some(token))));
    assert_eq!(
        Row::of(Some(&v3)),
        Row::Named(named(Some(commit), Some(token)))
    );
}

/// Every cut, commit and token of the set, in each version: the uploader
/// writes the bytes laid out by hand and reads each field back from them.
#[test]
fn every_row_of_the_set_is_written_and_read_as_laid_out() {
    for (state, number, group) in CUTS {
        let cut = CommittedCut {
            state,
            number,
            group,
        };
        let v1 = by_hand(1, &cut, None, None);
        assert_eq!(
            row::decode(&v1),
            Ok(Named {
                cut,
                commit: None,
                token: None
            })
        );
        for commit in COMMITS {
            let v2 = by_hand(2, &cut, Some(&commit), None);
            assert_eq!(
                row::encode(&cut, &commit),
                v2,
                "version 2, cut {number} group {group}, commit {commit:02x?}"
            );
            assert_eq!(
                row::decode(&v2),
                Ok(Named {
                    cut,
                    commit: Some(commit),
                    token: None
                })
            );
            for token in TOKENS {
                let v3 = by_hand(3, &cut, Some(&commit), Some(&token));
                assert_eq!(
                    row::encode_with(&cut, &commit, Some(&token)),
                    v3,
                    "version 3, cut {number} group {group}, commit {commit:02x?}, token {token:02x?}"
                );
                assert_eq!(
                    row::decode(&v3),
                    Ok(Named {
                        cut,
                        commit: Some(commit),
                        token: Some(token)
                    })
                );
            }
        }
    }
}

/// For every version of the set and every length from 0 to 100, the
/// uploader reads a row exactly where the table says, and refuses the
/// rest for the reason the table gives. The bytes after the version are
/// node B's filler (`k * 37 + 11`), and then every byte set, so that what
/// is read does not hang on the filler.
#[test]
fn what_is_read_and_what_is_refused_is_the_tables_at_every_length() {
    type Filler = fn(usize) -> u8;
    let fillers: [(&str, Filler); 2] =
        [("k * 37 + 11", |k| (k * 37 + 11) as u8), ("0xff", |_| 0xff)];
    let mut read = Vec::new();
    for (named, filler) in fillers {
        for version in VERSIONS {
            for len in 0..=100usize {
                let mut b: Vec<u8> = (0..len).map(filler).collect();
                let has_version = len >= 2;
                if has_version {
                    b[..2].copy_from_slice(&version.to_le_bytes());
                }
                let want = expected(has_version.then_some(version), len);
                let got = row::decode(&b).map(|_| ());
                assert_eq!(
                    got, want,
                    "version {version:#06x}, {len} bytes, filler {named}"
                );
                if got.is_ok() {
                    read.push((version, len));
                }
            }
        }
    }
    read.sort_unstable();
    read.dedup();
    assert_eq!(read, [(1, 34), (2, 66), (3, 82)]);
}

/// A row of version 3 cut back to version 2's length, or a row of version
/// 2 with a token appended, is refused for its length: neither is read as
/// the other with bytes missing or left over.
#[test]
fn a_row_is_not_read_as_another_version_by_its_length() {
    let cut = CommittedCut {
        state: [0x5e; 16],
        number: 1,
        group: 7,
    };
    let commit = COMMITS[2];
    let token = TOKENS[2];
    let v3 = row::encode_with(&cut, &commit, Some(&token));
    assert_eq!(row::decode(&v3[..66]), Err(RowError::Length(66)));
    assert_eq!(row::decode(&v3[..34]), Err(RowError::Length(34)));
    let mut v2_long = row::encode(&cut, &commit);
    v2_long.extend_from_slice(&token);
    assert_eq!(row::decode(&v2_long), Err(RowError::Length(82)));
    let mut v1_long = by_hand(1, &cut, Some(&commit), Some(&token));
    assert_eq!(row::decode(&v1_long), Err(RowError::Length(82)));
    v1_long.truncate(66);
    assert_eq!(row::decode(&v1_long), Err(RowError::Length(66)));
}
