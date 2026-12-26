//! The command line as the kernel rig depends on it.

use std::path::Path;

use super::*;
use skyzfs_local::inplace::rebase::{Mode, Point};

fn args(line: &str) -> Vec<String> {
    line.split_whitespace().map(String::from).collect()
}

fn hooked(line: &str) -> Result<Command, UsageError> {
    parse_with(args(line), true)
}

fn plain(line: &str) -> Result<Command, UsageError> {
    parse_with(args(line), false)
}

fn serve(line: &str) -> Serve {
    match hooked(line) {
        Ok(Command::Serve(serve)) => serve,
        other => panic!("{line}: {other:?}"),
    }
}

/// The exit statuses are the numbers the rig expects: 0 after SIGTERM,
/// 1 for anything else, 2 for usage, 3 for a volume that failed while
/// serving, 4 for one refused because it failed in this boot, 5 for one
/// another instance holds, 6 for a detach of a device a client holds,
/// 7 for a kernel driver that broke its rule, 10 for a lease another
/// holder has. The help's table names each.
#[test]
fn the_exit_statuses_are_the_agreed_numbers() {
    let all = [
        (Exit::Done, 0),
        (Exit::Error, 1),
        (Exit::Usage, 2),
        (Exit::Failed, 3),
        (Exit::RefusedFailed, 4),
        (Exit::RefusedHeld, 5),
        (Exit::DeletedHeld, 6),
        (Exit::BrokenRule, 7),
        (Exit::CommitRefused, 8),
        (Exit::NotStarted, 9),
        (Exit::LeaseHeld, 10),
        (Exit::StopForced, 11),
        (Exit::NoStop, 12),
        (Exit::RebaseBegun, 13),
        (Exit::OldBase, 17),
        (Exit::NoSpace, 18),
        (Exit::DoesNotOpen, 19),
        (Exit::RefusedByMark, 20),
    ];
    let table = HELP
        .split_once("Exit statuses:")
        .map(|(_, table)| table)
        .expect("the help has a table of exit statuses");
    for (exit, status) in all {
        assert_eq!(exit.status(), status);
        assert!(
            table.contains(&format!(" {status} ")) || table.contains(&format!("\n{status} ")),
            "the help's table lacks {status}"
        );
    }
    assert!(HELP.contains("7 the kernel's driver broke its rule"));
    assert!(HELP.contains("8 the kernel's driver refused an answer of serve's"));
    assert!(HELP.contains("9 serve gave the device's start up"));
    assert!(HELP.contains("retry the serve once; a second 9 is for a person"));
    assert!(HELP.contains("10 refused, another holder has the volume's lease"));
    assert!(HELP.contains("12 rebase refused: head descends from the volume's base"));
    assert!(HELP.contains("13 serve refused: a rebase of the volume has begun"));
    assert!(HELP.contains("17 rebase --keep-local: the old base cannot be read"));
    assert!(HELP.contains("18 rebase --keep-local: not enough free space"));
    assert!(HELP.contains("19 the passphrase does not open this volume, or its header is damaged"));
    assert!(
        HELP.contains("\n20 refs refused by refs.mark: see accept-refs; nothing was done"),
        "the help's table lacks 20"
    );
    assert_eq!(
        Exit::DoesNotOpen.status(),
        skyzfs_keys::exit::DOES_NOT_OPEN,
        "the status skyzfs-keys gives node B and the agent"
    );
}

/// `rebase` (M3.8 Q8): `--discard-local` and `--pool-exported` are
/// required, the latter bare (the operator's statement) or `=agent`;
/// `--yes` needs `--onto`, 64 hexadecimal digits; the dry run is
/// `rebase` without `--yes`.
#[test]
fn rebase_takes_the_discard_the_statement_and_an_approved_head() {
    let head = "4e".repeat(32);
    let rebasing = |line: &str| match plain(line) {
        Ok(Command::Rebase(rebasing)) => rebasing,
        other => panic!("{line}: {other:?}"),
    };
    let volume = Volume {
        dir: "/v/a".into(),
        run_dir: DEFAULT_RUN_DIR.into(),
    };
    assert_eq!(
        rebasing("rebase --dir /v/a --discard-local --pool-exported"),
        Rebasing {
            volume: volume.clone(),
            mode: Mode::Discard,
            stated: Stated::Operator,
            onto: None,
            yes: false,
            abort: false,
            kill_at: None,
            plants: Vec::new(),
            key: KeyOptions::default(),
        }
    );
    assert_eq!(
        rebasing(&format!(
            "rebase --pool-exported=agent --onto {head} --yes --discard-local --dir /v/a \
             --run-dir /r"
        )),
        Rebasing {
            volume: Volume {
                run_dir: "/r".into(),
                ..volume.clone()
            },
            mode: Mode::Discard,
            stated: Stated::Agent,
            onto: Some([0x4e; 32]),
            yes: true,
            abort: false,
            kill_at: None,
            plants: Vec::new(),
            key: KeyOptions::default(),
        }
    );
    assert_eq!(
        rebasing(&format!(
            "rebase --dir /v/a --discard-local --pool-exported --onto {head}"
        ))
        .onto,
        Some([0x4e; 32]),
        "a dry run may name the head"
    );
    for (line, error) in [
        (
            "rebase --dir /v/a --pool-exported".to_string(),
            UsageError::Missing("--discard-local or --keep-local"),
        ),
        (
            "rebase --dir /v/a --discard-local".to_string(),
            UsageError::Missing("--pool-exported"),
        ),
        (
            "rebase --discard-local --pool-exported".to_string(),
            UsageError::Missing("--dir"),
        ),
        (
            "rebase --dir /v/a --discard-local --pool-exported=operator".to_string(),
            UsageError::Value("--pool-exported".into(), "bare, or =agent"),
        ),
        (
            "rebase --dir /v/a --discard-local --pool-exported=".to_string(),
            UsageError::Value("--pool-exported".into(), "an empty value"),
        ),
        (
            "rebase --dir /v/a --discard-local --pool-exported --yes".to_string(),
            UsageError::Value(
                "--yes".into(),
                "needs --onto HEAD, the head the dry run printed",
            ),
        ),
        (
            "rebase --dir /v/a --discard-local --pool-exported --onto 4e4e --yes".to_string(),
            UsageError::Value("--onto".into(), "not 64 hexadecimal digits"),
        ),
        (
            "rebase --dir /v/a --discard-local=yes --pool-exported".to_string(),
            UsageError::Value("--discard-local".into(), "takes no value"),
        ),
        (
            "rebase --dir /v/a --discard-local --pool-exported --keep-local".to_string(),
            UsageError::Refused(
                "--discard-local and --keep-local: one or the other, not both".into(),
            ),
        ),
        (
            "rebase --dir /v/a --discard-local --pool-exported --abort --yes".to_string(),
            UsageError::Value(
                "--abort".into(),
                "only with --keep-local: a discard has no abort",
            ),
        ),
    ] {
        assert_eq!(plain(&line), Err(error), "{line}");
    }
    assert!(USAGE.contains("skyzfsd rebase --dir DIR --discard-local --pool-exported[=agent]"));
    // The test hook: each step of the discard by name, in a build with
    // the hooks only.
    use skyzfs_local::inplace::rebase::Step;
    let line = format!("rebase --dir /v/a --discard-local --pool-exported --onto {head} --yes");
    for step in Step::ALL {
        let hooked_line = format!("{line} --kill-at-rebase {}", step.name());
        match hooked(&hooked_line) {
            Ok(Command::Rebase(rebasing)) => {
                assert_eq!(rebasing.kill_at, Some(Point::Step(step)))
            }
            other => panic!("{hooked_line}: {other:?}"),
        }
        assert_eq!(
            plain(&hooked_line),
            Err(UsageError::TestOnly("--kill-at-rebase".into()))
        );
        assert!(
            HOOKS_USAGE.contains(&format!("|{}", step.name()))
                || HOOKS_USAGE.contains(&format!("--kill-at-rebase {}|", step.name())),
            "{step:?}"
        );
    }
    assert_eq!(
        hooked(&format!("{line} --kill-at-rebase pin")),
        Err(UsageError::Value(
            "--kill-at-rebase".into(),
            "not record, begun, token, slots, map, punch, removed, fetch:N, firm, batch:N, \
             copies, rebased or abort"
        ))
    );
    assert!(HELP.contains("--pool-exported=agent, which skyzfs-agent passes"));
}

/// `rebase --keep-local` (M3.10): the same statement and approval as a
/// discard; `--abort` with `--keep-local` and `--yes` only, no `--onto`
/// and no statement needed; each kill point of a keep, of an abort and
/// of a discard by name, and only where that rebase reaches it (else
/// refused, so a rig's kill is never silently not made); the plants,
/// each by name, for a keep only. Mutants: a point taken where it never
/// occurs; a plant parsed as another; a hook taken by the default build.
#[test]
fn rebase_keeps_aborts_and_takes_the_keeps_hooks() {
    use skyzfs_local::inplace::rebase::keep::Plant;
    let head = "4e".repeat(32);
    let parsed = |line: &str| match hooked(line) {
        Ok(Command::Rebase(rebasing)) => rebasing,
        other => panic!("{line}: {other:?}"),
    };
    let keep = format!("rebase --dir /v/a --keep-local --pool-exported=agent --onto {head} --yes");
    let rebasing = parsed(&keep);
    assert_eq!(rebasing.mode, Mode::Keep);
    assert_eq!(rebasing.stated, Stated::Agent);
    assert_eq!(rebasing.onto, Some([0x4e; 32]));
    assert!(rebasing.yes && !rebasing.abort);
    let dry = parsed("rebase --dir /v/a --keep-local --pool-exported");
    assert_eq!((dry.mode, dry.yes, dry.onto), (Mode::Keep, false, None));
    let abort = parsed("rebase --dir /v/a --keep-local --abort --yes");
    assert!(abort.abort && abort.yes);
    assert_eq!(abort.mode, Mode::Keep);
    for (line, error) in [
        (
            "rebase --dir /v/a --keep-local --abort".to_string(),
            UsageError::Value(
                "--abort".into(),
                "needs --yes: it rolls back the keep begun",
            ),
        ),
        (
            format!("rebase --dir /v/a --keep-local --abort --onto {head} --yes"),
            UsageError::Value(
                "--onto".into(),
                "not with --abort: the keep begun is rolled back, onto nothing",
            ),
        ),
        (
            "rebase --dir /v/a --keep-local".to_string(),
            UsageError::Missing("--pool-exported"),
        ),
        (
            "rebase --dir /v/a --keep-local --pool-exported --yes".to_string(),
            UsageError::Value(
                "--yes".into(),
                "needs --onto HEAD, the head the dry run printed",
            ),
        ),
    ] {
        assert_eq!(hooked(&line), Err(error.clone()), "{line}");
        assert_eq!(plain(&line), Err(error), "{line}");
    }
    // The kill points: each where it occurs, refused where it does not.
    let discard = format!("rebase --dir /v/a --discard-local --pool-exported --onto {head} --yes");
    let abort_line = "rebase --dir /v/a --keep-local --abort --yes".to_string();
    let names = [
        "record", "begun", "token", "slots", "map", "punch", "removed", "fetch:1", "fetch:30",
        "firm", "batch:2", "copies", "rebased", "abort",
    ];
    for (line, mode, aborting) in [
        (&keep, Mode::Keep, false),
        (&discard, Mode::Discard, false),
        (&abort_line, Mode::Keep, true),
    ] {
        for name in names {
            let point = Point::named(name).expect("a point");
            assert_eq!(point.name(), name);
            let hooked_line = format!("{line} --kill-at-rebase {name}");
            let occurs = match (mode, aborting) {
                (_, true) => ["abort", "removed"].contains(&name),
                (Mode::Discard, _) => [
                    "record", "begun", "token", "slots", "map", "punch", "removed",
                ]
                .contains(&name),
                (Mode::Keep, _) => !["slots", "map", "punch", "abort"].contains(&name),
            };
            match hooked(&hooked_line) {
                Ok(Command::Rebase(rebasing)) if occurs => {
                    assert_eq!(rebasing.kill_at, Some(point), "{hooked_line}")
                }
                Err(UsageError::Refused(why)) if !occurs => {
                    assert!(why.contains("never reaches it"), "{why}")
                }
                other => panic!("{hooked_line}: {other:?}"),
            }
            assert_eq!(
                plain(&hooked_line),
                Err(UsageError::TestOnly("--kill-at-rebase".into()))
            );
        }
    }
    for bad in ["fetch:0", "fetch:", "batch:x", "fetch", "firm:1"] {
        assert!(
            matches!(
                hooked(&format!("{keep} --kill-at-rebase {bad}")),
                Err(UsageError::Value(..))
            ),
            "{bad}"
        );
    }
    for words in [
        "record|begun|fetch:N|firm|batch:N|copies|token",
        "rebased|removed] (with --keep-local)",
        "abort|removed] (with --keep-local --abort)",
    ] {
        assert!(HOOKS_USAGE.contains(words), "{words}");
    }
    // The plants: each by name, more than one, a keep's only.
    for plant in Plant::ALL {
        let line = format!("{keep} --plant {}", plant.name());
        assert_eq!(parsed(&line).plants, vec![plant]);
        assert!(HOOKS_USAGE.contains(plant.name()), "{plant:?}");
        assert_eq!(plain(&line), Err(UsageError::TestOnly("--plant".into())));
        for other in [&discard, &abort_line] {
            assert!(matches!(
                hooked(&format!("{other} --plant {}", plant.name())),
                Err(UsageError::Refused(_))
            ));
        }
    }
    assert_eq!(
        parsed(&format!(
            "{keep} --plant keep-no-slot-check --plant keep-base-early"
        ))
        .plants,
        vec![Plant::NoSlotCheck, Plant::BaseEarly]
    );
    assert!(matches!(
        hooked(&format!("{keep} --plant keep-nothing")),
        Err(UsageError::Value(..))
    ));
    assert!(USAGE.contains("skyzfsd rebase --dir DIR --keep-local --abort --yes"));
    assert!(HELP.contains("keep: batch N firm"));
}

/// `demote` (M3.7): the directory, a bound in bytes and the run
/// directory; its kill points and plants by name in a build with the
/// hooks only. Mutants: a step or a plant parsed as another; a hook
/// taken by the default build; a bound dropped.
#[test]
fn demote_takes_a_bound_and_its_hooks_by_name() {
    let demoting = |line: &str| match hooked(line) {
        Ok(Command::Demote(demoting)) => demoting,
        other => panic!("{line}: {other:?}"),
    };
    let bare = demoting("demote --dir /v/a");
    assert_eq!(bare.volume.dir, Path::new("/v/a"));
    assert_eq!(
        (bare.bound, bare.kill_at, bare.plants.len()),
        (None, None, 0)
    );
    assert_eq!(bare.dirty_data_max, Path::new(crate::bound::DIRTY_DATA_MAX));
    let bounded = demoting("demote --bound=268435456 --run-dir /r --dir /v/a");
    assert_eq!(bounded.bound, Some(256 << 20));
    assert_eq!(
        plain("demote --dir /v/a --bound 268435456").map(|_| ()),
        Ok(())
    );
    assert!(plain("demote --dir /v/a --bound x").is_err());
    assert!(plain("demote --bound 268435456").is_err());
    assert!(plain("demote --dir /v/a --hydrate").is_err());
    assert!(!bare.dry_run);
    assert!(demoting("demote --dir /v/a --dry-run").dry_run);
    assert!(matches!(
        plain("demote --dry-run --dir /v/a --bound 268435456"),
        Ok(Command::Demote(Demoting { dry_run: true, bound: Some(b), .. })) if b == 256 << 20
    ));
    assert!(plain("demote --dir /v/a --dry-run=yes").is_err());
    assert_eq!(
        hooked("demote --dir /v/a --dry-run --kill-at-demote map"),
        Err(UsageError::Value(
            "--dry-run".into(),
            "runs no step, so there is none to kill at (--kill-at-demote)"
        ))
    );
    assert!(USAGE.contains("skyzfsd demote --dir DIR [--bound BYTES] [--run-dir DIR] [--dry-run]"));
    assert!(HELP.contains("--dry-run checks every one of the above"));
    assert!(HELP.contains("Make a complete volume a cache volume (M3.7)"));

    use skyzfs_local::inplace::demote::{Plant, Step};
    for step in Step::ALL {
        let line = format!("demote --dir /v/a --kill-at-demote {}", step.name());
        assert_eq!(demoting(&line).kill_at, Some(step), "{line}");
        assert_eq!(
            plain(&line),
            Err(UsageError::TestOnly("--kill-at-demote".into()))
        );
        assert!(
            HOOKS_USAGE.contains(&format!("|{}", step.name()))
                || HOOKS_USAGE.contains(&format!("--kill-at-demote {}|", step.name())),
            "{step:?}"
        );
    }
    assert_eq!(
        hooked("demote --dir /v/a --kill-at-demote remove"),
        Err(UsageError::Value(
            "--kill-at-demote".into(),
            "not token, map, synced, new, rename or sync"
        ))
    );
    for plant in Plant::ALL {
        let line = format!("demote --dir /v/a --plant {}", plant.name());
        assert_eq!(demoting(&line).plants, vec![plant], "{line}");
        assert_eq!(plain(&line), Err(UsageError::TestOnly("--plant".into())));
        assert!(HOOKS_USAGE.contains(plant.name()), "{plant:?}");
    }
    let all = demoting(
        "demote --dir /v/a --plant demote-named-taken --plant=demote-switch-first \
         --plant demote-block-absent",
    );
    assert_eq!(
        all.plants,
        vec![Plant::NamedTaken, Plant::SwitchFirst, Plant::BlockAbsent]
    );
    // The serve's plants are not the demotion's.
    assert!(matches!(
        hooked("demote --dir /v/a --plant punch-first"),
        Err(UsageError::Value(name, _)) if name == "--plant"
    ));
}

/// `create --dir DIR --size BYTES`: the size is in bytes, decimal, a
/// multiple of 1 MiB above zero; both options are required, in either
/// order and in either spelling.
#[test]
fn create_takes_a_directory_and_a_size_in_bytes() {
    let want = Command::Create(Create {
        dir: "/v/a".into(),
        size: 64 << 20,
        run_dir: DEFAULT_RUN_DIR.into(),
        base_pattern: None,
        zero_fill: false,
        remote: None,
        cache_of_head: false,
        bound: None,
        dirty_data_max: crate::bound::DIRTY_DATA_MAX.into(),
        key: Box::default(),
    });
    assert_eq!(plain("create --dir /v/a --size 67108864"), Ok(want.clone()));
    assert_eq!(plain("create --size=67108864 --dir=/v/a"), Ok(want));
    // The run directory is looked at for a failure note.
    let elsewhere = plain("create --dir /v/a --size 1048576 --run-dir /r");
    assert!(matches!(
        elsewhere,
        Ok(Command::Create(Create { ref run_dir, .. })) if run_dir.as_os_str() == "/r"
    ));
    assert_eq!(
        plain("create --size 1048576"),
        Err(UsageError::Missing("--dir"))
    );
    assert_eq!(
        plain("create --dir /v/a"),
        Err(UsageError::Missing("--size"))
    );
    for size in [
        "0",
        "1",
        "1048575",
        "1048577",
        "64M",
        "-1048576",
        "0x100000",
        "1e6",
        "",
        "99999999999999999999999",
    ] {
        let line = format!("create --dir /v/a --size={size}");
        assert!(
            matches!(plain(&line), Err(UsageError::Value(name, _)) if name == "--size"),
            "{size}"
        );
    }
}

/// `serve --dir DIR` with its defaults: the run directory `/run/skyzfsd`,
/// one queue of depth 64, no acknowledgement, the deployment rules on,
/// the intent map's header synced, no hook. Each option changes its own
/// field.
#[test]
fn serve_has_the_agreed_defaults_and_options() {
    let default = Serve {
        dir: "/v/a".into(),
        run_dir: "/run/skyzfsd".into(),
        acknowledge_failure: false,
        async_delete_asserted: false,
        queues: 1,
        depth: None,
        in_place_io: skyzfs_local::inplace::IoMode::default(),
        hold_cuts: false,
        intent_region_mib: None,
        intent_header_sync: true,
        holder: None,
        lease_ttl_s: None,
        serve_without_upload: false,
        read_ahead_kib: None,
        read_ahead_cap_mib: None,
        stop_limit_s: None,
        hydrate: None,
        metrics: None,
        allow_unlocked_memory: false,
        allow_any_filesystem: false,
        sweep: SweepOptions::default(),
        key: Box::default(),
        hooks: Hooks::default(),
    };
    assert_eq!(
        plain("serve --dir /v/a"),
        Ok(Command::Serve(default.clone()))
    );
    let full = serve(
        "serve --run-dir /tmp/run --acknowledge-failure --dir /v/a --queues 1 --depth 128 \
         --unsafe-allow-unlocked-memory --unsafe-allow-any-filesystem --kernel-has-async-delete \
         --hold-cuts",
    );
    assert_eq!(
        full,
        Serve {
            run_dir: "/tmp/run".into(),
            acknowledge_failure: true,
            async_delete_asserted: true,
            queues: 1,
            depth: Some(128),
            hold_cuts: true,
            allow_unlocked_memory: true,
            allow_any_filesystem: true,
            ..default
        }
    );
    assert_eq!(plain("serve"), Err(UsageError::Missing("--dir")));
    for bad in [
        "--depth 0",
        "--depth 4097",
        "--queues 0",
        "--queues 2",
        "--queues 65536",
        "--depth x",
    ] {
        assert!(
            matches!(
                plain(&format!("serve --dir /v/a {bad}")),
                Err(UsageError::Value(..))
            ),
            "{bad}"
        );
    }
    assert_eq!(serve("serve --dir /v/a --depth 4096").depth, Some(4096));
    assert_eq!(serve("serve --dir /v/a --depth 1").depth, Some(1));
}

/// `create --endpoint URL --bucket BUCKET --volume NAME`: all three or
/// none, each a value the file `remote` can hold, and the name one the
/// provisioner takes. The id is the name's.
#[test]
fn create_takes_a_place_in_object_storage_whole_or_not_at_all() {
    let line =
        "create --dir /v/a --size 1048576 --endpoint http://h:9000 --bucket b --volume pg-1 \
                --no-encryption";
    match plain(line) {
        Ok(Command::Create(Create {
            remote: Some(remote),
            ..
        })) => {
            assert_eq!(
                remote,
                Remote::new("http://h:9000", "b", "pg-1").expect("a place")
            );
            assert_eq!(remote.id, crate::remote::volume_id("pg-1"));
        }
        other => panic!("{other:?}"),
    }
    for partial in [
        "--endpoint http://h",
        "--bucket b",
        "--volume v",
        "--endpoint http://h --bucket b",
        "--bucket b --volume v",
        "--endpoint http://h --volume v",
    ] {
        assert_eq!(
            plain(&format!("create --dir /v/a --size 1048576 {partial}")),
            Err(UsageError::Refused(
                "--endpoint, --bucket and --volume: all three or none".into()
            )),
            "{partial}"
        );
    }
    for bad in [
        "--endpoint http://h --bucket b --volume -v",
        "--endpoint http://h --bucket b --volume a/b",
        "--endpoint=http://h --bucket=b --volume=",
        &format!("--endpoint http://h --bucket b --volume {}", "v".repeat(64)),
        &format!(
            "--endpoint http://h --bucket {} --volume v",
            "b".repeat(256)
        ),
    ] {
        assert!(
            matches!(
                plain(&format!(
                    "create --dir /v/a --size 1048576 {bad} --no-encryption"
                )),
                Err(UsageError::Refused(_) | UsageError::Value(..))
            ),
            "{bad}"
        );
    }
    assert!(USAGE.contains("[--endpoint URL --bucket BUCKET --volume NAME]"));
}

/// `serve --holder NAME --lease-ttl-s N --serve-without-upload`: the
/// holder is one word of at most 128 bytes, the lease's time 3 to 3600
/// seconds. Whether the volume has a place is known only to the serve.
#[test]
fn serve_takes_the_lease_options() {
    let given = serve("serve --dir /v/a --holder node-a --lease-ttl-s 60 --serve-without-upload");
    assert_eq!(
        (
            given.holder.as_deref(),
            given.lease_ttl_s,
            given.serve_without_upload
        ),
        (Some("node-a"), Some(60), true)
    );
    for ttl in ["3", "3600"] {
        assert!(
            plain(&format!("serve --dir /v/a --lease-ttl-s {ttl}")).is_ok(),
            "{ttl}"
        );
    }
    for ttl in ["0", "2", "3601", "x"] {
        assert!(
            matches!(
                plain(&format!("serve --dir /v/a --lease-ttl-s {ttl}")),
                Err(UsageError::Value(name, _)) if name == "--lease-ttl-s"
            ),
            "{ttl}"
        );
    }
    assert!(plain(&format!("serve --dir /v/a --holder {}", "h".repeat(128))).is_ok());
    assert!(matches!(
        plain(&format!("serve --dir /v/a --holder {}", "h".repeat(129))),
        Err(UsageError::Refused(_))
    ));
    assert!(matches!(
        parse_with(
            ["serve", "--dir", "/v/a", "--holder", "a b"].map(String::from),
            false
        ),
        Err(UsageError::Refused(_))
    ));
    assert!(USAGE.contains("[--holder NAME] [--lease-ttl-s N] [--serve-without-upload]"));
}

/// `serve --stop-limit-s N`: 1 to 3600 seconds, for every volume; 10
/// unless given (finding 8 of #203's review).
#[test]
fn serve_takes_a_stop_limit_in_range() {
    assert_eq!(serve("serve --dir /v/a").stop_limit_s, None);
    for s in [1, 10, 3600] {
        assert_eq!(
            serve(&format!("serve --dir /v/a --stop-limit-s {s}")).stop_limit_s,
            Some(s),
            "{s}"
        );
    }
    for s in ["0", "3601", "x", "-1", "1.5"] {
        assert!(
            matches!(
                plain(&format!("serve --dir /v/a --stop-limit-s {s}")),
                Err(UsageError::Value(name, _)) if name == "--stop-limit-s"
            ),
            "{s}"
        );
    }
    assert_eq!(
        (MIN_STOP_LIMIT_S, DEFAULT_STOP_LIMIT_S, MAX_STOP_LIMIT_S),
        (1, 10, 3600)
    );
}

/// `serve --read-ahead-kib N`: 64 to 1024 KiB, a whole number of 4 KiB
/// blocks (the lead's ruling on M3.1b). Whether the volume is a `cache`
/// volume is known only to the serve.
#[test]
fn serve_takes_a_read_ahead_in_range() {
    assert_eq!(serve("serve --dir /v/a").read_ahead_kib, None);
    for kib in [64, 68, 256, 1024] {
        assert_eq!(
            serve(&format!("serve --dir /v/a --read-ahead-kib {kib}")).read_ahead_kib,
            Some(kib),
            "{kib}"
        );
    }
    for kib in ["0", "4", "60", "66", "1028", "2048", "x", "-64"] {
        assert!(
            matches!(
                plain(&format!("serve --dir /v/a --read-ahead-kib {kib}")),
                Err(UsageError::Value(name, _)) if name == "--read-ahead-kib"
            ),
            "{kib}"
        );
    }
    assert_eq!(
        (
            MIN_READ_AHEAD_KIB,
            DEFAULT_READ_AHEAD_KIB,
            MAX_READ_AHEAD_KIB
        ),
        (64, 256, 1024)
    );
    assert!(USAGE.contains("[--read-ahead-kib N]"));
    assert!(HELP.contains("--read-ahead-kib"));
}

/// `serve --hydrate[=MIB]` (M3.7): bare, the store's rate, 32 MiB a
/// second; with a value, 1 to 4096 MiB a second, given inline only (a
/// word after a bare `--hydrate` is no value of it); in bytes a second.
/// The usage and the help name it.
///
/// Mutants: the rate kept in MiB; the bare default 0; the range's ends
/// off by one; `--hydrate N` taken as its value.
#[test]
fn serve_takes_hydrate_bare_or_with_a_rate_in_range() {
    assert_eq!(serve("serve --dir /v/a").hydrate, None);
    assert_eq!(serve("serve --dir /v/a --hydrate").hydrate, Some(32 << 20));
    for mib in [1u64, 32, 100, 4096] {
        assert_eq!(
            serve(&format!("serve --dir /v/a --hydrate={mib}")).hydrate,
            Some(mib << 20),
            "{mib}"
        );
    }
    for mib in ["0", "4097", "x", "-1", "1.5"] {
        assert!(
            matches!(
                plain(&format!("serve --dir /v/a --hydrate={mib}")),
                Err(UsageError::Value(name, _)) if name == "--hydrate"
            ),
            "{mib}"
        );
    }
    assert!(plain("serve --dir /v/a --hydrate 64").is_err());
    assert_eq!(
        plain("serve --dir /v/a --hydrate --hydrate=2"),
        Err(UsageError::Twice("--hydrate".into()))
    );
    assert_eq!(
        (MIN_HYDRATE_MIB, DEFAULT_HYDRATE_MIB, MAX_HYDRATE_MIB),
        (1, 32, 4096)
    );
    assert_eq!(
        DEFAULT_HYDRATE_MIB << 20,
        skyzfs_local::inplace::DEFAULT_HYDRATE_RATE
    );
    // Taken with --serve-without-upload: it reads, and uploads nothing.
    let both = serve("serve --dir /v/a --hydrate=8 --serve-without-upload");
    assert_eq!(
        (both.hydrate, both.serve_without_upload),
        (Some(8 << 20), true)
    );
    assert!(USAGE.contains("[--hydrate[=MIB]]"));
    let help = HELP.split_whitespace().collect::<Vec<_>>().join(" ");
    for said in [
        "--hydrate[=MIB] hydrates a cache volume in the background and promotes it",
        "(1 to 4096, 32 unless given)",
        "Eviction is off while it hydrates",
        "the volume file is rewritten to say complete",
        "--hydrate is taken there and does nothing",
    ] {
        assert!(help.contains(said), "{said}");
    }
}

/// `serve --read-ahead-cap-mib N` (M3.8, step 7): the cap on a `cache`
/// volume's read-ahead under way, 1 to 16384 MiB, 256 unless given (the
/// lead's ruling on the review of #240). The help no longer bounds the
/// read-ahead's memory by the depth, under `--depth` or in the `cache`
/// volume's paragraph, and names the cap in both; `--depth`'s default
/// names `zfs_vdev_max_active`, its floor of 64 and its cap of 256, and
/// the memory each tag locks (the lead's ruling on the review of #259).
#[test]
fn serve_takes_a_read_ahead_cap_in_range_and_the_help_names_it() {
    assert_eq!(serve("serve --dir /v/a").read_ahead_cap_mib, None);
    for mib in [1, 256, 4096, 16384] {
        assert_eq!(
            serve(&format!("serve --dir /v/a --read-ahead-cap-mib {mib}")).read_ahead_cap_mib,
            Some(mib),
            "{mib}"
        );
    }
    for mib in ["0", "16385", "65536", "x", "-1"] {
        assert!(
            matches!(
                plain(&format!("serve --dir /v/a --read-ahead-cap-mib {mib}")),
                Err(UsageError::Value(name, _)) if name == "--read-ahead-cap-mib"
            ),
            "{mib}"
        );
    }
    assert_eq!(
        (
            MIN_READ_AHEAD_CAP_MIB,
            DEFAULT_READ_AHEAD_CAP_MIB,
            MAX_READ_AHEAD_CAP_MIB
        ),
        (1, 256, 16384)
    );
    assert_eq!(
        DEFAULT_READ_AHEAD_CAP_MIB << 20,
        skyzfs_local::inplace::DEFAULT_READ_AHEAD_CAP
    );
    assert!(USAGE.contains("[--read-ahead-cap-mib N]"));
    let help = HELP.split_whitespace().collect::<Vec<_>>().join(" ");
    for gone in [
        "3 x depth",
        "bounds the memory of the read-ahead",
        "12 GiB",
        "does not grow with the depth",
        "1024 where it cannot be read",
    ] {
        assert!(!help.contains(gone), "{gone}");
    }
    for named in [
        "--read-ahead-cap-mib N (1 to 16384, 256 unless given)",
        "zfs_vdev_max_active",
        "at least 64 and at most 256, and 256 where it cannot be read",
        "about 2 MiB of memory locked per request",
        "512 MiB at 256",
        "dropped, never waited for",
    ] {
        assert!(help.contains(named), "{named}");
    }
}

/// There is no choice of a store (M1.3t-d): `--store` is not an
/// option of serve, whatever its value, and neither the usage nor the
/// help offers it. The rigs and the benchmark give an older build
/// `--store in-place` only when its help offers `[--store`, so a build
/// that offered it and refused it would end every serve of theirs. The
/// options of the log and its checkpoints, and its hooks, are options
/// of nothing either: usage errors.
#[test]
fn serve_has_no_choice_of_store() {
    for given in [
        "--store in-place",
        "--store=in-place",
        "--store log",
        "--store=log",
        "--store x",
    ] {
        // An unknown option is named as it was given, value and all
        // when it came with `=`.
        let named = given.split(' ').next().unwrap_or(given);
        assert_eq!(
            plain(&format!("serve --dir /v/a {given}")),
            Err(UsageError::Unknown(named.into())),
            "{given}"
        );
    }
    for text in [USAGE, HELP, HOOKS_USAGE] {
        assert!(!text.contains("--store"), "{text}");
    }
    // The daemon and replay rigs look for it in this file's source.
    assert!(!include_str!("../cli.rs").contains("[--store"));
    for gone in [
        "--log-high 4",
        "--log-low 1",
        "--writeback-kib 0",
        "--home-writeback-kib 0",
        "--readers 1",
    ] {
        let name = gone.split(' ').next().unwrap();
        assert_eq!(
            plain(&format!("serve --dir /v/a {gone}")),
            Err(UsageError::Unknown(name.into())),
            "{gone}"
        );
    }
    for gone in [
        "--recover-short 1",
        "--step-pause-ms 5",
        "--step-pause-until /tmp/go",
        "--step-pause-at saved",
        "--refuse-holes",
    ] {
        let name = gone.split(' ').next().unwrap();
        assert_eq!(
            hooked(&format!("serve --dir /v/a {gone}")),
            Err(UsageError::Unknown(name.into())),
            "{gone}"
        );
    }
}

/// The store's I/O: direct, on 8 threads unless `--io-threads N` (1 to
/// 64) says otherwise; there is no option for buffered I/O, and
/// `--direct-io` (the experiment's) is gone. `create --zero-fill`
/// stays.
#[test]
fn the_in_place_store_does_direct_io_on_its_threads() {
    use skyzfs_local::inplace::IoMode;
    let default = serve("serve --dir /v/a").in_place_io;
    assert_eq!(default, IoMode::default());
    assert!(default.direct());
    assert_eq!(default.threads(), 8);
    for n in [1, 32, 64] {
        let io = serve(&format!("serve --dir /v/a --io-threads {n}")).in_place_io;
        assert_eq!(io, IoMode::with_threads(n).unwrap());
        assert!(io.direct());
    }
    for n in [0, 65] {
        assert!(matches!(
            plain(&format!("serve --dir /v/a --io-threads {n}")),
            Err(UsageError::Value(..))
        ));
    }
    assert_eq!(
        serve("serve --dir /v/a --io-threads 4").in_place_io,
        IoMode::with_threads(4).unwrap()
    );
    assert!(plain("serve --dir /v/a --direct-io").is_err());
    assert!(matches!(
        plain("create --dir /v/a --size 1048576 --zero-fill"),
        Ok(Command::Create(Create {
            zero_fill: true,
            ..
        }))
    ));
}

/// `--intent-region-mib N` sets the intent map's region, a power of two
/// from 1 to 1024 MiB, and only with `--hold-cuts`; the help says the
/// default, which is the store's.
#[test]
fn the_intent_region_is_a_power_of_two_of_mib_with_held_cuts() {
    assert_eq!(
        serve("serve --dir /v/a --hold-cuts").intent_region_mib,
        None
    );
    for n in [1, 4, 64, 1024] {
        let given = serve(&format!(
            "serve --dir /v/a --hold-cuts --intent-region-mib {n}"
        ));
        assert_eq!(given.intent_region_mib, Some(n));
    }
    for n in ["0", "3", "2048", "x"] {
        assert!(
            matches!(
                plain(&format!(
                    "serve --dir /v/a --hold-cuts --intent-region-mib {n}"
                )),
                Err(UsageError::Value(..))
            ),
            "{n}"
        );
    }
    assert_eq!(
        plain("serve --dir /v/a --intent-region-mib 4"),
        Err(UsageError::Value(
            "--intent-region-mib".into(),
            "only with --hold-cuts"
        ))
    );
    assert_eq!(DEFAULT_INTENT_REGION_MIB, 4);
    assert_eq!(MAX_INTENT_REGION_MIB, 1024);
    let said = format!(
        "--intent-region-mib N (a power of two from {MIN_INTENT_REGION_MIB} to \
         {MAX_INTENT_REGION_MIB}, {DEFAULT_INTENT_REGION_MIB}"
    );
    let help = HELP.split_whitespace().collect::<Vec<_>>().join(" ");
    let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(help.contains(&said), "the help does not say {said:?}");
}

/// The intent map's header is synced at each release (M2.4d) unless
/// `--no-intent-header-sync` is given (Q7, on by default since the bench
/// showed no cost), and that is taken only with `--hold-cuts`, as
/// `--intent-region-mib` is. The option that turned it on is gone. The
/// help names the one that turns it off.
#[test]
fn the_header_sync_is_on_unless_turned_off_with_held_cuts() {
    assert!(serve("serve --dir /v/a").intent_header_sync);
    assert!(serve("serve --dir /v/a --hold-cuts").intent_header_sync);
    assert!(!serve("serve --dir /v/a --hold-cuts --no-intent-header-sync").intent_header_sync);
    assert_eq!(
        plain("serve --dir /v/a --no-intent-header-sync"),
        Err(UsageError::Value(
            "--no-intent-header-sync".into(),
            "only with --hold-cuts"
        ))
    );
    assert!(
        matches!(
            plain("serve --dir /v/a --hold-cuts --no-intent-header-sync 1"),
            Err(UsageError::Unknown(..) | UsageError::Value(..))
        ),
        "a flag takes no value"
    );
    assert!(
        matches!(
            plain("serve --dir /v/a --hold-cuts --intent-header-sync"),
            Err(UsageError::Unknown(name)) if name == "--intent-header-sync"
        ),
        "the option that turned it on is gone"
    );
    assert!(USAGE.contains("[--no-intent-header-sync]"), "{USAGE}");
    assert!(HELP.contains("--no-intent-header-sync"), "{HELP}");
    assert!(!USAGE.contains("[--intent-header-sync]"), "{USAGE}");
    // The old option is named nowhere but inside the new one (Q9 of
    // the review of #133: the help's paragraph was held by nothing).
    for (what, text) in [("usage", USAGE), ("help", HELP)] {
        let rest = text.replace("--no-intent-header-sync", "");
        assert!(
            !rest.contains("--intent-header-sync"),
            "the {what} names the option that is gone"
        );
    }
}

/// The default and the bound of `--io-threads` are the store's own
/// (`IoMode`), one constant each, so that the default can change after
/// a benchmark round in one place; the help says them.
#[test]
fn the_io_threads_default_is_the_stores() {
    use skyzfs_local::inplace::IoMode;
    assert_eq!(usize::from(DEFAULT_IO_THREADS), IoMode::DEFAULT_THREADS);
    assert_eq!(usize::from(MAX_IO_THREADS), IoMode::MAX_THREADS);
    let said = format!("--io-threads N (1 to {MAX_IO_THREADS}, {DEFAULT_IO_THREADS} unless given)");
    assert!(HELP.contains(&said), "the help does not say {said:?}");
}

/// The fault hooks of the rig, in a build that has them: the volume
/// fails after N requests; one request is held, a read or a write that
/// covers a byte or a flush; the boot id comes from a file; the commits
/// are delayed; the requests are written down; one request's commit is
/// sent with no buffer, for the driver to refuse; one first fetch is
/// sent with no buffer, at a start or at a take-over; the uploader's
/// thread kills the daemon at a segment's PUT or at a commit's swap.
#[test]
fn the_test_hooks_are_parsed_in_a_test_build() {
    let hooks = serve(
        "serve --dir /v/a --fail-log-after 100 --hold-one-request 300:read:4096 \
         --boot-id-file /tmp/boot --commit-delay-ms 20 --request-log /tmp/requests.tsv \
         --refuse-one-commit write:8192 --refuse-one-fetch recovery --kill-at-upload put:3",
    )
    .hooks;
    assert_eq!(
        hooks,
        Hooks {
            fail_log_after: Some(100),
            hold: Some(Hold {
                seconds: 300,
                what: Held::Read(4096),
            }),
            boot_id_file: Some("/tmp/boot".into()),
            commit_delay_ms: Some(20),
            request_log: Some("/tmp/requests.tsv".into()),
            request_log_whole: false,
            refuse: Some(Held::Write(8192)),
            refuse_fetch: Some(FetchRefusal::Recovery),
            kill_at: Some(KillAt::Put(3)),
            hold_in_store: None,
            kill_at_evict: None,
            plants: Vec::new(),
            kill_at_promote: None,
            kill_at_freeze: false,
            kill_at_sweep: None,
            sweep_plants: SweepPlants::default(),
            pause_after_unlock: None,
        }
    );
    // M4.5f (Q16): the pause after the start's unlock.
    assert_eq!(
        serve("serve --dir /v/a --pause-after-unlock /tmp/paused")
            .hooks
            .pause_after_unlock,
        Some("/tmp/paused".into())
    );
    let kill = |spec: &str| hooked(&format!("serve --dir /v/a --kill-at-upload {spec}"));
    for (spec, want) in [
        ("put:1", KillAt::Put(1)),
        ("swap:1", KillAt::Swap(1)),
        ("swap:12", KillAt::Swap(12)),
        ("manifest:1", KillAt::Manifest(1)),
        ("publish:2", KillAt::Publish(2)),
        ("retire:1", KillAt::Retire(1)),
        ("carry-put:1", KillAt::CarryPut(1)),
        ("carry-swap:3", KillAt::CarrySwap(3)),
        ("pending:1", KillAt::Pending(1)),
        ("advance:2", KillAt::Advance(2)),
    ] {
        let Ok(Command::Serve(serve)) = kill(spec) else {
            panic!("{spec:?}: {:?}", kill(spec));
        };
        assert_eq!(serve.hooks.kill_at, Some(want), "{spec:?}");
    }
    for bad in [
        "put:0",
        "put",
        "swap:",
        "swap:x",
        "commit:1",
        "put:1:2",
        ":1",
        "put:-1",
        "manifest:0",
        "publish:",
        "publish:x",
        "retire:0",
        "retire:",
        "snap:1",
        "carry-put:0",
        "carry-swap:",
        "carry:1",
        "carry-commit:1",
        "pending:0",
        "advance:",
        "base:1",
    ] {
        assert!(matches!(kill(bad), Err(UsageError::Value(..))), "{bad:?}");
    }
    assert_eq!(serve("serve --dir /v/a").hooks.kill_at, None);
    assert_eq!(serve("serve --dir /v/a").hooks.kill_at_evict, None);
    let fetch = |spec: &str| hooked(&format!("serve --dir /v/a --refuse-one-fetch {spec}"));
    assert!(matches!(
        fetch("start"),
        Ok(Command::Serve(Serve {
            hooks: Hooks {
                refuse_fetch: Some(FetchRefusal::Start),
                ..
            },
            ..
        }))
    ));
    for bad in ["begin", "Start", "start:0", "recovery,start", "0"] {
        assert!(matches!(fetch(bad), Err(UsageError::Value(..))), "{bad:?}");
    }
    let refused = |spec: &str| {
        serve(&format!("serve --dir /v/a --refuse-one-commit {spec}"))
            .hooks
            .refuse
    };
    assert_eq!(refused("read:0"), Some(Held::Read(0)));
    assert_eq!(refused("flush"), Some(Held::Flush));
    for bad in [
        "5:flush", "flush:0", "read", "write:", "trim:0", "read:0:1", ":flush", "5:read:0",
    ] {
        let line = format!("serve --dir /v/a --refuse-one-commit {bad}");
        assert!(
            matches!(hooked(&line), Err(UsageError::Value(..))),
            "{bad:?}"
        );
    }
    let named = serve("serve --dir /v/a --request-log /tmp/r.tsv");
    assert_eq!(named.hooks.request_log, Some("/tmp/r.tsv".into()));
    assert!(!named.hooks.request_log_whole);
    let content = |spec: &str| {
        hooked(&format!(
            "serve --dir /v/a --request-log /tmp/r.tsv --request-log-content {spec}"
        ))
    };
    assert!(matches!(
        content("whole"),
        Ok(Command::Serve(Serve {
            hooks: Hooks {
                request_log_whole: true,
                ..
            },
            ..
        }))
    ));
    assert!(matches!(
        content("hash"),
        Ok(Command::Serve(Serve {
            hooks: Hooks {
                request_log_whole: false,
                ..
            },
            ..
        }))
    ));
    assert!(matches!(content("all"), Err(UsageError::Value(..))));
    assert!(matches!(
        hooked("serve --dir /v/a --request-log-content whole"),
        Err(UsageError::Value(..))
    ));
    let held = |spec: &str| {
        serve(&format!("serve --dir /v/a --hold-one-request {spec}"))
            .hooks
            .hold
            .map(|h| (h.seconds, h.what))
    };
    assert_eq!(held("5:write:0"), Some((5, Held::Write(0))));
    assert_eq!(held("300:flush"), Some((300, Held::Flush)));
    for bad in [
        "flush",
        "5:flush:0",
        "5:read",
        "5:write:",
        "x:read:0",
        "5:trim:0",
        "5:read:0:1",
        "5",
        ":flush",
    ] {
        let line = format!("serve --dir /v/a --hold-one-request {bad}");
        assert!(matches!(hooked(&line), Err(UsageError::Value(..))), "{bad}");
    }
    let in_store = |spec: &str| {
        serve(&format!("serve --dir /v/a --hold-read-in-store {spec}"))
            .hooks
            .hold_in_store
    };
    assert_eq!(
        in_store("60:4096"),
        Some(HoldInStore {
            seconds: 60,
            offset: 4096
        })
    );
    assert_eq!(
        in_store("0:0"),
        Some(HoldInStore {
            seconds: 0,
            offset: 0
        })
    );
    for bad in [
        "60",
        "60:",
        ":4096",
        "60:read:4096",
        "x:0",
        "60:0:1",
        "-1:0",
    ] {
        let line = format!("serve --dir /v/a --hold-read-in-store {bad}");
        assert!(matches!(hooked(&line), Err(UsageError::Value(..))), "{bad}");
    }
    let create = hooked("create --dir /v/a --size 1048576 --base-pattern 47806");
    assert!(matches!(
        create,
        Ok(Command::Create(Create {
            base_pattern: Some(47806),
            ..
        }))
    ));
}

/// `--kill-at-evict` (M3.8, step 4b): each of the four points of an
/// eviction with its N, from 1; anything else is refused in the words
/// of `--kill-at-upload`, naming the forms.
#[test]
fn the_kill_points_of_an_eviction_are_parsed() {
    let kill = |spec: &str| hooked(&format!("serve --dir /v/a --kill-at-evict {spec}"));
    for (spec, want) in [
        ("mark:1", KillAtEvict::Mark(1)),
        ("mark:7", KillAtEvict::Mark(7)),
        ("page:1", KillAtEvict::Page(1)),
        ("page:2", KillAtEvict::Page(2)),
        ("sync:1", KillAtEvict::Sync(1)),
        ("sync:3", KillAtEvict::Sync(3)),
        ("punch:1", KillAtEvict::Punch(1)),
        ("punch:12", KillAtEvict::Punch(12)),
    ] {
        let Ok(Command::Serve(serve)) = kill(spec) else {
            panic!("{spec:?}: {:?}", kill(spec));
        };
        assert_eq!(serve.hooks.kill_at_evict, Some(want), "{spec:?}");
        assert_eq!(serve.hooks.kill_at, None, "{spec:?}");
    }
    for bad in [
        "mark:0",
        "mark",
        "page:",
        "page:x",
        "sync:-1",
        "punch:0",
        "punch:1:2",
        ":1",
        "clear:1",
        "write:1",
        "Mark:1",
        "put:1",
        "evict:1",
    ] {
        let refused = kill(bad);
        assert_eq!(
            refused,
            Err(UsageError::Value(
                "--kill-at-evict".into(),
                "expected mark:N, page:N, sync:N or punch:N, N from 1"
            )),
            "{bad:?}"
        );
    }
    assert!(HOOKS_USAGE.contains("[--kill-at-evict mark:N|page:N|sync:N|punch:N]"));
}

/// `--plant NAME` (M3.8, step 4c): each of the six plants (the five of
/// the store, and the uploader's `no-start-check`); an unknown name is
/// refused, naming them and M3.7's three of hydration (which are taken
/// with `--hydrate` only).
#[test]
fn the_plants_are_parsed() {
    let planted = |name: &str| hooked(&format!("serve --dir /v/a --plant {name}"));
    for (name, want) in [
        ("hold-error", Plant::HoldError),
        ("no-fallback", Plant::NoFallback),
        ("no-evict", Plant::NoEvict),
        ("no-wake", Plant::NoWake),
        ("punch-first", Plant::PunchFirst),
        ("no-start-check", Plant::NoStartCheck),
    ] {
        let Ok(Command::Serve(serve)) = planted(name) else {
            panic!("{name:?}: {:?}", planted(name));
        };
        assert_eq!(serve.hooks.plants, [want], "{name:?}");
        assert_eq!(serve.hooks.kill_at_evict, None, "{name:?}");
    }
    for bad in [
        "nonsense",
        "hold",
        "Hold-Error",
        "no_evict",
        "punch-first,no-wake",
        "evict",
        "no-start",
        "start-check",
    ] {
        assert_eq!(
            planted(bad),
            Err(UsageError::Value(
                "--plant".into(),
                "expected hold-error, no-fallback, no-evict, no-wake, no-start-check, \
                 punch-first, promote-map-first, hydrate-evicts, hydrate-overwrites, \
                 discard-keeps-on-write, give-no-mask, d-not-cleared-at-let-go, \
                 d-by-c-summary, rewind-keeps-d, rewind-not-whole, no-rewind-start-check, \
                 no-import-check, or with --sweep a sweep's: sweep-parent-not-rooted, \
                 sweep-pins-not-rooted, sweep-reader-not-rooted, sweep-reader-never-expires, sweep-bottom-up, \
                 sweep-lost-ignored, sweep-unsure-ignored, sweep-basepin-not-rooted, \
                 sweep-known-not-rooted, sweep-ready-not-rooted or sweep-per-round"
            )),
            "{bad:?}"
        );
    }
    assert_eq!(serve("serve --dir /v/a").hooks.plants, []);
    assert!(HOOKS_USAGE.contains(
        "[--plant hold-error|no-fallback|no-evict|no-wake|no-start-check|punch-first]..."
    ));
    // The rigs' edits of the usage (`|punch-first]` taken out, and
    // `punch-first` on one line only) still hold.
    assert_eq!(HOOKS_USAGE.matches("|punch-first]").count(), 1);
    assert_eq!(
        HOOKS_USAGE
            .lines()
            .filter(|line| line.contains("punch-first"))
            .count(),
        1
    );
}

/// The plants of discard tracking (M4.2) and `--kill-at-freeze mark`:
/// each name parsed as its plant, alone and with the others, with the
/// store's plant of the same name; each on a usage line that leaves the
/// rigs' edit of the first (`|punch-first]`) as it was. Any point of
/// `--kill-at-freeze` but `mark` is refused.
///
/// Mutants: a name parsed as another plant; a name the store does not
/// know; `--kill-at-freeze` taking another point.
#[test]
fn the_plants_of_discard_tracking_and_the_kill_at_freeze_are_parsed() {
    let planted = |extra: &str| hooked(&format!("serve --dir /v/a {extra}"));
    let all = [
        ("discard-keeps-on-write", Plant::DiscardKeepsOnWrite),
        ("give-no-mask", Plant::GiveNoMask),
        ("d-not-cleared-at-let-go", Plant::DNotClearedAtLetGo),
        ("d-by-c-summary", Plant::DByCSummary),
        ("rewind-keeps-d", Plant::RewindKeepsD),
        ("rewind-not-whole", Plant::RewindNotWhole),
        ("no-rewind-start-check", Plant::NoRewindStartCheck),
    ];
    for (name, want) in all {
        let Ok(Command::Serve(serve)) = planted(&format!("--plant {name}")) else {
            panic!("{name:?}");
        };
        assert_eq!(serve.hooks.plants, [want], "{name:?}");
        assert!(want.discard(), "{name:?}");
        assert_eq!(want.name(), name);
        // The store's plants exist only with its test hooks, which a
        // plain `cargo test -p skyzfsd` does not enable.
        #[cfg(feature = "test-hooks")]
        {
            let store = skyzfs_local::inplace::Plant::named(name).expect("the store's plant");
            assert_eq!(store.name(), name);
        }
        assert!(HOOKS_USAGE.contains(name), "{name:?}");
    }
    let every: String = all
        .iter()
        .map(|(name, _)| format!(" --plant {name}"))
        .collect();
    let Ok(Command::Serve(serve)) = planted(&every) else {
        panic!("{every:?}");
    };
    assert_eq!(
        serve.hooks.plants,
        all.iter().map(|(_, plant)| *plant).collect::<Vec<_>>()
    );
    assert!(!Plant::HoldError.discard() && !Plant::NoStartCheck.discard());
    assert_eq!(HOOKS_USAGE.matches("|punch-first]").count(), 1);

    let Ok(Command::Serve(serve)) = planted("--kill-at-freeze mark") else {
        panic!("--kill-at-freeze mark");
    };
    assert!(serve.hooks.kill_at_freeze);
    assert!(!self::serve("serve --dir /v/a").hooks.kill_at_freeze);
    for bad in ["Mark", "mark:1", "freeze", "1"] {
        assert_eq!(
            planted(&format!("--kill-at-freeze {bad}")),
            Err(UsageError::Value(
                "--kill-at-freeze".into(),
                "expected mark"
            )),
            "{bad:?}"
        );
    }
    assert!(HOOKS_USAGE.contains("[--kill-at-freeze mark]"));
}

/// `--plant no-import-check` (design §5.2) is parsed as its plant, with the
/// store's plant of the same name, on a usage line of its own; it is
/// neither one of discard tracking's nor one of hydration's, so a `cache`
/// volume takes it, and it needs no `--hydrate`.
///
/// Mutants: the name parsed as another plant; counted as one of discard
/// tracking's.
#[test]
fn the_plant_of_the_imports_check_is_parsed() {
    let Ok(Command::Serve(serve)) = hooked("serve --dir /v/a --plant no-import-check") else {
        panic!("--plant no-import-check");
    };
    let plant = Plant::NoImportCheck;
    assert_eq!(serve.hooks.plants, [plant]);
    assert_eq!(plant.name(), "no-import-check");
    assert!(!plant.discard() && !plant.hydration());
    #[cfg(feature = "test-hooks")]
    {
        let store = skyzfs_local::inplace::Plant::named(plant.name()).expect("the store's plant");
        assert_eq!(store.name(), plant.name());
        assert!(!store.cache_only() && !store.at_start());
    }
    assert!(HOOKS_USAGE.contains("[--plant no-import-check]"));
}

/// `--kill-at-promote STEP` (M3.7): each of the four steps of the
/// promotion, with `--hydrate` only (a usage error without it, which
/// begins no promotion); anything else is refused naming the steps.
///
/// Mutants: a step parsed as another; the refusal without `--hydrate`
/// removed.
#[test]
fn the_kill_points_of_the_promotion_are_parsed_with_hydrate_only() {
    use skyzfs_local::inplace::PromotePoint;
    let kill = |extra: &str| hooked(&format!("serve --dir /v/a {extra}"));
    for (spec, want) in [
        ("new", PromotePoint::New),
        ("rename", PromotePoint::Rename),
        ("sync", PromotePoint::Sync),
        ("remove", PromotePoint::Remove),
    ] {
        for extra in [
            format!("--hydrate --kill-at-promote {spec}"),
            format!("--kill-at-promote={spec} --hydrate=8"),
        ] {
            let Ok(Command::Serve(serve)) = kill(&extra) else {
                panic!("{extra:?}: {:?}", kill(&extra));
            };
            assert_eq!(serve.hooks.kill_at_promote, Some(want), "{extra:?}");
            assert_eq!(serve.hooks.kill_at_evict, None, "{extra:?}");
        }
        assert!(
            matches!(
                kill(&format!("--kill-at-promote {spec}")),
                Err(UsageError::Refused(why)) if why.contains("without --hydrate")
            ),
            "{spec}"
        );
    }
    for bad in ["New", "promote", "new:1", "rename,sync", "map", "1"] {
        assert_eq!(
            kill(&format!("--hydrate --kill-at-promote={bad}")),
            Err(UsageError::Value(
                "--kill-at-promote".into(),
                "expected new, rename, sync or remove"
            )),
            "{bad:?}"
        );
    }
    assert_eq!(
        serve("serve --dir /v/a --hydrate").hooks.kill_at_promote,
        None
    );
    assert!(HOOKS_USAGE.contains("[--kill-at-promote new|rename|sync|remove] (with --hydrate)"));
}

/// The three plants of hydration (M3.7): parsed with `--hydrate` only
/// (refused without it, naming the plant), alone, together and with the
/// others; `no-evict` with `hydrate-evicts` refused together. Their
/// line of the usage is a line of its own, so that the rigs' edits of
/// the first (`|punch-first]`) still hold.
///
/// Mutants: a name parsed as another plant; the refusal without
/// `--hydrate` removed; the pair taken.
#[test]
fn the_plants_of_hydration_are_taken_with_hydrate_only() {
    let planted = |extra: &str| hooked(&format!("serve --dir /v/a {extra}"));
    let hydration = [
        ("promote-map-first", Plant::PromoteMapFirst),
        ("hydrate-evicts", Plant::HydrateEvicts),
        ("hydrate-overwrites", Plant::HydrateOverwrites),
    ];
    for (name, want) in hydration {
        let Ok(Command::Serve(serve)) = planted(&format!("--hydrate --plant {name}")) else {
            panic!("{name}");
        };
        assert_eq!(serve.hooks.plants, [want], "{name}");
        assert!(want.hydration() && want.name() == name);
        let refused = planted(&format!("--plant {name}"));
        assert!(
            matches!(&refused, Err(UsageError::Refused(why))
                if why.contains(&format!("--plant {name} without --hydrate"))),
            "{name}: {refused:?}"
        );
        // With each of the six others, but the pair refused.
        for other in PLANTS {
            let line = format!("--hydrate=4 --plant {} --plant={name}", other.name());
            let got = planted(&line);
            if (other, want) == (Plant::NoEvict, Plant::HydrateEvicts) {
                assert!(
                    matches!(&got, Err(UsageError::Refused(why)) if why.contains("refused together")),
                    "{line}: {got:?}"
                );
            } else {
                let Ok(Command::Serve(serve)) = got else {
                    panic!("{line}: {got:?}");
                };
                assert_eq!(serve.hooks.plants, [other, want], "{line}");
            }
        }
    }
    let Ok(Command::Serve(serve)) = planted(
        "--hydrate --plant hydrate-overwrites --plant promote-map-first --plant hydrate-evicts",
    ) else {
        panic!("the three");
    };
    assert_eq!(
        serve.hooks.plants,
        [
            Plant::HydrateOverwrites,
            Plant::PromoteMapFirst,
            Plant::HydrateEvicts
        ]
    );
    assert!(PLANTS.iter().all(|plant| !plant.hydration()));
    assert!(HOOKS_USAGE.contains(
        "[--plant promote-map-first|hydrate-evicts|hydrate-overwrites]... (with --hydrate)"
    ));
    assert_eq!(HOOKS_USAGE.matches("|punch-first]").count(), 1);
}

/// Every plant, in the order `--plant` lists them.
const PLANTS: [Plant; 6] = [
    Plant::HoldError,
    Plant::NoFallback,
    Plant::NoEvict,
    Plant::NoWake,
    Plant::NoStartCheck,
    Plant::PunchFirst,
];

/// Whether `one` and `other` are a pair of [`REFUSED_PLANTS`], in either
/// order.
fn refused_together(one: Plant, other: Plant) -> bool {
    REFUSED_PLANTS
        .iter()
        .any(|&(a, b, _)| (a, b) == (one, other) || (a, b) == (other, one))
}

/// `--plant` may be given more than once (a build with the test hooks):
/// every pair of two plants not refused together is taken, in either
/// order, and kept in the order given, inline (`--plant=NAME`) or not;
/// so are three. Thirteen of the fifteen pairs are taken.
///
/// Mutants: the second `--plant` dropped, or given as the first;
/// `--plant` refused twice as before.
#[test]
fn the_plant_may_be_given_more_than_once() {
    let mut taken = 0;
    for (i, &one) in PLANTS.iter().enumerate() {
        for &other in &PLANTS[i + 1..] {
            if refused_together(one, other) {
                continue;
            }
            taken += 1;
            for (first, second) in [(one, other), (other, one)] {
                for line in [
                    format!(
                        "serve --dir /v/a --plant {} --plant {}",
                        first.name(),
                        second.name()
                    ),
                    format!(
                        "serve --dir /v/a --plant={} --kill-at-evict punch:1 --plant {}",
                        first.name(),
                        second.name()
                    ),
                ] {
                    assert_eq!(serve(&line).hooks.plants, [first, second], "{line}");
                }
            }
        }
    }
    assert_eq!(taken, 13);
    assert_eq!(
        serve("serve --dir /v/a --plant no-wake --plant no-start-check --plant no-fallback")
            .hooks
            .plants,
        [Plant::NoWake, Plant::NoStartCheck, Plant::NoFallback]
    );
    // Each name of a pair is still looked at.
    assert!(matches!(
        hooked("serve --dir /v/a --plant no-wake --plant nonsense"),
        Err(UsageError::Value(..))
    ));
}

/// The same plant twice is refused, naming it, inline or not, next to
/// each other or not; another option given twice is refused as before.
///
/// Mutant: the refusal of the same value removed.
#[test]
fn the_same_plant_twice_is_refused() {
    for plant in PLANTS {
        let name = plant.name();
        for line in [
            format!("serve --dir /v/a --plant {name} --plant {name}"),
            format!("serve --dir /v/a --plant={name} --plant {name}"),
            format!("serve --dir /v/a --plant {name} --plant no-start-check --plant={name}"),
        ] {
            let got = hooked(&line);
            assert_eq!(
                got,
                Err(UsageError::TwiceWith("--plant".into(), name.into())),
                "{line}"
            );
            let said = got.expect_err(&line).to_string();
            assert_eq!(said, format!("--plant {name}: given more than once"));
        }
    }
    assert_eq!(
        hooked("serve --dir /v/a --kill-at-evict mark:1 --kill-at-evict page:1"),
        Err(UsageError::Twice("--kill-at-evict".into()))
    );
}

/// `demote` refuses the same plant twice as `serve` does (a usage error,
/// exit 2), naming it, inline or not, next to each other or not; two
/// different plants are taken.
///
/// Mutants: the refusal of the same value removed; `--plant` of
/// `demote` taken once only (refused as `Twice`, without the name).
#[test]
fn demote_refuses_the_same_plant_twice() {
    use skyzfs_local::inplace::demote::Plant;
    for plant in Plant::ALL {
        let name = plant.name();
        let other = Plant::ALL
            .into_iter()
            .find(|&o| o != plant)
            .expect("another plant")
            .name();
        for line in [
            format!("demote --dir /v/a --plant {name} --plant {name}"),
            format!("demote --dir /v/a --plant={name} --plant {name}"),
            format!("demote --dir /v/a --plant {name} --plant {other} --plant={name}"),
        ] {
            let got = hooked(&line);
            assert_eq!(
                got,
                Err(UsageError::TwiceWith("--plant".into(), name.into())),
                "{line}"
            );
            let said = got.expect_err(&line).to_string();
            assert_eq!(said, format!("--plant {name}: given more than once"));
        }
        assert!(matches!(
            hooked(&format!("demote --dir /v/a --plant {name} --plant {other}")),
            Ok(Command::Demote(_))
        ));
    }
}

/// The pairs of [`REFUSED_PLANTS`] are refused together, in either
/// order and with a third plant, naming both and why: `hold-error` with
/// `no-wake` (no write is ever held for `no-wake` to leave to the
/// timer), `no-evict` with `punch-first` (no eviction whose order
/// could be broken) and `no-evict` with `hydrate-evicts` (M3.7, given
/// with `--hydrate`: no eviction to let run). The refusal is a usage
/// error, so exit 2.
///
/// Mutant: any pair taken.
#[test]
fn the_plants_that_change_nothing_together_are_refused() {
    assert_eq!(
        REFUSED_PLANTS.map(|(one, other, _)| (one, other)),
        [
            (Plant::HoldError, Plant::NoWake),
            (Plant::NoEvict, Plant::PunchFirst),
            (Plant::NoEvict, Plant::HydrateEvicts)
        ]
    );
    for (one, other, why, hydrate) in [
        (
            "hold-error",
            "no-wake",
            "so no write is ever held for no-wake to leave to the timer",
            "",
        ),
        (
            "no-evict",
            "punch-first",
            "so there is none whose punches punch-first could put before the map's pages",
            "",
        ),
        (
            "no-evict",
            "hydrate-evicts",
            "so there is none for hydrate-evicts to let run while the volume hydrates",
            " --hydrate",
        ),
    ] {
        for line in [
            format!("serve --dir /v/a{hydrate} --plant {one} --plant {other}"),
            format!("serve --dir /v/a{hydrate} --plant {other} --plant {one}"),
            format!(
                "serve --dir /v/a{hydrate} --plant {other} --plant no-start-check --plant {one}"
            ),
        ] {
            let Err(UsageError::Refused(said)) = hooked(&line) else {
                panic!("{line}: {:?}", hooked(&line));
            };
            assert!(
                said.starts_with(&format!(
                    "--plant {one} with --plant {other}: refused together: "
                )),
                "{line}: {said}"
            );
            assert!(said.contains(why), "{line}: {said}");
        }
    }
}

/// The fault hooks are not in a default build: each is a usage error
/// there, so a production daemon cannot be told to fail its log.
#[test]
fn the_test_hooks_are_refused_in_a_default_build() {
    for hook in [
        "serve --dir /v/a --fail-log-after 100",
        "serve --dir /v/a --hold-one-request 300:flush",
        "serve --dir /v/a --boot-id-file /tmp/boot",
        "serve --dir /v/a --commit-delay-ms 20",
        "serve --dir /v/a --request-log /tmp/r.tsv",
        "serve --dir /v/a --refuse-one-commit flush",
        "serve --dir /v/a --refuse-one-fetch start",
        "serve --dir /v/a --kill-at-upload swap:1",
        "serve --dir /v/a --hold-read-in-store 60:4096",
        "serve --dir /v/a --kill-at-evict mark:1",
        "serve --dir /v/a --kill-at-evict punch:3",
        "serve --dir /v/a --plant hold-error",
        "serve --dir /v/a --plant no-fallback",
        "serve --dir /v/a --plant no-evict",
        "serve --dir /v/a --plant no-wake",
        "serve --dir /v/a --plant punch-first",
        "serve --dir /v/a --plant no-start-check",
        "serve --dir /v/a --hydrate --kill-at-promote new",
        "serve --dir /v/a --hydrate --kill-at-promote remove",
        "serve --dir /v/a --hydrate --plant promote-map-first",
        "serve --dir /v/a --hydrate --plant hydrate-evicts",
        "serve --dir /v/a --hydrate --plant hydrate-overwrites",
        "create --dir /v/a --size 1048576 --base-pattern 1",
        "create --dir /v/a --size 1048576 --endpoint http://h --bucket b --volume v --cache-of-head \
         --no-encryption",
        "clone --dir /v/b --endpoint http://h --bucket b --volume v --from s --snapshot t \
         --kill-at pin",
    ] {
        assert!(
            matches!(plain(hook), Err(UsageError::TestOnly(_))),
            "{hook}"
        );
        assert!(hooked(hook).is_ok(), "{hook}");
    }
    // A default build refuses --plant before its name is looked at,
    // given once or more, refused together or not.
    for line in [
        "serve --dir /v/a --plant nonsense",
        "serve --dir /v/a --plant no-wake --plant no-start-check",
        "serve --dir /v/a --plant no-wake --plant no-wake",
        "serve --dir /v/a --plant hold-error --plant no-wake",
    ] {
        assert_eq!(
            plain(line),
            Err(UsageError::TestOnly("--plant".into())),
            "{line}"
        );
    }
    // The build decides for the public entry point.
    let built = parse(args("serve --dir /v/a --commit-delay-ms 1"));
    assert_eq!(built.is_ok(), cfg!(feature = "test-hooks"));
}

/// `detach` and `status` name a volume and a run directory, and nothing
/// else.
#[test]
fn detach_and_status_name_a_volume() {
    let volume = Volume {
        dir: "/v/a".into(),
        run_dir: "/run/skyzfsd".into(),
    };
    assert_eq!(
        plain("detach --dir /v/a"),
        Ok(Command::Detach(Detach {
            volume: volume.clone(),
            async_delete_asserted: false,
        }))
    );
    assert_eq!(
        plain("detach --kernel-has-async-delete --dir /v/a"),
        Ok(Command::Detach(Detach {
            volume: volume.clone(),
            async_delete_asserted: true,
        }))
    );
    assert_eq!(plain("status --dir /v/a"), Ok(Command::Status(volume)));
    let elsewhere = plain("status --dir /v/a --run-dir /tmp/run");
    let Ok(Command::Status(Volume { run_dir, .. })) = elsewhere else {
        panic!("{elsewhere:?}");
    };
    assert_eq!(run_dir, Path::new("/tmp/run"));
    for bad in [
        "detach",
        "status --dir /v/a --acknowledge-failure",
        "detach --dir /v/a --size 1048576",
        "status --dir /v/a --kernel-has-async-delete",
        "detach --dir /v/a --kernel-has-async-delete=yes",
        "create --dir /v/a --size 1048576 --kernel-has-async-delete",
    ] {
        assert!(plain(bad).is_err(), "{bad}");
    }
}

/// A command line that is not understood is a usage error and nothing
/// else: no command, an unknown command or option, an option twice, an
/// option without its value, a flag with one, a stray word.
#[test]
fn anything_else_is_a_usage_error() {
    assert_eq!(plain(""), Err(UsageError::Command));
    assert_eq!(plain("start --dir /v/a"), Err(UsageError::Command));
    assert_eq!(plain("--dir /v/a serve"), Err(UsageError::Command));
    let cases = [
        ("serve --dir /v/a --verbose", "unknown"),
        ("serve --dir /v/a extra", "unknown"),
        ("serve --dir /v/a --dir /v/b", "twice"),
        ("serve --dir=/v/a --dir /v/b", "twice"),
        ("serve --dir", "value"),
        ("serve --dir=", "value"),
        ("serve --dir /v/a --acknowledge-failure=yes", "value"),
        ("serve --dir /v/a --run-dir", "value"),
    ];
    for (line, kind) in cases {
        let got = plain(line);
        let matches = match kind {
            "unknown" => matches!(got, Err(UsageError::Unknown(_))),
            "twice" => matches!(got, Err(UsageError::Twice(_))),
            _ => matches!(got, Err(UsageError::Value(..))),
        };
        assert!(matches, "{line}: {got:?}");
    }
}

#[test]
fn help_is_a_command_and_says_what_the_rig_asks_it_to_say() {
    for line in ["help", "--help", "-h"] {
        assert_eq!(plain(line), Ok(Command::Help));
    }
    assert_eq!(
        plain("help serve"),
        Err(UsageError::Unknown("serve".into()))
    );
    // The lock is tried for 2 s, a live device of the volume's own for
    // 5 s, and a pool is exported before a detach.
    for needle in [
        "2 s",
        "20 times, 100 ms apart",
        "up to 5 s",
        "Export the pool first",
        "stays suspended",
        "ready /dev/ublkbN",
        "--acknowledge-failure",
    ] {
        assert!(HELP.contains(needle), "help does not say: {needle}");
    }
    // A figure that was measured wrongly and is not to be quoted.
    assert!(!HELP.contains("130"));
}

/// The help names the oldest kernel and every flag the start checks,
/// as the one table of them says.
#[test]
fn help_names_the_oldest_kernel_and_the_flags() {
    use skyzfs_ublk::features::{ASYNC_DELETE_OPTION, NEEDED, OLDEST_KERNEL};
    assert!(HELP.contains(&format!("Linux {OLDEST_KERNEL} or later")));
    for flag in NEEDED {
        assert!(HELP.contains(flag.name), "help does not name {}", flag.name);
    }
    for name in ["UBLK_U_CMD_DEL_DEV_ASYNC", "UBLK_U_CMD_GET_FEATURES"] {
        assert!(HELP.contains(name), "help does not name {name}");
    }
    // The override, in the help of both commands that take it, and in
    // the usage.
    assert!(HELP.matches(ASYNC_DELETE_OPTION).count() >= 3, "{HELP}");
    assert!(USAGE.matches(ASYNC_DELETE_OPTION).count() == 2, "{USAGE}");
}

/// Every test hook is in the list that a build with the hooks prints
/// after its usage and its help, and that list is printed exactly in
/// such a build: the kernel rig reads it (`serve --help`) to see which
/// hooks a daemon takes.
#[test]
fn a_build_with_the_hooks_lists_them() {
    for opt in CREATE
        .iter()
        .chain(CLONE)
        .chain(SERVE)
        .filter(|opt| opt.hook)
    {
        assert!(
            HOOKS_USAGE.contains(&format!("[{} ", opt.name))
                || HOOKS_USAGE.contains(&format!("[{}]", opt.name))
                || HOOKS_USAGE.contains(&format!("| {} ", opt.name)),
            "{} is not listed",
            opt.name
        );
    }
    let hooked = cfg!(feature = "test-hooks");
    assert_eq!(usage().contains("--request-log"), hooked);
    assert_eq!(help().contains("--request-log"), hooked);
    assert!(usage().starts_with(USAGE) && help().starts_with(HELP));
    assert!(!USAGE.contains("--request-log") && !HELP.contains("--request-log"));
}

/// The channel's commands: each names a volume, as `status` does, and
/// its request. A publish's manifest length is the file's, read when it
/// is sent.
///
/// Mutant: a command mapped to another request, a value dropped, or a
/// name the channel's line could not carry taken.
#[test]
fn the_channels_commands_name_a_volume_and_a_request() {
    use crate::control::{Publish, Request};
    let volume = Volume {
        dir: "/v/a".into(),
        run_dir: "/run/skyzfsd".into(),
    };
    let ask = |request, manifest: Option<&str>| {
        Ok(Command::Ask(Ask {
            volume: volume.clone(),
            request,
            manifest: manifest.map(PathBuf::from),
            out: None,
        }))
    };
    assert_eq!(plain("cuts --dir /v/a"), ask(Request::Cuts, None));
    assert_eq!(
        plain("publish-progress --dir /v/a --name pool.t-1_x"),
        ask(Request::Progress("pool.t-1_x".into()), None)
    );
    assert_eq!(
        plain("withdraw --name t --dir /v/a"),
        ask(Request::Withdraw("t".into()), None)
    );
    assert_eq!(
        plain("look --dir /v/a --name pool.t-1_x"),
        ask(Request::Look("pool.t-1_x".into()), None)
    );
    let h = "c0".repeat(31) + "C1";
    let mut commit = [0xc0; 32];
    commit[31] = 0xc1;
    assert_eq!(
        plain(&format!("retire --dir /v/a --name pool.t-1_x --commit {h}")),
        ask(
            Request::Retire(crate::control::Retire {
                name: "pool.t-1_x".into(),
                commit,
            }),
            None
        )
    );
    let (a, s) = ("a1".repeat(16), "5E".repeat(16));
    let publish = |expiry| Publish {
        name: "t".into(),
        attachment: [0xa1; 16],
        state: [0x5e; 16],
        after: 3,
        group: 41,
        manifest: 0,
        expiry,
    };
    assert_eq!(
        plain(&format!(
            "publish --dir /v/a --name t --attachment {a} --state {s} --after 3 --group 41"
        )),
        ask(Request::Publish(publish(None)), None)
    );
    assert_eq!(
        plain(&format!(
            "publish --dir /v/a --name t --attachment {a} --state {s} --after 3 --group 41 \
             --manifest /m --expiry-s 3600"
        )),
        ask(
            Request::Publish(publish(Some(Duration::from_secs(3600)))),
            Some("/m")
        )
    );
    for (line, name) in [
        ("cuts --dir /v/a", "cuts"),
        ("withdraw --dir /v/a --name t", "withdraw"),
        ("publish-progress --dir /v/a --name t", "publish-progress"),
        ("look --dir /v/a --name t", "look"),
        (
            &format!("retire --dir /v/a --name t --commit {h}"),
            "retire",
        ),
    ] {
        assert_eq!(plain(line).map(|c| c.name()), Ok(name));
    }
    let full =
        format!("publish --dir /v/a --name t --attachment {a} --state {s} --after 3 --group 41");
    let long = "n".repeat(129);
    for bad in [
        "cuts".to_string(),
        "cuts --dir /v/a --name t".into(),
        "publish-progress --dir /v/a".into(),
        "withdraw --dir /v/a --name a/b".into(),
        format!("withdraw --dir /v/a --name {long}"),
        "look --dir /v/a".into(),
        "look --dir /v/a --name a:b".into(),
        "look --dir /v/a --name t --manifest /m".into(),
        "retire --dir /v/a --name t".into(),
        format!("retire --dir /v/a --commit {h}"),
        format!("retire --dir /v/a --name a/b --commit {h}"),
        format!("retire --dir /v/a --name t --commit {}", &h[2..]),
        format!("retire --dir /v/a --name t --commit {h}0"),
        format!(
            "retire --dir /v/a --name t --commit {}",
            h.replace('c', "g")
        ),
        format!("retire --dir /v/a --name t --commit {h} --manifest /m"),
        full.replace(" --group 41", ""),
        full.replace(" --attachment ", " --attachment 0"),
        full.replace(&format!("--state {s}"), &format!("--state {}", &s[2..])),
        full.replace("--after 3", "--after -1"),
        format!("{full} --expiry-s 0"),
        format!("{full} --expiry-s 3601"),
        format!("{full} --kernel-has-async-delete"),
    ] {
        assert!(plain(&bad).is_err(), "{bad}");
    }
    assert!(plain(&format!("withdraw --dir /v/a --name {}", &long[1..])).is_ok());
}

/// `volume` and `read` (protocol 4, M3.3): `read` names whole blocks
/// within the protocol's limit and the file its bytes go to.
///
/// Mutants: the length's bound off by one; `--out` optional; the offset
/// not checked to be whole blocks.
#[test]
fn volume_and_read_name_what_they_ask() {
    use crate::control::{ReadRange, Request};
    let volume = Volume {
        dir: "/v/a".into(),
        run_dir: "/run/skyzfsd".into(),
    };
    assert_eq!(
        plain("volume --dir /v/a"),
        Ok(Command::Ask(Ask {
            volume: volume.clone(),
            request: Request::Volume,
            manifest: None,
            out: None,
        }))
    );
    let read = |offset, len, out: &str| {
        Ok(Command::Ask(Ask {
            volume: volume.clone(),
            request: Request::Read(ReadRange::new(offset, len).expect("a range")),
            manifest: None,
            out: Some(PathBuf::from(out)),
        }))
    };
    assert_eq!(
        plain("read --dir /v/a --offset 8192 --length 4096 --out /o"),
        read(8192, 4096, "/o")
    );
    assert_eq!(
        plain("read --out /o --length 1048576 --offset 0 --dir /v/a"),
        read(0, 1 << 20, "/o")
    );
    for (line, name) in [
        ("volume --dir /v/a", "volume"),
        ("read --dir /v/a --offset 0 --length 4096 --out /o", "read"),
    ] {
        assert_eq!(plain(line).map(|c| c.name()), Ok(name));
    }
    for bad in [
        "volume",
        "volume --dir /v/a --name t",
        "read --dir /v/a --offset 0 --length 4096",
        "read --dir /v/a --length 4096 --out /o",
        "read --dir /v/a --offset 0 --out /o",
        "read --offset 0 --length 4096 --out /o",
        "read --dir /v/a --offset 512 --length 4096 --out /o",
        "read --dir /v/a --offset 0 --length 512 --out /o",
        "read --dir /v/a --offset 0 --length 0 --out /o",
        "read --dir /v/a --offset 0 --length 1052672 --out /o",
        "read --dir /v/a --offset -4096 --length 4096 --out /o",
        "read --dir /v/a --offset 0 --length 4096 --out /o --manifest /m",
    ] {
        assert!(plain(bad).is_err(), "{bad}");
    }
}

/// `clone`: the clone's place (all three options), the source's name by
/// create's rule for a name, the snapshot's by publish's, and an optional
/// file for the manifest. The ids are the names'.
#[test]
fn clone_takes_a_place_a_source_and_a_snapshot() {
    let place = "--endpoint http://h:9000 --bucket b --volume pg-2";
    let line = format!("clone --dir /v/b {place} --from pg-1 --snapshot t.1");
    match plain(&line) {
        Ok(Command::Clone(cloning)) => {
            assert_eq!(cloning.dir, Path::new("/v/b"));
            assert_eq!(cloning.run_dir, Path::new(DEFAULT_RUN_DIR));
            assert_eq!(
                cloning.remote,
                Remote::new("http://h:9000", "b", "pg-2").expect("a place")
            );
            assert_eq!(
                cloning.source,
                crate::clone::Source {
                    name: "pg-1".into(),
                    id: crate::remote::volume_id("pg-1"),
                    snapshot: "t.1".into(),
                    without_manifest: false,
                    bound: None,
                }
            );
            assert_eq!(cloning.manifest_out, None);
            assert_eq!(cloning.bound, None);
            assert_eq!(
                cloning.dirty_data_max,
                Path::new("/sys/module/zfs/parameters/zfs_dirty_data_max")
            );
        }
        other => panic!("{other:?}"),
    }
    match plain(&format!(
        "clone --dir /v/b {place} --from pg-1 --snapshot t --manifest-out /m/f --run-dir /r"
    )) {
        Ok(Command::Clone(cloning)) => {
            assert_eq!(cloning.manifest_out.as_deref(), Some(Path::new("/m/f")));
            assert_eq!(cloning.run_dir, Path::new("/r"));
            assert!(!cloning.source.without_manifest);
            assert_eq!(Command::Clone(cloning).name(), "clone");
        }
        other => panic!("{other:?}"),
    }
    match plain(&format!(
        "clone --dir /v/b {place} --from pg-1 --snapshot t --without-manifest"
    )) {
        Ok(Command::Clone(cloning)) => assert!(cloning.source.without_manifest),
        other => panic!("{other:?}"),
    }
    let rest = "--from pg-1 --snapshot t";
    for (line, missing) in [
        (format!("clone {place} {rest}"), "--dir"),
        (
            format!("clone --dir /v/b --bucket b --volume v {rest}"),
            "--endpoint",
        ),
        (
            format!("clone --dir /v/b --endpoint http://h --volume v {rest}"),
            "--bucket",
        ),
        (
            format!("clone --dir /v/b --endpoint http://h --bucket b {rest}"),
            "--volume",
        ),
        (format!("clone --dir /v/b {place} --snapshot t"), "--from"),
        (
            format!("clone --dir /v/b {place} --from pg-1"),
            "--snapshot",
        ),
    ] {
        assert_eq!(plain(&line), Err(UsageError::Missing(missing)), "{line}");
    }
    for bad in [
        "--from -a --snapshot t".to_string(),
        "--from a/b --snapshot t".to_string(),
        format!("--from {} --snapshot t", "v".repeat(64)),
        "--from pg-1 --snapshot a/b".to_string(),
        format!("--from pg-1 --snapshot {}", "t".repeat(129)),
        "--from pg-1 --snapshot t --size 1048576".to_string(),
    ] {
        assert!(
            matches!(
                plain(&format!("clone --dir /v/b {place} {bad}")),
                Err(UsageError::Value(..) | UsageError::Unknown(_))
            ),
            "{bad}"
        );
    }
    assert!(matches!(
        plain(&format!("clone --dir /v/b {place} --from=pg-1 --snapshot=")),
        Err(UsageError::Value(..))
    ));
}

/// `create --cache-of-head` (a test hook, M3.1c's rigs) takes its base
/// from object storage: it needs the place, and takes neither
/// `--zero-fill` nor `--base-pattern`, whose blocks would not be the
/// base's.
#[test]
fn create_cache_of_head_needs_a_place_and_no_pattern() {
    let placed = "create --dir /v/a --size 1048576 --endpoint http://h --bucket b --volume v \
                  --no-encryption";
    match hooked(&format!("{placed} --cache-of-head")) {
        Ok(Command::Create(create)) => {
            assert!(create.cache_of_head);
            assert!(create.remote.is_some());
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        hooked(placed),
        Ok(Command::Create(Create {
            cache_of_head: false,
            ..
        }))
    ));
    for refused in [
        "create --dir /v/a --size 1048576 --cache-of-head".to_string(),
        format!("{placed} --cache-of-head --zero-fill"),
        format!("{placed} --cache-of-head --base-pattern 1"),
    ] {
        assert!(
            matches!(hooked(&refused), Err(UsageError::Refused(_))),
            "{refused}"
        );
    }
    assert!(HOOKS_USAGE.contains("[--cache-of-head [--bound BYTES]]"));
}

/// `--bound BYTES` (M3.8, step 1): on `clone`, in every build; on
/// `create`, only with `--cache-of-head`, the one `cache` create, and so
/// only in a build with the test hooks. Decimal bytes; whether it is
/// enough is the command's to say, not the parser's, since it needs the
/// node's `zfs_dirty_data_max` (and a clone's size, from object
/// storage). The source's bound is set by the command, not here.
#[test]
fn bound_is_taken_by_clone_and_by_a_cache_of_head_create() {
    let place = "--endpoint http://h:9000 --bucket b --volume pg-2";
    let clone = format!("clone --dir /v/b {place} --from pg-1 --snapshot t");
    for parse in [plain, hooked] {
        match parse(&format!("{clone} --bound 13170581504")) {
            Ok(Command::Clone(cloning)) => {
                assert_eq!(cloning.bound, Some(13_170_581_504));
                assert_eq!(cloning.source.bound, None);
            }
            other => panic!("{other:?}"),
        }
        match parse(&format!("{clone} --bound=0")) {
            Ok(Command::Clone(cloning)) => assert_eq!(cloning.bound, Some(0)),
            other => panic!("{other:?}"),
        }
        for bad in ["--bound 1G", "--bound -1", "--bound", "--bound 1 --bound 2"] {
            assert!(
                matches!(
                    parse(&format!("{clone} {bad}")),
                    Err(UsageError::Value(..) | UsageError::Twice(_))
                ),
                "{bad}"
            );
        }
    }
    let placed = "create --dir /v/a --size 1048576 --endpoint http://h --bucket b --volume v \
                  --no-encryption";
    match hooked(&format!("{placed} --cache-of-head --bound 4194304")) {
        Ok(Command::Create(create)) => {
            assert!(create.cache_of_head);
            assert_eq!(create.bound, Some(4 << 20));
        }
        other => panic!("{other:?}"),
    }
    match hooked(&format!("{placed} --cache-of-head")) {
        Ok(Command::Create(create)) => assert_eq!(create.bound, None),
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        hooked(&format!("{placed} --bound 4194304")),
        Err(UsageError::Refused(why)) if why.contains("--cache-of-head")
    ));
    assert_eq!(
        plain(&format!("{placed} --bound 4194304")),
        Err(UsageError::TestOnly("--bound".into()))
    );
    assert!(USAGE.contains("--snapshot T [--bound BYTES]"));
    assert!(HOOKS_USAGE.contains("[--cache-of-head [--bound BYTES]]"));
    assert!(HELP.contains("--bound BYTES"));
}

/// `clone --kill-at STEP` (test hooks): each of the eight steps by its
/// name, as the hooks' list names them; any other is a usage error, and
/// so is `manifest` without `--manifest-out`, which no clone reaches (S7
/// of #210's review).
#[test]
fn clone_kill_at_takes_each_step_by_its_name() {
    let line = "clone --dir /v/b --endpoint http://h --bucket b --volume v --from s --snapshot t";
    for step in crate::clone::Step::ALL {
        let out = if step == crate::clone::Step::Manifest {
            " --manifest-out /m"
        } else {
            ""
        };
        match hooked(&format!("{line}{out} --kill-at {}", step.name())) {
            Ok(Command::Clone(cloning)) => assert_eq!(cloning.kill_at, Some(step)),
            other => panic!("{other:?}"),
        }
        assert!(
            HOOKS_USAGE.contains(&format!("|{}|", step.name()))
                || HOOKS_USAGE.contains(&format!(" {}|", step.name()))
                || HOOKS_USAGE.contains(&format!("|{}]", step.name())),
            "{} is not listed",
            step.name()
        );
    }
    match hooked(line) {
        Ok(Command::Clone(cloning)) => assert_eq!(cloning.kill_at, None),
        other => panic!("{other:?}"),
    }
    for bad in ["upload", "Pin", "head:1", "swap:1"] {
        assert!(
            matches!(
                hooked(&format!("{line} --kill-at {bad}")),
                Err(UsageError::Value(..))
            ),
            "{bad:?}"
        );
    }
    assert!(hooked(&format!("{line} --kill-at")).is_err());
    match hooked(&format!("{line} --kill-at manifest")) {
        Err(UsageError::Value(name, why)) => {
            assert_eq!(name, "--kill-at");
            assert!(why.contains("without --manifest-out"), "{why}");
        }
        other => panic!("{other:?}"),
    }
    assert!(HOOKS_USAGE.contains("(manifest with --manifest-out only)"));
}

/// `delete --clone` takes the clone's place, its source and, where
/// given, the directory of its volume; `--clone` and the place are
/// needed, `--from` follows create's rule for a name, and `--kill-at`
/// takes each step of the delete by its name in a build with the test
/// hooks only.
#[test]
fn delete_clone_takes_a_place_a_source_and_a_directory() {
    let line = "delete --clone --endpoint http://h --bucket b --volume v --from s";
    match plain(line) {
        Ok(Command::Delete(deleting)) => {
            assert_eq!(deleting.remote.name, "v");
            assert_eq!(deleting.remote.id, crate::remote::volume_id("v"));
            assert_eq!(deleting.source, "s");
            assert_eq!((deleting.dir, deleting.kill_at), (None, None));
        }
        other => panic!("{other:?}"),
    }
    match plain(&format!("{line} --dir /v/b")) {
        Ok(Command::Delete(deleting)) => {
            assert_eq!(deleting.dir.as_deref(), Some(Path::new("/v/b")));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        plain(&format!("{line} --dir /v/b")).map(|command| command.name()),
        Ok("delete")
    );
    for (missing, name) in [
        ("--clone ", "--clone"),
        ("--endpoint http://h ", "--endpoint"),
        ("--bucket b ", "--bucket"),
        ("--volume v ", "--volume"),
        (" --from s", "--from"),
    ] {
        assert_eq!(
            plain(&line.replace(missing, "")),
            Err(UsageError::Missing(name)),
            "{missing}"
        );
    }
    assert!(matches!(
        plain(&line.replace("--from s", "--from .s")),
        Err(UsageError::Value(..))
    ));
    assert!(plain(&format!("{line} --snapshot t")).is_err());
    for step in crate::clone::delete::DeleteStep::ALL {
        match hooked(&format!("{line} --kill-at {}", step.name())) {
            Ok(Command::Delete(deleting)) => assert_eq!(deleting.kill_at, Some(step)),
            other => panic!("{other:?}"),
        }
        assert!(plain(&format!("{line} --kill-at {}", step.name())).is_err());
    }
    assert!(HOOKS_USAGE
        .contains("delete ... [--kill-at lease|head|superblock|clone-base|objects|pins]"));
    assert!(matches!(
        hooked(&format!("{line} --kill-at pin")),
        Err(UsageError::Value(..))
    ));
    assert!(USAGE.contains(
        "skyzfsd delete --clone --endpoint URL --bucket BUCKET --volume NAME --from SOURCE [--dir DIR]"
    ));
}

/// `serve --metrics-listen IP:PORT | --metrics-socket[=PATH]` (M4.1 part
/// B): off unless given; an IP literal of a loopback address, anything
/// else a usage error (status 2); the socket bare (the volume's run
/// directory) or with a path given inline; not both. The usage and the
/// help name them.
///
/// Mutants: a non-loopback address taken; a name taken; both taken; a
/// path after a bare `--metrics-socket` taken as its value.
#[test]
fn serve_takes_one_metrics_endpoint_on_loopback_only() {
    use skyzfs_control::metrics::At;
    assert_eq!(serve("serve --dir /v/a").metrics, None);
    assert_eq!(
        serve("serve --dir /v/a --metrics-listen 127.0.0.1:9100").metrics,
        Some(At::Tcp("127.0.0.1:9100".parse().expect("addr")))
    );
    assert_eq!(
        serve("serve --dir /v/a --metrics-listen=[::1]:9100").metrics,
        Some(At::Tcp("[::1]:9100".parse().expect("addr")))
    );
    assert_eq!(
        serve("serve --dir /v/a --metrics-socket").metrics,
        Some(At::Unix(None))
    );
    assert_eq!(
        serve("serve --dir /v/a --metrics-socket=/run/m.sock").metrics,
        Some(At::Unix(Some("/run/m.sock".into())))
    );
    for bad in [
        "--metrics-listen 0.0.0.0:9100",
        "--metrics-listen 10.0.0.1:9100",
        "--metrics-listen [::]:9100",
        "--metrics-listen localhost:9100",
        "--metrics-listen 127.0.0.1",
        "--metrics-listen 127.0.0.1:9100 --metrics-socket",
        "--metrics-socket /run/m.sock",
        "--metrics-socket=",
        "--metrics-socket --metrics-socket=/x",
        "--metrics-listen",
    ] {
        let parsed = plain(&format!("serve --dir /v/a {bad}"));
        assert!(parsed.is_err(), "{bad}: {parsed:?}");
    }
    assert!(USAGE.contains("[--metrics-listen IP:PORT | --metrics-socket[=PATH]]"));
    let help = HELP.split_whitespace().collect::<Vec<_>>().join(" ");
    for said in [
        "--metrics-listen IP:PORT or --metrics-socket[=PATH] answers GET /metrics",
        "loopback address, 127.0.0.0/8 or ::1, and any other is a usage error (status 2)",
        "of mode 0600, at PATH or, bare, at metrics in the volume's run directory",
        "the bytes PUT between the last scrape and a kill -9 are never seen",
    ] {
        assert!(help.contains(said), "{said}");
    }
}

/// M4.4: `serve` sweeps only with `--sweep` (off by default: D1 of the
/// review of #313, the lead's ruling); `--sweep-first-s` and
/// `--sweep-floor-s` take 1 to 86400 seconds, `--sweep-limit-s` 1 to
/// 3600, and each only with `--sweep`. The help names each.
/// Mutant: sweeps on by default; a figure out of range taken; a figure
/// taken without `--sweep`; one option's figure put in another's field.
#[test]
fn serve_takes_the_sweeps_options_in_range() {
    assert_eq!(serve("serve --dir /v/a").sweep, SweepOptions::default());
    assert!(!SweepOptions::default().on, "sweeps off by default");
    assert_eq!(
        serve("serve --dir /v/a --sweep").sweep,
        SweepOptions {
            on: true,
            ..SweepOptions::default()
        }
    );
    assert_eq!(
        serve("serve --dir /v/a --sweep --sweep-first-s 5 --sweep-floor-s 7 --sweep-limit-s 3")
            .sweep,
        SweepOptions {
            on: true,
            first_s: Some(5),
            floor_s: Some(7),
            limit_s: Some(3),
        }
    );
    for (name, most) in [
        ("--sweep-first-s", 86_400),
        ("--sweep-floor-s", 86_400),
        ("--sweep-limit-s", 3600),
    ] {
        for s in [1, most] {
            assert!(
                matches!(
                    plain(&format!("serve --dir /v/a --sweep {name} {s}")),
                    Ok(Command::Serve(_))
                ),
                "{name} {s}"
            );
        }
        for s in [
            "0".to_string(),
            (most + 1).to_string(),
            "x".into(),
            "-1".into(),
        ] {
            assert!(
                matches!(
                    plain(&format!("serve --dir /v/a --sweep {name} {s}")),
                    Err(UsageError::Value(n, _)) if n == name
                ),
                "{name} {s}"
            );
        }
        assert_eq!(
            plain(&format!("serve --dir /v/a {name} 5")),
            Err(UsageError::Value(name.into(), "only with --sweep")),
            "{name}"
        );
        assert!(USAGE.contains(name), "{name}");
        assert!(HELP.contains(name), "{name}");
    }
    assert!(
        plain("serve --dir /v/a --no-sweep").is_err(),
        "--no-sweep is gone"
    );
    assert!(USAGE.contains("[--sweep]"));
    assert!(!USAGE.contains("--no-sweep") && !HELP.contains("--no-sweep"));
    assert!(HELP.contains("--sweep "));
}

/// M4.4: `--kill-at-sweep PHASE:N` is a test hook: a phase by its name
/// and N from 1; anything else is refused, and a default build refuses
/// the option.
#[test]
fn the_kill_points_of_a_sweep_are_parsed() {
    use skynbd_engine::sweep::Phase;
    let kill = |spec: &str| hooked(&format!("serve --dir /v/a --sweep --kill-at-sweep {spec}"));
    for (spec, phase, n) in [
        ("manifest:1", Phase::Manifests, 1),
        ("commit:2", Phase::Commits, 2),
        ("node:3", Phase::Nodes, 3),
        ("seg:40", Phase::Segments, 40),
    ] {
        let Ok(Command::Serve(serve)) = kill(spec) else {
            panic!("{spec:?}: {:?}", kill(spec));
        };
        assert_eq!(
            serve.hooks.kill_at_sweep,
            Some(KillAtSweep { phase, n }),
            "{spec:?}"
        );
    }
    for bad in [
        "seg:0", "seg", "seg:", ":1", "segs:1", "Seg:1", "put:1", "seg:1:2",
    ] {
        assert_eq!(
            kill(bad),
            Err(UsageError::Value(
                "--kill-at-sweep".into(),
                "PREFIX:N, N from 1"
            )),
            "{bad:?}"
        );
    }
    assert!(plain("serve --dir /v/a --kill-at-sweep seg:1").is_err());
    // A kill in a sweep only where the daemon sweeps (D1 of #313's review).
    assert_eq!(
        hooked("serve --dir /v/a --kill-at-sweep seg:1"),
        Err(UsageError::Value(
            "--kill-at-sweep".into(),
            "only with --sweep"
        ))
    );
    assert!(HOOKS_USAGE.contains("[--kill-at-sweep manifest:N|commit:N|node:N|seg:N]"));
}

/// The sweep's plants (M4.4 test tooling, D1 of the sweep courses plan):
/// each name and the one bit it sets, written from the plan's table and
/// not from [`SweepPlant`]'s own.
fn the_sweep_plants() -> [(&'static str, SweepPlant, SweepBit); 11] {
    use skynbd_engine::sweep::Plants;
    use skyzfs_upload::gc::GcPlants;
    [
        (
            "sweep-parent-not-rooted",
            SweepPlant::ParentNotRooted,
            SweepBit::Engine(Plants::PARENT_NOT_ROOTED),
        ),
        (
            "sweep-pins-not-rooted",
            SweepPlant::PinsNotRooted,
            SweepBit::Uploader(GcPlants::PINS_NOT_ROOTED),
        ),
        (
            "sweep-reader-not-rooted",
            SweepPlant::ReaderNotRooted,
            SweepBit::Uploader(GcPlants::READER_NOT_ROOTED),
        ),
        (
            "sweep-reader-never-expires",
            SweepPlant::ReaderNeverExpires,
            SweepBit::Uploader(GcPlants::READER_NEVER_EXPIRES),
        ),
        (
            "sweep-bottom-up",
            SweepPlant::BottomUp,
            SweepBit::Engine(Plants::BOTTOM_UP),
        ),
        (
            "sweep-lost-ignored",
            SweepPlant::LostIgnored,
            SweepBit::Uploader(GcPlants::LOST_IGNORED),
        ),
        (
            "sweep-unsure-ignored",
            SweepPlant::UnsureIgnored,
            SweepBit::Uploader(GcPlants::UNSURE_IGNORED),
        ),
        (
            "sweep-basepin-not-rooted",
            SweepPlant::BasepinNotRooted,
            SweepBit::Uploader(GcPlants::BASEPIN_NOT_ROOTED),
        ),
        (
            "sweep-known-not-rooted",
            SweepPlant::KnownNotRooted,
            SweepBit::Uploader(GcPlants::KNOWN_NOT_ROOTED),
        ),
        (
            "sweep-ready-not-rooted",
            SweepPlant::ReadyNotRooted,
            SweepBit::Uploader(GcPlants::READY_NOT_ROOTED),
        ),
        (
            "sweep-per-round",
            SweepPlant::PerRound,
            SweepBit::Uploader(GcPlants::SWEEP_PER_ROUND),
        ),
    ]
}

/// M4.4 test tooling: `--plant sweep-NAME` is a test hook taken only with
/// `--sweep`: each name parsed as its plant (and not as a store's), with
/// the one bit the plan's table gives it; every plant once in
/// [`SweepPlant::ALL`], each on the usage; without `--sweep` each is
/// refused (a usage error, exit 2) naming it; a default build refuses
/// the option; a name twice is refused; with a store's plant each goes
/// to its own list.
/// Mutants: a name parsed as another plant; a plant setting another bit;
/// a plant taken without `--sweep`; a sweep plant put among the store's
/// plants (which would refuse it, or plant nothing).
#[test]
fn the_plants_of_the_sweep_are_parsed_only_with_sweep() {
    let planted = |extra: &str| hooked(&format!("serve --dir /v/a {extra}"));
    let all = the_sweep_plants();
    for (name, want, bit) in all {
        let Ok(Command::Serve(serve)) = planted(&format!("--sweep --plant {name}")) else {
            panic!(
                "{name:?}: {:?}",
                planted(&format!("--sweep --plant {name}"))
            );
        };
        assert_eq!(
            serve.hooks.sweep_plants.iter().collect::<Vec<_>>(),
            [want],
            "{name:?}"
        );
        assert_eq!(serve.hooks.plants, [], "{name:?}");
        assert_eq!(want.name(), name);
        assert_eq!(SweepPlant::named(name), Some(want));
        assert_eq!(want.bit(), bit, "{name:?}");
        assert!(HOOKS_USAGE.contains(name), "{name:?}");
        assert_eq!(
            planted(&format!("--plant {name}")),
            Err(UsageError::Refused(format!(
                "--plant {name} without --sweep: it breaks a rule of the sweep, which only \
                 --sweep turns on, so it would change nothing"
            ))),
            "{name:?}"
        );
        assert_eq!(
            plain(&format!("serve --dir /v/a --sweep --plant {name}")),
            Err(UsageError::TestOnly("--plant".into())),
            "{name:?}"
        );
    }
    assert_eq!(
        SweepPlant::ALL.to_vec(),
        all.iter().map(|(_, plant, _)| *plant).collect::<Vec<_>>()
    );
    for (i, (one, _, bit)) in all.iter().enumerate() {
        for (other, _, again) in &all[i + 1..] {
            assert_ne!(bit, again, "{one} and {other} set the same bit");
        }
    }
    let every: String = all
        .iter()
        .rev()
        .map(|(name, _, _)| format!(" --plant {name}"))
        .collect();
    let Ok(Command::Serve(serve)) = planted(&format!("--sweep{every}")) else {
        panic!("{every:?}");
    };
    assert_eq!(
        serve.hooks.sweep_plants.iter().collect::<Vec<_>>(),
        SweepPlant::ALL,
        "every one, whatever the order given"
    );
    for plant in SweepPlant::ALL {
        let only = SweepPlants::default().with(plant);
        assert!(only.contains(plant) && !only.is_empty(), "{plant:?}");
        let others: Vec<SweepPlant> = SweepPlant::ALL
            .into_iter()
            .filter(|other| *other != plant && only.contains(*other))
            .collect();
        assert_eq!(others, [], "{plant:?}");
    }
    assert_eq!(
        planted("--sweep --plant sweep-bottom-up --plant sweep-bottom-up"),
        Err(UsageError::TwiceWith(
            "--plant".into(),
            "sweep-bottom-up".into()
        ))
    );
    let Ok(Command::Serve(serve)) =
        planted("--sweep --plant no-wake --plant sweep-bottom-up --plant no-start-check")
    else {
        panic!("a store's plants and a sweep's");
    };
    assert_eq!(serve.hooks.plants, [Plant::NoWake, Plant::NoStartCheck]);
    assert_eq!(
        serve.hooks.sweep_plants,
        SweepPlants::default().with(SweepPlant::BottomUp)
    );
    assert!(self::serve("serve --dir /v/a --sweep")
        .hooks
        .sweep_plants
        .is_empty());
    for bad in [
        "sweep-",
        "sweep-bottom",
        "Sweep-bottom-up",
        "bottom-up",
        "sweep",
    ] {
        assert_eq!(SweepPlant::named(bad), None, "{bad:?}");
        assert!(
            matches!(
                planted(&format!("--sweep --plant {bad}")),
                Err(UsageError::Value(ref option, why))
                    if option == "--plant" && why.contains("sweep-per-round")
            ),
            "{bad:?}"
        );
    }
    // The rigs' edit of the store's plants' usage still holds.
    assert_eq!(HOOKS_USAGE.matches("|punch-first]").count(), 1);
    assert!(HOOKS_USAGE
        .contains("[--plant sweep-ready-not-rooted|sweep-per-round]... (with --sweep, M4.4)"));
}

/// M4.4: `sweep --dir DIR [--force]` asks the daemon for a sweep, forced
/// only with `--force`; it takes no other option.
#[test]
fn sweep_asks_for_a_sweep_forced_or_not() {
    use crate::control::Request;
    let volume = Volume {
        dir: "/v/a".into(),
        run_dir: "/run/skyzfsd".into(),
    };
    for (line, force) in [
        ("sweep --dir /v/a", false),
        ("sweep --force --dir /v/a", true),
    ] {
        assert_eq!(
            plain(line),
            Ok(Command::Ask(Ask {
                volume: volume.clone(),
                request: Request::Sweep(force),
                manifest: None,
                out: None,
            })),
            "{line}"
        );
        assert_eq!(plain(line).map(|c| c.name()), Ok("sweep"));
    }
    for bad in [
        "sweep",
        "sweep --dir /v/a --force=yes",
        "sweep --dir /v/a --name t",
    ] {
        assert!(plain(bad).is_err(), "{bad}");
    }
    assert!(USAGE.contains("skyzfsd sweep  --dir DIR [--force] [--run-dir DIR]"));
    assert!(HELP.contains("skyzfsd sweep --dir DIR [--force] [--run-dir DIR]"));
}

/// M4.5f step f2 (`docs/skyzfs-m4-encryption-daemon-plan.md` §1.1,
/// §1.2): `serve` takes one passphrase source, never a value; `--slot N`
/// (0 to 7), `--kdf-lock-dir` and `--kdf-lock-wait-s` (1 to 3600), each
/// only with a source; the lock is `/run/skyzfs`, 300 s, unless given.
/// The usage and the help name each.
#[test]
fn serve_takes_a_passphrase_source_the_slot_and_the_kdf_lock() {
    use skyzfs_keys::Source;
    let none = serve("serve --dir /v/a").key;
    assert_eq!(*none, KeyOptions::default());
    assert_eq!(none.lock.dir, Path::new("/run/skyzfs"));
    assert_eq!(none.lock.wait, std::time::Duration::from_secs(300));
    for (option, source) in [
        ("--passphrase-file /k/p", Source::File("/k/p".into())),
        (
            "--passphrase-env SKYZFS_PASS",
            Source::Env("SKYZFS_PASS".into()),
        ),
        ("--passphrase-stdin", Source::Stdin),
        ("--recovery-key-file /k/r", Source::Recovery("/k/r".into())),
    ] {
        let key = serve(&format!("serve --dir /v/a {option}")).key;
        assert_eq!(key.source, Some(source), "{option}");
        assert_eq!(key.slot, None, "{option}");
    }
    let key = serve(
        "serve --dir /v/a --passphrase-file /k/p --slot 7 --kdf-lock-dir /t/l --kdf-lock-wait-s 1",
    )
    .key;
    assert_eq!(key.slot, skyzfs_crypt::SlotPosition::new(7));
    assert_eq!(key.lock.dir, Path::new("/t/l"));
    assert_eq!(key.lock.wait, std::time::Duration::from_secs(1));
    let key = serve("serve --dir /v/a --passphrase-stdin --slot 0 --kdf-lock-wait-s 3600").key;
    assert_eq!(key.slot, skyzfs_crypt::SlotPosition::new(0));
    assert_eq!(key.lock.wait, std::time::Duration::from_secs(3600));

    let refused = plain("serve --dir /v/a --passphrase-file /k/p --passphrase-stdin");
    assert_eq!(
        refused,
        Err(UsageError::Refused(
            "--passphrase-file and --passphrase-stdin: give one passphrase source".into()
        ))
    );
    for bad in [
        "--passphrase-file /k/p --slot 8",
        "--passphrase-file /k/p --slot -1",
        "--passphrase-file /k/p --slot 256",
        "--passphrase-file /k/p --kdf-lock-wait-s 0",
        "--passphrase-file /k/p --kdf-lock-wait-s 3601",
        "--slot 1",
        "--kdf-lock-dir /t/l",
        "--kdf-lock-wait-s 5",
        "--passphrase-env A=B",
        "--passphrase-env=",
        "--passphrase-stdin=yes",
    ] {
        assert!(
            matches!(
                plain(&format!("serve --dir /v/a {bad}")),
                Err(UsageError::Value(..))
            ),
            "{bad}: {:?}",
            plain(&format!("serve --dir /v/a {bad}"))
        );
    }
    let only = plain("serve --dir /v/a --slot 1");
    assert!(
        matches!(&only, Err(UsageError::Value(name, why)) if name == "--slot" && why.contains("only with a passphrase source")),
        "{only:?}"
    );
    for words in [
        "[--passphrase-file PATH | --passphrase-env NAME | --passphrase-stdin",
        "| --recovery-key-file PATH] [--slot N]",
        "[--kdf-lock-dir DIR] [--kdf-lock-wait-s N]",
    ] {
        assert!(USAGE.contains(words), "{words}");
        assert!(HELP.contains(words), "{words}");
    }
    let help = HELP.split_whitespace().collect::<Vec<_>>().join(" ");
    for words in [
        "--kdf-lock-dir DIR (/run/skyzfs unless given",
        "--kdf-lock-wait-s N (1 to 3600, 300 unless given)",
        "is refused with status 19",
        "Every serve makes itself not dumpable (PR_SET_DUMPABLE 0) first",
    ] {
        assert!(help.contains(words), "{words}");
    }
}

fn creating(line: &str) -> Create {
    match hooked(line) {
        Ok(Command::Create(create)) => create,
        other => panic!("{line}: {other:?}"),
    }
}

/// M4.5f step f5 (`docs/skyzfs-m4-encryption-daemon-plan.md` §1.6,
/// D-T11's rows of the options): `create --endpoint` takes one choice of
/// encryption (a passphrase source, `--generate-passphrase-file PATH` or
/// `--no-encryption`) and, with encryption, one of `--recovery-key-file
/// PATH` and `--no-recovery-key`; every option of the key is refused
/// without `--endpoint` (exit 2). Neither choice is refused (step f10,
/// D-T11's "neither" row): a usage error whose words name every choice,
/// in a build with the hooks or without, `--cache-of-head` too; a local
/// create's key is still neither. The usage and the help name each.
#[test]
fn create_takes_one_choice_of_encryption() {
    use crate::cli::{CreateKey, CreatePassphrase, NEITHER};
    use skyzfs_keys::Source;
    let placed = "create --dir /v/a --size 1048576 --endpoint http://h --bucket b --volume v";
    // Neither choice: refused, in either build.
    for line in [
        placed.to_string(),
        format!("{placed} --run-dir /r --zero-fill"),
    ] {
        assert_eq!(
            plain(&line),
            Err(UsageError::Refused(NEITHER.into())),
            "{line}"
        );
        assert_eq!(
            hooked(&line),
            Err(UsageError::Refused(NEITHER.into())),
            "{line}"
        );
    }
    assert_eq!(
        hooked(&format!("{placed} --cache-of-head")),
        Err(UsageError::Refused(NEITHER.into()))
    );
    for words in [
        "--passphrase-file PATH",
        "--passphrase-env NAME",
        "--passphrase-stdin",
        "--generate-passphrase-file PATH",
        "--no-encryption",
    ] {
        assert!(NEITHER.contains(words), "{words}");
    }
    // A local volume has nothing in object storage: its key is neither.
    let local = creating("create --dir /v/a --size 1048576").key;
    assert_eq!(*local, CreateKey::default());
    assert!(local.neither() && !local.encrypts());
    for (option, passphrase) in [
        (
            "--passphrase-file /k/p",
            CreatePassphrase::Source(Source::File("/k/p".into())),
        ),
        (
            "--passphrase-env SKYZFS_PASS",
            CreatePassphrase::Source(Source::Env("SKYZFS_PASS".into())),
        ),
        (
            "--passphrase-stdin",
            CreatePassphrase::Source(Source::Stdin),
        ),
        (
            "--generate-passphrase-file /k/g",
            CreatePassphrase::Generate("/k/g".into()),
        ),
    ] {
        let key = creating(&format!("{placed} {option} --recovery-key-file /k/r")).key;
        assert_eq!(key.passphrase, Some(passphrase.clone()), "{option}");
        assert_eq!(key.recovery, Some(PathBuf::from("/k/r")), "{option}");
        assert!(!key.no_recovery_key && key.encrypts() && !key.neither());
        let key = creating(&format!("{placed} {option} --no-recovery-key")).key;
        assert_eq!(key.passphrase, Some(passphrase), "{option}");
        assert!(key.no_recovery_key && key.recovery.is_none(), "{option}");
    }
    let key = creating(&format!(
        "{placed} --passphrase-file /k/p --no-recovery-key --kdf-lock-dir /t/l \
         --kdf-lock-wait-s 7"
    ))
    .key;
    assert_eq!(key.lock.dir, Path::new("/t/l"));
    assert_eq!(key.lock.wait, std::time::Duration::from_secs(7));
    let plain_by_choice = creating(&format!("{placed} --no-encryption")).key;
    assert!(plain_by_choice.no_encryption && !plain_by_choice.encrypts());
    assert!(!plain_by_choice.neither());
    // The test hooks: slots at the floor, and a kill at each step.
    let key = creating(&format!(
        "{placed} --passphrase-file /k/p --no-recovery-key --slot-params floor \
         --kill-at-create sbcopy"
    ))
    .key;
    assert!(key.floor_slots);
    assert_eq!(key.kill_at, Some(crate::create::CreateStep::SbCopy));
    for step in crate::create::CreateStep::ALL {
        let key = creating(&format!(
            "{placed} --passphrase-file /k/p --no-recovery-key --kill-at-create {}",
            step.name()
        ))
        .key;
        assert_eq!(key.kill_at, Some(step));
    }
    for hook in ["--slot-params floor", "--kill-at-create put"] {
        let line = format!("{placed} --passphrase-file /k/p --no-recovery-key {hook}");
        assert!(
            matches!(plain(&line), Err(UsageError::TestOnly(_))),
            "{hook}: {:?}",
            plain(&line)
        );
    }
    // `--cache-of-head` opens the head's superblock with a source, and
    // `--slot` where given; it makes no key, so no recovery choice.
    let key = creating(&format!(
        "{placed} --cache-of-head --passphrase-file /k/p --slot 3"
    ))
    .key;
    assert_eq!(
        key.passphrase,
        Some(CreatePassphrase::Source(Source::File("/k/p".into())))
    );
    assert_eq!(key.slot, skyzfs_crypt::SlotPosition::new(3));

    let usage = |line: &str| {
        let got = hooked(line);
        assert!(
            matches!(got, Err(UsageError::Value(..) | UsageError::Refused(_))),
            "{line}: {got:?}"
        );
    };
    // Two choices, or a choice twice.
    for bad in [
        "--passphrase-file /k/p --passphrase-stdin --no-recovery-key",
        "--passphrase-file /k/p --no-encryption",
        "--generate-passphrase-file /k/g --no-encryption",
        "--generate-passphrase-file /k/g --passphrase-env P --no-recovery-key",
        // With encryption, exactly one recovery choice.
        "--passphrase-file /k/p",
        "--generate-passphrase-file /k/g",
        "--passphrase-file /k/p --recovery-key-file /k/r --no-recovery-key",
        // With --no-encryption, none of the key's options.
        "--no-encryption --recovery-key-file /k/r",
        "--no-encryption --no-recovery-key",
        "--no-encryption --kdf-lock-dir /t/l",
        "--no-encryption --kdf-lock-wait-s 5",
        "--no-encryption --slot 0",
        "--no-encryption --slot-params floor",
        // Neither choice: none of the others either.
        "--recovery-key-file /k/r",
        "--no-recovery-key",
        "--kdf-lock-dir /t/l",
        // A new volume's slots are at 0 and 1: --slot is the head's.
        "--passphrase-file /k/p --no-recovery-key --slot 0",
        "--passphrase-file /k/p --no-recovery-key --kdf-lock-wait-s 0",
        "--passphrase-file /k/p --no-recovery-key --slot-params low",
        "--passphrase-file /k/p --no-recovery-key --kill-at-create done",
        "--passphrase-env A=B --no-recovery-key",
        // The recovery key file and the generated passphrase are paths
        // to make, never the same one.
        "--generate-passphrase-file /k/g --recovery-key-file /k/g",
    ] {
        usage(&format!("{placed} {bad}"));
    }
    // --cache-of-head makes no key: nothing to generate or recover.
    for bad in [
        "--generate-passphrase-file /k/g",
        "--passphrase-file /k/p --recovery-key-file /k/r",
        "--passphrase-file /k/p --no-recovery-key",
        "--no-encryption --slot 1",
    ] {
        usage(&format!("{placed} --cache-of-head {bad}"));
    }
    // Without --endpoint: a local volume has nothing in object storage
    // to encrypt.
    for option in [
        "--passphrase-file /k/p",
        "--passphrase-env P",
        "--passphrase-stdin",
        "--generate-passphrase-file /k/g",
        "--no-encryption",
        "--recovery-key-file /k/r",
        "--no-recovery-key",
        "--slot 1",
        "--kdf-lock-dir /t/l",
        "--kdf-lock-wait-s 5",
        "--slot-params floor",
        "--kill-at-create put",
    ] {
        let line = format!("create --dir /v/a --size 1048576 {option}");
        let got = hooked(&line);
        assert!(
            matches!(&got, Err(UsageError::Value(name, why)) if option.starts_with(name.as_str()) && why.contains("only with --endpoint")),
            "{line}: {got:?}"
        );
    }
    for words in [
        "[--passphrase-file PATH | --passphrase-env NAME | --passphrase-stdin",
        "| --generate-passphrase-file PATH | --no-encryption]",
        "[--recovery-key-file PATH | --no-recovery-key]",
    ] {
        let create_usage = USAGE
            .lines()
            .skip_while(|line| !line.contains("skyzfsd create"))
            .take_while(|line| !line.contains("skyzfsd serve"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(create_usage.contains(words), "usage: {words}");
    }
    let help = HELP.split_whitespace().collect::<Vec<_>>().join(" ");
    for words in [
        "--generate-passphrase-file PATH",
        "--no-encryption",
        "--recovery-key-file PATH",
        "--no-recovery-key",
        "A create with --endpoint and no choice of encryption is refused (status 2), nothing \
         read and nothing made",
    ] {
        assert!(help.contains(words), "help: {words}");
    }
    assert!(
        !help.contains("a later version refuses"),
        "help: the warning of f5"
    );
    assert!(HOOKS_USAGE.contains("--slot-params floor"));
    assert!(HOOKS_USAGE.contains("--kill-at-create recovery|sbcopy|put|reserved"));
}

/// The key commands (M4.5f step f6): each with its own options, a
/// passphrase source always (`restore-header`'s the recovery key file of
/// `--from` where none is given), the usage and the help naming them.
#[test]
fn key_commands_take_their_options() {
    use skyzfs_keys::Source;
    let key = |line: &str| match plain(line) {
        Ok(Command::Key(command)) => *command,
        other => panic!("{line}: {other:?}"),
    };
    let at = |n: u8| skyzfs_crypt::SlotPosition::new(n).expect("a position");

    let add = key("key add --dir /v --passphrase-file /p --new-passphrase-file /n --slot 3");
    assert_eq!(add.dir, Path::new("/v"));
    assert_eq!(add.key.source, Some(Source::File("/p".into())));
    assert_eq!(add.key.slot, Some(at(3)));
    assert_eq!(add.action, KeyAction::Add(NewSlot::Passphrase("/n".into())));
    let add = key("key add --dir /v --passphrase-stdin --new-recovery-key-file /r");
    assert_eq!(
        add.action,
        KeyAction::Add(NewSlot::RecoveryKey("/r".into()))
    );
    let name = |line: &str| plain(line).map(|c| c.name());
    assert_eq!(
        name("key add --dir /v --passphrase-stdin --new-recovery-key-file /r"),
        Ok("key add")
    );

    let remove = key("key remove --dir /v --recovery-key-file /r --position 0 --yes");
    assert_eq!(
        remove.action,
        KeyAction::Remove {
            position: at(0),
            yes: true
        }
    );
    assert_eq!(remove.key.source, Some(Source::Recovery("/r".into())));
    let remove = key("key remove --dir /v --passphrase-env P --position 7");
    assert_eq!(
        remove.action,
        KeyAction::Remove {
            position: at(7),
            yes: false
        }
    );

    let change = key("key change --dir /v --passphrase-file /p --new-passphrase-file /n");
    assert_eq!(
        change.action,
        KeyAction::Change {
            passphrase: "/n".into()
        }
    );

    let restore = key("key restore-header --dir /v --from /r --generation 3 --kdf-lock-dir /l");
    assert_eq!(
        restore.action,
        KeyAction::RestoreHeader {
            from: "/r".into(),
            generation: Some(3),
            yes: false
        }
    );
    assert_eq!(restore.key.source, Some(Source::Recovery("/r".into())));
    assert_eq!(restore.key.lock.dir, Path::new("/l"));
    let restore = key("key restore-header --dir /v --from /r --passphrase-file /p --slot 0");
    assert_eq!(restore.key.source, Some(Source::File("/p".into())));
    assert_eq!(restore.key.slot, Some(at(0)));
    assert_eq!(
        name("key restore-header --dir /v --from /r"),
        Ok("key restore-header")
    );

    for line in [
        "key",
        "key rotate --dir /v --passphrase-stdin",
        "key add --dir /v --new-passphrase-file /n",
        "key add --dir /v --passphrase-stdin",
        "key add --dir /v --passphrase-stdin --new-passphrase-file /n --new-recovery-key-file /r",
        "key add --dir /v --passphrase-stdin --new-passphrase-file /n --position 2",
        "key add --passphrase-stdin --new-passphrase-file /n",
        "key remove --dir /v --passphrase-stdin",
        "key remove --dir /v --passphrase-stdin --position 8",
        "key remove --dir /v --position 1",
        "key remove --dir /v --passphrase-stdin --passphrase-file /p --position 1",
        "key change --dir /v --passphrase-stdin",
        "key change --dir /v --passphrase-stdin --new-passphrase-file /n --yes",
        "key restore-header --dir /v",
        "key restore-header --dir /v --from /r --generation 0",
        "key restore-header --dir /v --from /r --new-passphrase-file /n",
        "key add --dir /v --slot 1 --new-passphrase-file /n",
    ] {
        assert!(plain(line).is_err(), "{line}: {:?}", plain(line));
    }

    for words in [
        "skyzfsd key add --dir DIR SOURCE [--slot N]",
        "(--new-passphrase-file PATH | --new-recovery-key-file PATH)",
        "skyzfsd key remove --dir DIR SOURCE [--slot N] --position N [--yes]",
        "skyzfsd key change --dir DIR SOURCE [--slot N] --new-passphrase-file PATH",
        "skyzfsd key restore-header --dir DIR --from FILE [--generation N] [--yes] \
         [SOURCE [--slot N]]",
    ] {
        assert!(USAGE.contains(words), "{words}");
        assert!(HELP.contains(words), "{words}");
    }
    let help = HELP.split_whitespace().collect::<Vec<_>>().join(" ");
    for words in [
        "A slot change revokes nothing",
        "the slots revert to those it holds",
        "sb.copy only after it",
        "the last slot is never removed",
        // restore-header's --yes (M4.5h): what it overrides.
        "Where sb/0 verifies under the key, a restore from the file is refused (exit 2, \
         nothing written) unless --yes is given",
    ] {
        assert!(help.contains(words), "{words}");
    }
    let restore = key("key restore-header --dir /v --from /r --yes");
    assert_eq!(
        restore.action,
        KeyAction::RestoreHeader {
            from: "/r".into(),
            generation: None,
            yes: true
        }
    );
}

/// `accept-refs` (M4.5f step f4) in the help (M4.5h): its usage, the
/// same lines as the usage's, and a paragraph under it that says what
/// it does, when to give `--yes`, and its exit statuses.
#[test]
fn help_says_what_accept_refs_does() {
    let usage = USAGE
        .lines()
        .skip_while(|line| !line.starts_with("  skyzfsd accept-refs "))
        .take_while(|line| !line.starts_with("  skyzfsd key "))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        usage.starts_with("  skyzfsd accept-refs --dir DIR [--run-dir DIR] [--yes]"),
        "usage: {usage}"
    );
    assert!(
        usage.contains("[--kdf-lock-dir DIR] [--kdf-lock-wait-s N]"),
        "usage: {usage}"
    );
    let (_, after) = HELP
        .split_once(&format!("{usage}\n"))
        .expect("the help gives accept-refs' usage as the usage does");
    let paragraph = after
        .split("\n\n")
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for words in [
        "Accept the bucket's refs of an encrypted volume",
        "refs.mark",
        "refs_refused",
        "unlocked in this process",
        "exit 19 before anything else",
        "Without --yes nothing is written",
        "find who wrote the bucket",
        "on its channel",
        "the daemon runs no KDF",
        "Exit 0 said (and with --yes, written)",
        "1 the challenge was used or past its 60 s",
        "2 the command line, a plain volume, or a mark of another volume",
        "5 a daemon holds the volume and does not answer its channel",
        "19 the passphrase does not open the volume, or the daemon refused its proof",
    ] {
        assert!(paragraph.contains(words), "accept-refs' help: {words}");
    }
}

/// `clone`, `delete --clone`, `rebase` and `demote` take a passphrase
/// source, `--slot` and the KDF lock (M4.5f step f7), as `serve` does;
/// without a source, none (a plain volume), and `--slot` alone is
/// refused.
#[test]
fn clone_delete_rebase_and_demote_take_the_key() {
    use skyzfs_keys::Source;
    let key = "--passphrase-file /k/p --slot 3 --kdf-lock-dir /t/l --kdf-lock-wait-s 9";
    let lines = [
        "clone --dir /v/c --endpoint http://s:9000 --bucket b --volume c --from a --snapshot t",
        "delete --clone --endpoint http://s:9000 --bucket b --volume c --from a --dir /v/c",
        "rebase --dir /v/a --discard-local --pool-exported",
        "demote --dir /v/a",
    ];
    for line in lines {
        let keyed = |command: &Command| match command {
            Command::Clone(cloning) => cloning.key.clone(),
            Command::Delete(deleting) => deleting.key.clone(),
            Command::Rebase(rebasing) => rebasing.key.clone(),
            Command::Demote(demoting) => demoting.key.clone(),
            other => panic!("{other:?}"),
        };
        let none = plain(line).expect(line);
        assert_eq!(keyed(&none), KeyOptions::default(), "{line}");
        let given = plain(&format!("{line} {key}")).expect(line);
        let given = keyed(&given);
        assert_eq!(given.source, Some(Source::File("/k/p".into())), "{line}");
        assert_eq!(given.slot, skyzfs_crypt::SlotPosition::new(3), "{line}");
        assert_eq!(given.lock.dir, Path::new("/t/l"), "{line}");
        assert_eq!(given.lock.wait, std::time::Duration::from_secs(9), "{line}");
        assert!(
            matches!(
                plain(&format!("{line} --slot 1")),
                Err(UsageError::Value(..))
            ),
            "{line}"
        );
    }
}
