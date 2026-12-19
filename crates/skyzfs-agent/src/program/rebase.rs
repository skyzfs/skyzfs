//! `skyzfs-agent rebase` (M3.8 Q8, M3.10): the operator's way out of a
//! `cache` volume's stop for want of a descent (`no_descent`), through
//! `skyzfsd rebase`, once the agent has checked what `skyzfsd` cannot
//! see: that the volume's pool is exported. Two kinds, exactly one named:
//! `--discard-local` (Q8: what this node holds and object storage does
//! not is given up, and the volume becomes head's) and `--keep-local`
//! (M3.10: the volume's content wins, whole; its next commit is a child
//! of head whose tree is what this volume's pool holds). A keep begun
//! and not past the giving up of its held cuts is rolled back by
//! `--keep-local --abort --yes`.
//!
//! ```text
//! skyzfs-agent rebase --volume VOL --run RUN --device DEV --pool POOL --dir DIR
//!                     (--discard-local | --keep-local) [--onto HEAD --yes]
//!                     [--skyzfsd PATH] [KEY]
//! skyzfs-agent rebase --volume VOL --run RUN --device DEV --pool POOL --dir DIR
//!                     --keep-local --abort --yes [--skyzfsd PATH] [KEY]
//! ```
//!
//! `KEY` (M4.5f9) is an encrypted volume's passphrase source, `--slot`
//! and the KDF lock's options, or `--plain` ([`crate::keys`]): a source
//! on standard input or in the environment is read first, before any
//! check (refused: exit 2, nothing done), and `skyzfsd rebase` is given
//! the key's words after its own, the passphrase on its standard input
//! and the source's variable removed from its environment.
//!
//! # What it checks, in this order
//!
//! Each refusal changes nothing and runs no `skyzfsd`.
//!
//! 1. **The record's directory** `DIR` is taken, as every command of the
//!    agent that changes it takes it: exit 8 ([`exit::HELD`]) while
//!    `run` holds it. A record that is corrupt, or another volume's (its
//!    volume is not the id in `VOL/remote`), exits 6 ([`exit::RECORD`]).
//! 2. **No publish under way** in the record, for a discard and for a
//!    keep: one there exits 1 ([`exit::ERROR`]), naming each. Such a
//!    publish's snapshot may exist only in the history the discard drops;
//!    a keep gives up the held cuts and the state its request counts in,
//!    so it could never settle as asked (the M3.10 plan, "What stays
//!    refused": a later package may carry publishes over). The operator
//!    ends each one first, while the volume still serves and the pool is
//!    imported, with `skyzfs-agent recover --name T --give-up`: the stop
//!    refuses every request of the daemon's (`refused stopped`), so the
//!    give-up looks `snap/T` up and ends at once ("`recover` during the
//!    stop", below). **An abort is not refused for it**: the abort loses
//!    nothing (it rolls the keep back to the volume as it was, held cuts
//!    and all), and it is the way back to a volume that serves, where
//!    the publish can be given up; refusing it would leave only
//!    `skyzfsd` by hand.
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
//!    The pool is checked for an abort too: it is offline as the keep
//!    is.
//! 4. Only then is `skyzfsd rebase --dir VOL --run-dir RUN
//!    (--discard-local | --keep-local) --pool-exported=agent [--onto
//!    HEAD] [--yes]` run (`PATH`, `skyzfsd` by default), within
//!    [`SKYZFSD_LIMIT`] for a discard, an abort and a keep's dry run and
//!    [`KEEP_LIMIT`] for a keep with `--yes`: the
//!    `=agent` form is the agent's statement that the pool is exported,
//!    which `skyzfsd` records in `rebase.record`. The bare
//!    `--pool-exported`, given to `skyzfsd` by hand, is the operator's
//!    statement, unchecked; the agent's form is the supported one. An
//!    abort runs `skyzfsd rebase --dir VOL --run-dir RUN --keep-local
//!    --abort --yes` within [`SKYZFSD_LIMIT`], as `skyzfsd`'s usage
//!    names it: it writes no record, so it is asked no statement.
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
//! ([`exit::NO_STOP`]); 0, 1 and 2 stay; 17 and 18, a keep's, stay with
//! the same meaning ([`exit::OLD_BASE`]: the old base cannot be read;
//! [`exit::NO_SPACE`]: not enough free space); so do 19 and 20
//! (M4.5f9: [`exit::DOES_NOT_OPEN`], the passphrase does not open the
//! volume, not 16 "nothing to rebase"; [`exit::REFS_REFUSED`], the
//! volume's refs refused by its `refs.mark`, see `skyzfsd accept-refs`;
//! nothing was done on either); any other status, a
//! signal, a run past its limit or a program that cannot be run is 1. A
//! dry run (no `--yes`) is `skyzfsd`'s 2, and so the agent's: what
//! `skyzfsd` read and what a discard would lose (`held_copies_bytes`,
//! `present_bytes`), or what a keep would fetch and cost
//! (`absent_bytes`, `first_cut_upload_bytes`, `free_needed_bytes`,
//! `free_found_bytes`, `chain_to_ancestor`, `history`,
//! `liveness_warning`, `other_writer`), is on standard output. A rebase
//! cut off (1, 17 or 18 once a keep has begun) is ended by the same
//! command run again, or a keep's by its abort: each of its steps can be
//! run again. `skyzfsd`'s output is read once it has ended, so a keep's
//! `keep: batch N firm` lines come all at its end.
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
use crate::keys::Keys;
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
    /// `--discard-local` or `--keep-local`, exactly one.
    pub kind: Kind,
    /// `--abort` (with `--keep-local` and `--yes` only, no `--onto`): the
    /// keep begun is rolled back.
    pub abort: bool,
    /// `--onto`: the head the dry run printed.
    pub onto: Option<[u8; 32]>,
    /// `--yes`: the operator's statement that the rebase (or the abort)
    /// is to be done.
    pub yes: bool,
    /// `--skyzfsd`: the daemon's program.
    pub skyzfsd: String,
    /// The passphrase's source, `--slot` and the KDF lock's options, or
    /// `--plain` ([`crate::keys`], M4.5f9): handed to `skyzfsd rebase`.
    pub keys: Keys,
}

/// The kind of rebase, as named on the command line and passed to
/// `skyzfsd rebase` ([module docs](self)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `--discard-local` (M3.8 Q8): head's content wins.
    Discard,
    /// `--keep-local` (M3.10): the volume's content wins, whole.
    Keep,
}

impl Kind {
    /// Its option, as the agent and `skyzfsd` take it.
    pub fn option(self) -> &'static str {
        match self {
            Kind::Discard => "--discard-local",
            Kind::Keep => "--keep-local",
        }
    }
}

/// How long `skyzfsd rebase` is let run for a discard or an abort: its
/// look at object storage (30 s), its wait for the volume's lock (2 s)
/// and the discard's steps, which rewrite the present map and deallocate
/// the image, or the abort's header and record. Past it, it is killed,
/// and the agent exits 1: every step can be run again, so the same
/// command ends it.
pub const SKYZFSD_LIMIT: Duration = Duration::from_secs(15 * 60);

/// How long `skyzfsd rebase --keep-local --yes` is let run (a dry run, a
/// discard and an abort keep [`SKYZFSD_LIMIT`]): a keep fetches
/// every block the cache never held, which takes as long as the volume
/// is large (an hour is about 100 GiB at 30 MB/s), so a discard's limit
/// would cut most keeps off. Past it, it is killed, and the agent exits
/// 1: the keep's steps can be run again, and a re-run goes on from the
/// blocks the last batch made firm (at most 1 GiB is fetched again).
pub const KEEP_LIMIT: Duration = Duration::from_secs(24 * 60 * 60);

/// Defects of [`rebase`] a test plants, one bit each, to see that a test
/// catches it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Mutants(pub(crate) u16);

impl Mutants {
    /// The pool's check is skipped.
    pub(crate) const POOL_NOT_CHECKED: u16 = 1 << 0;
    /// The pool is matched by its name and the device's path only.
    pub(crate) const GUIDS_NOT_MATCHED: u16 = 1 << 1;
    /// `skyzfsd rebase`'s status is passed through, not mapped.
    pub(crate) const STATUS_PASSED_THROUGH: u16 = 1 << 2;
    /// A publish under way is not refused.
    pub(crate) const UNDER_WAY_TAKEN: u16 = 1 << 3;
    /// The pool's check is skipped for a keep (and its abort) only.
    pub(crate) const KEEP_POOL_NOT_CHECKED: u16 = 1 << 4;
    /// A publish under way is not refused for a keep only.
    pub(crate) const KEEP_UNDER_WAY_TAKEN: u16 = 1 << 5;
    /// `skyzfsd`'s 17 and 18 are mapped to 1, as any other status.
    pub(crate) const KEEP_STATUSES_AS_ERROR: u16 = 1 << 6;
    /// `skyzfsd` is asked `--discard-local` whatever the kind.
    pub(crate) const KIND_NOT_PASSED: u16 = 1 << 7;
    /// The dry run's `approve` line names `--discard-local` whatever the
    /// kind.
    pub(crate) const APPROVE_NAMES_DISCARD: u16 = 1 << 8;
    /// A keep is run within [`SKYZFSD_LIMIT`], as a discard is.
    pub(crate) const KEEP_SHORT_LIMIT: u16 = 1 << 9;
    /// A keep's dry run (no `--yes`) is run within [`KEEP_LIMIT`] too.
    pub(crate) const DRY_RUN_LONG_LIMIT: u16 = 1 << 10;

    fn has(self, bit: u16) -> bool {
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
    // A source on standard input or in the environment is read once,
    // before anything else (the daemon plan's §1.1); refused, exit 2.
    let keyed = match asked.keys.read() {
        Ok(keyed) => keyed,
        Err(e) => {
            say(&format!("{e}. Nothing was done"));
            return exit::USAGE;
        }
    };
    let keep_kind = asked.kind == Kind::Keep;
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
            let taken = mutants.has(Mutants::UNDER_WAY_TAKEN)
                || (keep_kind && mutants.has(Mutants::KEEP_UNDER_WAY_TAKEN));
            if !record.under_way.is_empty() && !asked.abort && !taken {
                let names: Vec<&str> = record.under_way.iter().map(|p| p.name.as_str()).collect();
                let why = match asked.kind {
                    Kind::Discard => "A discard may drop their snapshots",
                    Kind::Keep => {
                        "A keep gives up the held cuts and the state their requests count in, \
                         so they could never settle as asked"
                    }
                };
                say(&format!(
                    "publishes under way: {}. {why}: give each up first, while the volume \
                     still serves and its pool is imported (skyzfs-agent recover --name T \
                     --give-up, with run stopped). Nothing was done",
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
    if !(mutants.has(Mutants::POOL_NOT_CHECKED)
        || (keep_kind && mutants.has(Mutants::KEEP_POOL_NOT_CHECKED)))
    {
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
    let args = skyzfsd_args_with(asked, mutants);
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let limit = if mutants.has(Mutants::KEEP_SHORT_LIMIT) {
        SKYZFSD_LIMIT
    } else if mutants.has(Mutants::DRY_RUN_LONG_LIMIT) && asked.kind == Kind::Keep && !asked.abort {
        KEEP_LIMIT
    } else {
        limit_of(asked)
    };
    let output = match host.run_keyed(
        &asked.skyzfsd,
        &words,
        keyed.stdin(),
        keyed.withheld(),
        limit,
    ) {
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
    let _ = out
        .write_all(said_out(asked, &String::from_utf8_lossy(&output.stdout), mutants).as_bytes());
    let _ = out.flush();
    let _ = err.write_all(&output.stderr);
    let code = if mutants.has(Mutants::STATUS_PASSED_THROUGH) {
        output.code.unwrap_or(exit::ERROR)
    } else {
        exit_of(output.code, mutants)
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
    exit_of(code, Mutants::default())
}

/// [`exit_of_skyzfsd`] with `mutants` planted.
fn exit_of(code: Option<i32>, mutants: Mutants) -> i32 {
    let keep_statuses = !mutants.has(Mutants::KEEP_STATUSES_AS_ERROR);
    match code {
        Some(0) => exit::PUBLISHED,
        Some(2) => exit::USAGE,
        Some(5) => exit::DAEMON_HELD,
        Some(12) => exit::NO_STOP,
        Some(17) if keep_statuses => exit::OLD_BASE,
        Some(18) if keep_statuses => exit::NO_SPACE,
        Some(19) => exit::DOES_NOT_OPEN,
        Some(20) => exit::REFS_REFUSED,
        _ => exit::ERROR,
    }
}

/// How long `skyzfsd rebase` is let run for `asked`: [`KEEP_LIMIT`] for a
/// keep's real run (`--yes`), [`SKYZFSD_LIMIT`] for a discard, an abort
/// and a keep's dry run (a hung dry run must not hold the agent's
/// directory lock for a day).
pub fn limit_of(asked: &Rebase) -> Duration {
    match (asked.kind, asked.abort, asked.yes) {
        (Kind::Keep, false, true) => KEEP_LIMIT,
        _ => SKYZFSD_LIMIT,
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

/// The arguments of `skyzfsd` for `asked`, the key's words last
/// ([`Keys::child_words`]).
pub fn skyzfsd_args(asked: &Rebase) -> Vec<String> {
    skyzfsd_args_with(asked, Mutants::default())
}

/// [`skyzfsd_args`] with `mutants` planted.
fn skyzfsd_args_with(asked: &Rebase, mutants: Mutants) -> Vec<String> {
    let kind = if mutants.has(Mutants::KIND_NOT_PASSED) {
        Kind::Discard
    } else {
        asked.kind
    };
    let mut args = vec![
        "rebase".to_string(),
        "--dir".into(),
        asked.volume.to_string_lossy().into_owned(),
        "--run-dir".into(),
        asked.run.to_string_lossy().into_owned(),
        kind.option().into(),
    ];
    if asked.abort {
        // As `skyzfsd`'s usage names the abort: it writes no record, so
        // it is asked no statement, and it is onto nothing. It reads no
        // object storage and unlocks nothing, but takes the key's words
        // as every rebase does (M4.5f7).
        args.push("--abort".into());
        args.push("--yes".into());
        args.extend(asked.keys.child_words());
        return args;
    }
    args.push("--pool-exported=agent".into());
    if let Some(onto) = asked.onto {
        args.push("--onto".into());
        args.push(hex(&onto));
    }
    if asked.yes {
        args.push("--yes".into());
    }
    args.extend(asked.keys.child_words());
    args
}

/// `skyzfsd rebase`'s standard output, its `approve` line naming this
/// command, of the kind asked, onto the head of its `head` line.
fn said_out(asked: &Rebase, text: &str, mutants: Mutants) -> String {
    let kind = if mutants.has(Mutants::APPROVE_NAMES_DISCARD) {
        Kind::Discard
    } else {
        asked.kind
    };
    let head = text.lines().find_map(|l| l.strip_prefix("head "));
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        match (line.starts_with("approve "), head) {
            (true, Some(head)) => {
                let mut approve = format!(
                    "approve skyzfs-agent rebase --volume {} --run {} --device {} --pool {} \
                     --dir {} {} --onto {head} --yes",
                    asked.volume.display(),
                    asked.run.display(),
                    asked.device,
                    asked.pool,
                    asked.dir.display(),
                    kind.option(),
                );
                if asked.skyzfsd != "skyzfsd" {
                    approve.push_str(&format!(" --skyzfsd {}", asked.skyzfsd));
                }
                // The key's options as the agent was given them: a source
                // by its path or name, never a passphrase (M4.5f9).
                for word in asked.keys.agent_words() {
                    approve.push(' ');
                    approve.push_str(&word);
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
