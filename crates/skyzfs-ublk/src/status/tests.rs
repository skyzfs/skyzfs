use super::*;
use crate::lifecycle::{Failure, Held, Reason, Shape};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};

fn counters(reads: u64, held: u64) -> Counters {
    Counters {
        reads,
        in_flight: held,
        ..Counters::default()
    }
}

/// The pump's times whose fields in the file are 100 to 108, in the
/// file's order.
fn sample_pump() -> PumpTiming {
    pump_of(&std::array::from_fn(|i| 100 + i as u64))
}

fn sample() -> Status {
    Status {
        version: VERSION,
        pid: 0x0102_0304,
        queues: 0x1112,
        depth: 0x2122,
        boot: [7; 16],
        identity: [3; 16],
        written_ms: 1,
        counters: Counters {
            reads: 2,
            writes: 3,
            flushes: 4,
            discards: 5,
            write_zeroes: 6,
            refused: 7,
            in_flight: 8,
            in_flight_max: 125,
            commands_aborted: 26,
            commands_failed: 27,
            last_command_failure: -28,
            stop_left: 83,
        },
        failures: 10,
        first_write_copies: 11,
        start_ms: 16,
        shown: StoreShown {
            zeroes: ZeroesShown::WrittenDirect,
            pump: sample_pump(),
            io_queue: Some(IoQueue {
                threads: 20,
                in_flight: 21,
                waiting: 22,
                waited: 23,
                in_flight_max: 24,
                waiting_max: 25,
            }),
            cuts: Some(CutsShown {
                count: 29,
                newest: Some(Cut {
                    number: 29,
                    group: 30,
                    itself: true,
                }),
            }),
            held: Some(HeldShown {
                state: CutStateShown::TakenUp,
                held: 2,
                copied: 31,
                bound: 32,
                abandoned: 33,
                replaced: Some(46),
                holes: Some(HolesShown {
                    state: CutHolesShown::Held,
                    chunks: 63,
                }),
            }),
            intent: Some(IntentShown {
                state: CutStateShown::TakenUp,
                region_bytes: 34,
                regions: 35,
                named: 36,
                named_at_start: 37,
                syncs: Spent {
                    count: 38,
                    sum_ns: 39,
                    max_ns: 40,
                },
                waits: 41,
                header: Some(HeaderSyncShown {
                    on: true,
                    syncs: Spent {
                        count: 47,
                        sum_ns: 48,
                        max_ns: 49,
                    },
                }),
            }),
            upload: Some(sample_upload()),
            channel: Some(ChannelShown {
                state: ChannelStateShown::NoUpload,
                answered: 70,
                peer: 71,
                malformed: 72,
                hung_up: Some(82),
            }),
            cache: Some(sample_cache()),
            encryption: Some(EncryptionShown {
                fields: std::array::from_fn(|i| 400 + i as u64),
            }),
            discards: Some(DiscardsShown {
                ops: 230,
                blocks: 231,
                start_whole: 1,
            }),
            imports: Some(ImportsShown {
                older: 421,
                other: 422,
                unseen: 423,
                checkpoint: 424,
            }),
        },
    }
}

/// A `cache` volume's part, with every field set apart: the held
/// write's hold is the ENOSPC one.
fn sample_cache() -> CacheShown {
    CacheShown {
        volume: true,
        bound: 85,
        dirty_data_max: 86,
        floor: 87,
        under_floor: true,
        used_image: 88,
        used_copies: 89,
        used_state: 90,
        evictable: 91,
        overshoot: 92,
        overshoot_max: 93,
        past_bound: 94,
        hold: HoldShown::Enospc,
        writes_held: 95,
        writes_held_max: 96,
        held_oldest_ms: 97,
        fs_free: 98,
        reserve: 99,
        present_blocks: 110,
        slots_used: 111,
        fetches: 112,
        filled: 113,
        reads_waited: 114,
        reads_waiting: 115,
        evicted: 116,
        passes: 117,
        scrub: true,
        passed: 118,
        scrub_expired: 119,
        hydrate: HydrateShown::Held,
        hydrate_hold: HoldShown::FreeSpace,
        hydrate_rate: 120,
        hydrated: 121,
        hydrate_total: 122,
        hydrate_fetched: 123,
        hydrate_filled: 124,
        enospc_passed: 126,
        enospc_reads: 127,
        enospc_channel_reads: 128,
        held_longest_ms: 129,
        fetching_bytes: 130,
        fetching_bytes_max: 131,
    }
}

/// The uploader, with every field set apart: committing cut 42.
fn sample_upload() -> UploadShown {
    UploadShown {
        state: UploadStateShown::Committing,
        cut: 42,
        wait_ms: 43,
        lease: LeaseShown::Held,
        epoch: 44,
        expires_unix_ms: 45,
        figures: UploadFigures {
            zero_blocks: Some(62),
            not_offered: Some(64),
            lost_whole: Some(78),
            bases_advanced: Some(84),
            eviction: Some(EvictionShown::Stopped),
            discard_saved_blocks: Some(224),
            discard_holes: Some(225),
            ..UploadFigures::of(std::array::from_fn(|i| 50 + i as u64))
        },
        checked: CheckedShown::NotTheBase,
        rule: RuleShown::Whole,
        why: Text::new("the why"),
        holder: Text::new("node-a"),
        last_error: Text::new("object storage: gone"),
        publish: Some(sample_publish()),
        bytes: Some(sample_put_bytes()),
        sweeps: Some(sample_sweeps()),
    }
}

/// The sweeps (M4.4), with every field set apart: field `i` is 300 + i,
/// the last sweep due by growth and given up.
fn sample_sweeps() -> SweepsShown {
    let mut sweeps = SweepsShown {
        last_why: SweepWhyShown::Growth,
        last_ended: SweepEndShown::GivenUp,
        ..SweepsShown::default()
    };
    for (i, key) in SWEEP_KEYS.iter().enumerate() {
        sweeps.set(key, 300 + i as u64);
    }
    sweeps
}

/// The bytes PUT (M4.1), with every field set apart.
fn sample_put_bytes() -> PutBytesShown {
    PutBytesShown {
        put: [200, 201, 202, 203, 204],
        committed: [205, 206, 207, 208, 209],
        lost_resent: 210,
        lost_cut: 211,
        abandoned: 212,
        not_a_cut_lease: 213,
        not_a_cut_publish: 214,
        sdk_extra_cut: 216,
        sdk_extra_not_a_cut: 217,
        sdk_interceptor: 1,
        last_cut: 218,
        last_cut_bytes: [219, 220, 221, 222, 223],
    }
}

/// The publishes, with every field set apart.
fn sample_publish() -> PublishShown {
    PublishShown {
        accepted: 65,
        published: 66,
        found: 67,
        refused: 68,
        expired: 69,
        withdrawn: 73,
        pending: 74,
        oldest_ms: 75,
        last_cut: 76,
        last_group: 77,
        oldest: Text::new("snap-old"),
        last: Text::new("snap-last"),
        retires: Some(RetiresShown {
            retired: 79,
            gone: 80,
            other: 81,
        }),
    }
}

/// The file is the table at the top of `status.rs`, field by field, and
/// is read back as it was written.
#[test]
fn the_file_has_the_documented_layout() {
    let bytes = encode(&sample());
    assert_eq!(bytes.len(), 2488);
    assert_eq!(&bytes[..8], b"SKYZST32");
    assert_eq!(bytes[8..12], 0x0102_0304u32.to_le_bytes());
    assert_eq!(bytes[12..14], 0x1112u16.to_le_bytes());
    assert_eq!(bytes[14..16], 0x2122u16.to_le_bytes());
    assert_eq!(bytes[16..32], [7; 16]);
    assert_eq!(bytes[32..48], [3; 16]);
    let mut fields = vec![
        (48, 1),
        (56, 2),
        (64, 3),
        (72, 4),
        (80, 5),
        (88, 6),
        (96, 7),
        (104, 8),
        (112, 10),
        (120, 11),
        (128, 16),
        (136, 4),
    ];
    fields.extend((0..9).map(|i| (144 + 8 * i, 100 + i as u64)));
    fields.extend([
        (216, 20),
        (224, 21),
        (232, 22),
        (240, 23),
        (248, 24),
        (256, 25),
        (264, 26),
        (272, 27),
        (288, 29),
        (296, 30),
        (304, 1),
        (312, 1),
        (320, 2),
        (328, 31),
        (336, 32),
        (344, 33),
        (352, 1),
        (360, 34),
        (368, 35),
        (376, 36),
        (384, 37),
        (392, 38),
        (400, 39),
        (408, 40),
        (416, 41),
        (424, 7),
        (432, 42),
        (440, 43),
        (448, 1),
        (456, 44),
        (464, 45),
    ]);
    fields.extend((0..12).map(|i| (472 + 8 * i, 50 + i as u64)));
    fields.extend([
        (568, 3),
        (576, 2),
        (968, 46),
        (976, 1),
        (984, 47),
        (992, 48),
        (1000, 49),
        (1008, 1),
        (1016, 63),
        (1024, 62),
        (1032, 64),
        (1040, 65),
        (1048, 66),
        (1056, 67),
        (1064, 68),
        (1072, 69),
        (1080, 73),
        (1088, 74),
        (1096, 75),
        (1104, 76),
        (1112, 77),
        (1376, 2),
        (1384, 70),
        (1392, 71),
        (1400, 72),
        (1408, 78),
        (1416, 79),
        (1424, 80),
        (1432, 81),
        (1440, 82),
        (1448, 83),
        (1456, 84),
        (1464, 2),
    ]);
    // A `cache` volume's part (M3.8), each field after the last.
    fields.extend([
        (1472, 1),
        (1480, 85),
        (1488, 86),
        (1496, 87),
        (1504, 1),
        (1512, 88),
        (1520, 89),
        (1528, 90),
        (1536, 91),
        (1544, 92),
        (1552, 93),
        (1560, 94),
        (1568, 3),
        (1576, 95),
        (1584, 96),
        (1592, 97),
        (1600, 98),
        (1608, 99),
        (1616, 110),
        (1624, 111),
        (1632, 112),
        (1640, 113),
        (1648, 114),
        (1656, 115),
        // The twenty-fifth version's (M3.8, step 4c).
        (1664, 116),
        (1672, 117),
        // The twenty-sixth version's (M3.8, step 6b).
        (1680, 1),
        (1688, 118),
        (1696, 119),
        // The twenty-seventh version's (M3.7).
        (1704, 2),
        (1712, 2),
        (1720, 120),
        (1728, 121),
        (1736, 122),
        (1744, 123),
        (1752, 124),
        // The twenty-eighth version's (M3.9's preparation).
        (1760, 126),
        (1768, 127),
        (1776, 128),
        (1784, 129),
        (1792, 130),
        (1800, 131),
        (1808, 125),
    ]);
    // The twenty-ninth version's (M4.1): the bytes PUT.
    fields.extend((0..10).map(|i| (1816 + 8 * i, 200 + i as u64)));
    fields.extend((0..5).map(|i| (1896 + 8 * i, 210 + i as u64)));
    // The twenty-ninth's reserved slot, the thirtieth's
    // `upload_discard_saved_blocks` (M4.2).
    fields.extend([(1936, 224), (1944, 216), (1952, 217)]);
    fields.extend([(1960, 1), (1968, 218)]);
    fields.extend((0..5).map(|i| (1976 + 8 * i, 219 + i as u64)));
    // The thirtieth version's (M4.2): the discards.
    fields.extend([(2016, 225), (2024, 230), (2032, 231), (2040, 1)]);
    // The sweeps (version 31): field i is 300 + i, the two coded ones
    // their codes (growth 4, given up 3).
    fields.extend((0..35u64).map(|i| {
        let value = match i {
            13 => 4,
            14 => 3,
            _ => 300 + i,
        };
        (2048 + 8 * i as usize, value)
    }));
    // The encryption (version 32): field i is 400 + i.
    fields.extend((0..20u64).map(|i| (2328 + 8 * i as usize, 400 + i)));
    // The imports that went back (version 33).
    fields.extend((0..4u64).map(|i| (2488 + 8 * i as usize, 421 + i)));
    for (at, value) in fields {
        assert_eq!(u64_at(&bytes, at), value, "the field at {at}");
    }
    assert_eq!(bytes[280..284], (-28i32).to_le_bytes());
    assert_eq!(bytes[284..288], [0; 4]);
    for (at, text) in [
        (584, "the why"),
        (712, "node-a"),
        (840, "object storage: gone"),
        (1120, "snap-old"),
        (1248, "snap-last"),
    ] {
        assert_eq!(
            &bytes[at..at + text.len()],
            text.as_bytes(),
            "the text at {at}"
        );
        assert!(
            bytes[at + text.len()..at + 128].iter().all(|b| *b == 0),
            "padded at {at}"
        );
    }
    assert_eq!(decode(&bytes), Some(sample()));
}

/// Before the first cut the file holds a count of 0 and a group of 0,
/// which read back as no newest cut.
#[test]
fn before_the_first_cut_the_file_has_no_group() {
    let mut status = sample();
    status.shown.cuts = Some(CutsShown::default());
    let bytes = encode(&status);
    assert_eq!(u64_at(&bytes, 288), 0);
    assert_eq!(u64_at(&bytes, 296), 0);
    assert_eq!(u64_at(&bytes, 304), 0);
    assert_eq!(decode(&bytes), Some(status));
}

/// A file of the tenth version (2032 bytes, `SKYZST10`) as a daemon
/// with the in-place store wrote it: the fields this version keeps at
/// the tenth's places, and every other byte, the log store's fields
/// among them, 0x5a, so that a field read from a wrong place shows.
fn tenth_file() -> Vec<u8> {
    let status = sample();
    let mut bytes = vec![0x5au8; 2032];
    bytes[..8].copy_from_slice(b"SKYZST10");
    bytes[8..48].copy_from_slice(&encode(&status)[8..48]);
    let mut put = |at: usize, value: u64| bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
    let c = &status.counters;
    for (i, value) in [
        status.written_ms,
        c.reads,
        c.writes,
        c.flushes,
        c.discards,
        c.write_zeroes,
        c.refused,
        c.in_flight,
    ]
    .into_iter()
    .enumerate()
    {
        put(48 + 8 * i, value);
    }
    put(tenth::FAILURES, status.failures);
    put(tenth::FIRST_WRITE_COPIES, status.first_write_copies);
    put(tenth::START_MS, status.start_ms);
    put(tenth::ZEROES, 4);
    // The time to the taking, at 1440, stays 0x5a: it is not read.
    let pump = pump_fields(&status.shown.pump);
    for (i, value) in pump.into_iter().enumerate() {
        put(tenth::PUMP + 8 * i, value);
    }
    let q = status.shown.io_queue.unwrap_or_default();
    for (i, value) in [
        q.threads,
        q.in_flight,
        q.waiting,
        q.waited,
        q.in_flight_max,
        q.waiting_max,
    ]
    .into_iter()
    .enumerate()
    {
        put(tenth::IO_QUEUE + 8 * i, value);
    }
    put(tenth::COMMANDS, c.commands_aborted);
    put(tenth::COMMANDS + 8, c.commands_failed);
    put(
        tenth::COMMANDS + 16,
        u64::from(u32::from_le_bytes(c.last_command_failure.to_le_bytes())),
    );
    bytes
}

/// The sample as a file of an older version holds it: `version`, no
/// cuts, and nothing of what that version did not have.
fn as_of(version: u32) -> Status {
    let mut status = sample();
    status.version = version;
    status.shown.cuts = None;
    status.shown.held = None;
    status.shown.intent = None;
    status.shown.upload = None;
    status.shown.channel = None;
    status.shown.cache = None;
    status.shown.discards = None;
    status.shown.encryption = None;
    status.shown.imports = None;
    status.counters.stop_left = 0;
    status.counters.in_flight_max = 0;
    if version < 10 {
        status.counters.commands_aborted = 0;
        status.counters.commands_failed = 0;
        status.counters.last_command_failure = 0;
    }
    if version < 9 {
        status.shown.io_queue = None;
    }
    status
}

/// The keys only the log store's versions printed. `status` prints none
/// of them, whatever version it read (M2.1; testing's M2.T0).
const LOG_STORE_KEYS: [&str; 7] = [
    "unstored",
    "recovered_unacknowledged",
    "log_live",
    "checkpoint_steps",
    "checkpoint_syncs",
    "checkpoint_step",
    "replayed_bytes",
];

/// Whether the report has a key of the log store's versions.
fn has_log_store_keys(lines: &[(&'static str, String)]) -> bool {
    lines
        .iter()
        .any(|(key, _)| LOG_STORE_KEYS.contains(key) || key.starts_with("time_"))
}

/// Files of the tenth, ninth (2008 bytes, `SKYZSTA9`) and eighth (1960
/// bytes, `SKYZSTA8`) versions are still read: what this version keeps,
/// from the tenth's places; the commands the driver ended otherwise
/// than OK only from the tenth, the I/O threads' queue from the ninth
/// on; no cuts, and none of the log store's fields. The report shows no
/// key that the file did not hold.
#[test]
fn files_of_the_eighth_to_the_tenth_version_are_read_without_the_log_store() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join(STATUS);
    for (version, len, magic) in [
        (10, 2032, b"SKYZST10"),
        (9, 2008, b"SKYZSTA9"),
        (8, 1960, b"SKYZSTA8"),
    ] {
        let mut bytes = tenth_file()[..len].to_vec();
        bytes[..8].copy_from_slice(magic);
        fs::write(&path, &bytes).expect("write");
        let read = read(&path).expect("read").expect("a status");
        assert_eq!(read, as_of(version), "version {version}");
        let lines = report(
            Some(&located(DeviceState::Live, Whose::Ours)),
            Some(&read),
            Noted::Nothing,
            &[7; 16],
            5,
        );
        assert!(!has_log_store_keys(&lines), "version {version}: {lines:?}");
        assert_eq!(value(&lines, "cuts"), None);
        assert_eq!(value(&lines, "cut_group"), None);
        assert_eq!(
            value(&lines, "status_version"),
            Some(version.to_string().as_str())
        );
        assert_eq!(value(&lines, "start_ms"), Some("16"));
        assert_eq!(value(&lines, "first_write_copies"), Some("11"));
        assert_eq!(value(&lines, "status_write_failures"), Some("10"));
        assert_eq!(value(&lines, "pump_submit_count"), Some("100"));
        assert_eq!(value(&lines, "pump_commit_other_max_ns"), Some("108"));
        assert!(
            !lines.iter().any(|(key, _)| key.starts_with("pump_taken_")),
            "version {version}: {lines:?}"
        );
        assert_eq!(
            lines.iter().any(|(key, _)| key.starts_with("commands_")),
            version >= 10
        );
        assert_eq!(value(&lines, "io_threads"), (version >= 9).then_some("20"));
    }
}

/// A magic at another version's length is no file, in each direction.
#[test]
fn a_magic_at_another_versions_length_is_an_error() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join(STATUS);
    let versions: [(&[u8; 8], usize); 25] = [
        (b"SKYZST32", 2488),
        (b"SKYZST31", 2328),
        (b"SKYZST30", 2048),
        (b"SKYZST29", 2016),
        (b"SKYZST28", 1816),
        (b"SKYZST27", 1760),
        (b"SKYZST26", 1704),
        (b"SKYZST25", 1680),
        (b"SKYZST24", 1664),
        (b"SKYZST23", 1472),
        (b"SKYZST22", 1456),
        (b"SKYZST21", 1448),
        (b"SKYZST20", 1440),
        (b"SKYZST19", 1416),
        (b"SKYZST18", 1408),
        (b"SKYZST17", 1032),
        (b"SKYZST16", 1008),
        (b"SKYZST15", 976),
        (b"SKYZST14", 424),
        (b"SKYZST13", 352),
        (b"SKYZST12", 312),
        (b"SKYZST11", 336),
        (b"SKYZST10", 2032),
        (b"SKYZSTA9", 2008),
        (b"SKYZSTA8", 1960),
    ];
    for (magic, _) in versions {
        for (other, len) in versions {
            if magic == other {
                continue;
            }
            let mut bytes = vec![0u8; len];
            bytes[..8].copy_from_slice(magic);
            fs::write(&path, &bytes).expect("write");
            assert!(
                read(&path).is_err(),
                "{} at {len} bytes",
                String::from_utf8_lossy(magic)
            );
        }
    }
}

/// A file of a version before the eighth (from a daemon before M1.3m)
/// is no status, and not an error. Its magic at another length is.
#[test]
fn a_file_of_a_version_before_the_eighth_reads_as_no_status() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join(STATUS);
    for (len, magic) in [
        (1856, b"SKYZSTA7"),
        (1584, b"SKYZSTA6"),
        (1424, b"SKYZSTA5"),
        (200, b"SKYZSTA4"),
        (192, b"SKYZSTA3"),
        (144, b"SKYZSTA2"),
        (128, b"SKYZSTA1"),
    ] {
        let mut bytes = vec![0x5au8; len];
        bytes[..8].copy_from_slice(magic);
        fs::write(&path, &bytes).expect("write");
        assert_eq!(read(&path).expect("read"), None, "{len} bytes");
        bytes.push(0);
        fs::write(&path, &bytes).expect("write");
        assert!(read(&path).is_err(), "{} bytes", len + 1);
    }
}

/// The report shows the count of cuts from a file that holds it, and
/// the newest cut's group once there is a cut.
#[test]
fn the_report_shows_the_cuts_and_the_newest_group_once_there_is_one() {
    let mut status = sample();
    let lines = report(
        Some(&located(DeviceState::Live, Whose::Ours)),
        Some(&status),
        Noted::Nothing,
        &[7; 16],
        5,
    );
    assert_eq!(value(&lines, "cuts"), Some("29"));
    assert_eq!(value(&lines, "cut_group"), Some("30"));
    assert_eq!(value(&lines, "cut_opens"), Some("itself"));
    if let Some(CutsShown {
        newest: Some(cut), ..
    }) = status.shown.cuts.as_mut()
    {
        cut.itself = false;
    }
    let lines = report(
        Some(&located(DeviceState::Live, Whose::Ours)),
        Some(&status),
        Noted::Nothing,
        &[7; 16],
        5,
    );
    assert_eq!(value(&lines, "cut_opens"), Some("rewind"));
    status.shown.cuts = Some(CutsShown::default());
    let lines = report(
        Some(&located(DeviceState::Live, Whose::Ours)),
        Some(&status),
        Noted::Nothing,
        &[7; 16],
        5,
    );
    assert_eq!(value(&lines, "cuts"), Some("0"));
    assert_eq!(value(&lines, "cut_group"), None);
    assert_eq!(value(&lines, "cut_opens"), None);
}

/// The sample as a file of the eleventh version (336 bytes,
/// `SKYZST11`): this version's fields up to the end of the pump's times
/// at the same places, then the four fields of the time to the taking
/// (0x5a, so that a field read from a wrong place shows), then the
/// rest 32 bytes later than here, without whether the newest cut opens
/// as itself.
fn eleventh_file() -> Vec<u8> {
    let twelfth = encode(&sample());
    let mut bytes = vec![0x5au8; 336];
    bytes[..216].copy_from_slice(&twelfth[..216]);
    bytes[248..336].copy_from_slice(&twelfth[216..304]);
    bytes[..8].copy_from_slice(b"SKYZST11");
    bytes
}

/// A file of the thirteenth version (352 bytes, `SKYZST13`): this
/// version's fields up to the intent map, at the same places.
fn thirteenth_file() -> Vec<u8> {
    let mut bytes = encode(&sample())[..352].to_vec();
    bytes[..8].copy_from_slice(b"SKYZST13");
    bytes
}

/// A file of the thirteenth version is still read, with the held cuts
/// and without the intent map, whose keys `status` does not print for
/// it.
#[test]
fn a_file_of_the_thirteenth_version_is_read_without_the_intent_map() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join(STATUS);
    fs::write(&path, thirteenth_file()).expect("write");
    let read = read(&path).expect("read").expect("a status");
    let mut expected = sample();
    expected.version = 13;
    // The cuts replaced came with the fifteenth version, the image's
    // holes with the seventeenth.
    without_holes(&mut expected);
    if let Some(held) = &mut expected.shown.held {
        held.replaced = None;
    }
    expected.shown.upload = None;
    expected.shown.intent = None;
    assert_eq!(read, expected);
    let lines = report(
        Some(&located(DeviceState::Live, Whose::Ours)),
        Some(&read),
        Noted::Nothing,
        &[7; 16],
        5,
    );
    assert_eq!(value(&lines, "cuts_held"), Some("2"));
    assert!(!lines.iter().any(|(key, _)| key.starts_with("intent_")));
}

/// A file of the fourteenth version (424 bytes, `SKYZST14`): this
/// version's fields up to the uploader, at the same places.
fn fourteenth_file() -> Vec<u8> {
    let mut bytes = encode(&sample())[..424].to_vec();
    bytes[..8].copy_from_slice(b"SKYZST14");
    bytes
}

/// A file of the fourteenth version is still read, with the intent map
/// and without the uploader, whose keys `status` does not print for it.
#[test]
fn a_file_of_the_fourteenth_version_is_read_without_the_uploader() {
    let read = decode(&fourteenth_file()).expect("a status");
    let mut expected = sample();
    expected.version = 14;
    // The cuts replaced came with the fifteenth version, the header's
    // sync with the sixteenth, the image's holes with the seventeenth.
    without_holes(&mut expected);
    if let Some(held) = &mut expected.shown.held {
        held.replaced = None;
    }
    if let Some(intent) = &mut expected.shown.intent {
        intent.header = None;
    }
    expected.shown.upload = None;
    assert_eq!(read, expected);
    let lines = report(
        Some(&located(DeviceState::Live, Whose::Ours)),
        Some(&read),
        Noted::Nothing,
        &[7; 16],
        5,
    );
    assert_eq!(value(&lines, "intent_named"), Some("36"));
    assert!(!lines
        .iter()
        .any(|(key, _)| key.starts_with("upload") || key.starts_with("lease")));
}

/// What a file before the twenty-fourth version does not say: a
/// `cache` volume's count, bound and holds (M3.8).
fn without_cache(status: &mut Status) {
    without_m39_prep(status);
    status.shown.cache = None;
    status.shown.discards = None;
    status.shown.encryption = None;
    status.shown.imports = None;
}

/// What a file of the twenty-fourth version does not say, and reads as
/// 0: the chunks evicted and the passes run since the start (M3.8, step
/// 4c), and what the twenty-fifth does not say either.
fn without_evictions(status: &mut Status) {
    without_scrub(status);
    if let Some(cache) = &mut status.shown.cache {
        cache.evicted = 0;
        cache.passes = 0;
    }
}

/// What a file of the twenty-fifth version does not say, and reads as
/// 0: whether a scrub is passed through, the blocks passed and the
/// pass-through's expiries (M3.8, step 6b).
fn without_scrub(status: &mut Status) {
    without_hydration(status);
    if let Some(cache) = &mut status.shown.cache {
        cache.scrub = false;
        cache.passed = 0;
        cache.scrub_expired = 0;
    }
}

/// What a file of the twenty-sixth version does not say, and reads as
/// 0: hydration's fields (M3.7), `idle` and `none`, and what the
/// twenty-seventh does not say either.
fn without_hydration(status: &mut Status) {
    without_m39_prep(status);
    if let Some(cache) = &mut status.shown.cache {
        cache.hydrate = HydrateShown::Idle;
        cache.hydrate_hold = HoldShown::None;
        cache.hydrate_rate = 0;
        cache.hydrated = 0;
        cache.hydrate_total = 0;
        cache.hydrate_fetched = 0;
        cache.hydrate_filled = 0;
    }
}

/// What a file of the twenty-seventh version does not say, and reads as
/// 0: the counts of a fill passed at ENOSPC, the longest hold, the
/// fetches' bytes (M3.9's preparation) and the most requests held at
/// once.
fn without_m39_prep(status: &mut Status) {
    without_put_bytes(status);
    status.counters.in_flight_max = 0;
    if let Some(cache) = &mut status.shown.cache {
        cache.enospc_passed = 0;
        cache.enospc_reads = 0;
        cache.enospc_channel_reads = 0;
        cache.held_longest_ms = 0;
        cache.fetching_bytes = 0;
        cache.fetching_bytes_max = 0;
    }
}

/// What a file of the thirtieth version does not say: the sweeps
/// (M4.4), which read as none, so that `status` prints none of their
/// keys.
fn without_sweeps(status: &mut Status) {
    without_encryption(status);
    if let Some(upload) = &mut status.shown.upload {
        upload.sweeps = None;
    }
}

/// What a file of the thirty-first version does not say: the
/// encryption (M4.5f), which reads as none, so that `status` prints none
/// of its keys.
fn without_encryption(status: &mut Status) {
    without_imports(status);
    status.shown.encryption = None;
}

/// What a file of the thirty-second version does not say: the imports
/// that went back (design §5.2), which read as none, so that `status`
/// prints none of their keys.
fn without_imports(status: &mut Status) {
    status.shown.imports = None;
}

/// A file of the thirty-second version (2488 bytes, `SKYZST32`): this
/// version's fields up to the encryption, at the same places.
fn thirty_second_file() -> Vec<u8> {
    let mut bytes = encode(&sample())[..2488].to_vec();
    bytes[..8].copy_from_slice(b"SKYZST32");
    bytes
}

/// The keys of the imports that went back, in `status`'s order, and what
/// the sample says of them.
const IMPORT_KEYS: [(&str, &str); 4] = [
    ("cut_back_older", "421"),
    ("cut_back_other", "422"),
    ("cut_back_unseen", "423"),
    ("cut_back_checkpoint", "424"),
];

/// The counts of imports that went back (design §5.2, version 33) are
/// written, read back, printed after the discards' and exposed as
/// counters; a file of the thirty-second version is read with none of
/// them: `status` prints no such line, and the metrics read 0.
///
/// Mutants: the four read from a file of the thirty-second version (past
/// its end); a key printed for it; two of the four swapped.
#[test]
fn the_imports_that_went_back_are_written_read_and_printed() {
    let read = decode(&encode(&sample())).expect("read");
    assert_eq!(read, sample());
    let lines = report(None, Some(&read), Noted::Nothing, &read.boot, 251);
    let shown = keys(&read);
    let at = |key: &str| lines.iter().position(|(k, _)| *k == key).expect(key);
    for (i, (key, said)) in IMPORT_KEYS.into_iter().enumerate() {
        assert_eq!(value(&lines, key), Some(said), "{key}");
        assert_eq!(at(key), at("discard_start_whole") + 1 + i, "{key}");
        assert_eq!(kind_of(key), Some(Kind::Counter), "{key}");
        assert!(
            shown.contains(&(key, Value::Number(said.parse().expect("a number")))),
            "{key}"
        );
    }

    let read = decode(&thirty_second_file()).expect("read");
    let mut expected = sample();
    expected.version = 32;
    without_imports(&mut expected);
    assert_eq!(read, expected);
    let lines = report(None, Some(&read), Noted::Nothing, &read.boot, 251);
    for (key, _) in IMPORT_KEYS {
        assert_eq!(value(&lines, key), None, "{key}");
        assert!(keys(&read).contains(&(key, Value::Number(0))), "{key}");
    }
}

/// A file of the thirty-first version (2328 bytes, `SKYZST31`): this
/// version's fields up to the sweeps, at the same places.
fn thirty_first_file() -> Vec<u8> {
    let mut bytes = encode(&sample())[..2328].to_vec();
    bytes[..8].copy_from_slice(b"SKYZST31");
    bytes
}

/// A file of the thirty-first version is read with no encryption, and
/// `status` prints none of its keys; the metrics read them as 0.
#[test]
fn a_file_of_the_thirty_first_version_is_read_with_no_encryption() {
    let read = decode(&thirty_first_file()).expect("read");
    let mut expected = sample();
    expected.version = 31;
    without_encryption(&mut expected);
    assert_eq!(read, expected);
    let lines = report(None, Some(&read), Noted::Nothing, &read.boot, 251);
    for key in ENCRYPTION_KEYS {
        assert_eq!(value(&lines, key), None, "{key}");
    }
    let keys = keys(&read);
    for key in ENCRYPTION_KEYS {
        assert_eq!(
            keys.iter().find(|(k, _)| *k == key).map(|(_, v)| v.clone()),
            Some(Value::Number(0)),
            "{key}"
        );
    }
}

/// The encryption's twenty keys (M4.5f, version 32; D-T17) are written
/// and read back, `status` prints each of them after the cache's, the
/// metrics carry each with its kind, and a plain volume's file says 0
/// for every one. Counted: the plan's §1.12 names twenty keys, 8 bytes
/// each, from 2328: 2328 + 160 = 2488.
#[test]
fn the_encryption_keys_are_written_read_and_printed() {
    assert_eq!(ENCRYPTION_KEYS.len(), 20);
    assert_eq!(IMPORTS_AT, 2328 + 8 * ENCRYPTION_KEYS.len());
    let status = sample();
    let read = decode(&encode(&status)).expect("read");
    assert_eq!(read, status);
    let lines = report(None, Some(&read), Noted::Nothing, &read.boot, 251);
    for (i, key) in ENCRYPTION_KEYS.iter().enumerate() {
        let said = (400 + i).to_string();
        assert_eq!(value(&lines, key), Some(said.as_str()), "{key}");
    }
    let at = |key: &str| lines.iter().position(|(k, _)| *k == key).expect(key);
    for pair in ENCRYPTION_KEYS.windows(2) {
        assert_eq!(at(pair[1]), at(pair[0]) + 1, "{pair:?}");
    }
    let keys = keys(&read);
    for (i, key) in ENCRYPTION_KEYS.iter().enumerate() {
        assert_eq!(
            keys.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()),
            Some(Value::Number(400 + i as u64)),
            "{key}"
        );
        assert!(kind_of(key).is_some(), "{key} not in KINDS");
    }
    for key in [
        "encryption",
        "key_id",
        "refs_seq_high",
        "refs_seq_mark",
        "refs_refused",
        "sb_generation",
        "sb_refused",
        "kdf_unlocked",
    ] {
        assert_eq!(kind_of(key), Some(Kind::Gauge), "{key}");
    }
    for key in ENCRYPTION_KEYS.iter().filter(|k| {
        k.starts_with("auth_failures_")
            || k.starts_with("refs_replay_refusals_")
            || [
                "put_bytes_crypto",
                "segment_id_reused",
                "refs_walk_missing",
                "accept_refs_refused",
            ]
            .contains(k)
    }) {
        assert_eq!(kind_of(key), Some(Kind::Counter), "{key}");
    }
    let plain = Status {
        shown: StoreShown {
            encryption: Some(EncryptionShown::default()),
            ..status.shown
        },
        ..status
    };
    let bytes = encode(&plain);
    assert!(bytes[2328..2488].iter().all(|b| *b == 0));
    let lines = report(None, Some(&plain), Noted::Nothing, &plain.boot, 251);
    for key in ENCRYPTION_KEYS {
        assert_eq!(value(&lines, key), Some("0"), "{key}");
    }
}

/// A file of the thirtieth version (2048 bytes, `SKYZST30`): this
/// version's fields up to the discards, at the same places.
fn thirtieth_file() -> Vec<u8> {
    let mut bytes = encode(&sample())[..2048].to_vec();
    bytes[..8].copy_from_slice(b"SKYZST30");
    bytes
}

/// A file of the thirtieth version is read with no sweeps, and `status`
/// prints none of their keys; the metrics read them as 0.
#[test]
fn a_file_of_the_thirtieth_version_is_read_with_no_sweeps() {
    let read = decode(&thirtieth_file()).expect("read");
    let mut expected = sample();
    expected.version = 30;
    without_sweeps(&mut expected);
    assert_eq!(read, expected);
    let lines = report(None, Some(&read), Noted::Nothing, &read.boot, 251);
    assert!(
        lines.iter().all(|(key, _)| !key.starts_with("sweep")),
        "{lines:?}"
    );
    let keys = keys(&read);
    assert_eq!(
        keys.iter()
            .find(|(k, _)| *k == "sweeps")
            .map(|(_, v)| v.clone()),
        Some(Value::Number(0))
    );
}

/// The sweeps (M4.4, version 31) are written and read back, and `status`
/// prints each of their keys, the coded ones in words.
#[test]
fn the_sweeps_are_written_read_and_printed() {
    let status = sample();
    let read = decode(&encode(&status)).expect("read");
    assert_eq!(read, status);
    let lines = report(None, Some(&read), Noted::Nothing, &read.boot, 251);
    let said = |key: &str| {
        lines
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| panic!("{key} not printed"))
    };
    for (i, key) in SWEEP_KEYS.iter().enumerate() {
        match *key {
            "sweep_last_why" => assert_eq!(said(key), "growth"),
            "sweep_last_ended" => assert_eq!(said(key), "given-up"),
            _ => assert_eq!(said(key), (300 + i).to_string(), "{key}"),
        }
    }
}

/// What a file of the twenty-ninth version does not say: the discards
/// (M4.2), which read as none, so that `status` prints none of their
/// keys.
fn without_discards(status: &mut Status) {
    without_sweeps(status);
    status.shown.discards = None;
    if let Some(upload) = &mut status.shown.upload {
        upload.figures.discard_saved_blocks = None;
        upload.figures.discard_holes = None;
    }
}

/// What a file of the twenty-eighth version does not say: the bytes PUT
/// (M4.1), which read as none, so that `status` prints none of their
/// keys, and the discards.
fn without_put_bytes(status: &mut Status) {
    without_discards(status);
    if let Some(upload) = &mut status.shown.upload {
        upload.bytes = None;
    }
}

/// A file of the twenty-ninth version (2016 bytes, `SKYZST29`): this
/// version's fields up to the bytes PUT, at the same places, the slot at
/// 1936 reserved and written 0.
fn twenty_ninth_file() -> Vec<u8> {
    let mut bytes = encode(&sample())[..2016].to_vec();
    bytes[..8].copy_from_slice(b"SKYZST29");
    bytes[1936..1944].fill(0);
    bytes
}

/// The discards' keys (M4.2), in `status`'s order.
const DISCARD_KEYS: [(&str, &str); 5] = [
    ("discard_ops", "230"),
    ("discard_blocks", "231"),
    ("discard_start_whole", "1"),
    ("upload_discard_saved_blocks", "224"),
    ("upload_discard_holes", "225"),
];

/// A file of the twenty-ninth version is still read, every field at
/// its place, with no discards, and `status` prints none of their keys
/// (a value found in the reserved slot is read by nothing); the
/// thirtieth carries them at 1936 and 2016 to 2048, and `status` prints
/// the store's three after the held cuts and the uploader's two after
/// `upload_zero_blocks`.
///
/// Mutants: the discards read from a file of the twenty-ninth version
/// (its reserved slot, or past its end); a key printed for it; the
/// version written as 29.
#[test]
fn a_file_of_the_twenty_ninth_version_is_read_with_no_discards() {
    let mut bytes = twenty_ninth_file();
    bytes[1936..1944].copy_from_slice(&0xfeed_u64.to_le_bytes());
    let read = decode(&bytes).expect("a status");
    let mut expected = sample();
    expected.version = 29;
    without_discards(&mut expected);
    assert_eq!(read, expected);
    let lines_of = |read: &Status| {
        report(
            Some(&located(DeviceState::Live, Whose::Ours)),
            Some(read),
            Noted::Nothing,
            &[7; 16],
            5,
        )
    };
    let lines = lines_of(&read);
    assert_eq!(value(&lines, "status_version"), Some("29"));
    for (key, _) in DISCARD_KEYS {
        assert_eq!(value(&lines, key), None, "{key}");
    }
    assert!(lines.iter().all(|(_, v)| v != &0xfeed_u64.to_string()));

    let bytes = encode(&sample());
    assert_eq!((bytes.len(), &bytes[..8]), (2520, &b"SKYZST33"[..]));
    let thirtieth = decode(&bytes).expect("a status");
    assert_eq!(thirtieth, sample());
    let lines = lines_of(&thirtieth);
    assert_eq!(value(&lines, "status_version"), Some("33"));
    for (key, said) in DISCARD_KEYS {
        assert_eq!(value(&lines, key), Some(said), "{key}");
    }
    let at = |key: &str| lines.iter().position(|(k, _)| *k == key).expect(key);
    assert_eq!(at("discard_ops"), at("cut_hole_chunks") + 1);
    assert_eq!(at("discard_start_whole"), at("discard_ops") + 2);
    assert_eq!(
        at("upload_discard_saved_blocks"),
        at("upload_zero_blocks") + 1
    );
    assert_eq!(at("upload_discard_holes"), at("upload_zero_blocks") + 2);
}

/// A file of the twenty-eighth version (1816 bytes, `SKYZST28`): this
/// version's fields up to the most requests held at once, at the same
/// places.
fn twenty_eighth_file() -> Vec<u8> {
    let mut bytes = encode(&sample())[..1816].to_vec();
    bytes[..8].copy_from_slice(b"SKYZST28");
    bytes
}

/// A file of the twenty-eighth version is still read, every field at
/// its place, with no bytes PUT, and `status` prints none of their keys;
/// the twenty-ninth (M4.1) carries them at 1816 to 2008 and `status`
/// prints the twenty-five right after `held_max`, in the file's order.
///
/// Mutants: the bytes read from past a file of the twenty-eighth
/// version; a key printed for it; a key printed at another place; two
/// fields swapped in the file; the version written as 28.
#[test]
fn a_file_of_the_twenty_eighth_version_is_read_with_no_bytes_put() {
    let read = decode(&twenty_eighth_file()).expect("a status");
    let mut expected = sample();
    expected.version = 28;
    without_put_bytes(&mut expected);
    assert_eq!(read, expected);
    let lines_of = |read: &Status| {
        report(
            Some(&located(DeviceState::Live, Whose::Ours)),
            Some(read),
            Noted::Nothing,
            &[7; 16],
            5,
        )
    };
    let lines = lines_of(&read);
    assert_eq!(value(&lines, "status_version"), Some("28"));
    assert_eq!(value(&lines, "held_max"), Some("125"));
    for key in PUT_BYTES_KEYS {
        assert_eq!(value(&lines, key), None, "{key}");
    }

    let bytes = twenty_ninth_file();
    let twenty_ninth = decode(&bytes).expect("a status");
    let mut expected = sample();
    expected.version = 29;
    without_discards(&mut expected);
    assert_eq!(twenty_ninth, expected);
    let lines = lines_of(&twenty_ninth);
    assert_eq!(value(&lines, "status_version"), Some("29"));
    let at = |key: &str| lines.iter().position(|(k, _)| *k == key).expect(key);
    let said = [
        200, 201, 202, 203, 204, 205, 206, 207, 208, 209, 210, 211, 212, 213, 214, 216, 217, 1,
        218, 219, 220, 221, 222, 223,
    ];
    assert_eq!(PUT_BYTES_KEYS.len(), said.len());
    let mut before = at("held_max");
    for (key, said) in PUT_BYTES_KEYS.iter().zip(said) {
        assert_eq!(value(&lines, key), Some(said.to_string().as_str()), "{key}");
        assert_eq!(at(key), before + 1, "{key}");
        before = at(key);
    }
}

/// A file of the twenty-seventh version (1760 bytes, `SKYZST27`): this
/// version's fields up to hydration's, at the same places.
fn twenty_seventh_file() -> Vec<u8> {
    let mut bytes = encode(&sample())[..1760].to_vec();
    bytes[..8].copy_from_slice(b"SKYZST27");
    bytes
}

/// A file of the twenty-seventh version is still read, every field at
/// its place, with the six cache fields of the twenty-eighth and the
/// most requests held at once as 0, and `status` prints the six as 0
/// after `cache_hydrate_filled` and no `held_max`; the twenty-eighth
/// carries them at 1760 to 1808 and `status` prints them, `held_max`
/// right after `held`.
///
/// Mutants: the fields read from past a file of the twenty-seventh
/// version; `held_max` printed for it; a key written at another place;
/// the version written as 27.
#[test]
fn a_file_of_the_twenty_seventh_version_is_read_with_no_m39_fields() {
    let read = decode(&twenty_seventh_file()).expect("a status");
    let mut expected = sample();
    expected.version = 27;
    without_m39_prep(&mut expected);
    assert_eq!(read, expected);
    let lines_of = |read: &Status| {
        report(
            Some(&located(DeviceState::Live, Whose::Ours)),
            Some(read),
            Noted::Nothing,
            &[7; 16],
            5,
        )
    };
    let lines = lines_of(&read);
    assert_eq!(value(&lines, "status_version"), Some("27"));
    assert_eq!(value(&lines, "cache_hydrate_filled"), Some("124"));
    assert_eq!(value(&lines, "held"), Some("8"));
    assert_eq!(value(&lines, "held_max"), None);
    for key in [
        "cache_enospc_passed",
        "cache_enospc_reads",
        "cache_enospc_channel_reads",
        "cache_held_longest_ms",
        "cache_fetching_bytes",
        "cache_fetching_bytes_max",
    ] {
        assert_eq!(value(&lines, key), Some("0"), "{key}");
    }

    let bytes = twenty_eighth_file();
    assert_eq!((bytes.len(), &bytes[..8]), (1816, &b"SKYZST28"[..]));
    let twenty_eighth = decode(&bytes).expect("a status");
    let mut expected = sample();
    expected.version = 28;
    without_put_bytes(&mut expected);
    assert_eq!(twenty_eighth, expected);
    let lines = lines_of(&twenty_eighth);
    assert_eq!(value(&lines, "status_version"), Some("28"));
    let at = |key: &str| lines.iter().position(|(k, _)| *k == key).expect(key);
    let mut before = at("cache_hydrate_filled");
    for (key, said) in [
        ("cache_enospc_passed", "126"),
        ("cache_enospc_reads", "127"),
        ("cache_enospc_channel_reads", "128"),
        ("cache_held_longest_ms", "129"),
        ("cache_fetching_bytes", "130"),
        ("cache_fetching_bytes_max", "131"),
    ] {
        assert_eq!(value(&lines, key), Some(said), "{key}");
        assert_eq!(at(key), before + 1, "{key}");
        before = at(key);
    }
    assert_eq!(value(&lines, "held_max"), Some("125"));
    assert_eq!(at("held_max"), at("held") + 1);
}

/// A file of the twenty-sixth version (1704 bytes, `SKYZST26`): this
/// version's fields up to hydration, at the same places.
fn twenty_sixth_file() -> Vec<u8> {
    let mut bytes = encode(&sample())[..1704].to_vec();
    bytes[..8].copy_from_slice(b"SKYZST26");
    bytes
}

/// A file of the twenty-sixth version is still read, every field of its
/// `cache` part at its place, with hydration's seven as 0 (`idle`,
/// `none`), and `status` prints the seven lines so for it, after
/// `cache_scrub_expired`; the twenty-seventh (M3.7) carries them at 1704
/// to 1752 and `status` prints them, the state and the hold as words.
///
/// Mutants: the seven fields read from past a file of the twenty-sixth
/// version; a key written at another place; the version written as 26;
/// a code the version does not know read as one it does.
#[test]
fn a_file_of_the_twenty_sixth_version_is_read_with_no_hydration() {
    let read = decode(&twenty_sixth_file()).expect("a status");
    let mut expected = sample();
    expected.version = 26;
    without_hydration(&mut expected);
    assert_eq!(read, expected);
    let lines_of = |read: &Status| {
        report(
            Some(&located(DeviceState::Live, Whose::Ours)),
            Some(read),
            Noted::Nothing,
            &[7; 16],
            5,
        )
    };
    let lines = lines_of(&read);
    assert_eq!(value(&lines, "status_version"), Some("26"));
    assert_eq!(value(&lines, "cache_scrub_expired"), Some("119"));
    for (key, said) in [
        ("cache_hydrate", "idle"),
        ("cache_hydrate_hold", "none"),
        ("cache_hydrate_rate", "0"),
        ("cache_hydrated", "0"),
        ("cache_hydrate_total", "0"),
        ("cache_hydrate_fetched", "0"),
        ("cache_hydrate_filled", "0"),
    ] {
        assert_eq!(value(&lines, key), Some(said), "{key}");
    }

    let mut bytes = twenty_seventh_file();
    let twenty_seventh = decode(&bytes).expect("a status");
    let mut expected = sample();
    expected.version = 27;
    without_m39_prep(&mut expected);
    assert_eq!(twenty_seventh, expected);
    let lines = lines_of(&twenty_seventh);
    assert_eq!(value(&lines, "status_version"), Some("27"));
    let keys = [
        ("cache_hydrate", "held"),
        ("cache_hydrate_hold", "free_space"),
        ("cache_hydrate_rate", "120"),
        ("cache_hydrated", "121"),
        ("cache_hydrate_total", "122"),
        ("cache_hydrate_fetched", "123"),
        ("cache_hydrate_filled", "124"),
    ];
    let at = |key: &str| lines.iter().position(|(k, _)| *k == key).expect(key);
    let mut before = at("cache_scrub_expired");
    for (key, said) in keys {
        assert_eq!(value(&lines, key), Some(said), "{key}");
        assert_eq!(at(key), before + 1, "{key}");
        before = at(key);
    }
    for (code, said) in [
        (0, "idle"),
        (1, "running"),
        (3, "waiting"),
        (4, "promoted"),
        (5, "stopped"),
        (6, "unsaid"),
    ] {
        bytes[1704..1712].copy_from_slice(&(code as u64).to_le_bytes());
        let read = decode(&bytes).expect("a status");
        assert_eq!(
            value(&lines_of(&read), "cache_hydrate"),
            Some(said),
            "{code}"
        );
    }
}

/// A file of the twenty-fifth version (1680 bytes, `SKYZST25`): this
/// version's fields up to the scrub, at the same places.
fn twenty_fifth_file() -> Vec<u8> {
    let mut bytes = encode(&sample())[..1680].to_vec();
    bytes[..8].copy_from_slice(b"SKYZST25");
    bytes
}

/// A file of the twenty-fifth version is still read, every field of its
/// `cache` part at its place, with the scrub, the blocks passed through
/// and the expiries as 0, and `status` prints the three lines for it as
/// 0, after `cache_passes`; the twenty-sixth (M3.8, step 6b) carries
/// them at 1680, 1688 and 1696 and `status` prints them.
///
/// Mutants: the three fields read from past a file of the twenty-fifth
/// version; a key written at another place; the version written as 25;
/// the flag read as set from any value but 1.
#[test]
fn a_file_of_the_twenty_fifth_version_is_read_with_no_scrub_passed() {
    let read = decode(&twenty_fifth_file()).expect("a status");
    let mut expected = sample();
    expected.version = 25;
    without_scrub(&mut expected);
    assert_eq!(read, expected);
    let lines_of = |read: &Status| {
        report(
            Some(&located(DeviceState::Live, Whose::Ours)),
            Some(read),
            Noted::Nothing,
            &[7; 16],
            5,
        )
    };
    let lines = lines_of(&read);
    assert_eq!(value(&lines, "status_version"), Some("25"));
    assert_eq!(value(&lines, "cache_passes"), Some("117"));
    assert_eq!(value(&lines, "cache_scrub"), Some("0"));
    assert_eq!(value(&lines, "cache_passed"), Some("0"));
    assert_eq!(value(&lines, "cache_scrub_expired"), Some("0"));

    let mut bytes = twenty_sixth_file();
    assert_eq!((bytes.len(), &bytes[..8]), (1704, &b"SKYZST26"[..]));
    assert_eq!(u64_at(&bytes, 1680), 1, "cache_scrub");
    assert_eq!(u64_at(&bytes, 1688), 118, "cache_passed");
    assert_eq!(u64_at(&bytes, 1696), 119, "cache_scrub_expired");
    let twenty_sixth = decode(&bytes).expect("a status");
    let mut expected = sample();
    expected.version = 26;
    without_hydration(&mut expected);
    assert_eq!(twenty_sixth, expected);
    let lines = lines_of(&twenty_sixth);
    assert_eq!(value(&lines, "status_version"), Some("26"));
    assert_eq!(value(&lines, "cache_scrub"), Some("1"));
    assert_eq!(value(&lines, "cache_passed"), Some("118"));
    assert_eq!(value(&lines, "cache_scrub_expired"), Some("119"));
    let at = |key: &str| lines.iter().position(|(k, _)| *k == key).expect(key);
    assert_eq!(at("cache_scrub"), at("cache_passes") + 1);
    assert_eq!(at("cache_passed"), at("cache_scrub") + 1);
    assert_eq!(at("cache_scrub_expired"), at("cache_passed") + 1);
    // A flag is set only at 1.
    bytes[1680..1688].copy_from_slice(&2u64.to_le_bytes());
    let read = decode(&bytes).expect("a status");
    assert!(!read.shown.cache.expect("a cache part").scrub);
}

/// A file of the twenty-fourth version (1664 bytes, `SKYZST24`): this
/// version's fields up to the chunks evicted, at the same places.
fn twenty_fourth_file() -> Vec<u8> {
    let mut bytes = encode(&sample())[..1664].to_vec();
    bytes[..8].copy_from_slice(b"SKYZST24");
    bytes
}

/// A file of the twenty-fourth version is still read, every field of
/// its `cache` part at its place, with the chunks evicted and the
/// passes run as 0, and `status` prints both lines for it as 0, after
/// `cache_reads_waiting`; the twenty-fifth (M3.8, step 4c) carries them
/// at 1664 and 1672 and `status` prints them.
///
/// Mutants: the two fields read from past a file of the twenty-fourth
/// version; a key written at another place; the version written as 24.
#[test]
fn a_file_of_the_twenty_fourth_version_is_read_with_no_evictions_or_passes() {
    let read = decode(&twenty_fourth_file()).expect("a status");
    let mut expected = sample();
    expected.version = 24;
    without_evictions(&mut expected);
    assert_eq!(read, expected);
    let lines_of = |read: &Status| {
        report(
            Some(&located(DeviceState::Live, Whose::Ours)),
            Some(read),
            Noted::Nothing,
            &[7; 16],
            5,
        )
    };
    let lines = lines_of(&read);
    assert_eq!(value(&lines, "status_version"), Some("24"));
    assert_eq!(value(&lines, "cache_reads_waiting"), Some("115"));
    assert_eq!(value(&lines, "cache_evicted"), Some("0"));
    assert_eq!(value(&lines, "cache_passes"), Some("0"));

    let bytes = twenty_fifth_file();
    assert_eq!(u64_at(&bytes, 1664), 116, "cache_evicted");
    assert_eq!(u64_at(&bytes, 1672), 117, "cache_passes");
    let twenty_fifth = decode(&bytes).expect("a status");
    let mut expected = sample();
    expected.version = 25;
    without_scrub(&mut expected);
    assert_eq!(twenty_fifth, expected);
    let lines = lines_of(&twenty_fifth);
    assert_eq!(value(&lines, "status_version"), Some("25"));
    assert_eq!(value(&lines, "cache_evicted"), Some("116"));
    assert_eq!(value(&lines, "cache_passes"), Some("117"));
    let at = |key: &str| lines.iter().position(|(k, _)| *k == key).expect(key);
    assert_eq!(at("cache_evicted"), at("cache_reads_waiting") + 1);
    assert_eq!(at("cache_passes"), at("cache_evicted") + 1);
}

/// A file of the twenty-third version (1472 bytes, `SKYZST23`): this
/// version's fields up to the eviction, at the same places.
fn twenty_third_file() -> Vec<u8> {
    let mut bytes = encode(&sample())[..1472].to_vec();
    bytes[..8].copy_from_slice(b"SKYZST23");
    bytes
}

/// A file of the twenty-third version is still read, without the
/// `cache` part, and `status` prints none of its lines for it; a file of
/// this version prints every one, after the channel's, and
/// `cache_since_cut`, the bytes of the regions the intent map names, on
/// a `cache` volume only (M3.8, step 2; the chunks evicted and the
/// passes, step 4c).
///
/// Mutants: the fields read from a file of the twenty-third version;
/// the lines printed for it; a field of the part moved; the order of
/// the lines; the codes of the hold's words.
#[test]
fn a_file_of_the_twenty_third_version_is_read_without_the_cache() {
    let read = decode(&twenty_third_file()).expect("a status");
    let mut expected = sample();
    expected.version = 23;
    without_cache(&mut expected);
    assert_eq!(read, expected);
    let lines_of = |read: &Status| {
        report(
            Some(&located(DeviceState::Live, Whose::Ours)),
            Some(read),
            Noted::Nothing,
            &[7; 16],
            5,
        )
    };
    let lines = lines_of(&read);
    assert_eq!(value(&lines, "upload_eviction"), Some("stopped"));
    assert!(
        !lines.iter().any(|(key, _)| key.starts_with("cache_")),
        "{lines:?}"
    );

    let current = decode(&encode(&sample())).expect("a status");
    assert_eq!(current.version, 32);
    let lines = lines_of(&current);
    let keys: Vec<&str> = lines
        .iter()
        .map(|(key, _)| *key)
        .filter(|key| key.starts_with("cache_"))
        .collect();
    assert_eq!(
        keys,
        [
            "cache_volume",
            "cache_bound",
            "cache_dirty_data_max",
            "cache_floor",
            "cache_under_floor",
            "cache_used_image",
            "cache_used_copies",
            "cache_used_state",
            "cache_evictable",
            "cache_overshoot",
            "cache_overshoot_max",
            "cache_past_bound",
            "cache_hold",
            "cache_writes_held",
            "cache_writes_held_max",
            "cache_held_oldest_ms",
            "cache_fs_free",
            "cache_reserve",
            "cache_present_blocks",
            "cache_slots_used",
            "cache_fetches",
            "cache_filled",
            "cache_reads_waited",
            "cache_reads_waiting",
            "cache_evicted",
            "cache_passes",
            "cache_scrub",
            "cache_passed",
            "cache_scrub_expired",
            "cache_hydrate",
            "cache_hydrate_hold",
            "cache_hydrate_rate",
            "cache_hydrated",
            "cache_hydrate_total",
            "cache_hydrate_fetched",
            "cache_hydrate_filled",
            "cache_enospc_passed",
            "cache_enospc_reads",
            "cache_enospc_channel_reads",
            "cache_held_longest_ms",
            "cache_fetching_bytes",
            "cache_fetching_bytes_max",
            "cache_since_cut",
        ]
    );
    for (key, said) in [
        ("cache_volume", "1"),
        ("cache_bound", "85"),
        ("cache_dirty_data_max", "86"),
        ("cache_floor", "87"),
        ("cache_under_floor", "1"),
        ("cache_used_image", "88"),
        ("cache_used_copies", "89"),
        ("cache_used_state", "90"),
        ("cache_evictable", "91"),
        ("cache_overshoot", "92"),
        ("cache_overshoot_max", "93"),
        ("cache_past_bound", "94"),
        ("cache_hold", "enospc"),
        ("cache_writes_held", "95"),
        ("cache_writes_held_max", "96"),
        ("cache_held_oldest_ms", "97"),
        ("cache_fs_free", "98"),
        ("cache_reserve", "99"),
        ("cache_present_blocks", "110"),
        ("cache_slots_used", "111"),
        ("cache_fetches", "112"),
        ("cache_filled", "113"),
        ("cache_reads_waited", "114"),
        ("cache_reads_waiting", "115"),
        ("cache_evicted", "116"),
        ("cache_passes", "117"),
        ("cache_scrub", "1"),
        ("cache_passed", "118"),
        ("cache_scrub_expired", "119"),
        ("cache_hydrate", "held"),
        ("cache_hydrate_hold", "free_space"),
        ("cache_hydrate_rate", "120"),
        ("cache_hydrated", "121"),
        ("cache_hydrate_total", "122"),
        ("cache_hydrate_fetched", "123"),
        ("cache_hydrate_filled", "124"),
        ("cache_enospc_passed", "126"),
        ("cache_enospc_reads", "127"),
        ("cache_enospc_channel_reads", "128"),
        ("cache_held_longest_ms", "129"),
        ("cache_fetching_bytes", "130"),
        ("cache_fetching_bytes_max", "131"),
        // The intent map's 36 regions named, of 34 bytes each.
        ("cache_since_cut", "1224"),
    ] {
        assert_eq!(value(&lines, key), Some(said), "{key}");
    }
    let at = |key: &str| lines.iter().position(|(k, _)| *k == key).expect(key);
    assert_eq!(at("cache_volume"), at("control_hung_up") + 1);
    assert_eq!(at("encryption"), at("cache_since_cut") + 1);
    assert_eq!(at("pid"), at("accept_refs_refused") + 1);

    // A `complete` volume's daemon writes zeros, and no line of the
    // regions since the cut.
    let mut complete = sample();
    complete.shown.cache = Some(CacheShown::default());
    let lines = lines_of(&decode(&encode(&complete)).expect("a status"));
    assert_eq!(value(&lines, "cache_volume"), Some("0"));
    assert_eq!(value(&lines, "cache_under_floor"), Some("0"));
    assert_eq!(value(&lines, "cache_hold"), Some("none"));
    assert_eq!(value(&lines, "cache_since_cut"), None);

    for (hold, code, said) in [
        (HoldShown::None, 0, "none"),
        (HoldShown::Bound, 1, "bound"),
        (HoldShown::FreeSpace, 2, "free_space"),
        (HoldShown::Enospc, 3, "enospc"),
    ] {
        assert_eq!(hold.code(), code);
        assert_eq!(HoldShown::of(code), hold);
        assert_eq!(hold.said(), said);
    }
    assert_eq!(HoldShown::of(4), HoldShown::Unsaid);
}

/// What a file before the twenty-third version does not say: the
/// times a `cache` volume's base was advanced and whether its eviction
/// may go on (M3.1c), and what a file before the twenty-fourth does not
/// say.
fn without_base_or_eviction(status: &mut Status) {
    without_cache(status);
    if let Some(upload) = &mut status.shown.upload {
        upload.figures.bases_advanced = None;
        upload.figures.eviction = None;
    }
}

/// A file of the twenty-second version (1456 bytes, `SKYZST22`): this
/// version's fields up to the stop's requests left, at the same places.
fn twenty_second_file() -> Vec<u8> {
    let mut bytes = encode(&sample())[..1456].to_vec();
    bytes[..8].copy_from_slice(b"SKYZST22");
    bytes
}

/// A file of the twenty-second version is still read, without the base
/// advanced or the eviction, and `status` prints neither line for it; a
/// twenty-third prints both, after the whole cuts lost and before the
/// publishes. The uploader's state and its check say `no_descent` from
/// this version on (M3.1c).
///
/// Mutants: the fields read from a file of the twenty-second version;
/// the lines printed for it; the order of the lines; the codes of the
/// new words.
#[test]
fn a_file_of_the_twenty_second_version_is_read_without_the_base_or_the_eviction() {
    let read = decode(&twenty_second_file()).expect("a status");
    let mut expected = sample();
    expected.version = 22;
    without_base_or_eviction(&mut expected);
    assert_eq!(read, expected);
    let lines_of = |read: &Status| {
        report(
            Some(&located(DeviceState::Live, Whose::Ours)),
            Some(read),
            Noted::Nothing,
            &[7; 16],
            5,
        )
    };
    let lines = lines_of(&read);
    assert_eq!(value(&lines, "stop_left"), Some("83"));
    assert_eq!(value(&lines, "upload_bases_advanced"), None);
    assert_eq!(value(&lines, "upload_eviction"), None);

    let twenty_third = decode(&twenty_third_file()).expect("a status");
    assert_eq!(twenty_third.version, 23);
    let lines = lines_of(&twenty_third);
    assert_eq!(value(&lines, "upload_bases_advanced"), Some("84"));
    assert_eq!(value(&lines, "upload_eviction"), Some("stopped"));
    let at = |key: &str| lines.iter().position(|(k, _)| *k == key).expect(key);
    assert_eq!(
        at("upload_bases_advanced"),
        at("upload_cuts_lost_whole") + 1
    );
    assert_eq!(at("upload_eviction"), at("upload_bases_advanced") + 1);
    assert_eq!(at("publish_accepted"), at("upload_eviction") + 1);

    // A complete volume's daemon writes zeros: none advanced, not told.
    let mut complete = sample();
    if let Some(upload) = &mut complete.shown.upload {
        upload.figures.bases_advanced = Some(0);
        upload.figures.eviction = Some(EvictionShown::NotTold);
    }
    let lines = lines_of(&decode(&encode(&complete)).expect("a status"));
    assert_eq!(value(&lines, "upload_bases_advanced"), Some("0"));
    assert_eq!(value(&lines, "upload_eviction"), Some("not_told"));

    for (eviction, code, said) in [
        (EvictionShown::NotTold, 0, "not_told"),
        (EvictionShown::Allowed, 1, "allowed"),
        (EvictionShown::Stopped, 2, "stopped"),
    ] {
        assert_eq!(eviction.code(), code);
        assert_eq!(EvictionShown::of(code), eviction);
        assert_eq!(eviction.said(), said);
    }
    assert_eq!(EvictionShown::of(3), EvictionShown::Unsaid);

    // The words of a head that does not descend from the base.
    assert_eq!(UploadStateShown::of(11), UploadStateShown::NoDescent);
    assert_eq!(UploadStateShown::NoDescent.code(), 11);
    assert_eq!(UploadStateShown::NoDescent.said(), "no_descent");
    assert_eq!(UploadStateShown::of(14), UploadStateShown::Unsaid);
    assert_eq!(CheckedShown::of(7), CheckedShown::NoDescent);
    assert_eq!(CheckedShown::NoDescent.code(), 7);
    assert_eq!(CheckedShown::NoDescent.said(), "no_descent");
    assert_eq!(CheckedShown::of(8), CheckedShown::Unsaid);
    let mut stopped = sample();
    stopped.shown.upload = Some(UploadShown {
        state: UploadStateShown::NoDescent,
        checked: CheckedShown::NoDescent,
        why: Text::new("head does not descend from the base"),
        ..UploadShown::default()
    });
    let lines = lines_of(&decode(&encode(&stopped)).expect("a status"));
    assert_eq!(value(&lines, "upload_state"), Some("no_descent"));
    assert_eq!(value(&lines, "upload_checked"), Some("no_descent"));
    assert_eq!(
        value(&lines, "upload"),
        Some(
            "no descent: head does not descend from the base; the way out is `skyzfsd rebase` \
             (or `skyzfs-agent rebase`), --discard-local to take head's content or \
             --keep-local to keep this volume's, with the volume stopped and its pool exported"
        )
    );
}

/// What a file before the twenty-second version does not say: the
/// requests a stop left when its limit had passed (M3.1b), and what a
/// file before the twenty-third does not say.
fn without_stop_left(status: &mut Status) {
    without_base_or_eviction(status);
    status.counters.stop_left = 0;
}

/// A file of the twenty-first version (1448 bytes, `SKYZST21`): this
/// version's fields up to the stop's requests left, at the same places.
fn twenty_first_file() -> Vec<u8> {
    let mut bytes = encode(&sample())[..1448].to_vec();
    bytes[..8].copy_from_slice(b"SKYZST21");
    bytes
}

/// A file of the twenty-first version is still read, without the
/// requests a stop left, and `status` prints neither `stop_forced` nor
/// `stop_left` for it; a twenty-second prints both, after the commands'
/// counts. `stop_forced` is 1 where a stop left requests and 0 where
/// none.
///
/// Mutants: the field read from a file of the twenty-first version; the
/// lines printed for it; `stop_forced` printed 1 for a stop that left
/// none.
#[test]
fn a_file_of_the_twenty_first_version_is_read_without_the_stops_requests() {
    let read = decode(&twenty_first_file()).expect("a status");
    let mut expected = sample();
    expected.version = 21;
    without_stop_left(&mut expected);
    assert_eq!(read, expected);
    let lines_of = |read: &Status| {
        report(
            Some(&located(DeviceState::Live, Whose::Ours)),
            Some(read),
            Noted::Nothing,
            &[7; 16],
            5,
        )
    };
    let lines = lines_of(&read);
    assert_eq!(value(&lines, "control_hung_up"), Some("82"));
    assert_eq!(value(&lines, "stop_forced"), None);
    assert_eq!(value(&lines, "stop_left"), None);
    let twenty_second = decode(&twenty_second_file()).expect("a status");
    assert_eq!(twenty_second.version, 22);
    let lines = lines_of(&twenty_second);
    assert_eq!(value(&lines, "stop_forced"), Some("1"));
    assert_eq!(value(&lines, "stop_left"), Some("83"));
    let at = |key: &str| lines.iter().position(|(k, _)| *k == key).expect(key);
    assert_eq!(at("stop_forced"), at("last_command_failure") + 1);
    assert_eq!(at("stop_left"), at("stop_forced") + 1);
    let mut orderly = sample();
    orderly.counters.stop_left = 0;
    let lines = lines_of(&decode(&encode(&orderly)).expect("a status"));
    assert_eq!(value(&lines, "stop_forced"), Some("0"));
    assert_eq!(value(&lines, "stop_left"), Some("0"));
}

/// What a file before the twenty-first version does not say: the
/// requests dropped for a client that hung up, and what a file before
/// the twenty-second does not say.
fn without_hung_up(status: &mut Status) {
    without_stop_left(status);
    if let Some(channel) = &mut status.shown.channel {
        channel.hung_up = None;
    }
}

/// A file of the twentieth version (1440 bytes, `SKYZST20`): this
/// version's fields up to the requests dropped, at the same places.
fn twentieth_file() -> Vec<u8> {
    let mut bytes = encode(&sample())[..1440].to_vec();
    bytes[..8].copy_from_slice(b"SKYZST20");
    bytes
}

/// A file of the twentieth version is still read, with the retires and
/// without the requests dropped for a client that hung up, whose key
/// `status` does not print for it; a twenty-first prints it, after
/// `control_malformed`. The value is the file's own, not a count kept
/// elsewhere: a file that says 0 prints 0.
///
/// Mutants: the field read from a file of the twentieth version; the
/// key printed for it; the field read from another place.
#[test]
fn a_file_of_the_twentieth_version_is_read_without_the_requests_dropped() {
    let read = decode(&twentieth_file()).expect("a status");
    let mut expected = sample();
    expected.version = 20;
    without_hung_up(&mut expected);
    assert_eq!(read, expected);
    let lines_of = |read: &Status| {
        report(
            Some(&located(DeviceState::Live, Whose::Ours)),
            Some(read),
            Noted::Nothing,
            &[7; 16],
            5,
        )
    };
    let lines = lines_of(&read);
    assert_eq!(value(&lines, "publish_retired"), Some("79"));
    assert_eq!(value(&lines, "control_malformed"), Some("72"));
    assert_eq!(value(&lines, "control_hung_up"), None);
    let twenty_first = decode(&twenty_first_file()).expect("a status");
    assert_eq!(twenty_first.version, 21);
    let lines = lines_of(&twenty_first);
    assert_eq!(value(&lines, "control_hung_up"), Some("82"));
    let at = |key: &str| lines.iter().position(|(k, _)| *k == key).expect(key);
    assert_eq!(at("control_hung_up"), at("control_malformed") + 1);
    let mut none = sample();
    if let Some(channel) = &mut none.shown.channel {
        channel.hung_up = Some(0);
    }
    let lines = lines_of(&decode(&encode(&none)).expect("a status"));
    assert_eq!(value(&lines, "control_hung_up"), Some("0"));
}

/// What a file before the twentieth version does not say: the retires
/// (M2.7b-2), and what a file before the twenty-first does not say.
fn without_retires(status: &mut Status) {
    without_hung_up(status);
    if let Some(publish) = status
        .shown
        .upload
        .as_mut()
        .and_then(|u| u.publish.as_mut())
    {
        publish.retires = None;
    }
}

/// What a file before the nineteenth version does not say: the whole
/// cuts lost (M2.4f), and what a file before the twentieth does not say.
fn without_whole_lost(status: &mut Status) {
    without_retires(status);
    if let Some(upload) = &mut status.shown.upload {
        upload.figures.lost_whole = None;
    }
}

/// A file of the nineteenth version (1416 bytes, `SKYZST19`): this
/// version's fields up to the retires, at the same places.
fn nineteenth_file() -> Vec<u8> {
    let mut bytes = encode(&sample())[..1416].to_vec();
    bytes[..8].copy_from_slice(b"SKYZST19");
    bytes
}

/// A file of the nineteenth version is still read, with the whole cuts
/// lost and without the retires (M2.7b-2), whose keys `status` does not
/// print for it; a twentieth prints them, after the last publish's.
#[test]
fn a_file_of_the_nineteenth_version_is_read_without_the_retires() {
    let read = decode(&nineteenth_file()).expect("a status");
    let mut expected = sample();
    expected.version = 19;
    without_retires(&mut expected);
    assert_eq!(read, expected);
    let lines_of = |read: &Status| {
        report(
            Some(&located(DeviceState::Live, Whose::Ours)),
            Some(read),
            Noted::Nothing,
            &[7; 16],
            5,
        )
    };
    let lines = lines_of(&read);
    assert_eq!(value(&lines, "upload_cuts_lost_whole"), Some("78"));
    for key in [
        "publish_retired",
        "publish_retire_gone",
        "publish_retire_other",
    ] {
        assert_eq!(value(&lines, key), None, "{key}");
    }
    let twentieth = decode(&encode(&sample())).expect("a status");
    let lines = lines_of(&twentieth);
    assert_eq!(value(&lines, "publish_retired"), Some("79"));
    assert_eq!(value(&lines, "publish_retire_gone"), Some("80"));
    assert_eq!(value(&lines, "publish_retire_other"), Some("81"));
    let at = |key: &str| lines.iter().position(|(k, _)| *k == key).expect(key);
    assert_eq!(at("publish_retired"), at("publish_last_group") + 1);
}

/// What a file before the eighteenth version does not say: the cuts not
/// offered, the publishes and the channel (M2.5-2), and what a file
/// before the nineteenth does not say.
fn without_publishes(status: &mut Status) {
    without_whole_lost(status);
    if let Some(upload) = &mut status.shown.upload {
        upload.figures.not_offered = None;
        upload.publish = None;
    }
    status.shown.channel = None;
}

/// A file of the eighteenth version (1408 bytes, `SKYZST18`): this
/// version's fields up to the whole cuts lost, at the same places.
fn eighteenth_file() -> Vec<u8> {
    let mut bytes = encode(&sample())[..1408].to_vec();
    bytes[..8].copy_from_slice(b"SKYZST18");
    bytes
}

/// A file of the eighteenth version is still read, with the publishes
/// and the channel and without the whole cuts lost (M2.4f), whose key
/// `status` does not print for it.
#[test]
fn a_file_of_the_eighteenth_version_is_read_without_the_whole_cuts_lost() {
    let read = decode(&eighteenth_file()).expect("a status");
    let mut expected = sample();
    expected.version = 18;
    without_whole_lost(&mut expected);
    assert_eq!(read, expected);
    let lines = report(
        Some(&located(DeviceState::Live, Whose::Ours)),
        Some(&read),
        Noted::Nothing,
        &[7; 16],
        5,
    );
    assert_eq!(value(&lines, "upload_cuts_lost"), Some("59"));
    assert_eq!(value(&lines, "publish_accepted"), Some("65"));
    assert_eq!(value(&lines, "control_malformed"), Some("72"));
    assert_eq!(value(&lines, "upload_cuts_lost_whole"), None);
}

/// The whole cuts lost are printed from a nineteenth file, after the
/// cuts not offered, zero where none was; and the uploader that waits
/// after one says so, with the wait (M2.4f).
#[test]
fn status_prints_the_whole_cuts_lost_and_the_wait_after_one() {
    let lines_of = |status: &Status| {
        let read = decode(&encode(status)).expect("a status");
        report(
            Some(&located(DeviceState::Live, Whose::Ours)),
            Some(&read),
            Noted::Nothing,
            &[7; 16],
            5,
        )
    };
    let lines = lines_of(&sample());
    assert_eq!(value(&lines, "upload_cuts_lost_whole"), Some("78"));
    let at = |key: &str| lines.iter().position(|(k, _)| *k == key).expect(key);
    assert!(at("upload_not_offered") < at("upload_cuts_lost_whole"));
    assert!(at("upload_cuts_lost_whole") < at("publish_accepted"));

    let mut waiting = sample();
    let mut upload = UploadShown {
        state: UploadStateShown::WholeLost,
        wait_ms: 120_000,
        why: Text::new("whole cut 3 went before its commit: abandoned at the bound"),
        ..UploadShown::default()
    };
    upload.figures.lost_whole = Some(0);
    waiting.shown.upload = Some(upload);
    let lines = lines_of(&waiting);
    assert_eq!(value(&lines, "upload_state"), Some("whole_lost"));
    assert_eq!(value(&lines, "upload_wait_ms"), Some("120000"));
    assert_eq!(value(&lines, "upload_cuts_lost_whole"), Some("0"));
    assert_eq!(
        value(&lines, "upload"),
        Some(
            "whole cut 3 went before its commit: abandoned at the bound: no whole cut can be \
             uploaded now, next whole cut after a wait of 120 s"
        )
    );
    assert_eq!(UploadStateShown::of(10), UploadStateShown::WholeLost);
    assert_eq!(UploadStateShown::WholeLost.code(), 10);
    assert_eq!(UploadStateShown::of(14), UploadStateShown::Unsaid);
}

/// The uploader's two states of the encryption (M4.5f, version 32): a
/// superblock refused at the start's step 8, and refs refused by
/// `refs.mark` (f4), each with its code, its word and its sentence.
#[test]
fn status_prints_a_refused_superblock_and_refused_refs() {
    for (state, code, word, sentence) in [
        (
            UploadStateShown::SbRefused,
            12,
            "sb_refused",
            "superblock refused: sb/0 is older than sb.copy; nothing is uploaded by this \
             instance, and the pool is still served",
        ),
        (
            UploadStateShown::RefsRefused,
            13,
            "refs_refused",
            "refs refused: sb/0 is older than sb.copy; nothing is uploaded until skyzfsd \
             accept-refs",
        ),
    ] {
        let mut status = sample();
        status.shown.upload = Some(UploadShown {
            state,
            why: Text::new("sb/0 is older than sb.copy"),
            ..UploadShown::default()
        });
        let lines = report(
            Some(&located(DeviceState::Live, Whose::Ours)),
            Some(&status),
            Noted::Nothing,
            &[7; 16],
            5,
        );
        assert_eq!(value(&lines, "upload_state"), Some(word));
        assert_eq!(value(&lines, "upload"), Some(sentence));
        assert_eq!(UploadStateShown::of(code), state);
        assert_eq!(state.code(), code);
        let read = decode(&encode(&status)).expect("read");
        assert_eq!(read.shown.upload.map(|u| u.state), Some(state));
    }
}

/// A file of the seventeenth version (1032 bytes, `SKYZST17`): this
/// version's fields up to the publishes, at the same places.
fn seventeenth_file() -> Vec<u8> {
    let mut bytes = encode(&sample())[..1032].to_vec();
    bytes[..8].copy_from_slice(b"SKYZST17");
    bytes
}

/// A file of the seventeenth version is still read, with the image's
/// holes and without the cuts not offered, the publishes or the channel
/// (M2.5-2), whose keys `status` does not print for it.
#[test]
fn a_file_of_the_seventeenth_version_is_read_without_the_publishes() {
    let read = decode(&seventeenth_file()).expect("a status");
    let mut expected = sample();
    expected.version = 17;
    without_publishes(&mut expected);
    assert_eq!(read, expected);
    let lines = report(
        Some(&located(DeviceState::Live, Whose::Ours)),
        Some(&read),
        Noted::Nothing,
        &[7; 16],
        5,
    );
    assert_eq!(value(&lines, "upload_zero_blocks"), Some("62"));
    assert_eq!(value(&lines, "cut_hole_chunks"), Some("63"));
    assert!(!lines.iter().any(|(key, _)| key.starts_with("publish")
        || key.starts_with("control")
        || *key == "upload_not_offered"));
}

/// The publishes and the channel are printed from an eighteenth file:
/// every key, whether or not the daemon uploads or has a channel; a
/// name not set is printed as `none`, and a state this version does
/// not know as unsaid.
#[test]
fn status_prints_the_publishes_and_the_channel() {
    let lines_of = |status: &Status| {
        let read = decode(&encode(status)).expect("a status");
        report(
            Some(&located(DeviceState::Live, Whose::Ours)),
            Some(&read),
            Noted::Nothing,
            &[7; 16],
            5,
        )
    };
    let lines = lines_of(&sample());
    for (key, value_) in [
        ("upload_not_offered", "64"),
        ("publish_accepted", "65"),
        ("publish_published", "66"),
        ("publish_found", "67"),
        ("publish_refused", "68"),
        ("publish_expired", "69"),
        ("publish_withdrawn", "73"),
        ("publish_pending", "74"),
        ("publish_oldest", "snap-old"),
        ("publish_oldest_ms", "75"),
        ("publish_last", "snap-last"),
        ("publish_last_cut", "76"),
        ("publish_last_group", "77"),
        ("control", "no_upload"),
        ("control_answered", "70"),
        ("control_peer", "71"),
        ("control_malformed", "72"),
        ("control_hung_up", "82"),
    ] {
        assert_eq!(value(&lines, key), Some(value_), "{key}");
    }
    // The publishes after the uploader's other keys, the channel after
    // them.
    let at = |key: &str| lines.iter().position(|(k, _)| *k == key).expect(key);
    assert!(at("upload_last_error") < at("publish_accepted"));
    assert!(at("publish_last_group") < at("control"));
    // A daemon that does not upload and has no channel: zeros, every key.
    let mut quiet = sample();
    quiet.shown.upload = Some(UploadShown::default());
    quiet.shown.channel = None;
    let lines = lines_of(&quiet);
    for (key, value_) in [
        ("upload_not_offered", "0"),
        ("publish_pending", "0"),
        ("publish_oldest", "none"),
        ("publish_last", "none"),
        ("control", "none"),
        ("control_answered", "0"),
    ] {
        assert_eq!(value(&lines, key), Some(value_), "{key}");
    }
    for (state, said) in [
        (ChannelStateShown::Uploads, "uploads"),
        (ChannelStateShown::NoUpload, "no_upload"),
        (ChannelStateShown::Failed, "failed"),
    ] {
        let mut status = sample();
        status.shown.channel = Some(ChannelShown {
            state,
            ..ChannelShown::default()
        });
        assert_eq!(value(&lines_of(&status), "control"), Some(said));
    }
    let mut bytes = encode(&sample());
    bytes[1376..1384].copy_from_slice(&9u64.to_le_bytes());
    let read = decode(&bytes).expect("a status");
    assert_eq!(
        read.shown.channel.map(|c| c.state),
        Some(ChannelStateShown::Unsaid)
    );
}

/// The channel's post is kept by the store's and by the uploader's, and
/// a change of it alone is written.
#[test]
fn the_channels_post_is_kept_and_written_on_its_own() {
    let board = Board::new();
    let channel = ChannelShown {
        state: ChannelStateShown::Uploads,
        answered: 1,
        peer: 0,
        malformed: 0,
        hung_up: Some(0),
    };
    board.post_channel(channel);
    board.post_store(StoreShown::default());
    board.post_upload(sample_upload());
    assert_eq!(board.lock().store.channel, Some(channel));
    let (written, wrote) = mpsc::channel();
    let board = Arc::new(board);
    let publisher = std::thread::spawn({
        let board = board.clone();
        move || {
            board.publish_with_store(Pace::new(1), |_, shown, _| {
                let _ = written.send(shown.channel);
                Ok(())
            })
        }
    });
    let wait = Duration::from_secs(20);
    assert_eq!(wrote.recv_timeout(wait), Ok(Some(channel)));
    let more = ChannelShown {
        answered: 2,
        ..channel
    };
    board.post_channel(more);
    assert_eq!(wrote.recv_timeout(wait), Ok(Some(more)));
    board.stop();
    publisher.join().expect("the publisher");
}

/// What a file before the seventeenth version does not say: the image's
/// holes and the blocks uploaded as zeros (M2.4e).
fn without_holes(status: &mut Status) {
    without_publishes(status);
    if let Some(held) = &mut status.shown.held {
        held.holes = None;
    }
    if let Some(upload) = &mut status.shown.upload {
        upload.figures.zero_blocks = None;
    }
}

/// A file of the sixteenth version (1008 bytes, `SKYZST16`): this
/// version's fields up to the image's holes, at the same places.
fn sixteenth_file() -> Vec<u8> {
    let mut bytes = encode(&sample())[..1008].to_vec();
    bytes[..8].copy_from_slice(b"SKYZST16");
    bytes
}

/// A file of the sixteenth version is still read, with the header's
/// sync and without the image's holes or the blocks uploaded as zeros
/// (M2.4e), whose keys `status` does not print for it.
#[test]
fn a_file_of_the_sixteenth_version_is_read_without_the_holes() {
    let read = decode(&sixteenth_file()).expect("a status");
    let mut expected = sample();
    expected.version = 16;
    without_holes(&mut expected);
    assert_eq!(read, expected);
    let lines = report(
        Some(&located(DeviceState::Live, Whose::Ours)),
        Some(&read),
        Noted::Nothing,
        &[7; 16],
        5,
    );
    assert_eq!(value(&lines, "intent_header_sync_max_ns"), Some("49"));
    assert_eq!(value(&lines, "upload_errors"), Some("61"));
    for key in ["cut_holes", "cut_hole_chunks", "upload_zero_blocks"] {
        assert_eq!(value(&lines, key), None, "{key}");
    }
}

/// A file of the fifteenth version (976 bytes, `SKYZST15`): this
/// version's fields up to the header's sync, at the same places.
fn fifteenth_file() -> Vec<u8> {
    let mut bytes = encode(&sample())[..976].to_vec();
    bytes[..8].copy_from_slice(b"SKYZST15");
    bytes
}

/// A file of the fifteenth version is still read, with the uploader and
/// the cuts replaced and without the header's sync (M2.4d), whose keys
/// `status` does not print for it.
#[test]
fn a_file_of_the_fifteenth_version_is_read_without_the_header_sync() {
    let read = decode(&fifteenth_file()).expect("a status");
    let mut expected = sample();
    expected.version = 15;
    if let Some(intent) = &mut expected.shown.intent {
        intent.header = None;
    }
    without_holes(&mut expected);
    assert_eq!(read, expected);
    let lines = report(
        Some(&located(DeviceState::Live, Whose::Ours)),
        Some(&read),
        Noted::Nothing,
        &[7; 16],
        5,
    );
    assert_eq!(value(&lines, "cuts_replaced"), Some("46"));
    assert_eq!(value(&lines, "intent_waits"), Some("41"));
    assert!(!lines
        .iter()
        .any(|(key, _)| key.starts_with("intent_header")));
}

/// The flag at 976 reads on only where it is 1: any other value is off,
/// as the table says (S04 of #120's review).
#[test]
fn the_header_sync_flag_is_on_only_at_one() {
    for (word, on) in [(0u64, false), (1, true), (2, false), (u64::MAX, false)] {
        let mut bytes = encode(&sample()).to_vec();
        bytes[976..984].copy_from_slice(&word.to_le_bytes());
        let read = decode(&bytes).expect("a status");
        let header = read
            .shown
            .intent
            .and_then(|intent| intent.header)
            .expect("the header's sync");
        assert_eq!(header.on, on, "{word}");
    }
}

/// The uploader is printed from a fifteenth file, every key whether or
/// not the daemon uploads, with its state in words as the lead's
/// decisions on M2.4c give them; an empty text is printed as `none`, and
/// a code this version does not know as unsaid.
#[test]
fn status_prints_the_uploader() {
    let lines_of = |upload: UploadShown| {
        let mut status = sample();
        status.shown.upload = Some(upload);
        let read = decode(&encode(&status)).expect("a status");
        report(
            Some(&located(DeviceState::Live, Whose::Ours)),
            Some(&read),
            Noted::Nothing,
            &[7; 16],
            5,
        )
    };
    let lines = lines_of(sample_upload());
    for (key, said) in [
        ("upload", "committing cut 42"),
        ("upload_state", "committing"),
        ("upload_cut", "42"),
        ("upload_wait_ms", "43"),
        ("upload_why", "the why"),
        ("lease", "held"),
        ("lease_holder", "node-a"),
        ("lease_epoch", "44"),
        ("lease_expires_unix_ms", "45"),
        ("uploaded", "50"),
        ("uploaded_whole", "51"),
        ("upload_blocks", "52"),
        ("upload_found_committed", "53"),
        ("upload_committed_gone", "54"),
        ("upload_committed_named", "55"),
        ("upload_committed_kept", "56"),
        ("upload_mismatches", "57"),
        ("upload_abandoned_at_mismatch", "58"),
        ("upload_cuts_lost", "59"),
        ("upload_given_up", "60"),
        ("upload_errors", "61"),
        ("upload_zero_blocks", "62"),
        ("upload_checked", "not_the_base"),
        ("upload_rule", "whole"),
        ("upload_last_error", "object storage: gone"),
    ] {
        assert_eq!(value(&lines, key), Some(said), "{key}");
    }
    let off = lines_of(UploadShown::default());
    assert_eq!(
        value(&off, "upload"),
        Some("off: this daemon does not upload")
    );
    assert_eq!(value(&off, "upload_state"), Some("off"));
    assert_eq!(value(&off, "lease"), Some("none"));
    assert_eq!(value(&off, "lease_holder"), Some("none"));
    assert_eq!(value(&off, "upload_last_error"), Some("none"));
    assert_eq!(value(&off, "uploaded"), Some("0"));
    for (upload, said) in [
        (
            UploadShown {
                state: UploadStateShown::NoLease,
                why: Text::new("held by node-b at epoch 3"),
                ..UploadShown::default()
            },
            "no lease: held by node-b at epoch 3",
        ),
        (
            UploadShown {
                state: UploadStateShown::LeaseLost,
                lease: LeaseShown::Lost,
                holder: Text::new("node-b"),
                epoch: 4,
                ..UploadShown::default()
            },
            "lease lost to node-b at epoch 4",
        ),
        (
            UploadShown {
                state: UploadStateShown::LeaseLost,
                lease: LeaseShown::Lost,
                epoch: 5,
                ..UploadShown::default()
            },
            "lease lost at epoch 5",
        ),
        (
            UploadShown {
                state: UploadStateShown::Backoff,
                why: Text::new("commit of cut 3 refused: conflict"),
                wait_ms: 4000,
                ..UploadShown::default()
            },
            "commit of cut 3 refused: conflict, retry in 4 s",
        ),
        (
            UploadShown {
                state: UploadStateShown::Checking,
                ..UploadShown::default()
            },
            "checking",
        ),
        (
            UploadShown {
                state: UploadStateShown::Stopped,
                ..UploadShown::default()
            },
            "stopped, with no reason given (a daemon from before M3.2), and nothing more is \
             uploaded by this instance",
        ),
        (
            UploadShown {
                state: UploadStateShown::Stopped,
                why: Text::new("cut 4: the base not recorded: the store is no longer served"),
                ..UploadShown::default()
            },
            "stopped: cut 4: the base not recorded: the store is no longer served, and nothing \
             more is uploaded by this instance",
        ),
    ] {
        assert_eq!(value(&lines_of(upload), "upload"), Some(said));
    }
    let mut bytes = encode(&sample());
    for at in [424, 448, 568, 576] {
        bytes[at..at + 8].copy_from_slice(&99u64.to_le_bytes());
    }
    let read = decode(&bytes)
        .expect("a status")
        .shown
        .upload
        .expect("upload");
    assert_eq!(read.state, UploadStateShown::Unsaid);
    assert_eq!(read.lease, LeaseShown::Unsaid);
    assert_eq!(read.checked, CheckedShown::Unsaid);
    assert_eq!(read.rule, RuleShown::Unsaid);
    assert_eq!(read.said(), "unsaid");
}

/// A text is cut to 128 bytes at a character's boundary, and a line's
/// end or any other control character in it is a space, so that
/// `status` prints it on its line.
#[test]
fn a_text_is_cut_at_a_character_and_kept_on_one_line() {
    // 127 bytes, then a character of two: it does not fit whole.
    let long = format!("{}é", "a".repeat(127));
    let text = Text::new(&long);
    assert_eq!(text.said(), "a".repeat(127));
    let exact = "b".repeat(128);
    assert_eq!(Text::new(&exact).said(), exact);
    assert_eq!(
        Text::new("one\ntwo\tthree\0four").said(),
        "one two three four"
    );
    assert_eq!(Text::new("").said(), "");
    assert_eq!(Text::of(&[0xff; 128]).said(), "\u{fffd}".repeat(128));
}

/// Each check's finding keeps its code in the file and its word in
/// `status`, `row_v1` (code 6, F1's N3) among them, with no new version:
/// a reader that does not know a code reads it as not said.
#[test]
fn each_finding_of_the_check_keeps_its_code_and_its_word() {
    for (checked, code, word) in [
        (CheckedShown::Unchecked, 0u64, "unchecked"),
        (CheckedShown::Matched, 1, "matched"),
        (CheckedShown::NoRow, 2, "no_row"),
        (CheckedShown::NotTheBase, 3, "not_the_base"),
        (CheckedShown::HeadMoved, 4, "head_moved"),
        (CheckedShown::Unreadable, 5, "unreadable"),
        (CheckedShown::RowV1, 6, "row_v1"),
    ] {
        let mut status = sample();
        status.shown.upload = Some(UploadShown {
            checked,
            ..sample_upload()
        });
        let bytes = encode(&status);
        assert_eq!(&bytes[568..576], &code.to_le_bytes(), "{word}");
        let read = decode(&bytes).expect("a status");
        let upload = read.shown.upload.as_ref().expect("upload");
        assert_eq!(upload.checked, checked, "{word}");
        assert_eq!(upload.checked.said(), word);
        let lines = report(
            Some(&located(DeviceState::Live, Whose::Ours)),
            Some(&read),
            Noted::Nothing,
            &[7; 16],
            5,
        );
        assert_eq!(value(&lines, "upload_checked"), Some(word));
    }
}

/// The uploader's thread posts its state apart from the queue's: a post
/// of the store keeps it, and a change of it alone is written.
#[test]
fn the_uploaders_post_is_kept_by_the_stores_and_written_on_its_own() {
    let board = Board::new();
    let upload = sample_upload();
    board.post_upload(upload);
    board.post_store(StoreShown::default());
    assert_eq!(board.lock().store.upload, Some(upload));
    let (written, wrote) = mpsc::channel();
    let board = Arc::new(board);
    let publisher = std::thread::spawn({
        let board = board.clone();
        move || {
            board.publish_with_store(Pace::new(1), |_, shown, _| {
                let _ = written.send(shown.upload);
                Ok(())
            })
        }
    });
    let wait = Duration::from_secs(20);
    assert_eq!(wrote.recv_timeout(wait), Ok(Some(upload)));
    let idle = UploadShown {
        state: UploadStateShown::Idle,
        ..upload
    };
    board.post_upload(idle);
    assert_eq!(wrote.recv_timeout(wait), Ok(Some(idle)));
    board.stop();
    publisher.join().expect("the publisher");
}

/// The intent map is printed from a fourteenth file, every key whether
/// or not the store keeps one; a state this version does not know is
/// printed as unsaid.
#[test]
fn status_prints_the_intent_map() {
    let lines_of = |intent: IntentShown| {
        let mut status = sample();
        status.shown.intent = Some(intent);
        let read = decode(&encode(&status)).expect("a status");
        report(
            Some(&located(DeviceState::Live, Whose::Ours)),
            Some(&read),
            Noted::Nothing,
            &[7; 16],
            5,
        )
    };
    let lines = lines_of(sample().shown.intent.expect("intent"));
    for (key, said) in [
        ("intent_state", "taken_up"),
        ("intent_region_bytes", "34"),
        ("intent_regions", "35"),
        ("intent_named", "36"),
        ("intent_named_at_start", "37"),
        ("intent_syncs", "38"),
        ("intent_sync_ns", "39"),
        ("intent_sync_max_ns", "40"),
        ("intent_waits", "41"),
        ("intent_header_sync", "on"),
        ("intent_header_syncs", "47"),
        ("intent_header_sync_ns", "48"),
        ("intent_header_sync_max_ns", "49"),
    ] {
        assert_eq!(value(&lines, key), Some(said), "{key}");
    }
    let off = lines_of(IntentShown::default());
    assert_eq!(value(&off, "intent_state"), Some("off"));
    assert_eq!(value(&off, "intent_named"), Some("0"));
    assert_eq!(value(&off, "intent_header_sync"), Some("off"));
    assert_eq!(value(&off, "intent_header_syncs"), Some("0"));
    let begun = lines_of(IntentShown {
        state: CutStateShown::Begun,
        ..IntentShown::default()
    });
    assert_eq!(value(&begun, "intent_state"), Some("begun"));
    let mut bytes = encode(&sample());
    bytes[352..360].copy_from_slice(&7u64.to_le_bytes());
    let read = decode(&bytes).expect("a status");
    assert_eq!(
        read.shown.intent.map(|intent| intent.state),
        Some(CutStateShown::Unsaid)
    );
}

/// A file of the twelfth version (312 bytes, `SKYZST12`): this
/// version's fields up to the held cuts, at the same places.
fn twelfth_file() -> Vec<u8> {
    let mut bytes = encode(&sample())[..312].to_vec();
    bytes[..8].copy_from_slice(b"SKYZST12");
    bytes
}

/// A file of the twelfth version is still read, without the held cuts,
/// whose keys `status` does not print for it.
#[test]
fn a_file_of_the_twelfth_version_is_read_without_held_cuts() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join(STATUS);
    fs::write(&path, twelfth_file()).expect("write");
    let read = read(&path).expect("read").expect("a status");
    let mut expected = sample();
    expected.version = 12;
    expected.shown.upload = None;
    expected.shown.channel = None;
    expected.shown.held = None;
    expected.shown.intent = None;
    expected.shown.cache = None;
    expected.shown.discards = None;
    expected.shown.encryption = None;
    expected.shown.imports = None;
    expected.counters.stop_left = 0;
    expected.counters.in_flight_max = 0;
    assert_eq!(read, expected);
    let lines = report(
        Some(&located(DeviceState::Live, Whose::Ours)),
        Some(&read),
        Noted::Nothing,
        &[7; 16],
        5,
    );
    assert_eq!(value(&lines, "cut_opens"), Some("itself"));
    assert!(!lines.iter().any(|(key, _)| key.starts_with("cuts_held")
        || key.starts_with("cut_state")
        || key.starts_with("cut_copied")));
}

/// The held cuts are printed from a thirteenth file, every key whether
/// or not the store holds cuts; a state this version does not know is
/// printed as unsaid.
#[test]
fn status_prints_the_held_cuts() {
    let lines_of = |held: HeldShown| {
        let mut status = sample();
        status.shown.held = Some(held);
        let read = decode(&encode(&status)).expect("a status");
        report(
            Some(&located(DeviceState::Live, Whose::Ours)),
            Some(&read),
            Noted::Nothing,
            &[7; 16],
            5,
        )
    };
    let lines = lines_of(sample().shown.held.expect("held"));
    for (key, said) in [
        ("cut_state", "taken_up"),
        ("cuts_held", "2"),
        ("cut_copied_bytes", "31"),
        ("cut_bound_bytes", "32"),
        ("cuts_abandoned", "33"),
        ("cuts_replaced", "46"),
        ("cut_holes", "held"),
        ("cut_hole_chunks", "63"),
    ] {
        assert_eq!(value(&lines, key), Some(said), "{key}");
    }
    // A daemon that holds no cut says 0 replaced; a file before the
    // fifteenth version does not say it, and the key is not printed.
    let off = lines_of(HeldShown {
        replaced: Some(0),
        ..HeldShown::default()
    });
    assert_eq!(value(&off, "cut_state"), Some("off"));
    assert_eq!(value(&off, "cuts_held"), Some("0"));
    assert_eq!(value(&off, "cuts_replaced"), Some("0"));
    // A daemon that holds no cut, or whose state has no hole set, says
    // so with no chunk (M2.4e).
    assert_eq!(value(&off, "cut_holes"), Some("none"));
    assert_eq!(value(&off, "cut_hole_chunks"), Some("0"));
    let dropped = lines_of(HeldShown {
        holes: Some(HolesShown {
            state: CutHolesShown::Dropped,
            chunks: 9,
        }),
        ..HeldShown::default()
    });
    assert_eq!(value(&dropped, "cut_holes"), Some("dropped"));
    assert_eq!(value(&dropped, "cut_hole_chunks"), Some("9"));
    let older = report(
        Some(&located(DeviceState::Live, Whose::Ours)),
        Some(&decode(&fourteenth_file()).expect("a status")),
        Noted::Nothing,
        &[7; 16],
        5,
    );
    assert_eq!(value(&older, "cuts_abandoned"), Some("33"));
    assert_eq!(value(&older, "cuts_replaced"), None);
    assert_eq!(value(&older, "cut_holes"), None);
    let begun = lines_of(HeldShown {
        state: CutStateShown::Begun,
        ..HeldShown::default()
    });
    assert_eq!(value(&begun, "cut_state"), Some("begun"));
    let mut bytes = encode(&sample());
    bytes[312..320].copy_from_slice(&7u64.to_le_bytes());
    let read = decode(&bytes).expect("a status");
    assert_eq!(
        read.shown.held.map(|held| held.state),
        Some(CutStateShown::Unsaid)
    );
    let mut bytes = encode(&sample());
    bytes[1008..1016].copy_from_slice(&3u64.to_le_bytes());
    let read = decode(&bytes).expect("a status");
    assert_eq!(
        read.shown.held.and_then(|held| held.holes).map(|h| h.state),
        Some(CutHolesShown::Unsaid)
    );
}

/// A file of the eleventh version is still read: everything from its
/// own places, with the count and the newest cut's group, nothing of
/// the time to the taking, and nothing of whether the newest cut opens
/// as itself, which `status` does not print for it.
#[test]
fn a_file_of_the_eleventh_version_is_read_without_whether_the_cut_opens_as_itself() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join(STATUS);
    fs::write(&path, eleventh_file()).expect("write");
    let read = read(&path).expect("read").expect("a status");
    let mut expected = sample();
    expected.version = 11;
    expected.shown.upload = None;
    expected.shown.channel = None;
    expected.shown.held = None;
    expected.shown.intent = None;
    expected.shown.cache = None;
    expected.shown.discards = None;
    expected.shown.encryption = None;
    expected.shown.imports = None;
    expected.counters.stop_left = 0;
    expected.counters.in_flight_max = 0;
    if let Some(CutsShown {
        newest: Some(cut), ..
    }) = expected.shown.cuts.as_mut()
    {
        cut.itself = false;
    }
    assert_eq!(read, expected);
    let lines = report(
        Some(&located(DeviceState::Live, Whose::Ours)),
        Some(&read),
        Noted::Nothing,
        &[7; 16],
        5,
    );
    assert_eq!(value(&lines, "cuts"), Some("29"));
    assert_eq!(value(&lines, "cut_group"), Some("30"));
    assert_eq!(value(&lines, "cut_opens"), None);
    assert_eq!(value(&lines, "io_threads"), Some("20"));
    assert_eq!(value(&lines, "commands_failed"), Some("27"));
    assert!(!lines.iter().any(|(key, _)| key.starts_with("pump_taken_")));
    assert!(!has_log_store_keys(&lines));
}

/// How write-zeroes are applied is shown only where the file says it: a
/// value this version does not know (3 was the log store's) shows no
/// key.
#[test]
fn the_report_shows_how_write_zeroes_are_applied_only_where_the_file_says() {
    let mut status = sample();
    for (code, shown) in [
        (0, true),
        (1, true),
        (2, true),
        (3, false),
        (4, true),
        (5, false),
    ] {
        status.shown.zeroes = ZeroesShown::of(code);
        let bytes = encode(&status);
        assert_eq!(u64_at(&bytes, 136), if shown { code } else { u64::MAX });
        let lines = report(
            Some(&located(DeviceState::Live, Whose::Ours)),
            Some(&status),
            Noted::Nothing,
            &[7; 16],
            5,
        );
        assert_eq!(value(&lines, "zeroes_applied").is_some(), shown, "{code}");
    }
}

/// The result of the last failed command is shown only once one has
/// failed; the two counts are shown whenever the file holds them.
#[test]
fn the_report_shows_the_last_command_failure_only_after_one() {
    let mut status = sample();
    let lines = report(
        Some(&located(DeviceState::Live, Whose::Ours)),
        Some(&status),
        Noted::Nothing,
        &[7; 16],
        5,
    );
    assert_eq!(value(&lines, "commands_aborted"), Some("26"));
    assert_eq!(value(&lines, "commands_failed"), Some("27"));
    assert_eq!(value(&lines, "last_command_failure"), Some("-28"));
    status.counters.commands_failed = 0;
    status.counters.last_command_failure = 0;
    let lines = report(
        Some(&located(DeviceState::Live, Whose::Ours)),
        Some(&status),
        Noted::Nothing,
        &[7; 16],
        5,
    );
    assert_eq!(value(&lines, "commands_failed"), Some("0"));
    assert_eq!(value(&lines, "last_command_failure"), None);
}

/// A status with a queue of no threads (a test build that does the I/O
/// on the caller's thread) shows no `io_` key.
#[test]
fn the_report_shows_the_io_queue_only_where_there_are_threads() {
    let mut status = sample();
    status.shown.io_queue = Some(IoQueue::default());
    let lines = report(
        Some(&located(DeviceState::Live, Whose::Ours)),
        Some(&status),
        Noted::Nothing,
        &[7; 16],
        5,
    );
    assert!(lines.iter().all(|(key, _)| !key.starts_with("io_")));
}

/// A change of the store's state alone (a new cut) is written as a
/// change of the counters is: within the interval, with no other post.
#[test]
fn a_change_of_the_store_alone_is_written() {
    let board = Arc::new(Board::new());
    let (wrote, written) = mpsc::channel::<StoreShown>();
    let publisher = std::thread::spawn({
        let board = board.clone();
        move || {
            board.publish_with_store(Pace::new(20), |_, shown, _| {
                wrote.send(*shown).map_err(|_| io::Error::other("gone"))
            })
        }
    });
    let wait = Duration::from_secs(20);
    // The first write: nothing was posted yet.
    assert_eq!(written.recv_timeout(wait), Ok(StoreShown::default()));
    let cut = StoreShown {
        cuts: Some(CutsShown {
            count: 1,
            newest: Some(Cut {
                number: 1,
                group: 9,
                itself: false,
            }),
        }),
        ..StoreShown::default()
    };
    board.post_store(cut);
    assert_eq!(written.recv_timeout(wait), Ok(cut));
    // Posting the same state again writes nothing.
    board.post_store(cut);
    assert!(written.recv_timeout(Duration::from_millis(100)).is_err());
    board.stop();
    assert_eq!(publisher.join().expect("the publisher"), 0);
}

#[test]
fn the_file_is_replaced_whole_and_a_part_of_one_is_an_error() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join(STATUS);
    assert_eq!(read(&path).expect("read"), None);
    write(&path, &sample()).expect("write");
    assert_eq!(read(&path).expect("read"), Some(sample()));

    // The old file, held open, keeps its bytes: the new one is another
    // file under the same name.
    use std::io::Read;
    use std::os::unix::fs::MetadataExt;
    let inode = fs::metadata(&path).expect("there").ino();
    let mut held = fs::File::open(&path).expect("open");
    let mut next = sample();
    next.counters.reads = 99;
    write(&path, &next).expect("write");
    assert_ne!(fs::metadata(&path).expect("there").ino(), inode);
    let mut old = Vec::new();
    held.read_to_end(&mut old).expect("read");
    assert_eq!(decode(&old), Some(sample()));
    assert_eq!(read(&path).expect("read"), Some(next));
    assert_eq!(fs::read_dir(dir.path()).expect("list").count(), 1);

    let whole = encode(&sample());
    for len in 0..whole.len() {
        fs::write(&path, &whole[..len]).expect("write");
        assert!(read(&path).is_err(), "{len} bytes were read as a status");
    }
}

#[test]
fn the_uptime_is_read_in_milliseconds() {
    assert_eq!(parse_uptime("12345.67 54321.00\n"), Some(12_345_670));
    assert_eq!(parse_uptime("0.05 1.00"), Some(50));
    assert_eq!(parse_uptime("7 1"), Some(7000));
    assert_eq!(parse_uptime("7.1234"), Some(7123));
    for wrong in ["", "x", "1.x", "-1.0", "+1.0", ".5"] {
        assert_eq!(parse_uptime(wrong), None, "{wrong:?}");
    }
    if cfg!(target_os = "linux") {
        let (a, b) = (uptime_ms().expect("uptime"), uptime_ms().expect("uptime"));
        assert!(a > 0 && b >= a);
    }
}

/// Drive a pace with a clock of our own. `changes` are (time, reads);
/// between them and up to `end` the pace is asked every millisecond,
/// as the publishing thread would be woken. Returns the writes as
/// (time, reads).
fn drive(mutants: u32, changes: &[(u64, u64)], end: u64, fails_at: &[u64]) -> Vec<(u64, u64)> {
    let mut pace = Pace::new(100).with(mutants);
    let mut current = Counters::default();
    let mut writes = Vec::new();
    // The thread sleeps until a change or until the time it was told.
    let mut wake_at: Option<u64> = Some(0);
    for now in 0..=end {
        let changed = changes.iter().find(|(at, _)| *at == now);
        if let Some((_, reads)) = changed {
            current = counters(*reads, 0);
        }
        if changed.is_none() && wake_at != Some(now) {
            continue;
        }
        wake_at = None;
        match pace.due(&current, now) {
            Due::Never => {}
            Due::At(at) => wake_at = Some(at),
            Due::Now if fails_at.contains(&now) => {
                pace.failed(now);
                writes.push((now, u64::MAX));
                wake_at = Some(now + 1);
            }
            Due::Now => {
                pace.wrote(current, now);
                writes.push((now, current.reads));
                wake_at = Some(now + 1);
            }
        }
    }
    writes
}

fn converges(mutants: u32) -> Result<(), String> {
    // A burst: a change every 10 ms for 250 ms, then nothing.
    let changes: Vec<(u64, u64)> = (1..=25).map(|i| (i * 10, i)).collect();
    let writes = drive(mutants, &changes, 2000, &[]);
    let last = writes.last().ok_or("nothing was written")?;
    if last.1 != 25 {
        return Err(format!("the last change was never written: {writes:?}"));
    }
    if last.0 > 250 + 100 {
        return Err(format!("the last change was written at {}", last.0));
    }
    Ok(())
}

fn paced(mutants: u32) -> Result<(), String> {
    let changes: Vec<(u64, u64)> = (1..=25).map(|i| (i * 10, i)).collect();
    let writes = drive(mutants, &changes, 2000, &[]);
    for pair in writes.windows(2) {
        if pair[1].0 - pair[0].0 < 100 {
            return Err(format!("two writes within the interval: {pair:?}"));
        }
    }
    Ok(())
}

fn quiet(mutants: u32) -> Result<(), String> {
    let writes = drive(mutants, &[(10, 1)], 2000, &[]);
    // The first counters (all zero) at the start, and the one change.
    if writes != [(0, 0), (100, 1)] {
        return Err(format!("{writes:?}"));
    }
    Ok(())
}

fn a_failure_waits(mutants: u32) -> Result<(), String> {
    let writes = drive(mutants, &[(150, 1)], 2000, &[150, 151, 152]);
    if writes != [(0, 0), (150, u64::MAX), (250, 1)] {
        return Err(format!("{writes:?}"));
    }
    Ok(())
}

#[test]
fn the_pace_converges_is_quiet_and_keeps_its_interval() {
    for (name, rule, defect) in [
        (
            "converges",
            converges as fn(u32) -> Result<(), String>,
            Mutants::NEEDS_ANOTHER_CHANGE,
        ),
        ("paced", paced, Mutants::NO_INTERVAL),
        ("quiet", quiet, Mutants::REWRITES_UNCHANGED),
        ("a failure waits", a_failure_waits, Mutants::RETRIES_AT_ONCE),
    ] {
        assert_eq!(rule(0), Ok(()), "{name}");
        assert!(
            rule(defect).is_err(),
            "the defect against `{name}` is not noticed"
        );
    }
}

/// The publishing thread, for real: a burst, then an idle queue.
#[test]
fn after_a_burst_the_file_shows_the_last_change_with_no_further_request() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join(STATUS);
    let board = Arc::new(Board::new());
    let written = Arc::new(AtomicU64::new(0));
    let thread = {
        let (board, path, written) = (board.clone(), path.clone(), written.clone());
        std::thread::spawn(move || {
            board.publish(Pace::new(50), |counters, failures| {
                written.fetch_add(1, Ordering::SeqCst);
                let mut status = sample();
                status.counters = *counters;
                status.failures = failures;
                write(&path, &status)
            })
        })
    };
    for i in 1..=200 {
        board.post(counters(i, 200 - i));
        if i % 20 == 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    // The queue is idle now: held is 0 and nothing more is posted. The
    // bound is one interval and one write; the test allows a loaded
    // machine far more, and fails only if the change never comes.
    let shown = |path: &Path| read(path).ok().flatten().map(|s| s.counters);
    let start = Instant::now();
    while shown(&path) != Some(counters(200, 0)) {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "the last change was not written: {:?}",
            shown(&path)
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    // And then nothing is rewritten while nothing changes.
    let writes = written.load(Ordering::SeqCst);
    assert!(writes < 200, "paced: {writes} writes for 200 changes");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(written.load(Ordering::SeqCst), writes);
    // Posting the same counters wakes nothing.
    board.post(counters(200, 0));
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(written.load(Ordering::SeqCst), writes);

    board.stop();
    assert_eq!(thread.join().expect("the thread"), 0);
}

#[test]
fn a_write_that_blocks_or_fails_holds_no_post_and_the_last_counters_are_written_at_the_stop() {
    let board = Arc::new(Board::new());
    let (entered_tx, entered) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let (seen_tx, seen) = mpsc::channel();
    let thread = {
        let board = board.clone();
        std::thread::spawn(move || {
            let mut first = true;
            board.publish(Pace::new(10_000), move |counters, failures| {
                if first {
                    // The first write hangs, and then fails.
                    first = false;
                    let _ = entered_tx.send(());
                    let _ = released.recv();
                    return Err(io::Error::other("no space"));
                }
                let _ = seen_tx.send((*counters, failures));
                Ok(())
            })
        })
    };
    // The publishing thread is inside its write. Posts return at once.
    entered.recv().expect("the write began");
    let start = Instant::now();
    for i in 1..=1000 {
        board.post(counters(i, 0));
    }
    assert!(start.elapsed() < Duration::from_secs(5));
    // The stop writes the last counters though the interval (ten
    // seconds) is far from over, and the failure is counted.
    board.stop();
    release.send(()).expect("release");
    assert_eq!(thread.join().expect("the thread"), 1);
    assert_eq!(
        seen.try_iter().collect::<Vec<_>>(),
        [(counters(1000, 0), 1)]
    );
}

fn located(state: DeviceState, whose: Whose) -> Located {
    Located {
        number: 4,
        state,
        shape: Shape {
            size: 1 << 30,
            queues: 2,
            depth: 32,
            flags: 0,
        },
        whose,
    }
}

fn value<'a>(lines: &'a [(&'static str, String)], key: &str) -> Option<&'a str> {
    lines
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v.as_str())
}

#[test]
fn the_report_has_the_keys_the_rig_reads_and_says_whose_the_counters_are() {
    let status = sample();
    let lines = report(
        Some(&located(DeviceState::Live, Whose::Ours)),
        Some(&status),
        Noted::Nothing,
        &[7; 16],
        251,
    );
    let keys: Vec<&str> = lines.iter().map(|(k, _)| *k).collect();
    // The pump's times are between the cuts and the I/O threads, in the
    // order of `PUMP_KEYS`; the other keys are in this order.
    let at = keys.iter().position(|k| *k == "cut_opens").unwrap() + 1;
    assert_eq!(keys[at..at + PUMP_FIELDS], PUMP_KEYS);
    let keys: Vec<&str> = keys
        .into_iter()
        .filter(|k| !k.starts_with("pump_"))
        .collect();
    assert_eq!(
        keys,
        [
            "state",
            "device",
            "queues",
            "depth",
            "reads",
            "writes",
            "flushes",
            "discards",
            "write_zeroes",
            "refused",
            "held",
            "held_max",
            "put_bytes_segment",
            "put_bytes_node",
            "put_bytes_commit",
            "put_bytes_refs",
            "put_bytes_other",
            "committed_bytes_segment",
            "committed_bytes_node",
            "committed_bytes_commit",
            "committed_bytes_refs",
            "committed_bytes_other",
            "lost_resent_bytes",
            "lost_cut_bytes",
            "abandoned_bytes",
            "not_a_cut_lease_bytes",
            "not_a_cut_publish_bytes",
            "put_bytes_sdk_extra_cut",
            "put_bytes_sdk_extra_not_a_cut",
            "put_sdk_interceptor",
            "last_cut",
            "last_cut_bytes_segment",
            "last_cut_bytes_node",
            "last_cut_bytes_commit",
            "last_cut_bytes_refs",
            "last_cut_bytes_other",
            "commands_aborted",
            "commands_failed",
            "last_command_failure",
            "stop_forced",
            "stop_left",
            "first_write_copies",
            "status_write_failures",
            "age_ms",
            "status_version",
            "start_ms",
            "zeroes_applied",
            "cuts",
            "cut_group",
            "cut_opens",
            "io_threads",
            "io_in_flight",
            "io_waiting",
            "io_waited",
            "io_in_flight_max",
            "io_waiting_max",
            "cut_state",
            "cuts_held",
            "cut_copied_bytes",
            "cut_bound_bytes",
            "cuts_abandoned",
            "cuts_replaced",
            "cut_holes",
            "cut_hole_chunks",
            "discard_ops",
            "discard_blocks",
            "discard_start_whole",
            "cut_back_older",
            "cut_back_other",
            "cut_back_unseen",
            "cut_back_checkpoint",
            "intent_state",
            "intent_region_bytes",
            "intent_regions",
            "intent_named",
            "intent_named_at_start",
            "intent_syncs",
            "intent_sync_ns",
            "intent_sync_max_ns",
            "intent_waits",
            "intent_header_sync",
            "intent_header_syncs",
            "intent_header_sync_ns",
            "intent_header_sync_max_ns",
            // The upload (v15), after the intent map.
            "upload",
            "upload_state",
            "upload_cut",
            "upload_wait_ms",
            "upload_why",
            "lease",
            "lease_holder",
            "lease_epoch",
            "lease_expires_unix_ms",
            "uploaded",
            "uploaded_whole",
            "upload_blocks",
            "upload_found_committed",
            "upload_committed_gone",
            "upload_committed_named",
            "upload_committed_kept",
            "upload_mismatches",
            "upload_abandoned_at_mismatch",
            "upload_cuts_lost",
            "upload_given_up",
            "upload_errors",
            "upload_zero_blocks",
            "upload_discard_saved_blocks",
            "upload_discard_holes",
            "upload_checked",
            "upload_rule",
            "upload_last_error",
            "upload_not_offered",
            "upload_cuts_lost_whole",
            "upload_bases_advanced",
            "upload_eviction",
            "publish_accepted",
            "publish_published",
            "publish_found",
            "publish_refused",
            "publish_expired",
            "publish_withdrawn",
            "publish_pending",
            "publish_oldest",
            "publish_oldest_ms",
            "publish_last",
            "publish_last_cut",
            "publish_last_group",
            "publish_retired",
            "publish_retire_gone",
            "publish_retire_other",
            "sweep_sweeping",
            "sweeps",
            "sweeps_done",
            "sweeps_given_up",
            "sweeps_refused",
            "sweeps_failed",
            "sweeps_given_up_in_a_row",
            "sweep_deleted",
            "sweep_deleted_bytes",
            "sweep_longest_ms",
            "sweep_retired_since",
            "sweep_asked",
            "sweep_last_began_unix_ms",
            "sweep_last_why",
            "sweep_last_ended",
            "sweep_last_reference_ms",
            "sweep_last_mark_ms",
            "sweep_last_took_ms",
            "sweep_last_roots",
            "sweep_last_young",
            "sweep_last_gets",
            "sweep_last_deleted_manifest",
            "sweep_last_deleted_commit",
            "sweep_last_deleted_node",
            "sweep_last_deleted_seg",
            "sweep_last_deleted_bytes_manifest",
            "sweep_last_deleted_bytes_commit",
            "sweep_last_deleted_bytes_node",
            "sweep_last_deleted_bytes_seg",
            "sweep_last_given_up",
            "sweep_last_live_slice_bytes",
            "sweep_last_dead_slice_bytes",
            "sweep_last_segment_bytes",
            "sweep_last_unsized_segments",
            "sweep_last_stray",
            "control",
            "control_answered",
            "control_peer",
            "control_malformed",
            "control_hung_up",
            "cache_volume",
            "cache_bound",
            "cache_dirty_data_max",
            "cache_floor",
            "cache_under_floor",
            "cache_used_image",
            "cache_used_copies",
            "cache_used_state",
            "cache_evictable",
            "cache_overshoot",
            "cache_overshoot_max",
            "cache_past_bound",
            "cache_hold",
            "cache_writes_held",
            "cache_writes_held_max",
            "cache_held_oldest_ms",
            "cache_fs_free",
            "cache_reserve",
            "cache_present_blocks",
            "cache_slots_used",
            "cache_fetches",
            "cache_filled",
            "cache_reads_waited",
            "cache_reads_waiting",
            "cache_evicted",
            "cache_passes",
            "cache_scrub",
            "cache_passed",
            "cache_scrub_expired",
            "cache_hydrate",
            "cache_hydrate_hold",
            "cache_hydrate_rate",
            "cache_hydrated",
            "cache_hydrate_total",
            "cache_hydrate_fetched",
            "cache_hydrate_filled",
            "cache_enospc_passed",
            "cache_enospc_reads",
            "cache_enospc_channel_reads",
            "cache_held_longest_ms",
            "cache_fetching_bytes",
            "cache_fetching_bytes_max",
            "cache_since_cut",
            "encryption",
            "key_id",
            "put_bytes_crypto",
            "auth_failures_frame",
            "auth_failures_object",
            "auth_failures_superblock",
            "auth_failures_hash",
            "refs_seq_high",
            "refs_seq_mark",
            "refs_replay_refusals_seq",
            "refs_replay_refusals_body",
            "refs_replay_refusals_head",
            "refs_replay_refusals_rows",
            "refs_refused",
            "sb_generation",
            "sb_refused",
            "kdf_unlocked",
            "segment_id_reused",
            "refs_walk_missing",
            "accept_refs_refused",
            "pid",
            "counters"
        ]
    );
    assert!(!has_log_store_keys(&lines));
    assert_eq!(value(&lines, "io_threads"), Some("20"));
    assert_eq!(value(&lines, "io_waiting_max"), Some("25"));
    // The process to signal: only while the kernel shows a live server.
    assert_eq!(value(&lines, "pid"), Some("16909060"));
    assert_eq!(value(&lines, "state"), Some("serving"));
    assert_eq!(value(&lines, "device"), Some("/dev/ublkb4"));
    // The device's own values, not the file's.
    assert_eq!(value(&lines, "queues"), Some("2"));
    assert_eq!(value(&lines, "depth"), Some("32"));
    assert_eq!(value(&lines, "reads"), Some("2"));
    assert_eq!(value(&lines, "held"), Some("8"));
    assert_eq!(value(&lines, "age_ms"), Some("250"));
    assert_eq!(
        value(&lines, "counters"),
        Some("of the serving daemon, pid 16909060")
    );

    // No live server: the counters were left by a daemon that is gone.
    for (state, said) in [
        (DeviceState::Waiting, "waiting for a server"),
        (
            DeviceState::Dead,
            "dead: never started, or deleted and still held",
        ),
    ] {
        let lines = report(
            Some(&located(state, Whose::Ours)),
            Some(&status),
            Noted::Nothing,
            &[7; 16],
            251,
        );
        assert_eq!(value(&lines, "state"), Some(said));
        assert_eq!(value(&lines, "pid"), None);
        assert_eq!(
            value(&lines, "counters"),
            Some("left by a daemon that is gone, pid 16909060")
        );
    }
}

#[test]
fn the_report_shows_no_device_that_is_not_this_volumes_and_no_counters_of_another_boot() {
    let status = sample();
    let lines = report(None, None, Noted::Nothing, &[7; 16], 0);
    assert_eq!(lines, [("state", "detached".to_string())]);

    // Detached, with the file a daemon left: its counters, marked.
    let lines = report(None, Some(&status), Noted::Nothing, &[7; 16], 251);
    assert_eq!(value(&lines, "state"), Some("detached"));
    assert_eq!(value(&lines, "device"), None);
    assert_eq!(value(&lines, "queues"), Some("4370"));
    assert!(value(&lines, "counters").is_some_and(|c| c.starts_with("left by")));

    // A file of another boot says nothing about this one.
    let lines = report(None, Some(&status), Noted::Nothing, &[8; 16], 251);
    assert_eq!(lines, [("state", "detached".to_string())]);

    for (whose, begins) in [
        (Whose::Anothers, "detached: device 4"),
        (Whose::Unsure, "unknown: device 4"),
    ] {
        let lines = report(
            Some(&located(DeviceState::Live, whose)),
            Some(&status),
            Noted::Nothing,
            &[7; 16],
            251,
        );
        assert!(value(&lines, "state").is_some_and(|s| s.starts_with(begins)));
        assert_eq!(value(&lines, "device"), None, "not shown as this volume's");
        assert!(value(&lines, "counters").is_some_and(|c| c.starts_with("left by")));
    }
}

#[test]
fn the_report_shows_a_failure_of_this_boot_and_what_it_needs() {
    let stored = |held: bool| StoredFailure {
        boot: [7; 16],
        failure: Failure {
            held: held.into(),
            reason: Reason::LogFailed,
            identity: [3; 16],
        },
        written_ms: 1000,
    };
    let dead = located(DeviceState::Dead, Whose::Ours);
    for (found, noted, state) in [
        (
            Some(&dead),
            Noted::Whole(stored(true)),
            "failed, held by a client: not served again in this boot",
        ),
        (
            None,
            Noted::Whole(stored(false)),
            "failed: needs --acknowledge-failure",
        ),
        (
            None,
            Noted::Unreadable,
            "failed, held by a client: not served again in this boot",
        ),
    ] {
        let lines = report(found, None, noted, &[7; 16], 1250);
        assert_eq!(value(&lines, "state"), Some(state));
        assert_eq!(value(&lines, "device").is_some(), found.is_some());
        if noted == Noted::Unreadable {
            assert_eq!(
                value(&lines, "failure"),
                Some("the failure note cannot be read")
            );
            assert_eq!(value(&lines, "failure_held"), None);
            continue;
        }
        let held = matches!(noted, Noted::Whole(s) if s.failure.held == Held::Yes);
        assert_eq!(value(&lines, "failure"), Some("the log store's log failed"));
        assert_eq!(
            value(&lines, "failure_held"),
            Some(if held { "yes" } else { "no" })
        );
        assert_eq!(
            value(&lines, "failure_boot"),
            Some("07070707070707070707070707070707")
        );
        assert_eq!(value(&lines, "failure_age_ms"), Some("250"));
    }

    // A note of another boot is not shown and decides nothing.
    let lines = report(None, None, Noted::Whole(stored(true)), &[8; 16], 1250);
    assert_eq!(value(&lines, "state"), Some("detached"));
    assert_eq!(value(&lines, "failure"), None);
    assert_eq!(value(&lines, "failure_device"), None);
    assert_eq!(value(&lines, "failure_pool"), None);

    // With a failure of this boot, and no daemon and no status file:
    // what became of the device, in each state it can be found in, and
    // what to do about a pool on it.
    let waiting = located(DeviceState::Waiting, Whose::Ours);
    let unsure = located(DeviceState::Waiting, Whose::Unsure);
    // What a failure under an imported pool leaves: the words are the
    // refused start's.
    let unsure_dead = located(DeviceState::Dead, Whose::Unsure);
    let anothers = located(DeviceState::Live, Whose::Anothers);
    for (found, says) in [
        (None, "none under the volume's recorded number"),
        (Some(&waiting), "waits for a server it will not get"),
        (Some(&dead), "deleted, and something still holds it"),
        (
            Some(&unsure),
            "no note, and was left: deleting it by hand, or a reboot",
        ),
        (
            Some(&unsure_dead),
            "already deleted and still held open by a client",
        ),
        (Some(&anothers), "is not this volume's"),
    ] {
        for noted in [Noted::Whole(stored(false)), Noted::Unreadable] {
            let lines = report(found, None, noted, &[7; 16], 1250);
            let device = value(&lines, "failure_device").unwrap_or_default();
            assert!(device.contains(says), "{found:?}: {device}");
            assert_eq!(value(&lines, "failure_pool"), Some(POOL_WARNING));
            assert_eq!(
                lines.last().map(|(key, _)| *key),
                Some("failure_pool"),
                "the last line"
            );
        }
    }
    // The step it names is a read, and it does not advise an export,
    // which is not known to work in that state.
    assert!(POOL_WARNING.contains("zpool scrub") && POOL_WARNING.contains("reboot"));
    assert!(!POOL_WARNING.contains("export"));
}

/// The order of a start: the publishing thread's first write is tried
/// before whoever waits for it goes on (the daemon then says `ready`),
/// also when that write fails; and nobody is told it was tried before
/// it was.
#[test]
fn the_first_write_is_tried_before_the_waiter_goes_on_also_when_it_fails() {
    for fails in [false, true] {
        let board = Arc::new(Board::new());
        assert!(
            !board.first_write_tried(Duration::from_millis(20)),
            "nothing publishes yet"
        );
        let tried = Arc::new(AtomicU64::new(0));
        let gate = Arc::new(std::sync::Barrier::new(2));
        let thread = {
            let (board, tried, gate) = (board.clone(), tried.clone(), gate.clone());
            std::thread::spawn(move || {
                board.publish(Pace::new(50), |_, _| {
                    if tried.load(Ordering::SeqCst) == 0 {
                        // The first write is held until the test lets
                        // it go.
                        gate.wait();
                    }
                    tried.fetch_add(1, Ordering::SeqCst);
                    if fails {
                        Err(std::io::Error::other("no"))
                    } else {
                        Ok(())
                    }
                })
            })
        };
        // The write is under way and not finished: not tried yet.
        assert!(!board.first_write_tried(Duration::from_millis(50)));
        assert_eq!(tried.load(Ordering::SeqCst), 0);
        gate.wait();
        assert!(board.first_write_tried(Duration::from_secs(20)));
        assert!(tried.load(Ordering::SeqCst) >= 1, "fails: {fails}");
        board.stop();
        let failures = thread.join().expect("the publishing thread");
        assert_eq!(failures > 0, fails);
    }
}

/// Waiting for the first write posts nothing: counters the queue's
/// thread has put up before the start is over are the ones that are
/// written, then and at the end, and are not replaced by zeros.
#[test]
fn waiting_for_the_first_write_leaves_the_posted_counters_as_they_are() {
    let board = Arc::new(Board::new());
    board.post(counters(7, 2));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let thread = {
        let (board, seen) = (board.clone(), seen.clone());
        std::thread::spawn(move || {
            board.publish(Pace::new(10), |counters, _| {
                seen.lock().expect("lock").push(*counters);
                Ok(())
            })
        })
    };
    assert!(board.first_write_tried(Duration::from_secs(20)));
    // No request follows: the queue's thread posts nothing more.
    std::thread::sleep(Duration::from_millis(100));
    board.stop();
    thread.join().expect("the publishing thread");
    let seen = seen.lock().expect("lock");
    assert!(!seen.is_empty());
    assert!(
        seen.iter().all(|written| *written == counters(7, 2)),
        "{seen:?}"
    );
}

/// `write_again` has the file written once more with what is posted,
/// at once and whatever the interval, and replaces nothing: for a
/// value the writer reads elsewhere (the start's time) that changed
/// after the first write.
#[test]
fn write_again_writes_what_is_posted_once_more_and_replaces_nothing() {
    let board = Arc::new(Board::new());
    board.post(counters(7, 2));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let thread = {
        let (board, seen) = (board.clone(), seen.clone());
        std::thread::spawn(move || {
            // An interval far beyond the test: only `write_again`
            // explains a second write.
            board.publish(Pace::new(3_600_000), |counters, _| {
                seen.lock().expect("lock").push(*counters);
                Ok(())
            })
        })
    };
    assert!(board.first_write_tried(Duration::from_secs(20)));
    assert_eq!(seen.lock().expect("lock").len(), 1);
    board.write_again();
    let began = Instant::now();
    while seen.lock().expect("lock").len() < 2 {
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "not written again"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    board.stop();
    thread.join().expect("the publishing thread");
    let seen = seen.lock().expect("lock");
    assert!(
        seen.iter().all(|written| *written == counters(7, 2)),
        "{seen:?}"
    );
}

/// A board that publishes with `pace` and a write that fails at its
/// second attempt only; the times of the attempts go to the list.
fn fails_second(
    pace: Pace,
) -> (
    Arc<Board>,
    Arc<Mutex<Vec<Instant>>>,
    std::thread::JoinHandle<u64>,
) {
    let board = Arc::new(Board::new());
    board.post(counters(7, 2));
    let tried = Arc::new(Mutex::new(Vec::new()));
    let thread = {
        let (board, tried) = (board.clone(), tried.clone());
        std::thread::spawn(move || {
            board.publish(pace, |_, _| {
                let mut tried = tried.lock().expect("lock");
                tried.push(Instant::now());
                if tried.len() == 2 {
                    Err(io::Error::other("the second write fails"))
                } else {
                    Ok(())
                }
            })
        })
    };
    assert!(board.first_write_tried(Duration::from_secs(20)));
    (board, tried, thread)
}

/// A write asked for with `write_again` is owed until one succeeds. On
/// an idle board (nothing posted changes) the write that fails is
/// tried again, an interval later and not at once. Before, nothing
/// remembered it: the counters and the log equalled what was written
/// last, so the value the write was asked for (the start's time)
/// stayed out of the file for as long as the volume was idle. Mutants:
/// the owed write is forgotten; a failed write is tried again at once.
#[test]
fn a_write_asked_for_again_that_fails_is_tried_again_an_interval_later() {
    const INTERVAL: Duration = Duration::from_millis(400);
    fn scenario(mutants: u32) -> Result<(), String> {
        let pace = Pace::new(INTERVAL.as_millis() as u64).with(mutants);
        let (board, tried, thread) = fails_second(pace);
        // Beyond the interval of the first write, so that what holds
        // the retry back is the failed write's own interval.
        std::thread::sleep(INTERVAL + Duration::from_millis(50));
        board.write_again();
        let began = Instant::now();
        let third = loop {
            if let Some(third) = tried.lock().expect("lock").get(2).copied() {
                break Some(third);
            }
            if began.elapsed() > Duration::from_secs(4) {
                break None;
            }
            std::thread::sleep(Duration::from_millis(2));
        };
        let second = tried.lock().expect("lock").get(1).copied();
        board.stop();
        let failures = thread.join().expect("the publishing thread");
        let (Some(second), Some(third)) = (second, third) else {
            return Err("the write that failed was not tried again in 4 s".into());
        };
        // The pace counts the interval from when the failed write
        // returned, which is after the time noted inside it.
        if third.duration_since(second) < INTERVAL {
            return Err(format!(
                "tried again after {:?}, sooner than the interval",
                third.duration_since(second)
            ));
        }
        if failures != 1 {
            return Err(format!("{failures} failures"));
        }
        Ok(())
    }
    assert_eq!(scenario(0), Ok(()));
    assert!(scenario(Mutants::OWED_FORGOTTEN).is_err(), "forgotten");
    assert!(scenario(Mutants::RETRIES_AT_ONCE).is_err(), "at once");
}

/// A write that is still owed at the stop is written by the stop, also
/// when the interval has not passed. Mutant: the owed write is
/// forgotten, and the stop writes nothing.
#[test]
fn a_write_still_owed_at_the_stop_is_written_by_the_stop() {
    fn scenario(mutants: u32) -> Result<(), String> {
        let (board, tried, thread) = fails_second(Pace::new(3_600_000).with(mutants));
        board.write_again();
        let began = Instant::now();
        while tried.lock().expect("lock").len() < 2 {
            if began.elapsed() > Duration::from_secs(20) {
                return Err("not written again".into());
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        board.stop();
        let failures = thread.join().expect("the publishing thread");
        let attempts = tried.lock().expect("lock").len();
        if (attempts, failures) != (3, 1) {
            return Err(format!("{attempts} attempts, {failures} failures"));
        }
        Ok(())
    }
    assert_eq!(scenario(0), Ok(()));
    assert!(scenario(Mutants::OWED_FORGOTTEN).is_err(), "forgotten");
}

/// `status` says which version of the file it read (`status_version`):
/// a script tells by it a field an older file did not have from a zero
/// the daemon counted.
#[test]
fn status_prints_the_version_of_the_file_it_read() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join(STATUS);
    let mut current = encode(&sample()).to_vec();
    for (version, magic) in [
        ("8", b"SKYZSTA8"),
        ("9", b"SKYZSTA9"),
        ("10", b"SKYZST10"),
        ("11", b"SKYZST11"),
        ("12", b"SKYZST12"),
        ("13", b"SKYZST13"),
        ("14", b"SKYZST14"),
        ("15", b"SKYZST15"),
        ("16", b"SKYZST16"),
        ("17", b"SKYZST17"),
        ("18", b"SKYZST18"),
        ("19", b"SKYZST19"),
        ("20", b"SKYZST20"),
        ("21", b"SKYZST21"),
        ("22", b"SKYZST22"),
        ("23", b"SKYZST23"),
        ("24", b"SKYZST24"),
        ("25", b"SKYZST25"),
        ("26", b"SKYZST26"),
        ("27", b"SKYZST27"),
        ("28", b"SKYZST28"),
        ("29", b"SKYZST29"),
        ("30", b"SKYZST30"),
        ("31", b"SKYZST31"),
        ("32", b"SKYZST32"),
        ("33", b"SKYZST33"),
    ] {
        let mut bytes = match version {
            "8" => tenth_file()[..1960].to_vec(),
            "9" => tenth_file()[..2008].to_vec(),
            "10" => tenth_file(),
            "11" => eleventh_file(),
            "12" => twelfth_file(),
            "13" => thirteenth_file(),
            "14" => fourteenth_file(),
            "15" => fifteenth_file(),
            "16" => sixteenth_file(),
            "17" => seventeenth_file(),
            "18" => eighteenth_file(),
            "19" => nineteenth_file(),
            "20" => twentieth_file(),
            "21" => twenty_first_file(),
            "22" => twenty_second_file(),
            "23" => twenty_third_file(),
            "24" => twenty_fourth_file(),
            "25" => twenty_fifth_file(),
            "26" => twenty_sixth_file(),
            "27" => twenty_seventh_file(),
            "28" => twenty_eighth_file(),
            "29" => twenty_ninth_file(),
            "30" => thirtieth_file(),
            "31" => thirty_first_file(),
            "32" => thirty_second_file(),
            _ => std::mem::take(&mut current),
        };
        bytes[..8].copy_from_slice(magic);
        fs::write(&path, &bytes).expect("write");
        let read = read(&path).expect("read").expect("a status");
        let lines = report(
            Some(&located(DeviceState::Live, Whose::Ours)),
            Some(&read),
            Noted::Nothing,
            &[7; 16],
            5,
        );
        assert_eq!(value(&lines, "status_version"), Some(version));
        assert_eq!(read.version.to_string(), version);
    }
    assert_eq!(VERSION, 33);
}

/// A post wakes the publishing thread only when it waits for a change.
/// While it waits for the end of an interval, a post leaves it be, and
/// the write at that end takes what is posted by then: the file is no
/// staler than before, and the last posted counters are written. The
/// queue's thread posts after every turn, tens of thousands of times a
/// second under load, and the wakes, not the writes, were what the
/// status thread spent its time on (measured: 95 ms of CPU a second
/// with a post every 20 µs, of which 9 ms in the writes). Mutant: every
/// post wakes it.
#[test]
fn a_post_wakes_the_publisher_only_when_it_waits_for_a_change() {
    const POSTS: u64 = 20_000;
    fn scenario(mutants: u32) -> Result<(), String> {
        let board = Arc::new(Board::new());
        let written = Arc::new(Mutex::new(Vec::new()));
        let thread = std::thread::spawn({
            let (board, written) = (board.clone(), written.clone());
            move || {
                board.publish(Pace::new(50).with(mutants), |counters, _| {
                    written.lock().expect("lock").push(counters.reads);
                    Ok(())
                })
            }
        });
        assert!(board.first_write_tried(Duration::from_secs(20)));
        // Posts for longer than a few intervals, each of new counters,
        // with the publishing thread in its waits meanwhile.
        for reads in 1..=POSTS {
            board.post(counters(reads, 0));
            let spin = Instant::now();
            while spin.elapsed() < Duration::from_micros(10) {
                std::hint::spin_loop();
            }
        }
        let began = Instant::now();
        while written.lock().expect("lock").last() != Some(&POSTS) {
            if began.elapsed() > Duration::from_secs(20) {
                board.stop();
                return Err("the last counters were not written".into());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let (wakes, attempts) = board.wakes_and_attempts();
        board.stop();
        let failures = thread.join().expect("the publishing thread");
        // Each write ends a wait for the end of an interval, which a
        // wait for a change may come before; a timed wait may also end
        // a little early and be waited again.
        if wakes > 3 * attempts + 3 {
            return Err(format!(
                "{wakes} wakes for {attempts} writes of {POSTS} posts"
            ));
        }
        if failures != 0 {
            return Err(format!("{failures} failures"));
        }
        Ok(())
    }
    assert_eq!(scenario(0), Ok(()));
    assert!(
        scenario(Mutants::WOKEN_BY_EVERY_POST).is_err(),
        "every post"
    );
}

/// A write asked for again wakes the publishing thread also while it
/// waits out its interval, and is made then, not at the interval's end.
/// The interval is an hour, so a write seen within the test is before
/// its end, and the test rests on events: the thread is seen waiting
/// for a change; a post of new counters wakes it (a wake counted under
/// the board's lock, which it lets go only in its next wait, now one
/// for the interval's end); a write is asked for again; the write is
/// seen. Before that write the only bound is the test's limit of 20 s
/// against the hour. Planted by hand: with `write_again` waking the
/// thread only when it waits for a change, the test fails.
#[test]
fn a_write_asked_for_again_is_made_within_an_interval() {
    fn until(what: &str, done: impl Fn() -> bool) {
        let began = Instant::now();
        while !done() {
            assert!(began.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    let board = Arc::new(Board::new());
    let written = Arc::new(Mutex::new(Vec::new()));
    let thread = std::thread::spawn({
        let (board, written) = (board.clone(), written.clone());
        move || {
            board.publish(Pace::new(3_600_000), |counters, _| {
                written.lock().expect("lock").push(counters.reads);
                Ok(())
            })
        }
    });
    assert!(board.first_write_tried(Duration::from_secs(20)));
    until("waits for a change", || board.awaits_change());
    let (wakes, _) = board.wakes_and_attempts();
    board.post(counters(1, 0));
    until("woken by the change", || {
        board.wakes_and_attempts().0 > wakes
    });
    assert!(!board.awaits_change(), "waits for the interval's end");
    board.write_again();
    until("the write asked for again", || {
        written.lock().expect("lock").last() == Some(&1)
    });
    assert_eq!(
        board.wakes_and_attempts().1,
        2,
        "the first write and this one"
    );
    board.stop();
    assert_eq!(thread.join().expect("the publishing thread"), 0);
}

/// A newest cut that opens only with a rewind goes through the file as
/// one: written as 2, and read back as not itself, as is any value but
/// 1 (the review of #95, its S1, whose reproducer this is). Fails where both answers are written as 1 (plant T1) and where
/// any value but 0 reads as itself (plant T2).
#[test]
fn a_cut_that_opens_only_with_a_rewind_goes_through_the_file_as_one() {
    let mut status = sample();
    if let Some(CutsShown {
        newest: Some(cut), ..
    }) = status.shown.cuts.as_mut()
    {
        cut.itself = false;
    }
    let bytes = encode(&status);
    assert_eq!(u64_at(&bytes, 304), 2);
    let itself = |bytes: &[u8]| {
        decode(bytes)
            .expect("a status")
            .shown
            .cuts
            .and_then(|cuts| cuts.newest)
            .map(|cut| cut.itself)
    };
    assert_eq!(itself(&bytes), Some(false));
    let mut other = bytes;
    other[304..312].copy_from_slice(&3u64.to_le_bytes());
    assert_eq!(itself(&other), Some(false));
}

/// The lines `status` makes from more than the file, which the metrics
/// endpoint has no key for ([`keys`]).
const REPORT_ONLY: [&str; 6] = [
    "state",
    "upload",
    "age_ms",
    "stop_forced",
    "cache_since_cut",
    "counters",
];

/// The endpoint's text of `status`, read back strictly.
fn exposed(status: &Status, start: Option<[u8; 16]>) -> Vec<skyzfs_control::metrics::Sample> {
    let text = exposition(status, "/srv/vol \"a\"", start);
    skyzfs_control::metrics::parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"))
}

/// The one sample named `name` with the labels `labels` beside the
/// volume's, if any.
fn sample_of<'a>(
    samples: &'a [skyzfs_control::metrics::Sample],
    name: &str,
    labels: &[(&str, &str)],
) -> Option<&'a skyzfs_control::metrics::Sample> {
    let mut want = vec![("volume".to_string(), "/srv/vol \"a\"".to_string())];
    want.extend(labels.iter().map(|(n, v)| (n.to_string(), v.to_string())));
    samples.iter().find(|s| s.name == name && s.labels == want)
}

/// [`KINDS`] says what every key of [`keys`] is, and names no key that
/// is not one; a key's value is of its kind. Mutant: a key missing from
/// the table (plant K1: `cache_hydrate_rate` taken out), a key named
/// twice, a text key said to be a gauge.
#[test]
fn every_status_key_has_its_kind_in_the_table() {
    let keys = keys(&sample());
    for (key, value) in &keys {
        let kind = kind_of(key).unwrap_or_else(|| panic!("{key} is not in KINDS"));
        let fits = matches!(
            (kind, value),
            (Kind::Counter, Value::Number(_))
                | (Kind::Gauge, Value::Number(_) | Value::Signed(_))
                | (Kind::Enumeration, Value::Coded(..))
                | (Kind::Text, Value::Text(_))
        );
        assert!(fits, "{key}: {kind:?} and {value:?}");
    }
    for (i, (key, _)) in KINDS.iter().enumerate() {
        assert!(
            keys.iter().any(|(k, _)| k == key),
            "{key} in KINDS is not a key"
        );
        assert!(
            KINDS[..i].iter().all(|(k, _)| k != key),
            "{key} twice in KINDS"
        );
    }
    assert_eq!(keys.len(), KINDS.len());
}

/// Every numeric key of a status file the daemon wrote is in the
/// endpoint's text with its value, key by key: as `status` prints it
/// where it prints it, and as [`keys`] gives it everywhere; an
/// enumeration also with its word; a text key not as a value at all; the
/// start token a label of `skyzfs_start_info` and no value. Mutants: a
/// key missing from the table (K1), a text key exposed as a value (K2:
/// `Kind::Text` rendered as a gauge of its length), the start token as a
/// sample's value (K3), a counter without `_total` (K4), the bytes PUT
/// under their status keys and not the plan's names (K5).
#[test]
fn the_text_shows_every_numeric_key_of_a_status_written_with_its_value() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join(STATUS);
    write(&path, &sample()).expect("written");
    let status = read(&path).expect("read").expect("a status");
    let start = [0xa5; 16];
    let samples = exposed(&status, Some(start));
    // Every line of `status`, key by key.
    let lines = report(None, Some(&status), Noted::Nothing, &status.boot, 251);
    let mut checked = 0;
    for (key, printed) in &lines {
        if REPORT_ONLY.contains(key) {
            continue;
        }
        let kind = kind_of(key).unwrap_or_else(|| panic!("{key}: not in KINDS"));
        let (metric, label) = metric_of(key);
        let labels: Vec<(&str, &str)> = label.into_iter().collect();
        let name = |suffix: &str| format!("skyzfs_{metric}{suffix}");
        match kind {
            Kind::Counter | Kind::Gauge => {
                let suffix = if kind == Kind::Counter { "_total" } else { "" };
                let found = sample_of(&samples, &name(suffix), &labels)
                    .unwrap_or_else(|| panic!("{key}: no {} {labels:?}", name(suffix)));
                assert_eq!(&found.value, printed, "{key}");
                let want = if kind == Kind::Counter {
                    skyzfs_control::metrics::Type::Counter
                } else {
                    skyzfs_control::metrics::Type::Gauge
                };
                assert_eq!(found.kind, want, "{key}");
            }
            Kind::Enumeration => {
                let info = samples
                    .iter()
                    .find(|s| s.name == name("_info"))
                    .unwrap_or_else(|| panic!("{key}: no {}", name("_info")));
                let word = info.label("value").expect("a word");
                assert_eq!(info.value, "1", "{key}");
                // `zeroes_applied` is printed as a sentence: its code's.
                if *key == "zeroes_applied" {
                    let code = sample_of(&samples, &name(""), &[]).expect("the code");
                    let code: u64 = code.value.parse().expect("a number");
                    assert_eq!(ZeroesShown::of(code).said(), Some(printed.as_str()));
                    assert_eq!(word, ZeroesShown::of(code).word());
                } else {
                    assert_eq!(word, printed, "{key}");
                    assert!(sample_of(&samples, &name(""), &[]).is_some(), "{key}");
                }
            }
            Kind::Text => {}
        }
        checked += 1;
    }
    assert!(checked > 150, "{checked} keys checked");
    // Every key, as `keys` gives it, printed by `status` or not.
    for (key, value) in keys(&status) {
        let (metric, label) = metric_of(key);
        let labels: Vec<(&str, &str)> = label.into_iter().collect();
        let named = |suffix: &str| format!("skyzfs_{metric}{suffix}");
        match (kind_of(key).expect("in KINDS"), value) {
            (Kind::Counter, Value::Number(v)) => {
                let found = sample_of(&samples, &named("_total"), &labels).expect("there");
                assert_eq!(found.value, v.to_string(), "{key}");
            }
            (Kind::Gauge, Value::Number(v)) => {
                let found = sample_of(&samples, &named(""), &labels).expect("there");
                assert_eq!(found.value, v.to_string(), "{key}");
            }
            (Kind::Gauge, Value::Signed(v)) => {
                let found = sample_of(&samples, &named(""), &labels).expect("there");
                assert_eq!(found.value, v.to_string(), "{key}");
            }
            (Kind::Enumeration, Value::Coded(code, word)) => {
                let found = sample_of(&samples, &named(""), &labels).expect("there");
                assert_eq!(found.value, code.to_string(), "{key}");
                let info = sample_of(&samples, &named("_info"), &[("value", word)]);
                assert_eq!(info.map(|s| s.value.as_str()), Some("1"), "{key}");
            }
            (Kind::Text, Value::Text(text)) => {
                // Not a value under any name, nor its words a label.
                for s in &samples {
                    let as_value = ["", "_total", "_info"]
                        .iter()
                        .any(|suffix| s.name == format!("skyzfs_{key}{suffix}"));
                    assert!(!as_value, "{key} exposed as {}", s.name);
                    assert!(
                        text.is_empty() || s.labels.iter().all(|(_, v)| *v != text),
                        "{key}'s text exposed in {}",
                        s.name
                    );
                }
            }
            (kind, value) => panic!("{key}: {kind:?} and {value:?}"),
        }
    }
    // The start token: a label, of a sample whose value is 1.
    let hex = "a5".repeat(16);
    let info = sample_of(&samples, "skyzfs_start_info", &[("start", &hex)]).expect("the start");
    assert_eq!(info.value, "1");
    assert!(samples.iter().all(|s| s.name != "skyzfs_start"
        && !s.name.starts_with("skyzfs_start_token")
        && (s.name != "skyzfs_start_info" || s.value == "1")));
    assert!(samples.iter().all(|s| !s.value.contains("a5a5")));
    // No start known: no start line.
    assert!(exposed(&status, None)
        .iter()
        .all(|s| s.name != "skyzfs_start_info"));
}

/// The bytes PUT (M4.1) under the plan's names and labels (§3, "The new
/// keys"), with the sample's values.
#[test]
fn the_bytes_put_have_the_plans_names_and_labels() {
    let samples = exposed(&sample(), None);
    let has = |name: &str, labels: &[(&str, &str)], value: u64| {
        let found =
            sample_of(&samples, name, labels).unwrap_or_else(|| panic!("no {name} {labels:?}"));
        assert_eq!(found.value, value.to_string(), "{name} {labels:?}");
    };
    for (i, kind) in PUT_KINDS.iter().enumerate() {
        let i = i as u64;
        has("skyzfs_put_bytes_total", &[("kind", kind)], 200 + i);
        has("skyzfs_committed_bytes_total", &[("kind", kind)], 205 + i);
        has("skyzfs_last_cut_bytes", &[("kind", kind)], 219 + i);
    }
    has("skyzfs_lost_bytes_total", &[("reason", "resent")], 210);
    has("skyzfs_lost_bytes_total", &[("reason", "cut")], 211);
    has("skyzfs_abandoned_bytes_total", &[], 212);
    has("skyzfs_not_a_cut_bytes_total", &[("source", "lease")], 213);
    has(
        "skyzfs_not_a_cut_bytes_total",
        &[("source", "publish")],
        214,
    );
    has(
        "skyzfs_put_bytes_sdk_extra_total",
        &[("bucket", "cut")],
        216,
    );
    has(
        "skyzfs_put_bytes_sdk_extra_total",
        &[("bucket", "not_a_cut")],
        217,
    );
    has("skyzfs_put_sdk_interceptor", &[], 1);
    has("skyzfs_last_cut", &[], 218);
    // And a few of the keys from before, by the rule.
    has("skyzfs_reads_total", &[], 2);
    has("skyzfs_held", &[], 8);
    has("skyzfs_upload_state", &[], 7);
    has("skyzfs_upload_state_info", &[("value", "committing")], 1);
    has("skyzfs_cache_hold", &[], 3);
    has("skyzfs_cache_hold_info", &[("value", "enospc")], 1);
}

/// The endpoint reads the last status kept with no lock the queue's
/// thread takes: while the board's own lock is held (a post under way,
/// for as long as it likes), [`Board::latest`] answers at once. Mutant:
/// the last status kept with what is posted, under the board's lock
/// (plant L1).
#[test]
fn the_last_status_is_read_without_the_lock_the_queue_thread_takes() {
    let board = Arc::new(Board::new());
    assert!(board.latest().is_none());
    board.keep_latest(sample());
    let (held_tx, held) = mpsc::channel();
    let holder = std::thread::spawn({
        let board = Arc::clone(&board);
        move || {
            let _posted = board.lock();
            held_tx.send(()).expect("told");
            std::thread::sleep(Duration::from_secs(2));
        }
    });
    held.recv().expect("the lock held");
    let began = Instant::now();
    let latest = board.latest().expect("kept");
    assert!(
        began.elapsed() < Duration::from_millis(500),
        "{:?}",
        began.elapsed()
    );
    assert_eq!(*latest, sample());
    // A newer one replaces it whole.
    let mut newer = sample();
    newer.counters.reads = 999;
    board.keep_latest(newer);
    assert_eq!(board.latest().expect("kept").counters.reads, 999);
    assert_eq!(latest.counters.reads, 2, "the reader's copy is its own");
    holder.join().expect("the holder");
}

/// The slot at 1936 was reserved in the twenty-ninth version (M4.1:
/// `abandoned_held_bytes` was dropped, its offsets kept), and holds
/// `upload_discard_saved_blocks` from the thirtieth (M4.2): the fields on
/// either side keep their places, and no key of the dropped field is
/// printed or exposed.
///
/// Plants: another field written into the slot; the slot read into
/// another field; a key printed or exposed for the dropped field.
#[test]
fn the_slot_at_1936_holds_the_discards_saved_reads() {
    const AT: usize = 1936;
    let bytes = encode(&sample());
    assert_eq!(u64_at(&bytes, AT), 224, "upload_discard_saved_blocks");
    assert_eq!(
        u64_at(&bytes, AT - 8),
        214,
        "not_a_cut_publish_bytes before it"
    );
    assert_eq!(
        u64_at(&bytes, AT + 8),
        216,
        "put_bytes_sdk_extra_cut after it"
    );
    let mut planted = bytes;
    planted[AT..AT + 8].copy_from_slice(&0xfeed_u64.to_le_bytes());
    let read = decode(&planted).expect("a status");
    let mut expected = sample();
    if let Some(upload) = &mut expected.shown.upload {
        upload.figures.discard_saved_blocks = Some(0xfeed);
    }
    assert_eq!(read, expected, "the slot is read into its field alone");
    assert_eq!(encode(&read), planted);
    let lines = report(
        Some(&located(DeviceState::Live, Whose::Ours)),
        Some(&read),
        Noted::Nothing,
        &[7; 16],
        5,
    );
    let feed = 0xfeed_u64.to_string();
    let said: Vec<&str> = lines
        .iter()
        .filter(|(_, value)| value == &feed)
        .map(|(key, _)| *key)
        .collect();
    assert_eq!(said, ["upload_discard_saved_blocks"]);
    assert!(lines.iter().all(|(key, _)| !key.contains("abandoned_held")));
    for (key, value) in keys(&read) {
        assert!(!key.contains("abandoned_held"), "{key}");
        if value == Value::Number(0xfeed) {
            assert_eq!(key, "upload_discard_saved_blocks");
        }
    }
    assert!(exposed(&read, None)
        .iter()
        .all(|s| !s.name.contains("abandoned_held")));
    assert_eq!(kind_of("abandoned_held_bytes"), None);
}
