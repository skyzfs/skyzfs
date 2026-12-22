//! Every command of node B with neither `--plain` nor `--passphrase-file`,
//! through the binary (M4.5f step f10, `docs/skyzfs-m4-encryption-daemon-plan.md`
//! D-T7's "neither" row): exit 2 with a usage message and no request.
//! Object storage is a listener on the loopback that counts the
//! connections made to it; the control, `refs --plain`, shows that a
//! command that goes on does reach it.

use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn nodeb() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_skyzfs-nodeb"));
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

/// `command`'s output, within 30 s: a run that goes on to object
/// storage, which never answers here, is killed and fails the test.
fn limited(command: &mut Command, words: &[String]) -> std::process::Output {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("node B runs");
    let begun = Instant::now();
    while child.try_wait().expect("wait").is_none() {
        if begun.elapsed() > Duration::from_secs(30) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("{words:?}: still running after 30 s: it went on to object storage");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().expect("its output")
}

const HASH: &str = "0000000000000000000000000000000000000000000000000000000000000001";

/// Each command with the options it needs, and none of the choice.
fn commands(dir: &str) -> Vec<Vec<String>> {
    let image = format!("{dir}/in.img");
    let out = format!("{dir}/out.img");
    let file = format!("{dir}/file");
    let lines: Vec<String> = vec![
        format!("put --image {image} --snapshot t"),
        "refs".into(),
        format!("get --ref snap/t --out {out}"),
        format!("get --commit {HASH} --out {out}"),
        "row".into(),
        "bucket".into(),
        "lease --holder h --ttl-s 5".into(),
        "release --holder h".into(),
        "move-head --at 0 --group none".into(),
        "set-row --row none".into(),
        format!("snap-row --snapshot t --out {out}"),
        "move-snap --snapshot t --to u".into(),
        "rollback --snapshot t".into(),
        "log".into(),
        "copy-ref --ref snap/t --to other".into(),
        "pins --ref snap/t".into(),
        "clone-of".into(),
        format!("put-manifest --snapshot t --file {file}"),
        format!("map --commit {HASH}"),
        "objects".into(),
        "fsck".into(),
        "fsck --exact".into(),
        "rows --prefix p".into(),
        format!("decode-refs --file {file}"),
    ];
    lines
        .into_iter()
        .map(|line| line.split_whitespace().map(str::to_owned).collect())
        .collect()
}

/// Neither choice: exit 2, the words that name the choice, no request,
/// nothing written; a passphrase's options alone are refused too.
#[test]
fn every_command_with_neither_choice_is_refused_before_any_request() {
    let top = tempfile::tempdir().expect("tmp");
    let dir = top.path().display().to_string();
    std::fs::write(top.path().join("in.img"), vec![0x5a_u8; 4096]).expect("image");
    std::fs::write(top.path().join("file"), b"a body").expect("file");
    for words in commands(&dir) {
        let (listener, url) = store();
        let mut command = nodeb();
        command.args(&words);
        if words[0] != "decode-refs" {
            command.args(["--endpoint", &url, "--bucket", "b", "--volume", "v"]);
        }
        let out = limited(&mut command, &words);
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{words:?}: {err}");
        for want in [
            "--plain",
            "--passphrase-file PATH",
            "nothing was read or asked",
        ] {
            assert!(err.contains(want), "{words:?}: {want:?} not in {err}");
        }
        assert!(out.stdout.is_empty(), "{words:?}: {:?}", out.stdout);
        assert!(!asked(&listener), "{words:?}: object storage was asked");
        assert!(
            !top.path().join("out.img").exists(),
            "{words:?}: out.img written"
        );
    }
}

/// The control: with `--plain` the same command asks object storage (it
/// is ended once it has).
#[test]
fn refs_with_plain_asks_the_store() {
    let (listener, url) = store();
    let mut child = nodeb()
        .args(["refs", "--plain", "--endpoint", &url])
        .args(["--bucket", "b", "--volume", "v"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("node B runs");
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
        "--plain: the store was not asked ({:?}): {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
}
