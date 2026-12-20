//! `refs.mark`: node A's guard against an older or forked refs object of
//! an encrypted volume (M4.5f step f4; the encryption note's §6 and the
//! daemon plan's §1.11).
//!
//! # The file
//!
//! `refs.mark` in the volume's directory, written whole (a new file,
//! synced, renamed, the directory synced: the caller's [`MarkFiles`]),
//! of an encrypted volume only. Version 1, one key per line:
//!
//! ```text
//! skyzfs-refs-mark 1
//! volume <ULID>
//! lineage <ULID>
//! kcv <32 hex>
//! seq <u64>
//! body <64 hex>
//! head <64 hex>
//! rows <64 hex>
//! inflight none|<64 hex>
//! refused none|<seq> <head: 64 hex or none> <rule 1..4>
//! snaps <count>
//! snap <64 hex> <name>        (count lines, by name)
//! ```
//!
//! `volume`, `lineage` and `kcv` say whose it is; `seq`, `body` and
//! `head` are m, the body's digest and H of the version last accepted;
//! `rows` is S, the digest of its snapshot rows, and `inflight` S′, the
//! one a publish or retire in flight will make; `refused` the refusal
//! recorded. The `snap` lines name the snapshot rows S covers, each with
//! the hash of its value, so that `accept-refs` can say which were added
//! and removed (the plan's §1.11.7; an addition to its layout).
//!
//! # The four rules
//!
//! A version R of the refs object is accepted only where (note §6):
//!
//! 1. R's `seq` is at least m;
//! 2. at `seq` = m, R's body digest is the mark's;
//! 3. R's head is H or a descendant of H by parents: in a running daemon
//!    H itself or a commit of H′, the commits this daemon has sent made
//!    on H whose outcome it has not seen; at a start, by a walk from R's
//!    head by parent hashes to H, at most [`WALK_LIMIT`] commits;
//! 4. R's snapshot rows digest to S, or to S′ while one is in flight.
//!
//! **The rows digest** ([`rows_digest`]) covers the `snap/<t>` refs and
//! the `skyzfs/snap/<t>` meta rows and nothing else: never a pin, a pin
//! row, a reader's row or the cut row.
//!
//! **Where they run.** [`Mark`] is the [`RefsGuard`] of every refs store
//! of the serving daemon's three views: each write passes it after the
//! version it is made on was read and opened, and before its PUT. A
//! start ([`MarkCheck`], before the lease's first take) reads one
//! version ([`ObjectRefStore::version_view`]) and judges it, rule 3 by
//! the walk. **S′** is recorded by the guard itself: a write that changes
//! the snapshot rows (a publish, a retire) is admitted only once the mark
//! is written with S′ = the rows it makes, and once its outcome is known
//! (it landed, or a later read shows the rows) S is that outcome and S′
//! is cleared, written again. S′ is one slot: another change of the rows,
//! made on the version an unresolved S′ was admitted on, is deferred (no
//! verdict, nothing sent) until a newer version settles S′ (N1, the review
//! of #364). A start that finds S′ accepts S or S′ and writes the bucket's
//! as S before anything else, but where it reads the very version S′ was
//! admitted on (its `seq` and body), whose If-Match the write's PUT still
//! holds: S′ is kept there, and settled by the lease's take, the first
//! guarded write, before any uploader work ([`MarkFile::accepting`]; the
//! review of #364, thread 4991587837). `accept-refs` does the same.
//!
//! **H′ across a kill: the start's window** (M4.5g; the lead's ruling,
//! option 2, no change to the file). H′ is kept in memory only, so a start
//! begins with none; a commit of H′ that landed before the start read the
//! bucket is restored by the start's walk. One whose PUT was in flight at
//! the kill may land later, under its If-Match on the start's version.
//! From a start's acceptance until the first guarded write after it lands
//! (the window), a version past the start's whose head is neither H nor of
//! H′ is no verdict, whoever reads it (a write's `admit`, the sweep's
//! check): nothing is recorded or counted, and the guard is disarmed, so
//! every write and sweep is refused with nothing recorded and nothing sent
//! (the uploader has no lease then, so it does no work). Rules 1 and 2
//! are judged before it, so a replay is refused there as anywhere. The
//! keeper makes the start's check again before its next take
//! ([`MarkCheck::again`]): the version read is judged as at a start, rules
//! 1, 2 and 4 and the walk from its head to H, which accepts only a head
//! that descends from H and records rule 3 otherwise. The first write that
//! lands closes the window: no PUT made on the start's version can land
//! after it.
//!
//! **Only an authenticated verdict is recorded** (the lead's ruling on
//! #318's vet, item 1): a store error or a timeout on the refs GET or on
//! a commit GET of the walk, and a commit not found, reach no verdict and
//! record nothing (a commit not found is counted in
//! [`MarkFigures::walk_missing`]); a refs object refused at its opening
//! (its tag, or any `RefError::Format`) is counted
//! ([`MarkFigures::auth_object`]) and not recorded. A rule that
//! fails on an authentic version records a refusal in the file at once,
//! with a sync, and it is sticky: every later write is refused, a start
//! refuses before it reads, until `accept-refs` writes the mark from the
//! bucket's version ([`Mark::finish_accept`] on a serving daemon, after
//! the client proved it holds the key; [`MarkFile::of`] in its own
//! process otherwise).
//!
//! **The sweep's check** (M4.5g; the note's §6 and the daemon plan's
//! §6.2): a sweep reads its roots from one version ([`SweepCheck`], one
//! GET), which [`Mark::check`] judges by rules 1, 2 and 4 and rule 3 in its
//! running form, as a write's version is judged; only a rule failing on
//! the version opened is recorded (a store error, a timeout and a tag that
//! fails are no verdict). A version that passes is written to `refs.mark`
//! before the sweep's first DELETE.
//!
//! **Lazily written** otherwise: the mark in memory moves at every
//! version accepted, and is written at most once per lease renewal
//! period and at least every [`LAZY_COMMITS`] commits, and at an orderly
//! stop ([`Mark::flush`]).

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use skynbd_engine::sweep::{RootsVersion, Unread};
use skynbd_format::{Codec, Commit};
use skynbd_refs::{
    Admitted, ObjectRefStore, RefError, RefsGuard, RefsRows, Refused, Rows, VersionView,
};
use skynbd_store::{ObjectStore, StoreError};
use skynbd_types::{CommitHash, VolumeId};
use skyzfs_crypt::{LineageKey, ACCEPT_REFS_CHALLENGE_LEN};

use crate::lease::{StartCheck, StartChecked};
use crate::plant::{planted, Plant};

/// The file's name in the volume's directory.
pub const MARK_FILE: &str = "refs.mark";

/// The file's first line: its version.
pub const FIRST_LINE: &str = "skyzfs-refs-mark 1";

/// The most commits a start's walk reads from R's head to H (rule 3).
pub const WALK_LIMIT: u64 = 256;

/// The most commits accepted between two writes of the file: the walk's
/// bound.
pub const LAZY_COMMITS: u64 = 256;

/// How long a serving daemon's `accept-refs` challenge is good for, on
/// the monotonic clock.
pub const CHALLENGE_LIFE: Duration = Duration::from_secs(60);

/// What the rows digest begins with.
pub const ROWS_LABEL: &[u8] = b"skyzfs/refs-mark/rows/v1";

/// The prefix of a snapshot's ref.
const SNAP_REF: &str = "snap/";
/// The prefix of a snapshot's meta row (`crate::publish`'s rows).
const SNAP_ROW: &str = crate::publish::SNAP_ROW_PREFIX;

/// Whose a mark is: the volume, its lineage and its key's KCV.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identity {
    /// The volume's id.
    pub volume: VolumeId,
    /// The lineage id.
    pub lineage: VolumeId,
    /// The key check value.
    pub kcv: [u8; 16],
}

/// A rule of the mark, by the note's number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rule {
    /// 1: `seq` below the mark's.
    Seq,
    /// 2: the mark's `seq` with another body.
    Body,
    /// 3: head not H nor a descendant of it.
    Head,
    /// 4: snapshot rows other than the mark's.
    Rows,
}

impl Rule {
    /// The rule's number, 1 to 4.
    pub fn number(self) -> u8 {
        match self {
            Rule::Seq => 1,
            Rule::Body => 2,
            Rule::Head => 3,
            Rule::Rows => 4,
        }
    }

    /// The rule of `number`.
    pub fn of(number: u8) -> Option<Rule> {
        match number {
            1 => Some(Rule::Seq),
            2 => Some(Rule::Body),
            3 => Some(Rule::Head),
            4 => Some(Rule::Rows),
            _ => None,
        }
    }

    /// The status key's last word (`refs_replay_refusals_<word>`).
    pub fn word(self) -> &'static str {
        match self {
            Rule::Seq => "seq",
            Rule::Body => "body",
            Rule::Head => "head",
            Rule::Rows => "rows",
        }
    }

    fn index(self) -> usize {
        usize::from(self.number() - 1)
    }
}

/// A refusal as the mark records it: the version refused and the rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refusal {
    /// The refused version's `seq`.
    pub seq: u64,
    /// Its head, where it names one.
    pub head: Option<CommitHash>,
    /// The rule that failed.
    pub rule: Rule,
}

impl Refusal {
    /// The refusal in words, short enough for the status's 128 bytes.
    pub fn said(&self) -> String {
        let head = self
            .head
            .map_or_else(|| "none".to_string(), |h| hex(&h[..8]));
        format!(
            "refs refused: rule {} ({}) at seq {}, head {head}: accept-refs",
            self.rule.number(),
            self.rule.word(),
            self.seq
        )
    }
}

/// The file `refs.mark` ([module docs](self)).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkFile {
    /// Whose it is.
    pub identity: Identity,
    /// m: the highest `seq` accepted.
    pub seq: u64,
    /// That version's body digest.
    pub body: [u8; 32],
    /// H: its head.
    pub head: CommitHash,
    /// S: the snapshot rows' digest.
    pub rows: [u8; 32],
    /// S′: the digest a publish or retire in flight will make.
    pub inflight: Option<[u8; 32]>,
    /// The refusal recorded.
    pub refused: Option<Refusal>,
    /// The snapshot rows S covers, by name, with their values' hashes.
    pub snaps: BTreeMap<String, [u8; 32]>,
}

/// A mark that could not be read, or that is not this volume's.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MarkError {
    /// The file is not a mark of version 1, and why.
    #[error("refs.mark is not a mark this daemon reads: {0}")]
    Malformed(String),
    /// The file could not be read or written.
    #[error("refs.mark: {0}")]
    Io(String),
    /// The mark is another volume's: which of the three differs.
    #[error("refs.mark is not this volume's: {0}")]
    Foreign(String),
}

impl MarkFile {
    /// The mark of `identity` at `view`, the version accepted: no S′, no
    /// refusal. `None` where the version names no head.
    pub fn of(identity: Identity, view: &VersionView) -> Option<Self> {
        Some(Self {
            identity,
            seq: view.seq,
            body: view.digest,
            head: view.rows.head()?,
            rows: rows_digest(&view.rows),
            inflight: None,
            refused: None,
            snaps: snaps_of(&view.rows),
        })
    }

    /// The mark that accepts `view` in place of `previous` (a start's
    /// check, `accept-refs` on a serving daemon or in its own process):
    /// [`Self::of`], no refusal, and S′ settled, unless `previous` holds
    /// that very version (its `seq` and body digest) and an S′. A write
    /// whose S′ was admitted on that version may still land: its PUT's
    /// connection dropped after the body was sent, or the daemon was
    /// killed in it, and its If-Match on that version still holds. S′ is
    /// then kept (the review of #364, thread 4991587837), and settled when
    /// a newer version is read or a write of the daemon lands past it,
    /// as on a serving daemon; the lease's take, the first guarded write
    /// after a start and before any uploader work, does either.
    pub fn accepting(
        identity: Identity,
        view: &VersionView,
        previous: Option<&MarkFile>,
    ) -> Option<Self> {
        let mut file = Self::of(identity, view)?;
        if let Some(previous) = previous {
            if (previous.seq, previous.body) == (view.seq, view.digest)
                && !planted(Plant::StartSettlesUnchanged)
            {
                file.inflight = previous.inflight;
            }
        }
        Some(file)
    }

    /// Which of volume, lineage and KCV differ from `identity`'s, in
    /// words; `None` where none does.
    pub fn foreign(&self, identity: &Identity) -> Option<String> {
        let mut differ = Vec::new();
        if self.identity.volume != identity.volume {
            differ.push(format!(
                "its volume id is {}, not {}",
                self.identity.volume, identity.volume
            ));
        }
        if self.identity.lineage != identity.lineage {
            differ.push(format!(
                "its lineage is {}, not {}",
                self.identity.lineage, identity.lineage
            ));
        }
        if self.identity.kcv != identity.kcv {
            differ.push(format!(
                "its KCV is {}, not {}",
                hex(&self.identity.kcv),
                hex(&identity.kcv)
            ));
        }
        (!differ.is_empty()).then(|| differ.join("; "))
    }

    /// The file's bytes.
    pub fn encode(&self) -> Vec<u8> {
        let opt = |o: &Option<[u8; 32]>| o.map_or_else(|| "none".to_string(), |d| hex(&d));
        let refused = match &self.refused {
            None => "none".to_string(),
            Some(r) => format!(
                "{} {} {}",
                r.seq,
                r.head.map_or_else(|| "none".to_string(), |h| hex(&h)),
                r.rule.number()
            ),
        };
        let mut out = format!(
            "{FIRST_LINE}\nvolume {}\nlineage {}\nkcv {}\nseq {}\nbody {}\nhead {}\nrows {}\n\
             inflight {}\nrefused {refused}\nsnaps {}\n",
            self.identity.volume,
            self.identity.lineage,
            hex(&self.identity.kcv),
            self.seq,
            hex(&self.body),
            hex(&self.head),
            hex(&self.rows),
            opt(&self.inflight),
            self.snaps.len()
        );
        for (name, value) in &self.snaps {
            out.push_str(&format!("snap {} {name}\n", hex(value)));
        }
        out.into_bytes()
    }

    /// The mark in `bytes`, or why it is not one.
    pub fn decode(bytes: &[u8]) -> Result<Self, MarkError> {
        let bad = |why: String| MarkError::Malformed(why);
        let text = std::str::from_utf8(bytes).map_err(|_| bad("not UTF-8".into()))?;
        let body = text
            .strip_suffix('\n')
            .ok_or_else(|| bad("no final newline".into()))?;
        let mut lines = body.split('\n');
        let first = lines.next().unwrap_or_default();
        if first != FIRST_LINE {
            return Err(bad(format!(
                "the first line is `{first}`, not `{FIRST_LINE}`"
            )));
        }
        let mut field = |key: &str| -> Result<&str, MarkError> {
            let line = lines
                .next()
                .ok_or_else(|| bad(format!("the line `{key}` is missing")))?;
            line.strip_prefix(key)
                .and_then(|rest| rest.strip_prefix(' '))
                .ok_or_else(|| bad(format!("`{line}` is not the line `{key}`")))
        };
        let volume = ulid_of(field("volume")?, "volume")?;
        let lineage = ulid_of(field("lineage")?, "lineage")?;
        let kcv =
            unhex::<16>(field("kcv")?).ok_or_else(|| bad("kcv is not 32 hex digits".into()))?;
        let seq = decimal(field("seq")?, "seq")?;
        let digest = |text: &str, key: &str| {
            unhex::<32>(text).ok_or_else(|| bad(format!("{key} is not 64 hex digits")))
        };
        let body_digest = digest(field("body")?, "body")?;
        let head = digest(field("head")?, "head")?;
        let rows = digest(field("rows")?, "rows")?;
        let inflight = match field("inflight")? {
            "none" => None,
            text => Some(digest(text, "inflight")?),
        };
        let refused = match field("refused")? {
            "none" => None,
            text => {
                let words: Vec<&str> = text.split(' ').collect();
                let [seq, head, rule] = words.as_slice() else {
                    return Err(bad(format!("refused `{text}` is not seq, head and rule")));
                };
                let head = match *head {
                    "none" => None,
                    h => Some(digest(h, "the refused head")?),
                };
                let rule = decimal(rule, "the refused rule")?;
                let rule = u8::try_from(rule)
                    .ok()
                    .and_then(Rule::of)
                    .ok_or_else(|| bad(format!("the refused rule {rule} is not 1 to 4")))?;
                Some(Refusal {
                    seq: decimal(seq, "the refused seq")?,
                    head,
                    rule,
                })
            }
        };
        let count = decimal(field("snaps")?, "snaps")?;
        let mut snaps = BTreeMap::new();
        for _ in 0..count {
            let text = field("snap")?;
            let (value, name) = text
                .split_once(' ')
                .ok_or_else(|| bad(format!("snap `{text}` is not a hash and a name")))?;
            if name.is_empty() || name.contains('\r') {
                return Err(bad(format!("snap `{text}` has no name")));
            }
            let value = digest(value, "a snap's hash")?;
            if snaps.insert(name.to_string(), value).is_some() {
                return Err(bad(format!("the snap {name} is given twice")));
            }
        }
        if let Some(extra) = lines.next() {
            return Err(bad(format!("a line after the last: `{extra}`")));
        }
        Ok(Self {
            identity: Identity {
                volume,
                lineage,
                kcv,
            },
            seq,
            body: body_digest,
            head,
            rows,
            inflight,
            refused,
            snaps,
        })
    }
}

fn ulid_of(text: &str, key: &str) -> Result<VolumeId, MarkError> {
    let id = ulid::Ulid::from_string(text)
        .map_err(|_| MarkError::Malformed(format!("{key} is not a ULID: `{text}`")))?;
    if id.to_string() != text {
        return Err(MarkError::Malformed(format!(
            "{key} is not a canonical ULID: `{text}`"
        )));
    }
    Ok(VolumeId(id))
}

fn decimal(text: &str, key: &str) -> Result<u64, MarkError> {
    let canonical = !text.is_empty()
        && text.bytes().all(|b| b.is_ascii_digit())
        && (text == "0" || !text.starts_with('0'));
    if !canonical {
        return Err(MarkError::Malformed(format!(
            "{key} is not a number: `{text}`"
        )));
    }
    text.parse()
        .map_err(|_| MarkError::Malformed(format!("{key} is out of range: `{text}`")))
}

/// `bytes` in lowercase hex.
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let lower = text
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if text.len() != 2 * N || !lower {
        return None;
    }
    let mut out = [0u8; N];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}

/// The snapshot rows' digest (the plan's §1.11.5): BLAKE3 over
/// [`ROWS_LABEL`], then each `snap/` ref (kind 1, its commit) and each
/// `skyzfs/snap/` meta row (kind 2, its bytes), in (kind, name) order,
/// each as kind (1 byte) ‖ name length (u32 BE) ‖ name ‖ value length
/// (u32 BE) ‖ value. Nothing else of the rows is in it.
pub fn rows_digest(rows: &RefsRows) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(ROWS_LABEL);
    let mut entry = |kind: u8, name: &str, value: &[u8]| {
        h.update(&[kind]);
        h.update(&(name.len() as u32).to_be_bytes());
        h.update(name.as_bytes());
        h.update(&(value.len() as u32).to_be_bytes());
        h.update(value);
    };
    for (name, value) in rows.refs.iter().filter(|(n, _)| n.starts_with(SNAP_REF)) {
        entry(1, name, &value.commit);
    }
    for (key, value) in rows.meta.iter().filter(|(k, _)| k.starts_with(SNAP_ROW)) {
        entry(2, key, value);
    }
    if planted(Plant::RowsDigestHasPins) {
        for (name, holders) in &rows.pins {
            for holder in holders {
                entry(3, name, holder.as_bytes());
            }
        }
        for (key, value) in rows
            .meta
            .iter()
            .filter(|(k, _)| k.starts_with(crate::publish::PIN_ROW_PREFIX))
        {
            entry(4, key, value);
        }
    }
    *h.finalize().as_bytes()
}

/// The snapshot rows of `rows`, by name, each with its value's hash.
pub fn snaps_of(rows: &RefsRows) -> BTreeMap<String, [u8; 32]> {
    let refs = rows
        .refs
        .iter()
        .filter(|(n, _)| n.starts_with(SNAP_REF))
        .map(|(n, v)| (n.clone(), *blake3::hash(&v.commit).as_bytes()));
    let meta = rows
        .meta
        .iter()
        .filter(|(k, _)| k.starts_with(SNAP_ROW))
        .map(|(k, v)| (k.clone(), *blake3::hash(v).as_bytes()));
    refs.chain(meta).collect()
}

/// The snapshot rows added, removed and changed from `from` to `to`, by
/// name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SnapDiff {
    /// In `to` only.
    pub added: Vec<String>,
    /// In `from` only.
    pub removed: Vec<String>,
    /// In both, with another value.
    pub changed: Vec<String>,
}

/// [`SnapDiff`] of `from` and `to`.
pub fn diff(from: &BTreeMap<String, [u8; 32]>, to: &BTreeMap<String, [u8; 32]>) -> SnapDiff {
    let mut out = SnapDiff::default();
    for (name, value) in to {
        match from.get(name) {
            None => out.added.push(name.clone()),
            Some(was) if was != value => out.changed.push(name.clone()),
            Some(_) => {}
        }
    }
    out.removed = from
        .keys()
        .filter(|name| !to.contains_key(*name))
        .cloned()
        .collect();
    out
}

/// Where a mark is kept: the volume's directory in the daemon
/// (`refs.mark`, written whole with its syncs), memory in the tests.
pub trait MarkFiles: Send + Sync {
    /// The file's bytes; `None` where there is none.
    fn read(&self) -> io::Result<Option<Vec<u8>>>;
    /// Replace the file with `bytes`, durably.
    fn write(&self, bytes: &[u8]) -> io::Result<()>;
    /// Remove the file, durably; none there is not an error.
    fn remove(&self) -> io::Result<()>;
}

/// A mark kept in memory ([`MarkFiles`]): for the tests, and for what
/// must not touch a disk. Clones share the file.
#[derive(Debug, Clone, Default)]
pub struct MemoryFiles {
    file: Arc<Mutex<Option<Vec<u8>>>>,
    writes: Arc<Mutex<u64>>,
}

impl MemoryFiles {
    /// The file's bytes now.
    pub fn bytes(&self) -> Option<Vec<u8>> {
        self.file.lock().ok().and_then(|f| f.clone())
    }

    /// The file now, decoded.
    pub fn mark(&self) -> Option<MarkFile> {
        self.bytes().and_then(|b| MarkFile::decode(&b).ok())
    }

    /// How many writes were made.
    pub fn writes(&self) -> u64 {
        self.writes.lock().map(|w| *w).unwrap_or(0)
    }

    /// Put `bytes` as the file, as a person or a test would.
    pub fn put(&self, bytes: Option<Vec<u8>>) {
        if let Ok(mut f) = self.file.lock() {
            *f = bytes;
        }
    }
}

impl MarkFiles for MemoryFiles {
    fn read(&self) -> io::Result<Option<Vec<u8>>> {
        Ok(self.bytes())
    }

    fn write(&self, bytes: &[u8]) -> io::Result<()> {
        if planted(Plant::MarkMemoryOnly) {
            return Ok(());
        }
        self.put(Some(bytes.to_vec()));
        if let Ok(mut w) = self.writes.lock() {
            *w += 1;
        }
        Ok(())
    }

    fn remove(&self) -> io::Result<()> {
        self.put(None);
        Ok(())
    }
}

/// The mark in `files`, read and decoded: `None` where there is none.
pub fn read_mark(files: &dyn MarkFiles) -> Result<Option<MarkFile>, MarkError> {
    match files.read() {
        Ok(Some(bytes)) => MarkFile::decode(&bytes).map(Some),
        Ok(None) => Ok(None),
        Err(e) => Err(MarkError::Io(e.to_string())),
    }
}

/// What [`keep_or_replace`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kept {
    /// There was no mark.
    None,
    /// The mark is this volume's (a retried create's): kept.
    Own,
    /// The mark was another volume's, or not a mark: removed, and why.
    Replaced(String),
}

/// What `create` and `clone` do with a mark in the directory they are
/// given (note §6): one of another volume id, lineage or KCV, or one
/// that is not a mark, is removed (the caller says so on standard error
/// and writes its own once its refs land); this volume's own is kept.
/// `identity` is `None` for a plain volume, which has no mark: any mark
/// there is another volume's.
pub fn keep_or_replace(
    files: &dyn MarkFiles,
    identity: Option<&Identity>,
) -> Result<Kept, MarkError> {
    let why = match read_mark(files) {
        Ok(None) => return Ok(Kept::None),
        Ok(Some(mark)) => match identity {
            Some(identity) => match mark.foreign(identity) {
                None => return Ok(Kept::Own),
                Some(why) => why,
            },
            None => format!(
                "it is the mark of the encrypted volume {}, and this volume is plain",
                mark.identity.volume
            ),
        },
        Err(MarkError::Malformed(why)) => why,
        Err(e) => return Err(e),
    };
    if planted(Plant::MarkForeignKept) {
        return Ok(Kept::Own);
    }
    files.remove().map_err(|e| MarkError::Io(e.to_string()))?;
    Ok(Kept::Replaced(why))
}

/// The mark's figures, for the status (version 32's `refs_*` keys).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MarkFigures {
    /// `refs_seq_high`: the highest `seq` accepted by this serve.
    pub seq_high: u64,
    /// `refs_seq_mark`: the `seq` of the mark on disk.
    pub seq_mark: u64,
    /// `refs_replay_refusals_*`: refusals by rule, 1 to 4.
    pub refusals: [u64; 4],
    /// `refs_refused`: a refusal is recorded.
    pub refused: bool,
    /// `refs_walk_missing`: walks that met a commit not found.
    pub walk_missing: u64,
    /// `accept_refs_refused`: `accept-refs` answers refused for a wrong
    /// MAC.
    pub accept_refused: u64,
    /// Refs objects refused at their opening at a start's check, a tag
    /// that fails or any other `RefError::Format` (into
    /// `auth_failures_object`).
    pub auth_object: u64,
}

/// A challenge pending on a serving daemon ([`Mark::begin_accept`]).
#[derive(Debug, Clone)]
pub struct Pending {
    /// The challenge, N.
    pub challenge: [u8; ACCEPT_REFS_CHALLENGE_LEN],
    /// When it was made, on the monotonic clock.
    pub made: Instant,
    /// The version V the daemon read at the begin.
    pub view: VersionView,
    /// The mark in memory at the begin, `seq` and body digest: an answer
    /// is refused as moved where the mark has moved since (a write of
    /// this daemon landed), so that it never puts the mark back.
    pub mark_at: Option<(u64, [u8; 32])>,
}

/// An answer to a challenge, as the client sends it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answer {
    /// The challenge it answers.
    pub challenge: [u8; ACCEPT_REFS_CHALLENGE_LEN],
    /// V's `seq`, as the client was told.
    pub seq: u64,
    /// V's body digest.
    pub digest: [u8; 32],
    /// The MAC under K_acc ([`LineageKey::accept_refs_mac`]).
    pub mac: [u8; 32],
}

/// Why an `accept-refs` answer was refused on a serving daemon.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AcceptRefused {
    /// No challenge of this value is pending: never made, already
    /// answered, or replaced by a later begin.
    #[error("no such challenge is pending (used, replaced or never made): ask again")]
    Unknown,
    /// The challenge is older than [`CHALLENGE_LIFE`].
    #[error("the challenge is older than 60 s: ask again")]
    Expired,
    /// The MAC is not the key's.
    #[error("the answer does not prove the volume's key")]
    Proof,
    /// The bucket's version is no longer V, or the answer is not of V.
    #[error("the refs changed: run again ({0})")]
    Moved(String),
    /// The mark could not be written, or the bucket read.
    #[error("{0}")]
    Failed(String),
}

/// What a serving daemon answers a begin with (the plan's §1.11.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Challenge {
    /// N.
    pub challenge: [u8; ACCEPT_REFS_CHALLENGE_LEN],
    /// The mark as it stands: `seq` and head; `None` where none was
    /// accepted yet.
    pub mark: Option<(u64, CommitHash)>,
    /// The refusal recorded.
    pub refused: Option<Refusal>,
    /// V.
    pub view: VersionView,
    /// Whether V's head descends from H, and by how many commits.
    pub descent: Descent,
    /// The snapshot rows from the mark's to V's.
    pub diff: SnapDiff,
}

/// Whether a head descends from H ([`walk`]), as said to a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Descent {
    /// By this many commits (0: it is H).
    By(u64),
    /// It does not: a commit with no parent, or more than
    /// [`WALK_LIMIT`].
    Not,
    /// Not known: the walk could not finish, and why.
    Unknown(String),
}

/// The mark of a serving daemon: the guard of its refs stores, its start
/// check's state and its `accept-refs` challenge ([module docs](self)).
pub struct Mark {
    identity: Identity,
    files: Box<dyn MarkFiles>,
    lazy: Duration,
    inner: Mutex<Inner>,
}

struct Inner {
    /// The mark in memory; `None` until a version is accepted, where no
    /// file was found.
    file: Option<MarkFile>,
    /// Whether a start's check accepted a version: before it, every write
    /// is refused (with nothing recorded).
    armed: bool,
    /// H′: commits sent made on H whose outcome is not seen.
    inflight_heads: BTreeSet<CommitHash>,
    /// The start's window: the `seq` a start's check accepted, until the
    /// first guarded write after it lands (M4.5g, H′ across a kill). A
    /// version past it whose head is neither H nor of H′ is no verdict
    /// there ([`Mark::unknown_in_the_window`]).
    window: Option<u64>,
    commits_since_write: u64,
    last_write: Instant,
    /// Whether the mark in memory holds what `refs.mark` may not: the
    /// last write of the file failed (M4.5g, B1, the review of #364).
    /// Cleared by a write that succeeds, which writes the whole mark.
    unsaved: bool,
    figures: MarkFigures,
    challenge: Option<Pending>,
}

impl std::fmt::Debug for Mark {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mark")
            .field("identity", &self.identity)
            .finish_non_exhaustive()
    }
}

/// What a start's judgement of rules 1, 2 and 4 found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Judged {
    /// No mark: the version is taken as the first.
    First,
    /// Rules 1, 2 and 4 pass; rule 3 needs a walk from the version's
    /// head to `to` (H), unless it is H.
    Walk {
        /// H.
        to: CommitHash,
    },
    /// A rule failed, and the refusal is recorded.
    Refused(Refusal),
}

impl Mark {
    /// The mark of the volume `identity` names, from its file `file`
    /// (read at the start; `None` where there was none), kept in `files`,
    /// written lazily at most once per `lazy` (a lease renewal period).
    /// A file of another volume is [`MarkError::Foreign`].
    pub fn new(
        identity: Identity,
        file: Option<MarkFile>,
        files: Box<dyn MarkFiles>,
        lazy: Duration,
    ) -> Result<Arc<Self>, MarkError> {
        if let Some(why) = file.as_ref().and_then(|f| f.foreign(&identity)) {
            return Err(MarkError::Foreign(why));
        }
        let figures = MarkFigures {
            seq_mark: file.as_ref().map_or(0, |f| f.seq),
            refused: file.as_ref().is_some_and(|f| f.refused.is_some()),
            ..MarkFigures::default()
        };
        Ok(Arc::new(Self {
            identity,
            files,
            lazy,
            inner: Mutex::new(Inner {
                file,
                armed: false,
                inflight_heads: BTreeSet::new(),
                window: None,
                commits_since_write: 0,
                last_write: Instant::now(),
                unsaved: false,
                figures,
                challenge: None,
            }),
        }))
    }

    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        match self.inner.lock() {
            Ok(inner) => inner,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// Whose it is.
    pub fn identity(&self) -> Identity {
        self.identity
    }

    /// The refusal recorded, where one is.
    pub fn refused(&self) -> Option<Refusal> {
        self.inner().file.as_ref().and_then(|f| f.refused)
    }

    /// The mark as it stands in memory.
    pub fn file(&self) -> Option<MarkFile> {
        self.inner().file.clone()
    }

    /// The figures for the status.
    pub fn figures(&self) -> MarkFigures {
        let inner = self.inner();
        MarkFigures {
            refused: inner.file.as_ref().is_some_and(|f| f.refused.is_some()),
            ..inner.figures
        }
    }

    /// Whether a start's check accepted a version (the guard admits).
    pub fn armed(&self) -> bool {
        self.inner().armed
    }

    /// H′, for the tests.
    pub fn inflight_heads(&self) -> Vec<CommitHash> {
        self.inner().inflight_heads.iter().copied().collect()
    }

    /// Write the mark as it stands (an orderly stop).
    pub fn flush(&self) -> io::Result<()> {
        let mut inner = self.inner();
        self.write(&mut inner)
    }

    fn write(&self, inner: &mut Inner) -> io::Result<()> {
        let Some(file) = &inner.file else {
            return Ok(());
        };
        if let Err(e) = self.files.write(&file.encode()) {
            inner.unsaved = true;
            return Err(e);
        }
        inner.unsaved = false;
        inner.figures.seq_mark = file.seq;
        inner.commits_since_write = 0;
        inner.last_write = Instant::now();
        Ok(())
    }

    /// Record `refusal` (rule `rule` on `view`): in memory and in the
    /// file at once, and counted.
    fn record(&self, inner: &mut Inner, view: &VersionView, rule: Rule) -> Refusal {
        let refusal = Refusal {
            seq: view.seq,
            head: view.rows.head(),
            rule,
        };
        inner.figures.refusals[rule.index()] += 1;
        if let Some(file) = inner.file.as_mut() {
            file.refused = Some(refusal);
        }
        if !planted(Plant::RefusalNotSticky) {
            // A file that cannot be written keeps the refusal in memory:
            // it is written again at the next write.
            let _ = self.write(inner);
        }
        refusal
    }

    /// Rules 1, 2 and 4 on `view` against the mark (S or S′ both taken
    /// for rule 4): the rule that fails, if one does.
    fn rules(file: &MarkFile, view: &VersionView) -> Option<Rule> {
        if view.seq < file.seq {
            return Some(Rule::Seq);
        }
        if view.seq == file.seq && view.digest != file.body && !planted(Plant::MarkSameSeqAnyBody) {
            return Some(Rule::Body);
        }
        let rows = rows_digest(&view.rows);
        if rows != file.rows && Some(rows) != file.inflight && !planted(Plant::MarkNoRows) {
            return Some(Rule::Rows);
        }
        None
    }

    /// The mark's `seq` as it stands, 0 with none: taken before a read of
    /// the refs object whose version is judged after (the sweep's check, a
    /// guarded write), so that a version below the mark only because a
    /// write of this daemon landed while the read was in flight is told
    /// from a replay ([`Self::moved_during`]; M4.5g, B1).
    fn seq_before_read(&self) -> u64 {
        self.inner().file.as_ref().map_or(0, |f| f.seq)
    }

    /// Whether `view`, read from a read begun with the mark at `since`,
    /// is a version the mark moved past during the read: its `seq` at or
    /// above `since` and below the mark's. The mark moves during a read
    /// when a write of this daemon (a lease's renewal, a commit) lands, or
    /// when another read of this daemon is judged, which may be of another
    /// writer's version (node B's pin). That is no verdict, and nothing is
    /// recorded: the mark judged no version below `since`. A version below
    /// `since` is a replay, refused by rule 1.
    fn moved_during(file: &MarkFile, view: &VersionView, since: u64) -> bool {
        view.seq < file.seq && view.seq >= since && !planted(Plant::MovedMarkRefused)
    }

    /// Whether `view` is a version past the start's, read in the start's
    /// window (from a start's acceptance until the first guarded write
    /// after it lands), whose head is neither H nor a commit of H′ (M4.5g,
    /// H′ across a kill; the lead's ruling, option 2). H′ is kept in
    /// memory only, so a commit of this daemon whose PUT was in flight at
    /// a kill, made on H under an If-Match on the start's version, may land
    /// after the start read that version and before the lease's take lands;
    /// its head is then one the mark does not know. Such a version is no
    /// verdict: nothing is recorded or counted, the guard is disarmed (every
    /// write and sweep refused, with nothing recorded), and the keeper makes
    /// the start's check again ([`MarkCheck::again`]), whose walk accepts
    /// only a head that descends from H and records rule 3 otherwise. Once
    /// a write after the start lands, no PUT made on the start's version can
    /// land, and the window is closed.
    fn unknown_in_the_window(inner: &Inner, file: &MarkFile, view: &VersionView) -> bool {
        let Some(start) = inner.window else {
            return false;
        };
        view.seq > start
            && view
                .rows
                .head()
                .is_none_or(|c| c != file.head && !inner.inflight_heads.contains(&c))
    }

    /// The guard disarmed by a version [`Self::unknown_in_the_window`]: the
    /// words of the no verdict.
    fn disarm_in_the_window(inner: &mut Inner, view: &VersionView, start: u64) -> String {
        inner.armed = false;
        format!(
            "refs seq {} is past the start's seq {start}, with a head the mark does not know, \
             before the first write after the start landed: no verdict, nothing recorded; the \
             start's check is made again",
            view.seq
        )
    }

    /// A start's judgement of `view` by rules 1, 2 and 4 ([`Judged`]); a
    /// failure is recorded.
    pub fn judge_start(&self, view: &VersionView) -> Judged {
        let mut inner = self.inner();
        let Some(file) = inner.file.clone() else {
            return Judged::First;
        };
        if let Some(refusal) = file.refused {
            return Judged::Refused(refusal);
        }
        match Self::rules(&file, view) {
            Some(rule) => Judged::Refused(self.record(&mut inner, view, rule)),
            None => Judged::Walk { to: file.head },
        }
    }

    /// Record a refusal of `view` by rule 3, found by a start's walk.
    pub fn refuse_head(&self, view: &VersionView) -> Refusal {
        let mut inner = self.inner();
        self.record(&mut inner, view, Rule::Head)
    }

    /// Record a refusal of `view` by `rule` on no verdict: only the plant
    /// P38 does.
    fn refuse_planted(&self, view: Option<&VersionView>) {
        let mut inner = self.inner();
        let view = view.cloned().unwrap_or(VersionView {
            seq: 0,
            digest: [0; 32],
            rows: RefsRows::default(),
        });
        self.record(&mut inner, &view, Rule::Head);
    }

    /// A start's acceptance of `view`: S′ settled (S the bucket's rows,
    /// no S′), the mark moved to it, written, and the guard armed with H
    /// its head. Where `view` is the very version the mark holds and S′
    /// was admitted on, S′ is kept, written, and settled by the lease's
    /// take ([`MarkFile::accepting`]). The start's window opens at `view`
    /// ([module docs](self), the start's window). `Err` where the file cannot be
    /// written: nothing is armed, and the check is made again.
    pub fn accept_start(&self, view: &VersionView) -> io::Result<()> {
        let mut inner = self.inner();
        let Some(mut file) = MarkFile::accepting(self.identity, view, inner.file.as_ref()) else {
            return Err(io::Error::other("the refs object names no head"));
        };
        if planted(Plant::InflightNotSettled) {
            file.inflight = inner.file.as_ref().and_then(|f| f.inflight);
        }
        let previous = inner.file.replace(file);
        if let Err(e) = self.write(&mut inner) {
            inner.file = previous;
            return Err(e);
        }
        inner.armed = true;
        inner.inflight_heads.clear();
        inner.window = Some(view.seq);
        inner.figures.seq_high = inner.figures.seq_high.max(view.seq);
        Ok(())
    }

    /// Count a refs object refused at its opening at a start's check.
    pub fn count_auth(&self) {
        self.inner().figures.auth_object += 1;
    }

    /// Count a walk that met a commit not found.
    pub fn count_missing(&self) {
        self.inner().figures.walk_missing += 1;
    }

    /// A serving daemon's begin (the plan's §1.11.7): a new challenge, 32
    /// bytes of the operating system's generator, replacing any pending,
    /// good for [`CHALLENGE_LIFE`] from `now`, for the version `view`
    /// read with its `descent` from H.
    pub fn begin_accept(
        &self,
        now: Instant,
        view: VersionView,
        descent: Descent,
    ) -> Result<Challenge, String> {
        let mut challenge = [0u8; ACCEPT_REFS_CHALLENGE_LEN];
        getrandom::fill(&mut challenge)
            .map_err(|e| format!("no random bytes for a challenge: {e}"))?;
        let mut inner = self.inner();
        let mark = inner.file.as_ref().map(|f| (f.seq, f.head));
        let refused = inner.file.as_ref().and_then(|f| f.refused);
        let from = inner
            .file
            .as_ref()
            .map(|f| f.snaps.clone())
            .unwrap_or_default();
        let out = Challenge {
            challenge,
            mark,
            refused,
            diff: diff(&from, &snaps_of(&view.rows)),
            view: view.clone(),
            descent,
        };
        let mark_at = inner.file.as_ref().map(|f| (f.seq, f.body));
        inner.challenge = Some(Pending {
            challenge,
            made: now,
            view,
            mark_at,
        });
        Ok(out)
    }

    /// The challenge `answer` names, taken out before anything is checked
    /// (so that a challenge is answered once, right or wrong): refused
    /// where none such is pending, or it is past its life at `now`.
    pub fn take_challenge(
        &self,
        now: Instant,
        challenge: &[u8; 32],
    ) -> Result<Pending, AcceptRefused> {
        let mut inner = self.inner();
        let pending = match &inner.challenge {
            Some(p) if p.challenge == *challenge => p.clone(),
            _ => return Err(AcceptRefused::Unknown),
        };
        if !planted(Plant::AcceptChallengeReused) {
            inner.challenge = None;
        }
        if now.saturating_duration_since(pending.made) > CHALLENGE_LIFE {
            return Err(AcceptRefused::Expired);
        }
        Ok(pending)
    }

    /// The rest of an answer, on the challenge `pending` taken out: the
    /// MAC checked under `key` (constant time), the answer of V, and
    /// `current`, the bucket's version read now, still V. Then, under the
    /// mark's lock, the mark still as it was at the begin (a write of this
    /// daemon that landed after `current` was read would otherwise be put
    /// back: refused as moved), the mark is written from V, the refusal
    /// cleared, and the guard armed on V. The commits in flight H′ are
    /// kept where V's head is H (they were made on it and may still
    /// land), and emptied where it is not (none of them can land); S′ is
    /// kept where V is the very version the mark holds, and settled
    /// otherwise ([`MarkFile::accepting`]).
    pub fn finish_accept(
        &self,
        pending: &Pending,
        answer: &Answer,
        key: &LineageKey,
        current: &VersionView,
    ) -> Result<(), AcceptRefused> {
        let proved = key
            .accept_refs_mac_is(
                &self.identity.volume.0.to_bytes(),
                &pending.challenge,
                answer.seq,
                &answer.digest,
                &answer.mac,
            )
            .map_err(|e| AcceptRefused::Failed(format!("the proof could not be checked: {e}")))?;
        if !proved && !planted(Plant::AcceptMacUnchecked) {
            self.inner().figures.accept_refused += 1;
            return Err(AcceptRefused::Proof);
        }
        let v = &pending.view;
        if (answer.seq, answer.digest) != (v.seq, v.digest) {
            return Err(AcceptRefused::Moved(format!(
                "the answer is of seq {}, the challenge of seq {}",
                answer.seq, v.seq
            )));
        }
        if (current.seq, current.digest) != (v.seq, v.digest) {
            return Err(AcceptRefused::Moved(format!(
                "the bucket's refs are at seq {} now, not {}",
                current.seq, v.seq
            )));
        }
        let mut inner = self.inner();
        let first_built = planted(Plant::AcceptOverAMovingMark);
        let mark_now = inner.file.as_ref().map(|f| (f.seq, f.body));
        if mark_now != pending.mark_at && !first_built {
            return Err(AcceptRefused::Moved(format!(
                "the mark moved to seq {} since the challenge",
                mark_now.map_or(0, |(seq, _)| seq)
            )));
        }
        // S′ kept where V is the very version the mark holds and S′ was
        // admitted on: that write may still land (the audit after thread
        // 4991587837 of the review of #364).
        let file = MarkFile::accepting(self.identity, v, inner.file.as_ref())
            .ok_or_else(|| AcceptRefused::Failed("the refs object names no head".into()))?;
        let head_kept = inner.file.as_ref().map(|f| f.head) == Some(file.head);
        let previous = inner.file.replace(file);
        if let Err(e) = self.write(&mut inner) {
            inner.file = previous;
            return Err(AcceptRefused::Failed(format!("writing refs.mark: {e}")));
        }
        inner.armed = true;
        if !head_kept || first_built {
            inner.inflight_heads.clear();
        }
        inner.figures.seq_high = inner.figures.seq_high.max(v.seq);
        Ok(())
    }

    /// The sweep's check of `view`, the version it reads its roots from
    /// (M4.5g; the note's §6, the daemon plan's §6.2). A refusal recorded
    /// refuses at once, and so does a mark no start's check has armed;
    /// then rules 1, 2 and 4, and rule 3 in its running form (head is H
    /// or a commit of H′), as a write's version is judged, a rule that
    /// fails recorded at once (an authenticated verdict: the version was
    /// opened). A version that passes moves the mark in memory to it (S
    /// settled where its rows are S′; S′ kept where they are S, since an
    /// outcome not seen may still land) and is written to `refs.mark`
    /// before this returns, so before the sweep's first DELETE; a write
    /// that fails is no verdict, and the sweep deletes nothing. `since` is
    /// the mark's `seq` taken before `view` was read: a version below the
    /// mark and not below `since` was moved past by this daemon's own
    /// write during the read, and is no verdict either (B1): the sweep
    /// gives up and is made again at the next. So is a version past the
    /// start's with a head the mark does not know, in the start's window
    /// ([module docs](self), the start's window), which disarms the guard.
    pub fn check(&self, view: &VersionView, since: u64) -> Result<(), Unread> {
        let mut inner = self.inner();
        if let Some(refusal) = inner.file.as_ref().and_then(|f| f.refused) {
            return Err(Unread::Refused(refusal.said()));
        }
        if !inner.armed {
            return Err(Unread::Refused(
                "the refs mark has not accepted a version yet: nothing is swept".into(),
            ));
        }
        let Some(file) = inner.file.clone() else {
            return Err(Unread::Refused("no refs mark: nothing is swept".into()));
        };
        if Self::moved_during(&file, view, since) {
            return Err(Unread::NoVerdict {
                why: format!(
                    "the sweep's check: the refs read gave seq {}, and a write of this daemon \
                     moved the mark from seq {since} to {} during the read: swept at the next",
                    view.seq, file.seq
                ),
                auth: None,
            });
        }
        let rule = Self::rules(&file, view);
        if !matches!(rule, Some(Rule::Seq | Rule::Body))
            && Self::unknown_in_the_window(&inner, &file, view)
        {
            let start = inner.window.unwrap_or_default();
            return Err(Unread::NoVerdict {
                why: format!(
                    "the sweep's check: {}",
                    Self::disarm_in_the_window(&mut inner, view, start)
                ),
                auth: None,
            });
        }
        if let Some(rule) = rule {
            return Err(Unread::Refused(self.record(&mut inner, view, rule).said()));
        }
        // Rule 3, running: H, or a commit of H′ (a commit whose reply was
        // lost, seen landed).
        let mut h = file.head;
        match view.rows.head() {
            Some(c) if c == h => {}
            Some(c) if inner.inflight_heads.contains(&c) => {
                h = c;
                inner.inflight_heads.clear();
                inner.commits_since_write += 1;
            }
            _ if planted(Plant::MarkSeqOnly) => {}
            _ => {
                return Err(Unread::Refused(
                    self.record(&mut inner, view, Rule::Head).said(),
                ))
            }
        }
        let rows = rows_digest(&view.rows);
        let (settled, inflight) = if rows == file.rows {
            (file.rows, file.inflight)
        } else {
            (rows, None)
        };
        inner.file = Some(MarkFile {
            seq: file.seq.max(view.seq),
            body: if view.seq >= file.seq {
                view.digest
            } else {
                file.body
            },
            head: h,
            rows: settled,
            inflight,
            snaps: if rows == file.rows {
                file.snaps.clone()
            } else {
                snaps_of(&view.rows)
            },
            ..file
        });
        inner.figures.seq_high = inner.figures.seq_high.max(view.seq);
        if planted(Plant::SweepMarkUnwritten) {
            return Ok(());
        }
        self.write(&mut inner).map_err(|e| Unread::NoVerdict {
            why: format!("refs.mark could not be written before the sweep: {e}"),
            auth: None,
        })
    }
}

/// The rows of `view` as a sweep reads them: one version.
fn rows_of(view: VersionView) -> Rows {
    let RefsRows { refs, pins, meta } = view.rows;
    Rows {
        refs: refs.into_iter().collect(),
        pins: pins
            .into_iter()
            .flat_map(|(name, holders)| holders.into_iter().map(move |h| (name.clone(), h)))
            .collect(),
        meta: meta.into_iter().collect(),
        one_version: true,
    }
}

/// The sweep's reader of the version its roots come from (M4.5g): one GET
/// of the refs object ([`ObjectRefStore::version_view`]), judged by
/// [`Mark::check`]; the rows the sweep is handed are that version's.
/// Only a rule failing on the version opened is recorded: a store error
/// or a timeout on the GET, and a refs object refused at its opening (a
/// tag that fails, a header too short, any `RefError::Format`), are no
/// verdict (the sweep gives up with nothing deleted, and a refused object
/// is named a sealed object's failure for `auth_failures`, as a start's
/// check counts it: [`skynbd_engine::auth_failed`]).
pub struct SweepCheck<S> {
    mark: Arc<Mark>,
    refs: Arc<ObjectRefStore<S>>,
    vol: VolumeId,
}

impl<S: ObjectStore> SweepCheck<S> {
    /// The check of `vol`'s sweeps by `mark`, reading through `refs`.
    pub fn new(mark: Arc<Mark>, refs: Arc<ObjectRefStore<S>>, vol: VolumeId) -> Self {
        Self { mark, refs, vol }
    }

    /// The version read and judged: its rows, or why none.
    pub async fn run(&self, vol: VolumeId) -> Result<Rows, Unread> {
        if vol != self.vol {
            return Err(Unread::Refused(format!(
                "the sweep's check is of {}, not {vol}",
                self.vol
            )));
        }
        // The mark as the read begins: a renewal of this daemon's own may
        // land during it (B1).
        let since = self.mark.seq_before_read();
        let view = match self.refs.version_view(vol).await {
            Ok(Some(view)) => view,
            Ok(None) => {
                return Err(Unread::NoVerdict {
                    why: "the sweep's check: no refs object in the bucket".into(),
                    auth: None,
                })
            }
            Err(e @ RefError::Format(_)) => {
                let why = format!("the sweep's check: the refs object is refused: {e}");
                let auth = skynbd_engine::auth_failed(&skynbd_engine::EngineError::Refs(e));
                return Err(Unread::NoVerdict { why, auth });
            }
            Err(e) => {
                if planted(Plant::RefusalOnStoreError) {
                    self.mark.refuse_planted(None);
                }
                return Err(Unread::NoVerdict {
                    why: format!("the sweep's check: the refs GET: {e}"),
                    auth: None,
                });
            }
        };
        self.mark.check(&view, since)?;
        Ok(rows_of(view))
    }
}

impl<S: ObjectStore> RootsVersion for SweepCheck<S> {
    fn read(
        &self,
        vol: VolumeId,
    ) -> Pin<Box<dyn Future<Output = Result<Rows, Unread>> + Send + '_>> {
        Box::pin(self.run(vol))
    }
}

impl RefsGuard for Mark {
    fn before_read(&self, _: VolumeId) -> u64 {
        self.seq_before_read()
    }

    fn admit(
        &self,
        _: VolumeId,
        read: &VersionView,
        since: u64,
        after: &RefsRows,
    ) -> Result<Admitted, Refused> {
        let mut inner = self.inner();
        if let Some(refusal) = inner.file.as_ref().and_then(|f| f.refused) {
            if !planted(Plant::RefusalNotSticky) {
                return Err(Refused(refusal.said()));
            }
        }
        if !inner.armed {
            return Err(Refused(
                "the refs mark has not accepted a version yet: nothing is written".into(),
            ));
        }
        let Some(file) = inner.file.clone() else {
            return Err(Refused("no refs mark".into()));
        };
        // A write of this daemon landed during the read (B1): nothing is
        // recorded, and the write is read again, as after a lost etag race.
        if Self::moved_during(&file, read, since) {
            return Ok(Admitted::Moved);
        }
        // Rules 1 and 2 are judged first: a replay is refused in the
        // start's window as anywhere. A version past the start's with a
        // head the mark does not know is then no verdict in the window,
        // whatever its rows: the start's check made again judges it whole.
        let rule = Self::rules(&file, read);
        if !matches!(rule, Some(Rule::Seq | Rule::Body))
            && Self::unknown_in_the_window(&inner, &file, read)
        {
            let start = inner.window.unwrap_or_default();
            return Err(Refused(Self::disarm_in_the_window(&mut inner, read, start)));
        }
        if let Some(rule) = rule {
            return Err(Refused(self.record(&mut inner, read, rule).said()));
        }
        let rows_read = rows_digest(&read.rows);
        let rows_after = rows_digest(after);
        let on_the_marks =
            (read.seq, read.digest) == (file.seq, file.body) && rows_read == file.rows;
        // N1 (the review of #364): S′ is one slot. A write that changes
        // the snapshot rows, made on the version the mark holds while an S′
        // admitted there is unresolved, and whose rows are not that S′, is
        // deferred: nothing is recorded, nothing is sent, and S′ is kept.
        // The write S′ is of may still land (its PUT's connection dropped
        // after the body was sent, and the server may commit it under its
        // If-Match on this version); replacing S′ would leave its rows in
        // neither S nor S′, and the next read of them refused by rule 4.
        // The deferred write is made again by its caller later (a publish
        // backs off, a retire is answered with the error and made when asked again),
        // and is admitted once a newer version is read or one of this
        // daemon's writes lands past this one, either of which settles S′:
        // a conditional PUT on this version cannot land after it. The
        // lease's renewal and a commit leave the rows as they are and are
        // never deferred, so a renewal, due every third of the lease's
        // term, settles S′ whether the write landed or never will. The
        // same change made again (its rows S′) is admitted.
        if let Some(pending) = file.inflight {
            if on_the_marks
                && rows_after != rows_read
                && rows_after != pending
                && !planted(Plant::DifferentChangeAdmitted)
            {
                return Err(Refused(format!(
                    "refs write deferred: another change of the snapshot rows was admitted on \
                     seq {} and its outcome is not seen; made again once a newer version \
                     settles it",
                    file.seq
                )));
            }
        }
        // Rule 3, running: H, or a commit of H′.
        let head = read.rows.head();
        let mut h = file.head;
        if head != Some(h) {
            match head {
                Some(c) if inner.inflight_heads.contains(&c) => {
                    h = c;
                    inner.inflight_heads.clear();
                    inner.commits_since_write += 1;
                }
                _ if planted(Plant::MarkSeqOnly) => {}
                _ => return Err(Refused(self.record(&mut inner, read, Rule::Head).said())),
            }
        }
        // S′: a write that changes the snapshot rows is admitted once the
        // file holds S′ = the rows it makes; the rows read settle S. A
        // write that leaves the rows as they are, made on the version the
        // mark holds (its seq and body), keeps an S′ the mark has (B1, the
        // review of #364): another write of this daemon was admitted on
        // that version, and its outcome is not seen. It may have landed,
        // and this write then loses the etag race and reads its version
        // again; it may lose to this write, whose landing settles S. A
        // newer version read settles S as its rows say, as before.
        //
        // A write that changes the rows writes the mark before its PUT
        // also where the mark in memory holds its S′ already, if the last
        // write of the file failed (B1, the review of #364): the same
        // publish made again after its S′ could not be written computes
        // the same S′, which is in memory and not on disk. A write that leaves the rows as they are makes a version
        // whose rows the mark on disk accepts already (S and S′ in memory
        // are rows read from versions judged, or an S′ written before its
        // PUT, but for an S′ whose write failed, whose PUT was not sent),
        // so it is not refused because a write of the file failed.
        let inflight = if rows_after != rows_read {
            Some(rows_after)
        } else if on_the_marks && !planted(Plant::UnchangedWriteSettles) {
            file.inflight
        } else {
            None
        };
        let rows_changed = file.rows != rows_read || file.inflight != inflight;
        let unsaved =
            inner.unsaved && rows_after != rows_read && !planted(Plant::UnsavedSPrimeTrusted);
        let next = MarkFile {
            seq: file.seq.max(read.seq),
            body: if read.seq >= file.seq {
                read.digest
            } else {
                file.body
            },
            head: h,
            rows: rows_read,
            inflight,
            snaps: if file.rows == rows_read {
                file.snaps.clone()
            } else {
                snaps_of(&read.rows)
            },
            ..file
        };
        inner.file = Some(next);
        inner.figures.seq_high = inner.figures.seq_high.max(read.seq);
        if rows_changed || unsaved {
            self.write(&mut inner)
                .map_err(|e| Refused(format!("refs.mark could not be written: {e}")))?;
        }
        // H′: the commit this write sets head to, entered before its PUT.
        let moves = after.head();
        if moves != Some(h) && !planted(Plant::InflightCommitNotAccepted) {
            if let Some(c) = moves {
                inner.inflight_heads.insert(c);
            }
        }
        Ok(Admitted::Yes)
    }

    /// A write of this daemon landed at `written`. A completion older
    /// than the mark changes nothing (B1, the late reply): its reply came
    /// after a newer version was judged and the mark moved to it (a sweep's
    /// check, or another write of this daemon), and that version was made
    /// on this one, so taking the mark back to it would only reopen what
    /// the mark has closed. Its head is H's or behind it, and H′ was
    /// settled when the newer version was. A completion the mark has
    /// already observed (its `seq` and body digest the mark's) changes
    /// nothing either: the mark moved to it when a read judged it (a
    /// sweep's check, or the read of a later write of this daemon, whose
    /// S′ the mark may now hold), so it has nothing to settle, and settling
    /// would clear the later write's S′ before that write's outcome is
    /// known.
    ///
    /// Any write that lands closes the start's window: a PUT made on the
    /// start's version can no longer land.
    fn landed(&self, _: VolumeId, written: &VersionView) {
        let mut inner = self.inner();
        inner.window = None;
        let Some(file) = inner.file.clone() else {
            return;
        };
        if written.seq < file.seq && !planted(Plant::LateReplyTaken) {
            return;
        }
        if written.seq == file.seq
            && written.digest == file.body
            && !planted(Plant::ObservedReplyTaken)
        {
            return;
        }
        let head = written.rows.head().unwrap_or(file.head);
        if head != file.head {
            inner.inflight_heads.clear();
            inner.commits_since_write += 1;
        }
        let rows = rows_digest(&written.rows);
        let rows_changed = rows != file.rows || file.inflight.is_some();
        inner.file = Some(MarkFile {
            seq: written.seq,
            body: written.digest,
            head,
            rows,
            inflight: None,
            snaps: if rows == file.rows {
                file.snaps.clone()
            } else {
                snaps_of(&written.rows)
            },
            ..file
        });
        inner.figures.seq_high = inner.figures.seq_high.max(written.seq);
        let lazy_due = inner.commits_since_write >= LAZY_COMMITS
            || (inner.commits_since_write > 0 && inner.last_write.elapsed() >= self.lazy);
        if rows_changed || lazy_due || inner.unsaved {
            // A write that fails is made again at the next.
            let _ = self.write(&mut inner);
        }
    }
}

/// What a walk from a head to H found ([`walk`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Walked {
    /// H met after this many commits read (0: the head is H).
    Met(u64),
    /// A commit with no parent, after this many commits read: not a
    /// descendant (an authenticated verdict).
    NoParent(u64),
    /// [`WALK_LIMIT`] commits read without H (an authenticated verdict).
    Limit,
    /// A commit not found, at this depth: no verdict.
    Missing {
        /// The commit.
        commit: CommitHash,
        /// Its depth from the head, 1 for the head itself.
        depth: u64,
    },
    /// The store did not answer: no verdict.
    Store(String),
    /// A commit that fails its hash or does not decode: no verdict.
    Hash(String),
}

/// The walk of rule 3 (note §6): from `from` by parent hashes, each
/// commit of `vol` read from `objects` and checked against its name, to
/// `to`, at most `limit` commits read.
pub async fn walk<S: ObjectStore>(
    objects: &S,
    vol: VolumeId,
    from: CommitHash,
    to: CommitHash,
    limit: u64,
) -> Walked {
    let mut at = from;
    let mut read = 0u64;
    loop {
        if at == to {
            return Walked::Met(read);
        }
        if read >= limit {
            return Walked::Limit;
        }
        let bytes = match objects
            .get(&skynbd_engine::keys::commit(vol, &at), None)
            .await
        {
            Ok(bytes) => bytes,
            Err(StoreError::NotFound(_)) => {
                return Walked::Missing {
                    commit: at,
                    depth: read + 1,
                }
            }
            Err(e) => return Walked::Store(e.to_string()),
        };
        read += 1;
        if blake3::hash(&bytes).as_bytes() != &at {
            return Walked::Hash(format!(
                "the commit {} {}",
                hex(&at),
                skynbd_engine::ANOTHER_HASH
            ));
        }
        let commit = match Commit::decode(&bytes) {
            Ok(commit) => commit,
            Err(e) => return Walked::Hash(format!("the commit {}: {e}", hex(&at))),
        };
        match commit.parent {
            Some(parent) => at = parent,
            None => return Walked::NoParent(read),
        }
    }
}

/// The descent of `view`'s head from H, for a person ([`Descent`]).
pub async fn descent<S: ObjectStore>(
    objects: &S,
    vol: VolumeId,
    view: &VersionView,
    h: Option<CommitHash>,
) -> Descent {
    let (Some(head), Some(h)) = (view.rows.head(), h) else {
        return Descent::Unknown("no head to walk from or to".into());
    };
    match walk(objects, vol, head, h, WALK_LIMIT).await {
        Walked::Met(by) => Descent::By(by),
        Walked::NoParent(_) | Walked::Limit => Descent::Not,
        Walked::Missing { commit, depth } => Descent::Unknown(format!(
            "commit {} at depth {depth} not found",
            hex(&commit)
        )),
        Walked::Store(why) | Walked::Hash(why) => Descent::Unknown(why),
    }
}

/// A start's check of the mark ([module docs](self)), made before the
/// lease's first take, after step 8: a refusal recorded refuses before
/// any read; otherwise the bucket's version is read and judged, rule 3
/// by the walk, S′ settled, and the mark written and armed. It never
/// refuses the keeper for good: a refusal is the mark's, which the
/// uploader reads first, and an accepted `accept-refs` clears it.
///
/// Once passed, it is made again before the next take where the guard was
/// disarmed in the start's window ([`Self::again`]; M4.5g, H′ across a
/// kill): the version read is judged as at a start, rules 1, 2 and 4 and
/// the walk from its head to H, so that a head is accepted only where it
/// descends from H, and rule 3 is recorded otherwise.
pub struct MarkCheck<S> {
    mark: Arc<Mark>,
    refs: Arc<ObjectRefStore<S>>,
    objects: S,
    vol: VolumeId,
    /// Whether the check has passed once.
    passed: bool,
}

impl<S: ObjectStore + Clone> MarkCheck<S> {
    /// The check of `mark` for `vol`, reading its refs through `refs` and
    /// its commits from `objects`.
    pub fn new(mark: Arc<Mark>, refs: Arc<ObjectRefStore<S>>, objects: S, vol: VolumeId) -> Self {
        Self {
            mark,
            refs,
            objects,
            vol,
            passed: false,
        }
    }

    /// Whether the check, passed, must be made again before the next take:
    /// the guard was disarmed in the start's window.
    pub fn again(&self) -> bool {
        self.passed && !self.mark.armed()
    }

    /// The check, once.
    pub async fn run(&mut self) -> StartChecked {
        if let Some(refusal) = self.mark.refused() {
            return StartChecked::Retry(refusal.said());
        }
        let view = match self.refs.version_view(self.vol).await {
            Ok(Some(view)) => view,
            Ok(None) => {
                return StartChecked::Retry("the mark's check: no refs object in the bucket".into())
            }
            Err(RefError::Format(e)) => {
                self.mark.count_auth();
                return StartChecked::Retry(format!(
                    "the mark's check: the refs object is refused: {e}"
                ));
            }
            Err(e) => {
                if planted(Plant::RefusalOnStoreError) {
                    self.mark.refuse_planted(None);
                }
                return StartChecked::Retry(format!("the mark's check: the refs GET: {e}"));
            }
        };
        match self.mark.judge_start(&view) {
            Judged::Refused(refusal) => return StartChecked::Retry(refusal.said()),
            Judged::First => {}
            Judged::Walk { to } => {
                let Some(head) = view.rows.head() else {
                    let refusal = self.mark.refuse_head(&view);
                    return StartChecked::Retry(refusal.said());
                };
                let walked = if planted(Plant::MarkSeqOnly)
                    || (self.passed && planted(Plant::RewalkAnyHead))
                {
                    Walked::Met(0)
                } else {
                    walk(&self.objects, self.vol, head, to, WALK_LIMIT).await
                };
                match walked {
                    Walked::Met(_) => {}
                    Walked::NoParent(_) | Walked::Limit => {
                        let refusal = self.mark.refuse_head(&view);
                        return StartChecked::Retry(refusal.said());
                    }
                    Walked::Missing { commit, depth } => {
                        self.mark.count_missing();
                        if planted(Plant::RefusalOnStoreError) {
                            self.mark.refuse_planted(Some(&view));
                        }
                        return StartChecked::Retry(format!(
                            "waiting: commit {} of the refs walk not found (depth {depth} \
                             from head, toward the mark's {})",
                            hex(&commit[..8]),
                            hex(&to[..8])
                        ));
                    }
                    Walked::Store(why) | Walked::Hash(why) => {
                        if planted(Plant::RefusalOnStoreError) {
                            self.mark.refuse_planted(Some(&view));
                        }
                        return StartChecked::Retry(format!("the mark's walk: {why}"));
                    }
                }
            }
        }
        match self.mark.accept_start(&view) {
            Ok(()) => {
                self.passed = true;
                StartChecked::Passed
            }
            Err(e) => StartChecked::Retry(format!("writing refs.mark: {e}")),
        }
    }
}

impl<S: ObjectStore + Clone + Send + Sync> StartCheck for MarkCheck<S> {
    fn check(&mut self) -> Pin<Box<dyn Future<Output = StartChecked> + Send + '_>> {
        Box::pin(self.run())
    }

    fn again(&self) -> bool {
        MarkCheck::again(self)
    }
}

/// What a serving daemon's channel asks of the mark for `accept-refs`
/// (the plan's §1.11.7): the begin and the answer, each reading the
/// bucket's version itself.
pub trait AcceptDesk: Send + Sync {
    /// A begin: the challenge and what it would accept.
    fn begin(&self) -> Pin<Box<dyn Future<Output = Result<Challenge, String>> + Send + '_>>;
    /// An answer.
    fn answer(
        &self,
        answer: Answer,
    ) -> Pin<Box<dyn Future<Output = Result<(), AcceptRefused>> + Send + '_>>;
}

/// [`AcceptDesk`] of a mark, over the refs and the commits of `vol`, with
/// the key that checks the proof. It runs no KDF: the key is held.
pub struct AcceptOn<S> {
    /// The mark.
    pub mark: Arc<Mark>,
    /// The volume's refs, sealed under the key.
    pub refs: Arc<ObjectRefStore<S>>,
    /// Its objects, for the walk.
    pub objects: S,
    /// The volume.
    pub vol: VolumeId,
    /// The key.
    pub key: Arc<LineageKey>,
}

impl<S: ObjectStore + Clone + Send + Sync> AcceptOn<S> {
    async fn view(&self) -> Result<VersionView, String> {
        match self.refs.version_view(self.vol).await {
            Ok(Some(view)) => Ok(view),
            Ok(None) => Err("no refs object in the bucket".into()),
            Err(e) => Err(format!("the refs GET: {e}")),
        }
    }

    async fn begun(&self) -> Result<Challenge, String> {
        let view = self.view().await?;
        let h = self.mark.file().map(|f| f.head);
        let descent = descent(&self.objects, self.vol, &view, h).await;
        self.mark.begin_accept(Instant::now(), view, descent)
    }

    async fn answered(&self, answer: Answer) -> Result<(), AcceptRefused> {
        let pending = self
            .mark
            .take_challenge(Instant::now(), &answer.challenge)?;
        let current = self.view().await.map_err(AcceptRefused::Failed)?;
        self.mark
            .finish_accept(&pending, &answer, &self.key, &current)
    }
}

impl<S: ObjectStore + Clone + Send + Sync> AcceptDesk for AcceptOn<S> {
    fn begin(&self) -> Pin<Box<dyn Future<Output = Result<Challenge, String>> + Send + '_>> {
        Box::pin(self.begun())
    }

    fn answer(
        &self,
        answer: Answer,
    ) -> Pin<Box<dyn Future<Output = Result<(), AcceptRefused>> + Send + '_>> {
        Box::pin(self.answered(answer))
    }
}

#[cfg(test)]
pub(crate) mod tests;
