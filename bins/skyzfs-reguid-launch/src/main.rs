//! `skyzfs-reguid-launch`: runs the offline GUID tool in the private
//! namespaces of design §5.4 ("The offline session can open the clone
//! and nothing else"): its own mount, PID, network and IPC namespaces,
//! with no capability.
//!
//! ```text
//! skyzfs-reguid-launch TOOL MAJOR:MINOR CONFIG EXPECTED_POOL_GUID NEW_POOL_GUID NEW_NAME
//! ```
//!
//! TOOL is the static `skyzfs-reguid` (`contrib/skyzfs-reguid`), CONFIG
//! the configuration the agent wrote for it (one leaf, at `/dev/clone`),
//! MAJOR:MINOR the clone's device number as the daemon serving it gives
//! it. The agent runs the tool through this program; a rig can run it
//! alone, with a tool and a device of its choice.
//!
//! What it does, in order, as root:
//!
//! 0. closes every file descriptor above 2 that it inherited
//!    (`close_range(3, ~0U, 0)`), and refuses to go on where one of 0, 1
//!    and 2 is closed or is anything but a pipe, a character device or a
//!    regular file. With no capability the mount namespace is what keeps
//!    the host's files from the tool, and a descriptor into the host's
//!    tree (a directory) or a socket made in the host's network
//!    namespace would reach past it. A closed 0, 1 or 2 would be taken
//!    by the first file the tool opens, the clone among them (Rust's
//!    runtime already puts `/dev/null` over a closed one at start, so
//!    that check is a second guard);
//! 1. opens TOOL and CONFIG, both regular files, on the host;
//! 2. leaves the host's mount, network and IPC namespaces and makes a
//!    PID namespace for its child (`unshare(CLONE_NEWNS | CLONE_NEWPID
//!    | CLONE_NEWNET | CLONE_NEWIPC)`), and makes every mount in its
//!    own private, so that nothing it mounts is seen outside it. The new
//!    network namespace has a loopback device that is down and nothing
//!    else; the new IPC namespace has no queue, semaphore or segment of
//!    the host's;
//! 3. mounts a tmpfs over `/tmp`, inside it, and in that a staging
//!    tmpfs (`nosuid,noexec`) where it makes three device nodes from
//!    their numbers: the clone's, and the two random devices libzpool
//!    opens (1:8 and 1:9). No path of the host's `/dev` is used;
//! 4. mounts the new root, a tmpfs `nosuid,nodev` sized to hold the
//!    tool and the configuration and little more, and puts in it the
//!    tool (`/reguid`, mode 0500), the configuration (`/config`, 0400)
//!    and empty files under `/dev` over which the three nodes are bound:
//!    a bind mount keeps its source's flags, so those three open, and a
//!    node made on the root itself would not (the reguid rig's chroot,
//!    `tests/kernel/reguid-rig.sh`, does the same with the host's
//!    nodes);
//! 5. makes that tmpfs the root (`pivot_root`) and detaches the old
//!    root, the staging tmpfs with it: no `/dev`, `/proc` or `/sys` of
//!    the host is inside;
//! 6. empties every capability set: it drops each capability the
//!    kernel knows from the bounding set, by number (so that one added to
//!    the kernel after rustix was built goes too), clears the ambient
//!    set, empties the effective, permitted and inheritable sets, and
//!    sets `no_new_privs`. It then reads them all back and refuses to
//!    start the tool if any capability is left. A process of uid 0 that
//!    executes a program is given its bounding set as permitted: with
//!    the bounding set empty, the tool gets none, and nothing it could
//!    start gets any. Design §5.4 expects the tool to need none once
//!    `/dev/clone` exists; a capability it turns out to need shows as a
//!    failed run of the tool;
//! 7. starts `/reguid run /config MAJOR:MINOR EXPECTED NEW NAME`, with
//!    an empty environment, as a child: the first process of the new
//!    PID namespace, its PID 1, which sees no host process. The child is
//!    asked to be killed if this program ends first (`PR_SET_PDEATHSIG`,
//!    `SIGKILL`), so that a kill of this program alone still ends the
//!    tool, as it did when the tool replaced this program (the agent
//!    kills the whole process group, which reaches the child as well).
//!    The death signal is asked for only for a parent that is alive when
//!    it is asked: the child then checks, through a pidfd of this
//!    program taken before the fork, that this program has not already
//!    ended, and does not start the tool if it has. (`getppid` cannot
//!    tell: the child's parent is outside its PID namespace and reads as
//!    0.) This program waits for the child and ends as it ended.
//!
//! As PID 1 of its namespace, the tool is sent from outside it only the
//! signals it handles, besides `SIGKILL` and `SIGSTOP`: a `SIGTERM` to
//! the tool's PID on the host is dropped. Stop it with `SIGKILL`, or by
//! killing this program.
//!
//! Exit: the tool's (0 done, 1 refused or failed, 2 usage); this
//! program's own: 2 a usage error, nothing done; 3 the namespaces were
//! not made, the tool not started; 128 + N the tool was ended by the
//! signal N. On 3 it prints one line on standard output in the tool's
//! form, `launch\tfailed\tSTEP: ERROR`, so that a reader of the tool's
//! lines quotes it, and the same on standard error; on 128 + N the line
//! is `launch\tfailed\tthe tool: ended by signal N`. Linux only.
//!
//! Three calls are `unsafe`. `close_range` closes descriptors that no
//! part of this program owns: it is the first thing the program does,
//! before it opens anything. `unshare` (rustix 1.1 marks it so because
//! `CLONE_FILES` can break other threads' file descriptors) is called
//! with namespace flags alone, by a program that has started no thread.
//! The child's `pre_exec` closure runs between `fork` and `exec` and
//! makes two system calls (`prctl` and `poll`), which allocate nothing.

use std::process::ExitCode;

/// The arguments, read.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Args {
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

const USAGE: &str =
    "usage: skyzfs-reguid-launch TOOL MAJOR:MINOR CONFIG EXPECTED_POOL_GUID NEW_POOL_GUID NEW_NAME";

/// A number of decimal digits only, at most `u32::MAX`.
fn decimal_u32(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn parse(argv: &[String]) -> Result<Args, String> {
    let [tool, dev, config, expected, new, name] = argv else {
        return Err(format!("{} arguments, not 6", argv.len()));
    };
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
    use rustix::fs::{fstat, makedev, mknodat, FileType, Mode, CWD};
    use rustix::io::Errno;
    use rustix::mount::{
        mount, mount_bind, mount_change, unmount, MountFlags, MountPropagationFlags, UnmountFlags,
    };
    use rustix::process::{
        chdir, getpid, pidfd_open, pivot_root, set_parent_process_death_signal, PidfdFlags, Signal,
    };
    use rustix::thread::{
        capabilities, capability_is_in_ambient_set, capability_is_in_bounding_set,
        clear_ambient_capability_set, no_new_privs, remove_capability_from_bounding_set,
        set_capabilities, set_no_new_privs, CapabilitySet, CapabilitySets, UnshareFlags,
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

    fn put(mut from: File, to: &str, mode: u32, step: &'static str) -> Result<(), Failed> {
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(to)
            .map_err(io_at(step))?;
        io::copy(&mut from, &mut out).map_err(io_at(step))?;
        out.sync_all().map_err(io_at(step))?;
        std::fs::set_permissions(to, std::fs::Permissions::from_mode(mode)).map_err(io_at(step))
    }

    /// Whether a standard descriptor (0, 1 or 2) of type `kind` (`None`:
    /// closed) may be passed to the tool: a pipe, a character device or
    /// a regular file, and nothing else.
    pub(crate) fn standard_ok(fd: u8, kind: Option<FileType>) -> Result<(), String> {
        match kind {
            Some(FileType::Fifo | FileType::CharacterDevice | FileType::RegularFile) => Ok(()),
            Some(other) => Err(format!("descriptor {fd} is a {other:?}")),
            None => Err(format!("descriptor {fd} is closed")),
        }
    }

    /// Closes every inherited descriptor above 2 and checks 0, 1 and 2.
    fn descriptors() -> Result<(), Failed> {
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
        let kinds = [
            fstat(io::stdin().as_fd()),
            fstat(io::stdout().as_fd()),
            fstat(io::stderr().as_fd()),
        ];
        for (fd, st) in (0u8..).zip(kinds) {
            let kind = match st {
                Ok(st) => Some(FileType::from_raw_mode(st.st_mode)),
                Err(Errno::BADF) => None,
                Err(e) => return Err(("check the standard descriptors", io::Error::from(e))),
            };
            standard_ok(fd, kind)
                .map_err(|e| ("check the standard descriptors", io::Error::other(e)))?;
        }
        Ok(())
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

    /// What is left after the drop: each of `sets` that is not empty,
    /// each of the `known` capabilities still in the bounding or the
    /// ambient set (or whose place there cannot be read), and
    /// `no_new_privs` where it is not set. Empty where the tool will run
    /// with no capability.
    pub(crate) fn remaining(
        known: u32,
        sets: CapabilitySets,
        bounding: impl Fn(u32) -> Result<bool, Errno>,
        ambient: impl Fn(u32) -> Result<bool, Errno>,
        no_new_privs: bool,
    ) -> Vec<String> {
        let mut left = Vec::new();
        for (name, set) in [
            ("effective", sets.effective),
            ("permitted", sets.permitted),
            ("inheritable", sets.inheritable),
        ] {
            if !set.is_empty() {
                left.push(format!("{name} {:#x}", set.bits()));
            }
        }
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
        descriptors()?;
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
        // SAFETY: namespace flags alone, and this program has started no
        // thread: no file descriptor table is unshared. NEWPID makes the
        // namespace of this program's children, not its own.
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
            let target = format!("{ROOT}/dev/{name}");
            File::create(&target).map_err(io_at("make the nodes' places"))?;
            mount_bind(staged.as_str(), target.as_str()).map_err(at("bind the nodes"))?;
        }
        put(tool, &format!("{ROOT}/reguid"), 0o500, "put the tool")?;
        put(
            config,
            &format!("{ROOT}/config"),
            0o400,
            "put the configuration",
        )?;
        pivot_root(ROOT, format!("{ROOT}/.old").as_str()).map_err(at("pivot_root"))?;
        chdir("/").map_err(at("chdir /"))?;
        unmount("/.old", UnmountFlags::DETACH).map_err(at("detach the old root"))?;
        std::fs::remove_dir("/.old").map_err(io_at("remove the old root's place"))?;
        // The bounding set first: dropping from it needs CAP_SETPCAP,
        // which the next steps take away.
        let known = drop_bounding(|n| remove_capability_from_bounding_set(cap(n)))
            .map_err(|e| ("drop from the bounding set", io::Error::other(e)))?;
        clear_ambient_capability_set().map_err(at("clear the ambient set"))?;
        let none = CapabilitySets {
            effective: CapabilitySet::empty(),
            permitted: CapabilitySet::empty(),
            inheritable: CapabilitySet::empty(),
        };
        set_capabilities(None, none).map_err(at("drop the capabilities"))?;
        set_no_new_privs(true).map_err(at("no_new_privs"))?;
        let sets = capabilities(None).map_err(at("read the capabilities"))?;
        let nnp = no_new_privs().map_err(at("read no_new_privs"))?;
        let left = remaining(
            known,
            sets,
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
        // SAFETY: the closure runs in the child between fork and exec;
        // it makes two system calls (prctl, then poll with no wait) and
        // allocates nothing, which is async-signal-safe.
        unsafe {
            tool.pre_exec(move || {
                set_parent_process_death_signal(Some(Signal::KILL)).map_err(io::Error::from)?;
                let mut fds = [PollFd::new(&me, PollFlags::IN)];
                let now = Timespec {
                    tv_sec: 0,
                    tv_nsec: 0,
                };
                poll(&mut fds, Some(&now)).map_err(io::Error::from)?;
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
        let good = argv(&["/t", "259:3", "/c", "1", "2", "new"]);
        assert_eq!(
            parse(&good),
            Ok(Args {
                tool: "/t".into(),
                major: 259,
                minor: 3,
                config: "/c".into(),
                rest: ["1".into(), "2".into(), "new".into()],
            })
        );
        assert_eq!(
            parse(&argv(&["/t", "4294967295:0", "/c", "1", "2", "n"])).map(|a| a.major),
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
            let e = parse(&argv(&["/t", dev, "/c", "1", "2", "n"])).expect_err(dev);
            assert!(e.contains("is not MAJOR:MINOR"), "{dev}: {e}");
        }
        assert!(parse(&argv(&["t", "1:2", "/c", "1", "2", "n"])).is_err());
        assert!(parse(&argv(&["/t", "1:2", "c", "1", "2", "n"])).is_err());
        assert!(parse(&argv(&["/t", "1:2", "/c", "1", "2"])).is_err());
        assert!(parse(&argv(&["/t", "1:2", "/c", "1", "2", "n", "x"])).is_err());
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
    use rustix::thread::{CapabilitySet, CapabilitySets};

    use rustix::fs::FileType;

    use super::launch::{drop_bounding, ended, remaining, standard_ok};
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
    fn the_tool_is_started_only_with_no_capability_left() {
        let none = CapabilitySets {
            effective: CapabilitySet::empty(),
            permitted: CapabilitySet::empty(),
            inheritable: CapabilitySet::empty(),
        };
        let no = |_: u32| Ok(false);
        assert!(remaining(41, none, no, no, true).is_empty());
        let mut one = none;
        one.permitted = CapabilitySet::SYS_ADMIN;
        assert_eq!(remaining(41, one, no, no, true), ["permitted 0x200000"]);
        let mut eff = none;
        eff.effective = CapabilitySet::MKNOD;
        eff.inheritable = CapabilitySet::KILL;
        assert_eq!(
            remaining(41, eff, no, no, true),
            ["effective 0x8000000", "inheritable 0x20"]
        );
        assert_eq!(
            remaining(41, none, |n| Ok(n == 40), no, true),
            ["bounding 40"]
        );
        assert_eq!(remaining(41, none, no, |n| Ok(n == 0), true), ["ambient 0"]);
        assert_eq!(
            remaining(
                41,
                none,
                |n| if n == 3 { Err(Errno::INVAL) } else { Ok(false) },
                no,
                true
            ),
            ["bounding 3 unread: Invalid argument (os error 22)"]
        );
        assert_eq!(remaining(41, none, no, no, false), ["no_new_privs unset"]);
        // Only the capabilities the kernel knows are asked.
        assert!(remaining(41, none, |n| Ok(n >= 41), no, true).is_empty());
    }

    #[test]
    fn the_standard_descriptors_are_pipes_character_devices_or_files() {
        for kind in [
            FileType::Fifo,
            FileType::CharacterDevice,
            FileType::RegularFile,
        ] {
            assert_eq!(standard_ok(0, Some(kind)), Ok(()), "{kind:?}");
        }
        for kind in [
            FileType::Directory,
            FileType::Socket,
            FileType::BlockDevice,
            FileType::Symlink,
            FileType::Unknown,
        ] {
            let e = standard_ok(1, Some(kind)).expect_err("refused");
            assert!(e.starts_with("descriptor 1 is a "), "{e}");
        }
        assert_eq!(
            standard_ok(2, None),
            Err("descriptor 2 is closed".to_string())
        );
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
