//! `rebase` (M3.8 Q8, M3.10): the operator's way out of a `cache`
//! volume's stop for want of a descent (`no_descent`: head is neither
//! the present map's base nor the commit of its pending cut on that
//! base). It discards (`--discard-local`) or keeps (`--keep-local`), and
//! runs offline only.
//!
//! What it checks, in this order, each refusal changing nothing:
//!
//! | What was found | Exit status |
//! |---|---|
//! | no volume in the directory, or not a `cache` volume | 1, 2 |
//! | a daemon holds the volume's lock, after 2 s of trying | 5 |
//! | a device under this boot's recorded number: a live server, one waiting for a server, or one deleted and still held open | 5 |
//! | `--abort`: no record, a discard's, or the keep past R3 | 2 |
//! | a rebase begun (`rebase.record`): of the other mode, without `--yes`, or `--onto` not its head | 2 |
//! | head descends from the base, or is its pending cut's commit | 12 |
//! | head's row cannot be read | 2 |
//! | a keep: the old base cannot be read (one block fetched) | 17 |
//! | no `--yes` (the dry run: what is read is printed) | 2 |
//! | `--onto` is not head as read now (the 32 bytes of head's commit hash) | 2 |
//! | a keep: less free space than it needs ([`keeping::keep_space`]) | 18 |
//! | a passphrase source given for a plain volume, none for an encrypted one, or a `refs.mark` of another volume | 2 |
//! | the passphrase does not open the volume's `sb.copy` | 19 |
//! | the refs store expects other refs than the volume's | 1 |
//! | the bucket's refs refused by `refs.mark` (a replayed head; the refusal recorded) | 20 |
//! | object storage or the disk fails | 1 |
//!
//! An encrypted volume (M4.5f step f7) is unlocked from its `sb.copy`
//! where the command reads object storage (the process made not dumpable
//! first, the KDF under the node's lock), and every read of object
//! storage is through stores sealed under its key ([`InStorage`]). The
//! refs version head is read from is first judged by the volume's
//! `refs.mark`, read only ([`look_checked`]): a rebase adopts head, so a
//! replayed head is refused.
//!
//! The base and the pending cut are read from the stored present map
//! (`present.map`), not from the status file, which is the last serve's.
//! Head, head's parent and the row are read from object storage, without
//! the lease, and judged with `check::descent`. Then the discard's steps
//! R1 to R6 (`skyzfs_local::inplace::rebase`): the record of the rebase
//! (the approved head and row, and who stated the pool exported), the
//! header marked begun, a new start token, the map emptied onto the
//! approved head and marked rebased, the image punched, the record
//! removed; or the keep's (`skyzfs_local::inplace::rebase::keep`): the
//! record (with the start token as found), the header marked begun, a
//! run id, every absent block fetched from the old base and made firm in
//! batches, a new start token and the copies removed, the header onto
//! the approved head and marked rebased, the record removed. A rebase
//! that finds its record runs the steps again from the first after it,
//! once the mode and `--onto` name the recorded ones; a keep's record
//! is rolled back by `--keep-local --abort --yes` before its R3.
//!
//! Nothing is written to object storage. The pool's export is the
//! caller's statement (`--pool-exported`); what this daemon checks is
//! what it owns, as `detach` does: the lock and the device.

use std::fmt::Write as _;
use std::ops::ControlFlow;
use std::time::Duration;

use std::sync::Arc;

use skynbd_refs::{Lease, ObjectRefStore, RefStore};
use skynbd_store::ObjectStore;
use skynbd_types::CommitHash;
use skyzfs_crypt::LineageKey;
use skyzfs_local::fetch::Fetch;
use skyzfs_local::fs::{FsDir, FsLock};
use skyzfs_local::inplace::rebase::keep::{
    self as keeping, AbortError, Aborted, BaseCheck, KeepError, KeepRun, Kept,
};
use skyzfs_local::inplace::rebase::{
    self, begin, finish, read_record, Discarded, Mode, NotStored, Point, Record, Stated, Step,
    Stored,
};
use skyzfs_local::inplace::{self, Approved, ApprovedRow, PendingCut, RebaseMark};
use skyzfs_local::volume::start_token;
use skyzfs_ublk::lifecycle::{self, Control, DeviceState};
use skyzfs_ublk::records::Files;
use skyzfs_upload::check::{descent, Descent};
use skyzfs_upload::local::CacheBase;
use skyzfs_upload::remote::Remote as _;
use skyzfs_upload::{EngineRemote, Row};

use crate::cli::{Exit, Rebasing, Volume};
use crate::commands::{Output, LOCK_PAUSE, LOCK_RETRIES};
use crate::keyed::{KeyRun, Sealed};
use crate::remote::Remote;
use crate::start::Refused;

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
    look_keyed_within(remote, None).map_err(|refused| refused.why)
}

/// [`look_checked`] on a runtime of its own, ended at [`LOOK_LIMIT`],
/// through stores sealed under `sealed`'s key where it is given.
pub fn look_keyed_within(remote: &Remote, sealed: Option<&Sealed>) -> Result<Looked, Refused> {
    crate::upload::within(LOOK_LIMIT, async {
        let key = sealed.map(|sealed| Arc::clone(&sealed.key));
        let (objects, refs) = crate::upload::connect(remote, key).await;
        Ok(look_checked(objects, refs, remote, sealed).await)
    })
    .unwrap_or_else(|why| Err(Refused::from(why)))
}

/// [`look`] with the volume's key and mark, where it is encrypted (M4.5f
/// step f7): before its first request, what `refs` expects is compared
/// with the refs `remote` names (`crate::keyed::agree`, exit 1); then
/// the refs version is judged by the mark, read only
/// ([`crate::keyed::judged_head`]: exit 20 for a version the mark
/// refuses); then head is read with the key, and must be the head of the
/// version judged (else the refs moved between the two reads: exit 1,
/// run again).
pub async fn look_checked<S>(
    store: S,
    refs: Arc<ObjectRefStore<S>>,
    remote: &Remote,
    sealed: Option<&Sealed>,
) -> Result<Looked, Refused>
where
    S: ObjectStore + Clone,
{
    crate::keyed::agree(&*refs, remote)
        .map_err(|why| Refused::from(format!("{}: {why}", remote.name)))?;
    let judged = match sealed {
        None => None,
        Some(sealed) => {
            Some(crate::keyed::judged_head(&store, &refs, remote.id, &sealed.mark).await?)
        }
    };
    let encryption = crate::upload::encryption_of(sealed.map(|sealed| &sealed.key));
    let looked = look_as(store, refs, remote, encryption).await?;
    if let Some(judged) = judged {
        if judged != Some(looked.head) {
            return Err(Refused::from(format!(
                "head of {} moved between the read of its refs and the read of head: run it \
                 again. Nothing was done",
                remote.name
            )));
        }
    }
    Ok(looked)
}

/// Head, head's parent, the row and the lease of the volume of `remote`
/// in `store` and `refs`, as the uploader's check reads them
/// ([`skyzfs_upload::Remote::observe`]). Nothing is written.
pub async fn look<S, R>(store: S, refs: R, remote: &Remote) -> Result<Looked, String>
where
    S: ObjectStore + Clone,
    R: RefStore + Clone,
{
    look_as(store, refs, remote, skynbd_engine::Encryption::Plain).await
}

/// [`look`] with the engine's `encryption`.
async fn look_as<S, R>(
    store: S,
    refs: R,
    remote: &Remote,
    encryption: skynbd_engine::Encryption,
) -> Result<Looked, String>
where
    S: ObjectStore + Clone,
    R: RefStore + Clone,
{
    let lease = refs
        .lease_get(remote.id)
        .await
        .map_err(|e| format!("reading the lease of {}: {e}", remote.name))?;
    let mut engine = EngineRemote::new(
        store,
        refs,
        remote.id,
        crate::upload::engine_config(0, encryption),
    );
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

/// How many commits [`chain_within`] reads back from head and from the
/// old base, each, looking for their common ancestor.
pub const CHAIN_LIMIT: usize = 1024;

/// Head's and the old base's common ancestor (a keep's dry run, M3.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ancestor {
    /// Its commit.
    pub commit: CommitHash,
    /// The commits from head back to it: 0 where head is it.
    pub from_head: usize,
    /// The commits from the old base back to it: 0 where the old base is
    /// it (head descends from the old base).
    pub from_base: usize,
}

/// The common ancestor of the lines of commits `head_line` and
/// `base_line` (each from its first commit back, parent after child):
/// the first commit of `base_line` that `head_line` holds.
pub fn ancestor_of(head_line: &[CommitHash], base_line: &[CommitHash]) -> Option<Ancestor> {
    base_line
        .iter()
        .enumerate()
        .find_map(|(from_base, commit)| {
            let from_head = head_line.iter().position(|c| c == commit)?;
            Some(Ancestor {
                commit: *commit,
                from_head,
                from_base,
            })
        })
}

/// [`ancestor_of`] head and `base` in object storage, each line read
/// back [`CHAIN_LIMIT`] commits at most, on a runtime of its own ended
/// at [`LOOK_LIMIT`]. `None`: no common ancestor within the limit.
pub fn chain_within(
    remote: &Remote,
    head: CommitHash,
    base: CommitHash,
) -> Result<Option<Ancestor>, String> {
    chain_keyed_within(remote, None, head, base)
}

/// [`chain_within`] through stores sealed under `key` where one is given.
pub fn chain_keyed_within(
    remote: &Remote,
    key: Option<&Arc<LineageKey>>,
    head: CommitHash,
    base: CommitHash,
) -> Result<Option<Ancestor>, String> {
    crate::upload::within(LOOK_LIMIT, async {
        let (objects, refs) = crate::upload::connect(remote, key.cloned()).await;
        let engine = skynbd_engine::Engine::open(
            objects,
            refs,
            remote.id,
            crate::upload::engine_config(0, crate::upload::encryption_of(key)),
        )
        .await
        .map_err(|e| format!("opening {}: {e}", remote.name))?;
        let mut lines = Vec::new();
        for first in [head, base] {
            let mut line = vec![first];
            while line.len() < CHAIN_LIMIT {
                let last = line[line.len() - 1];
                // The base's line ends where it meets head's.
                if lines
                    .first()
                    .is_some_and(|head_line: &Vec<CommitHash>| head_line.contains(&last))
                {
                    break;
                }
                match engine
                    .commit_parent(&last)
                    .await
                    .map_err(|e| format!("reading the parent of commit {}: {e}", hex(&last)))?
                {
                    Some(parent) => line.push(parent),
                    None => break,
                }
            }
            lines.push(line);
        }
        Ok(ancestor_of(&lines[0], &lines[1]))
    })
}

/// What `rebase` reads of object storage, and the fetch of a keep's old
/// base.
pub trait Storage {
    /// The volume's key and mark, where it is encrypted: every read after
    /// is with them (M4.5f step f7).
    fn key(&mut self, sealed: Sealed);
    /// Head, its parent, the row and the lease ([`look_checked`]).
    fn look(&mut self, remote: &Remote) -> Result<Looked, Refused>;
    /// Head's and the old base's common ancestor ([`chain_within`]).
    fn chain(
        &mut self,
        remote: &Remote,
        head: CommitHash,
        base: CommitHash,
    ) -> Result<Option<Ancestor>, String>;
    /// A fetch of the volume's blocks.
    fn fetch(&mut self, remote: &Remote) -> Result<Box<dyn Fetch>, String>;
}

/// Object storage itself, as the uploader and the fetcher reach it,
/// with the volume's key once it is given.
#[derive(Debug, Default)]
pub struct InStorage {
    sealed: Option<Sealed>,
}

impl Storage for InStorage {
    fn key(&mut self, sealed: Sealed) {
        self.sealed = Some(sealed);
    }

    fn look(&mut self, remote: &Remote) -> Result<Looked, Refused> {
        look_keyed_within(remote, self.sealed.as_ref())
    }

    fn chain(
        &mut self,
        remote: &Remote,
        head: CommitHash,
        base: CommitHash,
    ) -> Result<Option<Ancestor>, String> {
        let key = self.sealed.as_ref().map(|sealed| &sealed.key);
        chain_keyed_within(remote, key, head, base)
    }

    fn fetch(&mut self, remote: &Remote) -> Result<Box<dyn Fetch>, String> {
        let remote = remote.clone();
        let volume = remote.id;
        let key = self.sealed.as_ref().map(|sealed| Arc::clone(&sealed.key));
        let mut config = skyzfs_fetch::FetchConfig::default();
        config.engine.encryption = crate::upload::encryption_of(key.as_ref());
        skyzfs_fetch::Fetcher::connect(
            async move {
                let (store, refs) = crate::upload::connect(&remote, key).await;
                (
                    store as std::sync::Arc<dyn ObjectStore>,
                    refs as std::sync::Arc<dyn RefStore>,
                )
            },
            volume,
            config,
        )
        .map(|fetcher| Box::new(fetcher) as Box<dyn Fetch>)
        .map_err(|e| format!("the fetcher's runtime: {e}"))
    }
}

/// What a run of `rebase` is given besides its command line.
pub struct Run<'a> {
    /// The kernel's control.
    pub control: &'a mut dyn Control,
    /// This boot's id.
    pub boot: [u8; 16],
    /// Object storage ([`InStorage`]).
    pub storage: &'a mut dyn Storage,
    /// What unlocks an encrypted volume (M4.5f step f7).
    pub keys: KeyRun<'a>,
    /// `zfs_dirty_data_max` as read now, where it can be (a keep's free
    /// space: its reserve).
    pub dirty_data_max: Option<u64>,
    /// The bytes a keep fetches between two batches made firm
    /// ([`keeping::KEEP_BATCH`]).
    pub batch_bytes: u64,
    /// Told a line for standard error at once (a keep's `keep: batch N
    /// firm`, and a plant's).
    pub say: &'a mut dyn FnMut(&str),
    /// Told each point the rebase reaches; may break off after it (the
    /// test hook `--kill-at-rebase`, [`reached`]).
    pub reached: &'a mut dyn FnMut(Point) -> ControlFlow<()>,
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
    /// A keep's old base is not fetched at K0.
    pub(crate) const OLD_BASE_NOT_CHECKED: u8 = 1 << 5;
    /// A keep's free space is not compared at K1 (the plant
    /// `keep-no-refusal`).
    pub(crate) const NO_SPACE_CHECK: u8 = 1 << 6;
    /// A record found begun is ended whatever mode the command names.
    pub(crate) const MODE_NOT_COMPARED: u8 = 1 << 7;

    fn has(self, bit: u8) -> bool {
        self.0 & bit != 0
    }
}

/// `rebase`: see the [module documentation](self).
pub fn rebase(rebasing: &Rebasing, run: Run<'_>) -> Output {
    #[allow(unused_mut)]
    let mut mutants = Mutants::default();
    #[cfg(feature = "test-hooks")]
    if rebasing.plants.contains(&keeping::Plant::NoRefusal) {
        mutants.0 |= Mutants::NO_SPACE_CHECK;
    }
    rebase_with(rebasing, run, mutants)
}

pub(crate) fn rebase_with(rebasing: &Rebasing, mut run: Run<'_>, mutants: Mutants) -> Output {
    match rebase_or(rebasing, &mut run, mutants) {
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

fn rebase_or(rebasing: &Rebasing, run: &mut Run<'_>, mutants: Mutants) -> Result<Output, Output> {
    // The first thing a command given a passphrase does.
    crate::keyed::not_dumpable_if(&mut run.keys, &rebasing.key).map_err(|r| said(r.exit, r.why))?;
    let Volume { dir: path, .. } = &rebasing.volume;
    let mut records = crate::commands::files(&rebasing.volume, run.boot)?;
    let dir =
        FsDir::new(path).map_err(|e| said(Exit::Error, format!("{}: {e}", path.display())))?;
    // Offline only: the lock first, for the whole command.
    let _lock = locked(&dir)?;
    if !mutants.has(Mutants::DEVICE_NOT_CHECKED) {
        no_device(run.control, &mut records)?;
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
    if rebasing.abort {
        return aborted(&dir, record, run);
    }
    if let Some(record) = record {
        return again(rebasing, &dir, &stored, &record, run, mutants);
    }
    if matches!(stored.mark, Some(RebaseMark::Begun(_))) {
        // R6 removes the record only after R4 marked the map rebased.
        return Err(said(
            Exit::Error,
            "the present map says a rebase has begun, and there is no record of it: nothing \
             this daemon wrote leaves that. Nothing was done",
        ));
    }
    let remote = keyed_remote(rebasing, run)?;
    let looked = run.storage.look(&remote).map_err(|r| said(r.exit, r.why))?;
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
    let approved = Approved {
        head: looked.head,
        row: approved_row,
    };
    if rebasing.mode == Mode::Keep {
        return keep_begins(
            rebasing, &dir, &stored, &remote, &looked, approved, run, mutants,
        );
    }
    if !rebasing.yes {
        return Ok(dry_run(rebasing, &stored, &looked, &row, None));
    }
    onto_is_head(rebasing, &looked, mutants)?;
    let record = Record {
        identity: stored.volume.identity,
        mode: Mode::Discard,
        old_base: stored.base,
        old_pending: stored.pending,
        approved,
        stated: rebasing.stated,
        start: None,
    };
    let mut step = |step: Step| (run.reached)(Point::Step(step));
    if !begin(&dir, &record, &mut step).map_err(|e| {
        said(
            Exit::Error,
            format!("writing the record of the rebase: {e}"),
        )
    })? {
        return Ok(stopped(Point::Step(Step::Record)));
    }
    finished(&dir, &stored, &record, run)
}

/// The volume's place in object storage ([`remote_of`]), and for an
/// encrypted volume its key and mark given to the storage
/// (`crate::keyed::volume_key`).
fn keyed_remote(rebasing: &Rebasing, run: &mut Run<'_>) -> Result<Remote, Output> {
    let remote = remote_of(&rebasing.volume)?;
    let sealed = crate::keyed::volume_key(
        &mut run.keys,
        &rebasing.volume.dir,
        &rebasing.key,
        "rebase",
        &remote,
    )
    .map_err(|r| said(r.exit, r.why))?;
    if let Some(sealed) = sealed {
        run.storage.key(sealed);
    }
    Ok(remote)
}

/// The volume's place in object storage; exit 1 where it has none.
fn remote_of(volume: &Volume) -> Result<Remote, Output> {
    crate::remote::read(&volume.dir)
        .map_err(|why| said(Exit::Error, why))?
        .ok_or_else(|| {
            said(
                Exit::Error,
                "the volume has no place in object storage (no file remote). Nothing was done",
            )
        })
}

/// With `--yes`: `--onto` must be head as read now; else 2. The check
/// compares the 32 bytes of head's commit hash as just read with those
/// `--onto` gives, nothing else.
fn onto_is_head(rebasing: &Rebasing, looked: &Looked, mutants: Mutants) -> Result<(), Output> {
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
    Ok(())
}

/// What a keep's dry run adds to the discard's.
struct KeepSaid {
    space: keeping::Space,
    chain: Result<Option<Ancestor>, String>,
    old_base: CommitHash,
}

/// A keep not begun (M3.10): K0 (the old base, one block of it, and
/// the figures of the dry run), K1 (the free space), R1, then the keep.
#[allow(clippy::too_many_arguments)]
fn keep_begins(
    rebasing: &Rebasing,
    dir: &FsDir,
    stored: &Stored,
    remote: &Remote,
    looked: &Looked,
    approved: Approved,
    run: &mut Run<'_>,
    mutants: Mutants,
) -> Result<Output, Output> {
    let mut fetch = run
        .storage
        .fetch(remote)
        .map_err(|why| said(Exit::Error, format!("{why}. Nothing was done")))?;
    if !mutants.has(Mutants::OLD_BASE_NOT_CHECKED) {
        match keeping::check_old_base(&mut *fetch, stored.base, LOOK_LIMIT) {
            Ok(()) => {}
            Err(BaseCheck::Unreadable(kind)) if keeping::base_unreadable(kind) => {
                return Err(said(
                    Exit::OldBase,
                    format!(
                        "the old base {} cannot be read ({kind}): collected, or not this \
                         volume's. Nothing was done: discard instead (--discard-local)",
                        hex(&stored.base)
                    ),
                ))
            }
            Err(BaseCheck::Unreadable(kind)) => {
                return Err(said(
                    Exit::Error,
                    format!(
                        "reading the old base {}: {kind}. Nothing was done",
                        hex(&stored.base)
                    ),
                ))
            }
            Err(BaseCheck::NoAnswer) => {
                return Err(said(
                    Exit::Error,
                    format!(
                        "object storage did not answer a read of the old base {} within {} s. \
                         Nothing was done",
                        hex(&stored.base),
                        LOOK_LIMIT.as_secs()
                    ),
                ))
            }
        }
    }
    let space = keeping::keep_space(dir, &stored.volume, run.dirty_data_max)
        .map_err(|why| said(Exit::Error, format!("{why}. Nothing was done")))?;
    if !rebasing.yes {
        let chain = run.storage.chain(remote, looked.head, stored.base);
        let keep = KeepSaid {
            space,
            chain,
            old_base: stored.base,
        };
        let row = Row::of(looked.row.as_deref());
        return Ok(dry_run(rebasing, stored, looked, &row, Some(&keep)));
    }
    onto_is_head(rebasing, looked, mutants)?;
    if space.short() && !mutants.has(Mutants::NO_SPACE_CHECK) {
        return Err(said(
            Exit::NoSpace,
            format!(
                "the file system has {} free bytes, and the keep needs {}: the volume with every \
                 block present, its copies' bound and state, less what the image holds, plus \
                 the reserve and its headroom. Nothing was done",
                space.found.unwrap_or(0),
                space.needed
            ),
        ));
    }
    let record = Record {
        identity: stored.volume.identity,
        mode: Mode::Keep,
        old_base: stored.base,
        old_pending: stored.pending,
        approved,
        stated: rebasing.stated,
        start: start_token(dir),
    };
    let mut step = |step: Step| (run.reached)(Point::Step(step));
    if !begin(dir, &record, &mut step).map_err(|e| {
        said(
            Exit::Error,
            format!("writing the record of the rebase: {e}"),
        )
    })? {
        return Ok(stopped(Point::Step(Step::Record)));
    }
    kept(rebasing, dir, &record, fetch, run)
}

/// Steps R2 to R6' of `record`'s keep, through `fetch`.
fn kept(
    rebasing: &Rebasing,
    dir: &FsDir,
    record: &Record,
    mut fetch: Box<dyn Fetch>,
    run: &mut Run<'_>,
) -> Result<Output, Output> {
    #[cfg(feature = "test-hooks")]
    for plant in &rebasing.plants {
        (run.say)(&format!(
            "skyzfsd: test hook --plant {}: planted, the keep breaks this rule on purpose",
            plant.name()
        ));
    }
    let keep_run = KeepRun {
        fetch: &mut *fetch,
        boot: run.boot,
        batch_bytes: run.batch_bytes,
        say: &mut *run.say,
        reached: &mut *run.reached,
    };
    #[cfg(feature = "test-hooks")]
    let result = keeping::keep_planted(dir, record, keep_run, &rebasing.plants);
    #[cfg(not(feature = "test-hooks"))]
    let result = {
        let _ = rebasing;
        keeping::keep(dir, record, keep_run)
    };
    let head = hex(&record.approved.head);
    let again = "the record is kept: run the keep again, or roll it back with --keep-local \
                 --abort --yes while it has not given the held cuts up";
    match result {
        Ok(Kept::Done { fetched, batches }) => Ok(Output {
            exit: Exit::Done,
            out: format!(
                "kept the volume's content onto {head}: fetched {} bytes of the old base {} in \
                 this run, made firm in {batches} batches\n",
                fetched * skyzfs_blk::BLOCK_SIZE,
                hex(&record.old_base)
            ),
            err: String::new(),
        }),
        Ok(Kept::Stopped(point)) => Ok(stopped(point)),
        Err(KeepError::OldBase(why)) => Err(said(
            Exit::OldBase,
            format!("the old base cannot be read: {why}; {again}"),
        )),
        Err(KeepError::NoSpace(why)) => Err(said(Exit::NoSpace, format!("{why}; {again}"))),
        Err(KeepError::Error(why) | KeepError::NotFirm(why)) => {
            Err(said(Exit::Error, format!("{why}; {again}")))
        }
    }
}

/// `--keep-local --abort --yes`: the keep begun rolled back, before its
/// R3 only.
fn aborted(dir: &FsDir, record: Option<Record>, run: &mut Run<'_>) -> Result<Output, Output> {
    let Some(record) = record else {
        return Err(said(
            Exit::Usage,
            "no rebase has begun (no rebase.record): nothing to abort. Nothing was done",
        ));
    };
    let mut step = |step: Step| (run.reached)(Point::Step(step));
    match keeping::abort(dir, &record, &mut step) {
        Ok(Aborted::Done) => Ok(Output {
            exit: Exit::Done,
            out: format!(
                "aborted the keep onto {}: the base is {} again\n",
                hex(&record.approved.head),
                hex(&record.old_base)
            ),
            err: String::new(),
        }),
        Ok(Aborted::Stopped(step)) => Ok(stopped(Point::Step(step))),
        Err(AbortError::Refused(why)) => Err(said(Exit::Usage, format!("{why}. Nothing was done"))),
        Err(AbortError::Error(why)) => Err(said(Exit::Error, why)),
    }
}

/// A rebase whose record was found: ended with the record's mode,
/// `--yes` and `--onto` its head, else refused.
fn again(
    rebasing: &Rebasing,
    dir: &FsDir,
    stored: &Stored,
    record: &Record,
    run: &mut Run<'_>,
    mutants: Mutants,
) -> Result<Output, Output> {
    let head = hex(&record.approved.head);
    if record.mode != rebasing.mode && !mutants.has(Mutants::MODE_NOT_COMPARED) {
        return Err(said(
            Exit::Usage,
            format!(
                "a rebase onto {head} (--{}) has begun and not ended: only --{} ends it{}. \
                 Nothing was done",
                record.mode.name(),
                record.mode.name(),
                if record.mode == Mode::Keep {
                    ", or --keep-local --abort --yes before it gave the held cuts up"
                } else {
                    ""
                }
            ),
        ));
    }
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
    match record.mode {
        Mode::Discard => finished(dir, stored, record, run),
        Mode::Keep => {
            let remote = keyed_remote(rebasing, run)?;
            let fetch = run
                .storage
                .fetch(&remote)
                .map_err(|why| said(Exit::Error, why))?;
            kept(rebasing, dir, record, fetch, run)
        }
    }
}

fn finished(
    dir: &FsDir,
    stored: &Stored,
    record: &Record,
    run: &mut Run<'_>,
) -> Result<Output, Output> {
    let mut step = |step: Step| (run.reached)(Point::Step(step));
    match finish(dir, record, &mut step).map_err(|why| said(Exit::Error, why))? {
        Discarded::Stopped(step) => Ok(stopped(Point::Step(step))),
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

/// The rebase broke off after `point` (only the test hook breaks off).
fn stopped(point: Point) -> Output {
    said(
        Exit::Error,
        format!(
            "stopped after step {}: run the rebase again to end it",
            point.name()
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

/// The dry run: what is read, one `key value` per line, and exit 2; a
/// keep's adds its own figures (`keep`).
fn dry_run(
    rebasing: &Rebasing,
    stored: &Stored,
    looked: &Looked,
    row: &Row,
    keep: Option<&KeepSaid>,
) -> Output {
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
    if let Some(keep) = keep {
        let size = stored.volume.size;
        line(
            "absent_bytes",
            &size.saturating_sub(stored.present_bytes).to_string(),
        );
        line("first_cut_upload_bytes", &size.to_string());
        line("free_needed_bytes", &keep.space.needed.to_string());
        line(
            "free_found_bytes",
            &keep
                .space
                .found
                .map_or_else(|| "unknown".into(), |found| found.to_string()),
        );
        let (chain, history) = match &keep.chain {
            Ok(Some(ancestor)) => (
                format!(
                    "ancestor={} from_head={} from_base={}",
                    hex(&ancestor.commit),
                    ancestor.from_head,
                    ancestor.from_base
                ),
                if ancestor.from_base == 0 {
                    "head descends from the old base: the other writer's commits stay head's \
                     ancestors; a sweep keeps those a snapshot or a pin names and collects \
                     the rest"
                        .to_string()
                } else {
                    format!(
                        "head does not descend from the old base: the other writer's commits \
                         stay head's ancestors, and this volume's {} commits after the fork \
                         leave head's chain: a sweep keeps those a snapshot or a pin names \
                         and collects the rest",
                        ancestor.from_base
                    )
                },
            ),
            Ok(None) => (
                format!("none within {CHAIN_LIMIT} commits of each"),
                format!(
                    "no common ancestor of head and the old base {} found: this volume's \
                     commits leave head's chain: a sweep keeps those a snapshot or a pin \
                     names and collects the rest",
                    hex(&keep.old_base)
                ),
            ),
            Err(why) => (
                format!("unknown ({why})"),
                "unknown: the chain could not be read".to_string(),
            ),
        };
        line("chain_to_ancestor", &chain);
        line("history", &history);
        line(
            "liveness_warning",
            "the first cut after the keep is whole (first_cut_upload_bytes) and the image has \
             no holes: under writes it can be abandoned at the copies' bound again and again, \
             and until it lands the volume stays over its bound and evicts nothing",
        );
        line(
            "other_writer",
            "stop the other writer first: while it holds the volume's lease the first serve \
             is refused with status 10",
        );
    }
    let stated = match rebasing.stated {
        Stated::Operator => "--pool-exported",
        Stated::Agent => "--pool-exported=agent",
    };
    line(
        "approve",
        &format!(
            "skyzfsd rebase --dir {} --run-dir {} --{} {stated} --onto {} --yes",
            rebasing.volume.dir.display(),
            rebasing.volume.run_dir.display(),
            rebasing.mode.name(),
            hex(&looked.head)
        ),
    );
    let what = match rebasing.mode {
        Mode::Discard => "discards what this node holds of the volume",
        Mode::Keep => "keeps the volume's content, onto head",
    };
    Output {
        exit: Exit::Usage,
        out,
        err: format!(
            "skyzfsd: rebase: a dry run: nothing was changed. --yes with --onto head {what}\n"
        ),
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

/// What the daemon's rebase is told at each point: in a build with the
/// test hooks, `kill_at` (`--kill-at-rebase POINT`) kills the daemon
/// right after that point, as `kill -9` would (`crate::kill`); else
/// every point goes on.
pub fn reached(kill_at: Option<Point>) -> impl FnMut(Point) -> ControlFlow<()> {
    move |point| {
        #[cfg(all(target_os = "linux", feature = "test-hooks"))]
        if kill_at == Some(point) {
            crate::kill::rebase_killed(&point.name());
        }
        #[cfg(not(all(target_os = "linux", feature = "test-hooks")))]
        let _ = (kill_at, point);
        ControlFlow::Continue(())
    }
}

#[cfg(test)]
mod tests;
