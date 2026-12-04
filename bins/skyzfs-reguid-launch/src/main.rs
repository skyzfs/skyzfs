//! `skyzfs-reguid-launch`: runs the offline GUID tool in the private
//! namespaces of design §5.4 ("The offline session can open the clone
//! and nothing else"): its own mount, PID, network and IPC namespaces,
//! under user and group ids of its own, with no capability.
//!
//! ```text
//! skyzfs-reguid-launch [--terminal] UID:GID TOOL MAJOR:MINOR CONFIG EXPECTED_POOL_GUID NEW_POOL_GUID NEW_NAME
//! ```
//!
//! UID:GID are the tool's ids: not 0, not nobody's (65534, or the ids
//! `/etc/passwd` and `/etc/group` name `nobody` and `nogroup`), not
//! 65535 or 4294967295 (-1 to the kernel), and no process may hold the
//! user id. TOOL is the static `skyzfs-reguid` (`contrib/skyzfs-reguid`),
//! CONFIG the configuration the agent wrote for it (one leaf, at
//! `/dev/clone`), MAJOR:MINOR the clone's device number as the daemon
//! serving it gives it. The agent runs the tool through this program; a
//! rig can run it alone, with a tool and a device of its choice.
//! `--terminal` lets a person run it from a terminal (below).
//!
//! What it does, in order, as root:
//!
//! 0. closes every file descriptor above 2 that it inherited
//!    (`close_range(3, ~0U, 0)`), and refuses to go on unless each of
//!    0, 1 and 2 is open and is a pipe or the null device (1:3), or a
//!    terminal where `--terminal` is given: an allow-list. With no
//!    capability the mount namespace is what keeps the host's files from
//!    the tool, and a descriptor into the host's tree (a directory, a
//!    file), a block device or a socket made in the host's network
//!    namespace would reach past it. A closed 0, 1 or 2 would be taken
//!    by the first file the tool opens, the clone among them (Rust's
//!    runtime already puts `/dev/null` over a closed one at start, so
//!    that check is a second guard);
//! 1. checks that the ids are the tool's own on this host: not named
//!    nobody's, and the user id held by no thread that has not ended
//!    (`/proc/*/task/*/status`; a process of the same user id could signal the
//!    tool, or trace it and reach its root through `/proc`). One that
//!    starts under it later is not seen: the check is against mistakes,
//!    a second restore run at once with the same ids among them;
//! 2. opens TOOL and CONFIG, both regular files, on the host, and checks
//!    that it runs as one thread: the death signal below is tied to the
//!    thread that forks;
//! 3. leaves the host's mount, network and IPC namespaces and makes a
//!    PID namespace for its child (`unshare(CLONE_NEWNS | CLONE_NEWPID
//!    | CLONE_NEWNET | CLONE_NEWIPC)`), and makes every mount in its
//!    own private, so that nothing it mounts is seen outside it. The new
//!    network namespace has a loopback device that is down and nothing
//!    else; the new IPC namespace has no queue, semaphore or segment of
//!    the host's;
//! 4. mounts a tmpfs over `/tmp`, inside it, and in that a staging
//!    tmpfs (`nosuid,noexec`) where it makes three device nodes from
//!    their numbers: the clone's (mode 0600, owned by the tool's ids),
//!    and the two random devices libzpool opens (1:8 and 1:9, root's,
//!    0444). No path of the host's `/dev` is used;
//! 5. mounts the new root, a tmpfs `nosuid,nodev` sized to hold the
//!    tool and the configuration and little more, and puts in it the
//!    tool (`/reguid`, mode 0500) and the configuration (`/config`,
//!    0400), both owned by the tool's ids, and empty files under `/dev`
//!    over which the three nodes are bound: a bind mount keeps its
//!    source's flags, so those three open, and a node made on the root
//!    itself would not (the reguid rig's chroot,
//!    `tests/kernel/reguid-rig.sh`, does the same with the host's
//!    nodes). The root and `/dev` are root's, mode 0755: the tool can
//!    create nothing in them;
//! 6. makes that tmpfs the root (`pivot_root`) and detaches the old
//!    root, the staging tmpfs with it: no `/dev`, `/proc` or `/sys` of
//!    the host is inside;
//! 7. drops each capability the kernel knows from the bounding set, by
//!    number (so that one added to the kernel after rustix was built
//!    goes too), clears the ambient set and sets `no_new_privs`, then
//!    reads them back and refuses to go on if any is left. It keeps its
//!    other capabilities until the tool has started;
//! 8. starts `/reguid run /config MAJOR:MINOR EXPECTED NEW NAME`, with
//!    an empty environment, as a child: the first process of the new
//!    PID namespace, its PID 1, which sees no host process. Between
//!    `fork` and `exec` the child, in this order: drops every
//!    supplementary group and takes the tool's group and user ids (real,
//!    effective and saved), which empties its permitted and effective
//!    sets; empties its inheritable set; checks the ids and that every
//!    set is empty (`EPERM` otherwise); asks to be killed when this
//!    program ends (`PR_SET_PDEATHSIG`, `SIGKILL`), after the change of
//!    ids, since a change of ids after it clears the signal; and checks,
//!    through a pidfd of this program taken before the fork, that this
//!    program has not already ended, the signal being asked for only for
//!    a parent that is alive (`ESRCH`, and the tool does not start; the
//!    child's parent is outside its PID namespace, so `getppid` reads 0
//!    and cannot tell). With the bounding set empty and a user id that
//!    is not 0, the tool gets no capability at `exec`, and nothing it
//!    starts can gain one;
//! 9. takes the tool's ids itself, with the same steps, and waits for
//!    the child, then ends as it ended. The death signal is sent as by
//!    `kill` from this program as it ends and is checked against the
//!    tool's ids: a program with no capability could signal a tool of
//!    another user id only by sharing it. A kill of this program alone
//!    thus still ends the tool (the agent kills the whole process group,
//!    which reaches the child as well). Should this program fail to take
//!    the ids, it kills the tool and fails.
//!
//! As PID 1 of its namespace, the tool is sent from outside it only the
//! signals it handles, besides `SIGKILL` and `SIGSTOP`: a `SIGTERM` to
//! the tool's PID on the host is dropped. Stop it with `SIGKILL`, or by
//! killing this program.
//!
//! Not built (design §5.4, not in M3): a seccomp filter and a user
//! namespace of the tool's own, so that unprivileged user namespaces,
//! io_uring, bpf and perf within the host's sysctls, and AF_VSOCK stay
//! open to the tool. The guard is against mistakes, not exploits.
//!
//! Exit: the tool's (0 done, 1 refused or failed, 2 usage); this
//! program's own: 2 a usage error, nothing done; 3 the namespaces were
//! not made, the tool not started (or, at step 9, killed); 128 + N the
//! tool was ended by the signal N. On 3 it prints one line on standard
//! output in the tool's form, `launch\tfailed\tSTEP: ERROR`, so that a
//! reader of the tool's lines quotes it, and the same on standard error;
//! on 128 + N the line is `launch\tfailed\tthe tool: ended by signal N`.
//! Linux only.
//!
//! Three calls are `unsafe`. `close_range` closes descriptors that no
//! part of this program owns: it is the first thing the program does,
//! before it opens anything. `unshare` (rustix 1.1 marks it so because
//! `CLONE_FILES` can break other threads' file descriptors) is called
//! with namespace flags alone, by a program that has started no thread
//! (checked). The child's `pre_exec` closure runs between `fork` and
//! `exec` and makes system calls only, which allocate nothing.

use std::process::ExitCode;

/// The arguments, read.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Args {
    /// `--terminal`: a terminal is taken as a standard descriptor.
    terminal: bool,
    /// The tool's user and group id.
    uid: u32,
    gid: u32,
    tool: String,
    major: u32,
    minor: u32,
    config: String,
    /// EXPECTED_POOL_GUID, NEW_POOL_GUID and NEW_NAME, passed on as
    /// they are: the tool reads them strictly.
    rest: [String; 3],
}

/// How the tool ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ended {
    /// It exited with this status.
    Exited(u8),
    /// It was ended by this signal.
    Signalled(i32),
}

/// This program's exit status where the tool ended as `ended`, and the
/// line it prints for a signal.
fn ending(ended: Ended) -> (u8, Option<String>) {
    match ended {
        Ended::Exited(code) => (code, None),
        Ended::Signalled(signal) => (
            u8::try_from(128 + i64::from(signal)).unwrap_or(u8::MAX),
            Some(format!(
                "launch\tfailed\tthe tool: ended by signal {signal}"
            )),
        ),
    }
}

const USAGE: &str = "usage: skyzfs-reguid-launch [--terminal] UID:GID TOOL MAJOR:MINOR CONFIG EXPECTED_POOL_GUID NEW_POOL_GUID NEW_NAME";

/// Why `id` cannot be the tool's own user or group id whatever the
/// host says: root's, nobody's by convention, or one the kernel's calls
/// read as "leave it unchanged" (-1 in 32 or 16 bits).
fn not_its_own(id: u32) -> Option<&'static str> {
    match id {
        0 => Some("root's"),
        65534 => Some("nobody's"),
        65535 | u32::MAX => Some("-1 to the kernel"),
        _ => None,
    }
}

/// A number of decimal digits only, at most `u32::MAX`.
fn decimal_u32(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn parse(argv: &[String]) -> Result<Args, String> {
    let (terminal, argv) = match argv.split_first() {
        Some((first, rest)) if first == "--terminal" => (true, rest),
        _ => (false, argv),
    };
    let [ids, tool, dev, config, expected, new, name] = argv else {
        return Err(format!("{} arguments, not 7", argv.len()));
    };
    let (uid, gid) = ids
        .split_once(':')
        .and_then(|(a, b)| Some((decimal_u32(a)?, decimal_u32(b)?)))
        .ok_or_else(|| format!("{ids:?} is not UID:GID in decimal"))?;
    for (what, id) in [("user", uid), ("group", gid)] {
        if let Some(why) = not_its_own(id) {
            return Err(format!(
                "{what} id {id} is {why}: the tool runs under ids of its own"
            ));
        }
    }
    let (major, minor) = dev
        .split_once(':')
        .and_then(|(a, b)| Some((decimal_u32(a)?, decimal_u32(b)?)))
        .ok_or_else(|| format!("{dev:?} is not MAJOR:MINOR in decimal"))?;
    for (what, path) in [("TOOL", tool), ("CONFIG", config)] {
        if !path.starts_with('/') {
            return Err(format!("{what} {path:?} is not an absolute path"));
        }
    }
    Ok(Args {
        terminal,
        uid,
        gid,
        tool: tool.clone(),
        major,
        minor,
        config: config.clone(),
        rest: [expected.clone(), new.clone(), name.clone()],
    })
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let args = match parse(&argv) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("skyzfs-reguid-launch: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match launch::run(&args) {
        Ok(ended) => {
            let (code, line) = ending(ended);
            if let Some(line) = line {
                println!("{line}");
                eprintln!("skyzfs-reguid-launch: {}", line.replace('\t', " "));
            }
            ExitCode::from(code)
        }
        Err((step, e)) => {
            println!("launch\tfailed\t{step}: {e}");
            eprintln!("skyzfs-reguid-launch: {step}: {e}");
            ExitCode::from(3)
        }
    }
}

#[cfg(target_os = "linux")]
mod launch {
    use std::ffi::{CStr, CString};
    use std::fs::File;
    use std::io;
    use std::os::fd::AsFd;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::path::Path;
    use std::process::ExitStatus;

    use rustix::event::{poll, PollFd, PollFlags, Timespec};
    use rustix::fs::{chown, fchown, fstat, makedev, mknodat, FileType, Mode, CWD};
    use rustix::io::Errno;
    use rustix::mount::{
        mount, mount_bind, mount_change, unmount, MountFlags, MountPropagationFlags, UnmountFlags,
    };
    use rustix::process::{
        chdir, getegid, geteuid, getgid, getpid, getuid, pidfd_open, pivot_root,
        set_parent_process_death_signal, Gid, PidfdFlags, Signal, Uid,
    };
    use rustix::termios::isatty;
    use rustix::thread::{
        capabilities, capability_is_in_ambient_set, capability_is_in_bounding_set,
        clear_ambient_capability_set, no_new_privs, remove_capability_from_bounding_set,
        set_capabilities, set_no_new_privs, set_thread_groups, set_thread_res_gid,
        set_thread_res_uid, CapabilitySet, CapabilitySets, UnshareFlags,
    };

    use super::{Args, Ended};

    /// Where the namespace's two tmpfs lie before the pivot: a tmpfs
    /// over the host's `/tmp`, seen in this namespace only.
    const BASE: &str = "/tmp";
    const STAGE: &str = "/tmp/stage";
    const ROOT: &str = "/tmp/root";
    /// The nodes under `/dev`: each name, and whether it is a block
    /// device (the clone) or a character device (the random devices).
    const NODES: [(&str, bool); 3] = [("clone", true), ("random", false), ("urandom", false)];

    type Failed = (&'static str, io::Error);

    fn at(step: &'static str) -> impl Fn(rustix::io::Errno) -> Failed {
        move |e| (step, io::Error::from(e))
    }

    fn io_at(step: &'static str) -> impl Fn(io::Error) -> Failed {
        move |e| (step, e)
    }

    /// A regular file opened for reading on the host.
    fn open_file(path: &str, step: &'static str) -> Result<File, Failed> {
        let f = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
            .open(path)
            .map_err(io_at(step))?;
        let meta = f.metadata().map_err(io_at(step))?;
        if !meta.is_file() {
            return Err((
                step,
                io::Error::other(format!("{path} is not a regular file")),
            ));
        }
        Ok(f)
    }

    /// `from` copied to `to`, owned by the tool's ids, with `mode`.
    fn put(
        mut from: File,
        to: &str,
        mode: u32,
        (uid, gid): (u32, u32),
        step: &'static str,
    ) -> Result<(), Failed> {
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(to)
            .map_err(io_at(step))?;
        io::copy(&mut from, &mut out).map_err(io_at(step))?;
        out.sync_all().map_err(io_at(step))?;
        fchown(&out, Some(Uid::from_raw(uid)), Some(Gid::from_raw(gid))).map_err(at(step))?;
        std::fs::set_permissions(to, std::fs::Permissions::from_mode(mode)).map_err(io_at(step))
    }

    /// What a standard descriptor (0, 1 or 2) is, as far as the
    /// allow-list asks.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) enum Standard {
        /// Not open.
        Closed,
        /// A pipe (or a FIFO).
        Pipe,
        /// The null device, 1:3.
        Null,
        /// A terminal.
        Terminal,
        /// Anything else, described.
        Other(String),
    }

    /// Whether a standard descriptor may be passed to the tool: a pipe
    /// or the null device, and a terminal only where `terminal` (a
    /// person runs the launcher and asked for it with `--terminal`).
    /// Design §5.4: an allow-list, so that a block device on standard
    /// output is refused and a closed descriptor does not let the
    /// tool's first open take its number.
    pub(crate) fn standard_ok(fd: u8, what: &Standard, terminal: bool) -> Result<(), String> {
        match what {
            Standard::Pipe | Standard::Null => Ok(()),
            Standard::Terminal if terminal => Ok(()),
            Standard::Terminal => Err(format!(
                "descriptor {fd} is a terminal (taken only with --terminal)"
            )),
            Standard::Other(what) => Err(format!(
                "descriptor {fd} is {what}, not a pipe or the null device"
            )),
            Standard::Closed => Err(format!("descriptor {fd} is closed")),
        }
    }

    /// What `fd` is.
    fn standard<Fd: AsFd>(fd: Fd) -> Result<Standard, Errno> {
        let st = match fstat(&fd) {
            Ok(st) => st,
            Err(Errno::BADF) => return Ok(Standard::Closed),
            Err(e) => return Err(e),
        };
        Ok(match FileType::from_raw_mode(st.st_mode) {
            FileType::Fifo => Standard::Pipe,
            FileType::CharacterDevice if st.st_rdev == makedev(1, 3) => Standard::Null,
            FileType::CharacterDevice if isatty(&fd) => Standard::Terminal,
            FileType::CharacterDevice => Standard::Other(format!(
                "the character device {}:{}",
                rustix::fs::major(st.st_rdev),
                rustix::fs::minor(st.st_rdev)
            )),
            other => Standard::Other(format!("a {other:?}")),
        })
    }

    /// Closes every inherited descriptor above 2 and checks 0, 1 and 2.
    fn descriptors(terminal: bool) -> Result<(), Failed> {
        // SAFETY: nothing in this program owns a descriptor above 2 yet:
        // this runs before anything is opened.
        let closed = unsafe {
            libc::syscall(
                libc::SYS_close_range,
                3 as libc::c_uint,
                libc::c_uint::MAX,
                0,
            )
        };
        if closed != 0 {
            return Err((
                "close the inherited descriptors",
                io::Error::last_os_error(),
            ));
        }
        let step = "check the standard descriptors";
        let found = [
            standard(io::stdin().as_fd()),
            standard(io::stdout().as_fd()),
            standard(io::stderr().as_fd()),
        ];
        for (fd, what) in (0u8..).zip(found) {
            let what = what.map_err(at(step))?;
            standard_ok(fd, &what, terminal).map_err(|e| (step, io::Error::other(e)))?;
        }
        Ok(())
    }

    /// Why `uid` and `gid` are not the tool's own by the host's names:
    /// a user `nobody` with `uid`, a group `nogroup` or `nobody` with
    /// `gid` (`/etc/passwd` and `/etc/group`, as text).
    pub(crate) fn named(uid: u32, gid: u32, passwd: &str, group: &str) -> Result<(), String> {
        let id = |line: &str| -> Option<(String, u32)> {
            let mut f = line.split(':');
            let name = f.next()?.to_string();
            let _ = f.next()?;
            Some((name, f.next()?.parse().ok()?))
        };
        if passwd
            .lines()
            .filter_map(id)
            .any(|(n, u)| n == "nobody" && u == uid)
        {
            return Err(format!("user id {uid} is nobody's (/etc/passwd)"));
        }
        if let Some((n, _)) = group
            .lines()
            .filter_map(id)
            .find(|(n, g)| (n == "nogroup" || n == "nobody") && *g == gid)
        {
            return Err(format!("group id {gid} is {n}'s (/etc/group)"));
        }
        Ok(())
    }

    /// The real, effective, saved and file system user ids of a
    /// process, from the text of its `/proc/PID/status`.
    pub(crate) fn uids(status: &str) -> Option<[u32; 4]> {
        let line = status.lines().find_map(|l| l.strip_prefix("Uid:"))?;
        let mut ids = line.split_whitespace().map(|w| w.parse::<u32>().ok());
        let out = [ids.next()??, ids.next()??, ids.next()??, ids.next()??];
        ids.next().is_none().then_some(out)
    }

    /// Whether a process has ended and waits to be reaped (or is being
    /// reaped): it can neither signal nor be traced.
    pub(crate) fn reaped_or_zombie(status: &str) -> bool {
        status
            .lines()
            .find_map(|l| l.strip_prefix("State:"))
            .is_some_and(|s| matches!(s.trim_start().chars().next(), Some('Z' | 'X')))
    }

    /// The first of `processes` (pid, status text of one of its
    /// threads) that holds `uid` as any of its user ids and has not
    /// ended. A thread that ended while it was read has no text and is
    /// left out by the caller ([`statuses`]).
    pub(crate) fn in_use(
        uid: u32,
        processes: impl IntoIterator<Item = (u32, String)>,
    ) -> Result<Option<u32>, String> {
        for (pid, status) in processes {
            if reaped_or_zombie(&status) {
                continue;
            }
            let ids = uids(&status).ok_or_else(|| format!("/proc/{pid}/status has no Uid line"))?;
            if ids.contains(&uid) {
                return Ok(Some(pid));
            }
        }
        Ok(None)
    }

    /// The status text of every thread of every process under
    /// `proc_root` (`/proc`), each with its process's id: a process
    /// whose main thread has ended while others run reads as a zombie
    /// at `PID/status`, and a thread can hold user ids of its own (a raw
    /// `setuid`), so each `PID/task/TID/status` is read (review of #230
    /// at 238b932, R4). A process or thread that ended while it was read
    /// is left out.
    pub(crate) fn statuses(proc_root: &std::path::Path) -> io::Result<Vec<(u32, String)>> {
        let gone =
            |e: &io::Error| e.kind() == io::ErrorKind::NotFound || e.raw_os_error() == Some(3);
        let mut out = Vec::new();
        for entry in std::fs::read_dir(proc_root)? {
            let entry = entry?;
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<u32>().ok())
            else {
                continue;
            };
            let tasks = match std::fs::read_dir(entry.path().join("task")) {
                Ok(t) => t,
                Err(e) if gone(&e) => continue,
                Err(e) => return Err(e),
            };
            for task in tasks {
                let task = match task {
                    Ok(t) => t,
                    Err(e) if gone(&e) => continue,
                    Err(e) => return Err(e),
                };
                match std::fs::read_to_string(task.path().join("status")) {
                    Ok(text) => out.push((pid, text)),
                    Err(e) if gone(&e) => {}
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(out)
    }

    /// A file read as text; a missing one is empty.
    fn text_or_empty(path: &str) -> io::Result<String> {
        match std::fs::read_to_string(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            other => other,
        }
    }

    /// Checks on the host that the tool's ids are its own: not nobody's
    /// by name, and the user id held by no process (design §5.4: a
    /// process of the same user id could signal the tool, or trace it
    /// and reach its root and the clone through `/proc`). A process
    /// that starts under it after the check is not seen: the guard is
    /// against mistakes, like a second restore run at the same time with
    /// the same ids.
    fn own_ids(uid: u32, gid: u32) -> Result<(), Failed> {
        let step = "check the tool's ids";
        let passwd = text_or_empty("/etc/passwd").map_err(io_at(step))?;
        let group = text_or_empty("/etc/group").map_err(io_at(step))?;
        named(uid, gid, &passwd, &group).map_err(|e| (step, io::Error::other(e)))?;
        let processes = statuses(std::path::Path::new("/proc")).map_err(io_at(step))?;
        match in_use(uid, processes).map_err(|e| (step, io::Error::other(e)))? {
            None => Ok(()),
            Some(pid) => Err((
                step,
                io::Error::other(format!("user id {uid} is held by process {pid}")),
            )),
        }
    }

    /// The number of threads of this program, from `/proc/self/task`.
    fn threads() -> io::Result<usize> {
        Ok(std::fs::read_dir("/proc/self/task")?.count())
    }

    /// The calling thread takes `uid` and `gid` with no supplementary
    /// group, and empties its capability sets (a change of user id away
    /// from 0 empties the permitted and effective sets, not the
    /// inheritable one), then checks: `EPERM` where an id is not as
    /// asked or a capability is left. Makes system calls only and
    /// allocates nothing, so that it may run between `fork` and `exec`.
    pub(crate) fn become_ids(uid: u32, gid: u32) -> Result<(), Errno> {
        let (u, g) = (Uid::from_raw(uid), Gid::from_raw(gid));
        set_thread_groups(&[])?;
        set_thread_res_gid(g, g, g)?;
        set_thread_res_uid(u, u, u)?;
        set_capabilities(
            None,
            CapabilitySets {
                effective: CapabilitySet::empty(),
                permitted: CapabilitySet::empty(),
                inheritable: CapabilitySet::empty(),
            },
        )?;
        let sets = capabilities(None)?;
        let as_asked = getuid() == u && geteuid() == u && getgid() == g && getegid() == g;
        if as_asked
            && sets.effective.is_empty()
            && sets.permitted.is_empty()
            && sets.inheritable.is_empty()
        {
            Ok(())
        } else {
            Err(Errno::PERM)
        }
    }

    /// The capability numbered `n` (below 64), as rustix takes it,
    /// whether or not rustix has a name for it.
    fn cap(n: u32) -> CapabilitySet {
        CapabilitySet::from_bits_retain(1u64 << n)
    }

    /// Drops every capability the kernel knows from the bounding set
    /// with `drop`, by number from 0 until the kernel answers that it
    /// knows no such capability (`EINVAL`: past `cap_last_cap`), and
    /// returns how many it knows. Any other error, or `EINVAL` for the
    /// first, is the launch's failure.
    pub(crate) fn drop_bounding(
        mut drop: impl FnMut(u32) -> Result<(), Errno>,
    ) -> Result<u32, String> {
        for n in 0..64 {
            match drop(n) {
                Ok(()) => {}
                Err(Errno::INVAL) if n > 0 => return Ok(n),
                Err(e) => return Err(format!("capability {n}: {e}")),
            }
        }
        Ok(64)
    }

    /// What is left after the drop: each of the `known` capabilities
    /// still in the bounding or the ambient set (or whose place there
    /// cannot be read), and `no_new_privs` where it is not set. Empty
    /// where what this program starts can gain no capability: the
    /// effective, permitted and inheritable sets it still holds as root
    /// are emptied by [`become_ids`] in the child, which checks them.
    pub(crate) fn remaining(
        known: u32,
        bounding: impl Fn(u32) -> Result<bool, Errno>,
        ambient: impl Fn(u32) -> Result<bool, Errno>,
        no_new_privs: bool,
    ) -> Vec<String> {
        let mut left = Vec::new();
        for n in 0..known {
            for (name, read) in [
                ("bounding", &bounding as &dyn Fn(u32) -> Result<bool, Errno>),
                ("ambient", &ambient),
            ] {
                match read(n) {
                    Ok(false) => {}
                    Ok(true) => left.push(format!("{name} {n}")),
                    Err(e) => left.push(format!("{name} {n} unread: {e}")),
                }
            }
        }
        if !no_new_privs {
            left.push("no_new_privs unset".to_string());
        }
        left
    }

    /// How the tool ended, from its wait status.
    pub(crate) fn ended(status: ExitStatus) -> Ended {
        match (status.code(), status.signal()) {
            (Some(code), _) => Ended::Exited(u8::try_from(code).unwrap_or(u8::MAX)),
            (None, Some(signal)) => Ended::Signalled(signal),
            // A wait without WUNTRACED reports neither only for a stop,
            // which it does not report.
            (None, None) => Ended::Signalled(0),
        }
    }

    /// Makes the namespaces, starts the tool in them, and returns how it
    /// ended.
    pub fn run(a: &Args) -> Result<Ended, Failed> {
        descriptors(a.terminal)?;
        own_ids(a.uid, a.gid)?;
        let ids = (a.uid, a.gid);
        let tool = open_file(&a.tool, "open TOOL")?;
        let config = open_file(&a.config, "open CONFIG")?;
        // The root holds the tool and the configuration, the directories
        // and three empty files: their size and 64 KiB more.
        let lengths = [&tool, &config]
            .iter()
            .map(|f| f.metadata().map(|m| m.len()))
            .sum::<io::Result<u64>>()
            .map_err(io_at("size the root"))?;
        let root_data = CString::new(format!(
            "mode=0755,size={}k,nr_inodes=32",
            lengths.div_ceil(1024).saturating_add(64)
        ))
        .map_err(|e| ("size the root", io::Error::other(e)))?;
        if !Path::new(BASE).is_dir() {
            return Err((
                "base",
                io::Error::other(format!("{BASE} is not a directory")),
            ));
        }
        // The death signal is tied to the thread that forks, and
        // `unshare` below to the calling thread: this program starts no
        // thread, which this checks.
        match threads() {
            Ok(1) => {}
            Ok(n) => {
                return Err((
                    "count the threads",
                    io::Error::other(format!("{n} threads, not 1")),
                ))
            }
            Err(e) => return Err(("count the threads", e)),
        }
        // SAFETY: namespace flags alone, and this program has started no
        // thread (checked above): no file descriptor table is unshared.
        // NEWPID makes the namespace of this program's children, not its
        // own.
        unsafe {
            rustix::thread::unshare_unsafe(
                UnshareFlags::NEWNS
                    | UnshareFlags::NEWPID
                    | UnshareFlags::NEWNET
                    | UnshareFlags::NEWIPC,
            )
        }
        .map_err(at("unshare"))?;
        mount_change(
            "/",
            MountPropagationFlags::PRIVATE | MountPropagationFlags::REC,
        )
        .map_err(at("make / private"))?;
        let tmpfs = |target: &str, flags: MountFlags, data: &CStr, step| {
            mount("none", target, "tmpfs", flags, Some(data)).map_err(at(step))
        };
        tmpfs(
            BASE,
            MountFlags::NOSUID | MountFlags::NODEV | MountFlags::NOEXEC,
            c"mode=0700,size=1m",
            "mount the base",
        )?;
        for dir in [STAGE, ROOT] {
            std::fs::create_dir(dir).map_err(io_at("make the mount points"))?;
        }
        tmpfs(
            STAGE,
            MountFlags::NOSUID | MountFlags::NOEXEC,
            c"mode=0700,size=64k",
            "mount the staging tmpfs",
        )?;
        tmpfs(
            ROOT,
            MountFlags::NOSUID | MountFlags::NODEV,
            root_data.as_c_str(),
            "mount the root",
        )?;
        let devs = [makedev(a.major, a.minor), makedev(1, 8), makedev(1, 9)];
        std::fs::create_dir(format!("{ROOT}/dev")).map_err(io_at("make /dev"))?;
        std::fs::create_dir(format!("{ROOT}/.old")).map_err(io_at("make the old root's place"))?;
        for ((name, block), dev) in NODES.iter().zip(devs) {
            let (kind, mode) = if *block {
                (FileType::BlockDevice, Mode::RUSR | Mode::WUSR)
            } else {
                (
                    FileType::CharacterDevice,
                    Mode::RUSR | Mode::RGRP | Mode::ROTH,
                )
            };
            let staged = format!("{STAGE}/{name}");
            mknodat(CWD, staged.as_str(), kind, mode, dev).map_err(at("make the nodes"))?;
            if *block {
                // The clone's node is mode 0600: the tool's own.
                chown(
                    staged.as_str(),
                    Some(Uid::from_raw(a.uid)),
                    Some(Gid::from_raw(a.gid)),
                )
                .map_err(at("give the clone's node to the tool's ids"))?;
            }
            let target = format!("{ROOT}/dev/{name}");
            File::create(&target).map_err(io_at("make the nodes' places"))?;
            mount_bind(staged.as_str(), target.as_str()).map_err(at("bind the nodes"))?;
        }
        put(tool, &format!("{ROOT}/reguid"), 0o500, ids, "put the tool")?;
        put(
            config,
            &format!("{ROOT}/config"),
            0o400,
            ids,
            "put the configuration",
        )?;
        pivot_root(ROOT, format!("{ROOT}/.old").as_str()).map_err(at("pivot_root"))?;
        chdir("/").map_err(at("chdir /"))?;
        unmount("/.old", UnmountFlags::DETACH).map_err(at("detach the old root"))?;
        std::fs::remove_dir("/.old").map_err(io_at("remove the old root's place"))?;
        // The bounding set first: dropping from it needs CAP_SETPCAP.
        // This program keeps its other capabilities until the tool has
        // started: the child needs CAP_SETUID and CAP_SETGID to take the
        // tool's ids, and this program does after it (below).
        let known = drop_bounding(|n| remove_capability_from_bounding_set(cap(n)))
            .map_err(|e| ("drop from the bounding set", io::Error::other(e)))?;
        clear_ambient_capability_set().map_err(at("clear the ambient set"))?;
        set_no_new_privs(true).map_err(at("no_new_privs"))?;
        let nnp = no_new_privs().map_err(at("read no_new_privs"))?;
        let left = remaining(
            known,
            |n| capability_is_in_bounding_set(cap(n)),
            |n| capability_is_in_ambient_set(cap(n)),
            nnp,
        );
        if !left.is_empty() {
            return Err((
                "check the capabilities",
                io::Error::other(format!("left: {}", left.join(", "))),
            ));
        }
        let dev = format!("{}:{}", a.major, a.minor);
        let mut tool = std::process::Command::new("/reguid");
        tool.arg0("/reguid")
            .args(["run", "/config", dev.as_str()])
            .args(&a.rest)
            .env_clear()
            .current_dir("/");
        // This program, as the child will look at it: a pidfd is
        // readable once its process has ended. It is close-on-exec, so it
        // does not reach the tool.
        let me = pidfd_open(getpid(), PidfdFlags::empty()).map_err(at("open a pidfd"))?;
        let (uid, gid) = ids;
        // SAFETY: the closure runs in the child between fork and exec; it
        // makes system calls only and allocates nothing, which is
        // async-signal-safe.
        unsafe {
            tool.pre_exec(move || {
                // The ids first: a change of them after PR_SET_PDEATHSIG
                // clears the death signal. EPERM where an id is not as
                // asked or a capability is left.
                become_ids(uid, gid)?;
                set_parent_process_death_signal(Some(Signal::KILL))?;
                let mut fds = [PollFd::new(&me, PollFlags::IN)];
                let now = Timespec {
                    tv_sec: 0,
                    tv_nsec: 0,
                };
                poll(&mut fds, Some(&now))?;
                if fds[0].revents().is_empty() {
                    Ok(())
                } else {
                    // This program ended before the death signal was
                    // asked for: the tool does not start.
                    Err(io::Error::from(Errno::SRCH))
                }
            });
        }
        let mut child = tool.spawn().map_err(io_at("start the tool"))?;
        // The death signal is sent as by `kill` from this program as it
        // ends, checked against the tool's ids: this program waits
        // under the same ids, with no capability. Until then it is root.
        if let Err(e) = become_ids(uid, gid) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(("take the tool's ids", io::Error::from(e)));
        }
        let status = child.wait().map_err(io_at("wait for the tool"))?;
        Ok(ended(status))
    }
}

#[cfg(not(target_os = "linux"))]
mod launch {
    use super::{Args, Ended};

    pub fn run(_: &Args) -> Result<Ended, (&'static str, std::io::Error)> {
        Err((
            "platform",
            std::io::Error::other("the private mount namespace is Linux's"),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_arguments_are_read_strictly() {
        let good = argv(&["1000:1001", "/t", "259:3", "/c", "1", "2", "new"]);
        let want = Args {
            terminal: false,
            uid: 1000,
            gid: 1001,
            tool: "/t".into(),
            major: 259,
            minor: 3,
            config: "/c".into(),
            rest: ["1".into(), "2".into(), "new".into()],
        };
        assert_eq!(parse(&good), Ok(want.clone()));
        let mut with = argv(&["--terminal"]);
        with.extend(good.iter().cloned());
        assert_eq!(
            parse(&with),
            Ok(Args {
                terminal: true,
                ..want
            })
        );
        assert_eq!(
            parse(&argv(&["7:7", "/t", "4294967295:0", "/c", "1", "2", "n"])).map(|a| a.major),
            Ok(u32::MAX)
        );
        for dev in [
            "259",
            "259:",
            ":3",
            "259:3:1",
            "+259:3",
            "259: 3",
            "0x1:3",
            "4294967296:0",
            "259:3x",
            "",
        ] {
            let e = parse(&argv(&["7:7", "/t", dev, "/c", "1", "2", "n"])).expect_err(dev);
            assert!(e.contains("is not MAJOR:MINOR"), "{dev}: {e}");
            let e = parse(&argv(&[dev, "/t", "1:2", "/c", "1", "2", "n"])).expect_err(dev);
            assert!(e.contains("is not UID:GID"), "{dev}: {e}");
        }
        assert!(parse(&argv(&["7:7", "t", "1:2", "/c", "1", "2", "n"])).is_err());
        assert!(parse(&argv(&["7:7", "/t", "1:2", "c", "1", "2", "n"])).is_err());
        assert!(parse(&argv(&["7:7", "/t", "1:2", "/c", "1", "2"])).is_err());
        assert!(parse(&argv(&["7:7", "/t", "1:2", "/c", "1", "2", "n", "x"])).is_err());
        // The option goes first and only there.
        assert!(parse(&argv(&[
            "7:7",
            "--terminal",
            "/t",
            "1:2",
            "/c",
            "1",
            "2",
            "n"
        ]))
        .is_err());
        // Ids that are never the tool's own (design §5.4: not 0 and not
        // nobody; -1 leaves an id unchanged in setresuid).
        for (ids, why) in [
            ("0:7", "user id 0 is root's"),
            ("7:0", "group id 0 is root's"),
            ("65534:7", "user id 65534 is nobody's"),
            ("7:65534", "group id 65534 is nobody's"),
            ("65535:7", "user id 65535 is -1 to the kernel"),
            ("7:4294967295", "group id 4294967295 is -1 to the kernel"),
        ] {
            let e = parse(&argv(&[ids, "/t", "1:2", "/c", "1", "2", "n"])).expect_err(ids);
            assert!(e.starts_with(why), "{ids}: {e}");
        }
    }

    #[test]
    fn the_program_ends_as_the_tool_ended() {
        assert_eq!(ending(Ended::Exited(0)), (0, None));
        assert_eq!(ending(Ended::Exited(1)), (1, None));
        assert_eq!(ending(Ended::Exited(2)), (2, None));
        let (code, line) = ending(Ended::Signalled(9));
        assert_eq!(code, 137);
        assert_eq!(
            line.as_deref(),
            Some("launch\tfailed\tthe tool: ended by signal 9")
        );
        assert_eq!(ending(Ended::Signalled(64)).0, 192);
        assert_eq!(ending(Ended::Signalled(200)).0, u8::MAX);
    }
}

#[cfg(all(test, target_os = "linux"))]
mod launch_tests {
    use std::cell::RefCell;
    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;

    use rustix::io::Errno;

    use super::launch::{
        drop_bounding, ended, in_use, named, remaining, standard_ok, statuses, uids, Standard,
    };
    use super::Ended;

    #[test]
    fn every_capability_the_kernel_knows_leaves_the_bounding_set() {
        // A kernel that knows 41 (0 to 40, CAP_CHECKPOINT_RESTORE last):
        // each is dropped, 41 is refused, and the count is 41.
        let asked = RefCell::new(Vec::new());
        let known = drop_bounding(|n| {
            asked.borrow_mut().push(n);
            if n <= 40 {
                Ok(())
            } else {
                Err(Errno::INVAL)
            }
        });
        assert_eq!(known, Ok(41));
        assert_eq!(*asked.borrow(), (0..=41).collect::<Vec<u32>>());
        // One the kernel added after rustix was built (41, 42) is
        // dropped as well: the numbers, not rustix's names, are asked.
        assert_eq!(
            drop_bounding(|n| if n <= 42 { Ok(()) } else { Err(Errno::INVAL) }),
            Ok(43)
        );
        // A drop that is refused for another reason fails the launch.
        let e =
            drop_bounding(|n| if n == 21 { Err(Errno::PERM) } else { Ok(()) }).expect_err("EPERM");
        assert!(e.starts_with("capability 21:"), "{e}");
        // EINVAL for the first means nothing was dropped.
        assert!(drop_bounding(|_| Err(Errno::INVAL)).is_err());
        assert_eq!(drop_bounding(|_| Ok(())), Ok(64));
    }

    #[test]
    fn the_tool_is_started_only_with_no_capability_to_gain() {
        let no = |_: u32| Ok(false);
        assert!(remaining(41, no, no, true).is_empty());
        assert_eq!(remaining(41, |n| Ok(n == 40), no, true), ["bounding 40"]);
        assert_eq!(remaining(41, no, |n| Ok(n == 0), true), ["ambient 0"]);
        assert_eq!(
            remaining(
                41,
                |n| if n == 3 { Err(Errno::INVAL) } else { Ok(false) },
                no,
                true
            ),
            ["bounding 3 unread: Invalid argument (os error 22)"]
        );
        assert_eq!(remaining(41, no, no, false), ["no_new_privs unset"]);
        // Only the capabilities the kernel knows are asked.
        assert!(remaining(41, |n| Ok(n >= 41), no, true).is_empty());
    }

    #[test]
    fn the_standard_descriptors_are_pipes_or_the_null_device() {
        for terminal in [false, true] {
            for what in [Standard::Pipe, Standard::Null] {
                assert_eq!(standard_ok(0, &what, terminal), Ok(()), "{what:?}");
            }
        }
        // A terminal only where a person asked for it.
        assert_eq!(standard_ok(0, &Standard::Terminal, true), Ok(()));
        assert_eq!(
            standard_ok(0, &Standard::Terminal, false),
            Err("descriptor 0 is a terminal (taken only with --terminal)".to_string())
        );
        // Anything else, a block device and a regular file among them.
        for what in [
            "a Directory",
            "a Socket",
            "a BlockDevice",
            "a RegularFile",
            "the character device 1:5",
        ] {
            assert_eq!(
                standard_ok(1, &Standard::Other(what.into()), true),
                Err(format!(
                    "descriptor 1 is {what}, not a pipe or the null device"
                ))
            );
        }
        assert_eq!(
            standard_ok(2, &Standard::Closed, true),
            Err("descriptor 2 is closed".to_string())
        );
    }

    #[test]
    fn the_tools_ids_are_its_own_by_the_hosts_names_and_processes() {
        let passwd =
            "root:x:0:0:root:/root:/bin/bash\nnobody:x:65000:65000::/:/sbin/nologin\nbad\n";
        let group = "root:x:0:\nnogroup:x:65001:\nnobody:x:65002:\n";
        assert_eq!(named(7, 7, passwd, group), Ok(()));
        assert_eq!(
            named(65000, 7, passwd, group),
            Err("user id 65000 is nobody's (/etc/passwd)".to_string())
        );
        assert_eq!(
            named(7, 65001, passwd, group),
            Err("group id 65001 is nogroup's (/etc/group)".to_string())
        );
        assert_eq!(
            named(7, 65002, passwd, group),
            Err("group id 65002 is nobody's (/etc/group)".to_string())
        );
        // A user named otherwise with that id is not nobody.
        assert_eq!(named(65000, 7, "x:x:65000:1::/:\n", ""), Ok(()));
        assert_eq!(named(65000, 65001, "", ""), Ok(()));
        let status = |ids: &str| format!("Name:\tx\nUid:\t{ids}\nGid:\t0\t0\t0\t0\n");
        assert_eq!(uids(&status("1\t2\t3\t4")), Some([1, 2, 3, 4]));
        assert_eq!(uids(&status("1\t2\t3")), None);
        assert_eq!(uids(&status("1\t2\t3\t4\t5")), None);
        assert_eq!(uids(&status("1\tx\t3\t4")), None);
        assert_eq!(uids("Name:\tx\n"), None);
        // Held as any of the four ids.
        for at in 0..4 {
            let mut ids = ["0"; 4];
            ids[at] = "7";
            let procs = vec![(1, status("0\t0\t0\t0")), (42, status(&ids.join("\t")))];
            assert_eq!(in_use(7, procs), Ok(Some(42)), "{at}");
        }
        assert_eq!(in_use(7, vec![(1, status("0\t0\t0\t0"))]), Ok(None));
        // A zombie holds nothing.
        for state in ["Z (zombie)", "X (dead)"] {
            let zombie = format!("State:\t{state}\n{}", status("7\t7\t7\t7"));
            assert_eq!(in_use(7, vec![(5, zombie)]), Ok(None), "{state}");
        }
        let running = format!("State:\tS (sleeping)\n{}", status("7\t7\t7\t7"));
        assert_eq!(in_use(7, vec![(5, running)]), Ok(Some(5)));
        assert_eq!(in_use(7, Vec::new()), Ok(None));
        assert!(in_use(7, vec![(9, "Name:\tx\n".to_string())]).is_err());
    }

    /// Every thread's status is read, under its process's id: a process
    /// whose main thread ended while a worker runs, and a thread that
    /// took a user id of its own, both hold the id (R4).
    #[test]
    fn the_in_use_check_reads_every_thread() {
        let d = tempfile::tempdir().expect("dir");
        let st = |state: &str, uid: &str| {
            format!("Name:\tx\nState:\t{state}\nUid:\t{uid}\t{uid}\t{uid}\t{uid}\n")
        };
        let put = |pid: &str, tid: &str, text: String| {
            let t = d.path().join(pid).join("task").join(tid);
            std::fs::create_dir_all(&t).expect("dir");
            std::fs::write(t.join("status"), text).expect("write");
        };
        // 41: the main thread a zombie, a worker live under 7.
        put("41", "41", st("Z (zombie)", "7"));
        put("41", "44", st("S (sleeping)", "7"));
        // 50: the main thread under 0, one thread under 8.
        put("50", "50", st("S (sleeping)", "0"));
        put("50", "51", st("R (running)", "8"));
        // A process gone before its tasks were read, and a name that is
        // not a process.
        std::fs::create_dir_all(d.path().join("60")).expect("dir");
        std::fs::create_dir_all(d.path().join("self/task/1")).expect("dir");
        let mut all = statuses(d.path()).expect("read");
        all.sort();
        assert_eq!(all.len(), 4, "{all:?}");
        assert_eq!(in_use(7, all.clone()), Ok(Some(41)));
        assert_eq!(in_use(8, all.clone()), Ok(Some(50)));
        assert_eq!(in_use(9, all), Ok(None));
    }

    #[test]
    fn a_wait_status_is_read_as_the_tool_ended() {
        assert_eq!(ended(ExitStatus::from_raw(0)), Ended::Exited(0));
        assert_eq!(ended(ExitStatus::from_raw(1 << 8)), Ended::Exited(1));
        assert_eq!(ended(ExitStatus::from_raw(2 << 8)), Ended::Exited(2));
        assert_eq!(ended(ExitStatus::from_raw(9)), Ended::Signalled(9));
        assert_eq!(ended(ExitStatus::from_raw(11 | 0x80)), Ended::Signalled(11));
    }
}
