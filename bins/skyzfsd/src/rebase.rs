//! `rebase` (M3.8 Q8): the operator's way out of a `cache` volume's stop
//! for want of a descent (`no_descent`: head is neither the present
//! map's base nor the commit of its pending cut on that base). This
//! version discards (`--discard-local`) and runs offline only.
//!
//! What it checks, in this order, each refusal changing nothing:
//!
//! | What was found | Exit status |
//! |---|---|
//! | no volume in the directory, or not a `cache` volume | 1, 2 |
//! | a daemon holds the volume's lock, after 2 s of trying | 5 |
//! | a device under this boot's recorded number: a live server, one waiting for a server, or one deleted and still held open | 5 |
//! | a rebase begun (`rebase.record`): without `--yes`, or `--onto` not its head | 2 |
//! | head descends from the base, or is its pending cut's commit | 12 |
//! | head's row cannot be read | 2 |
//! | no `--yes` (the dry run: what is read is printed) | 2 |
//! | `--onto` is not head as read now | 2 |
//! | object storage or the disk fails | 1 |
//!
//! The base and the pending cut are read from the stored present map
//! (`present.map`), not from the status file, which is the last serve's.
//! Head, head's parent and the row are read from object storage, without
//! the lease, and judged with `check::descent`. Then the discard's steps
//! R1 to R6 (`skyzfs_local::inplace::rebase`): the record of the rebase
//! (the approved head and row, and who stated the pool exported), the
//! header marked begun, a new start token, the map emptied onto the
//! approved head and marked rebased, the image punched, the record
//! removed. A rebase that finds its record runs the steps again from
//! the first after it, once `--onto` names the recorded head.
//!
//! Nothing is written to object storage. The pool's export is the
//! caller's statement (`--pool-exported`); what this daemon checks is
//! what it owns, as `detach` does: the lock and the device.

use std::fmt::Write as _;
use std::ops::ControlFlow;
use std::time::Duration;

use skynbd_refs::{Lease, RefStore};
use skynbd_store::ObjectStore;
use skynbd_types::CommitHash;
use skyzfs_local::fs::{FsDir, FsLock};
use skyzfs_local::inplace::rebase::{
    self, begin, finish, read_record, Discarded, Mode, NotStored, Record, Stated, Step, Stored,
};
use skyzfs_local::inplace::{self, Approved, ApprovedRow, PendingCut, RebaseMark};
use skyzfs_ublk::lifecycle::{self, Control, DeviceState};
use skyzfs_ublk::records::Files;
use skyzfs_upload::check::{descent, Descent};
use skyzfs_upload::local::CacheBase;
use skyzfs_upload::remote::Remote as _;
use skyzfs_upload::{EngineRemote, Row};

use crate::cli::{Exit, Rebasing, Volume};
use crate::commands::{Output, LOCK_PAUSE, LOCK_RETRIES};
use crate::remote::Remote;

/// How long object storage is given to answer the look.
pub const LOOK_LIMIT: Duration = Duration::from_secs(30);

/// What object storage says of the volume, read without the lease.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Looked {
    /// Head's commit.
    pub head: CommitHash,
    /// The parent head's commit records; `None` for a first commit.
    pub head_parent: Option<CommitHash>,
    /// The row's bytes; `None` where there is none.
    pub row: Option<Vec<u8>>,
    /// The volume's lease; `None` where there is none.
    pub lease: Option<Lease>,
}

/// [`look`] on a runtime of its own, ended at [`LOOK_LIMIT`].
pub fn look_within(remote: &Remote) -> Result<Looked, String> {
    crate::upload::within(LOOK_LIMIT, async {
        let (objects, refs) = crate::upload::connect(remote).await;
        look(objects, refs, remote).await
    })
}

/// Head, head's parent, the row and the lease of the volume of `remote`
/// in `store` and `refs`, as the uploader's check reads them
/// ([`skyzfs_upload::Remote::observe`]). Nothing is written.
pub async fn look<S, R>(store: S, refs: R, remote: &Remote) -> Result<Looked, String>
where
    S: ObjectStore + Clone,
    R: RefStore + Clone,
{
    let lease = refs
        .lease_get(remote.id)
        .await
        .map_err(|e| format!("reading the lease of {}: {e}", remote.name))?;
    let mut engine = EngineRemote::new(store, refs, remote.id, crate::upload::engine_config(0));
    let seen = engine
        .observe()
        .await
        .map_err(|e| format!("reading head of {}: {e}", remote.name))?;
    Ok(Looked {
        head: seen.head,
        head_parent: seen.head_parent,
        row: seen.row,
        lease,
    })
}

/// Defects of [`rebase`] a test plants, one bit each, to see that a test
/// catches it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Mutants(pub(crate) u8);

impl Mutants {
    /// `--onto` is not compared with head as read.
    pub(crate) const ONTO_NOT_COMPARED: u8 = 1 << 0;
    /// Head that descends from the base is rebased all the same.
    pub(crate) const NO_DESCENT_CHECK: u8 = 1 << 1;
    /// A device under the recorded number is not looked for.
    pub(crate) const DEVICE_NOT_CHECKED: u8 = 1 << 2;
    /// A rebase found begun is ended onto whatever `--onto` says.
    pub(crate) const RECORD_HEAD_NOT_COMPARED: u8 = 1 << 3;
    /// A row that cannot be read is approved as no row.
    pub(crate) const UNREADABLE_ROW_TAKEN: u8 = 1 << 4;

    fn has(self, bit: u8) -> bool {
        self.0 & bit != 0
    }
}

/// `rebase`: see the [module documentation](self). `look` reads object
/// storage ([`look_within`]); `reached` is told each step of the
/// discard, and may break off after it (the test hook
/// `--kill-at-rebase`).
pub fn rebase(
    rebasing: &Rebasing,
    control: &mut dyn Control,
    boot: [u8; 16],
    look: impl FnOnce(&Remote) -> Result<Looked, String>,
    reached: rebase::Reached<'_>,
) -> Output {
    rebase_with(rebasing, control, boot, look, reached, Mutants::default())
}

pub(crate) fn rebase_with(
    rebasing: &Rebasing,
    control: &mut dyn Control,
    boot: [u8; 16],
    look: impl FnOnce(&Remote) -> Result<Looked, String>,
    reached: rebase::Reached<'_>,
    mutants: Mutants,
) -> Output {
    match rebase_or(rebasing, control, boot, look, reached, mutants) {
        Ok(output) | Err(output) => output,
    }
}

fn said(exit: Exit, err: impl std::fmt::Display) -> Output {
    Output {
        exit,
        out: String::new(),
        err: format!("skyzfsd: rebase: {err}\n"),
    }
}

fn rebase_or(
    rebasing: &Rebasing,
    control: &mut dyn Control,
    boot: [u8; 16],
    look: impl FnOnce(&Remote) -> Result<Looked, String>,
    reached: rebase::Reached<'_>,
    mutants: Mutants,
) -> Result<Output, Output> {
    let Volume { dir: path, .. } = &rebasing.volume;
    let mut records = crate::commands::files(&rebasing.volume, boot)?;
    let dir =
        FsDir::new(path).map_err(|e| said(Exit::Error, format!("{}: {e}", path.display())))?;
    // Offline only: the lock first, for the whole command.
    let _lock = locked(&dir)?;
    if !mutants.has(Mutants::DEVICE_NOT_CHECKED) {
        no_device(control, &mut records)?;
    }
    let stored = match rebase::stored(&dir) {
        Ok(stored) => stored,
        Err(NotStored::NotCache) => {
            return Err(said(
                Exit::Usage,
                format!(
                    "{}: not a cache volume: only a cache volume stops for want of a descent. \
                     Nothing was done",
                    path.display()
                ),
            ))
        }
        Err(NotStored::Other(why)) => {
            return Err(said(Exit::Error, format!("{}: {why}", path.display())))
        }
    };
    let record = read_record(&dir).map_err(|why| said(Exit::Error, why))?;
    if let Some(record) = record {
        return again(rebasing, &dir, &stored, &record, reached, mutants);
    }
    if matches!(stored.mark, Some(RebaseMark::Begun(_))) {
        // R6 removes the record only after R4 marked the map rebased.
        return Err(said(
            Exit::Error,
            "the present map says a rebase has begun, and there is no record of it: nothing \
             this daemon wrote leaves that. Nothing was done",
        ));
    }
    let remote = crate::remote::read(path)
        .map_err(|why| said(Exit::Error, why))?
        .ok_or_else(|| {
            said(
                Exit::Error,
                "the volume has no place in object storage (no file remote). Nothing was done",
            )
        })?;
    let looked = look(&remote).map_err(|why| said(Exit::Error, why))?;
    let row = Row::of(looked.row.as_deref());
    let cache = CacheBase {
        base: stored.base,
        pending: stored.pending,
        rebased: None,
    };
    let descends = descent(&cache, &row, looked.head, looked.head_parent);
    if descends != Descent::None && !mutants.has(Mutants::NO_DESCENT_CHECK) {
        return Err(said(
            Exit::NoStop,
            format!(
                "head {} descends from the base, or is its pending cut's commit, which the next \
                 start advances to: nothing to rebase. Nothing was done",
                hex(&looked.head)
            ),
        ));
    }
    let approved_row = match &row {
        Row::Absent => None,
        Row::Named(named) => Some(ApprovedRow {
            cut: named.cut,
            commit: named.commit,
            token: named.token,
        }),
        Row::Unreadable(e) if !mutants.has(Mutants::UNREADABLE_ROW_TAKEN) => {
            return Err(said(
                Exit::Usage,
                format!(
                    "head's row cannot be read ({e}): no rule would upload under it. Nothing \
                     was done"
                ),
            ))
        }
        Row::Unreadable(_) => None,
    };
    if !rebasing.yes {
        return Ok(dry_run(rebasing, &stored, &looked, &row));
    }
    let onto = rebasing.onto.unwrap_or([0; 32]);
    if onto != looked.head && !mutants.has(Mutants::ONTO_NOT_COMPARED) {
        return Err(said(
            Exit::Usage,
            format!(
                "head is {} now, not the --onto given ({}): it moved since. Nothing was done",
                hex(&looked.head),
                hex(&onto)
            ),
        ));
    }
    let record = Record {
        identity: stored.volume.identity,
        mode: Mode::Discard,
        old_base: stored.base,
        old_pending: stored.pending,
        approved: Approved {
            head: looked.head,
            row: approved_row,
        },
        stated: rebasing.stated,
    };
    if !begin(&dir, &record, reached).map_err(|e| {
        said(
            Exit::Error,
            format!("writing the record of the rebase: {e}"),
        )
    })? {
        return Ok(stopped(Step::Record));
    }
    finished(&dir, &stored, &record, reached)
}

/// A rebase whose record was found: ended with `--yes` and `--onto` its
/// head, else refused.
fn again(
    rebasing: &Rebasing,
    dir: &FsDir,
    stored: &Stored,
    record: &Record,
    reached: rebase::Reached<'_>,
    mutants: Mutants,
) -> Result<Output, Output> {
    let head = hex(&record.approved.head);
    let named = rebasing.onto == Some(record.approved.head)
        || (rebasing.onto.is_some() && mutants.has(Mutants::RECORD_HEAD_NOT_COMPARED));
    if !rebasing.yes || !named {
        return Err(said(
            Exit::Usage,
            format!(
                "a rebase onto {head} ({}) has begun and not ended: run it again with --onto \
                 {head} --yes. Nothing was done",
                record.mode.name()
            ),
        ));
    }
    finished(dir, stored, record, reached)
}

fn finished(
    dir: &FsDir,
    stored: &Stored,
    record: &Record,
    reached: rebase::Reached<'_>,
) -> Result<Output, Output> {
    match finish(dir, record, reached).map_err(|why| said(Exit::Error, why))? {
        Discarded::Stopped(step) => Ok(stopped(step)),
        Discarded::Done { punched } => {
            let mut out = format!(
                "rebased onto {}: discarded {} bytes of held cuts' copies and {} present bytes",
                hex(&record.approved.head),
                stored.copies_bytes,
                stored.present_bytes
            );
            if !punched {
                out.push_str(
                    "; the file system cannot deallocate, and the image keeps its blocks, which \
                     are never read again",
                );
            }
            Ok(Output {
                exit: Exit::Done,
                out: format!("{out}\n"),
                err: String::new(),
            })
        }
    }
}

/// The discard broke off after `step` (only the test hook breaks off).
fn stopped(step: Step) -> Output {
    said(
        Exit::Error,
        format!(
            "stopped after step {}: run the rebase again to end it",
            step.name()
        ),
    )
}

/// The volume's lock, tried again for 2 s; exit 5 while a daemon has it.
fn locked(dir: &FsDir) -> Result<FsLock, Output> {
    let mut tries = 0;
    loop {
        match inplace::lock(dir) {
            Ok(lock) => return Ok(lock),
            Err(inplace::OpenError::Locked) if tries < LOCK_RETRIES => {
                tries += 1;
                std::thread::sleep(LOCK_PAUSE);
            }
            Err(inplace::OpenError::Locked) => {
                return Err(said(
                    Exit::RefusedHeld,
                    "a daemon holds this volume: stop it first. Nothing was done",
                ))
            }
            Err(e) => return Err(said(Exit::Error, format!("locking the volume: {e}"))),
        }
    }
}

/// Exit 5 where any device sits under this boot's recorded number.
fn no_device(control: &mut dyn Control, records: &mut Files) -> Result<(), Output> {
    let mut control = control;
    let located = lifecycle::locate(&mut control, records)
        .map_err(|e| said(Exit::Error, format!("finding the volume's device: {e}")))?;
    let Some(located) = located else {
        return Ok(());
    };
    let n = located.number;
    let why = match located.state {
        DeviceState::Live => format!("a server is live on /dev/ublkb{n}: stop it first"),
        DeviceState::Waiting => {
            format!("/dev/ublkb{n} waits for a server: export the pool and detach the volume first")
        }
        DeviceState::Dead => format!(
            "device {n} is still under this boot's recorded number (deleted, and held open by a \
             pool that was not exported?): export the pool and detach the volume first"
        ),
    };
    Err(said(Exit::RefusedHeld, format!("{why}. Nothing was done")))
}

/// The dry run: what is read, one `key value` per line, and exit 2.
fn dry_run(rebasing: &Rebasing, stored: &Stored, looked: &Looked, row: &Row) -> Output {
    let mut out = String::new();
    let mut line = |key: &str, value: &str| {
        let _ = writeln!(out, "{key} {value}");
    };
    line("head", &hex(&looked.head));
    line(
        "head_parent",
        &looked
            .head_parent
            .map_or_else(|| "none".into(), |p| hex(&p)),
    );
    line("base", &hex(&stored.base));
    line("pending", &pending_said(stored.pending));
    line("row", &row_said(row));
    line(
        "lease",
        &looked.lease.as_ref().map_or_else(
            || "none".into(),
            |lease| {
                format!(
                    "holder={} epoch={} expires_unix_ms={}",
                    lease.holder, lease.epoch, lease.expires_at_ms
                )
            },
        ),
    );
    line("held_copies_bytes", &stored.copies_bytes.to_string());
    line("present_bytes", &stored.present_bytes.to_string());
    let stated = match rebasing.stated {
        Stated::Operator => "--pool-exported",
        Stated::Agent => "--pool-exported=agent",
    };
    line(
        "approve",
        &format!(
            "skyzfsd rebase --dir {} --run-dir {} --discard-local {stated} --onto {} --yes",
            rebasing.volume.dir.display(),
            rebasing.volume.run_dir.display(),
            hex(&looked.head)
        ),
    );
    Output {
        exit: Exit::Usage,
        out,
        err: "skyzfsd: rebase: a dry run: nothing was changed. --yes with --onto head discards \
              what this node holds of the volume\n"
            .into(),
    }
}

fn pending_said(pending: Option<PendingCut>) -> String {
    match pending {
        None => "none".into(),
        Some(p) => format!(
            "state={} number={} group={} token={}",
            hex(&p.cut.state),
            p.cut.number,
            p.cut.group,
            p.token.map_or_else(|| "none".into(), |t| hex(&t))
        ),
    }
}

fn row_said(row: &Row) -> String {
    match row {
        Row::Absent => "absent".into(),
        Row::Unreadable(e) => format!("unreadable ({e})"),
        Row::Named(named) => format!(
            "state={} number={} group={} commit={} token={}",
            hex(&named.cut.state),
            named.cut.number,
            named.cut.group,
            named.commit.map_or_else(|| "none".into(), |c| hex(&c)),
            named.token.map_or_else(|| "none".into(), |t| hex(&t))
        ),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// What the daemon's discard is told at each step: in a build with the
/// test hooks, `kill_at` (`--kill-at-rebase STEP`) kills the daemon
/// right after that step, as `kill -9` would (`crate::kill`); else
/// every step goes on.
pub fn reached(kill_at: Option<Step>) -> impl FnMut(Step) -> ControlFlow<()> {
    move |step| {
        #[cfg(all(target_os = "linux", feature = "test-hooks"))]
        if kill_at == Some(step) {
            crate::kill::rebase_killed(step.name());
        }
        #[cfg(not(all(target_os = "linux", feature = "test-hooks")))]
        let _ = (kill_at, step);
        ControlFlow::Continue(())
    }
}

#[cfg(test)]
mod tests;
