//! `create --endpoint` with no choice of encryption, through the binary
//! (M4.5f step f10, `docs/skyzfs-m4-encryption-daemon-plan.md` D-T11's
//! "neither" row): exit 2 with a usage message, nothing read and nothing
//! made, no request sent. Object storage is a listener on the loopback
//! that counts the connections made to it; the control, the same create
//! with `--no-encryption`, shows that a create that goes on does reach it.

use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn skyzfsd() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_skyzfsd"));
    // The listener is asked directly, never through a proxy, with keys
    // of no account.
    for proxy in [
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        command.env_remove(proxy);
    }
    command
        .env("AWS_ACCESS_KEY_ID", "neither-choice")
        .env("AWS_SECRET_ACCESS_KEY", "neither-choice")
        .env("AWS_REGION", "us-east-1");
    command
}

/// A store that answers nothing: a listener on the loopback.
fn store() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener");
    listener.set_nonblocking(true).expect("nonblocking");
    let url = format!("http://{}", listener.local_addr().expect("its address"));
    (listener, url)
}

/// Whether a connection was made to `listener` (one queued is taken).
fn asked(listener: &TcpListener) -> bool {
    match listener.accept() {
        Ok(_) => true,
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => false,
        Err(e) => panic!("accept: {e}"),
    }
}

/// The entries of `dir`, sorted; none where it does not exist.
fn entries(dir: &Path) -> Vec<String> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = read
        .map(|e| {
            e.expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

/// `create` of a volume of 1 MiB in `top`, placed at `url`, with `more`.
fn create(top: &Path, url: &str, more: &[&str]) -> Command {
    let mut command = skyzfsd();
    command
        .args(["create", "--size", "1048576", "--dir"])
        .arg(top.join("vol"))
        .arg("--run-dir")
        .arg(top.join("run"))
        .args(["--endpoint", url, "--bucket", "b", "--volume", "v"])
        .args(more);
    command
}

/// Neither choice: exit 2, the words that name the choices, no warning;
/// no directory made (a missing one, or an empty one left empty), the
/// run directory not made, no request; standard input not read (a pipe
/// left open would hold a reader). In a build with the test hooks, a
/// `--cache-of-head` create too.
#[test]
fn a_create_with_neither_choice_is_refused_before_anything() {
    let mut lines = vec![
        ("a new directory", &[][..], false),
        ("an empty directory", &[][..], true),
        ("--zero-fill", &["--zero-fill"][..], false),
    ];
    if cfg!(feature = "test-hooks") {
        lines.push(("--cache-of-head", &["--cache-of-head"][..], false));
    }
    for (what, more, made) in lines {
        let top = tempfile::tempdir().expect("tmp");
        if made {
            std::fs::create_dir(top.path().join("vol")).expect("vol");
        }
        let (listener, url) = store();
        let mut child = create(top.path(), &url, more)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("run");
        // Standard input stays open while it runs: a create that read it
        // would wait, and the limit below would end it.
        let stdin = child.stdin.take();
        let begun = Instant::now();
        while child.try_wait().expect("wait").is_none() {
            if begun.elapsed() > Duration::from_secs(30) {
                let _ = child.kill();
                let _ = child.wait();
                panic!("{what}: still running after 30 s: it went on");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(stdin);
        let out = child.wait_with_output().expect("its output");
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{what}: {err}");
        for words in [
            "one choice of encryption",
            "--passphrase-file PATH",
            "--generate-passphrase-file PATH",
            "--no-encryption",
            "Nothing was read or made",
        ] {
            assert!(err.contains(words), "{what}: {words:?} not in {err}");
        }
        assert!(!err.contains("warning"), "{what}: {err}");
        assert!(out.stdout.is_empty(), "{what}: {:?}", out.stdout);
        assert_eq!(top.path().join("vol").exists(), made, "{what}");
        assert_eq!(entries(&top.path().join("vol")), Vec::<String>::new());
        assert!(!top.path().join("run").exists(), "{what}: run made");
        assert!(!asked(&listener), "{what}: object storage was asked");
    }
}

/// The control: with `--no-encryption` the same create goes on and asks
/// object storage (it is ended once it has).
#[test]
fn a_create_with_no_encryption_asks_the_store() {
    let top = tempfile::tempdir().expect("tmp");
    let (listener, url) = store();
    let mut child = create(top.path(), &url, &["--no-encryption"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run");
    let begun = Instant::now();
    let mut reached = false;
    while begun.elapsed() < Duration::from_secs(60) {
        if asked(&listener) {
            reached = true;
            break;
        }
        if child.try_wait().expect("wait").is_some() {
            reached = asked(&listener);
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let out = child.wait_with_output().expect("its output");
    assert!(
        reached,
        "--no-encryption: the store was not asked ({:?}): {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
}
