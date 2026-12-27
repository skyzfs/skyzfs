use std::time::Duration;

use skyzfs_ublk::pump::Counters;
use skyzfs_ublk::status::{self, CacheShown, HoldShown, Status, StoreShown};

use super::*;

/// The daemon's file of this version with `cache` as its `cache` part.
fn written(cache: Option<CacheShown>) -> Vec<u8> {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join(STATUS);
    let status = Status {
        version: status::VERSION,
        pid: 7,
        queues: 1,
        depth: 64,
        boot: [1; 16],
        identity: [2; 16],
        written_ms: 3,
        counters: Counters::default(),
        failures: 0,
        first_write_copies: 0,
        start_ms: 4,
        shown: StoreShown {
            cache,
            ..StoreShown::default()
        },
    };
    status::write(&path, &status).expect("written");
    std::fs::read(&path).expect("read")
}

/// The agent reads the fields where the daemon writes them, in the
/// version it writes: the name, the places, the hold's values and the
/// `cache` volume's flag. Mutants: an offset moved, a hold's value
/// swapped, the flag read from another field, the name changed.
#[test]
fn the_fields_are_read_where_the_daemon_writes_them() {
    assert_eq!(STATUS, status::STATUS);
    for (shown, hold) in [
        (HoldShown::Bound, Hold::Bound),
        (HoldShown::FreeSpace, Hold::FreeSpace),
        (HoldShown::Enospc, Hold::Enospc),
        (HoldShown::None, Hold::Unsaid),
    ] {
        for volume in [true, false] {
            let bytes = written(Some(CacheShown {
                volume,
                hold: shown,
                writes_held: 5,
                writes_held_max: 9,
                held_oldest_ms: 61_234,
                fs_free: 11,
                reserve: 12,
                ..CacheShown::default()
            }));
            assert_eq!(
                decode(&bytes),
                Ok(Some(Shown {
                    cache: volume,
                    held: Some(Held {
                        writes: 5,
                        oldest_ms: 61_234,
                        hold,
                    }),
                })),
                "{shown:?} {volume}"
            );
        }
    }
    // No write held: no hold, though a latched ENOSPC is still shown.
    let bytes = written(Some(CacheShown {
        volume: true,
        hold: HoldShown::Enospc,
        held_oldest_ms: 5,
        ..CacheShown::default()
    }));
    assert_eq!(
        decode(&bytes),
        Ok(Some(Shown {
            cache: true,
            held: None
        }))
    );
    // A daemon with no `cache` part (no store's figures yet).
    assert_eq!(
        decode(&written(None)),
        Ok(Some(Shown {
            cache: false,
            held: None
        }))
    );
}

/// The twenty-fourth to the twenty-ninth versions are read at the same
/// places; earlier ones are no status; a file of another length, a
/// foreign magic or a later version is an error. Mutants: v24 to v28
/// not read (v29 is what the daemon writes), an earlier version read as
/// an error, a later one as no status, the length not checked.
#[test]
fn only_the_versions_with_the_fields_are_read() {
    let bytes = written(Some(CacheShown {
        volume: true,
        hold: HoldShown::Bound,
        writes_held: 2,
        held_oldest_ms: 1000,
        ..CacheShown::default()
    }));
    let mut v24 = bytes[..1664].to_vec();
    v24[..8].copy_from_slice(b"SKYZST24");
    let held = Some(Shown {
        cache: true,
        held: Some(Held {
            writes: 2,
            oldest_ms: 1000,
            hold: Hold::Bound,
        }),
    });
    assert_eq!(decode(&v24), Ok(held));
    let mut v25 = bytes[..1680].to_vec();
    v25[..8].copy_from_slice(b"SKYZST25");
    assert_eq!(decode(&v25), Ok(held));
    let mut v26 = bytes[..1704].to_vec();
    v26[..8].copy_from_slice(b"SKYZST26");
    assert_eq!(decode(&v26), Ok(held));
    let mut v27 = bytes[..1760].to_vec();
    v27[..8].copy_from_slice(b"SKYZST27");
    assert_eq!(decode(&v27), Ok(held));
    let mut v28 = bytes[..1816].to_vec();
    v28[..8].copy_from_slice(b"SKYZST28");
    assert_eq!(decode(&v28), Ok(held));
    let mut v29 = bytes[..2016].to_vec();
    v29[..8].copy_from_slice(b"SKYZST29");
    assert_eq!(decode(&v29), Ok(held));
    let mut v30 = bytes[..2048].to_vec();
    v30[..8].copy_from_slice(b"SKYZST30");
    assert_eq!(decode(&v30), Ok(held));
    let mut v31 = bytes[..2328].to_vec();
    v31[..8].copy_from_slice(b"SKYZST31");
    assert_eq!(decode(&v31), Ok(held));
    let mut v32 = bytes[..2488].to_vec();
    v32[..8].copy_from_slice(b"SKYZST32");
    assert_eq!(decode(&v32), Ok(held));
    assert_eq!((bytes.len(), &bytes[..8]), (2520, &b"SKYZST33"[..]));
    assert_eq!(decode(&bytes), Ok(held));
    for magic in [b"SKYZSTA8", b"SKYZSTA9", b"SKYZST10", b"SKYZST23"] {
        let mut old = vec![0u8; 1472];
        old[..8].copy_from_slice(magic);
        assert_eq!(decode(&old), Ok(None), "{magic:?}");
    }
    let mut later = bytes.clone();
    later[..8].copy_from_slice(b"SKYZST34");
    let mut foreign = bytes.clone();
    foreign[..8].copy_from_slice(b"NOTMINE!");
    let mut short = bytes.clone();
    short.pop();
    let mut v24_long = bytes.clone();
    v24_long[..8].copy_from_slice(b"SKYZST24");
    let mut v28_long = bytes.clone();
    v28_long[..8].copy_from_slice(b"SKYZST28");
    for bad in [
        later,
        foreign,
        short,
        v24_long,
        v28_long,
        b"SKYZ".to_vec(),
        Vec::new(),
    ] {
        assert!(decode(&bad).is_err(), "{:?}", bad.get(..8));
    }
}

fn held(oldest_ms: u64) -> Held {
    Held {
        writes: 3,
        oldest_ms,
        hold: Hold::FreeSpace,
    }
}

/// 60 s, then 240 s, once each a hold; a hold's end starts them again;
/// a hold first seen past both tells 240 alone. One hold whose oldest
/// write is let go while others stay held (the oldest's age falls, and
/// no read shows none held) is still one hold: nothing told again
/// (review of #258, finding 3). Mutants: a threshold told twice, the
/// reset dropped, 240 told before 60, a fall of the age taken as a new
/// hold.
#[test]
fn a_hold_is_reported_at_60_and_240_seconds() {
    let mut reports = Reports::default();
    let s60 = Some(Duration::from_secs(60));
    let s240 = Some(Duration::from_secs(240));
    let seen: Vec<_> = [None, Some(1_000), Some(59_999), Some(60_000), Some(61_000)]
        .into_iter()
        .chain([Some(239_999), Some(240_000), Some(900_000), None])
        .map(|age| reports.see(age.map(held).as_ref()))
        .collect();
    assert_eq!(seen, [None, None, None, s60, None, None, s240, None, None]);
    // One hold, its oldest let go: the next oldest is younger.
    let mut reports = Reports::default();
    assert_eq!(reports.see(Some(&held(70_000))), s60);
    assert_eq!(reports.see(Some(&held(2_000))), None);
    assert_eq!(reports.see(Some(&held(65_000))), None);
    assert_eq!(reports.see(Some(&held(240_000))), s240);
    // A new hold, after a read that shows none held.
    assert_eq!(reports.see(None), None);
    assert_eq!(reports.see(Some(&held(65_000))), s60);
    // Past both at once.
    let mut reports = Reports::default();
    assert_eq!(reports.see(Some(&held(300_000))), s240);
    assert_eq!(reports.see(Some(&held(301_000))), None);
}

/// The report says the pool, the threshold, the figures and the hold.
#[test]
fn the_report_line_says_the_hold() {
    let line = held_line("tank", &held(61_500), Duration::from_secs(60));
    assert!(
        line.starts_with(
            "skyzfs-agent: held tank after_s=60 writes=3 oldest_s=61 hold=free_space: "
        ),
        "{line}"
    );
    assert!(
        line.ends_with('\n') && line.matches('\n').count() == 1,
        "{line}"
    );
    assert!(line.contains("nothing has failed"), "{line}");
}

/// Each barred command's refusal names it, the pool and the hold, or
/// the unread status. Mutant: the command or the pool left out.
#[test]
fn the_reason_names_the_command_and_the_hold() {
    for command in Barred::ALL {
        let why = why_barred(command, "tank", Some(&held(4_000)));
        assert!(
            why.starts_with(&format!("`zpool {command}` on tank is barred: ")),
            "{why}"
        );
        assert!(why.contains("holds 3 writes (hold free_space, the oldest for 4 s)"));
        let why = why_barred(command, "tank", None);
        assert!(why.contains("could not be read"), "{why}");
    }
}
