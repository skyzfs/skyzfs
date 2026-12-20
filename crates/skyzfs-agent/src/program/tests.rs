//! The program's command line, output and exit codes, and the program
//! run on the engine's fakes.

use std::cell::RefCell;
use std::io;
use std::rc::Rc;

use skyzfs_control::{Code, Reply, Request};

use super::*;
use crate::engine::fake::{
    Back, FakeClock, FakeDaemon, FakeZfs, MemKeep, Mode, Restart, User, World, POOL, VOLUME,
};
use crate::engine::Noted;
use crate::record::{Abandoned, Count, Enrolled, Member, Publish, Published, Record, Stuck, Taken};

fn args(line: &str) -> Vec<String> {
    line.split_whitespace().map(String::from).collect()
}

const COMMON: &str = "--volume /v --run /r --device /dev/ublkb0 --pool tank --dir /d";

fn run() -> Run {
    Run {
        volume: "/v".into(),
        run: "/r".into(),
        device: "/dev/ublkb0".into(),
        pool: "tank".into(),
        dir: "/d".into(),
        limit: LIMIT_DEFAULT,
        expiry: None,
        scrub_every: None,
        hooks: Hooks::default(),
    }
}

fn refused(line: &str, hooks: bool) -> String {
    match parse(&args(line), hooks) {
        Err(Usage(why)) => why,
        Ok(command) => panic!("{line:?} parsed: {command:?}"),
    }
}

#[test]
fn each_command_is_parsed_with_its_options() {
    assert_eq!(
        parse(&args(&format!("publish {COMMON}")), false),
        Ok(Command::Publish(run()))
    );
    assert_eq!(
        parse(
            &args(&format!("publish {COMMON} --limit-s 30 --expiry-s=120")),
            false
        ),
        Ok(Command::Publish(Run {
            limit: Duration::from_secs(30),
            expiry: Some(Duration::from_secs(120)),
            ..run()
        }))
    );
    assert_eq!(
        parse(&args(&format!("settle --limit-s 5 {COMMON}")), false),
        Ok(Command::Settle(Run {
            limit: Duration::from_secs(5),
            ..run()
        }))
    );
    for (flag, choice) in [("--give-up", Choice::GiveUp), ("--retry", Choice::Retry)] {
        assert_eq!(
            parse(
                &args(&format!("recover {flag} --name skz-t {COMMON}")),
                false
            ),
            Ok(Command::Recover {
                run: run(),
                name: "skz-t".into(),
                choice
            })
        );
    }
    assert_eq!(
        parse(&args("record --dir /d"), false),
        Ok(Command::Record { dir: "/d".into() })
    );
    assert_eq!(
        parse(&args("forget --name skz-t --dir /d"), false),
        Ok(Command::Forget {
            dir: "/d".into(),
            name: "skz-t".into()
        })
    );
    for help in ["--help", "-h", "help"] {
        assert_eq!(parse(&args(help), false), Ok(Command::Help));
    }
    // After a command too, and where a value was looked for (S6 of
    // #149's review).
    for line in [
        "record --help",
        "publish -h",
        "record --dir /d --help",
        "record --dir --help",
    ] {
        assert_eq!(parse(&args(line), false), Ok(Command::Help), "{line}");
    }
    // Where a value is looked for, `-h` is the value (nit 3 of the next
    // look at #149).
    assert_eq!(
        parse(&args("record --dir -h"), false),
        Ok(Command::Record { dir: "-h".into() })
    );
    // A value that begins with `--`, given with `=`.
    assert_eq!(
        parse(&args("record --dir=--d"), false),
        Ok(Command::Record { dir: "--d".into() })
    );
}

/// Mutant: an option of one command taken by another, a missing one
/// taken as empty, or a value out of range let through.
/// `run` takes the options of `publish` but `--limit-s`, and `--every-s`.
/// Mutant: `--every-s`'s default other than a minute, `--limit-s` taken,
/// or `--expiry-s` not bounded.
#[test]
fn run_is_parsed_with_its_options() {
    let every = |s| Duration::from_secs(s);
    assert_eq!(
        parse(&args(&format!("run {COMMON}")), false),
        Ok(Command::Run {
            run: run(),
            every: every(60),
            kept: Kept::default(),
            metrics: None,
        })
    );
    assert_eq!(EVERY_DEFAULT, every(60));
    assert_eq!(
        parse(
            &args(&format!("run {COMMON} --every-s 5 --expiry-s=120")),
            false
        ),
        Ok(Command::Run {
            run: Run {
                expiry: Some(every(120)),
                ..run()
            },
            every: every(5),
            kept: Kept::default(),
            metrics: None,
        })
    );
    assert_eq!(
        parse(
            &args(&format!("run {COMMON} --keep 1000 --abandoned-keep-s 7")),
            false
        ),
        Ok(Command::Run {
            run: run(),
            every: every(60),
            kept: Kept {
                keep: 1000,
                abandoned_keep: every(7),
            },
            metrics: None,
        })
    );
    assert_eq!(Kept::default().keep, 60);
    assert_eq!(Kept::default().abandoned_keep, every(24 * 60 * 60));
    let rows = [
        ("--limit-s 30", "run takes no option --limit-s"),
        ("--every-s 0", "at least 1"),
        ("--every-s 1.5", "at least 1"),
        ("--expiry-s 999999", "--expiry-s: at most"),
        ("--name t", "run takes no option --name"),
        ("--give-up", "run takes no option --give-up"),
        (
            "--keep 0",
            "--keep: \"0\" is not a whole number from 1 to 1000",
        ),
        ("--keep 1001", "from 1 to 1000"),
        ("--keep x", "from 1 to 1000"),
        ("--abandoned-keep-s 0", "at least 1"),
    ];
    for (extra, why) in rows {
        let got = refused(&format!("run {COMMON} {extra}"), false);
        assert!(got.contains(why), "{extra:?}: {got}");
    }
    assert!(refused(&format!("run {COMMON} --age-max-s 5"), false).contains("test hook"));
    assert!(matches!(
        parse(&args(&format!("run {COMMON} --age-max-s 5")), true),
        Ok(Command::Run { .. })
    ));
    assert!(USAGE.contains("skyzfs-agent run "));
    // The usage's N names the bounds that `--keep` takes and its
    // default, and says N+1 are kept between rounds.
    assert!(USAGE.contains(&format!(
        "from 1 to {} ({} by",
        crate::record::KEEP_MAX,
        crate::engine::KEEP_DEFAULT
    )));
    assert!(USAGE.contains("so N+1 are kept between rounds"));
}

#[test]
fn the_usage_says_forget_destroys_nothing() {
    // `forget` changes the record alone; the usage says so, and that a
    // person destroys the local snapshots before it whether snap/T is
    // kept or deleted (the lead's rulings on #184's readings and its
    // review's L1). Its command line and its exit line are there (G5).
    assert!(USAGE.contains("forget destroys nothing"), "{USAGE}");
    assert!(USAGE.contains("keeps snap/T or deletes it"), "{USAGE}");
    assert!(
        USAGE.contains("either way destroys pool@T and every member's @T"),
        "{USAGE}"
    );
    assert!(
        USAGE.contains("skyzfs-agent forget  --name T --dir DIR\n"),
        "{USAGE}"
    );
    assert!(USAGE.contains("forget: 0 forgotten, 1 not"), "{USAGE}");
}

#[test]
fn a_command_line_the_program_does_not_take_is_a_usage_error() {
    let rows = [
        ("", "no command"),
        ("snapshot --dir /d", "no command"),
        ("publish", "--volume is needed"),
        (
            "publish --volume /v --run /r --device /d --pool tank",
            "--dir is needed",
        ),
        ("record", "--dir is needed"),
        ("record --dir", "--dir needs a value"),
        ("record --dir=", "--dir needs a value"),
        ("record --dir /d --dir /e", "--dir is given twice"),
        ("record --dir /d stray", "is not an option"),
        // S3 of #149's review: the next option is not a value.
        (
            "record --dir --d",
            "--dir needs a value, not the option --d",
        ),
        (
            "record --dir /d --pool tank",
            "record takes no option --pool",
        ),
        ("forget --dir /d", "--name is needed"),
        ("forget --name t", "--dir is needed"),
        (
            "forget --name t --dir /d --pool tank",
            "forget takes no option --pool",
        ),
        (
            "forget --name t --dir /d --give-up",
            "forget takes no option --give-up",
        ),
    ];
    for (line, want) in rows {
        let why = refused(line, false);
        assert!(why.contains(want), "{line:?}: {why:?}, not {want:?}");
    }
    let with = |rest: &str| format!("{rest} {COMMON}");
    let rows = [
        (
            with("settle --expiry-s 60"),
            "settle takes no option --expiry-s",
        ),
        (with("publish --expiry-s 0"), "at least 1"),
        (with("publish --expiry-s 3601"), "at most 3600 s"),
        (with("publish --limit-s -1"), "at least 1"),
        (with("publish --limit-s 1.5"), "at least 1"),
        (with("recover --name t"), "one of --give-up and --retry"),
        (
            with("recover --name t --give-up --retry"),
            "one of --give-up and --retry",
        ),
        (with("recover --give-up"), "--name is needed"),
        (
            with("recover --name t --retry=yes"),
            "--retry takes no value",
        ),
        (with("publish --name t"), "publish takes no option --name"),
        (
            with("recover --name --give-up --retry"),
            "--name needs a value, not the option --give-up",
        ),
        (
            "publish --volume --run /r --device /d --pool tank --dir /a".into(),
            "--volume needs a value, not the option --run",
        ),
    ];
    for (line, want) in rows {
        let why = refused(&line, false);
        assert!(why.contains(want), "{line:?}: {why:?}, not {want:?}");
    }
    assert_eq!(
        parse(&args(&format!("publish {COMMON} --expiry-s 3600")), false).map(|c| match c {
            Command::Publish(run) => run.expiry,
            _ => None,
        }),
        Ok(Some(EXPIRY_MAX))
    );
}

/// Mutant: a test hook taken by a build without the feature, or refused
/// by one with it.
#[test]
fn the_test_hooks_are_taken_only_by_a_build_with_them() {
    let hooks = [
        "--kill-at asked:after",
        "--trace-points /t",
        "--assist-after-s 2",
        "--age-max-s 60",
    ];
    for hook in hooks {
        let line = format!("settle {COMMON} {hook}");
        let why = refused(&line, false);
        assert!(why.contains("test hook"), "{line:?}: {why:?}");
    }
    let line = format!("settle {COMMON} {}", hooks.join(" "));
    assert_eq!(
        parse(&args(&line), true),
        Ok(Command::Settle(Run {
            hooks: Hooks {
                kill_at: Some(KillAt {
                    point: Point {
                        effect: Effect::Asked,
                        after: true
                    },
                    nth: 1
                }),
                trace_points: Some("/t".into()),
                assist_after: Some(Duration::from_secs(2)),
                age_max: Some(Duration::from_secs(60)),
            },
            ..run()
        }))
    );
    assert!(refused("record --dir /d --trace-points /t", true).contains("record takes no option"));
}

#[test]
fn a_kill_point_names_an_effect_a_side_and_a_reach() {
    let at = |effect, after, nth| KillAt {
        point: Point { effect, after },
        nth,
    };
    assert_eq!(kill_at("asked:after"), Ok(at(Effect::Asked, true, 1)));
    assert_eq!(
        kill_at("Release:before:3"),
        Ok(at(Effect::Release, false, 3))
    );
    assert_eq!(kill_at("STOP:after:1"), Ok(at(Effect::Stop, true, 1)));
    for bad in [
        "",
        "asked",
        "asked:during",
        "unwind:after",
        "asked:after:0",
        "asked:after:x",
        "asked:after:2:1",
    ] {
        assert!(kill_at(bad).is_err(), "{bad:?}");
    }
    assert_eq!(
        kill_line(&at(Effect::Asked, true, 2)),
        "skyzfs-agent: test hook --kill-at: killed at asked after (2)\n"
    );
}

/// A writer whose bytes a test reads, shared with the program.
#[derive(Clone, Default)]
struct Shared(Rc<RefCell<Vec<u8>>>);

impl Shared {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.borrow()).into_owned()
    }
}

impl Write for Shared {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A writer that fails.
struct Broken;

impl Write for Broken {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::Error::other("the disk is full"))
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Mutant: the trace written after the kill, a reach counted at other
/// points, a kill at a reach other than the Nth, or a trace that fails
/// let the engine go on.
#[test]
fn the_points_trace_then_kill_at_the_nth_reach() {
    let point = |effect, after| Point { effect, after };
    let trace = Shared::default();
    let died = Shared::default();
    let clock = Rc::new(RefCell::new(100u64));
    let mut hooked = points(
        Some(KillAt {
            point: point(Effect::Hold, false),
            nth: 2,
        }),
        Some(Box::new(trace.clone())),
        {
            let clock = clock.clone();
            move || {
                *clock.borrow_mut() += 1;
                *clock.borrow()
            }
        },
        {
            let (died, trace) = (died.clone(), trace.clone());
            move |line: &str| {
                // The point is in the trace before the kill.
                let traced = trace.text().lines().count();
                let _ = write!(died.clone(), "{traced} {line}");
            }
        },
        Box::new(io::sink()),
    )
    .expect("points");
    assert!(!hooked(point(Effect::Enrol, false), ""));
    assert!(!hooked(point(Effect::Hold, false), "skz-a"));
    assert!(!hooked(point(Effect::Hold, true), "skz-a"));
    assert_eq!(died.text(), "");
    assert!(!hooked(point(Effect::Hold, false), "skz-b"));
    assert_eq!(
        died.text(),
        "4 skyzfs-agent: test hook --kill-at: killed at hold before (2)\n"
    );
    assert!(!hooked(point(Effect::Hold, false), "skz-b"));
    assert_eq!(died.text().lines().count(), 1, "killed once");
    assert_eq!(
        trace.text(),
        "101\tenrol\tbefore\t\n\
         102\thold\tbefore\tskz-a\n\
         103\thold\tafter\tskz-a\n\
         104\thold\tbefore\tskz-b\n\
         105\thold\tbefore\tskz-b\n"
    );
    let err = Shared::default();
    let mut broken = points(
        None,
        Some(Box::new(Broken)),
        || 0,
        |_: &str| {},
        Box::new(err.clone()),
    )
    .expect("points");
    assert!(broken(point(Effect::Ask, false), "skz-a"));
    assert!(err.text().contains("the disk is full"), "{}", err.text());
    assert!(points(None, None, || 0, |_: &str| {}, Box::new(io::sink())).is_none());
}

/// The `not-whole` line (T11, N12 and N13 of #153's review): its word,
/// the datasets that broke the last take, at most
/// [`NOT_WHOLE_NAMED`] of them and the count of the others, each name
/// read as one where it holds a space.
#[test]
fn a_not_whole_report_names_its_datasets() {
    let line = |names: Vec<String>| report_line("skz-t", &Report::NotWhole(names));
    let given_up = "skyzfs-agent: report skz-t not-whole: given up after its takes in a row \
         were not one whole take of the pool or not as read before them";
    assert_eq!(
        outcome_line("skz-t", &Outcome::Abandoned(Why::NotWhole)),
        "abandoned skz-t not-whole\n"
    );
    assert_eq!(
        line(Vec::new()),
        format!("{given_up}; the datasets are not known\n")
    );
    assert_eq!(
        line(vec!["tank/a b".into(), "tank/c".into()]),
        format!("{given_up}; datasets: tank/a b, tank/c\n")
    );
    let names = |n: usize| (0..n).map(|i| format!("tank/d {i}")).collect::<Vec<_>>();
    let shown = names(NOT_WHOLE_NAMED).join(", ");
    assert_eq!(
        line(names(NOT_WHOLE_NAMED)),
        format!("{given_up}; datasets: {shown}\n")
    );
    assert_eq!(
        line(names(NOT_WHOLE_NAMED + 1)),
        format!("{given_up}; datasets: {shown}; and 1 more\n")
    );
    assert_eq!(
        line(names(NOT_WHOLE_NAMED + 37)),
        format!("{given_up}; datasets: {shown}; and 37 more\n")
    );
    assert_eq!(NOT_WHOLE_NAMED, 20);
}

/// Mutant: two outcomes or reasons printed alike, or two exit codes the
/// same.
#[test]
fn each_outcome_report_and_exit_is_told_apart() {
    let whys = [
        Why::ManifestLost,
        Why::ManifestTooLarge,
        Why::Destroyed,
        Why::Replaced,
        Why::Premise,
        Why::NameTaken,
        Why::Rewound,
        Why::NoProgress,
        Why::TooOld,
        Why::Stopped,
        Why::Person,
        Why::NotWhole,
    ];
    let words: std::collections::BTreeSet<&str> = whys.iter().map(|&w| why_word(w)).collect();
    assert_eq!(words.len(), whys.len());
    assert_eq!(
        outcome_line("skz-t", &Outcome::Published([0xc0; 32])),
        format!("snap/skz-t {}\n", "c0".repeat(32))
    );
    assert_eq!(
        outcome_line("skz-t", &Outcome::Abandoned(Why::TooOld)),
        "abandoned skz-t too-old\n"
    );
    assert_eq!(
        outcome_line("skz-t", &Outcome::Stopped("why".into())),
        "stopped skz-t why\n"
    );
    let reports = [
        (Report::SnapshotGone, "snapshot-gone:"),
        (Report::NoProgress(3), "no-progress 3:"),
        (Report::Refused(Code::Rewound), "refused rewound:"),
        (Report::HeldAway, "held-away:"),
        (Report::NotWhole(Vec::new()), "not-whole:"),
        (Report::NotWhole(vec!["tank/a b".into()]), "not-whole:"),
        (
            Report::Unreadable("zfs get: exit 1:\ncannot open 'x'\n\nmore".into()),
            "unreadable:",
        ),
        (Report::NotSent(12_345), "not-sent 12345:"),
    ];
    for (report, word) in reports {
        let line = report_line("skz-t", &report);
        assert!(
            line.starts_with(&format!("skyzfs-agent: report skz-t {word}")),
            "{line:?}"
        );
        assert!(
            line.ends_with('\n') && line.lines().count() == 1,
            "{line:?}"
        );
    }
    let codes = [
        exit::PUBLISHED,
        exit::ERROR,
        exit::USAGE,
        exit::ABANDONED,
        exit::STOPPED,
        exit::PREMISE,
        exit::RECORD,
        exit::UNSETTLED,
        exit::HELD,
    ];
    let distinct: std::collections::BTreeSet<i32> = codes.into_iter().collect();
    assert_eq!(distinct.len(), codes.len());
    for code in codes {
        assert!(
            USAGE.contains(&format!("{code} ")),
            "{code} is not in the usage"
        );
    }
}

#[test]
fn settle_exits_by_the_worst_outcome() {
    let o = |outcome: Outcome| ("skz-t".to_string(), outcome);
    let published = o(Outcome::Published([0; 32]));
    let abandoned = o(Outcome::Abandoned(Why::Person));
    let stopped = o(Outcome::Stopped(String::new()));
    assert_eq!(worst(&[], false), exit::PUBLISHED);
    assert_eq!(
        worst(std::slice::from_ref(&published), false),
        exit::PUBLISHED
    );
    assert_eq!(
        worst(&[published.clone(), abandoned.clone()], false),
        exit::ABANDONED
    );
    assert_eq!(
        worst(
            &[stopped.clone(), abandoned.clone(), published.clone()],
            false
        ),
        exit::STOPPED
    );
    assert_eq!(
        worst(&[published, abandoned, stopped], true),
        exit::UNSETTLED
    );
    assert_eq!(exit_of(None), exit::UNSETTLED);
    let corrupt = crate::record::Corrupt::Hash;
    assert_eq!(exit_of_error(&Error::Corrupt(corrupt)), exit::RECORD);
    assert_eq!(exit_of_error(&Error::Volume([1; 16])), exit::RECORD);
    assert_eq!(exit_of_error(&Error::Unmarked(vec![])), exit::RECORD);
    assert_eq!(
        exit_of_error(&Error::Premise(crate::zfs::Refusal::Checkpoint)),
        exit::PREMISE
    );
    assert_eq!(exit_of_error(&Error::Unsettled(vec![])), exit::UNSETTLED);
    assert_eq!(exit_of_error(&Error::Full(None)), exit::ERROR);
    assert_eq!(exit_of_error(&Error::NotUnderWay("t".into())), exit::ERROR);
}

const REMOTE: &str = "skyzfs-remote 1\nendpoint http://127.0.0.1:9000\nbucket volumes\n\
                      volume pg-data\nid 01ARZ3NDEKTSV4RRFFQ69G5FAV\n";

/// The id's bytes were computed apart from this code, from the ULID's
/// alphabet. Mutant: the bytes least significant first, a character
/// misread, or a file of another shape read.
#[test]
fn the_volume_s_id_is_its_ulid_most_significant_first() {
    let want = skyzfs_control::unhex::<16>("01563e3ab5d3d6764c61efb99302bd5b").expect("hex");
    assert_eq!(volume_id(REMOTE.as_bytes()), Ok(want));
    let lower = REMOTE.replace("01ARZ3NDEKTSV4RRFFQ69G5FAV", "01arz3ndektsv4rrffq69g5fav");
    assert_eq!(volume_id(lower.as_bytes()), Ok(want));
    let most = REMOTE.replace("01ARZ3NDEKTSV4RRFFQ69G5FAV", "7ZZZZZZZZZZZZZZZZZZZZZZZZZ");
    assert_eq!(volume_id(most.as_bytes()), Ok([0xff; 16]));
    let bad = [
        REMOTE.replace("skyzfs-remote 1", "skyzfs-remote 2"),
        REMOTE.trim_end().to_string(),
        format!("{REMOTE}extra\n"),
        REMOTE.replace("bucket volumes\n", ""),
        REMOTE.replace("bucket", "pail"),
        REMOTE.replace("01ARZ3NDEKTSV4RRFFQ69G5FAV", "01ARZ3NDEKTSV4RRFFQ69G5FA"),
        REMOTE.replace("01ARZ3NDEKTSV4RRFFQ69G5FAV", "01ARZ3NDEKTSV4RRFFQ69G5FAU"),
        REMOTE.replace("01ARZ3NDEKTSV4RRFFQ69G5FAV", "81ARZ3NDEKTSV4RRFFQ69G5FAV"),
        REMOTE.replace("id 01ARZ3NDEKTSV4RRFFQ69G5FAV", "id "),
    ];
    for file in bad {
        assert!(volume_id(file.as_bytes()).is_err(), "{file:?}");
    }
    assert!(volume_id(&[0xff, b'\n']).is_err());
}

/// M4.5f step f5: the file `remote` as `skyzfsd` writes it, each version,
/// plain and encrypted, from the fixtures in `tests/fixtures/remote`
/// (which `skyzfsd`'s test `the_readers_of_the_file_take_what_this_daemon_writes`
/// holds to its writer): the id is the line `id`'s ULID in each. Version
/// 2 is six lines, the last `encryption` and a value; one with five, an
/// empty `encryption`, a line after it, or version 3 is refused.
#[test]
fn the_volume_s_id_is_read_from_each_version_skyzfsd_writes() {
    let fixtures =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/remote");
    let want = ulid("0XX0D00GKE92KSGBWBYKVXBQ25")
        .expect("the fixtures' id")
        .to_be_bytes();
    for name in ["v1", "v2-plain", "v2-encrypted"] {
        let bytes = std::fs::read(fixtures.join(name)).expect("a fixture");
        assert_eq!(volume_id(&bytes), Ok(want), "{name}");
    }
    let v2 = std::fs::read_to_string(fixtures.join("v2-encrypted")).expect("a fixture");
    let line = v2.lines().last().expect("a line").to_string();
    let bad = [
        v2.replace(&format!("{line}\n"), ""),
        v2.replace(&line, "encryption"),
        v2.replace(&line, "encryption "),
        v2.replace(&line, "cipher none"),
        format!("{v2}extra\n"),
        v2.replace("skyzfs-remote 2", "skyzfs-remote 3"),
        v2.replace("skyzfs-remote 2", "skyzfs-remote 1"),
        v2.trim_end().to_string(),
    ];
    for file in bad {
        assert!(volume_id(file.as_bytes()).is_err(), "{file:?}");
    }
}

fn taken(group: u64) -> Taken {
    Taken {
        group,
        members: vec![Member {
            name: "tank".into(),
            snapshot_guid: 7,
        }],
        manifest_len: 99,
        manifest_hash: [0x4d; 32],
    }
}

/// The dump of a record with a publish in each phase, written out
/// whole: the rigs parse these lines.
#[test]
fn the_record_is_dumped_one_line_a_fact() {
    let publish = |name: &str, phase: Phase, person| Publish {
        name: name.into(),
        count: Count {
            attachment: [1; 16],
            state: [2; 16],
            after: 5,
            load_guid: 9,
        },
        held: !matches!(phase, Phase::Intent),
        phase,
        attempts: 2,
        stalls: 1,
        begun_ms: 1000,
        person,
    };
    let record = Record {
        volume: [0xab; 16],
        enrolled: Some(Enrolled {
            pool: "tank".into(),
            pool_guid: 11,
            leaf_guid: 12,
        }),
        under_way: vec![
            publish("skz-a", Phase::Intent, None),
            publish("skz-b", Phase::Held(taken(40)), Some(Person::GiveUp)),
            publish(
                "skz-c",
                Phase::Asked {
                    taken: taken(41),
                    asked_ms: 2000,
                    held_until_ms: 3000,
                },
                Some(Person::Stopped),
            ),
            publish(
                "skz-d",
                Phase::Done {
                    taken: taken(42),
                    commit: [0xc0; 32],
                },
                None,
            ),
        ],
        abandoned: vec![
            Abandoned {
                name: "skz-z".into(),
                why: Why::NameTaken,
                at_ms: 500,
                left: Left::Nothing,
            },
            Abandoned {
                name: "skz-y".into(),
                why: Why::Person,
                at_ms: 501,
                left: Left::Unknown,
            },
            Abandoned {
                name: "skz-x".into(),
                why: Why::TooOld,
                at_ms: 502,
                left: Left::Members(vec![member("tank", 1), member("tank/a", 2)]),
            },
        ],
        published: [
            None,
            Some(Retire::Ref),
            Some(Retire::Members),
            Some(Retire::Other),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, retire)| Published {
            name: format!("skz-p{i}"),
            commit: [0xc1; 32],
            group: 60 + i as u64,
            members: vec![member("tank", 3); i],
            at_ms: 600 + i as u64,
            retire,
        })
        .collect(),
        stuck: vec![Stuck {
            name: "skz-s".into(),
            members: vec![member("tank", 4), member("tank/a", 5)],
            at_ms: 700,
        }],
    };
    let h = "4d".repeat(32);
    let c = "c0".repeat(32);
    let p = "c1".repeat(32);
    let want = format!(
        "volume {}\n\
         enrolled tank pool_guid=11 leaf_guid=12\n\
         publish skz-a phase=intent count=5 group=- stalls=1 attempts=2 held=no asked_ms=- held_until_ms=- manifest=- commit=- person=- begun_ms=1000\n\
         publish skz-b phase=held count=5 group=40 stalls=1 attempts=2 held=yes asked_ms=- held_until_ms=- manifest={h} commit=- person=give-up begun_ms=1000\n\
         publish skz-c phase=asked count=5 group=41 stalls=1 attempts=2 held=yes asked_ms=2000 held_until_ms=3000 manifest={h} commit=- person=stopped begun_ms=1000\n\
         publish skz-d phase=done count=5 group=42 stalls=1 attempts=2 held=yes asked_ms=- held_until_ms=- manifest={h} commit={c} person=- begun_ms=1000\n\
         abandoned skz-z why=name-taken at_ms=500 left=nothing\n\
         abandoned skz-y why=person at_ms=501 left=unknown\n\
         abandoned skz-x why=too-old at_ms=502 left=members:2\n\
         published skz-p0 commit={p} group=60 members=0 at_ms=600 retire=-\n\
         published skz-p1 commit={p} group=61 members=1 at_ms=601 retire=ref\n\
         published skz-p2 commit={p} group=62 members=2 at_ms=602 retire=members\n\
         published skz-p3 commit={p} group=63 members=3 at_ms=603 retire=other\n\
         stuck skz-s members=2 at_ms=700\n",
        "ab".repeat(16)
    );
    assert_eq!(dump(&Loaded::Present(record)), Ok(want));
    let empty = Record::new([0; 16]);
    assert_eq!(
        dump(&Loaded::Present(empty)),
        Ok(format!("volume {}\nenrolled -\n", "00".repeat(16)))
    );
    assert_eq!(dump(&Loaded::Absent), Ok("absent\n".into()));
    assert!(dump(&Loaded::Corrupt(crate::record::Corrupt::Hash))
        .is_err_and(|why| why.contains("corrupt")));
}

/// A member `name` whose snapshot's GUID is `guid`.
fn member(name: &str, guid: u64) -> Member {
    Member {
        name: name.into(),
        snapshot_guid: guid,
    }
}

/// The fake daemon with `look` blind: a `done` is never confirmed.
struct Blind(FakeDaemon);

impl Daemon for Blind {
    fn ask(&mut self, request: &Request, manifest: &[u8]) -> io::Result<Reply> {
        let reply = self.0.ask(request, manifest)?;
        Ok(match request {
            Request::Look(_) => Reply::Absent,
            _ => reply,
        })
    }
    fn device(&mut self) -> io::Result<u64> {
        self.0.device()
    }

    fn failure(&mut self) -> io::Result<Option<Noted>> {
        self.0.failure()
    }
}

fn agent_on<D: Daemon>(
    world: &Rc<RefCell<World>>,
    daemon: D,
    keep: &MemKeep,
) -> Agent<FakeZfs, D, MemKeep, FakeClock> {
    Agent::new(
        FakeZfs(world.clone()),
        daemon,
        keep.clone(),
        FakeClock(world.clone()),
        VOLUME,
        POOL,
    )
    .expect("the agent")
}

const LIMIT: Duration = Duration::from_secs(3 * 3600);

/// What [`execute`] gave: the exit code, standard output and error. The
/// outcome lines reach standard output by the agent's outcome sink, as
/// [`wired`] sets it, in the order they are made.
fn executed<D: Daemon>(
    agent: &mut Agent<FakeZfs, D, MemKeep, FakeClock>,
    task: &Task,
    limit: Duration,
) -> (i32, String, String) {
    let (mut out, mut err) = (Shared::default(), Shared::default());
    let mut told = out.clone();
    agent.set_outcome_sink(Box::new(move |name, outcome| {
        let _ = told.write_all(outcome_line(name, outcome).as_bytes());
    }));
    let code = execute(agent, task, limit, &mut out, &mut err);
    (code, out.text(), err.text())
}

/// Mutant: a publish's exit code taken from another publish, an
/// unsettled publish exiting 0, or an outcome line not printed.
#[test]
fn publish_prints_snap_t_and_its_commit_and_exits_zero() {
    let world = World::new(Mode::Busy);
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
    let (code, out, err) = executed(&mut agent, &Task::Publish, LIMIT);
    assert_eq!((code, err.as_str()), (exit::PUBLISHED, ""), "{out}");
    let (t, commit) = {
        let world = world.borrow();
        let (t, row) = world.refs.iter().next().expect("published");
        (t.clone(), row.commit)
    };
    let line = format!("snap/{t} {}\n", hex(&commit));
    assert_eq!(out, line);
    // Settled with nothing under way: each outcome was told once, as it
    // was made (S1 of #149's review), and the exit is still by them.
    let (code, out, _) = executed(&mut agent, &Task::Settle, LIMIT);
    assert_eq!((code, out.as_str()), (exit::PUBLISHED, ""));
}

#[test]
fn a_publish_still_under_way_at_the_limit_exits_unsettled() {
    let world = World::new(Mode::Busy);
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
    let (code, out, _) = executed(&mut agent, &Task::Publish, Duration::ZERO);
    assert_eq!(code, exit::UNSETTLED);
    let t = agent.record().under_way[0].name.clone();
    assert_eq!(out, format!("unsettled {t}\n"));
    let (code, _, _) = executed(&mut agent, &Task::Settle, Duration::ZERO);
    assert_eq!(code, exit::UNSETTLED);
    let (code, out, _) = executed(&mut agent, &Task::Settle, LIMIT);
    assert_eq!(code, exit::PUBLISHED);
    assert!(out.starts_with(&format!("snap/{t} ")), "{out}");
}

/// Stopped for a person, then recovered: given up by a person, a
/// publish made is still published; retried, it is published. And
/// `recover` of a name not under way is an error.
#[test]
fn a_stop_for_a_person_exits_stopped_until_recovered() {
    let world = World::new(Mode::Busy);
    let keep = MemKeep::default();
    let mut blind = agent_on(&world, Blind(FakeDaemon(world.clone())), &keep);
    let (code, out, _) = executed(&mut blind, &Task::Publish, LIMIT);
    assert_eq!(code, exit::STOPPED, "{out}");
    let t = blind.record().under_way[0].name.clone();
    assert!(out.starts_with(&format!("stopped {t} ")), "{out}");
    drop(blind);
    // A new publish exits by its own outcome, not by the stop beside it;
    // `settle` exits by the worst.
    let mut again = agent_on(&world, FakeDaemon(world.clone()), &keep);
    let (code, out, _) = executed(&mut again, &Task::Publish, LIMIT);
    assert_eq!(code, exit::PUBLISHED, "{out}");
    assert!(out.starts_with(&format!("stopped {t} ")), "{out}");
    assert_eq!(
        out.lines().filter(|l| l.starts_with("snap/")).count(),
        1,
        "{out}"
    );
    let mut again = agent_on(&world, FakeDaemon(world.clone()), &keep);
    let (code, _, _) = executed(&mut again, &Task::Settle, LIMIT);
    assert_eq!(code, exit::STOPPED);
    let (code, _, err) = executed(
        &mut again,
        &Task::Recover("skz-none".into(), Choice::Retry),
        LIMIT,
    );
    assert_eq!(code, exit::ERROR);
    assert!(err.contains("no publish skz-none is under way"), "{err}");
    let (code, out, _) = executed(&mut again, &Task::Recover(t.clone(), Choice::GiveUp), LIMIT);
    assert_eq!(code, exit::PUBLISHED, "{out}");
    assert!(out.contains(&format!("snap/{t} ")), "{out}");
}

/// A person's give-up of a publish whose request pends exits abandoned.
#[test]
fn a_person_s_give_up_exits_abandoned() {
    let world = World::new(Mode::Busy);
    world.borrow_mut().lag_ms = 365 * 24 * 3_600_000;
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
    let (code, _, _) = executed(&mut agent, &Task::Publish, Duration::from_secs(60));
    assert_eq!(code, exit::UNSETTLED);
    let t = agent.record().under_way[0].name.clone();
    let (code, out, _) = executed(&mut agent, &Task::Recover(t.clone(), Choice::GiveUp), LIMIT);
    assert_eq!(code, exit::ABANDONED, "{out}");
    assert_eq!(out, format!("abandoned {t} person\n"));
    assert!(world.borrow().refs.is_empty());
}

/// A publish whose name a person took in one member between the intent
/// and the snapshot is made under the next name, and `publish` exits by
/// the outcome of that name (D2 of #149's review). The rows take one
/// name, and two: the publish is renamed twice. Mutants: the exit looked
/// up by the name begun, which has no outcome (exit 7); one rename
/// followed and not the next.
#[test]
fn a_publish_made_under_its_next_name_exits_by_its_outcome() {
    for names in [1, 2] {
        let world = World::new(Mode::Busy);
        let keep = MemKeep::default();
        let taken = Rc::new(RefCell::new(Vec::<String>::new()));
        let hook = {
            let (world, taken) = (world.clone(), taken.clone());
            move |point: Point, at: &str| {
                let mut taken = taken.borrow_mut();
                if point.effect == Effect::Intent
                    && point.after
                    && taken.len() < names
                    && !taken.iter().any(|t| t == at)
                {
                    taken.push(at.to_string());
                    let mut world = world.borrow_mut();
                    let pool = world.pool.as_mut().expect("the pool");
                    let snap = crate::engine::fake::Snap {
                        guid: 0xdead,
                        createtxg: pool.txg,
                        holds: std::collections::BTreeSet::new(),
                        held_in: None,
                    };
                    pool.snaps.insert(format!("{POOL}/db@{at}"), snap);
                }
                false
            }
        };
        let mut agent =
            agent_on(&world, FakeDaemon(world.clone()), &keep).with_points(Box::new(hook));
        let (code, out, err) = executed(&mut agent, &Task::Publish, LIMIT);
        let taken = taken.borrow().clone();
        assert_eq!(taken.len(), names, "{names} names: {taken:?}");
        assert_eq!(
            (code, err.as_str()),
            (exit::PUBLISHED, ""),
            "{names} names: {out}"
        );
        assert_eq!(out.lines().count(), 1, "{names} names: {out}");
        let made = out
            .strip_prefix("snap/")
            .and_then(|o| o.split(' ').next())
            .expect("a snap/ line");
        assert!(
            !taken.iter().any(|t| t == made),
            "{names} names: {made} {taken:?}"
        );
        assert!(
            world.borrow().refs.contains_key(made),
            "{names} names: {made}"
        );
    }
}

/// `settle` and `publish` in a mistyped `--dir`, beside a publish held
/// from the right one: each exits 6 and names the marker, and the hold
/// stays (L4 of #149's review).
#[test]
fn a_mistyped_directory_exits_record_and_releases_nothing() {
    let world = World::new(Mode::Busy);
    world.borrow_mut().lag_ms = 365 * 24 * 3_600_000;
    let right = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &right);
    let (code, _, _) = executed(&mut agent, &Task::Publish, Duration::from_secs(60));
    assert_eq!(code, exit::UNSETTLED);
    let held = crate::engine::fake::holds(&world.borrow());
    assert!(!held.is_empty());
    let mistyped = MemKeep::default();
    for task in [Task::Settle, Task::Publish] {
        let mut agent = agent_on(&world, FakeDaemon(world.clone()), &mistyped);
        let (code, out, err) = executed(&mut agent, &task, LIMIT);
        assert_eq!((code, out.as_str()), (exit::RECORD, ""), "{task:?}: {err}");
        assert!(err.contains("no agent's marker"), "{err}");
        assert_eq!(crate::engine::fake::holds(&world.borrow()), held);
    }
    assert!(mistyped.0.borrow().record.is_none());
}

/// The test hooks and the expiry reach the engine. Mutant: one dropped.
#[test]
fn the_run_s_settings_reach_the_agent() {
    let asked_at = |world: &Rc<RefCell<World>>, run: &Run| {
        let keep = MemKeep::default();
        let stop = |p: Point, _: &str| {
            p == Point {
                effect: Effect::Asked,
                after: true,
            }
        };
        let mut agent = configured(agent_on(world, FakeDaemon(world.clone()), &keep), run)
            .with_points(Box::new(stop));
        let (code, _, err) = executed(&mut agent, &Task::Publish, LIMIT);
        assert_eq!(code, exit::ERROR, "{err}");
        match agent.record().under_way[0].phase {
            Phase::Asked {
                asked_ms,
                held_until_ms,
                ..
            } => (agent, asked_ms, held_until_ms),
            ref other => panic!("{other:?}"),
        }
    };
    // The expiry: held until the acceptance, plus it, plus the margin.
    let world = World::new(Mode::Busy);
    let expiry = Run {
        expiry: Some(Duration::from_secs(120)),
        ..run()
    };
    let (_, asked, until) = asked_at(&world, &expiry);
    let margin = u64::try_from(crate::plan::HOLD_MARGIN.as_millis()).expect("ms");
    assert_eq!(until - asked, 120_000 + margin);
    // The time before a sync: on an idle pool, the first is that long
    // after the acceptance.
    let world = World::new(Mode::Idle);
    world.borrow_mut().lag_ms = 365 * 24 * 3_600_000;
    let quick = Run {
        hooks: Hooks {
            assist_after: Some(Duration::from_secs(2)),
            ..Hooks::default()
        },
        ..run()
    };
    let (mut agent, asked, _) = asked_at(&world, &quick);
    let agent = agent_on(
        &world,
        FakeDaemon(world.clone()),
        &MemKeep(agent.parts().2 .0.clone()),
    );
    let mut agent = configured(agent, &quick);
    let _ = executed(&mut agent, &Task::Settle, Duration::from_secs(30));
    // Not sooner than it, and well before the default's ten seconds (the
    // restarted agent's rounds are a tick apart).
    let first = world.borrow().synced_at.first().copied().expect("a sync");
    assert!(
        (asked + 2_000..asked + 10_000).contains(&first),
        "{} ms after the acceptance",
        first - asked
    );
    // The bound on age.
    let world = World::new(Mode::Busy);
    world.borrow_mut().lag_ms = 365 * 24 * 3_600_000;
    let old = Run {
        hooks: Hooks {
            age_max: Some(Duration::from_secs(1)),
            ..Hooks::default()
        },
        ..run()
    };
    let mut agent = configured(
        agent_on(&world, FakeDaemon(world.clone()), &MemKeep::default()),
        &old,
    );
    // Well within the default bound (two hours): without the setting
    // the publish would still be under way at the limit.
    let (code, out, _) = executed(&mut agent, &Task::Publish, Duration::from_secs(600));
    assert_eq!(code, exit::ABANDONED, "{out}");
    assert!(out.ends_with(" too-old\n"), "{out}");
}

/// The time on the fake world's clock that does not step.
fn mono(world: &Rc<RefCell<World>>) -> u64 {
    world.borrow().now_ms - crate::engine::fake::EPOCH_MS
}

/// What [`schedule`] gave, with the outcome lines told to the same
/// standard output, as [`wired`] tells them: the exit code, standard
/// output and error. `go` is asked as `run` asks it.
fn scheduled<D: Daemon, K: Keep>(
    agent: &mut Agent<FakeZfs, D, K, FakeClock>,
    every: Duration,
    go: &mut dyn FnMut() -> bool,
) -> (i32, String, String) {
    scheduled_kept(agent, every, Kept::default(), go)
}

/// [`scheduled`], with retention keeping what `kept` says.
fn scheduled_kept<D: Daemon, K: Keep>(
    agent: &mut Agent<FakeZfs, D, K, FakeClock>,
    every: Duration,
    kept: Kept,
    go: &mut dyn FnMut() -> bool,
) -> (i32, String, String) {
    let (mut out, mut err) = (Shared::default(), Shared::default());
    let mut told = out.clone();
    agent.set_outcome_sink(Box::new(move |name, outcome| {
        let _ = told.write_all(outcome_line(name, outcome).as_bytes());
    }));
    let code = schedule(agent, every, kept, go, &mut out, &mut err);
    (code, out.text(), err.text())
}

/// `go` that says yes until the fake clock reaches `until_ms` on the
/// clock that does not step.
fn until(world: &Rc<RefCell<World>>, until_ms: u64) -> impl FnMut() -> bool {
    let world = world.clone();
    move || mono(&world) < until_ms
}

/// The round lines of `out`.
fn rounds(out: &str) -> Vec<&str> {
    out.lines().filter(|l| l.starts_with("round ")).collect()
}

/// The value of `key=` in a round line.
fn field<'a>(line: &'a str, key: &str) -> &'a str {
    line.split(' ')
        .find_map(|word| word.strip_prefix(key)?.strip_prefix('='))
        .unwrap_or_else(|| panic!("{key} in {line:?}"))
}

/// The count of children left running past their limit is the
/// process's (the lead's ruling on the cap of #147's L3): `run` is one
/// process for all its rounds, so a round neither starts the count again
/// nor gives it back. With the count at its most, rounds 1 and 2 have
/// their commands refused ([`STUCK`](crate::host::STUCK)); the count let
/// go before round 3, round 3 runs its commands (on this machine they
/// fail as they may: no pool is there). The agent here runs on the
/// machine's own [`System`](crate::host::System), and only its daemon,
/// record and clock are fakes.
///
/// Mutant: the count started again at each round.
#[test]
fn run_holds_the_count_of_children_left_running_across_its_rounds() {
    use crate::host::{stuck, System, STUCK, STUCK_MAX, STUCK_NOW};
    use crate::zfs::cli::{Limits, ZfsCli};
    use std::cell::Cell;
    use std::sync::atomic::Ordering;

    /// Gives the count back at its drop, should the test end before it
    /// did, so that no other test meets it held.
    struct Holding(Rc<Cell<bool>>);
    impl Drop for Holding {
        fn drop(&mut self) {
            if !self.0.replace(true) {
                STUCK_NOW.fetch_sub(STUCK_MAX, Ordering::SeqCst);
            }
        }
    }

    let _runs = crate::host::runs();
    // The children of the host's tests, killed, are reaped.
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while stuck() != 0 && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(stuck(), 0, "children of other tests left counted");
    let world = World::new(Mode::Busy);
    let mut agent = Agent::new(
        ZfsCli::new(System, Limits::default()),
        FakeDaemon(world.clone()),
        MemKeep::default(),
        FakeClock(world.clone()),
        VOLUME,
        POOL,
    )
    .expect("the agent");
    STUCK_NOW.fetch_add(STUCK_MAX, Ordering::SeqCst);
    let given_back = Rc::new(Cell::new(false));
    let holding = Holding(given_back.clone());
    // Rounds at 0, 60 and 120 s on the fake clock; the count given back
    // between the second and the third.
    let start = mono(&world);
    let mut go = {
        let world = world.clone();
        move || {
            let now = mono(&world) - start;
            if now >= 90_000 && !given_back.replace(true) {
                STUCK_NOW.fetch_sub(STUCK_MAX, Ordering::SeqCst);
            }
            now < 150_000
        }
    };
    let (mut out, mut err) = (Shared::default(), Shared::default());
    schedule(
        &mut agent,
        Duration::from_secs(60),
        Kept::default(),
        &mut go,
        &mut out,
        &mut err,
    );
    drop(holding);
    let (out, err) = (out.text(), err.text());
    assert_eq!(rounds(&out).len(), 3, "{out}{err}");
    let said = |n: u32| -> Vec<&str> {
        let head = format!("skyzfs-agent: round {n}: ");
        err.lines().filter(|l| l.starts_with(&head)).collect()
    };
    for n in [1, 2] {
        let lines = said(n);
        assert!(!lines.is_empty(), "round {n}:\n{out}{err}");
        assert!(
            lines.iter().all(|l| l.contains(STUCK)),
            "round {n}:\n{out}{err}"
        );
    }
    let third = said(3);
    assert!(!third.is_empty(), "round 3:\n{out}{err}");
    assert!(
        third.iter().all(|l| !l.contains(STUCK)),
        "round 3:\n{out}{err}"
    );
}

/// A round line's text. Mutant: a field left out or misnamed.
#[test]
fn a_round_line_says_what_the_round_did() {
    let round = Round {
        n: 3,
        failed: false,
        late_ms: 12,
        took_ms: 3_456,
        skipped: 2,
        begun: Some("skz-20261126T120000Z".into()),
        under_way: 1,
        synced: 4,
        bound: false,
        early_ms: None,
        reopen_held: false,
        pinned: 0,
        marks_full: false,
    };
    assert_eq!(
        round_line(&round),
        "round 3 ok took_ms=3456 late_ms=12 skipped=2 begun=skz-20261126T120000Z under_way=1 \
         synced=4 bound=0\n"
    );
    let failed = Round {
        failed: true,
        begun: None,
        bound: true,
        ..round.clone()
    };
    assert_eq!(
        round_line(&failed),
        "round 3 failed took_ms=3456 late_ms=12 skipped=2 begun=- under_way=1 synced=4 bound=1\n"
    );
    // A round begun early, and one whose reopen the cap held back: the
    // two fields come last, only where they apply.
    let early = Round {
        late_ms: 0,
        early_ms: Some(55_000),
        reopen_held: true,
        ..failed
    };
    assert_eq!(
        round_line(&early),
        "round 3 failed took_ms=3456 late_ms=0 skipped=2 begun=- under_way=1 synced=4 bound=1 \
         early_ms=55000 reopen=held\n"
    );
    // Names held by clones' pins, and every place for names being
    // retired taken (the lead's rulings on N1 and L1 of #210's review):
    // last, only where they apply.
    let held = Round { pinned: 3, ..round };
    assert_eq!(
        round_line(&held),
        "round 3 ok took_ms=3456 late_ms=12 skipped=2 begun=skz-20261126T120000Z under_way=1 \
         synced=4 bound=0 pinned=3\n"
    );
    let full = Round {
        marks_full: true,
        ..early
    };
    assert_eq!(
        round_line(&full),
        "round 3 failed took_ms=3456 late_ms=0 skipped=2 begun=- under_way=1 synced=4 bound=1 \
         early_ms=55000 reopen=held marks=full\n"
    );
    let text = marks_full(64);
    assert!(
        text.starts_with("marks full, 64 held by pins: ") && text.contains("1128 names"),
        "{text}"
    );
    // None known to be held: nothing of clones (N7 of #210's review).
    let text = marks_full(0);
    assert!(
        text.starts_with("marks full, none known to be held by pins: ")
            && text.contains("1128 names")
            && !text.contains("clone"),
        "{text}"
    );
}

/// The notice on `autotrim` (M4.2): with it off, one line at the first
/// round and none after, the publishes going on as with it on; with it
/// on, or not to be read, no line. Mutants: the notice at every round;
/// a refusal in its place; the notice where it is on.
#[test]
fn run_says_once_at_its_first_round_that_autotrim_is_off() {
    for autotrim in [Some(false), Some(true), None] {
        let world = World::new(Mode::Busy);
        world.borrow_mut().autotrim = autotrim;
        let keep = MemKeep::default();
        let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
        let start = mono(&world);
        let every = Duration::from_secs(60);
        let (code, out, err) = scheduled(&mut agent, every, &mut until(&world, start + 150_000));
        assert_eq!(code, exit::PUBLISHED, "{autotrim:?}: {out}{err}");
        assert_eq!(rounds(&out).len(), 3, "{autotrim:?}: {out}");
        assert!(
            rounds(&out).iter().all(|r| r.contains(" ok ")),
            "{autotrim:?}: {out}"
        );
        assert_eq!(world.borrow().refs.len(), 3, "{autotrim:?}");
        let want = match autotrim {
            Some(false) => format!(
                "skyzfs-agent: round 1: {}\n",
                crate::program::autotrim_notice(POOL)
            ),
            _ => String::new(),
        };
        assert_eq!(err, want, "{autotrim:?}");
        assert_eq!(world.borrow().autotrim_reads, 1, "{autotrim:?}");
    }
    assert!(crate::program::autotrim_notice("tank").contains("zpool set autotrim=on tank"));
}

/// A round at each tick, each begins a publish that is published within
/// it, and its outcome line comes before its round line. Mutant: the
/// first round not at once, ticks paced by the time a round took (not
/// by the tick), a publish not begun each round, or the round line
/// before the outcome.
#[test]
fn a_round_at_each_tick_begins_a_publish_and_settles_it() {
    let world = World::new(Mode::Busy);
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
    let start = mono(&world);
    let every = Duration::from_secs(60);
    let (code, out, err) = scheduled(&mut agent, every, &mut until(&world, start + 150_000));
    assert_eq!((code, err.as_str()), (exit::PUBLISHED, ""), "{out}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 6, "{out}");
    for (i, pair) in lines.chunks(2).enumerate() {
        let round = pair[1];
        assert!(round.starts_with(&format!("round {} ok ", i + 1)), "{out}");
        let t = field(round, "begun");
        assert!(pair[0].starts_with(&format!("snap/{t} ")), "{out}");
        assert_eq!(field(round, "late_ms"), "0", "{out}");
        assert_eq!(field(round, "skipped"), "0", "{out}");
        assert_eq!(field(round, "under_way"), "0", "{out}");
        assert!(field(round, "took_ms").parse::<u64>().expect("ms") < 60_000);
    }
    assert_eq!(world.borrow().refs.len(), 3);
    // The rounds began a tick apart: the names are of their seconds.
    let names: Vec<&str> = rounds(&out).iter().map(|l| field(l, "begun")).collect();
    let seconds: Vec<u64> = names
        .iter()
        .map(|t| {
            let (_, hms) = t.split_once('T').expect("time");
            let hms = &hms[..6];
            let n = |r: std::ops::Range<usize>| hms[r].parse::<u64>().expect("digits");
            n(0..2) * 3600 + n(2..4) * 60 + n(4..6)
        })
        .collect();
    assert_eq!(seconds[1] - seconds[0], 60, "{names:?}");
    assert_eq!(seconds[2] - seconds[1], 60, "{names:?}");
    // It ended while it waited for the fourth tick, within a wake of
    // being told.
    let ended = mono(&world);
    assert!(
        (start + 150_000..=start + 150_000 + 250).contains(&ended),
        "{}",
        ended - start
    );
}

/// The fake daemon, whose `cuts` takes `slow` of the fake clock at the
/// `nth` time it is asked (from 0).
struct Slow {
    daemon: FakeDaemon,
    asked: usize,
    nth: usize,
    slow: Duration,
}

impl Daemon for Slow {
    fn ask(&mut self, request: &Request, manifest: &[u8]) -> io::Result<Reply> {
        if *request == Request::Cuts {
            if self.asked == self.nth {
                self.daemon.0.borrow_mut().advance(self.slow);
            }
            self.asked += 1;
        }
        self.daemon.ask(request, manifest)
    }
    fn device(&mut self) -> io::Result<u64> {
        self.daemon.device()
    }
    fn failure(&mut self) -> io::Result<Option<Noted>> {
        self.daemon.failure()
    }
}

/// A round that runs past the next ticks: the next round begins as it
/// ends, for the last of them, and the others are counted skipped in
/// its line. Mutant: rounds overlapped or cut short, the skipped ticks
/// not counted or counted in the next round, or the next round waiting
/// for a tick after the end.
#[test]
fn a_round_past_its_ticks_skips_all_but_the_last() {
    let world = World::new(Mode::Busy);
    let keep = MemKeep::default();
    let slow = Slow {
        daemon: FakeDaemon(world.clone()),
        asked: 0,
        nth: 0,
        slow: Duration::from_secs(130),
    };
    let mut agent = agent_on(&world, slow, &keep);
    let start = mono(&world);
    let every = Duration::from_secs(60);
    let (code, out, err) = scheduled(&mut agent, every, &mut until(&world, start + 170_000));
    assert_eq!((code, err.as_str()), (exit::PUBLISHED, ""), "{out}");
    let rounds = rounds(&out);
    assert_eq!(rounds.len(), 2, "{out}");
    // Round 1 ran past the ticks at 60 s and 120 s.
    let took = field(rounds[0], "took_ms").parse::<u64>().expect("ms");
    assert!((130_000..180_000).contains(&took), "{out}");
    assert_eq!(field(rounds[0], "skipped"), "1", "{out}");
    // Round 2 stood for the tick at 120 s, as round 1 ended.
    assert_eq!(
        field(rounds[1], "late_ms"),
        (took - 120_000).to_string(),
        "{out}"
    );
    assert_eq!(field(rounds[1], "skipped"), "0", "{out}");
    // Round 3 would be at the tick at 180 s: the end at 170 s came first.
    assert!(mono(&world) <= start + 170_000 + 250);
    assert_eq!(world.borrow().refs.len(), 2);
}

/// The agent's directory in memory, whose first save that `fails` picks
/// (by its number from 1 and the record it saves) is written and then
/// fails, as a save whose rename landed and whose directory's sync
/// failed: the record on the disk is the new one, and the engine was
/// told it is not. `failed` is the record of that save.
struct SaveFails {
    keep: MemKeep,
    saves: std::cell::Cell<usize>,
    fails: fn(usize, &Record) -> bool,
    failed: RefCell<Option<Record>>,
}

impl SaveFails {
    fn new(fails: fn(usize, &Record) -> bool) -> Self {
        SaveFails {
            keep: MemKeep::default(),
            saves: std::cell::Cell::new(0),
            fails,
            failed: RefCell::new(None),
        }
    }
}

impl Keep for SaveFails {
    fn load(&self) -> io::Result<Loaded> {
        self.keep.load()
    }
    fn save(&self, record: &Record) -> Result<(), crate::record::SaveError> {
        self.keep.save(record)?;
        self.saves.set(self.saves.get() + 1);
        if self.failed.borrow().is_none() && (self.fails)(self.saves.get(), record) {
            *self.failed.borrow_mut() = Some(record.clone());
            return Err(io::Error::other("the directory's sync failed").into());
        }
        Ok(())
    }
    fn write_manifest(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.keep.write_manifest(name, bytes)
    }
    fn read_manifest(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        self.keep.read_manifest(name)
    }
    fn remove_manifest(&self, name: &str) -> io::Result<()> {
        self.keep.remove_manifest(name)
    }
    fn manifest_names(&self) -> io::Result<Vec<String>> {
        self.keep.manifest_names()
    }
    fn marked(&self) -> io::Result<bool> {
        self.keep.marked()
    }
}

/// A round whose save failed after it was written: the round is
/// reported failed, and the next one starts the engine again from the
/// record, as a new process would, so that the publish the failed save
/// recorded is settled and not lost. Mutant: no restart (the engine goes
/// on from its own copy, and the next save writes the publish out of
/// the record), the round not reported, or `run` ended by the error.
#[test]
fn a_failed_round_is_told_and_the_next_starts_again_from_the_record() {
    let world = World::new(Mode::Busy);
    // The first save enrols the pool, the second records the intent.
    let keep = SaveFails::new(|n, _| n == 2);
    let files = keep.keep.clone();
    let mut agent = Agent::new(
        FakeZfs(world.clone()),
        FakeDaemon(world.clone()),
        keep,
        FakeClock(world.clone()),
        VOLUME,
        POOL,
    )
    .expect("the agent");
    let start = mono(&world);
    let every = Duration::from_secs(60);
    let (code, out, err) = scheduled(&mut agent, every, &mut until(&world, start + 90_000));
    assert_eq!(code, exit::PUBLISHED, "{out}{err}");
    let rounds = rounds(&out);
    assert_eq!(rounds.len(), 2, "{out}");
    assert!(rounds[0].starts_with("round 1 failed "), "{out}");
    assert_eq!(field(rounds[0], "begun"), "-", "{out}");
    assert!(
        err.starts_with("skyzfs-agent: round 1: the record: ")
            && err.contains("the directory's sync failed"),
        "{err}"
    );
    assert!(rounds[1].starts_with("round 2 ok "), "{out}");
    // The publish recorded by the failed save was read from the record
    // and published, beside round 2's own.
    let published: Vec<String> = world.borrow().refs.keys().cloned().collect();
    assert_eq!(published.len(), 2, "{out}");
    assert_ne!(field(rounds[1], "begun"), "-", "{out}");
    let record = match Record::decode(files.0.borrow().record.as_ref().expect("saved")) {
        Ok(record) => record,
        Err(why) => panic!("{why}"),
    };
    assert!(record.under_way.is_empty(), "{record:?}");
}

/// A begin whose save of the new intent failed after it was written,
/// while another publish is under way, restarts the engine at once,
/// before the round settles the other: settled from the engine's own
/// copy, the other's next save would write the new intent out of the
/// record on the disk, and the next round's restart would not find it
/// (P2 of Codex on #167). Each publish recorded is published. Mutant:
/// the restart left to the next round, after the settling.
#[test]
fn a_begin_whose_save_failed_restarts_before_the_round_settles() {
    let world = World::new(Mode::Busy);
    // Round 1's publish is still under way when round 2 begins its own.
    world.borrow_mut().lag_ms = 90_000;
    let keep = SaveFails::new(|_, record| record.under_way.len() == 2);
    let mut agent = Agent::new(
        FakeZfs(world.clone()),
        FakeDaemon(world.clone()),
        keep,
        FakeClock(world.clone()),
        VOLUME,
        POOL,
    )
    .expect("the agent");
    let start = mono(&world);
    let every = Duration::from_secs(60);
    let (code, out, err) = scheduled(&mut agent, every, &mut until(&world, start + 400_000));
    assert_eq!(code, exit::PUBLISHED, "{out}{err}");
    let (_, _, keep, _) = agent.parts();
    let failed = keep.failed.borrow().clone().expect("a save failed");
    let rounds = rounds(&out);
    assert!(rounds[1].starts_with("round 2 failed "), "{out}");
    assert!(
        err.starts_with("skyzfs-agent: round 2: the record: ")
            && err.contains("the directory's sync failed"),
        "{err}"
    );
    // Both publishes of the failed save were published.
    for publish in &failed.under_way {
        let told = format!("snap/{} ", publish.name);
        assert!(
            out.lines().any(|line| line.starts_with(&told)),
            "{} not told: {out}",
            publish.name
        );
    }
}

/// A Zfs whose count takes `slow` on the clock, as on a large pool.
struct SlowCount {
    zfs: FakeZfs,
    slow: Duration,
}

impl crate::zfs::Zfs for SlowCount {
    fn layout(&mut self, pool: &str) -> Result<crate::zfs::Layout, crate::zfs::ZfsError> {
        self.zfs.layout(pool)
    }
    fn props(&mut self, pool: &str) -> Result<crate::zfs::Props, crate::zfs::ZfsError> {
        self.zfs.props(pool)
    }
    fn nocacheflush(&mut self) -> Result<bool, crate::zfs::ZfsError> {
        self.zfs.nocacheflush()
    }
    fn deadman_failmode(&mut self) -> Result<String, crate::zfs::ZfsError> {
        self.zfs.deadman_failmode()
    }
    fn hung_task_panic(&mut self) -> Result<bool, crate::zfs::ZfsError> {
        self.zfs.hung_task_panic()
    }
    fn count(&mut self, pool: &str) -> Result<u64, crate::zfs::ZfsError> {
        self.zfs.0.borrow_mut().advance(self.slow);
        self.zfs.count(pool)
    }
    fn snapshot(&mut self, pool: &str, t: &str) -> Result<(), crate::zfs::ZfsError> {
        self.zfs.snapshot(pool, t)
    }
    fn datasets(
        &mut self,
        pool: &str,
        t: &str,
    ) -> Result<Vec<crate::zfs::Dataset>, crate::zfs::ZfsError> {
        self.zfs.datasets(pool, t)
    }
    fn destroy(&mut self, pool: &str, t: &str) -> Result<(), crate::zfs::ZfsError> {
        self.zfs.destroy(pool, t)
    }
    fn destroy_one(
        &mut self,
        pool: &str,
        dataset: &str,
        t: &str,
    ) -> Result<(), crate::zfs::ZfsError> {
        self.zfs.destroy_one(pool, dataset, t)
    }
    fn members(
        &mut self,
        pool: &str,
        t: &str,
    ) -> Result<Option<Vec<Member>>, crate::zfs::ZfsError> {
        self.zfs.members(pool, t)
    }
    fn hold(&mut self, pool: &str, t: &str, tag: &str) -> Result<(), crate::zfs::ZfsError> {
        self.zfs.hold(pool, t, tag)
    }
    fn release(&mut self, pool: &str, t: &str, tag: &str) -> Result<(), crate::zfs::ZfsError> {
        self.zfs.release(pool, t, tag)
    }
    fn held(
        &mut self,
        pool: &str,
        t: &str,
        tag: &str,
        members: Option<&[Member]>,
    ) -> Result<crate::zfs::Held, crate::zfs::ZfsError> {
        self.zfs.held(pool, t, tag, members)
    }
    fn tagged(
        &mut self,
        pool: &str,
        tag: &str,
    ) -> Result<std::collections::BTreeSet<String>, crate::zfs::ZfsError> {
        self.zfs.tagged(pool, tag)
    }
    fn assist(&mut self, pool: &str, value: u64) -> Result<(), crate::zfs::ZfsError> {
        self.zfs.assist(pool, value)
    }

    fn reopen(&mut self, pool: &str) -> Result<(), crate::zfs::ZfsError> {
        self.zfs.reopen(pool)
    }

    fn pool_state(
        &mut self,
        pool: &str,
    ) -> Result<Option<crate::zfs::PoolState>, crate::zfs::ZfsError> {
        self.zfs.pool_state(pool)
    }
}

/// A round settles at least one round of the engine however long the
/// count before it took: with `--every-s 1` and a count of 2 s, the
/// limit has passed before the publishes are looked at, and they would
/// never move (P2 of Codex on #167). Mutant: the limit asked before the
/// first pass.
#[test]
fn a_round_settles_once_however_long_the_count_took() {
    let world = World::new(Mode::Busy);
    let keep = MemKeep::default();
    let mut agent = Agent::new(
        SlowCount {
            zfs: FakeZfs(world.clone()),
            slow: Duration::from_secs(2),
        },
        FakeDaemon(world.clone()),
        keep,
        FakeClock(world.clone()),
        VOLUME,
        POOL,
    )
    .expect("the agent");
    let start = mono(&world);
    let (mut out, mut err) = (Shared::default(), Shared::default());
    let code = schedule(
        &mut agent,
        Duration::from_secs(1),
        Kept::default(),
        &mut until(&world, start + 120_000),
        &mut out,
        &mut err,
    );
    let (out, err) = (out.text(), err.text());
    assert_eq!(code, exit::PUBLISHED, "{out}{err}");
    assert!(
        world.borrow().refs.len() >= 2,
        "{} published: {out}{err}",
        world.borrow().refs.len()
    );
}

/// `go` saying no in a round ends it between two rounds of the engine,
/// its line out and what is under way left in the record; saying no
/// while it waits for a tick ends it within [`WAKE`]. Mutant: `go` not
/// asked within the round (the end waits for the next tick), or not
/// while it waits.
#[test]
fn an_end_comes_between_two_rounds_of_the_engine() {
    let world = World::new(Mode::Busy);
    world.borrow_mut().lag_ms = 365 * 24 * 3_600_000;
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
    let start = mono(&world);
    let every = Duration::from_secs(60);
    let (code, out, err) = scheduled(&mut agent, every, &mut until(&world, start + 5_000));
    assert_eq!((code, err.as_str()), (exit::PUBLISHED, ""), "{out}");
    let rounds = rounds(&out);
    assert_eq!(rounds.len(), 1, "{out}");
    assert!(rounds[0].starts_with("round 1 ok "), "{out}");
    assert_eq!(field(rounds[0], "under_way"), "1", "{out}");
    // Within one round of the engine (a tick) of being told.
    assert!(
        mono(&world) < start + 5_000 + 2_000,
        "{}",
        mono(&world) - start
    );
    assert_eq!(agent.record().under_way.len(), 1);
    assert!(keep.0.borrow().record.is_some());
}

/// An end asked for while a begin works waits for that begin and no
/// more: `go` is asked before the settle's count and sweep, not after
/// them, so that neither runs once the begin is done (n1 of the next
/// look at #167; the lead's ruling). Mutant: `go` asked only after the
/// count and the sweep that open a pass.
#[test]
fn an_end_during_a_begin_makes_no_read_after_it() {
    let world = World::new(Mode::Busy);
    world.borrow_mut().lag_ms = 365 * 24 * 3_600_000;
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
    // Yes at the round's start, no from then on: as a SIGTERM that
    // comes while the begin works.
    let mut asked = 0u32;
    let mut go = || {
        asked += 1;
        asked == 1
    };
    let (code, out, err) = scheduled(&mut agent, Duration::from_secs(60), &mut go);
    assert_eq!((code, err.as_str()), (exit::PUBLISHED, ""), "{out}");
    let rounds = rounds(&out);
    assert_eq!(rounds.len(), 1, "{out}");
    assert_ne!(field(rounds[0], "begun"), "-", "{out}");
    let calls = world.borrow().calls.clone();
    let counts = calls.iter().filter(|c| **c == "count").count();
    let sweeps = calls.iter().filter(|c| **c == "tagged").count();
    assert_eq!((counts, sweeps), (1, 1), "the begin's own only: {calls:?}");
    assert_eq!(agent.record().under_way.len(), 1);
}

/// An idle pool imported with `-T`, its abandoned history's top `gap`
/// groups above the group the import wrote.
fn rewound_t(gap: u64) -> Rc<RefCell<World>> {
    let world = World::new(Mode::Idle);
    {
        let mut world = world.borrow_mut();
        for _ in 0..4 {
            world.sync("before the rewind");
        }
        world.restart(Restart::RewindT(Back::AfterHold), None);
        let pool = world.pool.as_mut().expect("the pool");
        pool.abandoned_top = pool.txg + gap;
    }
    world
}

/// After a rewind import, a round syncs the pool past the abandoned
/// groups before it begins its publish, which is then published within
/// the round; the round line says how many syncs (M2.7d). Mutants: no
/// syncs before the begin; `synced` not in the line.
#[test]
fn a_round_after_a_rewind_import_syncs_past_it_before_it_begins() {
    let world = rewound_t(5);
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
    let start = mono(&world);
    let every = Duration::from_secs(60);
    let (code, out, err) = scheduled(&mut agent, every, &mut until(&world, start + 90_000));
    assert_eq!((code, err.as_str()), (exit::PUBLISHED, ""), "{out}");
    let rounds = rounds(&out);
    assert_eq!(rounds.len(), 2, "{out}");
    assert!(rounds[0].starts_with("round 1 ok "), "{out}");
    assert_eq!(field(rounds[0], "synced"), "3", "{out}");
    assert_ne!(field(rounds[0], "begun"), "-", "{out}");
    assert_eq!(field(rounds[1], "synced"), "0", "{out}");
    for round in &rounds {
        assert_eq!(field(round, "bound"), "0", "{out}");
    }
    assert_eq!(world.borrow().refs.len(), 2, "{out}");
}

/// An end asked during the syncs begins no publish, even where the last
/// sync made the newest cut open as itself: the begin would be a new
/// step after the end, and would leave an intent for the next process
/// (Astra's P2 on #170). Mutant: no `go` asked between the syncs and the
/// begin.
#[test]
fn an_end_during_the_syncs_begins_no_publish() {
    let world = rewound_t(5);
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
    let watched = world.clone();
    let mut go = move || watched.borrow().synced_at.len() < 3;
    let (code, out, err) = scheduled(&mut agent, Duration::from_secs(60), &mut go);
    assert_eq!((code, err.as_str()), (exit::PUBLISHED, ""), "{out}");
    let rounds = rounds(&out);
    assert_eq!(rounds.len(), 1, "{out}");
    assert!(rounds[0].starts_with("round 1 ok "), "{out}");
    assert_eq!(field(rounds[0], "synced"), "3", "{out}");
    assert_eq!(field(rounds[0], "begun"), "-", "{out}");
    assert_eq!(field(rounds[0], "under_way"), "0", "{out}");
    assert_eq!(field(rounds[0], "bound"), "0", "{out}");
    assert_eq!(world.borrow().synced_at.len(), 3, "{out}");
    assert!(world.borrow().programs.is_empty(), "{out}");
    assert!(keep.0.borrow().record.is_none());
}

/// A round whose sync made no cut begins no publish and is `ok`, and its
/// line does not say the bound was met (`bound=0`): only a round stopped
/// at the bound says so (the lead's ruling 3 on #170). Mutant: `bound`
/// set for every cause a round is behind.
#[test]
fn a_round_whose_sync_made_no_cut_is_not_at_the_bound() {
    let world = rewound_t(5);
    world.borrow_mut().plain_sync = true;
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
    let start = mono(&world);
    let (code, out, err) = scheduled(
        &mut agent,
        Duration::from_secs(60),
        &mut until(&world, start + 30_000),
    );
    assert_eq!(code, exit::PUBLISHED, "{out}{err}");
    let rounds = rounds(&out);
    assert!(!rounds.is_empty(), "{out}");
    for round in &rounds {
        assert!(round.contains(" ok "), "{out}{err}");
        assert_eq!(field(round, "synced"), "1", "{out}");
        assert_eq!(field(round, "begun"), "-", "{out}");
        assert_eq!(field(round, "bound"), "0", "{out}");
    }
    assert!(err.contains("round 1: no publish begun"), "{err}");
    assert!(world.borrow().programs.is_empty(), "{out}");
}

/// A round whose sync failed after others returned is `failed`, begins
/// nothing, and its line counts the syncs that returned (L2 of the
/// review of #170).
#[test]
fn a_round_whose_sync_failed_counts_the_syncs_before_it() {
    let world = rewound_t(10);
    {
        let mut world = world.borrow_mut();
        world.assist_fails = 1;
        world.assist_fails_after = 2;
    }
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
    let start = mono(&world);
    let (_code, out, err) = scheduled(
        &mut agent,
        Duration::from_secs(60),
        &mut until(&world, start + 30_000),
    );
    let rounds = rounds(&out);
    assert_eq!(rounds.len(), 1, "{out}");
    assert!(rounds[0].starts_with("round 1 failed "), "{out}{err}");
    assert!(
        err.contains("round 1: zfs: cannot set property: refused"),
        "{err}"
    );
    assert_eq!(field(rounds[0], "synced"), "2", "{out}");
    assert_eq!(field(rounds[0], "begun"), "-", "{out}");
    assert_eq!(world.borrow().synced_at.len(), 2, "{out}");
}

/// A round whose syncs met a pool its premise refuses begins nothing
/// and syncs nothing: one error, the premise's (R9 of the review of
/// #170).
#[test]
fn a_round_whose_syncs_were_refused_begins_nothing() {
    let world = rewound_t(5);
    world.borrow_mut().user(User::Attach, "");
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
    let start = mono(&world);
    let (_code, out, err) = scheduled(
        &mut agent,
        Duration::from_secs(60),
        &mut until(&world, start + 30_000),
    );
    let rounds = rounds(&out);
    assert!(rounds[0].starts_with("round 1 failed "), "{out}{err}");
    assert_eq!(field(rounds[0], "begun"), "-", "{out}");
    assert_eq!(
        err.lines().filter(|l| l.contains("round 1: ")).count(),
        1,
        "{err}"
    );
    assert_eq!(world.borrow().synced_at.len(), 0, "{out}");
    assert!(world.borrow().programs.is_empty(), "{out}");
}

/// With the daemon unread at the syncs, the round still begins, and its
/// begin says what is wrong (R3 of the review of #170).
#[test]
fn a_round_with_the_daemon_unread_still_begins() {
    let world = World::new(Mode::Busy);
    world.borrow_mut().away_until = u64::MAX;
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
    let start = mono(&world);
    let (_code, out, err) = scheduled(
        &mut agent,
        Duration::from_secs(60),
        &mut until(&world, start + 30_000),
    );
    assert!(rounds(&out)[0].starts_with("round 1 failed "), "{out}{err}");
    assert!(err.contains("round 1: "), "{err}");
    assert!(!err.contains("no publish begun"), "{err}");
}

/// A round still behind settles what is under way (R20 of the review of
/// #170).
#[test]
fn a_round_still_behind_still_settles() {
    let world = rewound_t(10_000);
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
    let start = mono(&world);
    let (_code, out, _err) = scheduled(
        &mut agent,
        Duration::from_secs(60),
        &mut until(&world, start + 30_000),
    );
    assert_eq!(field(rounds(&out)[0], "begun"), "-", "{out}");
    let calls = world.borrow().calls.clone();
    assert!(
        calls.contains(&"count"),
        "the settle did not run: {calls:?}"
    );
}

/// A round whose syncs stop with the newest cut still behind begins no
/// publish, says why on standard error, and is `ok`: nothing failed, and
/// no cut could carry a publish (M2.7d). The rounds after it sync no
/// more in this process. Mutants: a begin after the syncs stopped; the
/// round `failed`; the bound per round.
#[test]
fn a_round_still_behind_begins_no_publish() {
    let world = rewound_t(10_000);
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
    let start = mono(&world);
    let every = Duration::from_secs(60);
    let (code, out, err) = scheduled(&mut agent, every, &mut until(&world, start + 90_000));
    assert_eq!(code, exit::PUBLISHED, "{out}{err}");
    let rounds = rounds(&out);
    assert_eq!(rounds.len(), 2, "{out}");
    let max = crate::engine::SYNC_PAST_MAX.to_string();
    for (round, synced) in rounds.iter().zip([max.as_str(), "0"]) {
        assert!(round.contains(" ok "), "{out}");
        assert_eq!(field(round, "begun"), "-", "{out}");
        assert_eq!(field(round, "synced"), synced, "{out}");
        assert_eq!(field(round, "under_way"), "0", "{out}");
        assert_eq!(field(round, "bound"), "1", "{out}");
    }
    let lines: Vec<&str> = err.lines().collect();
    assert_eq!(lines.len(), 2, "{err}");
    assert!(
        lines[0].starts_with("skyzfs-agent: round 1: no publish begun: the newest cut, of group "),
        "{err}"
    );
    assert!(
        lines[0]
            .ends_with("does not open as itself: the syncs reached their bound in this process"),
        "{err}"
    );
    assert!(world.borrow().programs.is_empty(), "{out}");
    assert!(keep.0.borrow().record.is_none());
}

/// A record that a person must judge ends `run` with 6, after the
/// round's line: here a hold of the agent's tag where the directory has
/// no agent's marker. Mutant: `run` going on, retrying each tick.
#[test]
fn an_error_a_person_judges_ends_run() {
    let world = World::new(Mode::Busy);
    world.borrow_mut().lag_ms = 365 * 24 * 3_600_000;
    let right = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &right);
    let (code, _, _) = executed(&mut agent, &Task::Publish, Duration::from_secs(60));
    assert_eq!(code, exit::UNSETTLED);
    let mistyped = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &mistyped);
    let start = mono(&world);
    let every = Duration::from_secs(60);
    let (code, out, err) = scheduled(&mut agent, every, &mut until(&world, start + 600_000));
    assert_eq!(code, exit::RECORD, "{out}{err}");
    assert_eq!(rounds(&out).len(), 1, "{out}");
    assert!(out.starts_with("round 1 failed "), "{out}");
    assert!(err.contains("no agent's marker"), "{err}");
    assert!(mono(&world) < start + 60_000);
}

/// What the agent keeps of publishes that have left the record is
/// forgotten after each round. Mutant: [`Agent::forget`] not called, or
/// keeping a publish's reports after it left.
#[test]
fn what_left_the_record_is_forgotten_after_each_round() {
    let world = World::new(Mode::Busy);
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
    let start = mono(&world);
    let every = Duration::from_secs(60);
    let (_, out, _) = scheduled(&mut agent, every, &mut until(&world, start + 150_000));
    assert_eq!(rounds(&out).len(), 3, "{out}");
    assert!(agent.outcomes().is_empty(), "{:?}", agent.outcomes());
    assert!(agent.reports().is_empty(), "{:?}", agent.reports());
}

/// 8 publishes under way: the round's begin is refused and told, the
/// round still settles, and the engine is not started again for it.
/// Mutant: a refused begin keeping the round from settling.
#[test]
fn a_begin_refused_for_eight_under_way_still_settles() {
    let world = World::new(Mode::Busy);
    world.borrow_mut().lag_ms = 365 * 24 * 3_600_000;
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
    let start = mono(&world);
    let every = Duration::from_secs(60);
    let (code, out, err) = scheduled(
        &mut agent,
        every,
        &mut until(&world, start + 9 * 60_000 + 1),
    );
    assert_eq!(code, exit::PUBLISHED, "{out}{err}");
    let rounds = rounds(&out);
    assert_eq!(rounds.len(), 10, "{out}");
    for line in &rounds[..8] {
        assert!(line.contains(" ok "), "{out}");
    }
    assert!(rounds[8].starts_with("round 9 failed "), "{out}");
    assert_eq!(field(rounds[8], "begun"), "-", "{out}");
    assert_eq!(field(rounds[8], "under_way"), "8", "{out}");
    assert!(
        err.contains("skyzfs-agent: round 9: no room in the record: 8 publishes under way"),
        "{err}"
    );
    // A refused begin changed nothing: the round after it does not start
    // the engine again, and the sweep ran once in all.
    let sweeps = world
        .borrow()
        .calls
        .iter()
        .filter(|c| **c == "tagged")
        .count();
    assert_eq!(sweeps, 1, "{out}");
    // Once the upload comes back, the next round settles the 8 though
    // its own begin is refused, and the round after begins a ninth.
    {
        let mut world = world.borrow_mut();
        world.lag_ms = 0;
        let now = world.now_ms;
        world.daemon.upload_ends_at(now);
    }
    let now = mono(&world);
    let (_, out, _) = scheduled(&mut agent, every, &mut until(&world, now + 90_000));
    let after = out
        .lines()
        .filter(|l| l.starts_with("round "))
        .collect::<Vec<_>>();
    assert_eq!(after.len(), 2, "{out}");
    assert!(after[0].starts_with("round 1 failed "), "{out}");
    assert_eq!(field(after[0], "under_way"), "0", "{out}");
    assert_eq!(field(after[1], "under_way"), "0", "{out}");
    assert_eq!(out.matches("snap/").count(), 9, "{out}");
}

/// A round that begins late, and does not settle, ends at its next tick
/// and not one `every` after it began, so that the round after begins
/// on time. Mutant: a round's limit of `every` from its begin.
#[test]
fn a_late_round_ends_at_its_next_tick() {
    let world = World::new(Mode::Busy);
    world.borrow_mut().lag_ms = 365 * 24 * 3_600_000;
    let keep = MemKeep::default();
    let slow = Slow {
        daemon: FakeDaemon(world.clone()),
        asked: 0,
        nth: 0,
        slow: Duration::from_secs(70),
    };
    let mut agent = agent_on(&world, slow, &keep);
    let start = mono(&world);
    let every = Duration::from_secs(60);
    let (_, out, err) = scheduled(&mut agent, every, &mut until(&world, start + 150_000));
    let rounds = rounds(&out);
    assert_eq!(rounds.len(), 3, "{out}{err}");
    let ms = |line: &str, key: &str| field(line, key).parse::<u64>().expect("ms");
    // Round 2 began about 10 s after its tick at 60 s, and ended at the
    // tick at 120 s.
    assert!(
        (10_000..=12_000).contains(&ms(rounds[1], "late_ms")),
        "{out}"
    );
    let ended = ms(rounds[1], "late_ms") + ms(rounds[1], "took_ms");
    assert!((60_000..61_000).contains(&ended), "{out}");
    assert!(ms(rounds[2], "late_ms") < 1_000, "{out}");
    assert_eq!(field(rounds[2], "skipped"), "0", "{out}");
}

/// A report is told once in a process, however many rounds its publish
/// stays under way: what a round forgets is only of publishes that left
/// the record. Mutant: the reports of publishes under way forgotten.
#[test]
fn a_report_is_told_once_while_its_publish_is_under_way() {
    let world = World::new(Mode::Busy);
    world.borrow_mut().unreadable = (0..20_000).map(|read| (read, "guid".to_string())).collect();
    let keep = MemKeep::default();
    let reports = Shared::default();
    let mut sink = reports.clone();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep).with_sink(Box::new(
        move |name, report| {
            let _ = sink.write_all(report_line(name, report).as_bytes());
        },
    ));
    let start = mono(&world);
    let every = Duration::from_secs(60);
    let (_, out, _) = scheduled(&mut agent, every, &mut until(&world, start + 150_000));
    let rounds = rounds(&out);
    assert_eq!(rounds.len(), 3, "{out}");
    let reports = reports.text();
    for round in &rounds {
        let name = field(round, "begun");
        let told = reports.lines().filter(|l| l.contains(name)).count();
        assert_eq!(told, 1, "{name}: {reports}");
    }
    assert_eq!(field(rounds[2], "under_way"), "3", "{out}");
}

/// The program's wiring ([`wired`]): the run's settings reach the agent,
/// each report goes to standard error and each outcome to standard
/// output, as made, and the record is keyed by the volume's id read
/// from its file `remote` (T2 of #149's review: M2, M4, M5 and M8).
#[test]
fn the_wiring_sets_the_agent_as_the_program_runs_it() {
    let dir = tempfile::tempdir().expect("a directory");
    std::fs::write(dir.path().join("remote"), REMOTE).expect("remote");
    let run = Run {
        volume: dir.path().to_path_buf(),
        expiry: Some(Duration::from_secs(120)),
        ..run()
    };
    let volume = volume_of(&run).expect("the volume's id");
    let want = skyzfs_control::unhex::<16>("01563e3ab5d3d6764c61efb99302bd5b").expect("hex");
    assert_eq!(volume, want);
    let missing = Run {
        volume: dir.path().join("none"),
        ..run.clone()
    };
    assert!(volume_of(&missing).is_err_and(|why| why.contains("none/remote")));
    std::fs::write(dir.path().join("remote"), "skyzfs-remote 3\n").expect("remote");
    assert!(volume_of(&run).is_err_and(|why| why.contains("remote: its first line")));

    // A daemon taken over as each request is accepted: the publish is
    // reported at its third stall and given up at its eighth
    // (`a_publish_whose_daemon_is_taken_over_at_each_request_is_given_up`).
    let world = World::new(Mode::Idle);
    let keep = MemKeep::default();
    let (out, err) = (Shared::default(), Shared::default());
    let parts = (
        FakeZfs(world.clone()),
        FakeDaemon(world.clone()),
        keep.clone(),
        FakeClock(world.clone()),
    );
    let held = Rc::new(RefCell::new(Vec::new()));
    let hook = {
        let (world, keep, held) = (world.clone(), keep.clone(), held.clone());
        move |point: Point, _: &str| {
            let asked = Point {
                effect: Effect::Asked,
                after: true,
            };
            if point == asked {
                if let Ok(Loaded::Present(record)) = keep.load() {
                    if let Phase::Asked {
                        asked_ms,
                        held_until_ms,
                        ..
                    } = record.under_way[0].phase
                    {
                        held.borrow_mut().push(held_until_ms - asked_ms);
                    }
                }
                world.borrow_mut().restart(Restart::TakeOver, None);
            }
            false
        }
    };
    let mut agent = wired(
        &run,
        volume,
        parts,
        Box::new(out.clone()),
        Box::new(err.clone()),
    )
    .expect("the agent")
    .with_points(Box::new(hook));
    let name = agent.begin().expect("begun");
    agent.settle(LIMIT).expect("settled");
    // The expiry (M2).
    let margin = u64::try_from(crate::plan::HOLD_MARGIN.as_millis()).expect("ms");
    assert!(!held.borrow().is_empty());
    assert!(
        held.borrow().iter().all(|&h| h == 120_000 + margin),
        "{:?}",
        held.borrow()
    );
    // The report on standard error, the outcome on standard output (M4,
    // M5).
    let stalls = crate::plan::STALLS_REPORTED;
    assert_eq!(err.text(), report_line(&name, &Report::NoProgress(stalls)));
    assert_eq!(out.text(), format!("abandoned {name} no-progress\n"));
    // The record keyed by the volume's id (M8).
    let record = match Record::decode(keep.0.borrow().record.as_ref().expect("saved")) {
        Ok(record) => record,
        Err(why) => panic!("{why}"),
    };
    assert_eq!(record.volume, want);
}

/// Each outcome line is out before the effects that follow it: a run
/// stopped (as by a kill) as its publish leaves the record has printed
/// the publish's line, and one stopped before has not (S1 of #149's
/// review: the record holds nothing of a publish that has left it).
/// Mutant: the lines printed at the end of `execute`, or a publish's
/// told after its record's save.
#[test]
fn an_outcome_is_out_before_the_record_forgets_it() {
    for (effect, after, told) in [
        (Effect::Done, true, false),
        (Effect::Forget, false, true),
        (Effect::Forget, true, true),
        (Effect::Unlink, false, true),
    ] {
        let world = World::new(Mode::Busy);
        let keep = MemKeep::default();
        let at = Point { effect, after };
        let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep)
            .with_points(Box::new(move |point, _| point == at));
        let (code, out, err) = executed(&mut agent, &Task::Publish, LIMIT);
        assert_eq!(code, exit::ERROR, "{effect:?} {after}: {err}");
        assert_eq!(out.starts_with("snap/"), told, "{effect:?} {after}: {out}");
        // A run that follows tells it where the record still holds it,
        // and not again where it has left: at least once.
        let mut next = agent_on(&world, FakeDaemon(world.clone()), &keep);
        let (_, again, _) = executed(&mut next, &Task::Settle, LIMIT);
        let left = !(effect == Effect::Done || (effect == Effect::Forget && !after));
        assert_eq!(
            again.starts_with("snap/"),
            !left,
            "{effect:?} {after}: {again}"
        );
    }
    // A give-up is recorded at `Abandoning`, then told, then moved to the
    // names given up, then its manifest goes (M2.7b-2). A stop before it
    // is told leaves it under way at `Abandoning`, and the next run tells
    // it; a stop after it is told and before the move tells it again:
    // at least once, never lost.
    for (effect, after, told) in [
        (Effect::Abandoning, false, false),
        (Effect::Abandoning, true, false),
        (Effect::Abandon, false, true),
        (Effect::Abandon, true, true),
        (Effect::Unlink, false, true),
    ] {
        let world = World::new(Mode::Busy);
        world.borrow_mut().lag_ms = 365 * 24 * 3_600_000;
        let keep = MemKeep::default();
        let mut first = agent_on(&world, FakeDaemon(world.clone()), &keep);
        let (code, _, _) = executed(&mut first, &Task::Publish, Duration::from_secs(60));
        assert_eq!(code, exit::UNSETTLED);
        let t = first.record().under_way[0].name.clone();
        drop(first);
        let at = Point { effect, after };
        let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep)
            .with_points(Box::new(move |point, _| point == at));
        let (code, out, err) =
            executed(&mut agent, &Task::Recover(t.clone(), Choice::GiveUp), LIMIT);
        assert_eq!(code, exit::ERROR, "{effect:?} {after}: {out}{err}");
        assert_eq!(
            out.starts_with("abandoned "),
            told,
            "{effect:?} {after}: {out}{err}"
        );
        let kept = agent.record().abandoned.iter().any(|a| a.name == t);
        let moved = effect == Effect::Unlink || (effect == Effect::Abandon && after);
        assert_eq!(kept, moved, "{effect:?} {after}");
        // The next run tells it where the record still holds it under
        // way, and not where it has moved.
        let mut next = agent_on(&world, FakeDaemon(world.clone()), &keep);
        let (_, again, _) = executed(&mut next, &Task::Settle, LIMIT);
        assert_eq!(
            again.contains(&format!("abandoned {t} ")),
            !moved,
            "{effect:?} {after}: {again}"
        );
    }
}

/// A round's restart: after a settle's error, at the next round; one
/// that fails; and one that finds a record a person must judge. These
/// came from the review of #167 (its RC, RF, RI and RJ), which found
/// that no test held them.
/// The daemon unread after two syncs that returned, and an end asked
/// during the second (L3 of the review of #172, its tests S1 and S1b):
/// the round line counts both syncs, and nothing of a begin runs after
/// the end was asked. Mutants: `Unseen` taken as a round with no syncs;
/// a begin with no `go` asked after it.
#[test]
fn a_round_whose_daemon_went_away_after_syncs_counts_them_and_begins_nothing_after_an_end() {
    let world = rewound_t(10);
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
    let watched = world.clone();
    let mut asked = 0u32;
    let ended_at = Rc::new(RefCell::new(None));
    let at = ended_at.clone();
    let mut go = move || {
        asked += 1;
        if asked == 3 {
            // Asked before the second sync: the daemon goes away while
            // it runs, and an end is asked during it.
            watched.borrow_mut().away_until = u64::MAX;
            *at.borrow_mut() = Some(watched.borrow().calls.len());
            return true;
        }
        asked < 3
    };
    let (_code, out, err) = scheduled(&mut agent, Duration::from_secs(60), &mut go);
    let rounds = rounds(&out);
    assert_eq!(world.borrow().synced_at.len(), 2, "{out}{err}");
    assert_eq!(rounds.len(), 1, "{out}{err}");
    assert_eq!(field(rounds[0], "synced"), "2", "{out}{err}");
    assert_eq!(field(rounds[0], "begun"), "-", "{out}{err}");
    let from = (*ended_at.borrow()).expect("asked three times");
    let calls = world.borrow().calls.clone();
    let after = &calls[from..];
    // The second sync's own calls are allowed; a begin's count or sweep
    // is not.
    assert!(
        !after.contains(&"count") && !after.contains(&"tagged"),
        "calls after the end was asked: {after:?}"
    );
}

/// A round stopped by an end before its first sync is not at the bound
/// (the review of #172, S2). Mutant: `bound=1` for `Stuck::Told`.
#[test]
fn a_round_stopped_by_an_end_is_not_at_the_bound() {
    let world = rewound_t(5);
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
    let mut asked = 0u32;
    let mut go = move || {
        asked += 1;
        asked < 2
    };
    let (_code, out, err) = scheduled(&mut agent, Duration::from_secs(60), &mut go);
    let rounds = rounds(&out);
    assert_eq!(rounds.len(), 1, "{out}{err}");
    assert!(err.contains("an end was asked for"), "{err}");
    assert_eq!(field(rounds[0], "synced"), "0", "{out}");
    assert_eq!(field(rounds[0], "bound"), "0", "{out}");
}

/// A round whose sync failed is not at the bound (the review of #172,
/// S3). Mutant: `bound=1` for a failed sync.
#[test]
fn a_round_whose_sync_failed_is_not_at_the_bound() {
    let world = rewound_t(5);
    world.borrow_mut().assist_fails = 1;
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
    let mut asked = 0u32;
    let mut go = move || {
        asked += 1;
        asked <= 2
    };
    let (_code, out, err) = scheduled(&mut agent, Duration::from_secs(60), &mut go);
    let rounds = rounds(&out);
    assert!(rounds[0].starts_with("round 1 failed "), "{out}{err}");
    assert_eq!(field(rounds[0], "bound"), "0", "{out}");
}

/// A round after one at the bound, where the daemon then holds no cut,
/// is not at the bound (the review of #172, S4). Mutant: `bound` kept
/// from the round before.
#[test]
fn a_round_after_the_bound_that_finds_nothing_behind_is_not_at_it() {
    let world = rewound_t(10_000);
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
    let start = mono(&world);
    let watched = world.clone();
    let mut cleared = false;
    let mut go = move || {
        let now = mono(&watched);
        if !cleared && now >= start + 60_000 {
            cleared = true;
            watched.borrow_mut().daemon.cuts.clear();
        }
        now < start + 90_000
    };
    let (_code, out, err) = scheduled(&mut agent, Duration::from_secs(60), &mut go);
    let rounds = rounds(&out);
    assert_eq!(rounds.len(), 2, "{out}{err}");
    assert_eq!(field(rounds[0], "bound"), "1", "{out}");
    assert_eq!(field(rounds[1], "bound"), "0", "{out}{err}");
}

/// A round whose premise is refused before any sync, after a round
/// whose sync failed after two returned, says `synced=0`: the count is
/// the round's, not the round before's (the review of #172, S5).
/// Mutant: `last_synced` reset only where the syncs clear.
#[test]
fn a_refusal_after_a_failed_sync_counts_no_syncs() {
    let world = rewound_t(10);
    {
        let mut world = world.borrow_mut();
        world.assist_fails = 1;
        world.assist_fails_after = 2;
    }
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
    let start = mono(&world);
    let watched = world.clone();
    let mut attached = false;
    let mut go = move || {
        let now = mono(&watched);
        if !attached && now >= start + 60_000 {
            attached = true;
            watched.borrow_mut().user(User::Attach, "");
        }
        now < start + 90_000
    };
    let (_code, out, err) = scheduled(&mut agent, Duration::from_secs(60), &mut go);
    let rounds = rounds(&out);
    assert_eq!(rounds.len(), 2, "{out}{err}");
    assert!(rounds[0].starts_with("round 1 failed "), "{out}{err}");
    assert_eq!(field(rounds[0], "synced"), "2", "{out}");
    assert!(rounds[1].starts_with("round 2 failed "), "{out}{err}");
    assert!(err.contains("round 2: "), "{err}");
    assert_eq!(field(rounds[1], "synced"), "0", "{out}{err}");
    assert_eq!(world.borrow().synced_at.len(), 2, "{out}");
}

mod restarts {
    use std::cell::Cell;
    use std::collections::BTreeSet;

    use super::*;
    use crate::record::{Loaded, SaveError};

    /// A directory in memory that fails the first save matching `when`
    /// after writing it (the directory's sync), and the `fail_load`-th
    /// load (from 1), if any.
    struct Flaky {
        keep: MemKeep,
        when: Box<dyn Fn(&Record) -> bool>,
        failed: Rc<RefCell<Option<Record>>>,
        loads: Cell<usize>,
        fail_load: usize,
        spoil: Cell<Spoil>,
    }

    /// What the save that fails leaves on the disk besides the record it
    /// was given.
    #[derive(Clone, Copy)]
    enum Spoil {
        No,
        /// Its last byte flipped: a corrupt record.
        Corrupt,
        /// Another volume's record in its place.
        Volume,
    }

    impl Keep for Flaky {
        fn load(&self) -> io::Result<Loaded> {
            self.loads.set(self.loads.get() + 1);
            if self.loads.get() == self.fail_load {
                return Err(io::Error::other("the record could not be read"));
            }
            self.keep.load()
        }
        fn save(&self, record: &Record) -> Result<(), SaveError> {
            self.keep.save(record)?;
            if self.failed.borrow().is_none() && (self.when)(record) {
                *self.failed.borrow_mut() = Some(record.clone());
                let mut files = self.keep.0.borrow_mut();
                match self.spoil.get() {
                    Spoil::No => {}
                    Spoil::Corrupt => {
                        if let Some(b) = files.record.as_mut().and_then(|r| r.last_mut()) {
                            *b ^= 0xff;
                        }
                    }
                    Spoil::Volume => {
                        let other = Record::new(OTHER)
                            .encode()
                            .expect("an empty record encodes");
                        files.record = Some(other);
                    }
                }
                return Err(io::Error::other("the directory's sync failed").into());
            }
            Ok(())
        }
        fn write_manifest(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
            self.keep.write_manifest(name, bytes)
        }
        fn read_manifest(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
            self.keep.read_manifest(name)
        }
        fn remove_manifest(&self, name: &str) -> io::Result<()> {
            self.keep.remove_manifest(name)
        }
        fn manifest_names(&self) -> io::Result<Vec<String>> {
            self.keep.manifest_names()
        }
        fn marked(&self) -> io::Result<bool> {
            self.keep.marked()
        }
    }

    fn flaky(
        when: Box<dyn Fn(&Record) -> bool>,
        fail_load: usize,
    ) -> (Flaky, MemKeep, Rc<RefCell<Option<Record>>>) {
        let failed = Rc::new(RefCell::new(None));
        let keep = MemKeep::default();
        (
            Flaky {
                keep: keep.clone(),
                when,
                failed: failed.clone(),
                loads: Cell::new(0),
                fail_load,
                spoil: Cell::new(Spoil::No),
            },
            keep,
            failed,
        )
    }

    fn sched_any<Z: Zfs, D: Daemon, K: Keep>(
        agent: &mut Agent<Z, D, K, FakeClock>,
        every: Duration,
        go: &mut dyn FnMut() -> bool,
    ) -> (i32, String, String) {
        let (mut out, mut err) = (Shared::default(), Shared::default());
        let mut told = out.clone();
        agent.set_outcome_sink(Box::new(move |name, outcome| {
            let _ = told.write_all(outcome_line(name, outcome).as_bytes());
        }));
        let code = schedule(agent, every, Kept::default(), go, &mut out, &mut err);
        (code, out.text(), err.text())
    }

    /// A begin whose save failed with another publish
    /// under way, and a restart at once that cannot read the record: the
    /// round settles nothing on what the process holds (a save of it
    /// would write the new intent out), and the next round starts again
    /// and publishes both.
    #[test]
    fn a_restart_that_fails_leaves_the_round_alone() {
        let world = World::new(Mode::Busy);
        world.borrow_mut().lag_ms = 90_000;
        // Loads: 1 at Agent::new, 2 at the restart after the failed save
        // (fails), 3 at the next round's.
        let (keep, _files, failed) = flaky(Box::new(|r: &Record| r.under_way.len() == 2), 2);
        let mut agent = Agent::new(
            FakeZfs(world.clone()),
            FakeDaemon(world.clone()),
            keep,
            FakeClock(world.clone()),
            VOLUME,
            POOL,
        )
        .expect("the agent");
        let start = mono(&world);
        let (code, out, err) = sched_any(
            &mut agent,
            Duration::from_secs(60),
            &mut until(&world, start + 400_000),
        );
        assert_eq!(code, exit::PUBLISHED, "{out}{err}");
        let failed = failed.borrow().clone().expect("a save failed");
        let rounds = rounds(&out);
        assert!(rounds[1].starts_with("round 2 failed "), "{out}");
        assert_eq!(field(rounds[1], "begun"), "-", "{out}");
        assert!(
            err.contains("round 2: the record's directory: the record could not be read"),
            "{err}"
        );
        for publish in &failed.under_way {
            let told = format!("snap/{} ", publish.name);
            assert!(
                out.lines().any(|l| l.starts_with(&told)),
                "{} not told:\n{out}{err}",
                publish.name
            );
        }
    }

    /// An agent on `world` whose directory fails its `fail_load`-th load
    /// (0: none) and saves always.
    fn loading(
        world: &Rc<RefCell<World>>,
        fail_load: usize,
    ) -> Agent<FakeZfs, FakeDaemon, Flaky, FakeClock> {
        let (keep, _files, _failed) = flaky(Box::new(|_: &Record| false), fail_load);
        Agent::new(
            FakeZfs(world.clone()),
            FakeDaemon(world.clone()),
            keep,
            FakeClock(world.clone()),
            VOLUME,
            POOL,
        )
        .expect("the agent")
    }

    /// An error of the syncs after a rewind import reads the record
    /// again at once, as a begin's does (R8 of the review of #170).
    #[test]
    fn an_error_of_the_syncs_reads_the_record_again() {
        let world = rewound_t(5);
        world.borrow_mut().assist_fails = 1;
        let mut agent = loading(&world, 0);
        assert_eq!(agent.parts().2.loads.get(), 1);
        let mut asked = 0u32;
        let mut go = || {
            asked += 1;
            asked <= 3
        };
        let (_code, out, err) = sched_any(&mut agent, Duration::from_secs(60), &mut go);
        assert!(rounds(&out)[0].starts_with("round 1 failed "), "{out}{err}");
        assert_eq!(agent.parts().2.loads.get(), 2, "{out}{err}");
    }

    /// A refusal of the pool's premise at the syncs reads the record no
    /// more than a begin's refusal does (R12 of the review of #170).
    #[test]
    fn a_refusal_at_the_syncs_reads_the_record_once() {
        let world = rewound_t(5);
        world.borrow_mut().user(User::Attach, "");
        let mut agent = loading(&world, 0);
        let mut asked = 0u32;
        let mut go = || {
            asked += 1;
            asked <= 3
        };
        let (_code, out, err) = sched_any(&mut agent, Duration::from_secs(60), &mut go);
        assert!(rounds(&out)[0].starts_with("round 1 failed "), "{out}{err}");
        assert_eq!(agent.parts().2.loads.get(), 1, "{out}{err}");
    }

    /// An error of the syncs whose reading of the record fails settles
    /// nothing in that round (R10 of the review of #170).
    #[test]
    fn a_failed_reading_after_an_error_of_the_syncs_settles_nothing() {
        let world = rewound_t(5);
        world.borrow_mut().assist_fails = 1;
        let mut agent = loading(&world, 2);
        let mut asked = 0u32;
        let mut go = || {
            asked += 1;
            asked <= 3
        };
        let (_code, out, err) = sched_any(&mut agent, Duration::from_secs(60), &mut go);
        assert!(rounds(&out)[0].starts_with("round 1 failed "), "{out}{err}");
        assert!(
            err.contains("round 1: the record's directory: the record could not be read"),
            "{err}"
        );
        let calls = world.borrow().calls.clone();
        assert!(!calls.contains(&"count"), "the settle ran: {calls:?}");
    }

    /// Another volume's.
    const OTHER: [u8; 16] = [0xee; 16];

    /// A record found corrupt, or another volume's, when the engine
    /// starts again (here at once, after a begin whose save failed) ends
    /// `run` with 6, after the round's line.
    #[test]
    fn a_record_found_corrupt_at_a_restart_ends_run() {
        let err = a_record_a_person_judges_at_a_restart(Spoil::Corrupt);
        assert!(err.contains("round 1: the record is corrupt"), "{err}");
    }

    #[test]
    fn a_record_of_another_volume_at_a_restart_ends_run() {
        let err = a_record_a_person_judges_at_a_restart(Spoil::Volume);
        let told = format!(
            "round 1: the record is of volume {}",
            skyzfs_control::hex(&OTHER)
        );
        assert!(err.contains(&told), "{err}");
    }

    /// The run of those two: its standard error.
    fn a_record_a_person_judges_at_a_restart(spoil: Spoil) -> String {
        let world = World::new(Mode::Busy);
        let (keep, _files, _failed) = flaky(Box::new(|r: &Record| !r.under_way.is_empty()), 0);
        keep.spoil.set(spoil);
        let mut agent = Agent::new(
            FakeZfs(world.clone()),
            FakeDaemon(world.clone()),
            keep,
            FakeClock(world.clone()),
            VOLUME,
            POOL,
        )
        .expect("the agent");
        let start = mono(&world);
        let (code, out, err) = sched_any(
            &mut agent,
            Duration::from_secs(60),
            &mut until(&world, start + 600_000),
        );
        assert_eq!(code, exit::RECORD, "{out}{err}");
        let rounds = rounds(&out);
        assert_eq!(rounds.len(), 1, "{out}{err}");
        assert!(rounds[0].starts_with("round 1 failed "), "{out}");
        err
    }

    /// The first save that forgets a publish (the record empty again
    /// after it held one) fails after it was written.
    fn forget_fails() -> Box<dyn Fn(&Record) -> bool> {
        let seen = Cell::new(false);
        Box::new(move |r: &Record| {
            if r.under_way.is_empty() {
                seen.get()
            } else {
                seen.set(true);
                false
            }
        })
    }

    /// A save in the settling that failed after it was
    /// written (the one that forgets a publish); `fail_load` fails the
    /// next round's restart too. Its line is told once.
    fn settle_save_fails(fail_load: usize) -> (String, String) {
        let world = World::new(Mode::Busy);
        let (keep, _files, failed) = flaky(forget_fails(), fail_load);
        let mut agent = Agent::new(
            FakeZfs(world.clone()),
            FakeDaemon(world.clone()),
            keep,
            FakeClock(world.clone()),
            VOLUME,
            POOL,
        )
        .expect("the agent");
        let start = mono(&world);
        let (code, out, err) = sched_any(
            &mut agent,
            Duration::from_secs(60),
            &mut until(&world, start + 200_000),
        );
        assert_eq!(code, exit::PUBLISHED, "{out}{err}");
        assert!(failed.borrow().is_some(), "no save failed:\n{out}{err}");
        let rounds = rounds(&out);
        assert!(rounds[0].starts_with("round 1 failed "), "{out}{err}");
        let told: Vec<&str> = out.lines().filter(|l| l.starts_with("snap/")).collect();
        let once: BTreeSet<&str> = told.iter().copied().collect();
        assert_eq!(once.len(), told.len(), "a line told twice:\n{out}{err}");
        (out, err)
    }

    /// The next round restarts after a save of the
    /// settling failed.
    #[test]
    fn a_settle_whose_save_failed_restarts_at_the_next_round() {
        let (out, _) = settle_save_fails(0);
        assert!(rounds(&out)[1].starts_with("round 2 ok "), "{out}");
    }

    /// Where that restart fails, the round does nothing
    /// on what the process holds; the next starts again.
    #[test]
    fn a_failed_restart_at_a_round_start_leaves_the_round_alone() {
        let (out, err) = settle_save_fails(2);
        let rounds = rounds(&out);
        assert!(rounds[1].starts_with("round 2 failed "), "{out}");
        assert_eq!(field(rounds[1], "begun"), "-", "{out}");
        assert!(err.contains("round 2: the record's directory: "), "{err}");
    }
}

/// A volume that failed in this boot (M2.7c), and the end of `run` when
/// its device or the daemon's attachment changes (the lead's D4 on
/// #167).
mod failed_volume {
    use skyzfs_control::failure::{Failure, Held, Reason};

    use super::*;
    use crate::engine::fake::Restart;

    fn noted(held: Held) -> Noted {
        Noted::Failed(Failure {
            held,
            reason: Reason::ImageFailed,
            identity: [7; 16],
        })
    }

    fn lost_world(noted: Noted) -> Rc<RefCell<World>> {
        let world = World::new(Mode::Busy);
        {
            let mut w = world.borrow_mut();
            w.noted = Some(noted);
            w.suspends_after_ms = Some(1_050);
        }
        world
    }

    fn run(world: &Rc<RefCell<World>>) -> (i32, String, String) {
        let keep = MemKeep::default();
        let mut agent = agent_on(world, FakeDaemon(world.clone()), &keep);
        let start = mono(world);
        scheduled(
            &mut agent,
            Duration::from_secs(60),
            &mut until(world, start + 600_000),
        )
    }

    /// `run` on a volume lost in this boot makes the pool read, says so
    /// on a `lost` line, then the round line, and ends with 11 once the
    /// pool reads SUSPENDED; it begins nothing (the lead's answers to Q3
    /// and Q4). Mutants: no reopen; the code of an end; the round line
    /// left out; the lost line after the round line; a begin before the
    /// step; the round line's count of what is under way taken before
    /// the step (A-P5 of the review of #173).
    #[test]
    fn run_on_a_lost_volume_makes_the_pool_read_and_ends_with_11() {
        let world = lost_world(noted(Held::Yes));
        let (code, out, err) = run(&world);
        assert_eq!(code, exit::LOST, "{out}{err}");
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 2, "{out}");
        assert_eq!(
            lines[0],
            format!(
                "lost tank volume={} note=whole reason=image-failed held=yes step=reopened \
                 reopen=ok state=SUSPENDED looked_ms=1250 verdict=lost",
                hex(&VOLUME)
            )
        );
        assert!(lines[1].starts_with("round 1 ok "), "{out}");
        assert_eq!(field(lines[1], "begun"), "-");
        assert_eq!(field(lines[1], "under_way"), "0");
        assert_eq!(world.borrow().reopens, 1);
        assert!(world.borrow().programs.is_empty(), "nothing begun");
        // The round's only call is the reopen: no sync, count, snapshot
        // or settle (P17 of the review of #173).
        assert_eq!(world.borrow().calls, ["reopen"], "{out}");
        assert_eq!(err, "");
    }

    /// Started again on the same note, `run` finds the pool suspended,
    /// does not reopen it, and ends with 11 again. Mutant: a second
    /// reopen.
    #[test]
    fn run_started_again_on_the_same_note_ends_with_11_and_no_reopen() {
        let world = lost_world(noted(Held::Unknown));
        assert_eq!(run(&world).0, exit::LOST);
        let (code, out, _) = run(&world);
        assert_eq!(code, exit::LOST, "{out}");
        let lost = out.lines().next().expect("a line");
        assert!(lost.contains(" held=unknown step=suspended reopen=- state=SUSPENDED "));
        assert!(lost.ends_with(" verdict=lost"), "{lost}");
        assert_eq!(world.borrow().reopens, 1);
    }

    /// A torn note counts as a failure while a client held the device
    /// (the lead's ruling), and the line names it torn. Mutant: a torn
    /// note taken as none.
    #[test]
    fn a_torn_note_is_a_lost_volume_named_torn() {
        let world = lost_world(Noted::NotWhole);
        let (code, out, _) = run(&world);
        assert_eq!(code, exit::LOST, "{out}");
        assert!(out.starts_with(&format!(
            "lost tank volume={} note=torn reason=- held=yes step=reopened",
            hex(&VOLUME)
        )));
        assert_eq!(world.borrow().reopens, 1);
    }

    /// A pool that is not imported is not reopened, and the volume is not
    /// lost for `run`: nothing is suspended, whatever the note says it
    /// held. Each round says the volume failed, touches nothing else, is
    /// not failed, and `run` goes on at its ticks (the lead's ruling on
    /// F4 of the review of #173). Mutants: a reopen of a pool not there;
    /// an end with 11; the round failed; the round going on to a begin;
    /// the watch taking the round's own note for news (rounds closer than
    /// the tick).
    #[test]
    fn a_lost_note_with_no_pool_imported_is_reported_failed_and_run_goes_on() {
        for noted in [noted(Held::Yes), noted(Held::Unknown), Noted::NotWhole] {
            let world = lost_world(noted);
            world.borrow_mut().pool = None;
            let (code, out, err) = run(&world);
            assert_eq!(code, exit::PUBLISHED, "{noted:?}: {out}{err}");
            let rounds = rounds(&out);
            assert_eq!(rounds.len(), 10, "{out}");
            for (i, round) in rounds.iter().enumerate() {
                assert!(round.starts_with(&format!("round {} ok ", i + 1)), "{out}");
                assert_eq!(field(round, "begun"), "-", "{out}");
                assert_eq!(field(round, "late_ms"), "0", "{out}");
            }
            let lost: Vec<&str> = out.lines().filter(|l| l.starts_with("lost ")).collect();
            assert_eq!(lost.len(), 10, "{out}");
            for line in lost {
                assert!(
                    line.ends_with(
                        " step=not-imported reopen=- state=- looked_ms=- verdict=failed"
                    ),
                    "{line}"
                );
            }
            assert!(
                err.contains("round 1: the volume failed in this boot (note=")
                    && err.contains(
                        "and the pool is not imported: nothing is suspended; run goes on"
                    ),
                "{err}"
            );
            assert_eq!(world.borrow().reopens, 0);
            assert!(world.borrow().programs.is_empty(), "nothing begun");
        }
    }

    /// A pool that does not read SUSPENDED within the look is not shown
    /// lost: the round fails, and the step is taken again, until the pool
    /// suspends; then `run` ends with 11 (the lead's ruling on F2 of the
    /// review of #173). The step is taken again [`QUICK_RETRY`] after a
    /// round that failed so, [`QUICK_RETRIES`] times in a row, each such
    /// round marked early and the round of the tick still on its tick;
    /// then at the ticks (the lead's ruling on D1 of the review of #173).
    /// Mutants: an end with 11 on a pool that reads ONLINE; the round not
    /// failed; no second step; no quick retry; more quick retries than
    /// the bound; a quick retry that uses up its tick (round 5 late, or
    /// none at 60 s); `early_ms` left out.
    #[test]
    fn a_pool_not_shown_suspended_is_tried_again_within_seconds_then_at_the_ticks() {
        let world = lost_world(noted(Held::Yes));
        // The reopen does nothing at first: the pool stays ONLINE.
        world.borrow_mut().suspends_after_ms = None;
        let keep = MemKeep::default();
        let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
        let start = mono(&world);
        let watched = world.clone();
        let mut go = until(&world, start + 600_000);
        let mut asked = move || {
            // From 120 s on, a reopen makes the pool suspend.
            if mono(&watched) >= start + 120_000 {
                watched.borrow_mut().suspends_after_ms = Some(1_050);
            }
            go()
        };
        let (code, out, err) = scheduled(&mut agent, Duration::from_secs(60), &mut asked);
        assert_eq!(code, exit::LOST, "{out}{err}");
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 12, "{out}");
        // Each look lasts LOOK_MAX (10 s): round 1 at 0 s, the quick
        // retries 5 s after each round ends (15, 30 and 45 s), the round
        // of the tick at 60 s, then 120 s, where the pool suspends.
        let early = [None, Some(45_000), Some(30_000), Some(15_000), None];
        for (i, early) in early.iter().enumerate() {
            assert!(
                lines[2 * i].ends_with(
                    " step=reopened reopen=ok state=ONLINE looked_ms=10000 verdict=retry"
                ),
                "{out}"
            );
            let round = lines[2 * i + 1];
            assert!(
                round.starts_with(&format!("round {} failed ", i + 1)),
                "{out}"
            );
            assert_eq!(field(round, "late_ms"), "0", "{out}");
            match early {
                Some(ms) => assert!(round.ends_with(&format!(" early_ms={ms}")), "{out}"),
                None => assert!(!round.contains("early_ms"), "{out}"),
            }
        }
        assert!(
            lines[10].ends_with(" state=SUSPENDED looked_ms=1250 verdict=lost"),
            "{out}"
        );
        assert!(lines[11].starts_with("round 6 ok "), "{out}");
        assert!(!lines[11].contains("early_ms"), "{out}");
        assert!(
            err.contains(
                "round 1: the volume is lost for this boot (note=whole reason=image-failed \
                 held=yes), and the pool was not shown suspended: the next round tries again"
            ),
            "{err}"
        );
        assert_eq!(world.borrow().reopens, 6);
        assert!(world.borrow().programs.is_empty(), "nothing begun");
    }

    /// After [`REOPEN_CAP`] reopens of one note that leave the pool
    /// unsuspended, the pool is reopened only at every [`REOPEN_CAP`]th
    /// round, and the rounds in between read its state only (`step=held`,
    /// `reopen=held`), with no quick retry; it is said once on standard
    /// error. A pool zed suspends meanwhile is found lost at the next
    /// round, held or not (the lead's ruling on the review of #173).
    /// Mutants: no cap; a cap that never reopens again; a cap that
    /// reopens once more and never after (G3 of the review of #179); a
    /// held round that reads nothing; quick retries past the cap; the cap
    /// said each round.
    #[test]
    fn reopens_that_leave_the_pool_online_are_capped() {
        let world = lost_world(noted(Held::Yes));
        world.borrow_mut().suspends_after_ms = None;
        let keep = MemKeep::default();
        let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
        let start = mono(&world);
        let (code, out, err) = scheduled(
            &mut agent,
            Duration::from_secs(60),
            &mut until(&world, start + 1_590_000),
        );
        assert_eq!(code, exit::PUBLISHED, "{out}{err}");
        let lines: Vec<&str> = out.lines().collect();
        let steps: Vec<&str> = lines.iter().step_by(2).copied().collect();
        let rounds: Vec<&str> = lines.iter().skip(1).step_by(2).copied().collect();
        // 4 rounds by 45 s (one and its three quick retries), then one a
        // tick: the 10th reopen at 360 s, held rounds from 420 s to 900 s,
        // the 10th round after the cap (960 s) reopens, held rounds again
        // from 1020 s to 1500 s, and the 20th after the cap (1560 s)
        // reopens.
        assert_eq!(rounds.len(), 30, "{out}");
        for (i, (step, round)) in steps.iter().zip(&rounds).enumerate() {
            assert!(
                round.starts_with(&format!("round {} failed ", i + 1)),
                "{out}"
            );
            if (10..19).contains(&i) || (20..29).contains(&i) {
                assert!(
                    step.ends_with(" step=held reopen=- state=ONLINE looked_ms=- verdict=retry"),
                    "{out}"
                );
                assert!(round.ends_with(" bound=0 reopen=held"), "{out}");
            } else {
                assert!(
                    step.contains(" step=reopened reopen=ok state=ONLINE "),
                    "{out}"
                );
                assert!(!round.contains("reopen=held"), "{out}");
            }
            if i >= 4 {
                assert!(!round.contains("early_ms"), "round {} early: {out}", i + 1);
            }
        }
        assert_eq!(world.borrow().reopens, 12);
        assert_eq!(
            err.matches("10 reopens of this note left the pool unsuspended")
                .count(),
            1,
            "{err}"
        );
        assert!(
            err.contains(
                "round 10: 10 reopens of this note left the pool unsuspended: it is reopened \
                 only every 10th round from now on"
            ),
            "{err}"
        );

        // zed suspends the pool at 500 s, during the held rounds: the next
        // round (13, at 540 s) finds it SUSPENDED with no reopen, and `run`
        // ends with 11.
        let world = lost_world(noted(Held::Yes));
        world.borrow_mut().suspends_after_ms = None;
        let keep = MemKeep::default();
        let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
        let start = mono(&world);
        let watched = world.clone();
        let mut go = until(&world, start + 990_000);
        let mut asked = move || {
            if mono(&watched) >= start + 500_000 && watched.borrow().suspended_at.is_none() {
                let at = watched.borrow().now_ms;
                watched.borrow_mut().suspended_at = Some(at);
            }
            go()
        };
        let (code, out, err) = scheduled(&mut agent, Duration::from_secs(60), &mut asked);
        assert_eq!(code, exit::LOST, "{out}{err}");
        let last: Vec<&str> = out.lines().rev().take(2).collect();
        assert!(
            last[1].contains(" step=suspended reopen=- state=SUSPENDED "),
            "{out}"
        );
        assert!(last[0].starts_with("round 13 ok "), "{out}");
        assert_eq!(world.borrow().reopens, 10);

        // Past the cap, a round that finds the pool not imported (from 400
        // to 430 s) ends the quick retries' run, and the held rounds after
        // it still come at the ticks: past the cap there is no quick retry.
        let world = lost_world(noted(Held::Yes));
        world.borrow_mut().suspends_after_ms = None;
        let keep = MemKeep::default();
        let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
        let start = mono(&world);
        let watched = world.clone();
        let pool = world.borrow().pool.clone();
        let mut go = until(&world, start + 700_000);
        let mut asked = move || {
            let now = mono(&watched);
            let gone = (start + 400_000..start + 430_000).contains(&now);
            watched.borrow_mut().pool = if gone { None } else { pool.clone() };
            go()
        };
        let (code, out, err) = scheduled(&mut agent, Duration::from_secs(60), &mut asked);
        assert_eq!(code, exit::PUBLISHED, "{out}{err}");
        let lines: Vec<&str> = out.lines().collect();
        // Rounds 1 to 10 reopen (the last at 360 s), 11 (420 s) finds no
        // pool, then held rounds at 480, 540, 600 and 660 s.
        assert_eq!(lines.len(), 30, "{out}");
        assert!(lines[20].contains(" step=not-imported "), "{out}");
        for i in [22, 24, 26, 28] {
            assert!(lines[i].contains(" step=held "), "{out}");
            assert!(!lines[i + 1].contains("early_ms"), "{out}");
        }
        assert_eq!(world.borrow().reopens, 10);
    }

    /// A volume lost while `run` waits, whose pool does not suspend: the
    /// rounds after the first step are the quick retries and then the
    /// ticks, never back to back: the watch takes each round's own note
    /// as no news (W12 of the review of #173). Mutants: the watch set
    /// only at the first round; no quick retry.
    #[test]
    fn rounds_on_a_lost_note_are_not_back_to_back() {
        let world = World::new(Mode::Idle);
        let failed_at = world.borrow().now_ms + 30_000;
        {
            let mut w = world.borrow_mut();
            w.noted = Some(noted(Held::Unknown));
            w.noted_from_ms = Some(failed_at);
            w.gone_from = Some(failed_at);
            w.suspends_after_ms = None;
        }
        let keep = MemKeep::default();
        let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
        let start = mono(&world);
        let (code, out, err) = scheduled(
            &mut agent,
            Duration::from_secs(60),
            &mut until(&world, start + 300_000),
        );
        assert_eq!(code, exit::PUBLISHED, "{out}{err}");
        // Round 1 at 0 s; the note at 30 s and its step at once (round 2,
        // early); three quick retries; the ticks at 120, 180 and 240 s.
        let rounds = rounds(&out);
        assert_eq!(rounds.len(), 8, "{out}");
        assert_eq!(world.borrow().reopens, 7, "{out}");
    }

    /// A volume lost while the syncs after a rewind import have not yet
    /// made the newest cut open as itself: the syncs stop on the news
    /// (`Stuck::Noted`), the round says why it began nothing, its line
    /// counts the syncs that returned and is not `bound`, and the next
    /// round takes the step (P19 and P20 of the review of #173).
    /// Mutants: the syncs not stopped by the note; `bound=1` on a stop by
    /// news; `synced=` not the syncs that returned.
    #[test]
    fn a_volume_lost_before_the_cut_opens_stops_the_syncs() {
        let world = rewound_t(5);
        let keep = MemKeep::default();
        let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
        let start = mono(&world);
        let watched = world.clone();
        let mut failed = false;
        let mut go = move || {
            let mut w = watched.borrow_mut();
            // After the first sync, while the newest cut is still behind.
            if w.synced_at.len() == 1 && !failed {
                failed = true;
                w.advance(Duration::from_secs(2));
                let now = w.now_ms;
                w.noted = Some(noted(Held::Yes));
                w.noted_from_ms = Some(now);
                w.gone_from = Some(now);
                w.suspends_after_ms = Some(1_050);
            }
            w.now_ms - crate::engine::fake::EPOCH_MS < start + 600_000
        };
        let (code, out, err) = scheduled(&mut agent, Duration::from_secs(60), &mut go);
        assert_eq!(code, exit::LOST, "{out}{err}");
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 3, "{out}");
        assert!(lines[0].starts_with("round 1 ok "), "{out}");
        assert_eq!(field(lines[0], "synced"), "1", "{out}");
        assert_eq!(field(lines[0], "bound"), "0", "{out}");
        assert_eq!(field(lines[0], "begun"), "-", "{out}");
        assert!(lines[1].starts_with("lost tank "), "{out}");
        assert!(lines[2].starts_with("round 2 ok "), "{out}");
        assert!(
            err.contains("round 1: no publish begun: the newest cut, of group ")
                && err.contains("the volume's failure note came"),
            "{err}"
        );
        assert_eq!(world.borrow().synced_at.len(), 1, "{out}");
        assert!(world.borrow().programs.is_empty(), "{out}");
    }

    /// A reopen refused because zed suspended the pool first is a lost
    /// volume: the look, not the command, is the signal. The reopen's
    /// error is on standard error. Mutant: a refused reopen taken as a
    /// failed step.
    #[test]
    fn a_refused_reopen_of_a_pool_zed_suspended_is_lost() {
        let world = lost_world(noted(Held::Yes));
        {
            // zed suspends the pool 100 ms after the step's first look,
            // which reads ONLINE, and the reopen is refused.
            let mut w = world.borrow_mut();
            w.reopen_refused = true;
            w.suspends_after_ms = None;
            let at = w.now_ms + 100;
            w.suspended_at = Some(at);
        }
        let (code, out, err) = run(&world);
        assert_eq!(code, exit::LOST, "{out}{err}");
        assert!(
            out.lines().next().is_some_and(|l| l.contains(
                " step=reopened reopen=failed state=SUSPENDED looked_ms=250 verdict=lost"
            )),
            "{out}"
        );
        assert!(err.contains("round 1: the reopen: "), "{err}");
    }

    /// A look at the pool's state that fails fails the round, and the
    /// next takes the step again; a look that fails after the reopen
    /// says the reopen's outcome and `state=unread` (F3 of the review of
    /// #173). Mutants: an end on an unread state; `reopen=-` after a
    /// reopen; the look's error not said.
    #[test]
    fn a_state_that_cannot_be_read_is_tried_again_at_the_next_round() {
        // Before the reopen: no reopen, `step=failed`.
        let world = lost_world(noted(Held::Yes));
        world.borrow_mut().pool_state_fails = 1;
        let (code, out, err) = run(&world);
        assert_eq!(code, exit::LOST, "{out}{err}");
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 4, "{out}");
        assert!(
            lines[0].ends_with(" step=failed reopen=- state=- looked_ms=- verdict=retry"),
            "{out}"
        );
        assert!(lines[1].starts_with("round 1 failed "), "{out}");
        assert!(lines[2].ends_with(" verdict=lost"), "{out}");
        assert!(lines[3].starts_with("round 2 ok "), "{out}");
        assert!(
            err.contains("round 1: ") && err.contains("cannot read the pool's state"),
            "{err}"
        );
        assert_eq!(world.borrow().reopens, 1);

        // After the reopen: the reopen is said, and the pool, which
        // suspended meanwhile, is found SUSPENDED at the next round.
        let world = lost_world(noted(Held::Yes));
        {
            let mut w = world.borrow_mut();
            w.pool_state_fails_after = 1;
            w.pool_state_fails = 1;
        }
        let (code, out, err) = run(&world);
        assert_eq!(code, exit::LOST, "{out}{err}");
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 4, "{out}");
        assert!(
            lines[0].ends_with(" step=reopened reopen=ok state=unread looked_ms=0 verdict=retry"),
            "{out}"
        );
        assert!(lines[1].starts_with("round 1 failed "), "{out}");
        assert!(
            lines[2].contains(" step=suspended reopen=- state=SUSPENDED "),
            "{out}"
        );
        assert!(
            err.contains(
                "round 1: the look at the pool's state after the reopen: \
                 zpool list: exit 1: cannot read the pool's state"
            ),
            "{err}"
        );
        assert_eq!(world.borrow().reopens, 1);
    }

    /// A note that cannot be read fails the round, which touches nothing
    /// else (a nit of the review of #173); the next read that finds it
    /// lost takes the step. Mutants: an unreadable note taken as none
    /// (the round not failed, or a begin); as lost.
    #[test]
    fn a_note_that_cannot_be_read_fails_the_round() {
        let world = lost_world(noted(Held::Yes));
        world.borrow_mut().note_read_fails = 1;
        let (code, out, err) = run(&world);
        assert_eq!(code, exit::LOST, "{out}{err}");
        let lines: Vec<&str> = out.lines().collect();
        assert!(lines[0].starts_with("round 1 failed "), "{out}");
        assert_eq!(field(lines[0], "begun"), "-", "{out}");
        assert!(
            !world.borrow().calls.contains(&"count"),
            "no ZFS call: {:?}",
            world.borrow().calls
        );
        assert!(lines[1].starts_with("lost tank "), "{out}");
        assert!(lines[2].starts_with("round 2 ok "), "{out}");
        assert!(
            err.contains("round 1: ") && err.contains("its failure note: "),
            "{err}"
        );
        assert_eq!(world.borrow().reopens, 1);
    }

    /// A volume that fails while `run` settles a publish, with the
    /// default tick of a minute, is stepped on within about a second,
    /// not at the next tick (F1 of the review of #173; the lead's
    /// ruling). The round under way ends early, and the next begins at
    /// once. Mutant: the note read only at a round's start (the reopen
    /// about 55 s after the failure).
    #[test]
    fn a_volume_lost_while_a_publish_settles_is_stepped_on_within_seconds() {
        let world = World::new(Mode::Busy);
        let failed_at = world.borrow().now_ms + 5_000;
        {
            // The daemon fails at +5 s: it leaves its note and answers
            // nothing more, so the publish stays under way.
            let mut w = world.borrow_mut();
            w.noted = Some(noted(Held::Yes));
            w.noted_from_ms = Some(failed_at);
            w.gone_from = Some(failed_at);
            w.suspends_after_ms = Some(1_050);
        }
        let (code, out, err) = run(&world);
        assert_eq!(code, exit::LOST, "{out}{err}");
        let lines: Vec<&str> = out.lines().collect();
        assert!(lines[0].starts_with("round 1 ok "), "{out}");
        assert_ne!(field(lines[0], "begun"), "-", "{out}");
        assert!(lines[1].starts_with("lost tank "), "{out}");
        assert!(lines[2].starts_with("round 2 ok "), "{out}");
        assert_eq!(field(lines[2], "under_way"), "1", "{out}");
        let reopened = world.borrow().suspended_at.expect("reopened") - 1_050;
        let after = reopened - failed_at;
        assert!(after <= 2_000, "the reopen {after} ms after the failure");
        assert_eq!(world.borrow().reopens, 1);
    }

    /// A volume lost during a rewind import's last sync, whose `cuts`
    /// then shows the newest cut opening as itself: the watch is asked
    /// before the begin, so no publish is begun, and the next round takes
    /// the step at once (Codex's P1 on #173). Mutant: the begin with no
    /// look at the watch after `sync_past`.
    #[test]
    fn a_volume_lost_during_the_syncs_begins_no_publish() {
        let world = rewound_t(5);
        let keep = MemKeep::default();
        let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
        let start = mono(&world);
        let watched = world.clone();
        let mut failed = false;
        let mut go = move || {
            let mut w = watched.borrow_mut();
            // The `go` after the third sync, which makes the newest cut
            // open as itself: the volume fails two seconds later, with
            // its note left and its daemon gone.
            if w.synced_at.len() == 3 && !failed {
                failed = true;
                w.advance(Duration::from_secs(2));
                let now = w.now_ms;
                w.noted = Some(noted(Held::Yes));
                w.noted_from_ms = Some(now);
                w.gone_from = Some(now);
                w.suspends_after_ms = Some(1_050);
            }
            w.now_ms - crate::engine::fake::EPOCH_MS < start + 600_000
        };
        let (code, out, err) = scheduled(&mut agent, Duration::from_secs(60), &mut go);
        assert_eq!(code, exit::LOST, "{out}{err}");
        let lines: Vec<&str> = out.lines().collect();
        assert!(lines[0].starts_with("round 1 ok "), "{out}");
        assert_eq!(field(lines[0], "synced"), "3", "{out}");
        assert_eq!(field(lines[0], "begun"), "-", "{out}");
        assert!(lines[1].starts_with("lost tank "), "{out}");
        assert!(lines[2].starts_with("round 2 ok "), "{out}");
        assert!(world.borrow().programs.is_empty(), "{out}");
        assert!(keep.0.borrow().record.is_none(), "{out}");
        assert_eq!(world.borrow().reopens, 1);
    }

    /// The same while `run` waits for its tick with nothing under way.
    /// Mutant: the note not read in the wait.
    #[test]
    fn a_volume_lost_while_run_waits_is_stepped_on_within_seconds() {
        let world = World::new(Mode::Idle);
        let failed_at = world.borrow().now_ms + 30_000;
        {
            let mut w = world.borrow_mut();
            w.noted = Some(noted(Held::Unknown));
            w.noted_from_ms = Some(failed_at);
            w.gone_from = Some(failed_at);
            w.suspends_after_ms = Some(1_050);
        }
        let (code, out, err) = run(&world);
        assert_eq!(code, exit::LOST, "{out}{err}");
        assert_eq!(rounds(&out).len(), 2, "{out}");
        let reopened = world.borrow().suspended_at.expect("reopened") - 1_050;
        let after = reopened - failed_at;
        assert!(after <= 1_250, "the reopen {after} ms after the failure");
    }

    /// A volume that failed with no client holding its device: said on
    /// standard error at each round, no pool touched (no ZFS call at all:
    /// no sync, begin or settle), each round `ok` with nothing begun, and
    /// `run` goes on (the lead's answer to Q2; Codex's P2 on #173).
    /// Mutants: a reopen; an end with 11; the round going on to the sync,
    /// the begin and the settle.
    #[test]
    fn a_volume_failed_with_no_client_touches_no_pool() {
        let world = lost_world(noted(Held::No));
        let (code, out, err) = run(&world);
        assert_eq!(code, exit::PUBLISHED, "{out}{err}");
        let rounds = rounds(&out);
        assert!(rounds.len() > 1, "{out}");
        for (i, round) in rounds.iter().enumerate() {
            assert!(round.starts_with(&format!("round {} ok ", i + 1)), "{out}");
            assert_eq!(field(round, "begun"), "-", "{out}");
        }
        assert!(
            world.borrow().calls.is_empty(),
            "no ZFS call: {:?}",
            world.borrow().calls
        );
        assert!(world.borrow().programs.is_empty(), "{out}");
        assert!(!out.contains("lost "), "{out}");
        assert!(
            err.contains(
                "round 1: the volume failed in this boot (a write or sync of the \
                 volume's image failed), and no client held its device: no pool is touched"
            ),
            "{err}"
        );
        assert_eq!(world.borrow().reopens, 0);
    }

    /// `publish` and `settle` refuse a lost volume with 11, and one that
    /// failed with no client with 1, touching no pool and beginning
    /// nothing (the lead's answer to Q5). Mutants: no refusal; a reopen;
    /// one code for both.
    #[test]
    fn publish_and_settle_refuse_a_failed_volume() {
        for (noted, want) in [
            (noted(Held::Yes), exit::LOST),
            (Noted::NotWhole, exit::LOST),
            (noted(Held::No), exit::ERROR),
        ] {
            for task in [Task::Publish, Task::Settle] {
                let world = lost_world(noted);
                let keep = MemKeep::default();
                let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
                let (code, out, err) = executed(&mut agent, &task, LIMIT);
                assert_eq!(code, want, "{task:?} {noted:?}: {out}{err}");
                assert_eq!(out, "");
                assert!(err.contains("nothing is published"), "{err}");
                assert_eq!(world.borrow().reopens, 0);
                assert!(world.borrow().programs.is_empty());
            }
        }
    }

    /// `publish` and `settle` with a note that cannot be read refuse with
    /// 1 and touch nothing (the review of #173). Mutant: the error taken
    /// as no note.
    #[test]
    fn publish_and_settle_refuse_a_note_that_cannot_be_read() {
        for task in [Task::Publish, Task::Settle] {
            let world = lost_world(noted(Held::Yes));
            world.borrow_mut().note_read_fails = 1;
            let keep = MemKeep::default();
            let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
            let (code, out, err) = executed(&mut agent, &task, LIMIT);
            assert_eq!(code, exit::ERROR, "{task:?}: {out}{err}");
            assert_eq!(out, "");
            assert!(err.contains("its failure note: "), "{err}");
            assert_eq!(world.borrow().reopens, 0);
            assert!(
                world.borrow().calls.is_empty(),
                "{:?}",
                world.borrow().calls
            );
        }
    }

    /// `run` ends with 12 after the round in which the daemon's
    /// attachment changed (a new attach: here a power cut), and goes on
    /// through a take-over, which keeps it. Mutants: no end; an end
    /// before the round line; an end at a take-over.
    #[test]
    fn run_ends_with_12_when_the_attachment_changes() {
        let world = World::new(Mode::Busy);
        world.borrow_mut().restart_at_cuts = Some((3, Restart::Reboot));
        let (code, out, err) = run(&world);
        assert_eq!(code, exit::MOVED, "{out}{err}");
        let last = out.lines().last().expect("a line");
        assert!(last.starts_with("round "), "{out}");
        assert!(
            err.contains("the daemon's attachment changed from ")
                && err.contains(": run ends, to be started again on the device as it is now"),
            "{err}"
        );

        let world = World::new(Mode::Busy);
        world.borrow_mut().restart_at_cuts = Some((3, Restart::TakeOver));
        let (code, out, err) = run(&world);
        assert_eq!(code, exit::PUBLISHED, "{out}{err}");
    }

    /// The agent's codes for a lost volume and a move are not
    /// `skyzfsd`'s 9 and 10 (the lead's ruling on F5 of the review of
    /// #173). Mutant: either back at 9 or 10.
    #[test]
    fn the_codes_of_a_lost_volume_and_a_move_are_not_the_daemons() {
        assert_eq!((exit::LOST, exit::MOVED), (11, 12));
        assert!(USAGE.contains("11 the volume lost") && USAGE.contains("12 the device"));
    }

    /// The `lost` line's text. Mutant: a field left out or misnamed.
    #[test]
    fn the_lost_line() {
        use crate::engine::{Note, Step};
        use crate::zfs::PoolState;
        let failure = Failure {
            held: Held::Unknown,
            reason: Reason::Marked,
            identity: [0; 16],
        };
        let step = Step::Reopened {
            error: Some("refused".into()),
            state: Some(PoolState("ONLINE".into())),
            unread: None,
            looked_ms: 10_000,
        };
        assert_eq!(
            lost_line("p", &[0xab; 16], &Note::Whole(failure), Some(&step)),
            format!(
                "lost p volume={} note=whole reason=marked held=unknown step=reopened \
                 reopen=failed state=ONLINE looked_ms=10000 verdict=retry\n",
                "ab".repeat(16)
            )
        );
        let unread = Step::Reopened {
            error: None,
            state: None,
            unread: Some("no".into()),
            looked_ms: 250,
        };
        assert!(lost_line("p", &[0; 16], &Note::Torn, Some(&unread))
            .ends_with(" step=reopened reopen=ok state=unread looked_ms=250 verdict=retry\n"));
        assert!(
            lost_line("p", &[0; 16], &Note::Torn, Some(&Step::NotImported))
                .ends_with(" step=not-imported reopen=- state=- looked_ms=- verdict=failed\n")
        );
        assert_eq!(
            lost_line("p", &[0; 16], &Note::Torn, None),
            format!(
                "lost p volume={} note=torn reason=- held=yes step=failed reopen=- state=- \
                 looked_ms=- verdict=retry\n",
                "00".repeat(16)
            )
        );
    }

    /// The lost lines and the round lines of a run, apart.
    fn steps_and_rounds(out: &str) -> (Vec<&str>, Vec<&str>) {
        (
            out.lines().filter(|l| l.starts_with("lost ")).collect(),
            out.lines().filter(|l| l.starts_with("round ")).collect(),
        )
    }

    /// Only a reopen that left the pool unsuspended counts toward the cap
    /// on reopens: ten rounds whose step failed before any reopen (the
    /// pool's state not read) count for nothing, and the eleventh round
    /// reopens (G1 of the review of #179). Mutant: every `retry` counted.
    #[test]
    fn a_step_that_failed_before_its_reopen_counts_for_no_cap() {
        let world = lost_world(noted(Held::Yes));
        {
            let mut w = world.borrow_mut();
            w.suspends_after_ms = None;
            w.pool_state_fails = REOPEN_CAP as u32;
        }
        let keep = MemKeep::default();
        let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
        let start = mono(&world);
        let (code, out, err) = scheduled(
            &mut agent,
            Duration::from_secs(60),
            &mut until(&world, start + 450_000),
        );
        assert_eq!(code, exit::PUBLISHED, "{out}{err}");
        let (steps, rounds) = steps_and_rounds(&out);
        // Rounds at 0, 5, 10 and 15 s (one and its three quick retries),
        // then a tick each to 360 s; the eleventh at 420 s.
        assert_eq!(rounds.len(), 11, "{out}");
        for step in &steps[..10] {
            assert!(step.contains(" step=failed reopen=- "), "{out}");
        }
        assert!(
            steps[10].contains(" step=reopened reopen=ok state=ONLINE "),
            "{out}"
        );
        assert_eq!(world.borrow().reopens, 1);
        assert!(!err.contains("reopens of this note"), "{err}");
    }

    /// Nor does a reopen after which the pool reads not imported
    /// (`verdict=failed`): ten rounds whose reopen exports the pool,
    /// imported again before the next round, count for nothing, and the
    /// eleventh round reopens too (G1b of the review of #182). Mutant:
    /// every reopen counted, whatever its verdict.
    #[test]
    fn a_reopen_that_leaves_the_pool_not_imported_counts_for_no_cap() {
        let world = lost_world(noted(Held::Yes));
        {
            let mut w = world.borrow_mut();
            w.suspends_after_ms = None;
            w.reopens_export = REOPEN_CAP as u32;
        }
        let keep = MemKeep::default();
        let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
        let start = mono(&world);
        let watched = world.clone();
        let mut go = until(&world, start + 630_000);
        let mut asked = move || {
            let mut w = watched.borrow_mut();
            if w.pool.is_none() {
                w.pool = w.exported.take();
            }
            drop(w);
            go()
        };
        let (code, out, err) = scheduled(&mut agent, Duration::from_secs(60), &mut asked);
        assert_eq!(code, exit::PUBLISHED, "{out}{err}");
        let (steps, rounds) = steps_and_rounds(&out);
        // A round a tick to 540 s, each reopened and found not imported
        // (no quick retry); the eleventh at 600 s reopens and leaves the
        // pool ONLINE.
        assert!(rounds.len() >= 11, "{out}");
        for step in &steps[..10] {
            assert!(step.contains(" step=reopened "), "{out}");
            assert!(step.ends_with(" verdict=failed"), "{out}");
        }
        assert!(
            steps[10].contains(" step=reopened reopen=ok state=ONLINE "),
            "{out}"
        );
        assert!(!out.contains("step=held"), "{out}");
        assert!(!err.contains("reopens of this note"), "{err}");
    }

    /// A round whose verdict is not `retry` ends a run of quick retries,
    /// so the next `retry` has its own: after a round and its three quick
    /// retries, a round on a pool not imported (`failed`), then a round
    /// that reopens it and leaves it ONLINE is tried again within seconds
    /// (G6 of the review of #179). Mutant: the quick retries not renewed.
    #[test]
    fn another_verdict_renews_the_quick_retries() {
        let world = lost_world(noted(Held::Yes));
        world.borrow_mut().suspends_after_ms = None;
        let keep = MemKeep::default();
        let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
        let start = mono(&world);
        let watched = world.clone();
        let mut stash = None;
        let mut go = until(&world, start + 230_000);
        let mut asked = move || {
            // The pool is exported from 100 s to 150 s: the round of
            // 120 s finds it not imported.
            let now = mono(&watched);
            let mut w = watched.borrow_mut();
            if (start + 100_000..start + 150_000).contains(&now) {
                if w.pool.is_some() {
                    stash = w.pool.take();
                }
            } else if stash.is_some() {
                w.pool = stash.take();
            }
            drop(w);
            go()
        };
        let (code, out, err) = scheduled(&mut agent, Duration::from_secs(60), &mut asked);
        assert_eq!(code, exit::PUBLISHED, "{out}{err}");
        let (steps, rounds) = steps_and_rounds(&out);
        // Rounds at 0, 15, 30, 45 s; 60 s (no quick retry left); 120 s, not
        // imported; 180 s, reopened; 195, 210 and 225 s, its quick
        // retries.
        assert_eq!(rounds.len(), 10, "{out}");
        assert!(steps[5].contains(" step=not-imported "), "{out}");
        assert!(steps[5].ends_with(" verdict=failed"), "{out}");
        assert!(steps[6].ends_with(" verdict=retry"), "{out}");
        assert!(!rounds[4].contains("early_ms"), "{out}");
        assert!(!rounds[5].contains("early_ms"), "{out}");
        assert!(!rounds[6].contains("early_ms"), "{out}");
        for round in &rounds[7..] {
            assert!(round.contains(" early_ms="), "{out}");
        }
        assert_eq!(world.borrow().reopens, 9);
    }

    /// Another note starts the counts again: past the cap on reopens of
    /// one note, a note of another identity is reopened at its first
    /// round and has its quick retries (G12 of the review of #179).
    /// Mutant: the counts kept across notes.
    #[test]
    fn another_note_starts_the_cap_and_the_quick_retries_again() {
        let world = lost_world(noted(Held::Yes));
        world.borrow_mut().suspends_after_ms = None;
        let keep = MemKeep::default();
        let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
        let start = mono(&world);
        let watched = world.clone();
        let mut go = until(&world, start + 520_000);
        let mut asked = move || {
            // At 400 s, after the cap (the 10th reopen at 360 s), the
            // note changes.
            let now = mono(&watched);
            if now >= start + 400_000 {
                let mut w = watched.borrow_mut();
                if w.noted == Some(noted(Held::Yes)) {
                    w.noted = Some(Noted::Failed(Failure {
                        held: Held::Yes,
                        reason: Reason::ImageFailed,
                        identity: [8; 16],
                    }));
                }
            }
            go()
        };
        let (code, out, err) = scheduled(&mut agent, Duration::from_secs(60), &mut asked);
        assert_eq!(code, exit::PUBLISHED, "{out}{err}");
        let (steps, rounds) = steps_and_rounds(&out);
        assert!(
            err.contains("round 10: 10 reopens of this note left the pool unsuspended"),
            "{err}"
        );
        // The round on the new note, early at about 400 s, reopens, and
        // so does each after it; the next is its quick retry (a quick
        // retry comes no later than the tick's round).
        assert!(rounds.len() >= 14, "{out}");
        for step in &steps[10..] {
            assert!(
                step.contains(" step=reopened reopen=ok state=ONLINE "),
                "{out}"
            );
        }
        assert!(rounds[10].contains(" early_ms="), "{out}");
        assert!(rounds[11].contains(" early_ms="), "{out}");
        assert_eq!(
            err.matches("reopens of this note left the pool unsuspended")
                .count(),
            1,
            "{err}"
        );
    }

    /// Another note starts the rounds between reopens past the cap
    /// again too: a note changed while the first note's cap was part-way
    /// through its rounds held reaches its own cap and is then held for
    /// nine rounds, not fewer, before its next reopen (G12b of the review
    /// of #182). Mutant: `since_cap` kept across notes.
    #[test]
    fn another_note_counts_its_own_rounds_past_the_cap() {
        let world = lost_world(noted(Held::Yes));
        world.borrow_mut().suspends_after_ms = None;
        let keep = MemKeep::default();
        let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
        let start = mono(&world);
        let watched = world.clone();
        let mut go = until(&world, start + 1_800_000);
        let mut asked = move || {
            // At 500 s, after two rounds held past the first note's cap
            // (the 10th reopen at 360 s, held at 420 and 480 s), the note
            // changes.
            let now = mono(&watched);
            if now >= start + 500_000 {
                let mut w = watched.borrow_mut();
                if w.noted == Some(noted(Held::Yes)) {
                    w.noted = Some(Noted::Failed(Failure {
                        held: Held::Yes,
                        reason: Reason::ImageFailed,
                        identity: [8; 16],
                    }));
                }
            }
            go()
        };
        let (code, out, err) = scheduled(&mut agent, Duration::from_secs(60), &mut asked);
        assert_eq!(code, exit::PUBLISHED, "{out}{err}");
        let (steps, _rounds) = steps_and_rounds(&out);
        assert_eq!(
            err.matches("10 reopens of this note left the pool unsuspended")
                .count(),
            2,
            "{err}"
        );
        // The runs of rounds held, in order: two of the first note, then
        // nine of the second, after which it reopens.
        let mut runs: Vec<(usize, Option<&str>)> = Vec::new();
        let mut held = 0;
        for step in &steps {
            if step.contains(" step=held ") {
                held += 1;
            } else if held > 0 {
                runs.push((held, Some(step)));
                held = 0;
            }
        }
        assert!(runs.len() >= 2, "{out}");
        assert_eq!(runs[0].0, 2, "{out}");
        assert_eq!(
            runs[1].0,
            usize::try_from(REOPEN_CAP - 1).expect("small"),
            "{out}"
        );
        assert!(
            runs[1]
                .1
                .is_some_and(|s| s.contains(" step=reopened reopen=ok state=ONLINE ")),
            "{out}"
        );
    }
}

/// Retention's asks within `run`'s rounds (M2 and L2 of the review of
/// #179; review's T1 and T2, adapted as said on each).
mod retention_in_rounds {
    use std::cell::Cell;

    use skyzfs_control::failure::{Failure, Held, Reason};

    use super::*;

    /// The fake daemon, whose `retire` is not answered: each costs
    /// `cost` of the fake clock (the daemon's answer limit while the
    /// uploader is in a long step) and is refused `no-answer`. At the
    /// first retire it may also leave a failure note, as of a volume
    /// lost then.
    struct Unanswered {
        daemon: FakeDaemon,
        cost: Duration,
        asked: Rc<Cell<usize>>,
        note_at_first: bool,
    }

    impl Daemon for Unanswered {
        fn ask(&mut self, request: &Request, manifest: &[u8]) -> io::Result<Reply> {
            if let Request::Retire(_) = request {
                let mut w = self.daemon.0.borrow_mut();
                if self.asked.get() == 0 && self.note_at_first {
                    w.noted = Some(Noted::Failed(Failure {
                        held: Held::Yes,
                        reason: Reason::ImageFailed,
                        identity: [7; 16],
                    }));
                    w.noted_from_ms = Some(w.now_ms);
                    w.suspends_after_ms = Some(1_050);
                }
                self.asked.set(self.asked.get() + 1);
                w.advance(self.cost);
                return Ok(Reply::Refused(
                    Code::NoAnswer,
                    "the uploader did not answer within 30 s".into(),
                ));
            }
            self.daemon.ask(request, manifest)
        }
        fn device(&mut self) -> io::Result<u64> {
            self.daemon.device()
        }
        fn failure(&mut self) -> io::Result<Option<Noted>> {
            self.daemon.failure()
        }
    }

    /// `--keep 1`.
    fn keep_one() -> Kept {
        Kept {
            keep: 1,
            ..Kept::default()
        }
    }

    /// Twelve names published on an idle world, by an agent of its own.
    fn twelve() -> (Rc<RefCell<World>>, MemKeep) {
        let world = World::new(Mode::Idle);
        let keep = MemKeep::default();
        let mut a = agent_on(&world, FakeDaemon(world.clone()), &keep);
        for _ in 0..12 {
            a.begin().expect("begun");
            a.settle(LIMIT).expect("settled");
            world.borrow_mut().advance(Duration::from_secs(3));
        }
        assert_eq!(a.record().published.len(), 12);
        (world, keep)
    }

    fn unanswered(
        world: &Rc<RefCell<World>>,
        note_at_first: bool,
    ) -> (Unanswered, Rc<Cell<usize>>) {
        let asked = Rc::new(Cell::new(0));
        let daemon = Unanswered {
            daemon: FakeDaemon(world.clone()),
            cost: Duration::from_secs(30),
            asked: asked.clone(),
            note_at_first,
        };
        (daemon, asked)
    }

    /// `run` retires the names past `--keep` at its rounds, at most
    /// [`crate::engine::STEPS_MAX`] a round, each told on a `retired`
    /// line before the round line (G11 of the review of #179). Mutant:
    /// `run` never retains.
    #[test]
    fn run_retires_the_names_past_keep_a_few_a_round() {
        let (world, keep) = twelve();
        let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
        let oldest: Vec<String> = agent
            .record()
            .published
            .iter()
            .map(|p| p.name.clone())
            .take(11)
            .collect();
        let start = mono(&world);
        let (_, out, err) = scheduled_kept(
            &mut agent,
            Duration::from_secs(60),
            keep_one(),
            &mut until(&world, start + 1_000),
        );
        let lines: Vec<&str> = out.lines().collect();
        let steps = crate::engine::STEPS_MAX;
        let told: Vec<String> = oldest[..steps]
            .iter()
            .map(|t| format!("retired {t}"))
            .collect();
        let retired: Vec<&str> = lines
            .iter()
            .copied()
            .filter(|l| l.starts_with("retired "))
            .collect();
        assert_eq!(retired, told, "{out}{err}");
        let round = lines
            .iter()
            .position(|l| l.starts_with("round 1 "))
            .expect("round 1");
        let last = lines
            .iter()
            .rposition(|l| l.starts_with("retired "))
            .expect("retired");
        assert!(last < round, "{out}");
        for t in &oldest[..steps] {
            assert!(!agent.record().names(t), "{t}");
        }
    }

    /// `run` gives up for good the names given up past
    /// `--abandoned-keep-s`, and keeps them before (G16 of the review of
    /// #179). Mutant: the setting not taken.
    #[test]
    fn run_takes_its_abandoned_keep() {
        for (abandoned_keep, gone) in [(Duration::ZERO, true), (Duration::from_secs(3600), false)] {
            let (world, keep) = twelve();
            let now = world.borrow().now_ms;
            let given_up = {
                let bytes = keep.0.borrow().record.clone().expect("a record");
                let mut record = Record::decode(&bytes).expect("decoded");
                let p = record.published.remove(0);
                record.abandoned.push(Abandoned {
                    name: p.name.clone(),
                    why: crate::record::Why::ManifestLost,
                    at_ms: now,
                    left: crate::record::Left::Members(p.members),
                });
                keep.0.borrow_mut().record = Some(record.encode().expect("encoded"));
                p.name
            };
            let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
            let start = mono(&world);
            let kept = Kept {
                abandoned_keep,
                ..Kept::default()
            };
            let (_, out, err) = scheduled_kept(
                &mut agent,
                Duration::from_secs(60),
                kept,
                &mut until(&world, start + 1_000),
            );
            let told = out.lines().any(|l| l == format!("retired {given_up}"));
            assert_eq!(told, gone, "{abandoned_keep:?}: {out}{err}");
            assert_eq!(agent.record().names(&given_up), !gone, "{out}");
        }
    }

    /// A round asks `retire` of no more names once one was not answered
    /// (L2 of the review of #179; its T1): eleven names past `--keep`,
    /// whose retires the daemon answers only at its limit (30 s), cost a
    /// round one ask, and the round ends within its tick. Each round
    /// asks again, once. Mutant: the round goes on asking after a
    /// `no-answer` (STEPS_MAX asks, 240 s a round).
    #[test]
    fn a_retire_not_answered_ends_the_round_s_retires() {
        let (world, keep) = twelve();
        let (daemon, asked) = unanswered(&world, false);
        let mut agent = agent_on(&world, daemon, &keep);
        let names: Vec<String> = agent
            .record()
            .published
            .iter()
            .map(|p| p.name.clone())
            .collect();
        let start = mono(&world);
        let (_, out, err) = scheduled_kept(
            &mut agent,
            Duration::from_secs(60),
            keep_one(),
            &mut until(&world, start + 150_000),
        );
        let rounds = rounds(&out);
        assert_eq!(rounds.len(), 3, "{out}{err}");
        for round in &rounds {
            let took = field(round, "took_ms").parse::<u64>().expect("ms");
            assert!(took < 60_000, "{round}");
        }
        assert_eq!(asked.get(), 3, "one retire a round: {out}{err}");
        // Nothing retired.
        for t in &names {
            assert!(agent.record().names(t), "{t} left: {out}");
        }
    }

    /// A volume lost while retention waits on a retire not answered is
    /// stepped on as soon as that ask ends: retention asks nothing more
    /// once the note has news, and the next round reads it (M2 of the
    /// review of #179, Codex's P1 on retain.rs:176; review's T2). Review
    /// asked for the reopen within 5 s of the failure; one ask already in
    /// flight is not cut (as in the settle, whose asks the watch also
    /// waits for), so the bound is that ask's 30 s and the note's read
    /// (at most [`crate::engine::NOTE_EVERY`] apart) and the reopen's 1 s:
    /// 35 s. Mutants: no halt on the note before the given-up names, the
    /// settle, or the next retire.
    #[test]
    fn a_volume_lost_during_retention_is_stepped_on_after_the_ask_in_flight() {
        let (world, keep) = twelve();
        let (daemon, asked) = unanswered(&world, true);
        let mut agent = agent_on(&world, daemon, &keep);
        let start = mono(&world);
        let (code, out, err) = scheduled_kept(
            &mut agent,
            Duration::from_secs(60),
            keep_one(),
            &mut until(&world, start + 900_000),
        );
        assert_eq!(code, exit::LOST, "{out}{err}");
        let failed_at = world.borrow().noted_from_ms.expect("noted");
        let reopened = world.borrow().suspended_at.expect("reopened") - 1_050;
        let after = reopened - failed_at;
        assert!(
            after <= 35_000,
            "the reopen {after} ms after the failure: {out}{err}"
        );
        assert_eq!(asked.get(), 1, "{out}{err}");
    }

    /// A few hours of give-ups do not stop the publishes (M1 of the
    /// review of #179, its T5; the lead's ruling): the uploader stops for
    /// 5 h, every publish is refused `stopped` and given up, a round
    /// each, past ABANDONED_MAX (256). The oldest give-up leaves early
    /// whenever it alone stands between the next begin and its room,
    /// `snap/T` looked up first, so every round begins, and the first
    /// round after the uploader is back publishes. Before the ruling,
    /// nothing began from about round 257 until the oldest aged out,
    /// a day after them.
    #[test]
    fn hours_of_give_ups_leave_room_and_the_publishes_resume_at_once() {
        let world = World::new(Mode::Busy);
        world.borrow_mut().refuse_every_publish = Some(Code::Stopped);
        let keep = MemKeep::default();
        let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
        let start = mono(&world);
        let every = Duration::from_secs(60);
        let (_, out, err) = scheduled(
            &mut agent,
            every,
            &mut until(&world, start + 5 * 3600 * 1000),
        );
        let lines = rounds(&out);
        assert!(lines.len() >= 290, "{} rounds in 5 h", lines.len());
        let idle: Vec<&str> = lines
            .iter()
            .copied()
            .filter(|l| field(l, "begun") == "-")
            .collect();
        assert!(
            idle.is_empty(),
            "rounds that began nothing: {idle:?}\n{err}"
        );
        let record = agent.record();
        assert_eq!(
            record.abandoned.len(),
            crate::record::ABANDONED_MAX - 1,
            "{err}"
        );
        assert!(
            out.lines().filter(|l| l.starts_with("retired ")).count() >= 30,
            "{out}"
        );
        // The uploader is back.
        world.borrow_mut().refuse_every_publish = None;
        let back = mono(&world);
        let (_, out2, err2) = scheduled(&mut agent, every, &mut until(&world, back + 60_000));
        let first = rounds(&out2);
        assert!(!first.is_empty(), "{out2}{err2}");
        assert_ne!(field(first[0], "begun"), "-", "{out2}{err2}");
        assert!(
            out2.lines().any(|l| l.starts_with("snap/")),
            "nothing published in the first round after the uploader is back: {out2}{err2}"
        );
    }

    /// The daemon of a stopped uploader as skyzfsd answers it: while
    /// `stopped` holds, a retire is refused `stopped`
    /// (`bins/skyzfsd/src/control.rs`, `RetireRefused::Stopped`). It
    /// counts the retires asked.
    struct StoppedRetires {
        daemon: FakeDaemon,
        stopped: Rc<Cell<bool>>,
        retires: Rc<Cell<usize>>,
    }

    impl Daemon for StoppedRetires {
        fn ask(&mut self, request: &Request, manifest: &[u8]) -> io::Result<Reply> {
            if let Request::Retire(_) = request {
                self.retires.set(self.retires.get() + 1);
                if self.stopped.get() {
                    return Ok(Reply::Refused(
                        Code::Stopped,
                        "the uploader steps no more; nothing was retired".into(),
                    ));
                }
            }
            self.daemon.ask(request, manifest)
        }
        fn device(&mut self) -> io::Result<u64> {
            self.daemon.device()
        }
        fn failure(&mut self) -> io::Result<Option<Noted>> {
            self.daemon.failure()
        }
    }

    /// As `hours_of_give_ups_leave_room_and_the_publishes_resume_at_once`,
    /// with eleven names marked to be retired when the uploader stops
    /// (`--keep 1` over twelve published), and their retires refused
    /// `stopped` as the publishes are (N1 of the review of #179; its
    /// scratch test, taken). The first retire refused `stopped` ends the
    /// round's retires (the lead's ruling), so the marked names cost one
    /// step a round and the early leave of the give-ups keeps its steps:
    /// every round begins, and the first round after the uploader is
    /// back publishes. Before the ruling, the eleven took all eight steps
    /// of each round, and from about round 257 nothing began.
    #[test]
    fn a_backlog_of_marked_names_does_not_starve_the_early_leave() {
        let (world, keep) = twelve();
        world.borrow_mut().mode = Mode::Busy;
        world.borrow_mut().refuse_every_publish = Some(Code::Stopped);
        let stopped = Rc::new(Cell::new(true));
        let retires = Rc::new(Cell::new(0));
        let daemon = StoppedRetires {
            daemon: FakeDaemon(world.clone()),
            stopped: stopped.clone(),
            retires: retires.clone(),
        };
        let mut agent = agent_on(&world, daemon, &keep);
        let every = Duration::from_secs(60);
        let start = mono(&world);
        let (_, out, err) = scheduled_kept(
            &mut agent,
            every,
            keep_one(),
            &mut until(&world, start + 5 * 3600 * 1000),
        );
        let lines = rounds(&out);
        assert!(lines.len() >= 290, "{} rounds in 5 h", lines.len());
        let idle = lines.iter().filter(|l| field(l, "begun") == "-").count();
        assert_eq!(idle, 0, "rounds that began nothing while stopped\n{err}");
        assert!(
            retires.get() <= lines.len(),
            "{} retires asked in {} rounds: more than one a round while stopped",
            retires.get(),
            lines.len()
        );
        let marked = agent
            .record()
            .published
            .iter()
            .filter(|p| p.retire.is_some())
            .count();
        assert_eq!(marked, 11, "the marked names stay marked while stopped");
        // The uploader is back.
        world.borrow_mut().refuse_every_publish = None;
        stopped.set(false);
        let back = mono(&world);
        let (_, out2, err2) = scheduled_kept(
            &mut agent,
            every,
            keep_one(),
            &mut until(&world, back + 60_000),
        );
        let first = rounds(&out2);
        assert!(!first.is_empty(), "{out2}{err2}");
        assert_ne!(field(first[0], "begun"), "-", "{out2}{err2}");
    }

    /// The fake daemon, whose `retire` is refused `pinned` (a clone
    /// holds the snapshot) while `on`.
    struct AllPinned {
        daemon: FakeDaemon,
        on: Rc<Cell<bool>>,
    }

    impl Daemon for AllPinned {
        fn ask(&mut self, request: &Request, manifest: &[u8]) -> io::Result<Reply> {
            if self.on.get() && matches!(request, Request::Retire(_)) {
                return Ok(Reply::Refused(Code::Pinned, "held by clone:c".into()));
            }
            self.daemon.ask(request, manifest)
        }
        fn device(&mut self) -> io::Result<u64> {
            self.daemon.device()
        }
        fn failure(&mut self) -> io::Result<Option<Noted>> {
            self.daemon.failure()
        }
    }

    /// Names held by pins are told at each round (the lead's rulings on
    /// N1 and L1 of #210's review): the round line's `pinned=` counts
    /// those known so far, at most [`crate::engine::PINNED_STEPS`] more a
    /// round, and once every place for a name being retired is taken
    /// the line says `marks=full` and standard error says, at that
    /// round, how many pins hold them. With [`RETIRING_MAX`] + 1 names
    /// and `--keep 1`, all of them held, the count reaches
    /// [`RETIRING_MAX`] by the eighth round.
    ///
    /// Plants: `pinned=` not written; `marks=full` not written; no line
    /// on standard error.
    #[test]
    fn run_tells_the_names_held_by_pins_at_each_round() {
        use crate::engine::PINNED_STEPS;
        use crate::record::RETIRING_MAX;
        let world = World::new(Mode::Idle);
        let keep = MemKeep::default();
        let on = Rc::new(Cell::new(false));
        let daemon = AllPinned {
            daemon: FakeDaemon(world.clone()),
            on: on.clone(),
        };
        let mut agent = agent_on(&world, daemon, &keep);
        for _ in 0..=RETIRING_MAX {
            agent.begin().expect("begun");
            agent.settle(LIMIT).expect("settled");
            world.borrow_mut().advance(Duration::from_secs(3));
        }
        on.set(true);
        let start = mono(&world);
        let n = RETIRING_MAX / PINNED_STEPS;
        let (_, out, err) = scheduled_kept(
            &mut agent,
            Duration::from_secs(60),
            keep_one(),
            &mut until(&world, start + (n as u64 - 1) * 60_000 + 1),
        );
        let rounds = rounds(&out);
        assert_eq!(rounds.len(), n, "{out}");
        let mut last = 0;
        for (i, line) in rounds.iter().enumerate() {
            let pinned: usize = field(line, "pinned").parse().expect("a count");
            assert!(
                pinned > last && pinned - last <= PINNED_STEPS,
                "round {}: {out}",
                i + 1
            );
            last = pinned;
            assert_eq!(field(line, "marks"), "full", "{out}");
            assert!(
                err.contains(&format!(
                    "skyzfs-agent: round {}: marks full, {pinned} held by pins: ",
                    i + 1
                )),
                "{err}"
            );
        }
        assert_eq!(last, RETIRING_MAX, "{out}");
        assert!(!out.contains("retired "), "{out}");
    }
}

/// `skyzfs-agent forget --name T --dir DIR` (the lead's ruling on
/// decision 3 of #179's review): one-shot, on the record alone.
mod forget {
    use std::path::Path;

    use super::*;
    use crate::record::{Retire, Store};

    const OTHER: &str = "skz-20261125T005300Z";

    fn published(name: &str, retire: Option<Retire>) -> Published {
        Published {
            name: name.into(),
            commit: [0xc1; 32],
            group: 30,
            members: vec![member("tank", 1), member("tank/db", 2)],
            at_ms: 1_700_000_100_000,
            retire,
        }
    }

    /// A record with a name kept, one being retired and one stopped
    /// `other`.
    fn record() -> Record {
        Record {
            published: vec![
                published("skz-20261125T005000Z", None),
                published("skz-20261125T005100Z", Some(Retire::Ref)),
                published(OTHER, Some(Retire::Other)),
            ],
            ..Record::new(VOLUME)
        }
    }

    /// `forget` on `dir`, once: its exit code, standard output and
    /// standard error.
    fn forgotten_once(dir: &Path, name: &str) -> (i32, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = super::forget(dir, name, &mut out, &mut err);
        let text = |b: Vec<u8>| String::from_utf8(b).expect("text");
        (code, text(out), text(err))
    }

    /// `forget` on `dir` where no agent holds it. A child that another
    /// test's thread forks holds a copy of the lock's file until it
    /// execs, so a directory let go just before can read as held for a
    /// moment (T1 of #184's review): a bounded number of tries, a
    /// little apart, while it reads held.
    fn forgotten(dir: &Path, name: &str) -> (i32, String, String) {
        let mut got = forgotten_once(dir, name);
        for _ in 0..100 {
            if got.0 != exit::HELD {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
            got = forgotten_once(dir, name);
        }
        got
    }

    /// The store of `dir`, let go just before: a bounded number of tries
    /// while a forked child may hold a copy of its lock (T1 of #184's
    /// review).
    fn opened(dir: &Path) -> Store {
        let mut got = Store::open(dir);
        for _ in 0..100 {
            if !matches!(got, Err(crate::record::OpenError::Held(_))) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
            got = Store::open(dir);
        }
        got.expect("opened")
    }

    /// The record in `dir`, read without its lock (T1 of #184's
    /// review: an open just after `forget` let go could read as held).
    fn peeked(dir: &Path) -> Loaded {
        crate::record::peek(dir).expect("read")
    }

    /// The line `forget` prints for `name`, published with `commit`.
    fn line(name: &str, commit: &[u8; 32]) -> String {
        format!(
            "forgotten {name} (stopped other; commit={}; {FORGOTTEN_BY_A_PERSON})\n",
            hex(commit)
        )
    }

    /// A directory with `record` saved in it, its lock let go.
    fn saved(record: &Record) -> (tempfile::TempDir, std::path::PathBuf) {
        let root = tempfile::tempdir().expect("a directory");
        let dir = root.path().join("vol");
        Store::open(&dir)
            .expect("opened")
            .save(record)
            .expect("saved");
        (root, dir)
    }

    fn bytes(dir: &Path) -> Vec<u8> {
        std::fs::read(dir.join("record")).expect("the record")
    }

    /// The name stopped `other` leaves the record, and nothing else of
    /// it changes; the line says so. Mutants: the record not saved,
    /// another name dropped, nothing printed, a code other than 0.
    #[test]
    fn a_name_stopped_other_leaves_the_record() {
        let (_root, dir) = saved(&record());
        let (code, out, err) = forgotten(&dir, OTHER);
        assert_eq!(code, exit::PUBLISHED, "{err}");
        assert_eq!(out, line(OTHER, &[0xc1; 32]));
        assert_eq!(err, "");
        let mut want = record();
        want.published.retain(|p| p.name != OTHER);
        assert_eq!(peeked(&dir), Loaded::Present(want));
        // Again: it is not there any more.
        let before = bytes(&dir);
        let (code, out, err) = forgotten(&dir, OTHER);
        assert_eq!((code, out.as_str()), (exit::ERROR, ""));
        assert!(err.contains("not in the record"), "{err}");
        assert_eq!(bytes(&dir), before);
    }

    /// A name that is not stopped `other` is refused with where it is,
    /// and the record's bytes stay as they were. Mutant: a name kept or
    /// being retired forgotten, or a refusal that exits 0.
    #[test]
    fn a_name_not_stopped_other_is_refused() {
        let (_root, dir) = saved(&record());
        let before = bytes(&dir);
        for (name, words) in [
            ("skz-20261125T005000Z", "kept"),
            ("skz-20261125T005100Z", "being retired"),
            ("skz-20261125T999999Z", "not in the record"),
        ] {
            let (code, out, err) = forgotten(&dir, name);
            assert_eq!((code, out.as_str()), (exit::ERROR, ""), "{name}");
            assert!(
                err.starts_with(&format!("skyzfs-agent: forget {name}: ")),
                "{err}"
            );
            assert!(err.contains(words), "{name}: {err}");
            assert!(err.contains("stopped `other`"), "{name}: {err}");
            assert_eq!(bytes(&dir), before, "{name}");
        }
    }

    /// While another agent (`run`) holds the directory, `forget` exits 8
    /// and changes nothing. Mutant: the lock not taken.
    #[test]
    fn a_directory_held_by_another_agent_is_not_touched() {
        let (_root, dir) = saved(&record());
        let before = bytes(&dir);
        let held = opened(&dir);
        let (code, out, err) = forgotten_once(&dir, OTHER);
        assert_eq!((code, out.as_str()), (exit::HELD, ""));
        assert!(err.contains("another agent holds"), "{err}");
        assert_eq!(bytes(&dir), before);
        drop(held);
        assert_eq!(forgotten(&dir, OTHER).0, exit::PUBLISHED);
    }

    /// A record that is corrupt is left for a person (6); a directory
    /// with no record, a path that is no directory, or none, is an
    /// error (1), and no record is made there (the lock's file is, as
    /// by any agent that opens the directory; N1 of #184's review).
    /// Mutants: a missing
    /// directory made, a corrupt record written over, absent taken as
    /// forgotten.
    #[test]
    fn no_record_or_a_corrupt_one_is_not_forgotten_from() {
        let root = tempfile::tempdir().expect("a directory");
        let missing = root.path().join("missing");
        let (code, _, err) = forgotten(&missing, OTHER);
        assert_eq!(code, exit::ERROR, "{err}");
        assert!(!missing.exists());

        let file = root.path().join("file");
        std::fs::write(&file, b"x").expect("written");
        let (code, _, err) = forgotten(&file, OTHER);
        assert_eq!(code, exit::ERROR, "{err}");
        assert!(err.contains("not a directory"), "{err}");

        let empty = root.path().join("empty");
        std::fs::create_dir(&empty).expect("made");
        let (code, out, err) = forgotten(&empty, OTHER);
        assert_eq!((code, out.as_str()), (exit::ERROR, ""));
        assert!(err.contains("no record"), "{err}");
        assert!(!empty.join("record").exists());

        let (_root, dir) = saved(&record());
        let mut corrupt = bytes(&dir);
        let last = corrupt.len() - 1;
        corrupt[last] ^= 1;
        std::fs::write(dir.join("record"), &corrupt).expect("written");
        let (code, out, err) = forgotten(&dir, OTHER);
        assert_eq!((code, out.as_str()), (exit::RECORD, ""));
        assert!(err.contains("corrupt"), "{err}");
        assert_eq!(bytes(&dir), corrupt);
    }

    /// Two names stopped `other` and one being retired: forgetting one
    /// leaves the other two as they were, and the line names the commit
    /// published under the one forgotten (G1 and L2 of #184's review;
    /// G1 is the reviewer's scratch test). Mutants: every name stopped
    /// `other` dropped, another's commit printed.
    #[test]
    fn one_name_stopped_other_leaves_and_no_other() {
        let mut first = published("skz-20261125T005200Z", Some(Retire::Other));
        first.commit = [0xa2; 32];
        let mut second = published(OTHER, Some(Retire::Other));
        second.commit = [0xa3; 32];
        let record = Record {
            published: vec![
                published("skz-20261125T005100Z", Some(Retire::Ref)),
                first,
                second,
            ],
            ..Record::new(VOLUME)
        };
        let (_root, dir) = saved(&record);
        let (code, out, err) = forgotten(&dir, OTHER);
        assert_eq!(code, exit::PUBLISHED, "{err}");
        assert_eq!(out, line(OTHER, &[0xa3; 32]));
        let mut want = record.clone();
        want.published.pop();
        assert_eq!(peeked(&dir), Loaded::Present(want));
    }

    /// A record of version 2 (no name published): a refusal leaves its
    /// bytes as version 2 wrote them, so a refusal saves nothing (G2 of
    /// #184's review, its scratch test: a record of version 3 cannot
    /// show it, since its save writes the same bytes). Mutant: the
    /// record saved after a refusal.
    #[test]
    fn a_refusal_writes_nothing_to_a_version_2_record() {
        let v2 = postcard::to_allocvec(&(
            VOLUME,
            None::<crate::record::Enrolled>,
            Vec::<crate::record::Publish>::new(),
            vec![("skz-20261125T005900Z".to_string(), Why::Person, 5u64)],
        ))
        .expect("a body");
        let mut bytes = crate::record::frame(&v2);
        bytes[4..6].copy_from_slice(&crate::record::VERSION_2.to_le_bytes());
        let end = bytes.len() - 32;
        let sum = blake3::hash(&bytes[..end]);
        bytes[end..].copy_from_slice(sum.as_bytes());
        let root = tempfile::tempdir().expect("a directory");
        let dir = root.path().join("vol");
        std::fs::create_dir(&dir).expect("made");
        std::fs::write(dir.join("record"), &bytes).expect("written");
        let (code, out, err) = forgotten(&dir, "skz-20261125T005900Z");
        assert_eq!((code, out.as_str()), (exit::ERROR, ""));
        assert!(err.contains("given up"), "{err}");
        assert_eq!(std::fs::read(dir.join("record")).expect("read"), bytes);
        assert!(!dir.join("agent").exists(), "a marker was written");
    }

    /// A save that fails: exit 1, no line printed, and the record as it
    /// was (G5 of #184's review). The save's temporary file is made a
    /// directory, so writing it fails. Mutants: the line printed before
    /// the save, a failed save taken as forgotten.
    #[test]
    fn a_save_that_fails_forgets_nothing() {
        let (_root, dir) = saved(&record());
        let before = bytes(&dir);
        std::fs::create_dir(dir.join(".record.tmp")).expect("in the way");
        let (code, out, err) = forgotten(&dir, OTHER);
        assert_eq!((code, out.as_str()), (exit::ERROR, ""), "{err}");
        assert!(
            err.starts_with(&format!("skyzfs-agent: forget {OTHER}: ")),
            "{err}"
        );
        assert_eq!(bytes(&dir), before);
    }

    /// A name with a control character is shown escaped in the refusal
    /// (N4 of #184's review).
    #[test]
    fn a_refused_name_is_shown_escaped() {
        let (_root, dir) = saved(&record());
        let (code, _, err) = forgotten(&dir, "skz\u{1b}[2Jx\n");
        assert_eq!(code, exit::ERROR, "{err}");
        assert!(
            err.contains("forget skz\\u{1b}[2Jx\\n: not in the record"),
            "{err}"
        );
        assert_eq!(err.matches('\n').count(), 1, "{err}");
    }
}

const RESTORE: &str = "--endpoint http://s3 --bucket b --source pg --snapshot t --clone pg-r \
                       --pool new --altroot /alt --work /w/r1 --launcher /usr/lib/l \
                       --reguid /usr/lib/g --plain";

fn restore_of(line: &str, hooks: bool) -> crate::restore::command::Restore {
    match parse(&args(line), hooks) {
        Ok(Command::Restore(r)) | Ok(Command::Browse(r)) => *r,
        other => panic!("{line:?}: {other:?}"),
    }
}

#[test]
fn restore_and_browse_are_parsed_with_their_options() {
    let r = restore_of(&format!("restore {RESTORE} --log /dev/nvme0n1p3"), false);
    assert_eq!(r.setup.skyzfsd, "skyzfsd");
    assert_eq!(r.setup.run_dir, PathBuf::from("/run/skyzfsd"));
    assert_eq!(r.setup.volume(), PathBuf::from("/w/r1/vol"));
    assert_eq!(
        (
            r.setup.endpoint.as_str(),
            r.setup.bucket.as_str(),
            r.setup.source.as_str()
        ),
        ("http://s3", "b", "pg")
    );
    assert_eq!(r.setup.clone, "pg-r");
    assert_eq!(r.setup.launcher, PathBuf::from("/usr/lib/l"));
    assert_eq!(r.setup.tool, PathBuf::from("/usr/lib/g"));
    assert_eq!(r.options.snapshot, "t");
    assert_eq!(r.options.pool, "new");
    assert_eq!(r.options.altroot, PathBuf::from("/alt"));
    assert_eq!(r.options.log.as_deref(), Some("/dev/nvme0n1p3"));
    assert_eq!(r.options.controls, Default::default());
    assert_eq!(r.pause, None);
    assert_eq!(r.setup.tool_ids, (65533, 65533));
    let ids = restore_of(
        &format!("restore {RESTORE} --log /l --reguid-ids 64000:64001"),
        false,
    );
    assert_eq!(ids.setup.tool_ids, (64000, 64001));
    assert!(matches!(
        parse(&args(&format!("restore {RESTORE} --log /l")), false),
        Ok(Command::Restore(_))
    ));
    let b = restore_of(
        &format!("browse {RESTORE} --skyzfsd /bin/skyzfsd --run-dir /run/x"),
        false,
    );
    assert!(matches!(
        parse(&args(&format!("browse {RESTORE}")), false),
        Ok(Command::Browse(_))
    ));
    assert_eq!(b.options.log, None);
    assert_eq!(b.setup.skyzfsd, "/bin/skyzfsd");
    assert_eq!(b.setup.run_dir, PathBuf::from("/run/x"));
}

/// `restore --hydrate[=MIB]` (M3.7): bare, the daemon's rate (no value
/// passed); with a value, 1 to 4096 MiB a second; absent, no hydration.
/// `browse` takes no `--hydrate`: a browse is let go, not kept.
///
/// Mutants: the value dropped; bare taken as absent; the range's ends
/// off by one; browse taking it.
#[test]
fn restore_takes_hydrate_bare_or_with_a_rate() {
    let r = restore_of(&format!("restore {RESTORE} --log /l"), false);
    assert_eq!(r.setup.hydrate, None);
    let r = restore_of(&format!("restore {RESTORE} --log /l --hydrate"), false);
    assert_eq!(r.setup.hydrate, Some(None));
    for mib in [1u64, 64, 4096] {
        let r = restore_of(
            &format!("restore {RESTORE} --hydrate={mib} --log /l"),
            false,
        );
        assert_eq!(r.setup.hydrate, Some(Some(mib)), "{mib}");
    }
    for (line, why) in [
        (
            format!("restore {RESTORE} --log /l --hydrate=0"),
            "--hydrate: \"0\" is not a whole number of MiB a second from 1 to 4096",
        ),
        (
            format!("restore {RESTORE} --log /l --hydrate=4097"),
            "--hydrate",
        ),
        (
            format!("restore {RESTORE} --log /l --hydrate=+5"),
            "--hydrate",
        ),
        (
            format!("restore {RESTORE} --log /l --hydrate=x"),
            "--hydrate",
        ),
        (
            format!("browse {RESTORE} --hydrate"),
            "browse takes no option --hydrate",
        ),
        (
            format!("restore {RESTORE} --log /l --hydrate --hydrate=2"),
            "--hydrate is given twice",
        ),
    ] {
        let got = refused(&line, false);
        assert!(got.contains(why), "{line:?}: {got:?}");
    }
    assert!(USAGE.contains("[--skyzfsd PATH] [--run-dir RUN] [--hydrate[=MIB]]"));
    assert!(USAGE.contains("the agent promotes nothing"));
}

#[test]
fn restore_and_browse_refuse_what_they_do_not_take() {
    for (line, why) in [
        (format!("restore {RESTORE}"), "--log is needed"),
        (
            format!("restore {RESTORE} --log dev/x"),
            "not an absolute path",
        ),
        (
            format!("browse {RESTORE} --log /l"),
            "browse takes no option --log",
        ),
        (
            format!("restore {RESTORE} --log /l --work r1").replacen("--work /w/r1 ", "", 1),
            "--work: \"r1\" is not an absolute path",
        ),
        (
            format!("restore {RESTORE} --log /l").replace("--snapshot t", "--snapshot a/b"),
            "--snapshot",
        ),
        (
            format!("restore {RESTORE} --log /l").replace("--pool new", "--pool mirror2"),
            "--pool",
        ),
        (
            format!("restore {RESTORE} --log /l").replace("--launcher /usr/lib/l", "--launcher l"),
            "--launcher",
        ),
        (
            format!("restore {RESTORE} --log /l").replace("--clone pg-r ", ""),
            "--clone is needed",
        ),
        (
            format!("restore {RESTORE} --log /l --keep 3"),
            "restore takes no option --keep",
        ),
        (
            format!("restore {RESTORE} --log /l --reguid-ids 0:64000"),
            "--reguid-ids",
        ),
        (
            format!("browse {RESTORE} --reguid-ids 65534:65534"),
            "--reguid-ids",
        ),
        (
            format!("restore {RESTORE} --log /l").replace("--altroot /alt", "--altroot alt"),
            "--altroot: \"alt\" is not an absolute path",
        ),
        (
            format!("restore {RESTORE} --log /l").replace("--altroot /alt", "--altroot /"),
            "--altroot: \"/\" is the root",
        ),
        (
            format!("browse {RESTORE}").replace("--altroot /alt", "--altroot //"),
            "--altroot: \"//\" is the root",
        ),
        (
            format!("restore {RESTORE} --log /l").replace("--altroot /alt", "--altroot /alt/.."),
            "--altroot: \"/alt/..\" has a . or .. component",
        ),
        (
            format!("browse {RESTORE}").replace("--altroot /alt", "--altroot /./alt"),
            "--altroot: \"/./alt\" has a . or .. component",
        ),
    ] {
        let got = refused(&line, true);
        assert!(got.contains(why), "{line:?}: {got:?}");
    }
}

#[test]
fn the_restores_controls_and_pause_are_test_hooks() {
    let hooks = [
        "--skip renames",
        "--mount-early",
        "--unguarded",
        "--pause-at import --pause-file /tmp/go",
    ];
    for hook in hooks {
        let line = format!("restore {RESTORE} --log /l {hook}");
        assert!(refused(&line, false).contains("test hook"), "{hook}");
    }
    assert!(refused(&format!("browse {RESTORE} --head"), false).contains("test hook"));
    let r = restore_of(
        &format!(
            "restore {RESTORE} --log /l --skip renames,rollback --mount-early --unguarded \
             --pause-at import,set:mountpoint:new/a --pause-file /tmp/go"
        ),
        true,
    );
    let c = &r.options.controls;
    assert_eq!(
        c.skip.iter().map(String::as_str).collect::<Vec<_>>(),
        ["renames", "rollback"]
    );
    assert!(c.mount_early && c.unguarded && !c.head);
    let pause = r.pause.expect("a pause");
    assert_eq!(
        pause.points.iter().map(String::as_str).collect::<Vec<_>>(),
        ["import", "set:mountpoint:new/a"]
    );
    assert_eq!(pause.file, PathBuf::from("/tmp/go"));
    assert!(
        restore_of(&format!("browse {RESTORE} --head"), true)
            .options
            .controls
            .head
    );
    for (line, why) in [
        (
            format!("restore {RESTORE} --log /l --skip mount"),
            "--skip: \"mount\"",
        ),
        (
            format!("restore {RESTORE} --log /l --pause-at import"),
            "go together",
        ),
        (
            format!("restore {RESTORE} --log /l --head"),
            "restore takes no option --head",
        ),
        (
            format!("browse {RESTORE} --unguarded"),
            "browse takes no option --unguarded",
        ),
        (
            format!("browse {RESTORE} --skip rollback"),
            "browse takes no option --skip",
        ),
    ] {
        let got = refused(&line, true);
        assert!(got.contains(why), "{line:?}: {got:?}");
    }
}

/// M3.5b's test hooks: `--kill-at POINT`, a point of the record, of a
/// step or of the undo, `--keep-on-failure` and `--undo-done`; refused in a build
/// without the hooks, and a point that is none refused.
#[test]
fn restore_takes_its_kill_points_keep_on_failure_and_undo_done_as_test_hooks() {
    let r = restore_of(&format!("restore {RESTORE} --log /l"), true);
    assert_eq!(
        (r.kill_at.as_deref(), r.keep_on_failure, r.undo_done),
        (None, false, false)
    );
    for point in [
        "record:begun",
        "record:cloned",
        "record:log-add",
        "record:done",
        "step:clone",
        "step:mount",
        "undo:export",
        "undo:record",
    ] {
        let r = restore_of(
            &format!("restore {RESTORE} --log /l --kill-at {point} --keep-on-failure --undo-done"),
            true,
        );
        assert_eq!(r.kill_at.as_deref(), Some(point));
        assert!(r.keep_on_failure && r.undo_done);
        let b = restore_of(&format!("browse {RESTORE} --kill-at {point}"), true);
        assert_eq!(b.kill_at.as_deref(), Some(point));
    }
    for (line, why) in [
        (
            format!("restore {RESTORE} --log /l --kill-at step:nothing"),
            "--kill-at: \"step:nothing\" is not one of record:begun, record:cloned, \
             record:log-add, record:done, step:",
        ),
        (
            format!("restore {RESTORE} --log /l --kill-at clone:after"),
            "is not one of",
        ),
    ] {
        match parse(&args(&line), true) {
            Err(Usage(w)) => assert!(w.contains(why), "{line}: {w}"),
            other => panic!("{line}: {other:?}"),
        }
    }
    for hook in ["--kill-at record:begun", "--keep-on-failure", "--undo-done"] {
        match parse(&args(&format!("restore {RESTORE} --log /l {hook}")), false) {
            Err(Usage(w)) => assert!(w.contains("is a test hook"), "{hook}: {w}"),
            other => panic!("{hook}: {other:?}"),
        }
    }
}

/// `run --scrub-every-s` sets the period of the agent's own scrub; no
/// other command takes it. Mutants: the option dropped, taken by
/// `publish`.
#[test]
fn run_takes_the_period_of_its_own_scrub() {
    assert_eq!(
        parse(&args(&format!("run {COMMON} --scrub-every-s 86400")), false),
        Ok(Command::Run {
            run: Run {
                scrub_every: Some(Duration::from_secs(86_400)),
                ..run()
            },
            every: EVERY_DEFAULT,
            kept: Kept::default(),
            metrics: None,
        })
    );
    assert!(
        refused(&format!("publish {COMMON} --scrub-every-s 5"), false)
            .contains("publish takes no option --scrub-every-s")
    );
    assert!(refused(&format!("run {COMMON} --scrub-every-s 0"), false).contains("at least 1"));
    let agent = configured(
        agent_on(&World::new(Mode::Idle), NoStatus, &MemKeep::default()),
        &Run {
            scrub_every: Some(Duration::from_secs(9)),
            ..run()
        },
    );
    assert_eq!(agent.scrub_every(), Some(Duration::from_secs(9)));
}

/// A daemon with no status, for a test that needs none of the world's.
struct NoStatus;

impl Daemon for NoStatus {
    fn ask(&mut self, _: &Request, _: &[u8]) -> io::Result<Reply> {
        Err(io::Error::new(io::ErrorKind::NotFound, "no daemon"))
    }
    fn device(&mut self) -> io::Result<u64> {
        Err(io::Error::new(io::ErrorKind::NotFound, "no device"))
    }
    fn failure(&mut self) -> io::Result<Option<Noted>> {
        Ok(None)
    }
}

/// `zpool` takes the volume, the run directory and the pool, then `--`
/// and one of the barred commands with arguments that name the pool.
/// Mutants: a command not barred taken; arguments not naming the pool
/// taken; the words after `--` read as options.
#[test]
fn zpool_is_parsed_with_its_command_after_a_double_dash() {
    for command in Barred::ALL {
        let line = format!(
            "zpool --volume /v --run /r --pool tank -- {} -f tank --x",
            command.word()
        );
        assert_eq!(
            parse(&args(&line), false),
            Ok(Command::Zpool(Zpool {
                volume: "/v".into(),
                run: "/r".into(),
                pool: "tank".into(),
                command,
                args: vec!["-f".into(), "tank".into(), "--x".into()],
            })),
            "{line}"
        );
    }
    let rows = [
        (
            "zpool --volume /v --run /r --pool tank",
            "needs `-- COMMAND",
        ),
        (
            "zpool --volume /v --run /r --pool tank --",
            "needs `-- COMMAND",
        ),
        (
            "zpool --volume /v --run /r --pool tank -- status tank",
            "\"status\" is not one of the commands barred",
        ),
        (
            "zpool --volume /v --run /r --pool tank -- scrub other",
            "do not name the pool \"tank\"",
        ),
        ("zpool --run /r --pool tank -- scrub tank", "--volume"),
        (
            "zpool --volume /v --run /r --pool tank --dir /d -- scrub tank",
            "zpool takes no option --dir",
        ),
    ];
    for (line, why) in rows {
        let got = refused(line, false);
        assert!(got.contains(why), "{line:?}: {got}");
    }
    assert!(USAGE.contains("skyzfs-agent zpool "));
    assert!(USAGE.contains("13 refused"));
}

/// `zpool` runs the person's command where no write is held, and is
/// refused with 13 and the reason while one is (M3.8, step 6). Mutants:
/// the refusal's code 1; the command run during the hold.
#[test]
fn zpool_is_refused_with_13_during_a_hold() {
    use crate::hold::{Held, Hold, Shown};
    let world = World::new(Mode::Idle);
    world.borrow_mut().status = Some(Shown {
        cache: true,
        held: Some(Held {
            writes: 1,
            oldest_ms: 70_000,
            hold: Hold::Bound,
        }),
    });
    let asked = Zpool {
        volume: "/v".into(),
        run: "/r".into(),
        pool: POOL.into(),
        command: Barred::Clear,
        args: vec![POOL.into()],
    };
    let mut err = Shared::default();
    let code = zpool(
        &mut FakeZfs(world.clone()),
        &mut FakeDaemon(world.clone()),
        &asked,
        &mut err,
    );
    assert_eq!(code, exit::BARRED);
    assert_eq!(exit::BARRED, 13);
    let said = err.text();
    assert!(
        said.starts_with("skyzfs-agent: `zpool clear` on tank is barred: "),
        "{said}"
    );
    assert!(world.borrow().barred.is_empty());
    world.borrow_mut().hold_ends_at = Some(0);
    let mut err = Shared::default();
    let code = zpool(
        &mut FakeZfs(world.clone()),
        &mut FakeDaemon(world.clone()),
        &asked,
        &mut err,
    );
    assert_eq!((code, err.text().as_str()), (exit::PUBLISHED, ""));
    assert_eq!(world.borrow().barred.len(), 1);
}

/// `run`'s watch says a hold at 60 s and at 240 s, from the status as
/// read; an unread status says nothing and keeps what was told. Mutant:
/// an unread status taken as the hold's end (60 s told again).
#[test]
fn the_watch_reports_a_hold_at_60_and_240_seconds() {
    use crate::hold::{Held, Hold, Shown};
    let shown = |oldest_ms| {
        Ok(Some(Shown {
            cache: true,
            held: Some(Held {
                writes: 2,
                oldest_ms,
                hold: Hold::Enospc,
            }),
        }))
    };
    let mut reports = Reports::default();
    assert_eq!(held_report("tank", shown(30_000), &mut reports), None);
    let line = held_report("tank", shown(60_500), &mut reports).expect("60 s");
    assert!(
        line.starts_with("skyzfs-agent: held tank after_s=60 writes=2 oldest_s=60 hold=enospc"),
        "{line}"
    );
    let unread = Err(io::Error::new(io::ErrorKind::InvalidData, "torn"));
    assert_eq!(held_report("tank", unread, &mut reports), None);
    assert_eq!(held_report("tank", shown(61_000), &mut reports), None);
    let line = held_report("tank", shown(240_000), &mut reports).expect("240 s");
    assert!(line.contains(" after_s=240 "), "{line}");
    assert_eq!(held_report("tank", Ok(None), &mut reports), None);
}

/// A round of `run` on a `cache` volume sets the periodic scrub off and
/// says so, and with `--scrub-every-s` begins the agent's own scrub once
/// the hold ends, saying first why it waits; the round line is as
/// before. Mutants: the care not taken in `run`; its words not said.
#[test]
fn a_round_on_a_cache_volume_tends_the_scrub() {
    use crate::hold::{Held, Hold, Shown};
    let world = World::new(Mode::Busy);
    world.borrow_mut().status = Some(Shown {
        cache: true,
        held: Some(Held {
            writes: 4,
            oldest_ms: 2_000,
            hold: Hold::Bound,
        }),
    });
    world.borrow_mut().hold_ends_at = Some(crate::engine::fake::EPOCH_MS + 3_000);
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep)
        .with_scrub_every(Duration::from_secs(24 * 3600));
    let start = mono(&world);
    let (code, out, err) = scheduled(
        &mut agent,
        Duration::from_secs(60),
        &mut until(&world, start + 90_000),
    );
    assert_eq!(code, exit::PUBLISHED, "{out}{err}");
    let lines: Vec<&str> = err.lines().collect();
    assert!(
        lines[0].starts_with(
            "skyzfs-agent: round 1: the agent's own scrub of tank waits for the hold's end: "
        ),
        "{err}"
    );
    assert_eq!(
        lines[1], "skyzfs-agent: round 1: the agent's own scrub of tank begun (waited_ms=3000)",
        "{err}"
    );
    assert!(
        lines[2].starts_with("skyzfs-agent: round 2: the periodic scrub of tank is off"),
        "{err}"
    );
    assert_eq!(lines.len(), 3, "{err}");
    assert_eq!(rounds(&out).len(), 2, "{out}");
    assert!(rounds(&out).iter().all(|r| r.contains(" ok ")), "{out}");
    assert_eq!(world.borrow().barred.len(), 1);
}

/// `run` says `scrub running=yes` again every 30 s while a scrub runs,
/// between its rounds too (the lead's ruling on M3.8 step 6b: the daemon
/// ends the pass-through 90 s after the last `yes`), with rounds 600 s
/// apart; once the scrub has ended (at 100 s here) it says `no` at its
/// next look, 30 s after the last `yes`, once, and nothing more.
/// Mutants: the word told only at the rounds (the daemon would end the
/// pass-through at 90 s); `no` not said until the next round.
#[test]
fn run_tells_a_scrub_again_every_30_s_between_its_rounds() {
    use crate::hold::Shown;
    let world = World::new(Mode::Idle);
    world.borrow_mut().status = Some(Shown {
        cache: true,
        held: None,
    });
    world.borrow_mut().scrubbing = true;
    let keep = MemKeep::default();
    let mut agent = agent_on(&world, FakeDaemon(world.clone()), &keep);
    let start = mono(&world);
    let w = world.clone();
    let mut go = move || {
        let now = mono(&w);
        if now >= start + 100_000 {
            w.borrow_mut().scrubbing = false;
        }
        now < start + 300_000
    };
    let (code, out, err) = scheduled(&mut agent, Duration::from_secs(600), &mut go);
    assert_eq!(code, exit::PUBLISHED, "{out}{err}");
    assert_eq!(rounds(&out).len(), 1, "{out}");
    let told = world.borrow().scrub_told_at.clone();
    assert_eq!(
        told.iter().map(|(_, yes)| *yes).collect::<Vec<_>>(),
        [true, true, true, true, false],
        "{told:?}"
    );
    assert!(told[0].0 < start + 1_000, "{told:?}");
    for pair in told.windows(2) {
        let gap = pair[1].0 - pair[0].0;
        assert!((30_000..30_000 + 250).contains(&gap), "{told:?}");
    }
}

/// `rebase` (M3.8 Q8): `--discard-local` needed, `--onto` 64
/// hexadecimal digits, `--yes` only with `--onto`, `--skyzfsd` taken,
/// and `--pool-exported` refused: the agent states it to `skyzfsd`
/// itself, once it has checked. The usage names the command and its
/// codes. Mutants: `--yes` without `--onto` let through; the operator's
/// statement taken from the agent's command line.
#[test]
fn rebase_is_parsed_with_its_options() {
    let head = "ab".repeat(32);
    let parsed = parse(
        &args(&format!(
            "rebase {COMMON} --plain --discard-local --onto {head} --yes --skyzfsd /bin/skyzfsd"
        )),
        false,
    );
    assert_eq!(
        parsed,
        Ok(Command::Rebase(rebase::Rebase {
            volume: "/v".into(),
            run: "/r".into(),
            device: "/dev/ublkb0".into(),
            pool: "tank".into(),
            dir: "/d".into(),
            kind: rebase::Kind::Discard,
            abort: false,
            onto: Some([0xab; 32]),
            yes: true,
            skyzfsd: "/bin/skyzfsd".into(),
            keys: crate::keys::Keys {
                plain: true,
                ..Default::default()
            },
        }))
    );
    assert_eq!(
        parse(
            &args(&format!("rebase {COMMON} --plain --discard-local")),
            false
        ),
        Ok(Command::Rebase(rebase::Rebase {
            volume: "/v".into(),
            run: "/r".into(),
            device: "/dev/ublkb0".into(),
            pool: "tank".into(),
            dir: "/d".into(),
            kind: rebase::Kind::Discard,
            abort: false,
            onto: None,
            yes: false,
            skyzfsd: "skyzfsd".into(),
            keys: crate::keys::Keys {
                plain: true,
                ..Default::default()
            },
        }))
    );
    for (line, says) in [
        (
            format!("rebase {COMMON} --plain"),
            "--discard-local or --keep-local",
        ),
        (
            format!("rebase {COMMON} --plain --discard-local --yes"),
            "--yes needs --onto HEAD",
        ),
        (
            format!("rebase {COMMON} --plain --discard-local --onto abc"),
            "not 64 hexadecimal digits",
        ),
        (
            format!("rebase {COMMON} --plain --discard-local --pool-exported"),
            "the agent checks that the pool is exported",
        ),
        (
            format!("rebase {COMMON} --plain --discard-local --pool-exported=agent"),
            "the agent checks that the pool is exported",
        ),
        (
            format!("rebase {COMMON} --plain --discard-local --limit-s 5"),
            "rebase takes no option --limit-s",
        ),
        (
            "rebase --volume /v --run /r --device /dev/ublkb0 --dir /d --discard-local --plain"
                .to_string(),
            "--pool is needed",
        ),
        (
            format!("publish {COMMON} --yes"),
            "publish takes no option --yes",
        ),
    ] {
        let why = refused(&line, false);
        assert!(why.contains(says), "{line}: {why}");
    }
    assert!(USAGE.contains("skyzfs-agent rebase  --volume VOL"));
    assert!(USAGE.contains("--pool-exported=agent"));
    assert!(USAGE.contains("14 the pool imported"));
    assert!(USAGE.contains("15 skyzfsd rebase refused as held"));
    assert!(USAGE.contains("16 nothing to rebase"));
}

/// `rebase --keep-local` (M3.10): exactly one kind, `--keep-local` taken
/// with `--onto` and `--yes` as `--discard-local` is; `--abort` only with
/// `--keep-local` and `--yes`, and never with `--onto`. The usage names
/// both forms and the codes 17 and 18.
#[test]
fn rebase_keep_local_is_parsed_with_its_options() {
    let head = "ab".repeat(32);
    let keep = |onto, yes, abort| {
        Ok(Command::Rebase(rebase::Rebase {
            volume: "/v".into(),
            run: "/r".into(),
            device: "/dev/ublkb0".into(),
            pool: "tank".into(),
            dir: "/d".into(),
            kind: rebase::Kind::Keep,
            abort,
            onto,
            yes,
            skyzfsd: "skyzfsd".into(),
            keys: crate::keys::Keys {
                plain: true,
                ..Default::default()
            },
        }))
    };
    assert_eq!(
        parse(
            &args(&format!(
                "rebase {COMMON} --plain --keep-local --onto {head} --yes"
            )),
            false
        ),
        keep(Some([0xab; 32]), true, false)
    );
    assert_eq!(
        parse(
            &args(&format!("rebase {COMMON} --plain --keep-local")),
            false
        ),
        keep(None, false, false)
    );
    assert_eq!(
        parse(
            &args(&format!(
                "rebase {COMMON} --plain --keep-local --abort --yes"
            )),
            false
        ),
        keep(None, true, true)
    );
    for (line, says) in [
        (
            format!("rebase {COMMON} --plain --discard-local --keep-local"),
            "--discard-local or --keep-local, not both",
        ),
        (
            format!("rebase {COMMON} --plain --keep-local --discard-local --onto {head} --yes"),
            "not both",
        ),
        (
            format!("rebase {COMMON} --plain --keep-local --yes"),
            "--yes needs --onto HEAD",
        ),
        (
            format!("rebase {COMMON} --plain --keep-local --abort"),
            "--abort needs --yes",
        ),
        (
            format!("rebase {COMMON} --plain --keep-local --abort --onto {head} --yes"),
            "--onto is not with --abort",
        ),
        (
            format!("rebase {COMMON} --plain --discard-local --abort --yes"),
            "--abort is only with --keep-local",
        ),
        (
            format!("rebase {COMMON} --plain --abort --yes"),
            "--discard-local or --keep-local",
        ),
        (
            format!("rebase {COMMON} --plain --keep-local --pool-exported=agent"),
            "the agent checks that the pool is exported",
        ),
        (
            format!("rebase {COMMON} --plain --keep-local --abort=1 --yes"),
            "--abort takes no value",
        ),
        (
            format!("publish {COMMON} --keep-local"),
            "publish takes no option --keep-local",
        ),
    ] {
        let why = refused(&line, false);
        assert!(why.contains(says), "{line}: {why}");
    }
    assert!(USAGE.contains("(--discard-local | --keep-local) [--onto HEAD --yes]"));
    assert!(USAGE.contains("--keep-local --abort --yes [--skyzfsd PATH]"));
    assert!(USAGE.contains("17 a keep's old base"));
    assert!(USAGE.contains("18 not enough free space for a keep"));
    assert_eq!((exit::OLD_BASE, exit::NO_SPACE), (17, 18));
}

/// `run --metrics-listen IP:PORT | --metrics-socket[=PATH]` (M4.1 part
/// B): off unless given; a loopback IP literal only, anything else a
/// usage error; the socket bare or with a path given inline; not both;
/// not taken by another command. Mutant: a non-loopback address taken,
/// both taken, a path after a bare `--metrics-socket` taken as its value,
/// `publish` taking them.
#[test]
fn run_takes_one_metrics_endpoint_on_loopback_only() {
    use skyzfs_control::metrics::At;
    let metrics = |extra: &str| match parse(&args(&format!("run {COMMON} {extra}")), false) {
        Ok(Command::Run { metrics, .. }) => Ok(metrics),
        Ok(other) => panic!("{other:?}"),
        Err(e) => Err(e),
    };
    assert_eq!(metrics(""), Ok(None));
    assert_eq!(
        metrics("--metrics-listen 127.0.0.1:9101"),
        Ok(Some(At::Tcp("127.0.0.1:9101".parse().expect("addr"))))
    );
    assert_eq!(metrics("--metrics-socket"), Ok(Some(At::Unix(None))));
    assert_eq!(
        metrics("--metrics-socket=/d/m.sock"),
        Ok(Some(At::Unix(Some("/d/m.sock".into()))))
    );
    for bad in [
        "--metrics-listen 0.0.0.0:9101",
        "--metrics-listen 192.168.0.9:9101",
        "--metrics-listen localhost:9101",
        "--metrics-listen 127.0.0.1:9101 --metrics-socket",
        "--metrics-socket /d/m.sock",
        "--metrics-socket=",
        "--metrics-listen",
    ] {
        assert!(metrics(bad).is_err(), "{bad} taken");
    }
    assert!(parse(&args(&format!("publish {COMMON} --metrics-socket")), false).is_err());
    assert!(USAGE.contains("[--metrics-listen IP:PORT | --metrics-socket[=PATH]]"));
    assert!(USAGE.contains("skyzfs_agent_rounds_total"));
}

/// `run` hands its figures over before its first round and after each
/// round's line, with what the line says: the rounds run, whether the
/// last failed and what it took, the publishes under way; and whether a
/// scrub's pass-through is told. On the engine's fakes and fake clock,
/// with a round whose save fails. Mutant: the figures handed over before
/// the round's end (plant A1: the round's count one behind), the failed
/// round not shown, the under way count of the start kept.
#[test]
fn run_hands_its_figures_over_after_each_round() {
    let world = World::new(Mode::Busy);
    let keep = SaveFails::new(|n, _| n == 2);
    let mut agent = Agent::new(
        FakeZfs(world.clone()),
        FakeDaemon(world.clone()),
        keep,
        FakeClock(world.clone()),
        VOLUME,
        POOL,
    )
    .expect("the agent");
    let start = mono(&world);
    let every = Duration::from_secs(60);
    let (mut out, mut err) = (Shared::default(), Shared::default());
    let mut posted = Vec::new();
    let code = schedule_with(
        &mut agent,
        every,
        Kept::default(),
        &mut until(&world, start + 150_000),
        &mut out,
        &mut err,
        &mut |figures| posted.push(*figures),
    );
    let (out, err) = (out.text(), err.text());
    assert_eq!(code, exit::PUBLISHED, "{out}{err}");
    let lines = rounds(&out);
    assert_eq!(lines.len(), 3, "{out}");
    assert_eq!(posted.len(), lines.len() + 1, "{posted:?}");
    assert_eq!(posted[0], crate::metrics::Figures::default());
    for (i, (line, figures)) in lines.iter().zip(&posted[1..]).enumerate() {
        assert_eq!(figures.rounds, i as u64 + 1, "{line}");
        assert_eq!(
            figures.last_round_failed,
            line.split(' ').nth(2) == Some("failed"),
            "{line}"
        );
        assert_eq!(
            figures.last_round_took_ms.to_string(),
            field(line, "took_ms")
        );
        assert_eq!(figures.under_way.to_string(), field(line, "under_way"));
        assert!(!figures.scrub_told, "{line}");
    }
    assert!(posted[1].last_round_failed && !posted[2].last_round_failed);
    // The text of the last figures.
    let text = crate::metrics::exposition(&posted[3], "/v");
    let samples = skyzfs_control::metrics::parse(&text).expect("read");
    let value = |name: &str| {
        samples
            .iter()
            .find(|s| s.name == name)
            .map(|s| s.value.clone())
    };
    assert_eq!(value("skyzfs_agent_rounds_total").as_deref(), Some("3"));
    assert_eq!(
        value("skyzfs_agent_last_round_failed").as_deref(),
        Some("0")
    );
}
