//! The codec against hand-made streams, against libnvpair's own output
//! (the goldens under `golden/`, from `skyzfs-reguid-trials golden` and
//! `skyzfs-reguid-trials config` of the pinned release) and against the labels
//! of the recorded pools (`tests/fixtures/pools`).

use super::*;
use skyzfs_uberblock::{seal, ByteOrder};
use std::io::Read as _;
use std::path::{Path, PathBuf};

const GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/golden");
const POOLS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/pools");

fn golden(name: &str) -> Vec<u8> {
    let path = Path::new(GOLDEN).join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Big-endian words, for hand-made streams.
struct Stream(Vec<u8>);

impl Stream {
    fn new() -> Self {
        Stream(vec![1, 1, 0, 0])
    }
    fn i32(mut self, v: i32) -> Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    fn u64(mut self, v: u64) -> Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    fn str(mut self, s: &[u8]) -> Self {
        self.0.extend_from_slice(&(s.len() as u32).to_be_bytes());
        self.0.extend_from_slice(s);
        while !self.0.len().is_multiple_of(4) {
            self.0.push(0);
        }
        self
    }
    /// A list's start: version 0, flag NV_UNIQUE_NAME.
    fn open(self) -> Self {
        self.i32(0).i32(1)
    }
    /// A list's end: two zero words.
    fn close(self) -> Self {
        self.i32(0).i32(0)
    }
    /// A pair's head: its two sizes, name, type and element count.
    fn pair(self, enc: i32, dec: i32, name: &[u8], ty: i32, n: i32) -> Self {
        self.i32(enc).i32(dec).str(name).i32(ty).i32(n)
    }
}

/// `{"txg": 60}`, as the slog pool's label has it (enc 32, dec 32).
fn one_u64() -> Stream {
    Stream::new()
        .open()
        .pair(32, 32, b"txg", 8, 1)
        .u64(60)
        .close()
}

fn kind_of(bytes: &[u8]) -> Kind {
    match decode(bytes) {
        Err(Error::Decode { kind, .. }) => kind,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

// --- the sizes, against pairs of the recorded labels -------------------

#[test]
fn the_sizes_are_those_libnvpair_writes() {
    // (pair, encode size, decode size), from the slog pool's label.
    let cases: Vec<(&str, Value, u32, u32)> = vec![
        ("version", Value::U64(5000), 36, 32),
        ("txg", Value::U64(60), 32, 32),
        ("pool_guid", Value::U64(1), 40, 40),
        ("top_guid", Value::U64(1), 36, 40),
        ("vdev_children", Value::U64(2), 44, 40),
        ("name", Value::Str("skzcut".into()), 36, 32),
        ("hostname", Value::Str("runnervmccnms".into()), 48, 48),
        ("path", Value::Str("/dev/mapper/skz-cut-lw".into()), 52, 48),
        ("com.delphix:hole_birth", Value::Flag, 44, 40),
        ("com.klarasystems:vdev_zaps_v2", Value::Flag, 52, 48),
    ];
    for (name, value, enc, dec) in cases {
        assert_eq!(pair_sizes(name, &value), Ok((enc, dec)), "{name}");
    }
    // An embedded list: vdev_tree's decode size is 56, and its encode
    // size the head's 32 and the list's own.
    let mut tree = NvList::new();
    tree.set("type", Value::Str("disk".into()));
    let inner = 8 + 32 + 8;
    assert_eq!(
        pair_sizes("vdev_tree", &Value::List(tree)),
        Ok((32 + inner, 56))
    );
    // Arrays: decode 8 a word and 32 a list; encode 4 for the count
    // (even with no element, which is then not written) and the lists'
    // own sizes with no count.
    assert_eq!(pair_sizes("a", &Value::U64s(vec![1, 2, 3])), Ok((52, 48)));
    assert_eq!(pair_sizes("a", &Value::U64s(vec![])), Ok((28, 24)));
    assert_eq!(
        pair_sizes("a", &Value::Lists(vec![NvList::new(), NvList::new()])),
        Ok((24 + 32, 24 + 64))
    );
    assert_eq!(pair_sizes("a", &Value::Lists(vec![])), Ok((24, 24)));
    assert_eq!(pair_sizes("a", &Value::Bool(true)), Ok((28, 32)));
}

// --- decoding hand-made streams ------------------------------------------

#[test]
fn a_hand_made_stream_decodes_and_encodes_back() {
    let bytes = one_u64().0;
    let list = decode(&bytes).expect("decodes");
    assert_eq!(list.u64("txg"), Some(60));
    assert_eq!(encode(&list).expect("encodes"), bytes);
}

#[test]
fn every_kind_of_value_decodes_and_encodes_back() {
    let mut inner = NvList::new();
    inner.set("x", Value::U64(7));
    let mut list = NvList::new();
    list.set("flag", Value::Flag);
    list.set("yes", Value::Bool(true));
    list.set("no", Value::Bool(false));
    list.set("n", Value::U64(u64::MAX));
    for len in 0..6 {
        list.set(&format!("s{len}"), Value::Str("abcde"[..len].into()));
    }
    list.set("words", Value::U64s(vec![0, 1, u64::MAX]));
    list.set("nowords", Value::U64s(vec![]));
    list.set("inner", Value::List(inner.clone()));
    list.set("empty", Value::List(NvList::new()));
    list.set("lists", Value::Lists(vec![inner.clone(), NvList::new()]));
    list.set("nolists", Value::Lists(vec![]));
    let bytes = encode(&list).expect("encodes");
    assert_eq!(decode(&bytes).expect("decodes"), list);
}

#[test]
fn an_empty_word_array_leaves_a_zero_word_after_the_stream() {
    // libnvpair counts the array's count word in the encode size but
    // does not write it, and packs into a zeroed buffer of the encode
    // size: four zero bytes after the list's end, one word a such array.
    let bytes = Stream::new()
        .open()
        .pair(28, 24, b"a", 16, 0)
        .close()
        .i32(0)
        .0;
    let mut list = NvList::new();
    list.set("a", Value::U64s(vec![]));
    assert_eq!(encode(&list).expect("encodes"), bytes);
    assert_eq!(decode(&bytes).expect("decodes"), list);
    // Without the word, with more, with a byte other than zero there.
    let len = bytes.len();
    assert_eq!(kind_of(&bytes[..len - 4]), Kind::Short);
    let mut longer = bytes.clone();
    longer.extend_from_slice(&[0; 4]);
    assert_eq!(kind_of(&longer), Kind::Trailing);
    let mut dirty = bytes.clone();
    dirty[len - 1] = 1;
    assert_eq!(kind_of(&dirty), Kind::Trailing);
    // Each such array anywhere in the tree adds its word.
    let mut outer = NvList::new();
    outer.set("in", Value::Lists(vec![list.clone(), list.clone()]));
    outer.set("b", Value::U64s(vec![]));
    let packed = encode(&outer).expect("encodes");
    let stream_end = packed.len() - 12;
    assert!(packed[stream_end..].iter().all(|&b| b == 0));
    assert_eq!(
        &packed[stream_end - 8..stream_end],
        &[0; 8],
        "the list's end"
    );
    assert_eq!(decode(&packed).expect("decodes"), outer);
}

#[test]
fn the_header_is_xdr_with_either_byte_order_byte() {
    let mut bytes = one_u64().0;
    bytes[1] = 0; // as a big-endian host writes it: the stream is the same
    assert_eq!(decode(&bytes).expect("decodes").u64("txg"), Some(60));
    for (at, byte) in [(0, 0u8), (0, 2), (1, 2), (2, 1), (3, 1)] {
        let mut bytes = one_u64().0;
        bytes[at] = byte;
        assert!(
            matches!(kind_of(&bytes), Kind::Header(_)),
            "byte {at} = {byte}"
        );
    }
    assert!(matches!(kind_of(&[1, 1, 0]), Kind::Short));
}

#[test]
fn a_list_other_than_version_0_with_unique_names_is_refused() {
    let bytes = Stream::new().i32(1).i32(1).close().0;
    assert_eq!(kind_of(&bytes), Kind::Version(1));
    for flag in [0, 2, 3] {
        let bytes = Stream::new().i32(0).i32(flag).close().0;
        assert_eq!(kind_of(&bytes), Kind::Flags(flag as u32), "flag {flag}");
    }
}

#[test]
fn a_type_outside_the_seven_is_refused() {
    // int32 (5), byte array (11), string array (17), uint32 (7), double
    // (27), and numbers no type has.
    for ty in [0, 2, 5, 7, 11, 17, 27, 28, -1] {
        let bytes = Stream::new()
            .open()
            .pair(32, 32, b"x", ty, 1)
            .u64(1)
            .close()
            .0;
        assert_eq!(kind_of(&bytes), Kind::Type(ty), "type {ty}");
    }
}

#[test]
fn a_wrong_element_count_is_refused() {
    let bytes = Stream::new()
        .open()
        .pair(32, 32, b"txg", 8, 2)
        .u64(60)
        .u64(61)
        .close()
        .0;
    assert_eq!(kind_of(&bytes), Kind::Elements { ty: 8, n: 2 });
    let bytes = Stream::new().open().pair(24, 24, b"f", 1, 1).close().0;
    assert_eq!(kind_of(&bytes), Kind::Elements { ty: 1, n: 1 });
    // An array whose count disagrees with the pair's.
    let bytes = Stream::new()
        .open()
        .pair(36, 32, b"a", 16, 1)
        .i32(2)
        .u64(1)
        .u64(2)
        .close()
        .0;
    assert_eq!(kind_of(&bytes), Kind::ArrayCount { said: 1, found: 2 });
    let bytes = Stream::new().open().pair(28, 24, b"a", 16, -1).close().0;
    assert_eq!(kind_of(&bytes), Kind::Elements { ty: 16, n: -1 });
}

#[test]
fn sizes_other_than_libnvpairs_are_refused() {
    for (enc, dec) in [(36, 32), (32, 40), (0, 32), (32, 0), (-32, 32)] {
        let bytes = Stream::new()
            .open()
            .pair(enc, dec, b"txg", 8, 1)
            .u64(60)
            .close()
            .0;
        let kind = kind_of(&bytes);
        assert!(
            matches!(kind, Kind::Sizes { .. } | Kind::End),
            "({enc}, {dec}): {kind:?}"
        );
        if dec != 0 {
            assert_eq!(
                kind,
                Kind::Sizes {
                    found: (enc, dec),
                    canonical: (32, 32)
                }
            );
        }
    }
}

#[test]
fn the_end_must_be_two_zero_words() {
    let bytes = Stream::new().open().i32(4).i32(0).0;
    assert_eq!(kind_of(&bytes), Kind::End);
}

#[test]
fn padding_must_be_zero() {
    let mut bytes = Stream::new()
        .open()
        .pair(32, 32, b"s", 9, 1)
        .str(b"ab")
        .close()
        .0;
    // Header 4, list head 8, sizes 8, name length 4: the name's byte at
    // 24 and its padding at 25..28.
    bytes[26] = 1;
    assert!(matches!(kind_of(&bytes), Kind::Padding));
    let mut bytes = Stream::new()
        .open()
        .pair(32, 32, b"s", 9, 1)
        .str(b"ab")
        .close()
        .0;
    // The value "ab" at 40..42, padded at 42..44.
    bytes[43] = 1;
    assert!(matches!(kind_of(&bytes), Kind::Padding));
}

#[test]
fn names_and_strings_with_a_nul_or_not_utf8_are_refused() {
    let named = |name: &[u8]| {
        Stream::new()
            .open()
            .pair(32, 32, name, 8, 1)
            .u64(1)
            .close()
            .0
    };
    assert_eq!(kind_of(&named(b"a\0b")), Kind::Nul);
    assert_eq!(kind_of(&named(b"\xff")), Kind::NotUtf8);
    assert_eq!(kind_of(&named(b"")), Kind::EmptyName);
    let valued = |s: &[u8]| {
        Stream::new()
            .open()
            .pair(32, 32, b"s", 9, 1)
            .str(s)
            .close()
            .0
    };
    assert_eq!(kind_of(&valued(b"a\0")), Kind::Nul);
    assert_eq!(kind_of(&valued(b"\xfe")), Kind::NotUtf8);
}

#[test]
fn a_boolean_value_other_than_0_or_1_is_refused() {
    let bytes = Stream::new()
        .open()
        .pair(28, 32, b"b", 21, 1)
        .i32(2)
        .close()
        .0;
    assert_eq!(kind_of(&bytes), Kind::BoolValue(2));
}

#[test]
fn a_name_twice_in_a_list_is_refused() {
    let bytes = Stream::new()
        .open()
        .pair(32, 32, b"txg", 8, 1)
        .u64(1)
        .pair(32, 32, b"txg", 8, 1)
        .u64(2)
        .close()
        .0;
    assert_eq!(kind_of(&bytes), Kind::Duplicate("txg".into()));
}

#[test]
fn a_cut_short_stream_is_refused_wherever_it_is_cut() {
    let mut list = NvList::new();
    list.set("s", Value::Str("abc".into()));
    list.set("a", Value::U64s(vec![1, 2]));
    let mut inner = NvList::new();
    inner.set("x", Value::Bool(true));
    list.set("l", Value::Lists(vec![inner]));
    let bytes = encode(&list).expect("encodes");
    for len in 0..bytes.len() {
        assert!(
            decode(&bytes[..len]).is_err(),
            "decoded {len} of {} bytes",
            bytes.len()
        );
    }
}

#[test]
fn bytes_after_the_list_are_refused_and_only_zeros_after_it_in_an_area() {
    let mut bytes = one_u64().0;
    let len = bytes.len();
    bytes.extend_from_slice(&[0; 12]);
    assert_eq!(kind_of(&bytes), Kind::Trailing);
    assert_eq!(decode_area(&bytes).expect("decodes").u64("txg"), Some(60));
    bytes[len + 5] = 1;
    assert!(matches!(
        decode_area(&bytes),
        Err(Error::Decode {
            kind: Kind::Trailing,
            ..
        })
    ));
}

#[test]
fn a_huge_element_count_is_refused_before_anything_is_allocated() {
    for ty in [16, 20] {
        let bytes = Stream::new()
            .open()
            .pair(28, 24, b"a", ty, i32::MAX)
            .i32(i32::MAX)
            .close()
            .0;
        assert!(decode(&bytes).is_err(), "type {ty}");
    }
}

// --- depth -----------------------------------------------------------------

fn nested(depth: usize) -> NvList {
    let mut list = NvList::new();
    list.set("leaf", Value::U64(1));
    for _ in 0..depth {
        let mut outer = NvList::new();
        outer.set("in", Value::List(list));
        list = outer;
    }
    list
}

#[test]
fn twenty_embedded_lists_deep_is_the_limit_both_ways() {
    let deepest = encode(&nested(MAX_DEPTH)).expect("20 deep encodes");
    assert_eq!(
        decode(&deepest).expect("20 deep decodes"),
        nested(MAX_DEPTH)
    );
    assert_eq!(
        encode(&nested(MAX_DEPTH + 1)),
        Err(Error::Encode(Kind::Depth))
    );
    // The same depth through an array of lists.
    let mut list = nested(MAX_DEPTH);
    let mut outer = NvList::new();
    outer.set("in", Value::Lists(vec![list.clone()]));
    assert_eq!(encode(&outer), Err(Error::Encode(Kind::Depth)));
    list = nested(MAX_DEPTH - 1);
    outer.set("in", Value::Lists(vec![list]));
    assert!(encode(&outer).is_ok());

    // A stream 21 deep, made by hand: the 21st list is refused.
    let mut s = Stream::new().open();
    for _ in 0..=MAX_DEPTH {
        // Sizes are checked after the value, so any nonzero pair will do.
        s = s.pair(1, 1, b"in", 19, 1).open();
    }
    let bytes = s.0;
    assert!(matches!(kind_of(&bytes), Kind::Depth));
}

// --- encoding ----------------------------------------------------------------

#[test]
fn set_replaces_a_name_at_the_end_as_libnvpair_does() {
    let mut list = NvList::new();
    list.set("a", Value::U64(1));
    list.set("b", Value::U64(2));
    list.set("a", Value::U64(3));
    let names: Vec<&str> = list.pairs().iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["b", "a"]);
    assert_eq!(list.u64("a"), Some(3));
    assert_eq!(list.remove("b"), Some(Value::U64(2)));
    assert_eq!(list.remove("b"), None);
}

/// libnvpair keeps a name's length with its NUL in an int16_t: a name
/// of MAX_NAME bytes is the longest it adds or reads back.
#[test]
fn a_name_longer_than_libnvpair_keeps_is_refused_each_way() {
    let longest = "n".repeat(MAX_NAME);
    let over = "n".repeat(MAX_NAME + 1);
    assert_eq!(MAX_NAME + 1, i16::MAX as usize);

    let mut list = NvList::new();
    list.set(&longest, Value::U64(7));
    let bytes = encode(&list).expect("the longest name encodes");
    assert_eq!(decode(&bytes), Ok(list));
    assert!(pair_sizes(&longest, &Value::U64(7)).is_ok());

    let too_long = Kind::NameTooLong(MAX_NAME + 1);
    let mut list = NvList::new();
    list.set(&over, Value::U64(7));
    assert_eq!(encode(&list), Err(Error::Encode(too_long.clone())));
    assert_eq!(
        pair_sizes(&over, &Value::U64(7)),
        Err(Error::Encode(too_long.clone()))
    );
    // Inside an embedded list too.
    let mut outer = NvList::new();
    outer.set("inner", Value::List(list));
    assert_eq!(encode(&outer), Err(Error::Encode(too_long.clone())));

    // A stream that holds one: refused at the name, whatever its sizes.
    let bytes = Stream::new()
        .open()
        .pair(1, 1, over.as_bytes(), 8, 1)
        .u64(7)
        .close()
        .0;
    assert_eq!(kind_of(&bytes), too_long);
}

#[test]
fn encoding_refuses_what_libnvpair_would_not_read() {
    let mut list = NvList::new();
    list.set("", Value::U64(1));
    assert_eq!(encode(&list), Err(Error::Encode(Kind::EmptyName)));
    let mut list = NvList::new();
    list.set("a\0", Value::U64(1));
    assert_eq!(encode(&list), Err(Error::Encode(Kind::Nul)));
    let mut list = NvList::new();
    list.set("a", Value::Str("x\0y".into()));
    assert_eq!(encode(&list), Err(Error::Encode(Kind::Nul)));
}

// --- libnvpair's own output -------------------------------------------------

/// The list `skyzfs-reguid-trials golden` packs with libnvpair: every type the
/// codec takes, each edge of the padding and of the arrays.
fn golden_list() -> NvList {
    let mut inner = NvList::new();
    inner.set("x", Value::U64(7));
    inner.set("y", Value::Str("why".into()));
    let mut list = NvList::new();
    list.set("flag", Value::Flag);
    list.set("true", Value::Bool(true));
    list.set("false", Value::Bool(false));
    list.set("zero", Value::U64(0));
    list.set("max", Value::U64(u64::MAX));
    list.set("s0", Value::Str(String::new()));
    list.set("s1", Value::Str("a".into()));
    list.set("s2", Value::Str("ab".into()));
    list.set("s3", Value::Str("abc".into()));
    list.set("s4", Value::Str("abcd".into()));
    list.set("s5", Value::Str("abcde".into()));
    list.set("a name of twenty-nine bytes..", Value::U64(29));
    list.set("words", Value::U64s(vec![1, 2, u64::MAX]));
    list.set("nowords", Value::U64s(vec![]));
    list.set("inner", Value::List(inner.clone()));
    list.set("empty", Value::List(NvList::new()));
    list.set("lists", Value::Lists(vec![inner, NvList::new()]));
    list.set("nolists", Value::Lists(vec![]));
    list.set("deep", Value::List(nested(MAX_DEPTH - 1)));
    list.set("utf8", Value::Str("\u{e9}t\u{e9}".into()));
    list
}

#[test]
fn the_encoding_is_byte_for_byte_libnvpairs() {
    let bytes = golden("types.nv");
    assert_eq!(encode(&golden_list()).expect("encodes"), bytes);
    assert_eq!(decode(&bytes).expect("decodes"), golden_list());
}

// --- labels ---------------------------------------------------------------

struct Recorded {
    name: String,
    /// The four label areas (`vdev_phys_t`, 112 KiB each) as the
    /// record's writes left them, with where each lies.
    areas: Vec<(u64, Vec<u8>)>,
    /// Where the four areas lie.
    offsets: [u64; 4],
    /// Every write that touches an area: its record's number, its
    /// offset and its bytes.
    writes: Vec<(usize, u64, Vec<u8>)>,
    /// The reference's cuts (`cuts.tsv`): the group and the prefix, the
    /// number of records before the cut's instant.
    cuts: Vec<(u64, usize)>,
}

impl Recorded {
    /// The four areas as the records before `prefix` left them: the
    /// volume at a cut's instant.
    fn areas_at(&self, prefix: usize) -> Vec<(u64, Vec<u8>)> {
        let mut areas: Vec<(u64, Vec<u8>)> = self
            .offsets
            .iter()
            .map(|&at| (at, vec![0u8; PHYS_SIZE]))
            .collect();
        for (_, offset, data) in self.writes.iter().filter(|(i, _, _)| *i < prefix) {
            apply(&mut areas, *offset, data);
        }
        areas
    }
}

fn apply(areas: &mut [(u64, Vec<u8>)], offset: u64, data: &[u8]) {
    for (at, area) in areas {
        let start = offset.max(*at);
        let end = (offset + data.len() as u64).min(*at + PHYS_SIZE as u64);
        if start < end {
            area[(start - *at) as usize..(end - *at) as usize]
                .copy_from_slice(&data[(start - offset) as usize..(end - offset) as usize]);
        }
    }
}

/// Every recorded pool, its label areas as its last write to them left
/// them.
fn recorded() -> Vec<Recorded> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(POOLS)
        .unwrap_or_else(|e| panic!("{POOLS}: {e}"))
        .map(|entry| entry.expect("an entry").path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    assert!(!dirs.is_empty(), "no recorded pool under {POOLS}");
    dirs.iter().map(|dir| recorded_pool(dir)).collect()
}

fn recorded_pool(dir: &Path) -> Recorded {
    let name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .expect("a name")
        .to_string();
    let mut text = String::new();
    flate2::read::GzDecoder::new(
        std::fs::File::open(dir.join("requests.tsv.gz")).expect("requests.tsv.gz"),
    )
    .read_to_string(&mut text)
    .unwrap_or_else(|e| panic!("{name}: {e}"));
    let dev_bytes: u64 = text
        .lines()
        .find_map(|l| l.strip_prefix("# dev_bytes "))
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or_else(|| panic!("{name}: no dev_bytes"));
    let offsets = phys_offsets(dev_bytes).expect("four labels");
    let mut writes = Vec::new();
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        let cols: Vec<&str> = line.split('\t').collect();
        let [i, op, offset, _, data] = cols.as_slice() else {
            panic!("{name}: a record of {} columns", cols.len());
        };
        if !op.starts_with("write") || *data == "-" {
            continue;
        }
        let i: usize = i.parse().expect("a record's number");
        let offset: u64 = offset.parse().expect("an offset");
        let data = unhex(data);
        let end = offset + data.len() as u64;
        if offsets
            .iter()
            .any(|&at| offset < at + PHYS_SIZE as u64 && at < end)
        {
            writes.push((i, offset, data));
        }
    }
    let cuts = std::fs::read_to_string(dir.join("cuts.tsv"))
        .unwrap_or_else(|e| panic!("{name}: cuts.tsv: {e}"))
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .map(|line| {
            let cols: Vec<&str> = line.split('\t').collect();
            (
                cols[1].parse().expect("a cut's group"),
                cols[2].parse().expect("a cut's prefix"),
            )
        })
        .collect();
    let mut pool = Recorded {
        name,
        areas: Vec::new(),
        offsets,
        writes,
        cuts,
    };
    pool.areas = pool.areas_at(usize::MAX);
    pool
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex"))
        .collect()
}

fn areas_of(pool: &Recorded) -> [(u64, &[u8]); 4] {
    let a = &pool.areas;
    [
        (a[0].0, a[0].1.as_slice()),
        (a[1].0, a[1].1.as_slice()),
        (a[2].0, a[2].1.as_slice()),
        (a[3].0, a[3].1.as_slice()),
    ]
}

#[test]
fn every_recorded_pools_labels_read_agree_and_encode_back() {
    for pool in recorded() {
        let name = &pool.name;
        let config =
            read_labels(areas_of(&pool), u64::MAX).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(config.name, "skzcut", "{name}");
        assert_eq!(config.guid, config.top_guid, "{name}: a leaf top vdev");
        assert_eq!(
            config.vdev_tree.u64("guid"),
            Some(config.guid),
            "{name}: the tree's guid"
        );
        assert!(config.vdev_children >= 1, "{name}");
        assert!(config.version >= 5000, "{name}: a feature pool");
        // Canonical: the area is the encoding, then zeros.
        let bytes = encode(&config.list).expect("encodes");
        let (_, area) = &pool.areas[0];
        assert_eq!(&area[..bytes.len()], bytes.as_slice(), "{name}");
        assert!(
            area[bytes.len()..PHYS_SIZE - ECK_LEN]
                .iter()
                .all(|&b| b == 0),
            "{name}"
        );
    }
}

#[test]
fn the_slog_pool_has_its_log_as_a_second_top_level_vdev() {
    let pool = recorded()
        .into_iter()
        .find(|p| p.name == "slog")
        .expect("the slog pool");
    let config = read_labels(areas_of(&pool), u64::MAX).expect("reads");
    assert_eq!(config.vdev_children, 2);
    assert_eq!(config.txg, 60);
    assert_eq!(config.pool_guid, 10684182508515300334);
    assert_eq!(config.vdev_tree.str("type"), Some("disk"));
    assert_eq!(config.vdev_tree.u64("id"), Some(0));
    let features: Vec<&str> = config
        .features_for_read
        .pairs()
        .iter()
        .map(|(n, _)| n.as_str())
        .collect();
    assert_eq!(
        features,
        [
            "com.delphix:hole_birth",
            "com.delphix:embedded_data",
            "com.klarasystems:vdev_zaps_v2"
        ]
    );
}

#[test]
fn a_label_whose_checksum_fails_is_refused_by_number() {
    let pool = recorded().remove(0);
    for label in 0..4 {
        let mut areas = pool.areas.clone();
        areas[label].1[100] ^= 1;
        let views: Vec<(u64, &[u8])> = areas.iter().map(|(at, a)| (*at, a.as_slice())).collect();
        let views: [(u64, &[u8]); 4] = [views[0], views[1], views[2], views[3]];
        assert_eq!(
            read_labels(views, u64::MAX).map(|_| ()),
            Err(LabelsError {
                label,
                why: LabelError::Checksum
            }),
            "label {label}"
        );
    }
}

#[test]
fn a_label_read_at_another_offset_fails_its_checksum() {
    let pool = recorded().remove(0);
    let (at, area) = &pool.areas[1];
    assert!(read_label(*at, area).is_ok());
    assert_eq!(read_label(*at + 512, area), Err(LabelError::Checksum));
}

/// `areas` with `list` written, sealed, into the labels of `pair` (0:
/// labels 0 and 2; 1: labels 1 and 3), or into the one label `label`.
fn write_list(areas: &mut [(u64, Vec<u8>)], labels: &[usize], list: &NvList) {
    let bytes = encode(list).expect("encodes");
    for &label in labels {
        let (at, area) = &mut areas[label];
        area.fill(0);
        area[..bytes.len()].copy_from_slice(&bytes);
        seal(area, *at, ByteOrder::Little);
    }
}

fn views(areas: &[(u64, Vec<u8>)]) -> [(u64, &[u8]); 4] {
    [
        (areas[0].0, areas[0].1.as_slice()),
        (areas[1].0, areas[1].1.as_slice()),
        (areas[2].0, areas[2].1.as_slice()),
        (areas[3].0, areas[3].1.as_slice()),
    ]
}

/// The last configuration of the first recorded pool, and the same at
/// the next group: what the even labels hold while the odd ones still
/// hold the old (`vdev_config_sync`).
fn old_and_new() -> (Recorded, NvList, NvList, u64) {
    let pool = recorded().remove(0);
    let old = read_labels(areas_of(&pool), u64::MAX).expect("reads");
    let mut new = old.list.clone();
    new.set("txg", Value::U64(old.txg + 1));
    new.set("vdev_children", Value::U64(old.vdev_children + 1));
    (pool, old.list, new, old.txg)
}

#[test]
fn two_pairs_at_two_groups_read_the_newer_one_not_above_the_group() {
    let (pool, old, new, txg) = old_and_new();
    for (newer, older) in [([0, 2], [1, 3]), ([1, 3], [0, 2])] {
        let mut areas = pool.areas.clone();
        write_list(&mut areas, &older, &old);
        write_list(&mut areas, &newer, &new);
        // The cut's group is the new configuration's or later: the
        // newer pair.
        for group in [txg + 1, txg + 2, u64::MAX] {
            let config = read_labels(views(&areas), group).expect("reads");
            assert_eq!(config.list, new, "newer pair {newer:?}, group {group}");
        }
        // The cut's group is the old configuration's: the newer pair was
        // written after it, and the older one is the cut's.
        let config = read_labels(views(&areas), txg).expect("reads");
        assert_eq!(config.list, old, "newer pair {newer:?}, group {txg}");
        // Both pairs after the cut's group.
        assert_eq!(
            read_labels(views(&areas), txg - 1).map(|_| ()),
            Err(LabelsError {
                label: 0,
                why: LabelError::AfterGroup(txg - 1)
            }),
            "newer pair {newer:?}"
        );
    }
}

#[test]
fn a_pair_whose_two_labels_differ_is_refused() {
    let (pool, old, new, txg) = old_and_new();
    // One label of a pair new, the other old: label 2 differs from 0,
    // label 3 from 1. The other pair agrees, and is not read instead.
    for (label, pair) in [(0, 2), (2, 2), (1, 3), (3, 3)] {
        let mut areas = pool.areas.clone();
        write_list(&mut areas, &[label], &new);
        assert_eq!(
            read_labels(views(&areas), u64::MAX).map(|_| ()),
            Err(LabelsError {
                label: pair,
                why: LabelError::Disagrees
            }),
            "label {label} new"
        );
    }
    // No pair agrees.
    let mut areas = pool.areas.clone();
    write_list(&mut areas, &[0, 1], &new);
    assert_eq!(
        read_labels(views(&areas), u64::MAX).map(|_| ()),
        Err(LabelsError {
            label: 2,
            why: LabelError::Disagrees
        })
    );
    // Two pairs at one group that differ.
    let mut same = old.clone();
    same.set("vdev_children", Value::U64(9));
    let mut areas = pool.areas.clone();
    write_list(&mut areas, &[1, 3], &same);
    assert_eq!(
        read_labels(views(&areas), u64::MAX).map(|_| ()),
        Err(LabelsError {
            label: 1,
            why: LabelError::Disagrees
        }),
        "two configurations at group {txg}"
    );
}

#[test]
fn a_pair_with_one_label_unread_is_refused() {
    let (pool, _, new, _) = old_and_new();
    for label in 0..4 {
        let mut areas = pool.areas.clone();
        // The pairs at two groups, and one label's checksum broken.
        write_list(&mut areas, &[1, 3], &new);
        areas[label].1[100] ^= 1;
        assert_eq!(
            read_labels(views(&areas), u64::MAX).map(|_| ()),
            Err(LabelsError {
                label,
                why: LabelError::Checksum
            }),
            "label {label}"
        );
    }
}

#[test]
fn pairs_that_name_another_pool_or_vdev_are_refused() {
    let (pool, _, new, _) = old_and_new();
    for field in ["pool_guid", "guid", "top_guid"] {
        let mut other = new.clone();
        other.set(field, Value::U64(other.u64(field).expect("a GUID") ^ 1));
        let mut areas = pool.areas.clone();
        write_list(&mut areas, &[1, 3], &other);
        assert_eq!(
            read_labels(views(&areas), u64::MAX).map(|_| ()),
            Err(LabelsError {
                label: 1,
                why: LabelError::OtherDevice(field)
            }),
            "{field}"
        );
    }
}

/// OpenZFS takes a first label at group 0 as it is
/// (`vdev_label_read_config`), whatever the others hold. Two pairs that
/// differ with the even one at group 0 are refused, at every group of
/// the cut. With the odd one at group 0, ZFS and the rule agree: the
/// even pair at a cut of its group or later (ZFS skips a later label at
/// group 0 once it has one), the odd pair at an earlier cut.
#[test]
fn two_pairs_with_the_even_one_at_group_zero_are_refused() {
    let (pool, old, _, txg) = old_and_new();
    let mut unsynced = old.clone();
    unsynced.set("txg", Value::U64(0));
    unsynced.set("vdev_children", Value::U64(9));
    let mut areas = pool.areas.clone();
    write_list(&mut areas, &[0, 2], &unsynced);
    for group in [0, txg - 1, txg, u64::MAX] {
        assert_eq!(
            read_labels(views(&areas), group).map(|_| ()),
            Err(LabelsError {
                label: 0,
                why: LabelError::UnsyncedFirst
            }),
            "group {group}"
        );
    }
    let mut areas = pool.areas.clone();
    write_list(&mut areas, &[1, 3], &unsynced);
    for group in [txg, u64::MAX] {
        let config = read_labels(views(&areas), group).expect("reads");
        assert_eq!(config.list, old, "group {group}");
    }
    // Below the even pair's group ZFS skips it and takes the odd one.
    let config = read_labels(views(&areas), txg - 1).expect("reads");
    assert_eq!(config.list, unsynced, "group {}", txg - 1);
    // All four at group 0, as written before the first sync: they agree,
    // and read at any group.
    let mut areas = pool.areas.clone();
    write_list(&mut areas, &[0, 1, 2, 3], &unsynced);
    for group in [0, u64::MAX] {
        let config = read_labels(views(&areas), group).expect("reads");
        assert_eq!(config.list, unsynced, "group {group}");
    }
}

/// Every cut of every recorded pool: the device at the cut's instant
/// reads, from the pair of labels with the newest group not above the
/// cut's, and some cuts fall between the even and the odd labels.
/// Three, all in `config`, fall between the two halves of a change of
/// the pool's or the device's identity, and the rule refuses two pairs
/// that name two pools or two vdevs:
/// - group 20, inside `zpool reguid`: labels 0 and 2 at group 20 with
///   the new `pool_guid`, 1 and 3 at group 18 with the old;
/// - group 25, inside `zpool attach`: 0 and 2 at group 25 under a new
///   top-level mirror (`top_guid`), 1 and 3 at group 20 a disk alone;
/// - group 35, inside `zpool detach`: 0 and 2 at group 35 a disk alone
///   that took the mirror's GUID (`guid`), 1 and 3 at group 30 under
///   the mirror.
#[test]
fn every_recorded_cut_reads_its_labels() {
    let mut cuts = 0;
    let mut between = 0;
    let mut refused = Vec::new();
    for pool in recorded() {
        let name = &pool.name;
        for &(group, prefix) in &pool.cuts {
            cuts += 1;
            let areas = pool.areas_at(prefix);
            let config = match read_labels(views(&areas), group) {
                Ok(config) => config,
                Err(e) => {
                    refused.push((name.clone(), group, e));
                    continue;
                }
            };
            let each: Vec<Config> = (0..4)
                .map(|l| read_label(areas[l].0, &areas[l].1).expect("each label reads"))
                .collect();
            assert_eq!(each[0], each[2], "{name}, group {group}");
            assert_eq!(each[1], each[3], "{name}, group {group}");
            let best = [&each[0], &each[1]]
                .into_iter()
                .filter(|c| c.txg <= group)
                .max_by_key(|c| c.txg)
                .expect("a pair at or below the group");
            assert_eq!(&config, best, "{name}, group {group}");
            if each[0] != each[1] {
                between += 1;
            }
        }
    }
    eprintln!("{cuts} recorded cuts; at {between} read, the two pairs differ");
    let other = |group, field| {
        (
            "config".to_string(),
            group,
            LabelsError {
                label: 1,
                why: LabelError::OtherDevice(field),
            },
        )
    };
    assert_eq!(
        refused,
        [
            other(20, "pool_guid"),
            other(25, "top_guid"),
            other(35, "guid")
        ]
    );
    // Exact, so that a fixture changed or a cut the parse drops shows.
    assert_eq!(cuts, 324, "recorded cuts");
    assert_eq!(between, 37, "cuts read with the two pairs differing");
}

#[test]
fn a_label_without_a_field_or_with_another_type_is_refused() {
    let pool = recorded().remove(0);
    let (at, area) = &pool.areas[0];
    let config = read_label(*at, area).expect("reads").list;
    for field in FIELDS {
        let mut list = config.clone();
        list.remove(field);
        assert_eq!(
            Config::from_list(list),
            Err(LabelError::Field(field)),
            "without {field}"
        );
        let mut list = config.clone();
        list.set(field, Value::Flag);
        assert_eq!(
            Config::from_list(list),
            Err(LabelError::Field(field)),
            "{field} a flag"
        );
    }
}

#[test]
fn an_area_of_another_size_is_refused() {
    let pool = recorded().remove(0);
    let (at, area) = &pool.areas[0];
    assert_eq!(
        read_label(*at, &area[1..]),
        Err(LabelError::Size(PHYS_SIZE - 1))
    );
}

#[test]
fn the_label_areas_lie_where_zfs_puts_them() {
    let size = 512 << 20;
    assert_eq!(
        phys_offsets(size),
        Some([
            16 << 10,
            (256 + 16) << 10,
            size - (512 << 10) + (16 << 10),
            size - (256 << 10) + (16 << 10)
        ])
    );
    // Rounded down to a whole label.
    assert_eq!(phys_offsets(size + 1000), phys_offsets(size));
    assert_eq!(
        phys_offsets(1 << 20),
        Some([16 << 10, 272 << 10, 528 << 10, 784 << 10])
    );
    assert_eq!(phys_offsets((1 << 20) - 1), None);
}

// --- the import configuration -------------------------------------------------

fn slog_config() -> Config {
    let pool = recorded()
        .into_iter()
        .find(|p| p.name == "slog")
        .expect("the slog pool");
    read_labels(areas_of(&pool), u64::MAX).expect("reads")
}

#[test]
fn the_import_configuration_is_byte_for_byte_the_c_tools() {
    let config = slog_config();
    let placeholders = import_config(&config, "/dev/clone").expect("builds");
    assert_eq!(
        encode(&placeholders).expect("encodes"),
        golden("config-slog-placeholders.nv")
    );
}

#[test]
fn the_import_configuration_sets_the_path_and_drops_the_hosts_names() {
    let mut config = slog_config();
    for name in ["phys_path", "devid", "vdev_enc_sysfs_path"] {
        config.vdev_tree.set(name, Value::Str("of the host".into()));
    }
    let built = import_config(&config, "/dev/clone").expect("builds");
    let root = built.list("vdev_tree").expect("a tree");
    assert_eq!(root.str("type"), Some("root"));
    assert_eq!(root.u64("guid"), Some(config.pool_guid));
    let children = root.lists("children").expect("children");
    assert_eq!(children.len(), 2);
    let top = &children[0];
    assert_eq!(top.str("path"), Some("/dev/clone"));
    for name in ["phys_path", "devid", "vdev_enc_sysfs_path"] {
        assert_eq!(top.get(name), None, "{name}");
    }
    assert_eq!(children[1].str("type"), Some("missing"));
    assert_eq!(children[1].u64("id"), Some(1));
    assert_eq!(children[1].u64("guid"), Some(0));
    // Empty lists of spare and cache devices, which spa_import installs
    // in place of the pool's own, so that they are written empty.
    for name in ["spares", "l2cache"] {
        assert_eq!(root.lists(name), Some(&[][..]), "{name}");
    }
    assert_eq!(built.u64("pool_guid"), Some(config.pool_guid));
    assert_eq!(built.u64("vdev_children"), Some(2));
}

#[test]
fn the_import_configuration_refuses_what_it_cannot_say() {
    let config = slog_config();
    // A top-level vdev with children (a mirror), or of another type.
    let mut mirror = config.clone();
    mirror
        .vdev_tree
        .set("children", Value::Lists(vec![NvList::new()]));
    assert_eq!(
        import_config(&mirror, "/dev/clone"),
        Err(ConfigError::NotALeaf)
    );
    let mut other = config.clone();
    other.vdev_tree.set("type", Value::Str("draid".into()));
    assert_eq!(
        import_config(&other, "/dev/clone"),
        Err(ConfigError::NotALeaf)
    );
    // A log device: a top-level log is a disk or file leaf too, told
    // apart only by is_log. The recorded data device's reads 0.
    assert_eq!(config.vdev_tree.u64("is_log"), Some(0));
    assert!(import_config(&config, "/dev/clone").is_ok());
    let mut log = config.clone();
    log.vdev_tree.set("is_log", Value::U64(1));
    assert_eq!(import_config(&log, "/dev/clone"), Err(ConfigError::Log));
    // A tree that is not the label's own leaf.
    let mut moved = config.clone();
    moved.vdev_tree.set("guid", Value::U64(config.guid + 1));
    assert_eq!(import_config(&moved, "/dev/clone"), Err(ConfigError::Tree));
    // The label of a device inside a top-level vdev (its guid not the
    // top's): not the clone's leaf.
    let mut inside = config.clone();
    inside.top_guid = config.guid + 1;
    assert_eq!(import_config(&inside, "/dev/clone"), Err(ConfigError::Tree));
    let mut far = config.clone();
    far.vdev_tree.set("id", Value::U64(2));
    assert_eq!(import_config(&far, "/dev/clone"), Err(ConfigError::Tree));
    let mut many = config.clone();
    many.vdev_children = MAX_CHILDREN + 1;
    assert_eq!(
        import_config(&many, "/dev/clone"),
        Err(ConfigError::Children(MAX_CHILDREN + 1))
    );
    // A path that the C tool would not read back, or that libzpool
    // would not open (not absolute).
    assert_eq!(import_config(&config, ""), Err(ConfigError::Path));
    assert_eq!(import_config(&config, "a\0b"), Err(ConfigError::Path));
    assert_eq!(import_config(&config, "/dev/a\0b"), Err(ConfigError::Path));
    assert_eq!(import_config(&config, "dev/clone"), Err(ConfigError::Path));
    assert_eq!(import_config(&config, "clone"), Err(ConfigError::Path));
}

// --- libnvpair, run ----------------------------------------------------------

/// A small deterministic generator (xorshift64*), for random lists.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn text(&mut self, min: u64) -> String {
        let len = min + self.below(10);
        (0..len)
            .map(|_| match self.below(20) {
                0 => '\u{e9}',
                n => char::from(b'a' + n as u8),
            })
            .collect()
    }
    fn list(&mut self, depth: usize) -> NvList {
        let mut list = NvList::new();
        for _ in 0..self.below(6) {
            let name = self.text(1);
            let value = match self.below(if depth < 4 { 7 } else { 5 }) {
                0 => Value::Flag,
                1 => Value::Bool(self.below(2) == 1),
                2 => Value::U64(self.next() >> self.below(64)),
                3 => Value::Str(self.text(0)),
                4 => Value::U64s((0..self.below(4)).map(|_| self.next()).collect()),
                5 => Value::List(self.list(depth + 1)),
                _ => Value::Lists((0..self.below(3)).map(|_| self.list(depth + 1)).collect()),
            };
            list.set(&name, value);
        }
        list
    }
}

/// Random lists, encoded here, read by libnvpair and packed again by
/// it: libnvpair reads each (the C tool's `repack` fails otherwise) and
/// packs it to the same bytes. Needs the C tool of the pinned release
/// (`contrib/skyzfs-reguid/build.sh`): run with
/// `SKYZFS_REGUID=<workdir>/skyzfs-reguid-trials cargo test -p skyzfs-nvlist -- --ignored`.
#[test]
#[ignore = "needs skyzfs-reguid-trials from contrib/skyzfs-reguid/build.sh (SKYZFS_REGUID)"]
fn libnvpair_reads_and_repacks_what_the_codec_writes() {
    let tool = std::env::var("SKYZFS_REGUID").expect("SKYZFS_REGUID: the C tool");
    let dir = std::env::temp_dir().join(format!("skyzfs-nvlist-repack-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a directory");
    let mut rng = Rng(0x5eed_0f5c_a1ab_1e00);
    let mut longest = NvList::new();
    longest.set(&"n".repeat(MAX_NAME), Value::U64(7));
    let mut lists = vec![
        golden_list(),
        nested(MAX_DEPTH),
        slog_config().list,
        longest,
    ];
    lists.extend((0..300).map(|_| rng.list(0)));
    for (n, list) in lists.iter().enumerate() {
        let bytes = encode(list).expect("encodes");
        let (inp, out) = (dir.join("in"), dir.join("out"));
        std::fs::write(&inp, &bytes).expect("written");
        let run = std::process::Command::new(&tool)
            .arg("repack")
            .arg(&inp)
            .arg(&out)
            .output()
            .expect("the tool runs");
        assert!(
            run.status.success(),
            "list {n}: {}\n{list:?}",
            String::from_utf8_lossy(&run.stdout)
        );
        assert_eq!(
            std::fs::read(&out).expect("read"),
            bytes,
            "list {n}: {list:?}"
        );
    }
    std::fs::remove_dir_all(&dir).expect("removed");
}
