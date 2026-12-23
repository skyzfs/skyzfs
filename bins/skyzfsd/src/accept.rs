//! `skyzfsd accept-refs` (M4.5f step f4; the daemon plan's §1.11.7, with
//! its Q8 amendment): accept the bucket's refs of an encrypted volume as
//! its mark's, which clears a refusal recorded in `refs.mark`.
//!
//! ```text
//! skyzfsd accept-refs --dir DIR [--run-dir DIR] [--yes]
//!                     (--passphrase-file PATH | --passphrase-env NAME | --passphrase-stdin
//!                      | --recovery-key-file PATH) [--slot N]
//!                     [--kdf-lock-dir DIR] [--kdf-lock-wait-s N]
//! ```
//!
//! The passphrase is always asked, and the volume is unlocked **in this
//! process** (the KDF under the node's lock, as `serve`'s start): a
//! passphrase that does not open `sb.copy` is exit 19 before anything
//! else, the channel included. Then:
//!
//! - **No daemon holds the volume** (its lock is taken here): the
//!   bucket's version V is read with the key, what it would accept is
//!   said (the mark's `seq` and head, V's, whether V's head descends from
//!   the mark's, the snapshot rows added, removed and changed), and with
//!   `--yes` the mark is written from V, the refusal cleared (an S′ kept
//!   where V is the very version the mark holds,
//!   `MarkFile::accepting`). Without `--yes` nothing is written.
//! - **A daemon serves it**: the channel's `accept-refs-begin` gives a
//!   challenge and what the daemon would accept, which is said; with
//!   `--yes` the answer carries the MAC of the challenge and V under a
//!   key derived from the volume key (`LineageKey::accept_refs_mac`), and
//!   the daemon checks it and writes its mark. The daemon runs no KDF and
//!   never sends a MAC. A held volume whose daemon does not answer the
//!   channel is exit 5.
//!
//! Exits: 0 said (and with `--yes`, written); 2 usage, a plain volume, or
//! a mark of another volume; 5 held by a daemon that does not answer;
//! 19 the passphrase does not open the volume, or the daemon refused the
//! proof; 1 anything else (the challenge used or past its 60 s, the
//! bucket's refs moved: run again).

use std::path::Path;
use std::sync::Arc;

use skynbd_refs::VersionView;
use skynbd_types::CommitHash;
use skyzfs_crypt::LineageKey;
use skyzfs_upload::mark::{diff, hex, Descent, MarkFile, MarkFiles};

use crate::cli::{Accepting, Exit, Volume};
use crate::commands::Output;
use crate::control::{AcceptRefsAnswer, ChallengeReply, Code, Reply, Request};
use crate::remote::Remote;
use crate::start::{Key, Unlocker};

/// What `accept-refs` does outside itself: the unlock (`serve`'s steps 3
/// to 5, in this process), the volume's lock, the channel, the bucket and
/// the mark's file. The daemon's own ([`InWorld`]), or a test's.
pub trait World {
    /// `PR_SET_DUMPABLE` 0: the first thing `accept-refs` does, as the
    /// other commands that read a passphrase do.
    fn not_dumpable(&mut self) -> std::io::Result<()>;
    /// The volume's key, unlocked as `by` says, with its `refs.mark`.
    fn unlock(
        &mut self,
        by: &Unlocker<'_>,
        remote: &Remote,
        encryption: &crate::remote::Encryption,
    ) -> Result<Key, crate::start::Refused>;
    /// Take the volume's lock: `Ok(true)` taken (held until the world is
    /// dropped), `Ok(false)` a daemon holds it.
    fn lock(&mut self, dir: &Path) -> Result<bool, String>;
    /// Ask the daemon that serves the volume.
    fn ask(&mut self, volume: &Volume, request: &Request) -> std::io::Result<Reply>;
    /// The bucket's version of the volume's refs, read with `key`, and
    /// whether its head descends from `h`.
    fn bucket(
        &mut self,
        remote: &Remote,
        key: &Arc<LineageKey>,
        h: Option<CommitHash>,
    ) -> Result<(VersionView, Descent), String>;
    /// Write `refs.mark` in `dir`.
    fn write_mark(&mut self, dir: &Path, mark: &MarkFile) -> std::io::Result<()>;
}

fn out(exit: Exit, out: String, err: String) -> Output {
    Output { exit, out, err }
}

fn said(exit: Exit, why: impl std::fmt::Display) -> Output {
    out(exit, String::new(), format!("skyzfsd: {why}\n"))
}

/// What is said of the mark and the version that would be accepted.
struct Summary {
    mark: Option<(u64, CommitHash)>,
    refused: Option<(u64, u8)>,
    seq: u64,
    head: Option<CommitHash>,
    descends: Option<Option<u64>>,
    counts: (u64, u64, u64),
    names: String,
}

fn summary(s: &Summary) -> String {
    let mark = match s.mark {
        Some((seq, head)) => format!("the mark: seq {seq}, head {}", hex(&head)),
        None => "the mark: none accepted yet".to_string(),
    };
    let refused = match s.refused {
        Some((seq, rule)) => format!(", refused by rule {rule} at seq {seq}"),
        None => ", no refusal".to_string(),
    };
    let head = s.head.map_or_else(|| "none".to_string(), |h| hex(&h));
    let descends = match s.descends {
        Some(Some(by)) => format!("descends from the mark's head by {by} commits"),
        Some(None) => "does NOT descend from the mark's head".to_string(),
        None => "descent from the mark's head not known".to_string(),
    };
    let (added, removed, changed) = s.counts;
    let names = if s.names.is_empty() {
        String::new()
    } else {
        format!(": {}", s.names)
    };
    format!(
        "{mark}{refused}\nthe bucket's refs: seq {}, head {head}, which {descends}\n\
         snapshot rows: {added} added, {removed} removed, {changed} changed{names}\n",
        s.seq
    )
}

/// `accept-refs`.
pub fn accept(accepting: &Accepting, world: &mut dyn World) -> Output {
    if let Err(e) = world.not_dumpable() {
        return said(
            Exit::Error,
            format!("the process could not be made not dumpable (PR_SET_DUMPABLE): {e}"),
        );
    }
    let dir = &accepting.volume.dir;
    let shown = dir.display();
    let remote = match crate::remote::read(dir) {
        Ok(Some(remote)) => remote,
        Ok(None) => {
            return said(
                Exit::Usage,
                format!("{shown} has no place in object storage"),
            )
        }
        Err(why) => return said(Exit::Error, why),
    };
    let Some(encryption) = remote.encryption else {
        return said(
            Exit::Usage,
            format!("{shown}: the volume is not encrypted: it has no refs mark"),
        );
    };
    // The unlock, in this process, before anything else: a passphrase
    // that does not open sb.copy is 19 before any request of the channel.
    let by = Unlocker {
        dir,
        key: &accepting.key,
        serve_without_upload: false,
        command: "accept-refs",
    };
    let (key, mark) = match world.unlock(&by, &remote, &encryption) {
        Ok(Key::Unlocked { key, mark, .. }) => (key, mark.map(|m| *m)),
        Ok(_) => {
            return said(
                Exit::Error,
                format!("{shown}: the volume's key could not be had"),
            )
        }
        Err(refused) => return said(refused.exit, refused.why),
    };
    let identity = match crate::encrypted::identity_of(remote.id, &key) {
        Ok(identity) => identity,
        Err(e) => return said(Exit::Error, format!("the key's check value: {e}")),
    };
    let taken = match world.lock(dir) {
        Ok(taken) => taken,
        Err(why) => return said(Exit::Error, why),
    };
    if !taken {
        return served(accepting, world, &remote, &key);
    }
    let h = mark.as_ref().map(|m| m.head);
    let (view, descent) = match world.bucket(&remote, &key, h) {
        Ok(read) => read,
        Err(why) => return said(Exit::Error, format!("reading the bucket's refs: {why}")),
    };
    let from = mark.as_ref().map(|m| m.snaps.clone()).unwrap_or_default();
    let d = diff(&from, &skyzfs_upload::mark::snaps_of(&view.rows));
    let names: Vec<String> = d
        .added
        .iter()
        .map(|n| format!("+{n}"))
        .chain(d.removed.iter().map(|n| format!("-{n}")))
        .chain(d.changed.iter().map(|n| format!("~{n}")))
        .collect();
    let summary = summary(&Summary {
        mark: mark.as_ref().map(|m| (m.seq, m.head)),
        refused: mark
            .as_ref()
            .and_then(|m| m.refused)
            .map(|r| (r.seq, r.rule.number())),
        seq: view.seq,
        head: view.rows.head(),
        descends: match &descent {
            Descent::By(by) => Some(Some(*by)),
            Descent::Not => Some(None),
            Descent::Unknown(_) => None,
        },
        counts: (
            d.added.len() as u64,
            d.removed.len() as u64,
            d.changed.len() as u64,
        ),
        names: names.join(","),
    });
    if !accepting.yes {
        return out(
            Exit::Done,
            format!("{summary}nothing written: run again with --yes to accept these refs\n"),
            String::new(),
        );
    }
    // S′ kept where V is the very version the mark holds and S′ was
    // admitted on: a killed daemon's PUT on it may still land (the audit
    // after thread 4991587837 of the review of #364).
    let Some(file) = MarkFile::accepting(identity, &view, mark.as_ref()) else {
        return said(
            Exit::Error,
            "the bucket's refs name no head: nothing to accept",
        );
    };
    match world.write_mark(dir, &file) {
        Ok(()) => out(
            Exit::Done,
            format!("{summary}refs.mark written: seq {} accepted\n", view.seq),
            String::new(),
        ),
        Err(e) => said(Exit::Error, format!("{shown}: writing refs.mark: {e}")),
    }
}

/// A daemon holds the volume: the channel's challenge, said, and with
/// `--yes` answered with the proof of the key.
fn served(
    accepting: &Accepting,
    world: &mut dyn World,
    remote: &Remote,
    key: &LineageKey,
) -> Output {
    let held = |why: String| {
        said(
            Exit::RefusedHeld,
            format!(
                "a daemon holds this volume and its channel does not answer accept-refs \
                 ({why}): stop it, or run again once its channel answers. Nothing was written"
            ),
        )
    };
    let c = match world.ask(&accepting.volume, &Request::AcceptRefsBegin) {
        Ok(Reply::Challenge(c)) => c,
        Ok(Reply::Refused(code, why)) => return held(format!("refused {}: {why}", code.word())),
        Ok(other) => return held(format!("answered `{}`", other.line())),
        Err(e) => return held(e.to_string()),
    };
    let summary = summary(&Summary {
        mark: c.mark,
        refused: c.refused,
        seq: c.seq,
        head: c.head,
        descends: c.descends,
        counts: (c.added, c.removed, c.changed),
        names: c.names.clone(),
    });
    if !accepting.yes {
        return out(
            Exit::Done,
            format!("{summary}nothing written: run again with --yes to accept these refs\n"),
            String::new(),
        );
    }
    answer(accepting, world, remote, key, &c, summary)
}

/// The answer to the challenge `c`, and what the daemon said of it.
fn answer(
    accepting: &Accepting,
    world: &mut dyn World,
    remote: &Remote,
    key: &LineageKey,
    c: &ChallengeReply,
    summary: String,
) -> Output {
    let mac = match key.accept_refs_mac(&remote.id.0.to_bytes(), &c.challenge, c.seq, &c.digest) {
        Ok(mac) => mac,
        Err(e) => return said(Exit::Error, format!("the proof of the key: {e}")),
    };
    let request = Request::AcceptRefsAnswer(AcceptRefsAnswer {
        challenge: c.challenge,
        seq: c.seq,
        digest: c.digest,
        mac,
    });
    match world.ask(&accepting.volume, &request) {
        Ok(Reply::Accepted) => out(
            Exit::Done,
            format!(
                "{summary}the daemon wrote refs.mark: seq {} accepted\n",
                c.seq
            ),
            String::new(),
        ),
        Ok(Reply::Refused(Code::Proof, why)) => said(Exit::DoesNotOpen, why),
        Ok(Reply::Refused(code, why)) => said(
            Exit::Error,
            format!("the daemon refused the answer ({}): {why}", code.word()),
        ),
        Ok(other) => said(
            Exit::Error,
            format!(
                "the daemon answered `{}`: nothing is known written",
                other.line()
            ),
        ),
        Err(e) => said(
            Exit::Error,
            format!("the daemon's answer: {e}: run again to see what it holds"),
        ),
    }
}

/// The daemon's world: `serve`'s steps and Argon2id for the unlock, the
/// volume's lock in its directory, its channel, and the bucket through a
/// client of its own.
#[cfg(target_os = "linux")]
#[derive(Default)]
pub struct InWorld {
    lock: Option<skyzfs_local::fs::FsLock>,
}

#[cfg(target_os = "linux")]
impl World for InWorld {
    fn not_dumpable(&mut self) -> std::io::Result<()> {
        skyzfs_keys::not_dumpable()
    }

    fn unlock(
        &mut self,
        by: &Unlocker<'_>,
        remote: &Remote,
        encryption: &crate::remote::Encryption,
    ) -> Result<Key, crate::start::Refused> {
        crate::start::unlock_by(
            by,
            &mut crate::start::OwnSteps,
            &skyzfs_crypt::Argon2id,
            remote,
            encryption,
        )
    }

    fn lock(&mut self, dir: &Path) -> Result<bool, String> {
        let fs =
            skyzfs_local::fs::FsDir::new(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        match skyzfs_local::inplace::lock(&fs) {
            Ok(lock) => {
                self.lock = Some(lock);
                Ok(true)
            }
            Err(skyzfs_local::inplace::OpenError::Locked) => Ok(false),
            Err(e) => Err(format!("locking the volume: {e}")),
        }
    }

    fn ask(&mut self, volume: &Volume, request: &Request) -> std::io::Result<Reply> {
        let socket = crate::control::socket_path(&volume.run_dir, &volume.dir)?;
        crate::control::ask(&socket, request, &[], crate::control::ASK_LIMIT)
    }

    fn bucket(
        &mut self,
        remote: &Remote,
        key: &Arc<LineageKey>,
        h: Option<CommitHash>,
    ) -> Result<(VersionView, Descent), String> {
        crate::upload::within(crate::upload::PLACE_LIMIT, async {
            let (objects, refs) = crate::upload::connect(remote, Some(Arc::clone(key))).await;
            let view = refs
                .version_view(remote.id)
                .await
                .map_err(|e| e.to_string())?
                .ok_or("the bucket holds no refs object of the volume")?;
            let descent = skyzfs_upload::mark::descent(&objects, remote.id, &view, h).await;
            Ok((view, descent))
        })
    }

    fn write_mark(&mut self, dir: &Path, mark: &MarkFile) -> std::io::Result<()> {
        crate::encrypted::DirFiles(dir.to_path_buf()).write(&mark.encode())
    }
}

// Its tests are in `crate::start`'s (`start/tests/accept.rs`), beside
// the start's stand-in KDF and volumes.
