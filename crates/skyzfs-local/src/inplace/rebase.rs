//! The operator's exit of the stop (M3.8 Q8, `skyzfsd rebase
//! --discard-local`; M3.10, `--keep-local`, in [`keep`]): what a rebase
//! does to the volume's directory, with the volume offline (no daemon,
//! no device). The checks that come before (the lock, the device, head's
//! descent, the operator's approval) are the daemon's (`skyzfsd`'s
//! `rebase.rs`).
//!
//! A `cache` volume whose head does not descend from its present map's
//! base stops its uploads and its eviction (`Descent::None`). Discarding
//! its local history gives it the head the operator approved as its base,
//! with no block present: every block then reads as that head's content.
//!
//! # The record ([`REBASE_NAME`])
//!
//! Written first (step R1), before any change: the mode, the old base and
//! pending cut, the approved head and row, and who stated the pool
//! exported. A re-run that finds it finishes the rebase with the record's
//! head and row, whatever head is now, and a start that finds it is
//! refused ([`super::OpenError::RebaseBegun`]). Little endian. A discard
//! writes version 1, [`RECORD_LEN`] bytes, so that a daemon from before
//! M3.10 still reads it; a keep writes version 2, [`RECORD_LEN_KEEP`]
//! bytes: version 1's first 228 bytes with mode 2, then the start token
//! (`volume.start`'s content) as R1 found it, zero where none could be
//! read, at 228..244, and the CRC-32C of bytes 0 to 243 at 244..248.
//! This reader reads both, each by its own version and length; a version
//! 2 record of mode 1, or a version 1 record of mode 2, is refused, and
//! a reader of version 1 alone (a daemon from before M3.10) refuses a
//! version 2 record on its length. Version 1:
//!
//! | bytes | what |
//! |---|---|
//! | 0..8 | the magic, `SKZREBAS` |
//! | 8..12 | the version, 1 (2: a keep's, above) |
//! | 12 | the mode: 1 discard (2 keep, version 2 only) |
//! | 13 | who stated the pool exported: 1 the agent, 2 the operator |
//! | 14 | 1 where an old pending cut is named, else 0 |
//! | 15 | 1 where the old pending cut's token is named, else 0 |
//! | 16..32 | the volume's identity |
//! | 32..64 | the old base |
//! | 64..80 | the old pending cut's state, where named |
//! | 80..88 | its number |
//! | 88..96 | its transaction group |
//! | 96..112 | its token, where named |
//! | 112..144 | the approved head |
//! | 144 | 1 where the approved row is named, else 0 |
//! | 145 | 1 where it names a commit, else 0 |
//! | 146 | 1 where it names a token, else 0 |
//! | 148..164 | the approved row's cut state, where named |
//! | 164..172 | its number |
//! | 172..180 | its transaction group |
//! | 180..212 | its commit, where named |
//! | 212..228 | its token, where named |
//! | 228..232 | CRC-32C of bytes 0 to 227 |
//!
//! Every other byte is zero, and a record with one that is not is
//! refused.
//!
//! # The steps ([`Step`])
//!
//! Each is a kill point, and each is idempotent: a death at any step,
//! then a re-run, converges.
//!
//! - R1 ([`begin`]): the record, by a temporary file, synced, renamed,
//!   and the directory synced. [`finish`] syncs the directory again
//!   before R2: where a run died, or saw that sync fail, after the
//!   rename, the re-run's mark "begun" cannot outlive the record.
//! - R2: the present map's header marked "begun" with the approved head
//!   and row (version 4), synced.
//! - R3: a new start token, synced: the held cuts' state and
//!   `intent.map` are not taken up again, so the next start's first cut
//!   is whole. The copies of held cuts (`copies.img`) are removed and
//!   the directory synced: the plan's "truncated to 0", done by removal,
//!   since no file call shortens a file; a start finds it missing and
//!   makes it again at its first copy.
//! - R4: every slot of the present map emptied, the slots' pages written
//!   and synced first (every one, whatever the header's mark: "rebased"
//!   is no shortcut for a re-run), then the header: base := the approved
//!   head, no pending cut, the mark "rebased" with the approved head and
//!   row, synced.
//! - R5: the image punched over its whole length, only after R4's sync
//!   (N1's order: a block is given up only once the map says it is
//!   absent), then synced. A file system that cannot deallocate keeps the
//!   blocks, which are never read again, and `punched` in [`Discarded::Done`] says
//!   so.
//! - R6: the record removed, and the directory synced.
//!
//! Nothing is written to object storage.

use std::io;
use std::ops::ControlFlow;

use super::present::{
    Approved, ApprovedRow, PendingCut, PresentMap, RebaseMark, RebaseMutants, Unreadable,
};
use super::CommittedCut;
use crate::io::{Dir, File};
use crate::store::HOME_NAME;
use crate::volume::{Policy, Volume};

/// The record's name in the volume's directory.
pub const REBASE_NAME: &str = "rebase.record";

/// What the record is written under before it is renamed.
pub const REBASE_NEW_NAME: &str = "rebase.record.new";

/// The record's length, version 1 (a discard's).
pub const RECORD_LEN: usize = 232;

/// The record's length, version 2 (a keep's, M3.10).
pub const RECORD_LEN_KEEP: usize = 248;

const MAGIC: [u8; 8] = *b"SKZREBAS";
const RECORD_VERSION: u32 = 1;
const RECORD_VERSION_KEEP: u32 = 2;

/// The versions this daemon reads.
const VERSIONS_READ: [u32; 2] = [RECORD_VERSION, RECORD_VERSION_KEEP];

/// The length of a record of `version`.
fn record_len(version: u32) -> usize {
    if version == RECORD_VERSION_KEEP {
        RECORD_LEN_KEEP
    } else {
        RECORD_LEN
    }
}

/// What a rebase does with the local history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// `--discard-local`: the present blocks and the held cuts are
    /// dropped.
    Discard,
    /// `--keep-local` (M3.10): the volume's content is kept whole and
    /// becomes a child of the approved head ([`keep`]).
    Keep,
}

impl Mode {
    fn code(self) -> u8 {
        match self {
            Mode::Discard => 1,
            Mode::Keep => 2,
        }
    }

    /// Its name, as the command line and the output say it.
    pub fn name(self) -> &'static str {
        match self {
            Mode::Discard => "discard-local",
            Mode::Keep => "keep-local",
        }
    }

    /// The record's version a rebase of this mode writes.
    fn version(self) -> u32 {
        match self {
            Mode::Discard => RECORD_VERSION,
            Mode::Keep => RECORD_VERSION_KEEP,
        }
    }
}

/// Who stated that the volume's pool is exported (`--pool-exported`):
/// the daemon trusts the statement and does not check it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stated {
    /// `skyzfs-agent rebase`, which checked the pool
    /// (`--pool-exported=agent`).
    Agent,
    /// The operator, by hand (the bare `--pool-exported`).
    Operator,
}

impl Stated {
    fn code(self) -> u8 {
        match self {
            Stated::Agent => 1,
            Stated::Operator => 2,
        }
    }

    /// Its name, as the output says it.
    pub fn name(self) -> &'static str {
        match self {
            Stated::Agent => "agent",
            Stated::Operator => "operator",
        }
    }
}

/// The decision a rebase carries out ([module docs](self)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Record {
    /// The volume's identity.
    pub identity: [u8; 16],
    /// The mode.
    pub mode: Mode,
    /// The present map's base before the rebase.
    pub old_base: [u8; 32],
    /// Its pending cut before the rebase.
    pub old_pending: Option<PendingCut>,
    /// The approved head and row.
    pub approved: Approved,
    /// Who stated the pool exported.
    pub stated: Stated,
    /// A keep's start token as R1 found it (`volume.start`), `None`
    /// where none could be read: while the file still holds it, step R3
    /// has not begun, and `--abort` may roll the keep back (M3.10). A
    /// discard records none.
    pub start: Option<[u8; 16]>,
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap_or([0; 8]))
}

fn flag(bytes: &[u8], at: usize) -> Result<bool, String> {
    match bytes[at] {
        0 => Ok(false),
        1 => Ok(true),
        other => Err(format!("byte {at} is {other}, not a flag")),
    }
}

fn put_cut(bytes: &mut [u8], at: usize, cut: &CommittedCut) {
    bytes[at..at + 16].copy_from_slice(&cut.state);
    bytes[at + 16..at + 24].copy_from_slice(&cut.number.to_le_bytes());
    bytes[at + 24..at + 32].copy_from_slice(&cut.group.to_le_bytes());
}

fn cut_at(bytes: &[u8], at: usize) -> CommittedCut {
    CommittedCut {
        state: bytes[at..at + 16].try_into().unwrap_or([0; 16]),
        number: u64_at(bytes, at + 16),
        group: u64_at(bytes, at + 24),
    }
}

impl Record {
    /// Its bytes ([module docs](self)): version 1 for a discard,
    /// version 2 for a keep.
    pub fn encode(&self) -> Vec<u8> {
        let version = self.mode.version();
        let len = record_len(version);
        let mut bytes = vec![0u8; len];
        bytes[0..8].copy_from_slice(&MAGIC);
        bytes[8..12].copy_from_slice(&version.to_le_bytes());
        bytes[12] = self.mode.code();
        bytes[13] = self.stated.code();
        bytes[16..32].copy_from_slice(&self.identity);
        bytes[32..64].copy_from_slice(&self.old_base);
        if let Some(pending) = self.old_pending {
            bytes[14] = 1;
            put_cut(&mut bytes, 64, &pending.cut);
            if let Some(token) = pending.token {
                bytes[15] = 1;
                bytes[96..112].copy_from_slice(&token);
            }
        }
        bytes[112..144].copy_from_slice(&self.approved.head);
        if let Some(row) = self.approved.row {
            bytes[144] = 1;
            put_cut(&mut bytes, 148, &row.cut);
            if let Some(commit) = row.commit {
                bytes[145] = 1;
                bytes[180..212].copy_from_slice(&commit);
            }
            if let Some(token) = row.token {
                bytes[146] = 1;
                bytes[212..228].copy_from_slice(&token);
            }
        }
        if version == RECORD_VERSION_KEEP {
            if let Some(start) = self.start {
                bytes[228..244].copy_from_slice(&start);
            }
        }
        let sum = crc32c::crc32c(&bytes[..len - 4]);
        bytes[len - 4..].copy_from_slice(&sum.to_le_bytes());
        bytes
    }

    /// The record in `bytes`, refused unless they are exactly what
    /// [`Record::encode`] writes, of either version.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        Self::decode_versions(bytes, &VERSIONS_READ)
    }

    /// [`Record::decode`], by a reader of the versions `known` only: the
    /// tests read so as a daemon from before M3.10 does (version 1), which
    /// the rigs cannot hold.
    pub(crate) fn decode_versions(bytes: &[u8], known: &[u32]) -> Result<Self, String> {
        let lens: Vec<usize> = known.iter().map(|&v| record_len(v)).collect();
        if !lens.contains(&bytes.len()) {
            let lens: Vec<String> = lens.iter().map(ToString::to_string).collect();
            return Err(format!(
                "{} bytes, and a record is {}",
                bytes.len(),
                lens.join(" or ")
            ));
        }
        if bytes[0..8] != MAGIC {
            return Err("no magic".into());
        }
        let version = u32::from_le_bytes(bytes[8..12].try_into().unwrap_or([0; 4]));
        if !known.contains(&version) {
            return Err(format!(
                "version {version}, and this daemon reads versions {known:?}"
            ));
        }
        let len = record_len(version);
        if bytes.len() != len {
            return Err(format!(
                "{} bytes, and a record of version {version} is {len}",
                bytes.len()
            ));
        }
        let sum = u32::from_le_bytes(bytes[len - 4..].try_into().unwrap_or([0; 4]));
        if crc32c::crc32c(&bytes[..len - 4]) != sum {
            return Err("its checksum does not hold".into());
        }
        let mode = match (bytes[12], version) {
            (1, RECORD_VERSION) => Mode::Discard,
            (2, RECORD_VERSION_KEEP) => Mode::Keep,
            (other, _) => return Err(format!("mode {other} in a record of version {version}")),
        };
        let stated = match bytes[13] {
            1 => Stated::Agent,
            2 => Stated::Operator,
            other => return Err(format!("statement {other}")),
        };
        let mut zero = vec![(147, 148)];
        let old_pending = if flag(bytes, 14)? {
            let token = flag(bytes, 15)?.then(|| bytes[96..112].try_into().unwrap_or([0; 16]));
            if token.is_none() {
                zero.push((96, 112));
            }
            Some(PendingCut {
                cut: cut_at(bytes, 64),
                token,
            })
        } else {
            zero.extend([(15, 16), (64, 112)]);
            None
        };
        let row = if flag(bytes, 144)? {
            let commit = flag(bytes, 145)?.then(|| bytes[180..212].try_into().unwrap_or([0; 32]));
            let token = flag(bytes, 146)?.then(|| bytes[212..228].try_into().unwrap_or([0; 16]));
            if commit.is_none() {
                zero.push((180, 212));
            }
            if token.is_none() {
                zero.push((212, 228));
            }
            Some(ApprovedRow {
                cut: cut_at(bytes, 148),
                commit,
                token,
            })
        } else {
            zero.extend([(145, 147), (148, 228)]);
            None
        };
        for (from, to) in zero {
            if bytes[from..to].iter().any(|&b| b != 0) {
                return Err(format!("bytes in {from}..{to}, which it leaves zero"));
            }
        }
        let start = match mode {
            Mode::Discard => None,
            Mode::Keep => {
                let token: [u8; 16] = bytes[228..244].try_into().unwrap_or([0; 16]);
                (token != [0; 16]).then_some(token)
            }
        };
        Ok(Self {
            identity: bytes[16..32].try_into().unwrap_or([0; 16]),
            mode,
            start,
            old_base: bytes[32..64].try_into().unwrap_or([0; 32]),
            old_pending,
            approved: Approved {
                head: bytes[112..144].try_into().unwrap_or([0; 32]),
                row,
            },
            stated,
        })
    }
}

/// The record in `dir`: `Ok(None)` where there is none, an error where
/// one is there and cannot be read.
pub fn read_record<D: Dir>(dir: &D) -> Result<Option<Record>, String> {
    let file = match dir.open(REBASE_NAME) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{REBASE_NAME}: {e}")),
    };
    let len = file.len().map_err(|e| format!("{REBASE_NAME}: {e}"))?;
    if len != RECORD_LEN as u64 && len != RECORD_LEN_KEEP as u64 {
        return Err(format!(
            "{REBASE_NAME}: {len} bytes, and a record is {RECORD_LEN} or {RECORD_LEN_KEEP}"
        ));
    }
    let mut bytes = vec![0u8; len as usize];
    file.read_at(0, &mut bytes)
        .map_err(|e| format!("{REBASE_NAME}: {e}"))?;
    Record::decode(&bytes)
        .map(Some)
        .map_err(|e| format!("{REBASE_NAME}: {e}"))
}

/// A kill point of the rebase ([module docs](self), and [`keep`] for a
/// keep's): the step just done. `skyzfsd rebase --kill-at-rebase STEP`
/// (test hooks only) kills the daemon there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// R1: the record is written.
    Record,
    /// R2: the header is marked begun.
    Begun,
    /// R3: the new start token is written and the copies removed.
    Token,
    /// R4's first half: the slots' pages are written and synced, the
    /// header not yet (a discard's only).
    Slots,
    /// R4: the header is marked rebased (a discard's only).
    Map,
    /// R5: the image is punched (a discard's only).
    Punch,
    /// R6 (a keep's R6'): the record is removed.
    Removed,
    /// A keep's F, inside its first run: the image synced and the set of
    /// marks taken before that sync made firm in memory, the map's pages
    /// not yet written.
    Firm,
    /// A keep's R3, between the new start token and the removal of the
    /// copies.
    Copies,
    /// A keep's K3: the header marked rebased, synced.
    Rebased,
    /// A keep's `--abort`: the header written back and synced, the
    /// record not yet removed.
    Abort,
}

impl Step {
    /// Every step of a discard, in the order it takes them.
    pub const ALL: [Step; 7] = [
        Step::Record,
        Step::Begun,
        Step::Token,
        Step::Slots,
        Step::Map,
        Step::Punch,
        Step::Removed,
    ];

    /// The named steps of a keep, in the order it takes them (and
    /// `fetch:N`, `batch:N` in K2: [`Point`]); `slots`, `map` and `punch`
    /// do not occur in a keep.
    pub const KEEP: [Step; 7] = [
        Step::Record,
        Step::Begun,
        Step::Firm,
        Step::Copies,
        Step::Token,
        Step::Rebased,
        Step::Removed,
    ];

    /// The steps of a keep's `--abort`.
    pub const ABORT: [Step; 2] = [Step::Abort, Step::Removed];

    const EVERY: [Step; 11] = [
        Step::Record,
        Step::Begun,
        Step::Token,
        Step::Slots,
        Step::Map,
        Step::Punch,
        Step::Removed,
        Step::Firm,
        Step::Copies,
        Step::Rebased,
        Step::Abort,
    ];

    /// Its name, as `--kill-at-rebase` takes it.
    pub fn name(self) -> &'static str {
        match self {
            Step::Record => "record",
            Step::Begun => "begun",
            Step::Token => "token",
            Step::Slots => "slots",
            Step::Map => "map",
            Step::Punch => "punch",
            Step::Removed => "removed",
            Step::Firm => "firm",
            Step::Copies => "copies",
            Step::Rebased => "rebased",
            Step::Abort => "abort",
        }
    }

    /// The step of `name`.
    pub fn named(name: &str) -> Option<Self> {
        Self::EVERY.into_iter().find(|step| step.name() == name)
    }
}

/// A point a rebase reaches, which a kill point names
/// (`--kill-at-rebase`): a step, or in a keep's K2 the end of its Nth
/// fetch of this run (`fetch:N`, its image written and its blocks
/// marked tentative) or of its Nth F (`batch:N`, the map synced and the
/// line `keep: batch N firm` said), N counted from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Point {
    /// A step.
    Step(Step),
    /// The Nth fetch of a keep's K2 in this run, written and marked.
    Fetch(u64),
    /// The Nth F of a keep in this run, done.
    Batch(u64),
}

impl Point {
    /// The point of `name`: a step's name, `fetch:N` or `batch:N` with
    /// N at least 1.
    pub fn named(name: &str) -> Option<Self> {
        if let Some(step) = Step::named(name) {
            return Some(Point::Step(step));
        }
        let (kind, n) = name.split_once(':')?;
        let n: u64 = n.parse().ok().filter(|n| *n > 0)?;
        match kind {
            "fetch" => Some(Point::Fetch(n)),
            "batch" => Some(Point::Batch(n)),
            _ => None,
        }
    }

    /// Its name, as `--kill-at-rebase` takes it.
    pub fn name(self) -> String {
        match self {
            Point::Step(step) => step.name().to_string(),
            Point::Fetch(n) => format!("fetch:{n}"),
            Point::Batch(n) => format!("batch:{n}"),
        }
    }

    /// Whether a rebase of `mode` (with `abort`, a keep's abort) can
    /// reach this point.
    pub fn occurs_in(self, mode: Mode, abort: bool) -> bool {
        match (self, mode, abort) {
            (Point::Step(step), _, true) => Step::ABORT.contains(&step),
            (Point::Step(step), Mode::Discard, false) => Step::ALL.contains(&step),
            (Point::Step(step), Mode::Keep, false) => Step::KEEP.contains(&step),
            (Point::Fetch(_) | Point::Batch(_), Mode::Keep, false) => true,
            (Point::Fetch(_) | Point::Batch(_), _, _) => false,
        }
    }
}

/// What is told of each step done: [`ControlFlow::Break`] stops the
/// rebase there, as a death would (the tests' kill; the daemon's kills
/// itself and never returns).
pub type Reached<'a> = &'a mut dyn FnMut(Step) -> ControlFlow<()>;

/// What a rebase found in the volume's directory, before anything is
/// changed ([`stored`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stored {
    /// The volume file.
    pub volume: Volume,
    /// The present map's base.
    pub base: [u8; 32],
    /// Its pending cut.
    pub pending: Option<PendingCut>,
    /// Its rebase's mark.
    pub mark: Option<RebaseMark>,
    /// The present blocks' bytes, which a discard drops.
    pub present_bytes: u64,
    /// The copies of held cuts' bytes (`copies.img`'s length), which a
    /// discard drops.
    pub copies_bytes: u64,
}

/// Why [`stored`] found no rebase to make.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotStored {
    /// The volume is not `cache`: it has no base to rebase.
    NotCache,
    /// Anything else, said.
    Other(String),
}

/// What the volume in `dir` stores ([`Stored`]): the volume file, the
/// home image checked as an open checks it (there, its block within the
/// write unit, of the volume's size: a volume the open refuses is not
/// rebased, and its local data stays as it is), and the present map
/// read as an open reads it (the file synced first, which writes
/// nothing). Nothing is written.
pub fn stored<D: Dir>(dir: &D) -> Result<Stored, NotStored> {
    let volume = Volume::read(dir).map_err(|e| NotStored::Other(e.to_string()))?;
    if volume.policy != Policy::Cache {
        return Err(NotStored::NotCache);
    }
    super::start::open_home(dir, &volume, true).map_err(|e| NotStored::Other(e.to_string()))?;
    let (map, _) = super::start::read_present(dir, &volume, super::Mutants::default())
        .map_err(|e| NotStored::Other(e.to_string()))?;
    let base = map
        .base()
        .ok_or_else(|| NotStored::Other("the present map names no base commit".into()))?;
    let copies_bytes = match dir.open(super::COPIES_NAME) {
        Ok(file) => file.len().map_err(|e| NotStored::Other(e.to_string()))?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => 0,
        Err(e) => return Err(NotStored::Other(e.to_string())),
    };
    Ok(Stored {
        volume,
        base,
        pending: map.pending(),
        mark: map.rebase_mark(),
        present_bytes: map.figures().0 * skyzfs_blk::BLOCK_SIZE,
        copies_bytes,
    })
}

/// Step R1: write `record` into `dir`, by [`REBASE_NEW_NAME`], synced,
/// renamed over [`REBASE_NAME`], and the directory synced; then
/// `reached` is told [`Step::Record`]. `Ok(false)` where `reached` broke
/// off there.
pub fn begin<D: Dir>(dir: &D, record: &Record, reached: Reached<'_>) -> io::Result<bool> {
    match dir.remove(REBASE_NEW_NAME) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let mut file = dir.create(REBASE_NEW_NAME)?;
    file.write_at(0, &record.encode())?;
    file.sync()?;
    drop(file);
    dir.rename(REBASE_NEW_NAME, REBASE_NAME)?;
    dir.sync()?;
    Ok(reached(Step::Record).is_continue())
}

/// What a discard did ([`finish`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Discarded {
    /// Every step done.
    Done {
        /// Whether the image was punched: false where its file system
        /// cannot deallocate, and the blocks stay allocated, never read
        /// again.
        punched: bool,
    },
    /// `reached` broke off after this step.
    Stopped(Step),
}

/// Steps R2 to R6 of `record`'s discard, in `dir`, whose record R1 wrote
/// ([module docs](self)): each idempotent, each told to `reached` once
/// done. Any error leaves the record for a re-run.
pub fn finish<D: Dir>(dir: &D, record: &Record, reached: Reached<'_>) -> Result<Discarded, String> {
    finish_with(dir, record, reached, RebaseMutants::default())
}

pub(crate) fn finish_with<D: Dir>(
    dir: &D,
    record: &Record,
    reached: Reached<'_>,
    mutants: RebaseMutants,
) -> Result<Discarded, String> {
    if record.mode != Mode::Discard {
        // A keep's record is ended by a keep only (M3.10): a discard of
        // it would drop what the keep was asked to keep.
        return Err(format!(
            "{REBASE_NAME} is a {}'s, not a discard's",
            record.mode.name()
        ));
    }
    let volume = Volume::read(dir).map_err(|e| e.to_string())?;
    if volume.identity != record.identity {
        return Err(format!(
            "{REBASE_NAME} is another volume's (identity {}), not this one's",
            hex(&record.identity)
        ));
    }
    // R1's directory sync, again: a run before this one may have died,
    // or seen that sync fail, after the record was renamed in, and the
    // record must be durable before R2 marks the header begun (a power
    // cut would otherwise leave the mark with no record, which neither a
    // start nor a re-run gets out of).
    if !mutants.has(RebaseMutants::RERUN_SKIPS_DIR_SYNC) {
        dir.sync()
            .map_err(|e| format!("syncing the directory: {e}"))?;
    }
    let (mut map, mut file) = super::start::read_present(dir, &volume, super::Mutants::default())
        .map_err(|e: Unreadable| e.to_string())?;
    map.plant_rebase(mutants);
    let write = |map: &mut PresentMap, file: &mut D::File, pages: Vec<(u64, skyzfs_blk::Buf)>| {
        for (at, page) in pages {
            file.write_at(at, &page)?;
        }
        map.sync_begin();
        let synced = file.sync();
        map.synced(synced.is_ok());
        synced
    };
    let mut punched = None;
    let punch = || -> Result<bool, String> {
        let mut home = dir
            .open(HOME_NAME)
            .map_err(|e| format!("{HOME_NAME}: {e}"))?;
        let done = match home.deallocate(0, volume.size) {
            Ok(()) => true,
            Err(e) if e.kind() == io::ErrorKind::Unsupported => false,
            Err(e) => return Err(format!("punching {HOME_NAME}: {e}")),
        };
        home.sync()
            .map_err(|e| format!("syncing {HOME_NAME}: {e}"))?;
        Ok(done)
    };
    if mutants.has(RebaseMutants::PUNCH_BEFORE_MAP) {
        // The defect: the image goes before the map says it is absent.
        punched = Some(punch()?);
    }
    // What a run before this one left: the mutant below skips the slots
    // of a header it marked rebased.
    let rebased = matches!(map.rebase_mark(), Some(RebaseMark::Rebased(_)));
    // R2.
    map.set_rebase_mark(Some(RebaseMark::Begun(record.approved)));
    let header = map.write_begin_header();
    write(&mut map, &mut file, header).map_err(|e| format!("writing the present map: {e}"))?;
    if reached(Step::Begun).is_break() {
        return Ok(Discarded::Stopped(Step::Begun));
    }
    // R3.
    if !mutants.has(RebaseMutants::NO_NEW_TOKEN) {
        let mut token = [0u8; 16];
        getrandom::fill(&mut token).map_err(|e| format!("no random bytes: {e}"))?;
        crate::volume::write_start_token(dir, token)
            .map_err(|e| format!("writing the start token: {e}"))?;
    }
    match dir.remove(super::COPIES_NAME) {
        Ok(()) => dir
            .sync()
            .map_err(|e| format!("syncing the directory: {e}"))?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("removing {}: {e}", super::COPIES_NAME)),
    }
    if reached(Step::Token).is_break() {
        return Ok(Discarded::Stopped(Step::Token));
    }
    // R4: the slots, every one, then the header.
    let skip = rebased && mutants.has(RebaseMutants::RERUN_SKIPS_SLOTS);
    if !skip {
        map.empty_all();
    }
    map.set_base(record.approved.head);
    map.clear_pending();
    map.set_rebase_mark(Some(RebaseMark::Rebased(record.approved)));
    if mutants.has(RebaseMutants::HEADER_BEFORE_SLOTS) {
        // The defect: the header first, then the slots.
        let header = map.write_begin_header();
        write(&mut map, &mut file, header).map_err(|e| format!("writing the present map: {e}"))?;
        if reached(Step::Slots).is_break() {
            return Ok(Discarded::Stopped(Step::Slots));
        }
        let slots = map.write_begin();
        write(&mut map, &mut file, slots).map_err(|e| format!("writing the present map: {e}"))?;
    } else {
        let slots = map.write_begin_slots();
        write(&mut map, &mut file, slots).map_err(|e| format!("writing the present map: {e}"))?;
        if reached(Step::Slots).is_break() {
            return Ok(Discarded::Stopped(Step::Slots));
        }
        let header = map.write_begin_header();
        write(&mut map, &mut file, header).map_err(|e| format!("writing the present map: {e}"))?;
    }
    if reached(Step::Map).is_break() {
        return Ok(Discarded::Stopped(Step::Map));
    }
    // R5, after R4's sync.
    let punched = match punched {
        Some(done) => done,
        None => punch()?,
    };
    if reached(Step::Punch).is_break() {
        return Ok(Discarded::Stopped(Step::Punch));
    }
    // R6.
    match dir.remove(REBASE_NAME) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("removing {REBASE_NAME}: {e}")),
    }
    dir.sync()
        .map_err(|e| format!("syncing the directory: {e}"))?;
    if reached(Step::Removed).is_break() {
        return Ok(Discarded::Stopped(Step::Removed));
    }
    Ok(Discarded::Done { punched })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub mod keep;

#[cfg(test)]
mod tests;
