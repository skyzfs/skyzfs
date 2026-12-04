//! The launcher run for real, as root, with a probe in place of the
//! tool (`tests/probe/probe.c`, built with `cc -static`): what the tool
//! sees inside, and the standard descriptors refused. Ignored: it needs
//! root, namespaces and a C compiler with a static libc. Run it with
//! `sudo -E cargo test -p skyzfs-reguid-launch --test in_namespace --
//! --ignored`.
#![cfg(target_os = "linux")]

use std::collections::BTreeMap;
use std::io::Read;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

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

fn launcher(dir: &Path) -> Command {
    let mut c = Command::new(LAUNCH);
    c.arg(dir.join("probe"))
        .arg("7:200")
        .arg(dir.join("config"))
        .args(["1", "2", "n"]);
    c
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
    let out = launcher(&dir)
        .stdin(Stdio::null())
        .output()
        .expect("run the launcher");
    drop(root);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stderr: {stderr}");
    let s = seen(&out);
    let want = [
        ("pid", "1"),
        ("ppid", "0"),
        ("uid", "0"),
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
fn a_directory_or_a_socket_as_a_standard_descriptor_is_refused() {
    let dir = scratch("refused");
    let out = launcher(&dir)
        .stdin(std::fs::File::open("/").expect("open /"))
        .output()
        .expect("run the launcher");
    refused(
        &out,
        "launch\tfailed\tcheck the standard descriptors: descriptor 0 is a Directory",
    );
    // A socket as stdout: the launcher's line goes to it.
    let (mine, theirs) = UnixStream::pair().expect("socket pair");
    let status = launcher(&dir)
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
