//! The program as a process: what it prints and how it exits where no
//! pool is needed, and its test hooks on a fake `zpool` and `zfs`.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const AGENT: &str = env!("CARGO_BIN_EXE_skyzfs-agent");

const REMOTE: &str = "skyzfs-remote 1\nendpoint http://127.0.0.1:9000\nbucket volumes\n\
                      volume pg-data\nid 01ARZ3NDEKTSV4RRFFQ69G5FAV\n";

fn agent(args: &[&str], path: Option<&Path>) -> Output {
    let mut command = Command::new(AGENT);
    command.args(args);
    if let Some(dir) = path {
        let path = std::env::var("PATH").unwrap_or_default();
        command.env("PATH", format!("{}:{path}", dir.display()));
    }
    command.output().expect("the agent runs")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// A volume's directory with its `remote`, and the agent's directory.
fn dirs(top: &Path) -> (String, String, String) {
    let volume = top.join("vol");
    fs::create_dir(&volume).expect("vol");
    fs::write(volume.join("remote"), REMOTE).expect("remote");
    let run = top.join("run");
    fs::create_dir(&run).expect("run");
    let dir = top.join("agent");
    let s = |p: &Path| p.display().to_string();
    (s(&volume), s(&run), s(&dir))
}

#[test]
fn record_of_a_directory_with_none_prints_absent() {
    let top = tempfile::tempdir().expect("tmp");
    let out = agent(
        &["record", "--dir", &top.path().display().to_string()],
        None,
    );
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "absent\n");
    fs::write(top.path().join("record"), b"not a record").expect("write");
    let out = agent(
        &["record", "--dir", &top.path().display().to_string()],
        None,
    );
    assert_eq!(out.status.code(), Some(6), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("corrupt"),
        "{}",
        text(&out.stderr)
    );
}

/// A path that is not a directory is an error, not `absent` (S2 of
/// #149's review); a closed pipe on standard output is no panic (S4).
#[test]
fn record_of_what_is_not_a_directory_is_an_error() {
    let top = tempfile::tempdir().expect("tmp");
    let missing = top.path().join("missing");
    let out = agent(&["record", "--dir", &missing.display().to_string()], None);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "");
    assert!(
        text(&out.stderr).contains("missing"),
        "{}",
        text(&out.stderr)
    );
    let file = top.path().join("file");
    fs::write(&file, b"").expect("a file");
    let out = agent(&["record", "--dir", &file.display().to_string()], None);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("not a directory"),
        "{}",
        text(&out.stderr)
    );
}

/// `record` and `--help` into a pipe whose reader has gone: no panic,
/// and the exit is the command's (S4 of #149's review).
#[test]
fn a_closed_pipe_on_standard_output_is_no_panic() {
    let top = tempfile::tempdir().expect("tmp");
    let dir = top.path().display().to_string();
    for args in [&["record", "--dir", &dir][..], &["--help"][..]] {
        let (reader, writer) = std::io::pipe().expect("a pipe");
        drop(reader);
        let out = Command::new(AGENT)
            .args(args)
            .stdout(writer)
            .stderr(std::process::Stdio::piped())
            .output()
            .expect("the agent runs");
        let stderr = text(&out.stderr);
        assert_eq!(out.status.code(), Some(0), "{args:?}: {stderr}");
        assert!(!stderr.contains("panicked"), "{args:?}: {stderr}");
    }
}

/// A second agent on the same directory exits 8 and touches nothing
/// (T2 of #149's review).
#[test]
fn an_agent_whose_directory_another_holds_exits_8() {
    let top = tempfile::tempdir().expect("tmp");
    let (volume, run, dir) = dirs(top.path());
    let _held = skyzfs_agent::record::Store::open(&dir).expect("the first agent's store");
    let args = [
        "settle",
        "--volume",
        &volume,
        "--run",
        &run,
        "--device",
        "/dev/null",
        "--pool",
        "tank",
        "--dir",
        &dir,
    ];
    let out = agent(&args, None);
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(8), "{stderr}");
    assert_eq!(text(&out.stdout), "");
}

#[test]
fn a_usage_error_exits_2_with_the_usage() {
    for args in [&[][..], &["publish"][..], &["record", "--dir"][..]] {
        let out = agent(args, None);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(text(&out.stderr).contains("usage:"), "{args:?}");
    }
    let out = agent(&["--help"], None);
    assert_eq!(out.status.code(), Some(0));
    assert!(text(&out.stdout).starts_with("usage:"));
}

#[test]
fn a_volume_with_no_place_in_object_storage_publishes_nothing() {
    let top = tempfile::tempdir().expect("tmp");
    let (volume, run, dir) = dirs(top.path());
    fs::remove_file(Path::new(&volume).join("remote")).expect("rm");
    let args = [
        "publish",
        "--volume",
        &volume,
        "--run",
        &run,
        "--device",
        "/dev/null",
        "--pool",
        "tank",
        "--dir",
        &dir,
    ];
    let out = agent(&args, None);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("remote"),
        "{}",
        text(&out.stderr)
    );
}

#[cfg(not(feature = "test-hooks"))]
#[test]
fn a_build_without_the_hooks_refuses_them() {
    let out = agent(&["record", "--dir", "/d", "--trace-points", "/t"], None);
    assert_eq!(out.status.code(), Some(2));
    let out = agent(
        &[
            "settle",
            "--volume",
            "/v",
            "--run",
            "/r",
            "--device",
            "/d",
            "--pool",
            "tank",
            "--dir",
            "/d",
            "--kill-at",
            "sweep:before",
        ],
        None,
    );
    assert_eq!(out.status.code(), Some(2));
    assert!(
        text(&out.stderr).contains("test hook"),
        "{}",
        text(&out.stderr)
    );
}

/// Testing's items 1 and 2 on a pool that `zpool` and `zfs` scripts
/// fake: a hold of the agent's tag that no publish names, which the
/// sweep releases, and a kill just before the release. The trace has
/// the point, named for the snapshot, and the agent dies of `SIGKILL`
/// after its line on standard error. First, in a directory with no
/// agent's marker (a mistyped `--dir`), the sweep releases nothing and
/// the agent exits 6 (L4 of #149's review).
#[cfg(feature = "test-hooks")]
#[test]
fn the_agent_traces_a_point_then_dies_of_sigkill_there() {
    use std::os::unix::fs::PermissionsExt as _;
    use std::os::unix::process::ExitStatusExt as _;

    let top = tempfile::tempdir().expect("tmp");
    let (volume, run, dir) = dirs(top.path());
    let bin = top.path().join("bin");
    fs::create_dir(&bin).expect("bin");
    let script = |name: &str, body: &str| {
        let path = bin.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}")).expect("script");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
    };
    script(
        "zpool",
        "[ \"$1\" = get ] || exit 1\n\
         printf 'guid\\t11\\nload_guid\\t12\\nmultihost\\toff\\nreadonly\\toff\\ncheckpoint\\t-\\n'\n",
    );
    // The reads are not logged: the counts (`zfs list`) and the sweep's
    // list of snapshots with their count of holds, then `zfs holds` of
    // the one held, `tank@skz-old`. `zfs.calls` holds what else the
    // agent asked.
    script(
        "zfs",
        "case \"$*\" in\n\
         *name,userrefs*) printf 'tank@skz-old\\t1\\n'; exit 0 ;;\n\
         list*) exit 0 ;;\n\
         holds*) printf 'tank@skz-old\\tskyzfs-publish\\tWed Nov 25 21:24 2026\\n'; exit 0 ;;\n\
         esac\n\
         echo \"zfs $*\" >> \"$0.calls\"\n",
    );
    let trace = top.path().join("trace");
    let trace_arg = trace.display().to_string();
    let args = [
        "settle",
        "--volume",
        &volume,
        "--run",
        &run,
        "--device",
        "/dev/null",
        "--pool",
        "tank",
        "--dir",
        &dir,
        "--limit-s",
        "5",
        "--trace-points",
        &trace_arg,
        "--kill-at",
        "sweep:before:1",
    ];
    let out = agent(&args[..args.len() - 2], Some(&bin));
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(6), "{stderr}");
    assert!(stderr.contains("no agent's marker (`agent`)"), "{stderr}");
    assert!(stderr.contains("skz-old"), "{stderr}");
    assert!(!bin.join("zfs.calls").exists());
    assert_eq!(fs::read_to_string(&trace).unwrap_or_default(), "");
    assert!(!Path::new(&dir).join("record").exists());
    // The agent's directory: its marker, as the first save writes it.
    fs::create_dir_all(&dir).expect("the agent's directory");
    fs::write(Path::new(&dir).join("agent"), b"SZAD\x01\x00").expect("the marker");
    let out = agent(&args, Some(&bin));
    let stderr = text(&out.stderr);
    assert_eq!(out.status.signal(), Some(9), "{:?}: {stderr}", out.status);
    assert!(
        stderr.ends_with("skyzfs-agent: test hook --kill-at: killed at sweep before (1)\n"),
        "{stderr}"
    );
    let traced = fs::read_to_string(&trace).expect("the trace");
    let fields: Vec<Vec<&str>> = traced.lines().map(|l| l.split('\t').collect()).collect();
    assert_eq!(fields.len(), 1, "{traced:?}");
    assert!(fields[0][0].parse::<u64>().is_ok(), "{traced:?}");
    assert_eq!(fields[0][1..], ["sweep", "before", "skz-old"], "{traced:?}");
    // Killed before the release: `zfs release` never ran.
    assert!(!bin.join("zfs.calls").exists());
    // Without the kill, the sweep releases the hold and the trace says so.
    fs::remove_file(&trace).expect("rm");
    let out = agent(&args[..args.len() - 2], Some(&bin));
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let calls = fs::read_to_string(bin.join("zfs.calls")).expect("calls");
    assert!(
        calls.contains("release -r skyzfs-publish tank@skz-old"),
        "{calls}"
    );
    let traced = fs::read_to_string(&trace).expect("the trace");
    let points: Vec<&str> = traced
        .lines()
        .map(|l| l.split_once('\t').map_or("", |(_, rest)| rest))
        .collect();
    assert_eq!(
        points,
        ["sweep\tbefore\tskz-old", "sweep\tafter\tskz-old"],
        "{traced:?}"
    );
}

/// `forget` through the binary (G3 of #184's review, its scratch test):
/// the line on standard output, a refusal on standard error, 8 while
/// another agent holds the directory. Mutants: the streams swapped,
/// another command run.
#[test]
fn forget_through_the_binary() {
    use skyzfs_agent::record::{Member, Published, Record, Retire, Store};
    let top = tempfile::tempdir().expect("tmp");
    let dir = top.path().join("agent");
    let name = "skz-20261125T005300Z";
    let record = Record {
        published: vec![Published {
            name: name.into(),
            commit: [0xc1; 32],
            group: 30,
            members: vec![Member {
                name: "tank".into(),
                snapshot_guid: 1,
            }],
            at_ms: 1,
            retire: Some(Retire::Other),
        }],
        ..Record::new([0x0f; 16])
    };
    Store::open(&dir)
        .expect("opened")
        .save(&record)
        .expect("saved");
    let d = dir.display().to_string();
    let args = ["forget", "--name", name, "--dir", &d];
    {
        // The store saved just above was let go, and a forked child can
        // hold a copy of its lock for a moment (T1 of #184's review): a
        // bounded number of tries to take it.
        let mut held = Store::open(&dir);
        for _ in 0..100 {
            if !matches!(held, Err(skyzfs_agent::record::OpenError::Held(_))) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            held = Store::open(&dir);
        }
        let _held = held.expect("held");
        let out = agent(&args, None);
        assert_eq!(out.status.code(), Some(8), "{}", text(&out.stderr));
        assert_eq!(text(&out.stdout), "");
    }
    // A child that another test forks holds a copy of the lock's file
    // until it execs, so the directory let go just above can read as
    // held for a moment (T1 of #184's review): a bounded number of
    // tries while it does.
    let forget = || {
        let mut out = agent(&args, None);
        for _ in 0..100 {
            if out.status.code() != Some(8) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            out = agent(&args, None);
        }
        out
    };
    let out = forget();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(
        text(&out.stdout),
        format!(
            "forgotten {name} (stopped other; commit={}; {})\n",
            "c1".repeat(32),
            skyzfs_agent::program::FORGOTTEN_BY_A_PERSON
        )
    );
    assert_eq!(text(&out.stderr), "");
    let out = forget();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(text(&out.stdout), "");
    assert!(text(&out.stderr).contains("not in the record"));
}

/// `rebase` (M3.8 Q8) through the binary, on a fake `zpool` and a fake
/// `skyzfsd` (`--skyzfsd`): 8 while another agent holds the directory;
/// 14 with the pool imported, `skyzfsd` not run; with no pool imported,
/// `skyzfsd rebase` asked with the agent's statement, its 5 mapped to 15
/// and printed.
#[test]
fn rebase_through_the_binary() {
    use std::os::unix::fs::PermissionsExt as _;

    let top = tempfile::tempdir().expect("tmp");
    let (volume, run, dir) = dirs(top.path());
    let bin = top.path().join("bin");
    fs::create_dir(&bin).expect("bin");
    let script = |name: &str, body: &str| {
        let path = bin.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}")).expect("script");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
        path.display().to_string()
    };
    let skyzfsd = script(
        "skyzfsd",
        "echo \"$*\" > \"$0.asked\"\n\
         echo 'skyzfsd: rebase: a daemon holds this volume: stop it first' >&2\n\
         exit 5\n",
    );
    let asked = bin.join("skyzfsd.asked");
    let args = [
        "rebase",
        "--volume",
        &volume,
        "--run",
        &run,
        "--device",
        "/dev/ublkb7",
        "--pool",
        "tank",
        "--dir",
        &dir,
        "--discard-local",
        "--skyzfsd",
        &skyzfsd,
        "--plain",
    ];

    let held = skyzfs_agent::record::Store::open(&dir).expect("the first agent's store");
    let out = agent(&args, Some(&bin));
    assert_eq!(out.status.code(), Some(8), "{}", text(&out.stderr));
    drop(held);

    script(
        "zpool",
        "case \"$*\" in\n\
         'list -H -p -o name,guid') printf 'tank\\t11\\n' ;;\n\
         'status -P tank') printf '  pool: tank\\n state: ONLINE\\nconfig:\\n\\n\\tNAME STATE\\n\\ttank ONLINE\\n\\t  /dev/ublkb7 ONLINE\\n\\nerrors: none\\n' ;;\n\
         'status -P -g tank') printf '  pool: tank\\n state: ONLINE\\nconfig:\\n\\n\\tNAME STATE\\n\\ttank ONLINE\\n\\t  77 ONLINE\\n\\nerrors: none\\n' ;;\n\
         *) exit 1 ;;\n\
         esac\n",
    );
    let out = agent(&args, Some(&bin));
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(14), "{stderr}");
    assert!(stderr.contains("it is named tank"), "{stderr}");
    assert!(stderr.contains("it has /dev/ublkb7 as a vdev"), "{stderr}");
    assert!(!asked.exists(), "skyzfsd was run");

    script(
        "zpool",
        "[ \"$*\" = 'list -H -p -o name,guid' ] || exit 1\n",
    );
    let out = agent(&args, Some(&bin));
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(15), "{stderr}");
    assert!(
        stderr.contains("skyzfsd rebase exited with status 5 (agent exit 15)"),
        "{stderr}"
    );
    assert!(stderr.contains("a daemon holds this volume"), "{stderr}");
    assert_eq!(
        fs::read_to_string(&asked).expect("asked"),
        format!("rebase --dir {volume} --run-dir {run} --discard-local --pool-exported=agent\n")
    );
}

/// `rebase --keep-local` (M3.10) through the binary, on a fake `zpool`
/// and a fake `skyzfsd`: 14 with the pool imported, `skyzfsd` not run;
/// with no pool imported, `skyzfsd rebase --keep-local` asked with the
/// agent's statement, its 17 and 18 passed through and printed; the abort
/// asked as `skyzfsd`'s usage names it.
#[test]
fn rebase_keep_local_through_the_binary() {
    use std::os::unix::fs::PermissionsExt as _;

    let top = tempfile::tempdir().expect("tmp");
    let (volume, run, dir) = dirs(top.path());
    let bin = top.path().join("bin");
    fs::create_dir(&bin).expect("bin");
    let script = |name: &str, body: &str| {
        let path = bin.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}")).expect("script");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
        path.display().to_string()
    };
    let skyzfsd = script(
        "skyzfsd",
        "echo \"$*\" > \"$0.asked\"\n\
         echo 'skyzfsd: rebase: said' >&2\n\
         exit $(cat \"$0.status\")\n",
    );
    let asked = bin.join("skyzfsd.asked");
    let common = [
        "rebase",
        "--volume",
        &volume,
        "--run",
        &run,
        "--device",
        "/dev/ublkb7",
        "--pool",
        "tank",
        "--dir",
        &dir,
        "--keep-local",
        "--skyzfsd",
        &skyzfsd,
        "--plain",
    ];
    script(
        "zpool",
        "case \"$*\" in\n\
         'list -H -p -o name,guid') printf 'tank\\t11\\n' ;;\n\
         'status -P tank'|'status -P -g tank') printf '  pool: tank\\n state: ONLINE\\nconfig:\\n\\n\\tNAME STATE\\n\\ttank ONLINE\\n\\t  77 ONLINE\\n\\nerrors: none\\n' ;;\n\
         *) exit 1 ;;\n\
         esac\n",
    );
    fs::write(bin.join("skyzfsd.status"), "0\n").expect("status");
    let out = agent(&common, Some(&bin));
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(14), "{stderr}");
    assert!(stderr.contains("it is named tank"), "{stderr}");
    assert!(!asked.exists(), "skyzfsd was run");

    script(
        "zpool",
        "[ \"$*\" = 'list -H -p -o name,guid' ] || exit 1\n",
    );
    for code in [17, 18] {
        fs::write(bin.join("skyzfsd.status"), format!("{code}\n")).expect("status");
        let out = agent(&common, Some(&bin));
        let stderr = text(&out.stderr);
        assert_eq!(out.status.code(), Some(code), "{stderr}");
        assert!(
            stderr.contains(&format!(
                "skyzfsd rebase exited with status {code} (agent exit {code})"
            )),
            "{stderr}"
        );
        assert_eq!(
            fs::read_to_string(&asked).expect("asked"),
            format!("rebase --dir {volume} --run-dir {run} --keep-local --pool-exported=agent\n")
        );
    }

    fs::write(bin.join("skyzfsd.status"), "0\n").expect("status");
    let mut abort = common.to_vec();
    abort.extend(["--abort", "--yes"]);
    let out = agent(&abort, Some(&bin));
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(
        fs::read_to_string(&asked).expect("asked"),
        format!("rebase --dir {volume} --run-dir {run} --keep-local --abort --yes\n")
    );
}

/// `run --metrics-socket` bare (M4.1 part B): the socket at `DIR/metrics`
/// of mode 0600 once the agent has its directory, the rounds' figures on
/// a `GET /metrics`, and the socket gone at an orderly end.
#[test]
fn run_answers_its_figures_on_its_metrics_socket() {
    use std::io::{Read, Write};
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};
    use std::os::unix::net::UnixStream;
    use std::time::{Duration, Instant};

    let top = tempfile::tempdir().expect("tmp");
    let (volume, run, dir) = dirs(top.path());
    let mut child = Command::new(AGENT)
        .args([
            "run",
            "--volume",
            &volume,
            "--run",
            &run,
            "--device",
            "/dev/null",
            "--pool",
            "tank",
            "--dir",
            &dir,
            "--metrics-socket",
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("the agent runs");
    let socket = Path::new(&dir).join("metrics");
    let scrape = || -> Option<String> {
        let mut stream = UnixStream::connect(&socket).ok()?;
        stream.write_all(b"GET /metrics HTTP/1.0\r\n\r\n").ok()?;
        let mut answer = String::new();
        stream.read_to_string(&mut answer).ok()?;
        Some(answer)
    };
    let volume_label = fs::canonicalize(&volume)
        .expect("canonical")
        .display()
        .to_string();
    let round = format!("skyzfs_agent_rounds_total{{volume=\"{volume_label}\"}} 1\n");
    let failed = format!("skyzfs_agent_last_round_failed{{volume=\"{volume_label}\"}} 1\n");
    let begun = Instant::now();
    let mut answer = None;
    while begun.elapsed() < Duration::from_secs(20) {
        // No `zpool` here: round 1 fails, and run goes on to round 2 in
        // a minute, well after this.
        if let Some(text) = scrape().filter(|text| text.contains(&round)) {
            answer = Some(text);
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let meta = fs::symlink_metadata(&socket);
    let _ = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status();
    let status = child.wait().expect("the agent ends");
    let answer = answer.expect("round 1's figures within 20 s");
    assert!(answer.starts_with("HTTP/1.0 200 OK\r\n"), "{answer}");
    assert!(answer.contains(&failed), "{answer}");
    let meta = meta.expect("the socket");
    assert!(meta.file_type().is_socket());
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);
    assert_eq!(status.code(), Some(0));
    assert!(!socket.exists(), "the socket is removed at the end");
}

/// A metrics endpoint that cannot listen ends `run` at its start, with
/// exit 1 and no round.
#[test]
fn run_whose_metrics_port_is_taken_exits_1() {
    let top = tempfile::tempdir().expect("tmp");
    let (volume, run, dir) = dirs(top.path());
    let taken = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = taken.local_addr().expect("addr").to_string();
    let args = [
        "run",
        "--volume",
        &volume,
        "--run",
        &run,
        "--device",
        "/dev/null",
        "--pool",
        "tank",
        "--dir",
        &dir,
        "--metrics-listen",
        &port,
    ];
    // An agent that went on would run until told: it is given 20 s.
    let mut child = Command::new(AGENT)
        .args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("the agent runs");
    let begun = std::time::Instant::now();
    while child.try_wait().expect("wait").is_none()
        && begun.elapsed() < std::time::Duration::from_secs(20)
    {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let ended = child.try_wait().expect("wait").is_some();
    if !ended {
        let _ = child.kill();
    }
    let out = child.wait_with_output().expect("the agent ends");
    assert!(ended, "run went on: {}", text(&out.stdout));
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("metrics"),
        "{}",
        text(&out.stderr)
    );
    assert_eq!(text(&out.stdout), "", "no round");
}

/// The agent run with `args`, `path` first on its `PATH`, `env` set and
/// `stdin` on its standard input.
fn agent_fed(args: &[&str], path: &Path, env: &[(&str, &str)], stdin: &[u8]) -> Output {
    use std::io::Write as _;
    let mut command = Command::new(AGENT);
    command.args(args);
    let old = std::env::var("PATH").unwrap_or_default();
    command.env("PATH", format!("{}:{old}", path.display()));
    for (k, v) in env {
        command.env(k, v);
    }
    command
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = command.spawn().expect("the agent runs");
    if let Some(mut input) = child.stdin.take() {
        input.write_all(stdin).expect("stdin");
    }
    child.wait_with_output().expect("the agent ends")
}

/// A stand-in `skyzfsd` in `bin` that records each call's arguments,
/// environment and standard input under `skyzfsd.d/VERB.*`, prints the
/// daemon's sentence of a passphrase that does not open and exits with
/// the status in `skyzfsd.status`.
fn recording_skyzfsd(bin: &Path) -> String {
    use std::os::unix::fs::PermissionsExt as _;
    let path = bin.join("skyzfsd");
    fs::write(
        &path,
        "#!/bin/sh\n\
         d=\"$0.d\"; mkdir -p \"$d\"\n\
         printf '%s\\n' \"$@\" > \"$d/$1.argv\"\n\
         env > \"$d/$1.env\"\n\
         cat > \"$d/$1.stdin\"\n\
         echo 'skyzfsd: the passphrase does not open this volume, or its header is damaged' >&2\n\
         exit $(cat \"$0.status\")\n",
    )
    .expect("script");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
    path.display().to_string()
}

/// D-T10 through the binary (M4.5f9): `rebase` with `--passphrase-stdin`
/// and with `--passphrase-env` gives `skyzfsd rebase` the passphrase on
/// its standard input only, the variable removed from its environment
/// and from the pool check's `zpool`'s;
/// `skyzfsd`'s 19 is the agent's 19 (not 16), its 12 still 16, its 20 the
/// agent's 20; an empty passphrase is exit 2 with no `skyzfsd` run.
#[test]
fn rebase_pipes_the_passphrase_through_the_binary() {
    use std::os::unix::fs::PermissionsExt as _;
    let top = tempfile::tempdir().expect("tmp");
    let (volume, run, dir) = dirs(top.path());
    let bin = top.path().join("bin");
    fs::create_dir(&bin).expect("bin");
    let skyzfsd = recording_skyzfsd(&bin);
    let zpool = bin.join("zpool");
    // It writes its environment down: the review of #363 (every child
    // of the agent, not only skyzfsd, is run without the variable).
    fs::write(
        &zpool,
        "#!/bin/sh\nenv >> \"$0.env\"\n[ \"$*\" = 'list -H -p -o name,guid' ] || exit 1\n",
    )
    .expect("zpool");
    fs::set_permissions(&zpool, fs::Permissions::from_mode(0o755)).expect("chmod");
    let d = bin.join("skyzfsd.d");
    let common = [
        "rebase",
        "--volume",
        &volume,
        "--run",
        &run,
        "--device",
        "/dev/ublkb7",
        "--pool",
        "tank",
        "--dir",
        &dir,
        "--discard-local",
        "--skyzfsd",
        &skyzfsd,
        "--slot",
        "5",
    ];
    let secret = "binary d-t10 passphrase";
    for (status, code) in [(19, 19), (12, 16), (20, 20), (0, 0)] {
        fs::write(bin.join("skyzfsd.status"), format!("{status}\n")).expect("status");
        for (source, env) in [
            ("--passphrase-stdin", vec![]),
            ("--passphrase-env", vec![("SKYZFS_BIN_PW", secret)]),
        ] {
            let mut args = common.to_vec();
            args.push(source);
            if !env.is_empty() {
                args.push("SKYZFS_BIN_PW");
            }
            let _ = fs::remove_dir_all(&d);
            let stdin = format!("{secret}\n");
            let out = agent_fed(&args, &bin, &env, stdin.as_bytes());
            let stderr = text(&out.stderr);
            assert_eq!(out.status.code(), Some(code), "{source} {status}: {stderr}");
            assert!(
                stderr.contains(&format!(
                    "skyzfsd rebase exited with status {status} (agent exit {code})"
                )),
                "{stderr}"
            );
            let argv = fs::read_to_string(d.join("rebase.argv")).expect("argv");
            let env_seen = fs::read_to_string(d.join("rebase.env")).expect("env");
            assert!(
                argv.ends_with("--pool-exported=agent\n--passphrase-stdin\n--slot\n5\n"),
                "{argv}"
            );
            assert!(
                !argv.contains(secret) && !env_seen.contains(secret),
                "{env_seen}"
            );
            assert!(!env_seen.contains("SKYZFS_BIN_PW="), "{env_seen}");
            assert_eq!(
                fs::read(d.join("rebase.stdin")).expect("stdin"),
                secret.as_bytes()
            );
            let zpool_env = fs::read_to_string(bin.join("zpool.env")).expect("zpool's env");
            assert!(
                !zpool_env.contains("SKYZFS_BIN_PW=") && !zpool_env.contains(secret),
                "zpool: {zpool_env}"
            );
            fs::remove_file(bin.join("zpool.env")).expect("cleared");
        }
    }
    let _ = fs::remove_dir_all(&d);
    let mut args = common.to_vec();
    args.push("--passphrase-stdin");
    let out = agent_fed(&args, &bin, &[], b"\n");
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains("the passphrase is empty"), "{stderr}");
    assert!(!d.exists(), "skyzfsd was run");
}

/// D-T10's exit mapping through the binary (M4.5f9): a browse whose
/// `skyzfsd clone` ends with 19 ends with 19 and is undone; the clone
/// was given `--passphrase-stdin` and the passphrase on its standard
/// input, and the environment source's variable was not in its
/// environment, nor in that of the `zpool` the browse ran.
#[test]
fn a_browse_whose_clone_does_not_open_exits_19_through_the_binary() {
    use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
    let top = tempfile::tempdir().expect("tmp");
    let bin = top.path().join("bin");
    fs::create_dir(&bin).expect("bin");
    let skyzfsd = recording_skyzfsd(&bin);
    fs::write(bin.join("skyzfsd.status"), "19\n").expect("status");
    let zpool = bin.join("zpool");
    // It writes its environment down: the review of #363 (every child
    // of the agent, not only skyzfsd, is run without the variable).
    fs::write(
        &zpool,
        "#!/bin/sh\nenv >> \"$0.env\"\n[ \"$*\" = 'list -H -p -o name,guid' ] || exit 1\n",
    )
    .expect("zpool");
    fs::set_permissions(&zpool, fs::Permissions::from_mode(0o755)).expect("chmod");
    let private = top.path().join("private");
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&private)
        .expect("private");
    let (work, alt) = (top.path().join("work"), private.join("alt"));
    let (work, alt) = (work.display().to_string(), alt.display().to_string());
    let secret = "browse d-t10 passphrase";
    let args = [
        "browse",
        "--endpoint",
        "http://127.0.0.1:9",
        "--bucket",
        "b",
        "--source",
        "pg",
        "--snapshot",
        "t",
        "--clone",
        "c",
        "--pool",
        "back",
        "--altroot",
        &alt,
        "--work",
        &work,
        "--launcher",
        "/nonexistent/launch",
        "--reguid",
        "/nonexistent/reguid",
        "--skyzfsd",
        &skyzfsd,
        "--passphrase-env",
        "SKYZFS_BIN_BROWSE_PW",
    ];
    let out = agent_fed(&args, &bin, &[("SKYZFS_BIN_BROWSE_PW", secret)], b"");
    let stderr = text(&out.stderr);
    assert_eq!(out.status.code(), Some(19), "{stderr}");
    assert!(
        stderr.contains("the passphrase does not open this volume"),
        "{stderr}"
    );
    assert!(stderr.contains("made is undone"), "{stderr}");
    let d = bin.join("skyzfsd.d");
    let argv = fs::read_to_string(d.join("clone.argv")).expect("argv");
    let env_seen = fs::read_to_string(d.join("clone.env")).expect("env");
    assert!(argv.ends_with("--passphrase-stdin\n"), "{argv}");
    assert!(!argv.contains(secret) && !env_seen.contains(secret));
    assert!(!env_seen.contains("SKYZFS_BIN_BROWSE_PW="), "{env_seen}");
    assert_eq!(
        fs::read(d.join("clone.stdin")).expect("stdin"),
        secret.as_bytes()
    );
    let zpool_env = fs::read_to_string(bin.join("zpool.env")).expect("zpool's env");
    assert!(
        !zpool_env.contains("SKYZFS_BIN_BROWSE_PW=") && !zpool_env.contains(secret),
        "zpool: {zpool_env}"
    );
}

/// `restore`, `browse` and `rebase` with neither a passphrase source nor
/// `--plain` (M4.5f step f10, D-T7's "neither" row for the agent): exit 2
/// with the words that name the choice, and nothing done: no `skyzfsd`,
/// `zpool`, `zfs` or `mount` run (each a stand-in that writes down that it
/// ran), the work directory, the altroot's parent and the agent's record
/// directory not made, standard input not read.
#[test]
fn neither_a_source_nor_plain_is_refused_with_nothing_run() {
    use std::os::unix::fs::PermissionsExt as _;
    use std::process::Stdio;

    let top = tempfile::tempdir().expect("tmp");
    let (volume, run, dir) = dirs(top.path());
    let bin = top.path().join("bin");
    fs::create_dir(&bin).expect("bin");
    for name in ["skyzfsd", "zpool", "zfs", "mount", "umount"] {
        let path = bin.join(name);
        fs::write(&path, "#!/bin/sh\necho \"$*\" >> \"$0.ran\"\nexit 0\n").expect("script");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let skyzfsd = bin.join("skyzfsd").display().to_string();
    let work = top.path().join("work").display().to_string();
    let alt = top.path().join("private").join("alt").display().to_string();
    let restore = |verb: &str| -> Vec<String> {
        let mut words: Vec<String> = [
            verb,
            "--endpoint",
            "http://127.0.0.1:9",
            "--bucket",
            "b",
            "--source",
            "pg",
            "--snapshot",
            "t",
            "--clone",
            "c",
            "--pool",
            "back",
            "--altroot",
            &alt,
            "--work",
            &work,
            "--launcher",
            "/nonexistent/launch",
            "--reguid",
            "/nonexistent/reguid",
            "--skyzfsd",
            &skyzfsd,
        ]
        .iter()
        .map(|w| w.to_string())
        .collect();
        if verb == "restore" {
            words.extend(["--log".to_string(), "/dev/null".to_string()]);
        }
        words
    };
    let rebase = |kind: &str| -> Vec<String> {
        [
            "rebase",
            "--volume",
            &volume,
            "--run",
            &run,
            "--device",
            "/dev/ublkb7",
            "--pool",
            "tank",
            "--dir",
            &dir,
            kind,
            "--skyzfsd",
            &skyzfsd,
        ]
        .iter()
        .map(|w| w.to_string())
        .collect()
    };
    let mut lines = vec![restore("restore"), restore("browse")];
    lines.push(rebase("--discard-local"));
    lines.push(rebase("--keep-local"));
    let mut abort = rebase("--keep-local");
    abort.extend(["--abort".to_string(), "--yes".to_string()]);
    lines.push(abort);
    for words in lines {
        let path = std::env::var("PATH").unwrap_or_default();
        let mut child = Command::new(AGENT)
            .args(&words)
            .env("PATH", format!("{}:{path}", bin.display()))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the agent runs");
        // Standard input stays open while it runs: an agent that read it
        // would wait, and the limit below would end it.
        let stdin = child.stdin.take();
        let begun = std::time::Instant::now();
        while child.try_wait().expect("wait").is_none() {
            if begun.elapsed() > std::time::Duration::from_secs(30) {
                let _ = child.kill();
                let _ = child.wait();
                panic!("{words:?}: still running after 30 s: it went on");
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        drop(stdin);
        let out = child.wait_with_output().expect("its output");
        let stderr = text(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{words:?}: {stderr}");
        for want in [
            "--passphrase-file PATH",
            "--passphrase-env NAME",
            "--passphrase-stdin",
            "--recovery-key-file PATH",
            "--plain",
            "nothing was read or run",
        ] {
            assert!(stderr.contains(want), "{words:?}: {want:?} not in {stderr}");
        }
        assert_eq!(text(&out.stdout), "", "{words:?}");
        for name in ["skyzfsd", "zpool", "zfs", "mount", "umount"] {
            assert!(
                !bin.join(format!("{name}.ran")).exists(),
                "{words:?}: {name} was run"
            );
        }
        for made in [
            &work,
            &dir,
            &top.path().join("private").display().to_string(),
        ] {
            assert!(!Path::new(made).exists(), "{words:?}: {made} was made");
        }
    }
    // The control: the same rebase with --plain is taken, and runs zpool
    // (then skyzfsd, which the stand-in answers).
    let mut words = rebase("--discard-local");
    words.push("--plain".to_string());
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let out = agent(&words, Some(&bin));
    assert_ne!(out.status.code(), Some(2), "{}", text(&out.stderr));
    assert!(bin.join("zpool.ran").exists(), "--plain: zpool not run");
}
