//! `skyzfs-agent`: the SkyZFS node agent's program (M2.6c-3). It builds
//! the agent's adapters on the machine and hands the rest to
//! [`skyzfs_agent::program`], which holds its command line, its output
//! and its exit codes (see its docs).

#![forbid(unsafe_code)]

use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use skyzfs_agent::daemon::DaemonSocket;
use skyzfs_agent::engine::{Agent, Points, SystemClock};
use skyzfs_agent::host::System;
use skyzfs_agent::program::{self, exit, Command, Hooks, Run, Task, USAGE};
use skyzfs_agent::record::{self, OpenError, Store};
use skyzfs_agent::zfs::cli::{Limits, ZfsCli};

fn main() {
    std::process::exit(run());
}

fn run() -> i32 {
    let mut args = Vec::new();
    for arg in std::env::args_os().skip(1) {
        match arg.into_string() {
            Ok(arg) => args.push(arg),
            Err(arg) => {
                eprintln!("skyzfs-agent: {arg:?} is not UTF-8\n{USAGE}");
                return exit::USAGE;
            }
        }
    }
    let command = match program::parse(&args, cfg!(feature = "test-hooks")) {
        Ok(command) => command,
        Err(why) => {
            eprintln!("skyzfs-agent: {why}\n{USAGE}");
            return exit::USAGE;
        }
    };
    // Not dumpable first where a passphrase source is given (the daemon
    // plan's §1.5): the agent may hold one read from its standard input
    // or its environment, to pipe to the skyzfsd it runs.
    let keyed = match &command {
        Command::Restore(r) | Command::Browse(r) => r.keys.source.is_some(),
        Command::Rebase(asked) => asked.keys.source.is_some(),
        _ => false,
    };
    if keyed {
        if let Err(e) = skyzfs_keys::not_dumpable() {
            // 2, as skyzfs-nodeb's (the review of #363).
            eprintln!("skyzfs-agent: the process could not be made not dumpable: {e}");
            return exit::USAGE;
        }
    }
    match command {
        Command::Help => {
            print_out(&format!("{USAGE}\n"));
            exit::PUBLISHED
        }
        Command::Record { dir } => dump(&dir),
        Command::Forget { dir, name } => {
            program::forget(&dir, &name, &mut io::stdout(), &mut io::stderr())
        }
        Command::Publish(run) => settle(&run, &Task::Publish),
        Command::Settle(run) => settle(&run, &Task::Settle),
        Command::Recover { run, name, choice } => settle(&run, &Task::Recover(name, choice)),
        Command::Run {
            run,
            every,
            kept,
            metrics,
        } => scheduled(&run, every, kept, metrics.as_ref()),
        Command::Zpool(asked) => zpool(&asked),
        Command::Restore(r) => restore(true, &r),
        Command::Browse(r) => restore(false, &r),
        Command::Rebase(asked) => rebase(&asked),
    }
}

/// `rebase` (M3.8 Q8): the pool's check, then `skyzfsd rebase`
/// ([`program::rebase`]).
fn rebase(asked: &program::rebase::Rebase) -> i32 {
    let mut zfs = ZfsCli::new(System, Limits::default());
    program::rebase::rebase(
        asked,
        || program::volume_in(&asked.volume),
        |dir: &Path| Store::open(dir),
        &mut zfs,
        &mut System,
        &mut io::stdout(),
        &mut io::stderr(),
    )
}

/// `restore` (`restore` true) or `browse`: each line of its output on
/// standard output as it is made.
fn restore(restore: bool, r: &skyzfs_agent::restore::command::Restore) -> i32 {
    let out = Box::new(|line: &str| print_out(&format!("{line}\n")));
    skyzfs_agent::restore::command::execute(restore, r, System, out, &mut io::stderr(), die())
}

/// The test hook `--kill-at`'s kill: the line on standard error, then
/// `SIGKILL` to the agent itself.
#[cfg(feature = "test-hooks")]
fn die() -> Option<skyzfs_agent::restore::system::Die> {
    Some(Box::new(|line: &str| {
        let mut err = io::stderr().lock();
        let _ = err.write_all(line.as_bytes());
        let _ = err.flush();
        let me = rustix::process::getpid();
        let _ = rustix::process::kill_process(me, rustix::process::Signal::KILL);
        std::process::abort();
    }))
}

/// A build without the test hooks kills nothing ([`program::parse`]
/// refuses `--kill-at`).
#[cfg(not(feature = "test-hooks"))]
fn die() -> Option<skyzfs_agent::restore::system::Die> {
    None
}

/// Write `text` to standard output. A pipe closed by its reader (`|
/// head -1`) is not an error of the agent's: what it printed is lost to
/// none who reads (S4 of #149's review).
fn print_out(text: &str) {
    let mut out = io::stdout().lock();
    let _ = out.write_all(text.as_bytes());
    let _ = out.flush();
}

/// `skyzfs-agent record`: `absent` for a directory with no record, an
/// error for a path that is not a directory (S2 of #149's review: a
/// mistyped `--dir` does not read as "no record").
fn dump(dir: &Path) -> i32 {
    match std::fs::metadata(dir) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            eprintln!("skyzfs-agent: {}: not a directory", dir.display());
            return exit::ERROR;
        }
        Err(e) => {
            eprintln!("skyzfs-agent: {}: {e}", dir.display());
            return exit::ERROR;
        }
    }
    match record::peek(dir) {
        Ok(loaded) => match program::dump(&loaded) {
            Ok(text) => {
                print_out(&text);
                exit::PUBLISHED
            }
            Err(why) => {
                eprintln!("skyzfs-agent: {}: {why}", dir.display());
                exit::RECORD
            }
        },
        Err(e) => {
            eprintln!("skyzfs-agent: {}: {e}", dir.display());
            exit::ERROR
        }
    }
}

/// The agent on the machine's adapters ([`program::wired`]), with the
/// test hooks' points; the exit code where it cannot be made.
type MachineAgent = Agent<ZfsCli<System>, DaemonSocket<System>, Store, SystemClock>;

fn agent(run: &Run) -> Result<MachineAgent, i32> {
    let volume = program::volume_of(run).map_err(|why| {
        eprintln!("skyzfs-agent: {why}");
        exit::ERROR
    })?;
    // The daemon's channel, in the volume's own directory under the run
    // directory, named as the daemon names it.
    let socket = skyzfs_control::socket_path(&run.run, &run.volume).map_err(|e| {
        eprintln!("skyzfs-agent: {}: {e}", run.volume.display());
        exit::ERROR
    })?;
    let store = Store::open(&run.dir).map_err(|e| {
        eprintln!("skyzfs-agent: {e}");
        match e {
            OpenError::Held(_) => exit::HELD,
            OpenError::Io(_) => exit::ERROR,
        }
    })?;
    let zfs = ZfsCli::new(System, Limits::default());
    let daemon = DaemonSocket::new(
        socket,
        run.device.clone(),
        skyzfs_control::ASK_LIMIT,
        System,
    );
    let parts = (zfs, daemon, store, SystemClock::default());
    let mut agent = program::wired(
        run,
        volume,
        parts,
        Box::new(io::stdout()),
        Box::new(io::stderr()),
    )
    .map_err(|e| {
        eprintln!("skyzfs-agent: {e}");
        program::exit_of_error(&e)
    })?;
    match points(&run.hooks) {
        Ok(Some(points)) => agent = agent.with_points(points),
        Ok(None) => {}
        Err(e) => {
            eprintln!("skyzfs-agent: --trace-points: {e}");
            return Err(exit::ERROR);
        }
    }
    Ok(agent)
}

/// `publish`, `settle` and `recover`.
fn settle(run: &Run, task: &Task) -> i32 {
    match agent(run) {
        Ok(mut agent) => {
            let (mut out, mut err) = (io::stdout(), io::stderr());
            program::execute(&mut agent, task, run.limit, &mut out, &mut err)
        }
        Err(code) => code,
    }
}

/// `run`: until `SIGTERM` or `SIGINT`, which it takes between two rounds
/// of the engine ([`program::schedule`]). A second one ends it at once,
/// with exit 1, as a kill would: the agent is made to be killed anywhere.
fn scheduled(
    run: &Run,
    every: std::time::Duration,
    kept: program::Kept,
    metrics: Option<&skyzfs_control::metrics::At>,
) -> i32 {
    let told = Arc::new(AtomicBool::new(false));
    for signal in [signal_hook::consts::SIGTERM, signal_hook::consts::SIGINT] {
        // The order is signal-hook's own for "a second one ends it": the
        // conditional exit first, so that the first signal finds the
        // flag unset and only sets it.
        let registered = signal_hook::flag::register_conditional_shutdown(
            signal,
            exit::ERROR,
            Arc::clone(&told),
        )
        .and_then(|_| signal_hook::flag::register(signal, Arc::clone(&told)));
        if let Err(e) = registered {
            eprintln!("skyzfs-agent: the signal {signal}: {e}");
            return exit::ERROR;
        }
    }
    match agent(run) {
        Ok(mut agent) => {
            // After the agent's start, which makes its directory and holds
            // it: a second agent on the same directory exits 8 before it
            // could take the first one's socket.
            let figures = Arc::new(Mutex::new(skyzfs_agent::metrics::Figures::default()));
            let _endpoint = match metrics.map(|at| endpoint(run, at, Arc::clone(&figures))) {
                Some(Ok(responder)) => Some(responder),
                Some(Err(code)) => return code,
                None => None,
            };
            let watch = watch_holds(run, Arc::clone(&told));
            let (mut out, mut err) = (io::stdout(), io::stderr());
            let mut go = || !told.load(Ordering::SeqCst);
            let mut post = |now: &skyzfs_agent::metrics::Figures| {
                *figures.lock().unwrap_or_else(|p| p.into_inner()) = *now;
            };
            let code = program::schedule_with(
                &mut agent, every, kept, &mut go, &mut out, &mut err, &mut post,
            );
            told.store(true, Ordering::SeqCst);
            if let Some(watch) = watch {
                let _ = watch.join();
            }
            code
        }
        Err(code) => code,
    }
}

/// `run`'s metrics endpoint (M4.1 part B; [`skyzfs_agent::metrics`]):
/// bound at `at`, the socket's default place `DIR/metrics`, answering
/// with the figures last handed over. One that cannot listen ends `run`
/// at its start with exit 1.
fn endpoint(
    run: &Run,
    at: &skyzfs_control::metrics::At,
    figures: Arc<Mutex<skyzfs_agent::metrics::Figures>>,
) -> Result<skyzfs_control::metrics::Responder, i32> {
    let listen = at.listen(|| run.dir.join(skyzfs_control::metrics::SOCKET));
    let bound = skyzfs_control::metrics::bind(&listen).map_err(|e| {
        eprintln!("skyzfs-agent: the metrics endpoint {listen:?}: {e}");
        exit::ERROR
    })?;
    let volume = std::fs::canonicalize(&run.volume)
        .unwrap_or_else(|_| run.volume.clone())
        .display()
        .to_string();
    let render = Box::new(move || {
        let now = *figures.lock().unwrap_or_else(|p| p.into_inner());
        Some(skyzfs_agent::metrics::exposition(&now, &volume))
    });
    bound.answer("agent-metrics", render).map_err(|e| {
        eprintln!("skyzfs-agent: the metrics endpoint's thread: {e}");
        exit::ERROR
    })
}

/// `run`'s watch on the volume's holds (M3.8, step 6; the library's
/// `hold`, "The reports"): on a thread of its own, since the engine's
/// may wait in a ZFS command that the hold holds, the daemon's status
/// read about once a second ([`program::held_report`]) until `told`.
/// `None` where the volume's run directory cannot be named (the agent's
/// own start then fails on it too).
fn watch_holds(run: &Run, told: Arc<AtomicBool>) -> Option<std::thread::JoinHandle<()>> {
    let socket = skyzfs_control::socket_path(&run.run, &run.volume).ok()?;
    let mut daemon = DaemonSocket::new(
        socket,
        run.device.clone(),
        skyzfs_control::ASK_LIMIT,
        System,
    );
    let pool = run.pool.clone();
    std::thread::Builder::new()
        .name("holds".into())
        .spawn(move || {
            let mut reports = program::Reports::default();
            while !told.load(Ordering::SeqCst) {
                let shown = skyzfs_agent::engine::Daemon::status(&mut daemon);
                if let Some(line) = program::held_report(&pool, shown, &mut reports) {
                    let mut err = io::stderr().lock();
                    let _ = err.write_all(line.as_bytes());
                    let _ = err.flush();
                }
                std::thread::sleep(program::WAKE * 4);
            }
        })
        .ok()
}

/// `zpool`: the person's barred command, unless the volume's daemon
/// holds a write ([`program::zpool`]).
fn zpool(asked: &program::Zpool) -> i32 {
    let socket = match skyzfs_control::socket_path(&asked.run, &asked.volume) {
        Ok(socket) => socket,
        Err(e) => {
            eprintln!("skyzfs-agent: {}: {e}", asked.volume.display());
            return exit::ERROR;
        }
    };
    // The command asks the channel and reads the status, and reads no
    // device.
    let mut daemon = DaemonSocket::new(
        socket,
        std::path::PathBuf::new(),
        skyzfs_control::ASK_LIMIT,
        System,
    );
    let mut zfs = ZfsCli::new(System, Limits::default());
    program::zpool(&mut zfs, &mut daemon, asked, &mut io::stderr())
}

/// The test hooks' points ([`program::points`]).
#[cfg(feature = "test-hooks")]
fn points(hooks: &Hooks) -> io::Result<Option<Points>> {
    let trace: Option<Box<dyn Write>> = match &hooks.trace_points {
        Some(path) => Some(Box::new(
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)?,
        )),
        None => None,
    };
    let now_ns = || {
        let t = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
        u64::try_from(t.tv_sec)
            .unwrap_or(0)
            .saturating_mul(1_000_000_000)
            .saturating_add(u64::try_from(t.tv_nsec).unwrap_or(0))
    };
    let die = |line: &str| {
        let mut err = io::stderr().lock();
        let _ = err.write_all(line.as_bytes());
        let _ = err.flush();
        let me = rustix::process::getpid();
        let _ = rustix::process::kill_process(me, rustix::process::Signal::KILL);
        // The signal is delivered before the call returns; should it not
        // be, the agent still goes no further.
        std::process::abort();
    };
    Ok(program::points(
        hooks.kill_at,
        trace,
        now_ns,
        die,
        Box::new(io::stderr()),
    ))
}

/// A build without the test hooks has none: [`program::parse`] refuses
/// them.
#[cfg(not(feature = "test-hooks"))]
fn points(_: &Hooks) -> io::Result<Option<Points>> {
    Ok(None)
}
