//! What the agent's adapters ask of the machine ([`Host`]): run a
//! program with a time limit, read a file, and stat a path. The adapter
//! to `zfs` and `zpool` ([`crate::zfs::cli`]) runs on it, so that its
//! tests run on recorded output with no pool; [`System`] is the
//! program's.
//!
//! # A program that does not end
//!
//! A command on a suspended pool may never return, and cannot be killed
//! while it waits in the kernel (CLAUDE.md, "A command on a suspended
//! pool"). So [`System::run`] never waits for a child without a limit:
//! past it, the child's process group (the child leads one of its own,
//! so that what it started goes too) is sent `SIGKILL`, the child is
//! left to a thread that reaps it whenever it ends, and its output is
//! left to the threads that read it; the call returns `TimedOut` at once.
//! The same is done when the look at the child fails. Such a child holds
//! a process slot and three threads until it ends (the reaper and the
//! two readers), four while its standard input is not all written.
//! `timeout(1)` would not do: it waits for its child.
//!
//! Two cases are not killed (NL-F2 of #147's review). A child that has
//! ended while a process it started still holds its output: the ends
//! are waited for within the limit and the call returns `TimedOut`, but
//! that process is neither killed nor counted, since the group's leader
//! has been reaped and its id is not ours to signal any more. And a
//! process that leaves the group (`setsid`) escapes the kill in either
//! case; only a cgroup would hold it. `zfs` and `zpool` start no helper
//! that outlives them.
//!
//! Children left so are counted while they run. At [`STUCK_MAX`] of
//! them, [`System::run`] refuses to start another with the error
//! [`STUCK`] (kind `WouldBlock`), so that a pool that holds every
//! command does not take a slot and threads per call without end; the
//! agent reports it as a failed call, and a later run tries again (the
//! lead's L3 on #147). The cap is small and fixed: the agent runs one
//! command at a time, so four held means the pool is not answering.
//! The count is of this process only, and is kept nowhere else (the
//! lead's ruling: no count across processes). `skyzfs-agent run` is one
//! process for all its rounds, so it holds the count across them, and a
//! round neither starts it again nor gives it back (the test
//! `run_holds_the_count_of_children_left_running_across_its_rounds`).
//! `publish` or `settle` run by a timer is a new process each time, and
//! each starts at 0, while the children an earlier one left may still
//! run (NL-D1 of #147's review). The step's count ([`stuck_step`]) is
//! held the same way.
//!
//! The step on a lost volume runs its commands with [`Host::run_step`]
//! or [`Host::run_step_until`], whose children left running are counted
//! apart ([`stuck_step`], at
//! most [`STUCK_MAX`] too): destroys of retention, or any other command,
//! held in the kernel by a pool that no longer answers do not keep the
//! step from its `zpool reopen` (the lead's ruling on M2 of #179's
//! review). Only the step's own commands left running hold it back.
//!
//! [`Host::run_step_until`] runs such a command and gives it up before
//! its limit where the caller's `stop` says so, the child left running as
//! at the limit: the step's `zpool reopen` is given up once the pool
//! reads SUSPENDED, so that the volume's report does not wait for a
//! reopen that the suspended pool holds (the lead's follow-up to M2.7c:
//! on Ubuntu 24.04 the reopen hung in 2 of 4 runs, and the report came
//! about 10.6 s after the note, its limit and a look).

use std::ffi::OsStr;
use std::io::{self, Read, Write};
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// The most children left running past their limit before
/// [`System::run`] refuses to start another ([module docs](self)).
pub const STUCK_MAX: usize = 4;

/// The words of the error [`System::run`] gives at [`STUCK_MAX`].
pub const STUCK: &str = "commands that did not end are still running";

/// The children left running past their limit ([module docs](self)).
/// Tests outside this module hold it with [`runs`] and change it.
pub(crate) static STUCK_NOW: AtomicUsize = AtomicUsize::new(0);

/// The children of [`Host::run_step`] left running past their limit
/// ([module docs](self)).
static STEP_STUCK_NOW: AtomicUsize = AtomicUsize::new(0);

/// The environment variables withheld from every child this process
/// starts: an environment passphrase source's ([`withhold`]).
static WITHHELD: std::sync::Mutex<Vec<std::ffi::OsString>> = std::sync::Mutex::new(Vec::new());

/// Withhold the environment variable `name` from every child this
/// process starts from now on, whatever the command (every run of
/// [`System`], [`without_withheld`]): an environment passphrase
/// source's, whose value is the passphrase (the daemon plan's §1.9:
/// "every child is spawned with `env_remove` of an env source's
/// name"; the review of #363). The agent's own `/proc/<pid>/environ` keeps it.
pub fn withhold(name: &OsStr) {
    let mut names = WITHHELD
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if !names.iter().any(|n| n == name) {
        names.push(name.to_os_string());
    }
}

/// `command` with every variable [`withhold`] named removed from its
/// environment.
pub fn without_withheld(command: &mut Command) -> &mut Command {
    use crate::keys::plant::{planted, Plant};
    if planted(Plant::EnvToChild) || planted(Plant::EnvToOtherChild) {
        return command;
    }
    let names = WITHHELD
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    for name in names.iter() {
        command.env_remove(name);
    }
    command
}

/// The children left running past their limit, now: those of
/// [`Host::run`].
pub fn stuck() -> usize {
    STUCK_NOW.load(Ordering::SeqCst)
}

/// The children of [`Host::run_step`] left running past their limit,
/// now.
pub fn stuck_step() -> usize {
    STEP_STUCK_NOW.load(Ordering::SeqCst)
}

/// Held by every test that runs a program through [`System`] or changes
/// the counts of children left running, as they are the process's own.
#[cfg(test)]
static RUNS: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// [`RUNS`], taken.
#[cfg(test)]
pub(crate) fn runs() -> std::sync::MutexGuard<'static, ()> {
    RUNS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The most of a program's standard output, or of its standard error,
/// that is read: more is an error.
pub const OUTPUT_MAX: usize = 64 << 20;

/// What a program gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    /// Its exit code; `None` where a signal ended it.
    pub code: Option<i32>,
    /// Its standard output.
    pub stdout: Vec<u8>,
    /// Its standard error.
    pub stderr: Vec<u8>,
}

/// What a path names, as [`Host::stat`] reads it (links followed).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Node {
    /// A block device, with its device number (`st_rdev`).
    Block(u64),
    /// A regular file.
    File,
    /// Anything else.
    Other,
}

/// What the adapters ask of the machine ([module docs](self)).
pub trait Host {
    /// Run `program` with `args`, `stdin` on its standard input, in the
    /// locale `C`, and wait at most `limit` for it to end and close its
    /// output. Past the limit: `TimedOut`, the child killed and not
    /// waited for.
    fn run(
        &mut self,
        program: &str,
        args: &[&str],
        stdin: &[u8],
        limit: Duration,
    ) -> io::Result<Output>;
    /// As [`Host::run`], for a child that takes the volume's key
    /// ([`crate::keys`]): `stdin` the passphrase piped to it, or nothing,
    /// and `withheld`, an environment source's variable, removed from its
    /// environment. The default, for the tests' hosts that start no
    /// process, is [`Host::run`].
    fn run_keyed(
        &mut self,
        program: &str,
        args: &[&str],
        stdin: &[u8],
        withheld: Option<&OsStr>,
        limit: Duration,
    ) -> io::Result<Output> {
        let _ = withheld;
        self.run(program, args, stdin, limit)
    }
    /// As [`Host::run`], for a command of the step on a lost volume: its
    /// children left running are counted apart from those of
    /// [`Host::run`] ([module docs](self)).
    fn run_step(
        &mut self,
        program: &str,
        args: &[&str],
        stdin: &[u8],
        limit: Duration,
    ) -> io::Result<Output> {
        self.run(program, args, stdin, limit)
    }
    /// As [`Host::run_step`], and given up before its end where `stop`
    /// answers `true`. `stop` is asked, with the host so that it can
    /// read a file, as soon as the child has begun and then about every
    /// [`STOP_EVERY`] while it runs, until it says yes; it is asked
    /// before the limit is checked, so its own time is not bounded by
    /// the limit and it must be quick. Once it has said yes, the child is
    /// waited for [`STOP_GRACE`] more (but not past the limit): one that
    /// ends meanwhile gives its output as if no stop had been asked.
    /// Given up: `Ok(None)`, the child killed and not waited for, and
    /// counted with the step's children left running, as at the limit
    /// ([module docs](self)).
    fn run_step_until(
        &mut self,
        program: &str,
        args: &[&str],
        stdin: &[u8],
        limit: Duration,
        stop: &mut dyn FnMut(&mut Self) -> bool,
    ) -> io::Result<Option<Output>>
    where
        Self: Sized;
    /// The bytes of the file at `path`.
    fn read(&mut self, path: &Path) -> io::Result<Vec<u8>>;
    /// What `path` names.
    fn stat(&mut self, path: &Path) -> io::Result<Node>;
}

/// The machine the program runs on.
#[derive(Debug, Clone, Copy, Default)]
pub struct System;

/// The longest pause between two looks at a child that has not ended.
const POLL_MAX: Duration = Duration::from_millis(20);

/// How often [`Host::run_step_until`] asks its `stop` while the child
/// runs.
pub const STOP_EVERY: Duration = Duration::from_millis(100);

/// How long [`Host::run_step_until`] still waits for its child once
/// `stop` has said yes, before it gives the child up. On Ubuntu 24.04 a
/// `zpool reopen` that ends by itself returned about 55 ms after the
/// pool suspended (the agent rig's f and fz courses), while one that
/// hangs had not returned 9 s later: a child that ends within the grace
/// is reported as it ended, and not as given up (the lead's decision on
/// F1 of #204's review). The design is silent on the figure; 250 ms is
/// the review's, several times the window seen, and moves the report
/// of a hung reopen by no more than that.
pub const STOP_GRACE: Duration = Duration::from_millis(250);

impl Host for System {
    fn run(
        &mut self,
        program: &str,
        args: &[&str],
        stdin: &[u8],
        limit: Duration,
    ) -> io::Result<Output> {
        run_counted(&STUCK_NOW, program, args, stdin, None, limit, &mut || false)
            .and_then(ran_to_its_end)
    }

    fn run_keyed(
        &mut self,
        program: &str,
        args: &[&str],
        stdin: &[u8],
        withheld: Option<&OsStr>,
        limit: Duration,
    ) -> io::Result<Output> {
        run_counted(
            &STUCK_NOW,
            program,
            args,
            stdin,
            withheld,
            limit,
            &mut || false,
        )
        .and_then(ran_to_its_end)
    }

    fn run_step(
        &mut self,
        program: &str,
        args: &[&str],
        stdin: &[u8],
        limit: Duration,
    ) -> io::Result<Output> {
        run_counted(
            &STEP_STUCK_NOW,
            program,
            args,
            stdin,
            None,
            limit,
            &mut || false,
        )
        .and_then(ran_to_its_end)
    }

    fn run_step_until(
        &mut self,
        program: &str,
        args: &[&str],
        stdin: &[u8],
        limit: Duration,
        stop: &mut dyn FnMut(&mut Self) -> bool,
    ) -> io::Result<Option<Output>> {
        run_counted(
            &STEP_STUCK_NOW,
            program,
            args,
            stdin,
            None,
            limit,
            &mut || stop(self),
        )
    }

    fn read(&mut self, path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    fn stat(&mut self, path: &Path) -> io::Result<Node> {
        use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _};
        let meta = std::fs::metadata(path)?;
        let kind = meta.file_type();
        Ok(if kind.is_block_device() {
            Node::Block(meta.rdev())
        } else if kind.is_file() {
            Node::File
        } else {
            Node::Other
        })
    }
}

/// The output of a run that no `stop` could give up.
fn ran_to_its_end(output: Option<Output>) -> io::Result<Output> {
    output.ok_or_else(|| io::Error::other("given up with no stop to give it up"))
}

/// [`System::run`], its children left running counted in `stuck`, and
/// given up where `stop` says so, asked as soon as the child has begun
/// and then every [`STOP_EVERY`] while it runs: `Ok(None)` once
/// [`STOP_GRACE`] more has passed with the child still running, the
/// child left running as at the limit. Every variable [`withhold`]
/// named, and `withheld` where given ([`Host::run_keyed`]), is removed
/// from the child's environment.
fn run_counted(
    stuck: &'static AtomicUsize,
    program: &str,
    args: &[&str],
    stdin: &[u8],
    withheld: Option<&OsStr>,
    limit: Duration,
    stop: &mut dyn FnMut() -> bool,
) -> io::Result<Option<Output>> {
    let until = Instant::now().checked_add(limit).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("a limit of {} s is too long", limit.as_secs_f64()),
        )
    })?;
    let held = stuck.load(Ordering::SeqCst);
    if held >= STUCK_MAX {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            format!("{STUCK}: {held}, the most there may be"),
        ));
    }
    let mut command = Command::new(program);
    without_withheld(&mut command);
    if let Some(name) = withheld {
        command.env_remove(name);
    }
    let mut child = command
        .args(args)
        .env("LC_ALL", "C")
        .process_group(0)
        .stdin(if stdin.is_empty() {
            Stdio::null()
        } else {
            Stdio::piped()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // Each pipe on a thread of its own, so that a child that fills
    // one while the other is read does not stall, and so that a child
    // that never ends holds only its threads.
    if let Some(mut input) = child.stdin.take() {
        // The copy the thread writes is cleared when it is dropped: it
        // may be a passphrase (the daemon plan's §1.9).
        let bytes = zeroize::Zeroizing::new(stdin.to_vec());
        thread::spawn(move || {
            // A child that exits before reading all of it closes the
            // pipe; its exit code says what it made of it.
            let _ = input.write_all(&bytes);
        });
    }
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let mut pause = Duration::from_millis(1);
    let mut ask = Instant::now();
    // When the child is given up, once `stop` has said yes.
    let mut give_up: Option<Instant> = None;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(e) => {
                abandon(child, stuck);
                return Err(e);
            }
        }
        match give_up {
            Some(at) if Instant::now() >= at => {
                abandon(child, stuck);
                return Ok(None);
            }
            Some(_) => {}
            None if Instant::now() >= ask => {
                if stop() {
                    // Never past the limit: a yes that comes before the
                    // limit's tick still gives the step up by then.
                    let at = Instant::now().checked_add(STOP_GRACE).unwrap_or(until);
                    give_up = Some(at.min(until));
                } else {
                    ask = Instant::now().checked_add(STOP_EVERY).unwrap_or(until);
                }
            }
            None => {}
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            abandon(child, stuck);
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!(
                    "`{program}` did not end within {} s: killed, and not waited for",
                    limit.as_secs_f64()
                ),
            ));
        }
        thread::sleep(pause.min(left));
        pause = (pause * 2).min(POLL_MAX);
    };
    // A child that has ended may have left its pipes to a child of
    // its own: their ends are waited for within the limit too.
    let take = |pipe: mpsc::Receiver<io::Result<Vec<u8>>>, which: &str| {
        let left = until.saturating_duration_since(Instant::now());
        match pipe.recv_timeout(left.max(Duration::from_millis(1))) {
            Ok(read) => read,
            Err(_) => Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("`{program}` ended and its {which} stayed open past the limit"),
            )),
        }
    };
    let stdout = take(stdout, "standard output")?;
    let stderr = take(stderr, "standard error")?;
    Ok(Some(Output {
        code: status.code(),
        stdout,
        stderr,
    }))
}

/// Read `pipe` to its end on a thread, at most [`OUTPUT_MAX`] bytes.
fn drain(pipe: Option<impl Read + Send + 'static>) -> mpsc::Receiver<io::Result<Vec<u8>>> {
    let (send, receive) = mpsc::channel();
    match pipe {
        None => {
            let _ = send.send(Ok(Vec::new()));
        }
        Some(pipe) => {
            thread::spawn(move || {
                let mut bytes = Vec::new();
                let max = u64::try_from(OUTPUT_MAX).unwrap_or(u64::MAX);
                let read = pipe.take(max + 1).read_to_end(&mut bytes).and_then(|_| {
                    if bytes.len() > OUTPUT_MAX {
                        Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!("more than {OUTPUT_MAX} bytes of output"),
                        ))
                    } else {
                        Ok(bytes)
                    }
                });
                let _ = send.send(read);
            });
        }
    }
    receive
}

/// Kill `child`'s process group and leave the child to a thread that
/// reaps it when it ends, which a child in the kernel's wait may never
/// do; it is counted in `stuck` until then ([module docs](self)).
fn abandon(mut child: Child, stuck: &'static AtomicUsize) {
    let group = i32::try_from(child.id())
        .ok()
        .and_then(rustix::process::Pid::from_raw);
    if let Some(group) = group {
        let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
    }
    // The child itself, should the group's kill have failed.
    let _ = child.kill();
    stuck.fetch_add(1, Ordering::SeqCst);
    let reaper = thread::Builder::new().spawn(move || {
        let _ = child.wait();
        stuck.fetch_sub(1, Ordering::SeqCst);
    });
    if reaper.is_err() {
        // No thread to reap it: it stays counted, as it may never end.
    }
}

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod tests;
