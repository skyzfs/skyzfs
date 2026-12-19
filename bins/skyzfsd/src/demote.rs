//! `demote` (M3.7, its second part): a `complete` volume made a `cache`
//! volume with every block present, offline, so that a bound can later
//! give blocks back to object storage. The store's side, the rules and
//! the steps are `skyzfs_local::inplace::demote`.
//!
//! What it checks, in this order, each refusal changing nothing:
//!
//! | What was found | Exit status |
//! |---|---|
//! | no volume in the directory | 1 |
//! | a daemon holds the volume's lock, after 2 s of trying | 5 |
//! | a device under this boot's recorded number: a live server, one waiting for a server, or one deleted and still held open | 5 |
//! | a `cache` volume already | 2 |
//! | the volume marked failed | 4 |
//! | its intent map does not show every block uploaded (missing, kept by a start before the last, no committed cut, a region named) | 2 |
//! | `--bound` under the least for the volume's size | 2 |
//! | `zfs_dirty_data_max` cannot be read, where `--bound` is given | 1 |
//! | no place in object storage (no file `remote`) | 1 |
//! | a passphrase source given for a plain volume, none for an encrypted one, or a `refs.mark` of another volume | 2 |
//! | the passphrase does not open the volume's `sb.copy` | 19 |
//! | the refs store expects other refs than the volume's | 1 |
//! | the bucket's refs refused by `refs.mark` (a replayed head; the refusal recorded) | 20 |
//! | object storage does not answer | 1 |
//! | head's row absent, unreadable, naming another cut than the intent map's, or head not the row's commit | 2 |
//! | the disk fails | 1 |
//!
//! An encrypted volume (M4.5f step f7) is unlocked from its `sb.copy`
//! (the process made not dumpable first, the KDF under the node's lock),
//! and head is read through stores sealed under its key, its refs
//! version first judged by the volume's `refs.mark`, read only
//! ([`crate::keyed::judged_head`]): demote adopts head as its base, so a
//! replayed head is refused.
//!
//! Head and its row are read without the lease, as `rebase` reads them.
//! Head is the base only where the row names the cut the intent map
//! names as committed and head is the row's commit: head is then this
//! volume's newest commit, whose content is the image's. Nothing is
//! written to object storage.
//!
//! With `--dry-run` (M3.9's preparation) every check above is made,
//! object storage's included, and nothing is changed: no step is run,
//! the lock is taken and let go. It prints the line the demotion would
//! print, with "would demote" for "demoted", a line that every region
//! will be named and a whole upload follows, eviction waiting for it
//! (M4.2), and a line that nothing was changed, exit 0; a refusal (2, 4 or 5 above) is said as above
//! and ends with 2; where it cannot tell (1 above) it ends with 1.
//!
//! The first step names every region of the intent map (M4.2): head may
//! hold holes of discards over blocks the image still holds, which
//! eviction must not take for what head holds. The next serve's first
//! cut is therefore whole, every block uploaded, and nothing is evicted
//! until that cut is committed and let go.
//!
//! A demotion cut off after one of its steps leaves the volume whole:
//! `complete` before the rename, and the command run again is refused
//! with 2 (every region named) until the volume has been served and a
//! cut taken since has been uploaded (`intent_named 0`), then ends it;
//! `cache` with every block present after. One cut off inside its first
//! step, `token` (the intent map re-stamped under a new start token, the
//! token not yet in `volume.start`), leaves the volume `complete` and
//! the map not kept by the last start: the command run again refuses
//! with 2 and changes nothing, the next serve begins the map anew (in
//! the same boot it takes up the held cuts, so its first cut is a delta;
//! in a later boot that cut is whole), and the command demotes once a
//! cut taken since that serve has been uploaded (`intent_named 0`). The
//! store's module docs say why each is safe.

use std::fmt::Write as _;

use skyzfs_local::fs::{FsDir, FsLock};
use skyzfs_local::inplace::demote::{self, Demoted, Demotion, NotDemotable, Step};
use skyzfs_local::inplace::{self, CommittedCut};
use skyzfs_local::volume::Bound;
use skyzfs_ublk::lifecycle::{self, Control, DeviceState};
use skyzfs_ublk::records::Files;
use skyzfs_upload::Row;

use crate::cli::{Demoting, Exit, Volume};
use crate::commands::{Output, LOCK_PAUSE, LOCK_RETRIES};
use crate::keyed::{KeyRun, Sealed};
use crate::rebase::Looked;
use crate::start::Refused;

/// The dry run's line on what the first step does (M4.2).
pub(crate) const NAMES_EVERY_REGION: &str =
    "every region of the intent map will be named: the next serve uploads every block \
     (a whole cut), and nothing is evicted until that cut is committed";
use crate::remote::Remote;

/// Defects of [`demote`] a test plants, one bit each, to see that a test
/// catches it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Mutants(pub(crate) u8);

impl Mutants {
    /// The row's cut is not compared with the intent map's.
    pub(crate) const ROW_NOT_COMPARED: u8 = 1 << 0;
    /// Head is not compared with the row's commit.
    pub(crate) const HEAD_NOT_COMPARED: u8 = 1 << 1;
    /// A device under the recorded number is not looked for.
    pub(crate) const DEVICE_NOT_CHECKED: u8 = 1 << 2;
    /// `--dry-run` demotes all the same.
    pub(crate) const DRY_RUN_RUNS: u8 = 1 << 3;
    /// `--dry-run` passes a refusal's own status on (4 or 5) instead of
    /// 2.
    pub(crate) const DRY_RUN_KEEPS_STATUS: u8 = 1 << 4;

    fn has(self, bit: u8) -> bool {
        self.0 & bit != 0
    }
}

/// `demote`: see the [module documentation](self). `keys` unlocks an
/// encrypted volume; `look` reads object storage
/// ([`crate::rebase::look_keyed_within`]); `reached` is told each step
/// of the demotion, and may break off after it (the test hook
/// `--kill-at-demote`).
pub fn demote(
    demoting: &Demoting,
    control: &mut dyn Control,
    boot: [u8; 16],
    keys: &mut KeyRun<'_>,
    look: impl FnOnce(&Remote, Option<&Sealed>) -> Result<Looked, Refused>,
    reached: demote::Reached<'_>,
) -> Output {
    demote_with(
        demoting,
        control,
        (boot, keys),
        look,
        reached,
        Mutants::default(),
    )
}

pub(crate) fn demote_with(
    demoting: &Demoting,
    control: &mut dyn Control,
    (boot, keys): ([u8; 16], &mut KeyRun<'_>),
    look: impl FnOnce(&Remote, Option<&Sealed>) -> Result<Looked, Refused>,
    reached: demote::Reached<'_>,
    mutants: Mutants,
) -> Output {
    match demote_or(demoting, control, (boot, keys), look, reached, mutants) {
        Ok(output) => output,
        Err(output) if demoting.dry_run => dry_refused(output, mutants),
        Err(output) => output,
    }
}

/// What `--dry-run` says of a refusal: the refusal as a demotion says
/// it, then that nothing was changed; 2 for any refusal, 1 where it
/// could not tell.
fn dry_refused(mut output: Output, mutants: Mutants) -> Output {
    let exit = output.exit;
    let (verdict, ends) = match exit {
        Exit::Error => (
            "could not tell whether a demotion would succeed",
            Exit::Error,
        ),
        _ => ("a demotion would be refused", Exit::Usage),
    };
    let _ = writeln!(
        output.err,
        "skyzfsd: demote: dry run: {verdict} (it would exit {}); nothing was changed",
        exit.status()
    );
    if !mutants.has(Mutants::DRY_RUN_KEEPS_STATUS) {
        output.exit = ends;
    }
    output
}

fn said(exit: Exit, err: impl std::fmt::Display) -> Output {
    Output {
        exit,
        out: String::new(),
        err: format!("skyzfsd: demote: {err}\n"),
    }
}

fn demote_or(
    demoting: &Demoting,
    control: &mut dyn Control,
    (boot, keys): ([u8; 16], &mut KeyRun<'_>),
    look: impl FnOnce(&Remote, Option<&Sealed>) -> Result<Looked, Refused>,
    reached: demote::Reached<'_>,
    mutants: Mutants,
) -> Result<Output, Output> {
    let refused = |r: Refused| said(r.exit, r.why);
    // The first thing a command given a passphrase does.
    crate::keyed::not_dumpable_if(keys, &demoting.key).map_err(refused)?;
    let Volume { dir: path, .. } = &demoting.volume;
    let mut records = crate::commands::files(&demoting.volume, boot)?;
    let dir =
        FsDir::new(path).map_err(|e| said(Exit::Error, format!("{}: {e}", path.display())))?;
    // Offline only: the lock first, for the whole command.
    let _lock = locked(&dir)?;
    if !mutants.has(Mutants::DEVICE_NOT_CHECKED) {
        no_device(control, &mut records)?;
    }
    let mut err = String::new();
    let found = demotable(&dir, demoting, &mut err).map_err(|refused| {
        let exit = match refused {
            NotDemotable::NotComplete | NotDemotable::NotUploaded(_) => Exit::Usage,
            NotDemotable::Failed => Exit::RefusedFailed,
            NotDemotable::Other(_) => Exit::Error,
        };
        said(
            exit,
            format!("{}: {refused}. Nothing was done", path.display()),
        )
    })?;
    let bound = demoting
        .bound
        .map(|bytes| {
            let dirty_data_max = crate::bound::read_dirty_data_max(&demoting.dirty_data_max)
                .map_err(|why| said(Exit::Error, format!("{why}. Nothing was done")))?;
            let bound = Bound {
                bytes,
                dirty_data_max,
            };
            crate::bound::fit("demote", found.volume.size, bound)
                .map_err(|why| said(Exit::Usage, why.trim_start_matches("skyzfsd demote: ")))?;
            Ok(bound)
        })
        .transpose()?;
    let remote = crate::remote::read(path)
        .map_err(|why| said(Exit::Error, why))?
        .ok_or_else(|| {
            said(
                Exit::Error,
                "the volume has no place in object storage (no file remote): a cache volume \
                 reads what it does not hold from there. Nothing was done",
            )
        })?;
    let sealed =
        crate::keyed::volume_key(keys, path, &demoting.key, "demote", &remote).map_err(refused)?;
    let looked = look(&remote, sealed.as_ref()).map_err(refused)?;
    let row = Row::of(looked.row.as_deref());
    head_is_the_cut(&row, looked.head, found.committed, mutants)
        .map_err(|why| said(Exit::Usage, format!("{why}. Nothing was done")))?;
    let demotion = Demotion {
        base: looked.head,
        bound,
    };
    if demoting.dry_run && !mutants.has(Mutants::DRY_RUN_RUNS) {
        return Ok(Output {
            exit: Exit::Done,
            out: format!(
                "would demote to cache: {}\n{NAMES_EVERY_REGION}\n\
                 dry run: every check passed; nothing was changed\n",
                demoted_line(&looked.head, &found, bound)
            ),
            err,
        });
    }
    let ended = run(&dir, &found, &demotion, reached, demoting)
        .map_err(|e| said(Exit::Error, format!("demoting the volume: {e}")))?;
    match ended {
        Demoted::Stopped(step) => {
            let mut output = said(
                Exit::Error,
                format!(
                    "stopped after step {}: the volume is complete or cache, whole either way; \
                     while it is complete, serve it until a cut is uploaded (intent_named 0), \
                     then run demote again",
                    step.name()
                ),
            );
            output.err.insert_str(0, &err);
            Ok(output)
        }
        Demoted::Done => Ok(Output {
            exit: Exit::Done,
            out: format!(
                "demoted to cache: {}\n",
                demoted_line(&looked.head, &found, bound)
            ),
            err,
        }),
    }
}

/// What the demotion's line says after "demoted to cache: ": the base,
/// the blocks present and the bound, with a bound what the first start
/// will find ([`first_start_said`]).
fn demoted_line(base: &[u8; 32], found: &demote::Demotable, bound: Option<Bound>) -> String {
    let mut out = format!("base {}, {} blocks present", hex(base), found.blocks());
    match bound {
        Some(bound) => {
            let _ = write!(out, ", bound {} bytes", bound.bytes);
            out.push_str(&first_start_said(found.volume.size, bound));
        }
        None => out.push_str(", unbounded"),
    }
    out
}

/// What the line of a bounded demotion says of its first start
/// ([`demote::first_start`]): every block is present, so where the
/// bound is under about the volume's size the image starts over its
/// share of the bound, which eviction brings down once it is allowed.
fn first_start_said(size: u64, bound: Bound) -> String {
    let first = demote::first_start(size, bound);
    let head = format!(
        "; the image {} bytes against its share of the bound {} bytes",
        first.image, first.share
    );
    match first.over() {
        0 => format!("{head}: within it"),
        over => format!(
            "{head}: {over} bytes over its share at the first start, until eviction, once \
             allowed, brings it down"
        ),
    }
}

/// [`demote::demotable`], with the plants of a test-hooks build, each
/// said on standard error.
fn demotable(
    dir: &FsDir,
    demoting: &Demoting,
    err: &mut String,
) -> Result<demote::Demotable, NotDemotable> {
    #[cfg(feature = "test-hooks")]
    {
        for plant in &demoting.plants {
            let _ = writeln!(
                err,
                "skyzfsd: test hook --plant {}: planted, the demotion breaks this rule on purpose",
                plant.name()
            );
        }
        demote::demotable_planted(dir, &demoting.plants)
    }
    #[cfg(not(feature = "test-hooks"))]
    {
        let _ = (demoting, err);
        demote::demotable(dir)
    }
}

/// [`demote::demote`], with the plants of a test-hooks build.
fn run(
    dir: &FsDir,
    found: &demote::Demotable,
    demotion: &Demotion,
    reached: demote::Reached<'_>,
    demoting: &Demoting,
) -> std::io::Result<Demoted> {
    #[cfg(feature = "test-hooks")]
    {
        demote::demote_planted(dir, found, demotion, reached, &demoting.plants)
    }
    #[cfg(not(feature = "test-hooks"))]
    {
        let _ = demoting;
        demote::demote(dir, found, demotion, reached)
    }
}

/// Whether head, under `row`, is the commit of `committed`, the cut the
/// intent map names: the row names that cut, and head is its commit.
fn head_is_the_cut(
    row: &Row,
    head: [u8; 32],
    committed: CommittedCut,
    mutants: Mutants,
) -> Result<(), String> {
    let named = match row {
        Row::Absent => {
            return Err(
                "head has no row: no commit of this volume's cuts is known to be head".into(),
            )
        }
        Row::Unreadable(e) => return Err(format!("head's row cannot be read ({e})")),
        Row::Named(named) => named,
    };
    if named.cut != committed && !mutants.has(Mutants::ROW_NOT_COMPARED) {
        return Err(format!(
            "head's row names cut {} of group {} of state {}, and the intent map names cut {} of \
             group {} of state {} as committed: head is not the image's content",
            named.cut.number,
            named.cut.group,
            hex(&named.cut.state),
            committed.number,
            committed.group,
            hex(&committed.state)
        ));
    }
    if named.commit != Some(head) && !mutants.has(Mutants::HEAD_NOT_COMPARED) {
        return Err(format!(
            "head {} is not the commit its row names ({}): something other than this volume's \
             uploads moved head",
            hex(&head),
            named
                .commit
                .map_or_else(|| "none".to_string(), |commit| hex(&commit))
        ));
    }
    Ok(())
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

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// What the daemon's demotion is told at each step: in a build with the
/// test hooks, `kill_at` (`--kill-at-demote STEP`) kills the daemon
/// right after that step, as `kill -9` would (`crate::kill`); else every
/// step goes on.
pub fn reached(kill_at: Option<Step>) -> impl FnMut(Step) -> std::ops::ControlFlow<()> {
    move |step| {
        #[cfg(all(target_os = "linux", feature = "test-hooks"))]
        if kill_at == Some(step) {
            crate::kill::demote_killed(step.name());
        }
        #[cfg(not(all(target_os = "linux", feature = "test-hooks")))]
        let _ = (kill_at, step);
        std::ops::ControlFlow::Continue(())
    }
}

#[cfg(test)]
mod tests;
