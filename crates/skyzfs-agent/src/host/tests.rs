use std::io;
use std::time::{Duration, Instant};

use super::*;

const LIMIT: Duration = Duration::from_secs(10);

fn sh(script: &str, stdin: &[u8], limit: Duration) -> io::Result<Output> {
    let _runs = runs();
    System.run("sh", &["-c", script], stdin, limit)
}

/// Whether process `pid` has ended: gone, or a zombie that nobody here
/// reaps (the container's first process may not).
fn ended(pid: &str) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Err(_) => true,
        Ok(stat) => stat
            .rsplit_once(") ")
            .is_some_and(|(_, rest)| rest.starts_with('Z')),
    }
}

/// Wait up to five seconds for `done`.
fn soon(mut done: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    done()
}

/// A program's exit code and both its outputs come back, and it runs in
/// the locale `C`. Mutants: the outputs swapped, the code lost, the
/// locale not set.
#[test]
fn a_program_gives_its_code_and_both_outputs_in_the_c_locale() {
    let out = sh("echo out; echo err >&2; echo $LC_ALL; exit 3", &[], LIMIT).expect("ran");
    assert_eq!(out.code, Some(3));
    assert_eq!(out.stdout, b"out\nC\n");
    assert_eq!(out.stderr, b"err\n");
}

/// Its standard input is what was given, and a program given none
/// reads an end at once. Mutant: the input not written.
#[test]
fn a_program_reads_what_it_is_given() {
    let _runs = runs();
    let out = System.run("cat", &[], b"a manifest", LIMIT).expect("ran");
    assert_eq!((out.code, out.stdout), (Some(0), b"a manifest".to_vec()));
    let out = System.run("cat", &[], &[], LIMIT).expect("ran");
    assert_eq!((out.code, out.stdout), (Some(0), Vec::new()));
}

/// A program that does not end is killed at the limit, and the call
/// returns at once: its output is not waited for, even where a child of
/// its own holds it open (as a program stuck on a suspended pool would
/// hold everything). Mutants: no limit; the child, or its output,
/// waited for after the kill.
#[test]
fn a_program_past_its_limit_is_killed_and_not_waited_for() {
    let limit = Duration::from_millis(300);
    // The lock first, so that the bound counts the call and not the
    // wait for other tests (B2 of #204's next look).
    let _runs = runs();
    let began = Instant::now();
    let e = System
        .run("sh", &["-c", "sleep 30 & exec sleep 30"], &[], limit)
        .expect_err("past its limit");
    let took = began.elapsed();
    assert_eq!(e.kind(), io::ErrorKind::TimedOut, "{e}");
    assert!(e.to_string().contains("killed"), "{e}");
    assert!(
        took >= limit && took < limit + Duration::from_secs(1),
        "{took:?}"
    );
}

/// A program killed at its limit is killed with its process group, what
/// it started included, and is reaped: both are gone soon after, and it
/// is no longer counted as left running. Mutants: the child alone
/// killed, the group not its own, no reaper, the count not taken down.
#[test]
fn a_program_past_its_limit_goes_with_what_it_started() {
    let dir = tempfile::tempdir().expect("a directory");
    let pids = dir.path().join("pids");
    let script = format!("sleep 30 & echo $$ $! > {}; exec sleep 30", pids.display());
    let _runs = runs();
    let before = stuck();
    let e = System
        .run("sh", &["-c", &script], &[], Duration::from_millis(300))
        .expect_err("past its limit");
    assert_eq!(e.kind(), io::ErrorKind::TimedOut, "{e}");
    let pids = std::fs::read_to_string(&pids).expect("the pids");
    let pids: Vec<&str> = pids.split_whitespace().collect();
    assert_eq!(pids.len(), 2, "{pids:?}");
    for pid in &pids {
        assert!(soon(|| ended(pid)), "{pid} still runs");
    }
    // At most as many as before, not as many: a child of the test before
    // this one (killed at its limit) can still be counted when this one
    // begins, and is reaped while it runs.
    assert!(
        soon(|| stuck() <= before),
        "{} left counted, {before} before",
        stuck()
    );
}

/// At [`STUCK_MAX`] children left running, a call is refused with the
/// error [`STUCK`] and starts nothing; below it, calls run. A limit too
/// long to add to the clock is refused, not a panic. Mutants: no cap,
/// the cap off by one, an overflowing limit.
#[test]
fn at_the_most_children_left_running_a_call_is_refused() {
    let _runs = runs();
    // The children of the other tests, killed, are reaped.
    assert!(soon(|| stuck() == 0), "{} left counted", stuck());
    STUCK_NOW.fetch_add(STUCK_MAX, Ordering::SeqCst);
    let refused = System.run("true", &[], &[], LIMIT);
    STUCK_NOW.fetch_sub(1, Ordering::SeqCst);
    let below = System.run("true", &[], &[], LIMIT);
    STUCK_NOW.fetch_sub(STUCK_MAX - 1, Ordering::SeqCst);
    let e = refused.expect_err("at the cap");
    assert_eq!(e.kind(), io::ErrorKind::WouldBlock, "{e}");
    assert!(e.to_string().contains(STUCK), "{e}");
    assert_eq!(below.expect("below the cap").code, Some(0));
    let e = System
        .run("true", &[], &[], Duration::MAX)
        .expect_err("too long");
    assert_eq!(e.kind(), io::ErrorKind::InvalidInput, "{e}");
}

/// The step's commands are counted apart (the lead's ruling on M2 of
/// #179's review): at [`STUCK_MAX`] other children left running, a
/// command of the step still runs; at [`STUCK_MAX`] of the step's, it is
/// refused while the others run. Mutants: one count for both, the
/// step's count not checked.
#[test]
fn the_step_s_commands_are_counted_apart() {
    let _runs = runs();
    assert!(soon(|| stuck() == 0 && stuck_step() == 0), "left counted");
    STUCK_NOW.fetch_add(STUCK_MAX, Ordering::SeqCst);
    let step = System.run_step("true", &[], &[], LIMIT);
    STUCK_NOW.fetch_sub(STUCK_MAX, Ordering::SeqCst);
    STEP_STUCK_NOW.fetch_add(STUCK_MAX, Ordering::SeqCst);
    let refused = System.run_step("true", &[], &[], LIMIT);
    let refused_until = System.run_step_until("true", &[], &[], LIMIT, &mut |_| false);
    let other = System.run("true", &[], &[], LIMIT);
    STEP_STUCK_NOW.fetch_sub(STUCK_MAX, Ordering::SeqCst);
    assert_eq!(step.expect("the step beside others held").code, Some(0));
    let e = refused.expect_err("at the step's cap");
    assert_eq!(e.kind(), io::ErrorKind::WouldBlock, "{e}");
    assert_eq!(other.expect("others beside the step's held").code, Some(0));
    // The same for [`Host::run_step_until`], which the step's reopen
    // uses (B1 of #204's review): it counts and is capped with the
    // step's, not with the others.
    let e = refused_until.expect_err("at the step's cap");
    assert_eq!(e.kind(), io::ErrorKind::WouldBlock, "{e}");
    STUCK_NOW.fetch_add(STUCK_MAX, Ordering::SeqCst);
    let beside = System.run_step_until("true", &[], &[], LIMIT, &mut |_| false);
    STUCK_NOW.fetch_sub(STUCK_MAX, Ordering::SeqCst);
    let beside = beside.expect("the step beside others held");
    assert_eq!(beside.map(|out| out.code), Some(Some(0)));
}

/// A step given up by its stop ends at once, and its child is left
/// running as at the limit: killed, not waited for, and counted with the
/// step's until it is reaped (the lead's follow-up to M2.7c: the lost
/// volume's report does not wait for a hung `zpool reopen`), once
/// [`STOP_GRACE`] has passed since the stop said yes. The child's pid
/// shows it killed (B1 of #204's review). Mutants: the stop not asked,
/// which waits for the child's 30 s; the child dropped and not killed;
/// no grace, or a grace of more than about 1.3 s (one of a second
/// passes, at about 1.2 s).
#[test]
fn a_step_given_up_by_its_stop_does_not_wait_for_its_child() {
    let dir = tempfile::tempdir().expect("a directory");
    let pid = dir.path().join("pid");
    let script = format!("echo $$ > {}; exec sleep 30", pid.display());
    let _runs = runs();
    assert!(soon(|| stuck_step() == 0), "left counted");
    let mut asked = 0;
    let began = Instant::now();
    let got = System.run_step_until(
        "sh",
        &["-c", &script],
        &[],
        Duration::from_secs(60),
        &mut |_| {
            asked += 1;
            asked == 3
        },
    );
    let took = began.elapsed();
    assert!(matches!(got, Ok(None)), "{got:?}");
    assert_eq!(asked, 3, "not asked again once it said yes");
    assert!(
        took >= 2 * STOP_EVERY + STOP_GRACE,
        "asked again before {STOP_EVERY:?}, or no grace: {took:?}"
    );
    // A figure, and not one made of the constants, so that a grace
    // grown past about 1.3 s fails here: about 200 ms of asks and 250 ms
    // of grace, with a second for a slow machine.
    assert!(took < Duration::from_millis(1500), "waited {took:?}");
    let pid = std::fs::read_to_string(&pid).expect("the pid");
    let pid = pid.trim();
    assert!(soon(|| ended(pid)), "{pid} still runs");
    assert!(
        soon(|| stuck_step() == 0),
        "the child is reaped once killed"
    );
}

/// A child that ends within [`STOP_GRACE`] of the stop's yes is
/// answered as it ended, with its output, and is neither killed nor
/// counted as left running (the lead's decision on F1 of #204's review:
/// on Ubuntu 24.04 a reopen that ended by itself returned about 55 ms
/// after the pool suspended). Mutant: no grace, which kills it and
/// answers `Ok(None)`.
#[test]
fn a_step_that_ends_within_the_grace_is_answered_as_it_ended() {
    let _runs = runs();
    assert!(soon(|| stuck_step() == 0), "left counted");
    let mut asked = 0;
    let got = System.run_step_until(
        "sh",
        &["-c", "sleep 0.1; echo done"],
        &[],
        LIMIT,
        &mut |_| {
            asked += 1;
            true
        },
    );
    let out = got.expect("ran").expect("not given up within the grace");
    assert_eq!((out.code, out.stdout), (Some(0), b"done\n".to_vec()));
    assert_eq!(asked, 1);
    assert_eq!(stuck_step(), 0, "not counted as left running");
}

/// A step whose stop never gives it up runs to its end and gives its
/// output, and the stop is asked while it runs. Mutant: the stop asked
/// only past the limit.
#[test]
fn a_step_its_stop_does_not_give_up_gives_its_output() {
    let _runs = runs();
    let mut asked = 0;
    let got = System.run_step_until(
        "sh",
        &["-c", "sleep 0.5; echo done"],
        &[],
        LIMIT,
        &mut |_| {
            asked += 1;
            false
        },
    );
    let output = got.expect("ran").expect("not given up");
    assert_eq!(
        (output.code, output.stdout.as_slice()),
        (Some(0), &b"done\n"[..])
    );
    assert!(asked >= 3, "asked {asked} times in 0.5 s");
}

/// A program that ends and leaves its output open to a child of its own
/// is not waited for past the limit either. Mutant: the output read
/// with no limit.
#[test]
fn an_output_held_open_past_the_end_is_waited_for_only_to_the_limit() {
    let limit = Duration::from_millis(300);
    // The lock first, as above.
    let _runs = runs();
    let began = Instant::now();
    let e = System
        .run("sh", &["-c", "sleep 30 &"], &[], limit)
        .expect_err("its output stays open");
    let took = began.elapsed();
    assert_eq!(e.kind(), io::ErrorKind::TimedOut, "{e}");
    assert!(e.to_string().contains("stayed open"), "{e}");
    assert!(took < limit + Duration::from_secs(1), "{took:?}");
}

/// More output than [`OUTPUT_MAX`] is an error, not held in memory.
/// Mutant: no bound.
#[test]
fn more_output_than_the_bound_is_an_error() {
    let script = format!("head -c {} /dev/zero", OUTPUT_MAX + 1);
    let e = sh(&script, &[], LIMIT).expect_err("too much");
    assert_eq!(e.kind(), io::ErrorKind::InvalidData, "{e}");
    let out = sh(&format!("head -c {OUTPUT_MAX} /dev/zero"), &[], LIMIT).expect("at the bound");
    assert_eq!(out.stdout.len(), OUTPUT_MAX);
}

/// A program that cannot be started is an error of the run.
#[test]
fn a_program_not_found_is_an_error() {
    let _runs = runs();
    let e = System
        .run("skyzfs-agent-no-such-program", &[], &[], LIMIT)
        .expect_err("not found");
    assert_eq!(e.kind(), io::ErrorKind::NotFound, "{e}");
}

/// `stat` tells a regular file from anything else, following links; a
/// block device is not here to stat (no such device in a container),
/// and is read on the rigs.
#[test]
fn stat_tells_a_file_from_anything_else() {
    let dir = tempfile::tempdir().expect("a directory");
    let file = dir.path().join("f");
    std::fs::write(&file, b"x").expect("written");
    let link = dir.path().join("l");
    std::os::unix::fs::symlink(&file, &link).expect("linked");
    assert_eq!(System.stat(&file).expect("read"), Node::File);
    assert_eq!(System.stat(&link).expect("read"), Node::File);
    assert_eq!(System.stat(dir.path()).expect("read"), Node::Other);
    assert_eq!(
        System.stat(Path::new("/dev/null")).expect("read"),
        Node::Other
    );
    let e = System.stat(&dir.path().join("none")).expect_err("none");
    assert_eq!(e.kind(), io::ErrorKind::NotFound);
}
