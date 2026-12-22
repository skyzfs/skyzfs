//! The agent's half of D-T2 and D-T10 (the daemon plan's §5.1, M4.5f9),
//! and P16's meta-test. The children are a stand-in `skyzfsd`, a script
//! that records each call's arguments, environment and standard input,
//! run through the agent's own host ([`crate::host::System`]): the
//! restore's `clone`, `serve` and `delete --clone`
//! ([`crate::restore::system::System`]) and `rebase`
//! ([`crate::program::rebase`]). Each check is a function that says what
//! it found wrong, so that the plant's meta-test can pin the words.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use skyzfs_keys::Source;

use super::*;
use crate::engine::fake::{FakeZfs, MemKeep, Mode, World, FAKE_DEVICE_PATH, POOL, VOLUME};
use crate::program::rebase::{self, Mutants, Rebase};
use crate::program::{exit, parse, Command};
use crate::restore::command::exit_of;
use crate::restore::run::{Error, Ops};
use crate::restore::system::{Limits, Setup, System};
use crate::restore::undo::{self, Record, State, Undo};

/// The daemon's one sentence for every failure of steps 3 to 5
/// (`skyzfs_keys::UnlockError::DoesNotOpen`).
const SAID: &str = "the passphrase does not open this volume, or its header is damaged";

/// The verbs of the children, in the order [`children`] runs them.
const VERBS: [&str; 4] = ["clone", "serve", "delete", "rebase"];

/// One call of the stand-in.
#[derive(Debug)]
struct Call {
    verb: String,
    argv: Vec<String>,
    env: Vec<String>,
    stdin: Vec<u8>,
}

/// The stand-in `skyzfsd`, in a directory of its own.
struct StandIn {
    path: PathBuf,
}

impl StandIn {
    fn new(dir: &Path) -> StandIn {
        let path = dir.join("skyzfsd");
        let script = "#!/bin/sh\n\
            d=\"$0.ran\"; mkdir -p \"$d\"\n\
            n=$(ls \"$d\" | wc -l)\n\
            c=\"$d/$(printf '%03d' \"$n\")-$1\"; mkdir \"$c\"\n\
            for a in \"$@\"; do printf '%s\\n' \"$a\"; done > \"$c/argv\"\n\
            env > \"$c/env\"\n\
            cat > \"$c/stdin\"\n\
            [ -f \"$0.err.$1\" ] && cat \"$0.err.$1\" >&2\n\
            [ -f \"$0.out.$1\" ] && cat \"$0.out.$1\"\n\
            [ -f \"$0.code.$1\" ] && exit \"$(cat \"$0.code.$1\")\"\n\
            exit 0\n";
        fs::write(&path, script).expect("the stand-in");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
        StandIn { path }
    }

    /// `skyzfsd VERB` exits `code`, `stdout` and `stderr` printed.
    fn answer(&self, verb: &str, code: i32, stdout: &str, stderr: &str) {
        let at = |what: &str| PathBuf::from(format!("{}.{what}.{verb}", self.path.display()));
        fs::write(at("code"), code.to_string()).expect("code");
        fs::write(at("out"), stdout).expect("out");
        fs::write(at("err"), stderr).expect("err");
    }

    /// The calls made since the last [`StandIn::take`], in order.
    fn take(&self) -> Vec<Call> {
        let d = PathBuf::from(format!("{}.ran", self.path.display()));
        let Ok(entries) = fs::read_dir(&d) else {
            return Vec::new();
        };
        let mut names: Vec<PathBuf> = entries.map(|e| e.expect("entry").path()).collect();
        names.sort();
        let calls = names
            .iter()
            .map(|c| {
                let text = |f: &str| fs::read_to_string(c.join(f)).unwrap_or_default();
                let argv: Vec<String> = text("argv").lines().map(str::to_string).collect();
                Call {
                    verb: argv.first().cloned().unwrap_or_default(),
                    argv,
                    env: text("env").lines().map(str::to_string).collect(),
                    stdin: fs::read(c.join("stdin")).unwrap_or_default(),
                }
            })
            .collect();
        fs::remove_dir_all(&d).expect("cleared");
        calls
    }
}

/// The restore's adapter on the machine, `skyzfsd` the stand-in.
fn system(stand_in: &StandIn, work: &Path, keyed: Keyed) -> System<crate::host::System> {
    let setup = Setup {
        skyzfsd: stand_in.path.display().to_string(),
        launcher: "/l".into(),
        tool: "/t".into(),
        tool_ids: (64000, 64001),
        endpoint: "http://e".into(),
        bucket: "b".into(),
        source: "pg".into(),
        clone: "c".into(),
        run_dir: work.join("run"),
        work: work.to_path_buf(),
        hydrate: None,
    };
    let limits = Limits {
        serve: Duration::from_secs(20),
        delete_in_use: Duration::ZERO,
        delete_wait: Duration::ZERO,
        ..Limits::default()
    };
    System::new(crate::host::System, setup, limits, None, Box::new(|_| {})).with_keys(keyed)
}

/// The record of a run that made its clone, for the undo's delete.
fn record() -> Record {
    Record {
        kind: undo::Kind::Restore,
        state: State::Cloned,
        snapshot: "t".into(),
        clone: "c".into(),
        source: "pg".into(),
        endpoint: "http://e".into(),
        bucket: "b".into(),
        pool: "new".into(),
        guid: 4242,
        log: None,
    }
}

/// `skyzfs-agent rebase --discard-local --onto H --yes` with `keys`.
fn asked(stand_in: &StandIn, keys: &Keys) -> Rebase {
    Rebase {
        volume: "/v".into(),
        run: "/r".into(),
        device: FAKE_DEVICE_PATH.into(),
        pool: POOL.into(),
        dir: "/d".into(),
        kind: rebase::Kind::Discard,
        abort: false,
        onto: Some([0xab; 32]),
        yes: true,
        skyzfsd: stand_in.path.display().to_string(),
        keys: keys.clone(),
    }
}

/// `rebase` of `asked` on the fakes (its pool exported) and the machine's
/// host: its exit and its standard error.
fn rebase_on_the_machine(asked: &Rebase) -> (i32, String) {
    let world = World::new(Mode::Idle);
    world.borrow_mut().pool = None;
    let keep = MemKeep::default();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = rebase::rebase_with(
        asked,
        || Ok(VOLUME),
        |_: &Path| Ok(keep.clone()),
        &mut FakeZfs(world),
        &mut crate::host::System,
        &mut out,
        &mut err,
        Mutants::default(),
    );
    (code, String::from_utf8_lossy(&err).into_owned())
}

/// Every child run with `keys`, each answering 0: the restore's `clone`,
/// its `serve` (which ends before its device is ready, as no stand-in
/// serves one), its undo's `delete --clone`, and `rebase`. The calls, or
/// what failed before a child was run.
fn children(keys: &Keys) -> Result<Vec<Call>, String> {
    let d = tempfile::tempdir().map_err(|e| e.to_string())?;
    let stand_in = StandIn::new(d.path());
    let work = d.path().join("work");
    fs::create_dir(&work).map_err(|e| e.to_string())?;
    let keyed = keys.read().map_err(|e| format!("the keys read: {e}"))?;
    let mut sys = system(&stand_in, &work, keyed);
    sys.make_clone("t").map_err(|e| format!("clone: {e}"))?;
    match sys.clone_volume("t") {
        Err(Error::Failed(why)) if why.contains("before its device was ready") => {}
        other => return Err(format!("serve: not ended before its device: {other:?}")),
    }
    Undo::delete_clone(&mut sys, &record()).map_err(|e| format!("delete: {e}"))?;
    let (code, err) = rebase_on_the_machine(&asked(&stand_in, keys));
    if code != exit::PUBLISHED {
        return Err(format!("rebase: exit {code}: {err}"));
    }
    let calls = stand_in.take();
    let verbs: Vec<&str> = calls.iter().map(|c| c.verb.as_str()).collect();
    if verbs != VERBS {
        return Err(format!("the children run: {verbs:?}, not {VERBS:?}"));
    }
    Ok(calls)
}

/// The words of `keys` that every child must have, in order, after its
/// own.
fn check_words(calls: &[Call], words: &[&str]) -> Result<(), String> {
    for call in calls {
        let found = call
            .argv
            .windows(words.len().max(1))
            .any(|w| words.is_empty() || w == words);
        if !found {
            return Err(format!(
                "{}: its arguments {:?} lack {words:?}",
                call.verb, call.argv
            ));
        }
        if words.is_empty() {
            for option in OPTIONS {
                let option = format!("--{option}");
                if call.argv.iter().any(|a| a.starts_with(&option)) {
                    return Err(format!(
                        "{}: given {option} with no source: {:?}",
                        call.verb, call.argv
                    ));
                }
            }
        }
    }
    Ok(())
}

/// D-T10, an environment source: `value` in the variable `name`, read
/// once; each child given `--passphrase-stdin` and `piped` on its
/// standard input; no child has the passphrase in an argument or its
/// environment, nor the variable `name`.
fn check_env_source(name: &str, value: &str, passphrase: &str, piped: &[u8]) -> Result<(), String> {
    std::env::set_var(name, value);
    let keys = Keys {
        source: Some(KeySource::Env(name.into())),
        slot: Some(3),
        lock_dir: Some("/run/d-t10-lock".into()),
        lock_wait_s: Some(9),
        ..Keys::default()
    };
    let calls = children(&keys);
    std::env::remove_var(name);
    let calls = calls?;
    check_words(
        &calls,
        &[
            "--passphrase-stdin",
            "--slot",
            "3",
            "--kdf-lock-dir",
            "/run/d-t10-lock",
            "--kdf-lock-wait-s",
            "9",
        ],
    )?;
    for call in &calls {
        let verb = &call.verb;
        if call.env.iter().any(|l| l.starts_with(&format!("{name}="))) {
            return Err(format!("{verb}: its environment holds the variable {name}"));
        }
        if call.env.iter().any(|l| l.contains(passphrase)) {
            return Err(format!("{verb}: its environment holds the passphrase"));
        }
        if call.argv.iter().any(|a| a.contains(passphrase)) {
            return Err(format!("{verb}: its arguments hold the passphrase"));
        }
        if call.stdin != piped {
            return Err(format!(
                "{verb}: {} bytes on its standard input, not the {} piped",
                call.stdin.len(),
                piped.len()
            ));
        }
    }
    Ok(())
}

/// D-T10, a file source and a recovery key file: passed by path, as
/// given, unread (the path names nothing), nothing on standard input.
fn check_file_sources() -> Result<(), String> {
    for (source, option) in [
        (
            KeySource::File("/d-t10/none/pass".into()),
            "--passphrase-file",
        ),
        (
            KeySource::Recovery("/d-t10/none/recovery".into()),
            "--recovery-key-file",
        ),
    ] {
        let path = match &source {
            KeySource::File(p) | KeySource::Recovery(p) => p.clone(),
            _ => String::new(),
        };
        let keys = Keys {
            source: Some(source),
            ..Keys::default()
        };
        let calls = children(&keys)?;
        check_words(&calls, &[option, path.as_str()])?;
        for call in &calls {
            if !call.stdin.is_empty() {
                return Err(format!("{}: {option}: something on its stdin", call.verb));
            }
            if call
                .argv
                .iter()
                .any(|a| a == "--passphrase-stdin" || a == "--slot")
            {
                return Err(format!("{}: {option}: {:?}", call.verb, call.argv));
            }
        }
    }
    Ok(())
}

/// D-T10: `--plain`, and `Keys`' default (which no command line gives
/// since step f10: neither is refused), give no child a key option (no
/// `skyzfsd` command takes `--plain`) and nothing on standard input.
fn check_plain() -> Result<(), String> {
    for keys in [
        Keys {
            plain: true,
            ..Keys::default()
        },
        Keys::default(),
    ] {
        let calls = children(&keys)?;
        check_words(&calls, &[])?;
        if let Some(call) = calls.iter().find(|c| !c.stdin.is_empty()) {
            return Err(format!("{}: plain, something on its stdin", call.verb));
        }
    }
    Ok(())
}

/// D-T10, the children that are not `skyzfsd` (the review of #363):
/// once an environment source is read, `zpool` and `umount` run through
/// [`Host::run`], `zfs` through [`Host::run_step`] and `mount` through
/// [`Host::run_step_until`] (the agent's every way of starting a
/// command; each a stand-in by its path) have neither its variable nor
/// the passphrase in their environment.
fn check_other_children() -> Result<(), String> {
    use crate::host::Host as _;
    let name = "SKYZFS_AGENT_D_T10_FOUR";
    let passphrase = "d-t10 other children 51c0";
    std::env::set_var(name, passphrase);
    let keys = Keys {
        source: Some(KeySource::Env(name.into())),
        ..Keys::default()
    };
    let read = keys.read().map(|_| ());
    let ran = (|| -> Result<Vec<(String, String)>, String> {
        read.map_err(|e| format!("the keys read: {e}"))?;
        let d = tempfile::tempdir().map_err(|e| e.to_string())?;
        let mut seen = Vec::new();
        for (i, program) in ["zpool", "zfs", "mount", "umount"].into_iter().enumerate() {
            let path = d.path().join(program);
            let env = d.path().join(format!("{program}.env"));
            fs::write(&path, format!("#!/bin/sh\nenv > '{}'\n", env.display()))
                .map_err(|e| e.to_string())?;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
                .map_err(|e| e.to_string())?;
            let path = path.display().to_string();
            let limit = Duration::from_secs(20);
            let mut host = crate::host::System;
            let ended = match i {
                1 => host.run_step(&path, &["list"], &[], limit).map(|_| ()),
                2 => host
                    .run_step_until(&path, &["-a"], &[], limit, &mut |_| false)
                    .map(|_| ()),
                _ => host.run(&path, &["list"], &[], limit).map(|_| ()),
            };
            ended.map_err(|e| format!("{program}: {e}"))?;
            seen.push((
                program.to_string(),
                fs::read_to_string(&env).map_err(|e| format!("{program}: {e}"))?,
            ));
        }
        Ok(seen)
    })();
    std::env::remove_var(name);
    for (program, env) in ran? {
        if env.lines().any(|l| l.starts_with(&format!("{name}="))) {
            return Err(format!(
                "{program}: its environment holds the variable {name}"
            ));
        }
        if env.contains(passphrase) {
            return Err(format!("{program}: its environment holds the passphrase"));
        }
    }
    Ok(())
}

/// D-T10, in full.
fn check_d_t10() -> Result<(), String> {
    check_env_source(
        "SKYZFS_AGENT_D_T10_ONE",
        "d-t10 env passphrase 7f3a\n",
        "d-t10 env passphrase 7f3a",
        b"d-t10 env passphrase 7f3a",
    )?;
    check_file_sources()?;
    check_plain()?;
    check_other_children()
}

/// D-T10 (the daemon plan's §5.1): no passphrase in any child's arguments
/// or environment; an environment source's variable removed from each;
/// a file source passed by path; standard input and environment sources
/// piped to each child; the variable removed from every other child too
/// (`zpool`, `zfs`, `mount`, `umount`; the review of #363); `--slot` and the lock's options passed to
/// `clone`, `serve`, `delete --clone` and `rebase`; `--plain` passes
/// nothing (no `skyzfsd` command takes it).
#[test]
fn the_agent_hands_no_secret_to_an_environment() {
    let _runs = crate::host::runs();
    check_d_t10().expect("D-T10");
    // The piped bytes give the child the passphrase the agent read: one
    // that ends with a newline keeps it, one that ends with a carriage
    // return is piped as it is.
    check_env_source(
        "SKYZFS_AGENT_D_T10_TWO",
        "d-t10 two newlines\n\n",
        "d-t10 two newlines",
        b"d-t10 two newlines\n\n",
    )
    .expect("a passphrase that ends with a newline");
    check_env_source(
        "SKYZFS_AGENT_D_T10_THREE",
        "d-t10 ends with cr\r",
        "d-t10 ends with cr",
        b"d-t10 ends with cr\r",
    )
    .expect("a passphrase that ends with a carriage return");
}

/// What the child reads of the bytes piped to it is what the agent read:
/// `piped` of each passphrase, read back by the daemon's own reader (as a
/// file of mode 0600: the reader strips as it does standard input).
#[test]
fn what_is_piped_reads_back_as_the_passphrase() {
    let d = tempfile::tempdir().expect("dir");
    let file = d.path().join("piped");
    for p in [
        &b"plain"[..],
        b"ends with a newline\n",
        b"ends with cr\r",
        b"ends with crlf\r\n",
        b"two\n\n",
        b"\n",
        b"\r",
    ] {
        let bytes = piped(p).expect("piped");
        let _ = fs::remove_file(&file);
        fs::write(&file, bytes.as_bytes()).expect("write");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).expect("chmod");
        let read = skyzfs_keys::read(&Source::File(file.clone())).expect("read back");
        assert_eq!(read.passphrase().as_bytes(), p, "{p:?}");
    }
}

/// D-T2, the agent's half (the daemon plan's §5.1): the agent tries no
/// slot itself; `--slot N` reaches each child as given, none without it
/// (the child tries each slot); a recovery key file goes by its path,
/// with `--slot` where given, for the child to check that they agree; a
/// child's 19 is the agent's, with the child's words.
#[test]
fn the_unlock_tries_the_slots_it_is_told() {
    let _runs = crate::host::runs();
    for n in 0..=7u8 {
        let keys = Keys {
            source: Some(KeySource::File("/d-t2/pass".into())),
            slot: Some(n),
            ..Keys::default()
        };
        let calls = children(&keys).expect("children");
        check_words(
            &calls,
            &["--passphrase-file", "/d-t2/pass", "--slot", &n.to_string()],
        )
        .expect("--slot");
    }
    let keys = Keys {
        source: Some(KeySource::File("/d-t2/pass".into())),
        ..Keys::default()
    };
    for call in children(&keys).expect("children") {
        assert!(!call.argv.iter().any(|a| a == "--slot"), "{call:?}");
    }
    let keys = Keys {
        source: Some(KeySource::Recovery("/d-t2/recovery".into())),
        slot: Some(1),
        ..Keys::default()
    };
    check_words(
        &children(&keys).expect("children"),
        &["--recovery-key-file", "/d-t2/recovery", "--slot", "1"],
    )
    .expect("a recovery key file");
    // The child's 19, with its words, is the agent's 19.
    let d = tempfile::tempdir().expect("dir");
    let stand_in = StandIn::new(d.path());
    let work = d.path().join("work");
    fs::create_dir(&work).expect("work");
    let said = format!("skyzfsd: {SAID}\n");
    for verb in ["clone", "serve", "delete", "rebase"] {
        stand_in.answer(verb, 19, "", &said);
    }
    let mut sys = system(&stand_in, &work, Keyed::plain());
    let mut ended = vec![
        sys.make_clone("t").map(|_| ()),
        sys.clone_volume("t").map(|_| ()),
    ];
    ended.push(Undo::delete_clone(&mut sys, &record()).map(|_| ()));
    for e in ended {
        match e {
            Err(e @ Error::DoesNotOpen(_)) => {
                assert!(e.to_string().contains(SAID), "{e}");
                assert_eq!(exit_of(&e), exit::DOES_NOT_OPEN);
            }
            other => panic!("not DoesNotOpen: {other:?}"),
        }
    }
    let (code, err) = rebase_on_the_machine(&asked(&stand_in, &Keys::default()));
    assert_eq!(code, exit::DOES_NOT_OPEN, "{err}");
    assert!(err.contains(SAID), "{err}");
    assert!(
        err.contains("skyzfsd rebase exited with status 19 (agent exit 19)"),
        "{err}"
    );
}

/// The exit mapping (the daemon plan's §1.2, D-T10; M4.5f7's carried
/// item): `skyzfsd`'s 19 is the agent's 19 (`DOES_NOT_OPEN`), not 16 or
/// 12; its 12 is still 16 (`NO_STOP`); its 20 (refs refused by
/// `refs.mark`) is the agent's 20 (`REFS_REFUSED`), not 2 (`USAGE`), for
/// `rebase` and for a restore's or a browse's children; any other is 1.
#[test]
fn the_exit_of_a_child_is_mapped_as_the_daemon_means_it() {
    let _runs = crate::host::runs();
    assert_eq!(exit::DOES_NOT_OPEN, 19);
    assert_eq!(exit::REFS_REFUSED, 20);
    for (status, code) in [
        (19, exit::DOES_NOT_OPEN),
        (12, exit::NO_STOP),
        (20, exit::REFS_REFUSED),
        (21, exit::ERROR),
    ] {
        assert_eq!(rebase::exit_of_skyzfsd(Some(status)), code, "{status}");
        let d = tempfile::tempdir().expect("dir");
        let stand_in = StandIn::new(d.path());
        stand_in.answer("rebase", status, "", "skyzfsd: rebase: why\n");
        let (got, err) = rebase_on_the_machine(&asked(&stand_in, &Keys::default()));
        assert_eq!(got, code, "{status}: {err}");
        assert!(
            err.contains(&format!(
                "skyzfsd rebase exited with status {status} (agent exit {code})"
            )),
            "{err}"
        );
    }
    let d = tempfile::tempdir().expect("dir");
    let stand_in = StandIn::new(d.path());
    let work = d.path().join("work");
    fs::create_dir(&work).expect("work");
    for (status, code) in [(19, 19), (20, 20), (1, 1), (2, 1), (12, 1)] {
        for verb in ["clone", "serve", "delete"] {
            stand_in.answer(verb, status, "", "skyzfsd: said\n");
        }
        let mut sys = system(&stand_in, &work, Keyed::plain());
        let e = sys.make_clone("t").expect_err("clone");
        assert_eq!(exit_of(&e), code, "clone {status}: {e:?}");
        let e = sys.clone_volume("t").expect_err("serve");
        assert_eq!(exit_of(&e), code, "serve {status}: {e:?}");
        drop(sys);
        let _ = fs::remove_dir_all(work.join("dev"));
        let mut sys = system(&stand_in, &work, Keyed::plain());
        let e = Undo::delete_clone(&mut sys, &record()).expect_err("delete");
        assert_eq!(exit_of(&e), code, "delete {status}: {e:?}");
    }
}

/// A source refused by the daemon's reader (not set, empty once its
/// newline is stripped, longer than 4096 bytes) is a usage error before
/// any child is run: `rebase` runs no `skyzfsd` and says nothing was done.
#[test]
fn a_source_refused_runs_no_child() {
    let _runs = crate::host::runs();
    let name = "SKYZFS_AGENT_D_T10_REFUSED";
    for value in [None, Some("\n".to_string()), Some("x".repeat(4097))] {
        match &value {
            Some(v) => std::env::set_var(name, v),
            None => std::env::remove_var(name),
        }
        let keys = Keys {
            source: Some(KeySource::Env(name.into())),
            ..Keys::default()
        };
        let d = tempfile::tempdir().expect("dir");
        let stand_in = StandIn::new(d.path());
        let (code, err) = rebase_on_the_machine(&asked(&stand_in, &keys));
        assert_eq!(code, exit::USAGE, "{value:?}: {err}");
        assert!(err.contains("Nothing was done"), "{err}");
        assert!(stand_in.take().is_empty(), "{value:?}: a child was run");
        assert!(keys.read().is_err(), "{value:?}");
    }
    std::env::remove_var(name);
}

/// The agent's options under the daemon's names, on `restore`, `browse`
/// and `rebase` only: exactly one source, or `--plain` (neither is a
/// usage error since step f10); `--slot` (0 to
/// 7) and the lock's options only with a source; the words each child
/// is given and those a printed command names.
#[test]
fn the_agent_takes_the_sources_as_the_daemon_does() {
    const RESTORE: &str = "--endpoint http://s3 --bucket b --source pg --snapshot t \
                           --clone c --pool new --altroot /alt/r --work /w/r1 \
                           --launcher /l --reguid /t";
    const REBASE: &str = "--volume /v --run /r --device /dev/ublkb0 --pool tank --dir /d \
                          --discard-local";
    let line = |verb: &str, extra: &str| -> Vec<String> {
        let common = match verb {
            "restore" => format!("{RESTORE} --log /dev/l"),
            "browse" => RESTORE.to_string(),
            _ => REBASE.to_string(),
        };
        format!("{verb} {common} {extra}")
            .split_whitespace()
            .map(str::to_string)
            .collect()
    };
    let keys_of = |verb: &str, extra: &str| -> Result<Keys, String> {
        match parse(&line(verb, extra), false) {
            Ok(Command::Restore(r)) | Ok(Command::Browse(r)) => Ok(r.keys),
            Ok(Command::Rebase(r)) => Ok(r.keys),
            Ok(other) => Err(format!("{other:?}")),
            Err(e) => Err(e.to_string()),
        }
    };
    for verb in ["restore", "browse", "rebase"] {
        let taken = [
            (
                "--plain",
                Keys {
                    plain: true,
                    ..Keys::default()
                },
            ),
            (
                "--passphrase-file /k/p --slot 7 --kdf-lock-dir /k/l --kdf-lock-wait-s 3600",
                Keys {
                    source: Some(KeySource::File("/k/p".into())),
                    slot: Some(7),
                    lock_dir: Some("/k/l".into()),
                    lock_wait_s: Some(3600),
                    ..Keys::default()
                },
            ),
            (
                "--passphrase-env PW --slot 0 --kdf-lock-wait-s 1",
                Keys {
                    source: Some(KeySource::Env("PW".into())),
                    slot: Some(0),
                    lock_wait_s: Some(1),
                    ..Keys::default()
                },
            ),
            (
                "--passphrase-stdin",
                Keys {
                    source: Some(KeySource::Stdin),
                    ..Keys::default()
                },
            ),
            (
                "--recovery-key-file /k/r",
                Keys {
                    source: Some(KeySource::Recovery("/k/r".into())),
                    ..Keys::default()
                },
            ),
        ];
        for (extra, want) in taken {
            assert_eq!(keys_of(verb, extra), Ok(want), "{verb} {extra}");
        }
        let refused = [
            // Neither a source nor --plain (step f10): refused, the
            // words naming both.
            ("", crate::keys::NEITHER),
            (
                "--passphrase-file /a --passphrase-stdin",
                "give one passphrase source",
            ),
            (
                "--passphrase-env A --recovery-key-file /r",
                "give one passphrase source",
            ),
            (
                "--plain --passphrase-file /a",
                "--plain and --passphrase-file",
            ),
            (
                "--plain --passphrase-stdin",
                "--plain and --passphrase-stdin",
            ),
            ("--slot 1", "--slot only with a passphrase source"),
            ("--plain --slot 1", "--slot only with a passphrase source"),
            (
                "--kdf-lock-dir /l",
                "--kdf-lock-dir only with a passphrase source",
            ),
            (
                "--kdf-lock-wait-s 5",
                "--kdf-lock-wait-s only with a passphrase source",
            ),
            (
                "--passphrase-stdin --slot 8",
                "--slot: \"8\" is not a slot's position",
            ),
            ("--passphrase-stdin --slot +1", "--slot: \"+1\""),
            ("--passphrase-stdin --slot x", "--slot: \"x\""),
            (
                "--passphrase-stdin --kdf-lock-wait-s 0",
                "--kdf-lock-wait-s: \"0\"",
            ),
            (
                "--passphrase-stdin --kdf-lock-wait-s 3601",
                "--kdf-lock-wait-s: \"3601\"",
            ),
            (
                "--passphrase-env A=B",
                "not the name of an environment variable",
            ),
            ("--passphrase-stdin=x", "--passphrase-stdin takes no value"),
            ("--plain=yes", "--plain takes no value"),
            ("--passphrase-file", "--passphrase-file needs a value"),
        ];
        for (extra, says) in refused {
            match keys_of(verb, extra) {
                Err(why) => assert!(why.contains(says), "{verb} {extra}: {why}"),
                Ok(keys) => panic!("{verb} {extra}: taken: {keys:?}"),
            }
        }
    }
    // Only restore, browse and rebase take them.
    for other in ["publish", "settle"] {
        let words: Vec<String> = format!(
            "{other} --volume /v --run /r --device /dev/ublkb0 --pool tank --dir /d --plain"
        )
        .split_whitespace()
        .map(str::to_string)
        .collect();
        let e = parse(&words, false).expect_err("refused");
        assert!(e.to_string().contains("takes no option --plain"), "{e}");
    }
    // The words: a child's, and a person's.
    let keys = Keys {
        source: Some(KeySource::Env("PW".into())),
        slot: Some(2),
        lock_dir: Some("/k/l".into()),
        lock_wait_s: Some(30),
        ..Keys::default()
    };
    assert_eq!(
        keys.child_words(),
        [
            "--passphrase-stdin",
            "--slot",
            "2",
            "--kdf-lock-dir",
            "/k/l",
            "--kdf-lock-wait-s",
            "30"
        ]
    );
    assert_eq!(
        keys.agent_words(),
        [
            "--passphrase-env",
            "PW",
            "--slot",
            "2",
            "--kdf-lock-dir",
            "/k/l",
            "--kdf-lock-wait-s",
            "30"
        ]
    );
    let plain = Keys {
        plain: true,
        ..Keys::default()
    };
    assert!(plain.child_words().is_empty());
    assert_eq!(plain.agent_words(), ["--plain"]);
    assert!(Keys::default().agent_words().is_empty());
    // Nothing of a passphrase in what `Debug` shows of what is handed on.
    let keyed = Keyed::given(&["--passphrase-stdin"], b"d-t10 secret", Some("PW"));
    assert!(!format!("{keyed:?}").contains("d-t10 secret"));
    assert_eq!(keyed.stdin(), b"d-t10 secret");
}

mod plants {
    use super::*;

    /// P16 `env-to-child` (the daemon plan's §5.2): the environment
    /// source's variable left in each child's environment, which so holds
    /// the passphrase. D-T10 catches it at the first child.
    #[test]
    fn p16_env_to_child_is_caught_by_d_t10() {
        let _runs = crate::host::runs();
        let _planted = plant::plant(plant::Plant::EnvToChild);
        assert_eq!(
            check_d_t10(),
            Err("clone: its environment holds the variable SKYZFS_AGENT_D_T10_ONE".into())
        );
    }

    /// P17 `env-to-other-child` (the review of #363): the variable
    /// withheld from the `skyzfsd` children only, as first built. D-T10's
    /// look at the other children catches it at `zpool`.
    #[test]
    fn p17_env_to_other_child_is_caught_by_d_t10() {
        let _runs = crate::host::runs();
        let _planted = plant::plant(plant::Plant::EnvToOtherChild);
        assert_eq!(
            check_d_t10(),
            Err("zpool: its environment holds the variable SKYZFS_AGENT_D_T10_FOUR".into())
        );
    }
}
