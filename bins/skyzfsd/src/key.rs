//! `skyzfsd key add`, `key remove`, `key change` and `key restore-header`
//! (M4.5f step f6, `docs/skyzfs-m4-encryption-daemon-plan.md` §1.7, "the
//! plan" below; the encryption note's §3.5 and §8).
//!
//! ```text
//! skyzfsd key add --dir DIR SOURCE [--slot N]
//!                 (--new-passphrase-file PATH | --new-recovery-key-file PATH)
//! skyzfsd key remove --dir DIR SOURCE [--slot N] --position N [--yes]
//! skyzfsd key change --dir DIR SOURCE [--slot N] --new-passphrase-file PATH
//! skyzfsd key restore-header --dir DIR --from FILE [--generation N] [--yes] [SOURCE [--slot N]]
//! ```
//!
//! Each is a process of its own, never a serving daemon's (its memory is
//! locked, and it runs no KDF after its start), and each may run while the
//! volume is served: `sb/0` changes only by a conditional PUT, and `serve`'s
//! next start finds `sb/0` equal to the `sb.copy` written here (or, at its
//! step 8, a verified successor of its own `sb.copy`).
//!
//! # A slot change (`add`, `remove`, `change`)
//!
//! 1. **Not dumpable** (`PR_SET_DUMPABLE` 0), first.
//! 2. `remote` read: an encrypted volume's, else exit 2.
//! 3. The new passphrase read (`add` and `change`), before any KDF: an
//!    empty one is exit 2 with no KDF run; a recovery key file to be made
//!    where a file is already is exit 2.
//! 4. `sb.copy` opened with SOURCE, under the node's KDF lock, with the
//!    expectation `remote` pins (`serve`'s steps 3 to 5,
//!    [`crate::start::unlock_by`]): exit 19 for a passphrase that does
//!    not open it, before any request. A directory with no `sb.copy` is
//!    refused (exit 1): the volume's next serve writes it from `sb/0`, or
//!    `key restore-header` puts one back.
//! 5. `sb/0` read with its version: it must be `sb.copy`, or a successor
//!    the key verifies with the same expectation and a higher generation
//!    (written by another node's slot change); anything else is exit 1.
//! 6. The new superblock from it, at the byte level
//!    (`VerifiedSuperblock::change_slot`): every other position byte for
//!    byte, the generation raised by one. `add`: a new slot at the lowest
//!    empty position (none: exit 2), of `SlotParams::DEFAULT` with a fresh
//!    salt (`GENERATED` for a recovery key); `remove`: `--position N`
//!    emptied (an empty position, the last slot, and without `--yes` the
//!    slot SOURCE opened: exit 2); `change`: the slot SOURCE opened
//!    replaced in place by a slot of the new passphrase, of today's
//!    parameters and a fresh salt, never the old slot's. `remove` and
//!    `change` refuse a position whose slot in the base is not the one
//!    `sb.copy` holds there (another node's change made it): exit 1,
//!    nothing written.
//! 7. **The KCV compared before the PUT**: a new slot is opened again with
//!    its passphrase, under the same KDF lock, and the superblock must
//!    open with `remote`'s expectation (its MAC, its KCV and the
//!    expectation's); a removal's superblock is verified under the key.
//!    Anything else is exit 1, nothing written.
//! 8. `add --new-recovery-key-file`: the file written (`O_EXCL`, mode
//!    0400) with the new slot's position and the new superblock, before
//!    the PUT, so that a slot that lands always has its passphrase on
//!    disk; removed again only where the PUT is known not to have landed.
//! 9. `sb/0` PUT with `IfMatch` of the version read: a concurrent change
//!    loses it (exit 1, nothing written: run again). A PUT answered as
//!    lost is read back first, since a retry of a PUT that landed is
//!    answered so too: where `sb/0` holds the change (it is the
//!    superblock put, or one the key verifies whose new slot's position
//!    holds the new slot) the command goes on as after a PUT answered;
//!    where it was read and does not, it lost; anything else (a read that
//!    fails, an `sb/0` that does not verify, a later `sb/0` after a
//!    removal) is not known, and a recovery key file is kept.
//! 10. `sb.copy` replaced, only after the PUT.
//!
//! # `restore-header`
//!
//! `sb/0` put back where it is missing or damaged (the note's §8): where
//! the directory has an `sb.copy`, that, and not the recovery key file
//! `--from` names (and it says so), as it is; from the recovery key file
//! otherwise, its superblock re-MACed at a generation one above the
//! highest known (the file's, `sb/0`'s where the key verifies it, and
//! `--generation N`), and `sb.copy` written after it; where `sb/0`
//! verifies, that is refused (exit 2, nothing written) unless `--yes`
//! is given, since the slots would revert. Either is opened
//! first, under the KDF lock with `remote`'s expectation, by SOURCE where
//! one is given and else by the recovery passphrase the file holds: exit
//! 19 for a file that does not open, or whose lineage, key id or KCV is
//! not `remote`'s. `IfNoneMatch` where `sb/0` is gone, `IfMatch` where it
//! is there; a PUT answered as lost is read back as a slot change's is,
//! and is done where `sb/0` is the superblock put. It prints the
//! generation written and, from the file, that
//! the slots revert to those the file holds.
//!
//! Every command prints that a slot change revokes nothing (the note's
//! §3.5), and none says the passphrase, its length, the volume key or a
//! slot's check or wrapped key (the plan's D-T9).

use std::io;
use std::path::Path;

use skynbd_format::{NewSuperblock, UnverifiedSuperblock, VerifiedSuperblock};
use skynbd_store::{ObjectStore as _, Precondition, StoreError};
use skyzfs_crypt::{
    make_passphrase_slot, Kdf, LineageKey, Passphrase, Slot, SlotChoice, SlotParams, SlotPosition,
    SLOT_POSITIONS,
};
use skyzfs_keys::{Holder, Lock, Opening, RecoveryFile, Source};

use crate::cli::{Exit, KeyAction, KeyCommand, NewSlot};
use crate::commands::Output;
use crate::encrypted::SB_COPY;
use crate::remote::{Encryption, Remote};
use crate::start::{Key, Step, Steps, Unlocker};
use plant::{planted, Plant};

/// The line every key command prints (the note's §3.5).
pub const REVOKES_NOTHING: &str = "a slot change revokes nothing: whoever read an earlier sb/0 \
     and knows a passphrase that opened it keeps the volume key";

/// What a key command asks of object storage: `sb/0` and its version,
/// and a conditional PUT of it.
pub trait Storage {
    /// `sb/0` of the volume `remote` names, with its version (the ETag);
    /// `Ok(None)` where storage answers that there is none.
    fn superblock(&mut self, remote: &Remote) -> Result<Option<(Vec<u8>, String)>, String>;

    /// `sb/0` = `bytes` under `pre`.
    fn put(&mut self, remote: &Remote, bytes: &[u8], pre: Precondition) -> Result<(), PutError>;
}

/// A conditional PUT of `sb/0` that did not land.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PutError {
    /// Its condition failed: `sb/0` changed since it was read, or is
    /// there where none was. A retry of a PUT that landed is answered so
    /// too (its own write changed `sb/0`), so a key command reads `sb/0`
    /// back before it takes this as nothing written.
    Lost,
    /// Anything else: whether it landed is not known.
    Failed(String),
}

/// Object storage itself: each call on a runtime of its own, within
/// [`crate::upload::PLACE_LIMIT`].
#[derive(Debug, Default)]
pub struct InStorage;

impl Storage for InStorage {
    fn superblock(&mut self, remote: &Remote) -> Result<Option<(Vec<u8>, String)>, String> {
        crate::upload::within(crate::upload::PLACE_LIMIT, async {
            // sb/0 is not sealed: it is read with no key.
            let (objects, _) = crate::upload::connect(remote, None).await;
            let at = skynbd_engine::keys::superblock(remote.id, 0);
            match objects.get_versioned(&at).await {
                Ok((bytes, version)) => Ok(Some((bytes.to_vec(), version))),
                Err(StoreError::NotFound(_)) => Ok(None),
                Err(e) => Err(format!("reading sb/0: {e}")),
            }
        })
    }

    fn put(&mut self, remote: &Remote, bytes: &[u8], pre: Precondition) -> Result<(), PutError> {
        crate::upload::within(crate::upload::PLACE_LIMIT, async {
            let (objects, _) = crate::upload::connect(remote, None).await;
            let at = skynbd_engine::keys::superblock(remote.id, 0);
            Ok(
                match objects.put_if(&at, bytes.to_vec().into(), pre).await {
                    Ok(_) => Ok(()),
                    Err(StoreError::PreconditionFailed(_)) => Err(PutError::Lost),
                    Err(e) => Err(PutError::Failed(e.to_string())),
                },
            )
        })
        .unwrap_or_else(|why| Err(PutError::Failed(why)))
    }
}

/// What a key command runs with besides its command line.
pub struct Run<'a> {
    /// The KDF: `skyzfs_crypt::Argon2id`, or a test's stand-in.
    pub kdf: &'a dyn Kdf,
    /// Object storage.
    pub storage: &'a mut dyn Storage,
    /// `PR_SET_DUMPABLE` 0 (`skyzfs_keys::not_dumpable`).
    pub not_dumpable: &'a dyn Fn() -> io::Result<()>,
}

/// A key command (the module's documentation).
pub fn key(command: &KeyCommand, run: &mut Run<'_>) -> Output {
    let mut said = String::new();
    let mut output = match steps(command, run, &mut said) {
        Ok(output) | Err(output) => output,
    };
    output.err.insert_str(0, &said);
    output
}

/// A refusal with `exit` and its words.
fn refused(exit: Exit, why: impl std::fmt::Display) -> Output {
    Output {
        exit,
        out: String::new(),
        err: format!("skyzfsd: {why}\n"),
    }
}

/// The exit of a status `skyzfs_keys` gives: 2, 19, else 1.
fn exit_of(status: u8) -> Exit {
    match status {
        skyzfs_keys::exit::USAGE => Exit::Usage,
        skyzfs_keys::exit::DOES_NOT_OPEN => Exit::DoesNotOpen,
        _ => Exit::Error,
    }
}

/// The command's name, as the KDF lock's holder and the words name it.
fn name_of(action: &KeyAction) -> &'static str {
    match action {
        KeyAction::Add(_) => "key add",
        KeyAction::Remove { .. } => "key remove",
        KeyAction::Change { .. } => "key change",
        KeyAction::RestoreHeader { .. } => "key restore-header",
    }
}

fn steps(command: &KeyCommand, run: &mut Run<'_>, said: &mut String) -> Result<Output, Output> {
    let add = matches!(command.action, KeyAction::Add(_));
    if !(add && planted(Plant::DumpableLeft)) {
        (run.not_dumpable)().map_err(|e| {
            Output::error(format_args!(
                "the process could not be made not dumpable (PR_SET_DUMPABLE): {e}"
            ))
        })?;
    }
    let shown = command.dir.display();
    let remote = match crate::remote::read(&command.dir) {
        Ok(Some(remote)) => remote,
        Ok(None) => {
            return Err(refused(
                Exit::Usage,
                format_args!("{shown} has no place in object storage: it has no key"),
            ))
        }
        Err(why) => return Err(Output::error(why)),
    };
    let Some(encryption) = remote.encryption else {
        return Err(refused(
            Exit::Usage,
            format_args!("{shown}: the volume is not encrypted: it has no key to change"),
        ));
    };
    let mut changing = Changing {
        command,
        remote: &remote,
        encryption: &encryption,
        name: name_of(&command.action),
        said,
    };
    match &command.action {
        KeyAction::RestoreHeader {
            from,
            generation,
            yes,
        } => changing.restore(run, from, *generation, *yes),
        _ => changing.change(run),
    }
}

/// The steps the start's unlock takes for a key command: `sb.copy` only
/// (no request: a directory with none is refused before), and what it
/// says kept for standard error.
struct Quiet<'a> {
    said: &'a mut String,
}

impl Steps for Quiet<'_> {
    fn not_dumpable(&mut self) -> io::Result<()> {
        // Done first by the command itself.
        Ok(())
    }

    fn superblock(&mut self, _: &Remote) -> Result<Option<Vec<u8>>, String> {
        Err("a key command opens sb.copy only".into())
    }

    fn lock_all_memory(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn done(&mut self, _: Step) {}

    fn say(&mut self, line: &str) {
        self.said.push_str(&format!("skyzfsd: {line}\n"));
    }
}

/// The new passphrase of `add` or `change`, read before the unlock.
enum New {
    /// An operator's passphrase, from a file.
    Passphrase(Passphrase),
    /// A recovery passphrase, generated, and the file it is written to.
    Recovery(Passphrase, std::path::PathBuf),
}

/// A key command on the volume of `remote`.
struct Changing<'a> {
    command: &'a KeyCommand,
    remote: &'a Remote,
    encryption: &'a Encryption,
    name: &'static str,
    said: &'a mut String,
}

impl Changing<'_> {
    fn dir(&self) -> &Path {
        &self.command.dir
    }

    fn say(&mut self, line: &str) {
        self.said.push_str(&format!("skyzfsd: {line}\n"));
    }

    /// The new passphrase, read before any KDF (the module's step 3).
    fn new_passphrase(&self) -> Result<Option<New>, Output> {
        let read = |path: &Path| {
            skyzfs_keys::read(&Source::File(path.to_path_buf()))
                .map(|unlocking| New::Passphrase(clone_passphrase(unlocking.passphrase())))
                .map_err(|e| refused(exit_of(e.exit_status()), e))
        };
        match &self.command.action {
            KeyAction::Add(NewSlot::Passphrase(path)) | KeyAction::Change { passphrase: path } => {
                read(path).map(Some)
            }
            KeyAction::Add(NewSlot::RecoveryKey(path)) => {
                if std::fs::symlink_metadata(path).is_ok() {
                    return Err(refused(
                        Exit::Usage,
                        format_args!(
                            "{}: a file is there already: --new-recovery-key-file makes a new \
                             file. Nothing was done",
                            path.display()
                        ),
                    ));
                }
                let generated = skyzfs_keys::generate_passphrase().map_err(|e| {
                    Output::error(format_args!("a recovery passphrase to generate: {e}"))
                })?;
                Ok(Some(New::Recovery(generated, path.clone())))
            }
            KeyAction::Remove { .. } | KeyAction::RestoreHeader { .. } => Ok(None),
        }
    }

    /// `add`, `remove` or `change` (the module's steps 3 to 10).
    fn change(&mut self, run: &mut Run<'_>) -> Result<Output, Output> {
        let new = self.new_passphrase()?;
        let shown = self.dir().display().to_string();
        if std::fs::symlink_metadata(self.dir().join(SB_COPY)).is_err() {
            return Err(Output::error(format_args!(
                "{shown} has no {SB_COPY}: serve the volume once (its start writes {SB_COPY} \
                 from sb/0), or put the superblock back with skyzfsd key restore-header. Nothing \
                 was done"
            )));
        }
        let by = Unlocker {
            dir: &self.command.dir,
            key: &self.command.key,
            serve_without_upload: false,
            command: self.name,
        };
        let unlocked = crate::start::unlock_by(
            &by,
            &mut Quiet {
                said: &mut *self.said,
            },
            run.kdf,
            self.remote,
            self.encryption,
        );
        let (key, copy, opened) = match unlocked {
            Ok(Key::Unlocked {
                key,
                superblock,
                position,
                ..
            }) => (key, *superblock, position),
            Ok(_) => {
                return Err(Output::error(format_args!(
                    "{shown}: the volume's key could not be had"
                )))
            }
            Err(r) => return Err(refused(r.exit, r.why)),
        };
        let (there, version) = match run.storage.superblock(self.remote) {
            Ok(Some(read)) => read,
            Ok(None) => {
                return Err(Output::error(format_args!(
                    "object storage holds no superblock (sb/0) of the volume {}: put it back \
                     with skyzfsd key restore-header. Nothing was done",
                    self.remote.name
                )))
            }
            Err(why) => {
                return Err(Output::error(format_args!(
                    "{why}. Nothing was done: run again once object storage answers"
                )))
            }
        };
        let base = self.base_of(&copy, &there, &key)?;
        let (at, bytes) = match &self.command.action {
            KeyAction::Add(_) => {
                let Some(at) = lowest_empty(&base) else {
                    return Err(refused(
                        Exit::Usage,
                        "the superblock has no empty position: remove a slot first. Nothing \
                         was done",
                    ));
                };
                let (pass, params) = match &new {
                    Some(New::Passphrase(pass)) => (pass, SlotParams::DEFAULT),
                    Some(New::Recovery(pass, _)) => (pass, SlotParams::GENERATED),
                    None => return Err(Output::error("key add with no new passphrase")),
                };
                (at, self.new_slot(run, &key, &base, at, pass, params)?)
            }
            KeyAction::Change { .. } => {
                let Some(New::Passphrase(pass)) = &new else {
                    return Err(Output::error("key change with no new passphrase"));
                };
                unchanged_since(&copy, &base, opened, " that the passphrase opened")?;
                let params = SlotParams::DEFAULT;
                (
                    opened,
                    self.new_slot(run, &key, &base, opened, pass, params)?,
                )
            }
            KeyAction::Remove { position, yes } => {
                unchanged_since(&copy, &base, *position, "")?;
                (
                    *position,
                    self.removed(&key, &base, opened, *position, *yes)?,
                )
            }
            KeyAction::RestoreHeader { .. } => {
                return Err(Output::error("key restore-header is not a slot change"))
            }
        };
        let recovery = match &new {
            Some(New::Recovery(pass, path)) => {
                RecoveryFile {
                    volume: self.remote.name.clone(),
                    id: self.remote.id,
                    position: at,
                    superblock: bytes.clone(),
                }
                .write(path, pass)
                .map_err(|e| {
                    Output::error(format_args!(
                        "{}: the recovery key file could not be made: {e}. Nothing was written \
                         to sb/0",
                        path.display()
                    ))
                })?;
                Some(path.clone())
            }
            _ => None,
        };
        // A new slot's position, by which a later sb/0 is known to hold
        // this change; a removal has none.
        let slot_at = match &self.command.action {
            KeyAction::Add(_) | KeyAction::Change { .. } => Some(at),
            _ => None,
        };
        let put = match run
            .storage
            .put(self.remote, &bytes, Precondition::IfMatch(version))
        {
            Ok(()) => Ok(None),
            Err(PutError::Lost) => match self.read_back(run, &key, &bytes, slot_at) {
                ReadBack::Holds(there) => Ok(Some(there)),
                ReadBack::Lacks => Err(PutError::Lost),
                ReadBack::Unknown(why) => Err(PutError::Failed(format!(
                    "its answer was that sb/0 changed since it was read, and {why}"
                ))),
            },
            Err(e) => Err(e),
        };
        let later = match put {
            Ok(later) => later,
            Err(e) => return Err(self.not_written(&e, &bytes, recovery.as_deref())),
        };
        let generation = base.generation().saturating_add(1);
        if later.is_some() {
            self.say(
                "the PUT of sb/0 was answered as lost, and sb/0 read back holds this change: \
                 it landed (its reply was lost, and a retry met its own write)",
            );
        }
        skyzfs_keys::write_replacing(self.dir(), SB_COPY, &bytes).map_err(|e| {
            Output::error(format_args!(
                "sb/0 was written (generation {generation}), and {shown}/{SB_COPY} could not be \
                 ({e}): the next start's step 8 takes sb/0"
            ))
        })?;
        let did = match &self.command.action {
            KeyAction::Add(_) => format!("added a slot at position {}", at.get()),
            KeyAction::Remove { .. } => format!("removed the slot at position {}", at.get()),
            _ => format!(
                "replaced the slot at position {} by a slot of the new passphrase",
                at.get()
            ),
        };
        let mut out = format!("{did}: sb/0 is generation {generation}, and {SB_COPY} holds it\n");
        if let Some(there) = later.filter(|g| *g > generation) {
            out.push_str(&format!(
                "sb/0 is now generation {there}, a later slot change's, which keeps this one\n"
            ));
        }
        if let Some(path) = recovery {
            out.push_str(&format!(
                "the recovery key of position {} is in {}\n",
                at.get(),
                path.display()
            ));
        }
        out.push_str(REVOKES_NOTHING);
        out.push('\n');
        Ok(Output {
            exit: Exit::Done,
            out,
            err: String::new(),
        })
    }

    /// The superblock a slot change starts from: `sb/0` where it is
    /// `sb.copy`, or a successor the key verifies with `remote`'s
    /// expectation and a higher generation; anything else is refused.
    fn base_of(
        &self,
        copy: &VerifiedSuperblock,
        there: &[u8],
        key: &LineageKey,
    ) -> Result<VerifiedSuperblock, Output> {
        if there == copy.bytes() {
            return Ok(copy.clone());
        }
        let verified = UnverifiedSuperblock::parse(there)
            .and_then(|sb| sb.verify(key, self.remote.id, Some(&self.encryption.expect)));
        match verified {
            Ok(successor) if successor.generation() > copy.generation() => Ok(successor),
            Ok(older) => Err(Output::error(format_args!(
                "sb/0 differs from {SB_COPY} and is of generation {}, not above {SB_COPY}'s {}: an \
                 older superblock was put back. Nothing was done: put {SB_COPY} back with skyzfsd \
                 key restore-header",
                older.generation(),
                copy.generation()
            ))),
            Err(_) => Err(Output::error(format_args!(
                "sb/0 differs from {SB_COPY} and does not verify under the volume's key: it is \
                 damaged, or not this volume's. Nothing was done: put {SB_COPY} back with skyzfsd \
                 key restore-header"
            ))),
        }
    }

    /// The words of a PUT of `bytes` that did not land, or may not have;
    /// the recovery key file at `recovery`, if any, removed only where
    /// `sb/0` was read back and does not hold the change (`Lost`) and the
    /// file holds `bytes` (this run's), and kept where it may.
    fn not_written(&self, e: &PutError, bytes: &[u8], recovery: Option<&Path>) -> Output {
        let mut words = match e {
            PutError::Lost => format!(
                "sb/0 changed since it was read (another slot change): nothing was written, and \
                 {SB_COPY} is as it was. Run again"
            ),
            PutError::Failed(why) => format!(
                "writing sb/0: {why}. Whether it landed is not known: {SB_COPY} is as it was, and \
                 the next start's step 8 takes sb/0 if it did"
            ),
        };
        if let Some(path) = recovery {
            if matches!(e, PutError::Lost) {
                let ours = RecoveryFile::read(path).is_ok_and(|(f, _)| f.superblock == bytes);
                if ours && std::fs::remove_file(path).is_ok() {
                    words.push_str(&format!(
                        "; the recovery key file {} was removed",
                        path.display()
                    ));
                }
            } else {
                words.push_str(&format!(
                    "; the recovery key file {} is kept, for the slot it opens if the write \
                     landed",
                    path.display()
                ));
            }
        }
        Output::error(words)
    }

    /// `sb/0` read back after a PUT of `ours` was answered as lost (412):
    /// the SDK retries a PUT whose reply failed, and a retry of one that
    /// landed meets its own write. It holds the change where it is
    /// `ours`, or (`slot_at`, the new slot's position) a superblock the
    /// key verifies whose slot there is the new slot, fresh salt and all.
    /// It lacks it where it is gone, or verifies and is of no higher
    /// generation, or (`slot_at`) holds another slot there. Anything else,
    /// a read that fails above all, is not known.
    fn read_back(
        &self,
        run: &mut Run<'_>,
        key: &LineageKey,
        ours: &[u8],
        slot_at: Option<SlotPosition>,
    ) -> ReadBack {
        let verify = |bytes: &[u8]| {
            UnverifiedSuperblock::parse(bytes)
                .and_then(|sb| sb.verify(key, self.remote.id, Some(&self.encryption.expect)))
        };
        let there = match run.storage.superblock(self.remote) {
            Ok(Some((there, _))) => there,
            Ok(None) => return ReadBack::Lacks,
            Err(why) => return ReadBack::Unknown(why),
        };
        let (Ok(mine), Ok(theirs)) = (verify(ours), verify(&there)) else {
            return if there == ours {
                ReadBack::Unknown("the superblock written does not verify".into())
            } else {
                ReadBack::Unknown("sb/0 read back does not verify under the volume's key".into())
            };
        };
        if there == ours {
            return ReadBack::Holds(mine.generation());
        }
        match slot_at {
            Some(at) => {
                let k = usize::from(at.get());
                let slot = &mine.key_header().slots[k];
                if slot.is_some() && theirs.key_header().slots[k] == *slot {
                    ReadBack::Holds(theirs.generation())
                } else if theirs.generation() > mine.generation() {
                    // Another slot there at a later generation: this PUT
                    // may have landed first and the slot been replaced
                    // since, so it is not known to have lost.
                    ReadBack::Unknown(format!(
                        "sb/0 read back is of generation {}, a later change's, with another slot \
                         at position {k}: whether this one landed before it is not known",
                        theirs.generation()
                    ))
                } else {
                    ReadBack::Lacks
                }
            }
            None if theirs.generation() <= mine.generation() => ReadBack::Lacks,
            None => ReadBack::Unknown(format!(
                "sb/0 read back is of generation {}, a later change's: whether this one landed \
                 before it is not known",
                theirs.generation()
            )),
        }
    }

    /// The superblock `base` with a new slot of `pass` at `at`, of
    /// `params` and a fresh salt, made under the node's KDF lock; then,
    /// under the same lock, the new slot opened again with `pass` and the
    /// superblock checked as a start checks it, `remote`'s expectation
    /// and KCV included (the module's step 7).
    fn new_slot(
        &mut self,
        run: &Run<'_>,
        key: &LineageKey,
        base: &VerifiedSuperblock,
        at: SlotPosition,
        pass: &Passphrase,
        params: SlotParams,
    ) -> Result<Vec<u8>, Output> {
        let holder = Holder {
            command: self.name,
            volume: &self.remote.name,
        };
        let mut lines = Vec::new();
        let lock = skyzfs_keys::acquire(&self.command.key.lock, &holder, &mut |line| {
            lines.push(line.to_owned())
        });
        for line in lines {
            self.say(&line);
        }
        let lock = lock.map_err(|e| refused(exit_of(e.exit_status()), e))?;
        if let Lock::Unlocked { why } = &lock {
            let why = why.clone();
            self.say(&why);
        }
        let slot = make_passphrase_slot(run.kdf, pass, key, at, params)
            .map_err(|e| Output::error(format_args!("the new slot: {e}. Nothing was done")))?;
        let bytes = base
            .change_slot(key, self.remote.id, at, Some(slot))
            .map_err(|e| {
                Output::error(format_args!("the new superblock: {e}. Nothing was done"))
            })?;
        let add = matches!(self.command.action, KeyAction::Add(_));
        if !(add && planted(Plant::NoKcvCheck)) {
            let reopened = UnverifiedSuperblock::parse(&bytes).and_then(|sb| {
                sb.unlock(
                    run.kdf,
                    pass,
                    self.remote.id,
                    SlotChoice::At(at),
                    Some(&self.encryption.expect),
                )
            });
            let held = matches!(
                &reopened,
                Ok((sb, again)) if sb.generation() == base.generation().saturating_add(1)
                    && again.kcv().ok() == Some(self.encryption.expect.kcv)
            );
            if !held {
                return Err(Output::error(
                    "the new slot does not open to the volume's key (its key check value \
                     differs): nothing was written",
                ));
            }
        }
        drop(lock);
        Ok(bytes)
    }

    /// `remove`'s superblock: `base` with `at` emptied and every other
    /// position kept byte for byte, checked under the key. Refused: an
    /// empty position, the last slot, the slot SOURCE `opened` without
    /// `--yes`.
    fn removed(
        &self,
        key: &LineageKey,
        base: &VerifiedSuperblock,
        opened: SlotPosition,
        at: SlotPosition,
        yes: bool,
    ) -> Result<Vec<u8>, Output> {
        let slots = &base.key_header().slots;
        let k = usize::from(at.get());
        if slots[k].is_none() {
            return Err(refused(
                Exit::Usage,
                format_args!(
                    "position {} is empty: there is no slot to remove. Nothing was done",
                    at.get()
                ),
            ));
        }
        if slots.iter().flatten().count() == 1 {
            return Err(refused(
                Exit::Usage,
                format_args!(
                    "the slot at position {} is the superblock's last: removing it would leave \
                     no way to open the volume. Nothing was done",
                    at.get()
                ),
            ));
        }
        if at == opened && !yes {
            return Err(refused(
                Exit::Usage,
                format_args!(
                    "the slot at position {} is the one the passphrase given opened: give --yes \
                     to remove it. Nothing was done",
                    at.get()
                ),
            ));
        }
        let bytes = if planted(Plant::SlotRenumber) {
            compacted(base, key, self.remote.id, k)
        } else {
            base.change_slot(key, self.remote.id, at, None)
        }
        .map_err(|e| Output::error(format_args!("the new superblock: {e}. Nothing was done")))?;
        let checked = UnverifiedSuperblock::parse(&bytes)
            .and_then(|sb| sb.verify(key, self.remote.id, Some(&self.encryption.expect)));
        match checked {
            Ok(sb) if sb.generation() == base.generation().saturating_add(1) => Ok(bytes),
            _ => Err(Output::error(
                "the new superblock does not verify under the volume's key: nothing was written",
            )),
        }
    }

    /// `restore-header` (the module's documentation).
    fn restore(
        &mut self,
        run: &mut Run<'_>,
        from: &Path,
        generation: Option<u64>,
        yes: bool,
    ) -> Result<Output, Output> {
        let Some(source) = &self.command.key.source else {
            return Err(refused(
                Exit::Usage,
                "key restore-header needs a passphrase",
            ));
        };
        // The file is read whole first (its mode, its form, its volume),
        // whichever header is put back.
        let (file, _) =
            RecoveryFile::read(from).map_err(|e| refused(exit_of(e.exit_status()), e))?;
        if file.id != self.remote.id || file.volume != self.remote.name {
            return Err(refused(
                Exit::Usage,
                format_args!(
                    "{}: the recovery key file of the volume {} ({}), not of {} ({}). Nothing \
                     was done",
                    from.display(),
                    file.volume,
                    file.id,
                    self.remote.name,
                    self.remote.id
                ),
            ));
        }
        let unlocking =
            skyzfs_keys::read(source).map_err(|e| refused(exit_of(e.exit_status()), e))?;
        let copy_path = self.dir().join(SB_COPY);
        let copy = match std::fs::read(&copy_path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(Output::error(format_args!("{}: {e}", copy_path.display()))),
        };
        let from_copy = copy.is_some();
        let header = copy.unwrap_or_else(|| file.superblock.clone());
        let mut lines = Vec::new();
        let opened = Opening {
            kdf: run.kdf,
            lock: &self.command.key.lock,
            holder: Holder {
                command: self.name,
                volume: &self.remote.name,
            },
            volume: self.remote.id,
            slot: self.command.key.slot,
            expect: Some(&self.encryption.expect),
        }
        .unlock(unlocking, &header, &mut |line| lines.push(line.to_owned()));
        for line in lines {
            self.say(&line);
        }
        let opened = opened.map_err(|e| refused(exit_of(e.exit_status()), e))?;
        let key = opened.key;
        let verified = opened.superblock;
        let there = run.storage.superblock(self.remote).map_err(|why| {
            Output::error(format_args!(
                "{why}. Nothing was done: run again once object storage answers"
            ))
        })?;
        let authentic = there.as_ref().and_then(|(bytes, _)| {
            UnverifiedSuperblock::parse(bytes)
                .and_then(|sb| sb.verify(&key, self.remote.id, Some(&self.encryption.expect)))
                .ok()
        });
        let mut out = String::new();
        let bytes = if from_copy {
            out.push_str(&format!(
                "took {SB_COPY}, not the recovery key file {}: it is the newest superblock this \
                 node verified\n",
                from.display()
            ));
            if there.as_ref().is_some_and(|(b, _)| b == verified.bytes()) {
                out.push_str("sb/0 is sb.copy already: nothing to restore\n");
                return Ok(Output {
                    exit: Exit::Done,
                    out,
                    err: String::new(),
                });
            }
            if let Some(later) = authentic
                .as_ref()
                .filter(|sb| sb.generation() > verified.generation())
            {
                return Err(Output::error(format_args!(
                    "sb/0 verifies under the volume's key and is of generation {}, above \
                     {SB_COPY}'s {}: it is not damaged, and a start's step 8 takes it. Nothing \
                     was done",
                    later.generation(),
                    verified.generation()
                )));
            }
            verified.bytes().to_vec()
        } else if planted(Plant::RestoreHeaderGen1) {
            verified.bytes().to_vec()
        } else {
            // The recovery file's slots are those of create: put over an
            // `sb/0` that verifies they would revert it, and a passphrase
            // removed since (a leaked one) would open the volume again.
            if let Some(there) = authentic.as_ref().filter(|_| !yes) {
                return Err(refused(
                    Exit::Usage,
                    format_args!(
                        "sb/0 verifies under the volume's key (generation {}): it is not damaged, \
                         and the recovery key file's header would revert its slots to those made \
                         at create (a passphrase removed since, one that leaked, would open the \
                         volume again). Nothing was written; give --yes to put it back all the \
                         same",
                        there.generation()
                    ),
                ));
            }
            let known = [
                Some(verified.generation()),
                authentic.as_ref().map(VerifiedSuperblock::generation),
                generation,
            ]
            .into_iter()
            .flatten()
            .max()
            .unwrap_or(1);
            let above = known.checked_add(1).ok_or_else(|| {
                Output::error("the generation would pass the largest there is. Nothing was done")
            })?;
            verified
                .with_generation(&key, self.remote.id, above)
                .map_err(|e| {
                    Output::error(format_args!(
                        "the superblock to put back: {e}. Nothing was done"
                    ))
                })?
        };
        let pre = match there {
            Some((_, version)) => Precondition::IfMatch(version),
            None => Precondition::IfNoneMatch,
        };
        let written = UnverifiedSuperblock::parse(&bytes)
            .and_then(|sb| sb.verify(&key, self.remote.id, Some(&self.encryption.expect)))
            .map(|sb| sb.generation())
            .map_err(|e| {
                Output::error(format_args!(
                    "the superblock to put back does not verify: {e}. Nothing was done"
                ))
            })?;
        let put = match run.storage.put(self.remote, &bytes, pre) {
            Err(PutError::Lost) => match self.read_back(run, &key, &bytes, None) {
                ReadBack::Holds(_) => {
                    self.say(
                        "the PUT of sb/0 was answered as lost, and sb/0 read back is the \
                         superblock put: it landed (its reply was lost, and a retry met its own \
                         write)",
                    );
                    Ok(())
                }
                ReadBack::Lacks => Err(PutError::Lost),
                ReadBack::Unknown(why) => Err(PutError::Failed(format!(
                    "its answer was that sb/0 changed since it was read, and {why}"
                ))),
            },
            other => other,
        };
        match put {
            Ok(()) => {}
            Err(PutError::Lost) => {
                return Err(Output::error(
                    "sb/0 changed since it was read: nothing was written. Run again",
                ))
            }
            Err(PutError::Failed(why)) => {
                return Err(Output::error(format_args!(
                    "writing sb/0: {why}. Whether it landed is not known: run again"
                )))
            }
        }
        if from_copy {
            out.push_str(&format!(
                "sb/0 restored from {SB_COPY}: generation {written}\n"
            ));
        } else {
            skyzfs_keys::write_replacing(self.dir(), SB_COPY, &bytes).map_err(|e| {
                Output::error(format_args!(
                    "sb/0 was restored (generation {written}), and {SB_COPY} could not be \
                     written in {} ({e})",
                    self.dir().display()
                ))
            })?;
            out.push_str(&format!(
                "sb/0 restored from the recovery key file {}: generation {written}, and \
                 {SB_COPY} holds it\n\
                 the slots revert to those the file holds: a slot added since it was written is \
                 gone, and one removed since is back; run skyzfsd key remove again for a \
                 passphrase removed because it leaked\n",
                from.display()
            ));
        }
        out.push_str(REVOKES_NOTHING);
        out.push('\n');
        Ok(Output {
            exit: Exit::Done,
            out,
            err: String::new(),
        })
    }
}

/// What `sb/0` read back after a PUT answered as lost shows
/// ([`Changing::read_back`]).
enum ReadBack {
    /// It holds the change: with its generation.
    Holds(u64),
    /// It was read, and does not hold the change.
    Lacks,
    /// Not known, and why.
    Unknown(String),
}

/// Refused (exit 1, nothing done) where the slot `base` holds at `at` is
/// not the one `copy` (`sb.copy`) holds there: on a successor of
/// `sb.copy`, `change` and `remove` act only on a position as this node
/// verified it, never on another node's slot made there since.
fn unchanged_since(
    copy: &VerifiedSuperblock,
    base: &VerifiedSuperblock,
    at: SlotPosition,
    which: &str,
) -> Result<(), Output> {
    let k = usize::from(at.get());
    if base.key_header().slots[k] == copy.key_header().slots[k] {
        return Ok(());
    }
    Err(Output::error(format_args!(
        "the slot at position {}{which} in {SB_COPY} is not the one sb/0 holds there now: another \
         slot change made it. Nothing was done: serve the volume once, or run again",
        at.get()
    )))
}

/// The lowest empty position of `sb`.
fn lowest_empty(sb: &VerifiedSuperblock) -> Option<SlotPosition> {
    let k = sb.key_header().slots.iter().position(Option::is_none)?;
    SlotPosition::new(u8::try_from(k).ok()?)
}

/// A copy of `pass` on a page of its own.
fn clone_passphrase(pass: &Passphrase) -> Passphrase {
    Passphrase::from_secret(skyzfs_crypt::Secret::from_slice(pass.as_bytes()))
}

/// The plant P23's removal: the positions after `k` moved down by one,
/// encoded anew (a slot's wrap names its position, so a moved slot no
/// longer opens).
fn compacted(
    base: &VerifiedSuperblock,
    key: &LineageKey,
    vol: skynbd_types::VolumeId,
    k: usize,
) -> Result<Vec<u8>, skynbd_format::FormatError> {
    let mut slots: Vec<Option<Slot>> = base.key_header().slots.to_vec();
    slots.remove(k);
    slots.push(None);
    let mut moved: [Option<Slot>; SLOT_POSITIONS] = Default::default();
    for (to, slot) in moved.iter_mut().zip(slots) {
        *to = slot;
    }
    NewSuperblock {
        plain: base.plain().clone(),
        generation: base.generation().saturating_add(1),
        slots: moved,
    }
    .encode(key, vol)
}

/// The plants of step f6 (the plan's §5.2), each caught by a named test
/// (`start::tests::key`'s `plants`). Only a test build of this crate can
/// set one, for the thread it runs on; in any other build
/// [`planted`](plant::planted) is `false`.
pub(crate) mod plant {
    /// A plant of step f6, by the plan's number and name.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Plant {
        /// P10 `no-kcv-check`: `key add` PUTs its superblock without
        /// opening the new slot again and comparing the KCV. Caught by
        /// D-T13.
        NoKcvCheck,
        /// P23 `slot-renumber` (the daemon's half): `key remove` compacts
        /// the positions after the removed one. Caught by D-T13.
        SlotRenumber,
        /// P36 `restore-header-gen-1`: `key restore-header` puts the
        /// recovery key file's superblock back as it is. Caught by
        /// D-T13.
        RestoreHeaderGen1,
        /// P-D10 `dumpable-left`: `key add` does not clear
        /// `PR_SET_DUMPABLE`. Caught by D-T8.
        DumpableLeft,
    }

    #[cfg(test)]
    thread_local! {
        static PLANTED: std::cell::Cell<Option<Plant>> = const { std::cell::Cell::new(None) };
    }

    /// Whether `plant` is set on this thread.
    #[cfg(test)]
    pub(crate) fn planted(plant: Plant) -> bool {
        PLANTED.with(|p| p.get() == Some(plant))
    }

    /// Whether `plant` is set: never, outside this crate's tests.
    #[cfg(not(test))]
    #[inline(always)]
    pub(crate) const fn planted(_: Plant) -> bool {
        false
    }

    /// `plant` set on this thread until the guard is dropped.
    #[cfg(test)]
    pub(crate) fn plant(plant: Plant) -> Planted {
        PLANTED.with(|p| p.set(Some(plant)));
        Planted
    }

    /// A plant set; unset on drop.
    #[cfg(test)]
    pub(crate) struct Planted;

    #[cfg(test)]
    impl Drop for Planted {
        fn drop(&mut self) {
            PLANTED.with(|p| p.set(None));
        }
    }
}
