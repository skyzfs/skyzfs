//! `skyzfs-agent rebase` (M3.8 Q8; the M3 notes, "M3.8 Q8: the operator
//! exit of the stop"): the operator's way out of a `cache` volume's stop
//! for want of a descent (`no_descent`), through `skyzfsd rebase`, once
//! the agent has checked what `skyzfsd` cannot see: that the volume's
//! pool is exported.
//!
//! ```text
//! skyzfs-agent rebase --volume VOL --run RUN --device DEV --pool POOL --dir DIR
//!                     --discard-local [--onto HEAD --yes] [--skyzfsd PATH]
//! ```
//!
//! # What it checks, in this order
//!
//! Each refusal changes nothing and runs no `skyzfsd`.
//!
//! 1. **The record's directory** `DIR` is taken, as every command of the
//!    agent that changes it takes it: exit 8 ([`exit::HELD`]) while
//!    `run` holds it. A record that is corrupt, or another volume's (its
//!    volume is not the id in `VOL/remote`), exits 6 ([`exit::RECORD`]).
//! 2. **No publish under way** in the record: one there exits 1
//!    ([`exit::ERROR`]), naming each. Such a publish's snapshot may exist
//!    only in the history the discard drops. The operator ends each one
//!    first, while the volume still serves and the pool is imported, with
//!    `skyzfs-agent recover --name T --give-up`: the stop refuses every
//!    request of the daemon's (`refused stopped`), so the give-up looks
//!    `snap/T` up and ends at once ("`recover` during the stop", below).
//! 3. **The pool's check** ([`imported_here`]): every imported pool is
//!    read ([`Zfs::imported`]: `zpool list -H -p -o name,guid`, then each
//!    pool's `zpool status -P` and `-P -g`, each within a read's time
//!    limit, since a command on a suspended pool may never return). The
//!    volume's pool is imported where any imported pool
//!    - is named `POOL`, or has the pool GUID the agent enrolled at its
//!      first publish ([`crate::record::Enrolled::pool_guid`]); or
//!    - has, under any name, `DEV` (by its `-P` path, as given) or the
//!      enrolled leaf GUID ([`crate::record::Enrolled::leaf_guid`]) as a
//!      vdev.
//!
//!    The GUIDs find it under another name, and where a deleted device's
//!    path shows as a `by-id` path or as a GUID. A record with no
//!    enrollment (no first publish) is matched by name and path only, and
//!    standard error says so. A pool found, or a read that fails or
//!    passes its limit, exits 14 ([`exit::IMPORTED`]).
//! 4. Only then is `skyzfsd rebase --dir VOL --run-dir RUN
//!    --discard-local --pool-exported=agent [--onto HEAD] [--yes]` run
//!    (`PATH`, `skyzfsd` by default), within [`SKYZFSD_LIMIT`]: the
//!    `=agent` form is the agent's statement that the pool is exported,
//!    which `skyzfsd` records in `rebase.record`. The bare
//!    `--pool-exported`, given to `skyzfsd` by hand, is the operator's
//!    statement, unchecked; the agent's form is the supported one.
//!
//! # Its output and status
//!
//! `skyzfsd rebase`'s standard output is printed on standard output as
//! it is, but for the dry run's `approve` line, which names this command
//! instead (with `--onto` the `head` line's head and `--yes`); its
//! standard error on standard error, then one line that gives its
//! status:
//!
//! ```text
//! skyzfs-agent: rebase: skyzfsd rebase exited with status <n> (agent exit <m>)
//! ```
//!
//! Its status is mapped, not passed through ([`exit_of_skyzfsd`]):
//! `skyzfsd`'s 5 and 12 are the agent's [`exit::PREMISE`] and
//! [`exit::MOVED`], so they become 15 ([`exit::DAEMON_HELD`]) and 16
//! ([`exit::NO_STOP`]); 0, 1 and 2 stay; any other status, a signal, a
//! run past [`SKYZFSD_LIMIT`] or a program that cannot be run is 1. A
//! dry run (no `--yes`) is `skyzfsd`'s 2, and so the agent's: what
//! `skyzfsd` read and what a discard would lose (`held_copies_bytes`,
//! `present_bytes`) is on standard output. A rebase cut off (1) is ended
//! by the same command run again: each of its steps can be run again.
//!
//! # `recover` during the stop (open item (b))
//!
//! Nothing in `recover` changes. While `no_descent` holds, the volume
//! serves and its daemon's uploader has stopped its publishing: every
//! request pending ends `refused stopped`, and every new one is refused
//! so. A publish under way is then given up by any settle on its own
//! (`abandoned <t> stopped`), and `recover --give-up` gives it up at once
//! (`abandoned <t> person`, exit 3): the answer is not one that may pend,
//! so nothing is withdrawn; `snap/<t>` is looked up, its hold released.
//! Once the pool is exported, or the daemon is stopped, a give-up has
//! nothing to look with: the publish stays under way in the record (with
//! the pool exported, `recover` exits 7 at its limit; with the daemon
//! away and the pool imported, the hold is kept until its time, B1 of
//! #149's review), and `rebase` still refuses it. Neither is dropped
//! silently: the operator serves the volume again (it stops again),
//! imports, gives up, and exports.
//!
//! # `run` with no daemon (open item (c))
//!
//! Nothing in `run` changes either. `run` does not start `serve` and
//! does not read its status: a daemon that is not there, whether stopped
//! for the rebase or refused by `serve`'s 13 (a rebase begun), is one
//! that is not there, as before. `serve`'s 13 leaves no failure note,
//! so each round is failed with the daemon's error (its premise or its
//! count cannot be read), begins no publish, takes no snapshot, and
//! `run` goes on at its ticks; once a daemon serves the volume again the
//! rounds go on. `run` holds `DIR`, so `rebase` refuses with 8 while it
//! runs: it is stopped for the rebase in any case.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use skyzfs_control::hex;

use super::exit;
use crate::host::Host;
use crate::record::{Enrolled, Keep, Loaded, OpenError};
use crate::zfs::{Imported, Zfs};

/// `skyzfs-agent rebase`'s options ([module docs](self)).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rebase {
    /// `--volume`: the volume's directory, `skyzfsd`'s `--dir`.
    pub volume: PathBuf,
    /// `--run`: the daemon's run directory, `skyzfsd`'s `--run-dir`.
    pub run: PathBuf,
    /// `--device`: the volume's block device, as a vdev's `-P` path.
    pub device: String,
    /// `--pool`: the pool's name.
    pub pool: String,
    /// `--dir`: the agent's directory of the volume.
    pub dir: PathBuf,
    /// `--onto`: the head the dry run printed.
    pub onto: Option<[u8; 32]>,
    /// `--yes`: the operator's statement that the discard is to be done.
    pub yes: bool,
    /// `--skyzfsd`: the daemon's program.
    pub skyzfsd: String,
}

/// How long `skyzfsd rebase` is let run: its look at object storage
/// (30 s), its wait for the volume's lock (2 s) and the discard's steps,
/// which rewrite the present map and deallocate the image. Past it, it
/// is killed, and the agent exits 1: every step can be run again, so the
/// same command ends it.
pub const SKYZFSD_LIMIT: Duration = Duration::from_secs(15 * 60);

/// Defects of [`rebase`] a test plants, one bit each, to see that a test
/// catches it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Mutants(pub(crate) u8);

impl Mutants {
    /// The pool's check is skipped.
    pub(crate) const POOL_NOT_CHECKED: u8 = 1 << 0;
    /// The pool is matched by its name and the device's path only.
    pub(crate) const GUIDS_NOT_MATCHED: u8 = 1 << 1;
    /// `skyzfsd rebase`'s status is passed through, not mapped.
    pub(crate) const STATUS_PASSED_THROUGH: u8 = 1 << 2;
    /// A publish under way is not refused.
    pub(crate) const UNDER_WAY_TAKEN: u8 = 1 << 3;

    fn has(self, bit: u8) -> bool {
        self.0 & bit != 0
    }
}

/// `rebase` ([module docs](self)): `volume` is the volume's id as
/// `VOL/remote` gives it ([`super::volume_in`]), read only where a
/// record is there; `open` takes the record's directory
/// ([`crate::record::Store::open`]); `zfs` reads the imported pools;
/// `host` runs `skyzfsd`. The exit code.
pub fn rebase<K: Keep, Z: Zfs, H: Host>(
    asked: &Rebase,
    volume: impl FnOnce() -> Result<[u8; 16], String>,
    open: impl FnOnce(&Path) -> Result<K, OpenError>,
    zfs: &mut Z,
    host: &mut H,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    rebase_with(asked, volume, open, zfs, host, out, err, Mutants::default())
}

/// [`rebase`] with `mutants` planted.
#[allow(clippy::too_many_arguments)]
pub(crate) fn rebase_with<K: Keep, Z: Zfs, H: Host>(
    asked: &Rebase,
    volume: impl FnOnce() -> Result<[u8; 16], String>,
    open: impl FnOnce(&Path) -> Result<K, OpenError>,
    zfs: &mut Z,
    host: &mut H,
    out: &mut dyn Write,
    err: &mut dyn Write,
    mutants: Mutants,
) -> i32 {
    let mut say = |text: &str| {
        let _ = writeln!(err, "skyzfs-agent: rebase: {text}");
    };
    let keep = match open(&asked.dir) {
        Ok(keep) => keep,
        Err(e) => {
            say(&format!("{e}. Nothing was done"));
            return match e {
                OpenError::Held(_) => exit::HELD,
                OpenError::Io(_) => exit::ERROR,
            };
        }
    };
    let enrolled = match keep.load() {
        Ok(Loaded::Absent) => None,
        Ok(Loaded::Present(record)) => {
            match volume() {
                Ok(id) if id == record.volume => {}
                Ok(id) => {
                    say(&format!(
                        "{}: the record is of the volume {}, not of {} ({}). Nothing was done",
                        asked.dir.display(),
                        hex(&record.volume),
                        hex(&id),
                        asked.volume.display()
                    ));
                    return exit::RECORD;
                }
                Err(why) => {
                    say(&format!("{why}. Nothing was done"));
                    return exit::ERROR;
                }
            }
            if !record.under_way.is_empty() && !mutants.has(Mutants::UNDER_WAY_TAKEN) {
                let names: Vec<&str> = record.under_way.iter().map(|p| p.name.as_str()).collect();
                say(&format!(
                    "publishes under way: {}. A discard may drop their snapshots: give each up \
                     first, while the volume still serves and its pool is imported \
                     (skyzfs-agent recover --name T --give-up, with run stopped). Nothing was \
                     done",
                    names.join(", ")
                ));
                return exit::ERROR;
            }
            record.enrolled
        }
        Ok(Loaded::Corrupt(why)) => {
            say(&format!(
                "{}: the record is corrupt ({why}), and is kept for a person to judge. Nothing \
                 was done",
                asked.dir.display()
            ));
            return exit::RECORD;
        }
        Err(e) => {
            say(&format!("{}: {e}. Nothing was done", asked.dir.display()));
            return exit::ERROR;
        }
    };
    if !mutants.has(Mutants::POOL_NOT_CHECKED) {
        if enrolled.is_none() {
            say(&format!(
                "the record names no enrolled pool (no first publish): the pool is matched by \
                 its name {} and the device's path {} only",
                asked.pool, asked.device
            ));
        }
        let pools = match zfs.imported() {
            Ok(pools) => pools,
            Err(e) => {
                say(&format!(
                    "the imported pools could not be read ({e}), so the pool may be imported. \
                     Nothing was done"
                ));
                return exit::IMPORTED;
            }
        };
        let guids = if mutants.has(Mutants::GUIDS_NOT_MATCHED) {
            None
        } else {
            enrolled.as_ref()
        };
        let found = imported_here(&pools, &asked.pool, &asked.device, guids);
        if !found.is_empty() {
            say(&format!(
                "the volume's pool is imported: {}. Export it first (zpool export), then stop \
                 the daemon and detach the volume. Nothing was done",
                found.join("; ")
            ));
            return exit::IMPORTED;
        }
    }
    let args = skyzfsd_args(asked);
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = match host.run(&asked.skyzfsd, &words, &[], SKYZFSD_LIMIT) {
        Ok(output) => output,
        Err(e) => {
            say(&format!(
                "{} {}: {e} (a rebase cut off is ended by running it again)",
                asked.skyzfsd,
                args.join(" ")
            ));
            return exit::ERROR;
        }
    };
    let _ = out.write_all(said_out(asked, &String::from_utf8_lossy(&output.stdout)).as_bytes());
    let _ = out.flush();
    let _ = err.write_all(&output.stderr);
    let code = if mutants.has(Mutants::STATUS_PASSED_THROUGH) {
        output.code.unwrap_or(exit::ERROR)
    } else {
        exit_of_skyzfsd(output.code)
    };
    let status = output
        .code
        .map_or_else(|| "a signal".to_string(), |c| format!("status {c}"));
    let _ = writeln!(
        err,
        "skyzfs-agent: rebase: skyzfsd rebase exited with {status} (agent exit {code})"
    );
    code
}

/// The agent's exit code for `skyzfsd rebase`'s status (`None`: ended by
/// a signal; [module docs](self), "Its output and status").
pub fn exit_of_skyzfsd(code: Option<i32>) -> i32 {
    match code {
        Some(0) => exit::PUBLISHED,
        Some(2) => exit::USAGE,
        Some(5) => exit::DAEMON_HELD,
        Some(12) => exit::NO_STOP,
        _ => exit::ERROR,
    }
}

/// What makes the volume's pool imported, one entry for each imported
/// pool in `pools` that is it ([module docs](self), "What it checks",
/// 3): named `pool`, or with `device` among its vdevs; and, where the
/// agent `enrolled` a pool, with its pool GUID, or its leaf GUID among
/// its vdevs. Empty: none is.
pub fn imported_here(
    pools: &[Imported],
    pool: &str,
    device: &str,
    enrolled: Option<&Enrolled>,
) -> Vec<String> {
    let mut found = Vec::new();
    for p in pools {
        let mut why = Vec::new();
        if p.name == pool {
            why.push(format!("it is named {pool}"));
        }
        if let Some(e) = enrolled {
            if p.guid == e.pool_guid {
                why.push(format!("it has the enrolled pool GUID {}", e.pool_guid));
            }
            if p.vdevs.iter().any(|v| v.guid == e.leaf_guid) {
                why.push(format!("it has the enrolled leaf GUID {}", e.leaf_guid));
            }
        }
        if p.vdevs.iter().any(|v| v.name == device) {
            why.push(format!("it has {device} as a vdev"));
        }
        if !why.is_empty() {
            found.push(format!(
                "pool {} (GUID {}): {}",
                p.name,
                p.guid,
                why.join(", ")
            ));
        }
    }
    found
}

/// The arguments of `skyzfsd` for `asked`.
pub fn skyzfsd_args(asked: &Rebase) -> Vec<String> {
    let mut args = vec![
        "rebase".to_string(),
        "--dir".into(),
        asked.volume.to_string_lossy().into_owned(),
        "--run-dir".into(),
        asked.run.to_string_lossy().into_owned(),
        "--discard-local".into(),
        "--pool-exported=agent".into(),
    ];
    if let Some(onto) = asked.onto {
        args.push("--onto".into());
        args.push(hex(&onto));
    }
    if asked.yes {
        args.push("--yes".into());
    }
    args
}

/// `skyzfsd rebase`'s standard output, its `approve` line naming this
/// command, onto the head of its `head` line.
fn said_out(asked: &Rebase, text: &str) -> String {
    let head = text.lines().find_map(|l| l.strip_prefix("head "));
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        match (line.starts_with("approve "), head) {
            (true, Some(head)) => {
                let mut approve = format!(
                    "approve skyzfs-agent rebase --volume {} --run {} --device {} --pool {} \
                     --dir {} --discard-local --onto {head} --yes",
                    asked.volume.display(),
                    asked.run.display(),
                    asked.device,
                    asked.pool,
                    asked.dir.display(),
                );
                if asked.skyzfsd != "skyzfsd" {
                    approve.push_str(&format!(" --skyzfsd {}", asked.skyzfsd));
                }
                approve.push('\n');
                out.push_str(&approve);
            }
            _ => out.push_str(line),
        }
    }
    out
}

#[cfg(test)]
mod tests;
