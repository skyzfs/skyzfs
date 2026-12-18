//! The launcher run for real, as root, with a probe in place of the
//! tool (`tests/probe/probe.c`, built with `cc -static`): what the tool
//! sees inside, the standard descriptors and ids refused, and the tool
//! ended with a launcher killed. Ignored: it needs root, namespaces and
//! a C compiler with a static libc. Run it with `sudo -E cargo test -p
//! skyzfs-reguid-launch --test in_namespace -- --ignored`. Each test
//! takes user ids of its own, so that they may run at once: the
//! launcher refuses ids a process holds. The tests of `settled` run
//! with the workspace's, with no root.
#![cfg(target_os = "linux")]

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const LAUNCH: &str = env!("CARGO_BIN_EXE_skyzfs-reguid-launch");

/// A directory of its own for one test, with the probe built in it.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("reguid-launch-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch directory");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/probe/probe.c");
    let built = Command::new("cc")
        .args(["-static", "-O1", "-o"])
        .arg(dir.join("probe"))
        .arg(&source)
        .status()
        .expect("run cc");
    assert!(built.success(), "cc -static failed");
    std::fs::write(dir.join("config"), b"a configuration").expect("config");
    dir
}

/// The launcher on the probe, under `ids`, with the name `name`.
fn launcher_as(dir: &Path, ids: &str, name: &str) -> Command {
    let mut c = Command::new(LAUNCH);
    c.arg(ids)
        .arg(dir.join("probe"))
        .arg("7:200")
        .arg(dir.join("config"))
        .args(["1", "2", name]);
    c
}

fn launcher(dir: &Path, ids: &str) -> Command {
    launcher_as(dir, ids, "n")
}

/// The four user ids of a process, from its `status`.
fn uids_of(pid: u32) -> Option<String> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    s.lines()
        .find_map(|l| l.strip_prefix("Uid:"))
        .map(|v| v.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// What `read` gives once it equals `want`, read every `step`, or its
/// last reading once `limit` has passed. The launcher takes the tool's
/// ids only after `spawn` returns, which may be after the tool's first
/// lines (`src/main.rs`): a reading of its ids at the probe's last line
/// can still be root's on a loaded machine.
fn settled<T: PartialEq>(
    mut read: impl FnMut() -> T,
    want: &T,
    limit: Duration,
    step: Duration,
) -> T {
    let start = Instant::now();
    loop {
        let got = read();
        if got == *want || start.elapsed() >= limit {
            return got;
        }
        std::thread::sleep(step);
    }
}

/// Whether a process has ended: gone, or a zombie not reaped yet.
fn ended(pid: u32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Err(_) => true,
        Ok(s) => s
            .rsplit_once(')')
            .is_some_and(|(_, rest)| rest.trim_start().starts_with('Z')),
    }
}

/// The probe's lines as key and rest.
fn seen(out: &Output) -> BTreeMap<String, String> {
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| {
            let (k, v) = l.split_once(' ').unwrap_or((l, ""));
            (k.to_string(), v.to_string())
        })
        .collect()
}

fn sorted(words: &str) -> Vec<&str> {
    let mut v: Vec<&str> = words.split_whitespace().collect();
    v.sort_unstable();
    v
}

#[test]
#[ignore = "root, namespaces and cc -static"]
fn the_tool_runs_as_pid_1_with_nothing_but_its_files_and_no_capability() {
    let dir = scratch("probe");
    // The host's `/`, open and inheritable (no close-on-exec), as a
    // caller of the launcher might leave it.
    let root = rustix::fs::open(
        "/",
        rustix::fs::OFlags::RDONLY | rustix::fs::OFlags::DIRECTORY,
        rustix::fs::Mode::empty(),
    )
    .expect("open /");
    let mut run = launcher(&dir, "64101:64102");
    // A caller with a supplementary group and an inheritable
    // capability, which the tool must not get.
    // SAFETY: two system calls between fork and exec, no allocation.
    unsafe {
        run.pre_exec(|| {
            rustix::thread::set_thread_groups(&[rustix::process::Gid::from_raw(64103)])?;
            let mut sets = rustix::thread::capabilities(None)?;
            sets.inheritable = rustix::thread::CapabilitySet::KILL;
            rustix::thread::set_capabilities(None, sets)?;
            Ok(())
        });
    }
    let out = run.stdin(Stdio::null()).output().expect("run the launcher");
    drop(root);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stderr: {stderr}");
    let s = seen(&out);
    let want = [
        ("pid", "1"),
        ("ppid", "0"),
        // Ids of its own, no supplementary group (design §5.4), and the
        // death signal asked after the change of ids, which clears it.
        ("uid", "64101 64101 64101"),
        ("gid", "64102 64102 64102"),
        ("groups", "0"),
        ("pdeathsig", "9"),
        // Its files and the clone's node are its own; the random
        // devices are root's and readable.
        ("own_reguid", "64101:64102 500"),
        ("own_config", "64101:64102 400"),
        ("own_clone", "64101:64102 600"),
        ("own_random", "0:0 444"),
        ("effective", "000000000"),
        ("permitted", "000000000"),
        ("inheritable", "000000000"),
        ("bounding", "0"),
        ("ambient", "0"),
        ("no_new_privs", "1"),
        // Not the inherited `/` nor any other.
        ("descriptors", ""),
        ("kill_1", "0"),
        ("kill_all", "ESRCH"),
        ("environment", "0"),
        ("argv", "/reguid run /config 7:200 1 2 n"),
    ];
    for (k, v) in want {
        assert_eq!(s.get(k).map(String::as_str), Some(v), "{k}: {s:?}");
    }
    // EPERM with no CAP_SYS_MODULE; a kernel built without modules
    // (this project's cloud containers) has no such call at all.
    let module = s.get("init_module").map_or("", String::as_str);
    assert!(
        module == "EPERM" || module == "errno:38",
        "init_module: {s:?}"
    );
    assert_eq!(
        sorted(s.get("root").map_or("", String::as_str)),
        ["config", "dev", "reguid"],
        "{s:?}"
    );
    assert_eq!(
        sorted(s.get("dev").map_or("", String::as_str)),
        ["clone", "random", "urandom"],
        "{s:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The launcher's stdout line and exit where one of its standard
/// descriptors is `which`.
fn refused(out: &Output, line: &str) {
    assert_eq!(out.status.code(), Some(3), "{out:?}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.starts_with(line), "{stdout:?}");
}

#[test]
#[ignore = "root, namespaces and cc -static"]
fn a_standard_descriptor_that_is_not_a_pipe_or_the_null_device_is_refused() {
    let dir = scratch("refused");
    let out = launcher(&dir, "64111:64111")
        .stdin(std::fs::File::open("/").expect("open /"))
        .output()
        .expect("run the launcher");
    refused(
        &out,
        "launch\tfailed\tcheck the standard descriptors: descriptor 0 is a Directory, not a pipe or the null device",
    );
    // A regular file as standard input (design §5.4: an allow-list).
    let out = launcher(&dir, "64111:64111")
        .stdin(std::fs::File::open(dir.join("config")).expect("open config"))
        .output()
        .expect("run the launcher");
    refused(
        &out,
        "launch\tfailed\tcheck the standard descriptors: descriptor 0 is a RegularFile",
    );
    // A character device other than the null device.
    let out = launcher(&dir, "64111:64111")
        .stdin(std::fs::File::open("/dev/zero").expect("open /dev/zero"))
        .output()
        .expect("run the launcher");
    refused(
        &out,
        "launch\tfailed\tcheck the standard descriptors: descriptor 0 is the character device 1:5",
    );
    // A socket as stdout: the launcher's line goes to it.
    let (mine, theirs) = UnixStream::pair().expect("socket pair");
    let status = launcher(&dir, "64111:64111")
        .stdin(Stdio::null())
        .stdout(Stdio::from(std::os::fd::OwnedFd::from(theirs)))
        .stderr(Stdio::null())
        .status()
        .expect("run the launcher");
    let mut line = String::new();
    let mut mine = mine;
    mine.read_to_string(&mut line).expect("read the socket");
    assert_eq!(status.code(), Some(3));
    assert!(
        line.starts_with(
            "launch\tfailed\tcheck the standard descriptors: descriptor 1 is a Socket"
        ),
        "{line:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "root, namespaces and cc -static"]
fn ids_that_are_not_the_tools_own_are_refused() {
    let dir = scratch("ids");
    // Root's and nobody's, at the command line.
    for ids in ["0:64121", "64121:0", "65534:64121"] {
        let out = launcher(&dir, ids)
            .stdin(Stdio::null())
            .output()
            .expect("run the launcher");
        assert_eq!(out.status.code(), Some(2), "{ids}: {out:?}");
    }
    // A user id a process holds.
    let mut holder = Command::new("sleep");
    holder.arg("60").uid(64122).gid(64122);
    let mut holder = holder.spawn().expect("start sleep");
    let out = launcher(&dir, "64122:64122")
        .stdin(Stdio::null())
        .output()
        .expect("run the launcher");
    let _ = holder.kill();
    let _ = holder.wait();
    refused(
        &out,
        &format!(
            "launch\tfailed\tcheck the tool's ids: user id 64122 is held by process {}",
            holder.id()
        ),
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "root, namespaces and cc -static"]
fn the_tool_ends_when_its_launcher_is_killed() {
    let dir = scratch("death");
    let mut run = launcher_as(&dir, "64131:64132", "wait")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("start the launcher");
    let launcher = run.id();
    let mut out = BufReader::new(run.stdout.take().expect("stdout"));
    let mut lines = Vec::new();
    loop {
        let mut line = String::new();
        let n = out.read_line(&mut line).expect("read the probe");
        assert!(n > 0, "the probe ended early: {lines:?}");
        let last = line.starts_with("argv ");
        lines.push(line);
        if last {
            break;
        }
    }
    let children = std::fs::read_to_string(format!("/proc/{launcher}/task/{launcher}/children"))
        .expect("the launcher's children");
    let tool: u32 = children.trim().parse().expect("one child");
    let tools = uids_of(tool);
    // The launcher waits under the tool's ids, with no capability left
    // to signal another user's process (design §5.4). It takes them
    // after the tool has started, so they are read once they are the
    // tool's, 10 s at most (run 50130180174 read root's at the probe's
    // last line).
    let launchers = settled(
        || uids_of(launcher),
        &tools,
        Duration::from_secs(10),
        Duration::from_millis(20),
    );
    assert_eq!(launchers.as_deref(), Some("64131 64131 64131 64131"));
    assert_eq!(tools.as_deref(), Some("64131 64131 64131 64131"));
    run.kill().expect("kill the launcher");
    let _ = run.wait();
    let start = Instant::now();
    while !ended(tool) {
        if start.elapsed() > Duration::from_secs(10) {
            // Not left behind to hold the ids for the next run.
            let _ = Command::new("kill")
                .args(["-9", &tool.to_string()])
                .status();
            panic!("the tool {tool} still runs after its launcher was killed");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A reading as the launcher's ids: root's until `after`, the tool's
/// from then on.
fn ids_at(start: Instant, after: Duration) -> &'static str {
    if start.elapsed() < after {
        "0 0 0 0"
    } else {
        "64131 64131 64131 64131"
    }
}

#[test]
fn settled_waits_for_ids_taken_late() {
    let start = Instant::now();
    let got = settled(
        || ids_at(start, Duration::from_millis(150)),
        &"64131 64131 64131 64131",
        Duration::from_secs(10),
        Duration::from_millis(20),
    );
    assert_eq!(got, "64131 64131 64131 64131");
    assert!(start.elapsed() >= Duration::from_millis(150));
}

#[test]
fn settled_reads_once_a_step_and_not_in_a_spin() {
    let mut reads = 0u32;
    let start = Instant::now();
    let got = settled(
        || {
            reads += 1;
            "0 0 0 0"
        },
        &"64131 64131 64131 64131",
        Duration::from_millis(200),
        Duration::from_millis(20),
    );
    // The last reading, for the assertion that follows to name it.
    assert_eq!(got, "0 0 0 0");
    assert!(start.elapsed() >= Duration::from_millis(200));
    // 200 ms in steps of 20 ms: eleven reads at most, and more than one.
    assert!((2..=11).contains(&reads), "{reads} reads");
}

#[test]
fn settled_ends_at_once_on_ids_already_taken() {
    let mut reads = 0u32;
    let got = settled(
        || {
            reads += 1;
            "64131 64131 64131 64131"
        },
        &"64131 64131 64131 64131",
        Duration::from_secs(10),
        Duration::from_millis(20),
    );
    assert_eq!((got, reads), ("64131 64131 64131 64131", 1));
}
