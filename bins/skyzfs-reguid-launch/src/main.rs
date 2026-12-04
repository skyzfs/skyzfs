//! `skyzfs-reguid-launch`: runs the offline GUID tool in the private
//! mount namespace of design §5.4 ("The offline session can open the
//! clone and nothing else").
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
//! 1. opens TOOL and CONFIG, both regular files, on the host;
//! 2. leaves the host's mount namespace (`unshare(CLONE_NEWNS)`) and
//!    makes every mount in its own private, so that nothing it mounts
//!    is seen outside it;
//! 3. mounts a tmpfs over `/tmp`, inside it, and in that a staging
//!    tmpfs (`nosuid,noexec`) where it makes three device nodes from
//!    their numbers: the clone's, and the two random devices libzpool
//!    opens (1:8 and 1:9). No path of the host's `/dev` is used;
//! 4. mounts the new root, a tmpfs `nosuid,nodev`, and puts in it the
//!    tool (`/reguid`, mode 0500), the configuration (`/config`, 0400)
//!    and empty files under `/dev` over which the three nodes are bound:
//!    a bind mount keeps its source's flags, so those three open, and a
//!    node made on the root itself would not (the reguid rig's chroot,
//!    `tests/kernel/reguid-rig.sh`, does the same with the host's
//!    nodes);
//! 5. makes that tmpfs the root (`pivot_root`) and detaches the old
//!    root, the staging tmpfs with it: no `/dev`, `/proc` or `/sys` of
//!    the host is inside;
//! 6. drops `CAP_MKNOD` and `CAP_SYS_ADMIN` from its bounding set and
//!    from its effective, permitted and inheritable sets, and sets
//!    `no_new_privs`, so that neither the tool nor anything it could
//!    start can make a node or mount;
//! 7. executes `/reguid run /config MAJOR:MINOR EXPECTED NEW NAME` with
//!    an empty environment. The tool's own exit status and lines are
//!    then the program's.
//!
//! Exit: the tool's (0 done, 1 refused or failed, 2 usage); this
//! program's own: 2 a usage error, nothing done; 3 the namespace was
//! not made, the tool not run. On 3 it prints one line on standard
//! output in the tool's form, `launch\tfailed\tSTEP: ERROR`, so that a
//! reader of the tool's lines quotes it, and the same on standard
//! error. Linux only.
//!
//! The one `unsafe` call is `unshare` (rustix 1.1 marks it so because
//! `CLONE_FILES` can break other threads' file descriptors): it is
//! called with `CLONE_NEWNS` alone, by a program that has started no
//! thread.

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
        // run returns only on an error: on success the tool replaced
        // this program.
        Err((step, e)) => {
            println!("launch\tfailed\t{step}: {e}");
            eprintln!("skyzfs-reguid-launch: {step}: {e}");
            ExitCode::from(3)
        }
    }
}

#[cfg(target_os = "linux")]
mod launch {
    use std::ffi::CStr;
    use std::fs::File;
    use std::io;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    use std::os::unix::process::CommandExt;
    use std::path::Path;

    use rustix::fs::{makedev, mknodat, FileType, Mode, CWD};
    use rustix::mount::{
        mount, mount_bind, mount_change, unmount, MountFlags, MountPropagationFlags, UnmountFlags,
    };
    use rustix::process::{chdir, pivot_root};
    use rustix::thread::{
        capabilities, remove_capability_from_bounding_set, set_capabilities, set_no_new_privs,
        CapabilitySet, UnshareFlags,
    };

    use super::Args;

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

    /// Makes the namespace and executes the tool in it; returns only on
    /// an error.
    pub fn run(a: &Args) -> Result<std::convert::Infallible, Failed> {
        let tool = open_file(&a.tool, "open TOOL")?;
        let config = open_file(&a.config, "open CONFIG")?;
        if !Path::new(BASE).is_dir() {
            return Err((
                "base",
                io::Error::other(format!("{BASE} is not a directory")),
            ));
        }
        // SAFETY: CLONE_NEWNS alone, and this program has started no
        // thread: no file descriptor table is unshared.
        unsafe { rustix::thread::unshare_unsafe(UnshareFlags::NEWNS) }.map_err(at("unshare"))?;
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
            c"mode=0755",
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
        for cap in [CapabilitySet::MKNOD, CapabilitySet::SYS_ADMIN] {
            remove_capability_from_bounding_set(cap).map_err(at("drop from the bounding set"))?;
        }
        let mut sets = capabilities(None).map_err(at("read the capabilities"))?;
        let drop = CapabilitySet::MKNOD | CapabilitySet::SYS_ADMIN;
        sets.effective.remove(drop);
        sets.permitted.remove(drop);
        sets.inheritable.remove(drop);
        set_capabilities(None, sets).map_err(at("drop the capabilities"))?;
        set_no_new_privs(true).map_err(at("no_new_privs"))?;
        let dev = format!("{}:{}", a.major, a.minor);
        let e = std::process::Command::new("/reguid")
            .arg0("/reguid")
            .args(["run", "/config", dev.as_str()])
            .args(&a.rest)
            .env_clear()
            .current_dir("/")
            .exec();
        Err(("exec the tool", e))
    }
}

#[cfg(not(target_os = "linux"))]
mod launch {
    use super::Args;

    pub fn run(_: &Args) -> Result<std::convert::Infallible, (&'static str, std::io::Error)> {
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
}
